//! Lógica de sesión compartida por la TUI y la interfaz de escritorio: preguntas al usuario
//! (`Asker`), verificación de clave de host, conexión SSH y apertura de flujos por protocolo.

mod i18n;
pub mod pubkey;
mod target;

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use friki_core::config::{Forward, OtpLink, Protocol, SessionConfig};
use friki_core::known_hosts::{HostKey, HostKeyStatus};
use friki_core::transport::{StreamReader, StreamWriter};
use friki_ssh::{AuthPrompter, Connection, Error, HostKeyVerifier, KnownHostsVerifier, Negotiated};
use serde::Serialize;

pub use friki_ssh::{ForwardHandle, HostKeyDecision, Zeroizing};
pub use target::{forward_label, label, tag, telnet_options, term_for};

/// Un prompt de la conexión.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Prompt {
    HostKeyUnknown {
        host: String,
        port: u16,
        algorithm: String,
        fingerprint: String,
    },
    HostKeyChanged {
        host: String,
        port: u16,
        algorithm: String,
        fingerprint: String,
        previous_fingerprint: String,
    },
    Password {
        user: String,
        host: String,
        /// Puerto del servidor que pide la contraseña (puede ser un salto de ProxyJump).
        port: u16,
    },
    Passphrase {
        key_path: String,
    },
    KbdInteractive {
        host: String,
        name: String,
        instructions: String,
        prompts: Vec<KbdPrompt>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KbdPrompt {
    pub text: String,
    /// Mostrar lo que se escribe.
    pub echo: bool,
}

/// Respuesta a un `Prompt`; `None` en los secretos = cancelado.
pub enum Reply {
    HostKey(HostKeyDecision),
    Secret(Option<Zeroizing<String>>),
    Multi(Option<Vec<Zeroizing<String>>>),
}

/// Quien responde a los prompts (diálogo de la TUI, modal de la GUI...). `None` = sin respuesta.
#[async_trait::async_trait]
pub trait Asker: Send + Sync + Clone + 'static {
    async fn ask(&self, p: Prompt) -> Option<Reply>;
}

/// `AuthPrompter` de friki-ssh sobre un `Asker`.
pub struct Prompter<A: Asker> {
    asker: A,
    /// Destino, para keyboard-interactive sin salto.
    host: String,
    /// Entrada OTP de la sesión: responde el prompt de código del keyboard-interactive.
    otp: Option<OtpLink>,
    /// El código ya se envió en esta conexión: si el servidor vuelve a pedirlo, se pregunta.
    otp_used: AtomicBool,
    /// Carpeta de `otp.toml`; las pruebas la cambian para no tocar la real.
    otp_dir: PathBuf,
}

/// Parte de los prompts que casan con `needle` (sin distinguir mayúsculas; vacío no casa nada).
fn otp_matches(prompts: &[(String, bool)], needle: &str) -> Vec<bool> {
    let needle = needle.to_lowercase();
    prompts
        .iter()
        .map(|(text, _)| !needle.is_empty() && text.to_lowercase().contains(&needle))
        .collect()
}

/// Los prompts que no cubre el código OTP, en su orden.
fn unmatched(prompts: &[(String, bool)], matched: &[bool]) -> Vec<(String, bool)> {
    prompts
        .iter()
        .zip(matched)
        .filter(|(_, m)| !**m)
        .map(|(p, _)| p.clone())
        .collect()
}

/// Respuestas en el orden original: el código donde casa el prompt y, en el resto, las de
/// `asked` en orden. `None` si el número de respuestas no cuadra.
fn merge_answers(
    matched: &[bool],
    code: &str,
    asked: Vec<Zeroizing<String>>,
) -> Option<Vec<Zeroizing<String>>> {
    let mut asked = asked.into_iter();
    let out = matched
        .iter()
        .map(|m| {
            if *m {
                Some(Zeroizing::new(code.to_string()))
            } else {
                asked.next()
            }
        })
        .collect::<Option<Vec<_>>>()?;
    if asked.next().is_some() {
        return None;
    }
    Some(out)
}

impl<A: Asker> Prompter<A> {
    pub fn new(asker: A, host: impl Into<String>) -> Self {
        Self {
            asker,
            host: host.into(),
            otp: None,
            otp_used: AtomicBool::new(false),
            otp_dir: friki_core::paths::config_dir(),
        }
    }

    /// Vincula una entrada OTP: su código responde el prompt que casa con `otp.prompt`.
    pub fn with_otp(mut self, otp: Option<OtpLink>) -> Self {
        self.otp = otp;
        self
    }

    async fn secret(&self, p: Prompt) -> Option<Zeroizing<String>> {
        match self.asker.ask(p).await? {
            Reply::Secret(s) => s,
            _ => None,
        }
    }

    /// El código solo va al destino de la sesión: un salto de ProxyJump que pregunte por
    /// un «code» no debe recibirlo (podría usarlo contra el destino).
    fn otp_applies(&self, host: &str) -> bool {
        self.otp.is_some() && host == self.host && !self.otp_used.load(Ordering::SeqCst)
    }

    /// Código OTP para esta ronda, si la sesión tiene entrada, pregunta el destino, aún no se
    /// usó y algún prompt casa. Sin código (error del llavero incluido) se pregunta por todo;
    /// no se registra nada.
    fn otp_code(&self, host: &str, prompts: &[(String, bool)]) -> Option<(String, Vec<bool>)> {
        if !self.otp_applies(host) {
            return None;
        }
        let link = self.otp.as_ref()?;
        let matched = otp_matches(prompts, &link.prompt);
        if !matched.contains(&true) {
            return None;
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        let (code, _) = friki_core::otp::code(&self.otp_dir, &link.entry, now).ok()?;
        self.otp_used.store(true, Ordering::SeqCst);
        Some((code, matched))
    }

    async fn ask_kbd(
        &self,
        host: &str,
        name: &str,
        instructions: &str,
        prompts: &[(String, bool)],
    ) -> Option<Vec<Zeroizing<String>>> {
        let p = Prompt::KbdInteractive {
            host: host.into(),
            name: name.into(),
            instructions: instructions.into(),
            prompts: prompts
                .iter()
                .map(|(text, echo)| KbdPrompt {
                    text: text.clone(),
                    echo: *echo,
                })
                .collect(),
        };
        match self.asker.ask(p).await? {
            Reply::Multi(m) => m,
            _ => None,
        }
    }
}

#[async_trait::async_trait]
impl<A: Asker> AuthPrompter for Prompter<A> {
    async fn password(&self, user: &str, host: &str) -> Option<Zeroizing<String>> {
        // ponytail: friki-ssh siempre llama a `password_on`; sin puerto solo llega 0.
        self.password_on(user, host, 0).await
    }

    async fn password_on(&self, user: &str, host: &str, port: u16) -> Option<Zeroizing<String>> {
        self.secret(Prompt::Password {
            user: user.into(),
            host: host.into(),
            port,
        })
        .await
    }

    async fn passphrase(&self, key_path: &Path) -> Option<Zeroizing<String>> {
        self.secret(Prompt::Passphrase {
            key_path: key_path.display().to_string(),
        })
        .await
    }

    async fn keyboard_interactive(
        &self,
        name: &str,
        instructions: &str,
        prompts: &[(String, bool)],
    ) -> Option<Vec<Zeroizing<String>>> {
        self.keyboard_interactive_for(&self.host, name, instructions, prompts)
            .await
    }

    /// El servidor que de verdad pregunta (un salto de ProxyJump o el destino).
    async fn keyboard_interactive_for(
        &self,
        host: &str,
        name: &str,
        instructions: &str,
        prompts: &[(String, bool)],
    ) -> Option<Vec<Zeroizing<String>>> {
        let Some((code, matched)) = self.otp_code(host, prompts) else {
            return self.ask_kbd(host, name, instructions, prompts).await;
        };
        // Solo se pregunta lo que el código no cubre; si no queda nada, no se pregunta.
        let rest = unmatched(prompts, &matched);
        let asked = if rest.is_empty() {
            Vec::new()
        } else {
            self.ask_kbd(host, name, instructions, &rest).await?
        };
        merge_answers(&matched, &code, asked)
    }

    /// Muchos servidores (PAM) piden la contraseña por keyboard-interactive. Se pregunta como
    /// contraseña para que se pueda recordar y salga del llavero, igual que con `password`.
    async fn keyboard_interactive_on(
        &self,
        user: &str,
        host: &str,
        port: u16,
        name: &str,
        instructions: &str,
        prompts: &[(String, bool)],
    ) -> Option<Vec<Zeroizing<String>>> {
        // Con OTP pendiente manda el texto que el usuario vinculó, aunque diga «password».
        if let [(text, false)] = prompts
            && is_password_prompt(text)
            && !self.otp_applies(host)
        {
            return Some(vec![self.password_on(user, host, port).await?]);
        }
        self.keyboard_interactive_for(host, name, instructions, prompts)
            .await
    }
}

/// El prompt pide la contraseña de la cuenta. Exacto a propósito: «One-time password:» o
/// «New password:» no deben recibir la contraseña guardada.
fn is_password_prompt(text: &str) -> bool {
    let t = text.trim().trim_end_matches(':').trim().to_lowercase();
    t == "password" || t == "contraseña" || t.starts_with("password for ")
}

type Ask = Pin<Box<dyn std::future::Future<Output = HostKeyDecision> + Send>>;

/// Verificador de clave de host sobre `known_hosts`; lo desconocido o cambiado se pregunta.
pub fn verifier<A: Asker>(asker: A, known_hosts: PathBuf) -> Arc<dyn HostKeyVerifier> {
    Arc::new(KnownHostsVerifier::new(
        known_hosts,
        move |host: &str, port: u16, key: &HostKey, status: HostKeyStatus| -> Ask {
            let fingerprint = key.fingerprint_sha256();
            let (host, algorithm) = (host.to_string(), key.algorithm.clone());
            let prompt = match status {
                HostKeyStatus::Unknown => Prompt::HostKeyUnknown {
                    host,
                    port,
                    algorithm,
                    fingerprint,
                },
                HostKeyStatus::Changed { previous } => Prompt::HostKeyChanged {
                    host,
                    port,
                    algorithm,
                    fingerprint,
                    previous_fingerprint: previous.fingerprint_sha256(),
                },
                _ => return Box::pin(async { HostKeyDecision::Reject }),
            };
            let asker = asker.clone();
            Box::pin(async move {
                match asker.ask(prompt).await {
                    Some(Reply::HostKey(d)) => d,
                    _ => HostKeyDecision::Reject,
                }
            })
        },
    ))
}

/// Error de red genérico para los transportes que no son SSH.
pub fn net(e: &std::io::Error) -> anyhow::Error {
    Error::Network(e.to_string()).into()
}

/// Conecta por SSH (clave de host y autenticación vía `asker`).
pub async fn connect_ssh<A: Asker>(
    asker: A,
    session: &SessionConfig,
    known_hosts: PathBuf,
) -> friki_ssh::Result<Connection> {
    let v = verifier(asker.clone(), known_hosts);
    let p = Arc::new(Prompter::new(asker, session.host.clone()).with_otp(session.otp.clone()));
    Connection::connect(session, v, p).await
}

/// Flujo abierto: la conexión SSH (si la hay) y sus metadatos.
pub struct Opened {
    /// Solo SSH. Compartible: el shell y p. ej. SFTP usan `&Connection`.
    pub conn: Option<Arc<Connection>>,
    pub writer: Arc<dyn StreamWriter>,
    /// (columnas, filas) con las que se abrió el PTY.
    pub size: (u16, u16),
    pub warnings: Vec<String>,
    pub negotiated: Option<Negotiated>,
    /// Resultado de cada redirección de la sesión; un fallo no tumba el shell.
    pub forwards: Vec<(Forward, Result<ForwardHandle, String>)>,
}

/// SSH: conexión, shell con PTY y las redirecciones de la sesión.
pub async fn open_ssh<A: Asker>(
    asker: A,
    session: &SessionConfig,
    known_hosts: PathBuf,
    (cols, rows): (u16, u16),
    term: &str,
) -> anyhow::Result<(Opened, Box<dyn StreamReader>)> {
    let conn = connect_ssh(asker, session, known_hosts).await?;
    let (writer, reader) = conn.open_shell_stream(term, cols, rows).await?;
    let mut forwards = vec![];
    for f in &session.forwards {
        let r = conn.start_forward(f).await.map_err(|e| e.to_string());
        forwards.push((f.clone(), r));
    }
    let opened = Opened {
        warnings: conn.warnings(),
        negotiated: conn.negotiated(),
        conn: Some(Arc::new(conn)),
        writer,
        size: (cols, rows),
        forwards,
    };
    Ok((opened, reader))
}

/// Abre el flujo según el protocolo de la sesión.
pub async fn open_stream<A: Asker>(
    asker: A,
    session: &SessionConfig,
    known_hosts: PathBuf,
    size: (u16, u16),
) -> anyhow::Result<(Opened, Box<dyn StreamReader>)> {
    let term = term_for(session);
    let (cols, rows) = size;
    let stream = match session.protocol {
        Protocol::Ssh => return open_ssh(asker, session, known_hosts, size, &term).await,
        Protocol::Tn3270 if !cfg!(feature = "tn3270") => {
            return Err(anyhow::anyhow!(friki_i18n::t!(
                i18n::CATALOG,
                "errors.tn3270_missing"
            )));
        }
        Protocol::Telnet | Protocol::TelnetTls | Protocol::Raw | Protocol::Tn3270 => {
            let opts = telnet_options(session, &term);
            friki_telnet::connect(&session.host, session.port, &opts, cols, rows).await
        }
        // Android: sin acceso a /dev/tty*; el USB-OTG pide las API de Java.
        // RDP no es un flujo de bytes: lo conduce `friki-rdp` desde la vista gráfica de Desktop.
        Protocol::Rdp => {
            return Err(anyhow::anyhow!(friki_i18n::t!(
                i18n::CATALOG,
                "errors.rdp_desktop_only"
            )));
        }
        // FTP no tiene terminal: solo ficheros.
        Protocol::Ftp => {
            return Err(anyhow::anyhow!(friki_i18n::t!(
                i18n::CATALOG,
                "errors.ftp_desktop_only"
            )));
        }
        Protocol::Serial if cfg!(target_os = "android") => {
            return Err(anyhow::anyhow!(friki_i18n::t!(
                i18n::CATALOG,
                "errors.serial_android"
            )));
        }
        Protocol::Serial => friki_serial::open(&session.serial).await,
        Protocol::LocalShell => {
            friki_pty::spawn(session.local_command.as_deref(), &term, cols, rows).await
        }
    }
    .map_err(|e| net(&e))?;
    let (writer, reader) = stream;
    let opened = Opened {
        conn: None,
        writer,
        size,
        warnings: vec![],
        negotiated: None,
        forwards: vec![],
    };
    Ok((opened, reader))
}

/// Espera antes del intento `n` (desde 1) de reconexión: 1 s, 2 s, 4 s... con tope de 30 s.
pub fn reconnect_delay(n: u32) -> std::time::Duration {
    std::time::Duration::from_secs((1u64 << n.saturating_sub(1).min(5)).min(30))
}

/// Cierra la conexión si es la última referencia; si no, se cierra al soltar la última.
pub async fn disconnect(conn: Arc<Connection>) {
    if let Ok(c) = Arc::try_unwrap(conn) {
        let _ = c.disconnect().await;
    }
}

#[cfg(test)]
mod delay_tests {
    use super::reconnect_delay;

    #[test]
    fn la_espera_crece_y_tiene_tope() {
        let s: Vec<u64> = (1..=8).map(|n| reconnect_delay(n).as_secs()).collect();
        assert_eq!(s, [1, 2, 4, 8, 16, 30, 30, 30]);
    }
}

#[cfg(test)]
mod tests;
