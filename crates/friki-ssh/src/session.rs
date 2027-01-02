//! Conexión, canal de shell y exec sobre `russh::client`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use friki_core::config::SessionConfig;
use friki_core::known_hosts::HostKey;
use russh::client::{self, DisconnectReason, Handle};
use russh::keys::PublicKeyOrCertificate;
use russh::{ChannelMsg, Preferred};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::errors::classify;
use crate::i18n::CATALOG;
use crate::{
    AlgorithmPolicy, AuthPrompter, Error, ExecStatus, HostKeyDecision, HostKeyVerifier, Negotiated,
    Result, ShellEvent, ShellReader, ShellWriter,
};
use friki_i18n::t;

/// Cola de órdenes de escritura (datos y redimensionados) por shell.
const WRITE_QUEUE: usize = 256;
/// Plazo para conectar con el destino de una redirección remota (`-R`).
const REMOTE_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Conexiones `-R` simultáneas por conexión SSH.
const MAX_REMOTE_CONNS: usize = 256;
/// Canales de agente simultáneos.
#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
const MAX_AGENT_CHANNELS: usize = 8;
/// X11 solo en escritorio (Android no tiene servidor X; el socket Unix y `xauth` son de Unix/Windows).
const X11_SUPPORTED: bool = cfg!(all(any(unix, windows), not(target_os = "android")));
/// Salida del servidor pendiente de leer por la TUI antes de dar el canal por perdido.
/// La tarea lectora debe drenar siempre a russh (si no, la conexión entera se detiene).
pub(crate) const MAX_QUEUED_BYTES: usize = 32 * 1024 * 1024;

/// Reenvío X11 concedido: lo que hace falta para atender los canales entrantes.
#[derive(Clone, Debug)]
pub(crate) struct X11Grant {
    pub(crate) fake: Vec<u8>,
    pub(crate) real: Option<Vec<u8>>,
    pub(crate) target: crate::x11::Target,
    /// Modo no confiable: pasado este momento no se aceptan canales nuevos.
    pub(crate) expires: Option<Instant>,
}

/// Estado compartido entre el `Handler` de russh y la `Connection`.
#[derive(Default)]
pub(crate) struct Info {
    lost: Mutex<Option<String>>,
    negotiated: Mutex<Option<Negotiated>>,
    /// `require_strict_kex`: abortar si el servidor no anuncia strict KEX.
    require_strict: AtomicBool,
    strict_failed: AtomicBool,
    /// `forward_agent`: pedir y atender el reenvío del agente.
    pub(crate) agent: AtomicBool,
    /// Redirecciones remotas: puerto escuchado en el servidor -> destino local.
    /// Clave: (dirección pedida al servidor, puerto).
    pub(crate) remote_forwards: Mutex<HashMap<(String, u32), (String, u16)>>,
    /// El servidor aceptó `auth-agent-req` en un shell interactivo de esta conexión.
    pub(crate) agent_granted: AtomicBool,
    /// Canales de agente abiertos ahora mismo.
    #[cfg_attr(not(unix), allow(dead_code))]
    agent_open: AtomicUsize,
    /// `forward_x11` pedido y soportado en esta plataforma.
    pub(crate) x11_wanted: AtomicBool,
    /// `x11_untrusted`: cookie restringida (SECURITY) y con caducidad.
    x11_untrusted: AtomicBool,
    /// Reenvío X11 concedido por el servidor en el shell: sin esto, todo canal `x11` se rechaza.
    x11: Mutex<Option<X11Grant>>,
    /// Canales X11 abiertos ahora mismo.
    x11_open: AtomicUsize,
    /// Conexiones `-R` en curso (tope por conexión SSH).
    remote_open: AtomicUsize,
    /// Avisos surgidos tras conectar (errores de `accept` de las redirecciones).
    runtime_warnings: Mutex<Vec<String>>,
    /// Avisos descubiertos durante el KEX.
    pub(crate) kex_warnings: Mutex<Vec<String>>,
}

impl Info {
    pub(crate) fn lost(&self) -> Option<String> {
        self.lost
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn negotiated(&self) -> Option<Negotiated> {
        self.negotiated
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn strict_failed(&self) -> bool {
        self.strict_failed.load(Ordering::SeqCst)
    }

    /// Avisos del primer KEX: strict KEX ausente y modos expuestos a Terrapin.
    fn note_kex(&self, names: &russh::Names) {
        if names.strict_kex() {
            return;
        }
        let cipher = names.cipher.as_ref().to_string();
        let mac = names.client_mac.as_ref().to_string();
        let mut w = vec![t!(CATALOG, "session.no_strict_kex")];
        if cipher.contains("chacha20-poly1305") || mac.ends_with("-etm@openssh.com") {
            w.push(t!(CATALOG, "session.terrapin", cipher = cipher, mac = mac));
        }
        self.kex_warnings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(w);
    }

    /// Reserva un hueco para un canal X11 entrante; `None` si no se pidió/concedió o hay tope.
    /// Quien reciba `Some` debe llamar a `x11_release` al terminar.
    pub(crate) fn x11_acquire(&self) -> Option<X11Grant> {
        let g = self
            .x11
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()?;
        if g.expires.is_some_and(|t| Instant::now() >= t) {
            return None;
        }
        if self.x11_open.fetch_add(1, Ordering::SeqCst) >= crate::x11::MAX_X11_CHANNELS {
            self.x11_open.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(g)
    }

    pub(crate) fn x11_release(&self) {
        self.x11_open.fetch_sub(1, Ordering::SeqCst);
    }

    pub(crate) fn runtime_warning(&self, w: String) {
        let mut g = self
            .runtime_warnings
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if g.len() < 20 && g.last() != Some(&w) {
            g.push(w);
        }
    }

    pub(crate) fn runtime_warnings(&self) -> Vec<String> {
        self.runtime_warnings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_lost(&self, why: String) {
        *self.lost.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
    }
}

/// Conexión al agente local para reenviarlo: `SSH_AUTH_SOCK` en Unix; en Windows el
/// pipe de `SSH_AUTH_SOCK` o el de OpenSSH (Pageant no se reenvía: no es un flujo).
#[cfg(unix)]
async fn connect_local_agent() -> Option<tokio::net::UnixStream> {
    let sock = std::env::var_os("SSH_AUTH_SOCK").filter(|s| !s.is_empty())?;
    tokio::net::UnixStream::connect(sock).await.ok()
}

#[cfg(windows)]
async fn connect_local_agent() -> Option<tokio::net::windows::named_pipe::NamedPipeClient> {
    crate::auth::agent_pipes().into_iter().find_map(|p| {
        tokio::net::windows::named_pipe::ClientOptions::new()
            .open(p)
            .ok()
    })
}

pub(crate) struct Handler {
    verifier: Arc<dyn HostKeyVerifier>,
    host: String,
    port: u16,
    rejected: Arc<AtomicBool>,
    /// `true` mientras el verificador (diálogo del usuario) tiene la palabra.
    in_dialog: Arc<AtomicBool>,
    info: Arc<Info>,
}

fn host_key_of(k: &PublicKeyOrCertificate) -> Option<HostKey> {
    let pk = match k {
        PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
        PublicKeyOrCertificate::Certificate(c) => {
            russh::keys::PublicKey::from(c.public_key().clone())
        }
    };
    // Línea OpenSSH: "<algoritmo> <base64> [comentario]".
    let line = pk.to_openssh().ok()?;
    let mut parts = line.split_whitespace();
    Some(HostKey {
        algorithm: parts.next()?.to_string(),
        base64: parts.next()?.to_string(),
    })
}

impl client::Handler for Handler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        let Some(hk) = host_key_of(key) else {
            self.rejected.store(true, Ordering::SeqCst);
            return Ok(false);
        };
        self.in_dialog.store(true, Ordering::SeqCst);
        let d = self.verifier.verify(&self.host, self.port, &hk).await;
        self.in_dialog.store(false, Ordering::SeqCst);
        let ok = d != HostKeyDecision::Reject;
        if !ok {
            self.rejected.store(true, Ordering::SeqCst);
        }
        Ok(ok)
    }

    async fn kex_done(
        &mut self,
        _shared_secret: Option<&[u8]>,
        names: &russh::Names,
        _session: &mut client::Session,
    ) -> std::result::Result<(), Self::Error> {
        // Solo en el primer intercambio: en las reclaves el servidor no repite la extensión.
        let first = self.info.negotiated().is_none();
        if first && self.info.require_strict.load(Ordering::SeqCst) && !names.strict_kex() {
            self.info.strict_failed.store(true, Ordering::SeqCst);
            return Err(russh::Error::Kex);
        }
        if first {
            self.info.note_kex(names);
        }
        *self
            .info
            .negotiated
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Negotiated {
            kex: names.kex.as_ref().to_string(),
            cipher: names.cipher.as_ref().to_string(),
            mac: names.client_mac.as_ref().to_string(),
            host_key: names.key.to_string(),
        });
        Ok(())
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> std::result::Result<(), Self::Error> {
        let dest = {
            let map = self
                .info
                .remote_forwards
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            // Coincidencia exacta (dirección, puerto); un bind comodín acepta cualquier dirección.
            map.get(&(connected_address.to_string(), connected_port))
                .or_else(|| {
                    ["", "0.0.0.0", "::", "*"]
                        .iter()
                        .find_map(|w| map.get(&((*w).to_string(), connected_port)))
                })
                .cloned()
        };
        // Solo se atienden los puertos que pedimos nosotros.
        let Some((host, port)) = dest else {
            reply
                .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        };
        if self.info.remote_open.fetch_add(1, Ordering::SeqCst) >= MAX_REMOTE_CONNS {
            self.info.remote_open.fetch_sub(1, Ordering::SeqCst);
            reply
                .reject(russh::ChannelOpenFailure::ResourceShortage)
                .await;
            return Ok(());
        }
        // Fuera del handler: un destino que no responde no puede congelar la conexión SSH.
        let info = self.info.clone();
        tokio::spawn(async move {
            let conn = tokio::time::timeout(
                REMOTE_CONNECT_TIMEOUT,
                tokio::net::TcpStream::connect((host.as_str(), port)),
            )
            .await;
            match conn {
                Ok(Ok(mut local)) => {
                    reply.accept().await;
                    let mut chan = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut local, &mut chan).await;
                }
                _ => reply.reject(russh::ChannelOpenFailure::ConnectFailed).await,
            }
            info.remote_open.fetch_sub(1, Ordering::SeqCst);
        });
        Ok(())
    }

    async fn server_channel_open_agent_forward(
        &mut self,
        channel: russh::Channel<client::Msg>,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> std::result::Result<(), Self::Error> {
        // Solo tras un `auth-agent-req` aceptado en un shell interactivo, y con tope.
        #[cfg(any(unix, windows))]
        if self.info.agent.load(Ordering::SeqCst)
            && self.info.agent_granted.load(Ordering::SeqCst)
            && self.info.agent_open.fetch_add(1, Ordering::SeqCst) < MAX_AGENT_CHANNELS
        {
            let info = self.info.clone();
            let done = move || {
                info.agent_open.fetch_sub(1, Ordering::SeqCst);
            };
            if let Ok(Some(mut agent)) =
                tokio::time::timeout(REMOTE_CONNECT_TIMEOUT, connect_local_agent()).await
            {
                reply.accept().await;
                tokio::spawn(async move {
                    let mut chan = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut agent, &mut chan).await;
                    done();
                });
                return Ok(());
            }
            done();
        } else {
            // El incremento solo cuenta si se concedió; deshacerlo si pasó el flag pero no el tope.
            if self.info.agent.load(Ordering::SeqCst)
                && self.info.agent_granted.load(Ordering::SeqCst)
            {
                self.info.agent_open.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let _ = channel;
        reply
            .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
            .await;
        Ok(())
    }

    async fn server_channel_open_x11(
        &mut self,
        channel: russh::Channel<client::Msg>,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> std::result::Result<(), Self::Error> {
        // Por defecto russh acepta todo canal x11: aquí solo tras un `x11-req` concedido.
        let Some(grant) = self.info.x11_acquire() else {
            reply
                .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        };
        let info = self.info.clone();
        // Fuera del handler: un servidor X que no responde no puede congelar la conexión SSH.
        tokio::spawn(async move {
            let local = tokio::time::timeout(
                REMOTE_CONNECT_TIMEOUT,
                crate::x11::connect_local(&grant.target),
            )
            .await;
            match local {
                Ok(Ok(local)) => {
                    reply.accept().await;
                    let _ = crate::x11::proxy(
                        channel.into_stream(),
                        local,
                        &grant.fake,
                        grant.real.as_deref(),
                    )
                    .await;
                }
                _ => reply.reject(russh::ChannelOpenFailure::ConnectFailed).await,
            }
            info.x11_release();
        });
        Ok(())
    }

    async fn disconnected(
        &mut self,
        reason: DisconnectReason<Self::Error>,
    ) -> std::result::Result<(), Self::Error> {
        match reason {
            DisconnectReason::ReceivedDisconnect(i) => {
                self.info
                    .set_lost(t!(CATALOG, "session.server_closed", i = format!("{i:?}")));
                Ok(())
            }
            DisconnectReason::Error(e) => {
                self.info.set_lost(e.to_string());
                Err(e)
            }
        }
    }
}

/// Usuario con el que se conecta un host SSH que no indica ninguno.
pub fn default_user() -> Option<String> {
    ["USER", "USERNAME", "LOGNAME"]
        .iter()
        .find_map(|v| std::env::var(v).ok())
        .filter(|u| !u.is_empty())
}

pub(crate) struct Connected {
    pub handle: Handle<Handler>,
    pub info: Arc<Info>,
    pub warnings: Vec<String>,
    /// Conexiones a los saltos de ProxyJump; deben vivir tanto como `handle`.
    pub jumps: Vec<Handle<Handler>>,
}

/// Un salto de `ProxyJump`: `[user@]host[:port]`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Hop {
    pub user: Option<String>,
    pub host: String,
    pub port: u16,
}

pub(crate) fn parse_jumps(spec: &str) -> Result<Vec<Hop>> {
    let bad = |s: &str| Error::Other(t!(CATALOG, "session.bad_proxyjump", s = format!("{s:?}")));
    spec.split(',')
        .map(str::trim)
        .map(|part| {
            let (user, rest) = match part.rsplit_once('@') {
                Some((u, r)) if !u.is_empty() => (Some(u.to_string()), r),
                Some(_) => return Err(bad(part)),
                None => (None, part),
            };
            let (host, port) = if let Some(r) = rest.strip_prefix('[') {
                // IPv6 entre corchetes: [::1] o [::1]:22
                let (h, tail) = r.split_once(']').ok_or_else(|| bad(part))?;
                match tail {
                    "" => (h, None),
                    t => (h, Some(t.strip_prefix(':').ok_or_else(|| bad(part))?)),
                }
            } else {
                match rest.split_once(':') {
                    Some((h, p)) => (h, Some(p)),
                    None => (rest, None),
                }
            };
            let port = match port {
                Some(p) => p.parse().map_err(|_| bad(part))?,
                None => 22,
            };
            if host.is_empty() {
                return Err(bad(part));
            }
            Ok(Hop {
                user,
                host: host.to_string(),
                port,
            })
        })
        .collect()
}

pub(crate) async fn connect(
    cfg: &SessionConfig,
    verifier: Arc<dyn HostKeyVerifier>,
    prompter: Arc<dyn AuthPrompter>,
) -> Result<Connected> {
    let hops = match cfg.proxy_jump.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => parse_jumps(s)?,
        _ => Vec::new(),
    };

    let mut warnings = Vec::new();
    if cfg.legacy_algorithms {
        warnings.push(if cfg!(feature = "legacy") {
            t!(CATALOG, "session.legacy_on")
        } else {
            t!(CATALOG, "session.legacy_missing")
        });
    }
    if cfg.forward_agent {
        warnings.push(if cfg!(any(unix, windows)) {
            t!(CATALOG, "session.agent_on")
        } else {
            t!(CATALOG, "session.agent_unsupported")
        });
    }

    if cfg.forward_x11 {
        warnings.push(if !X11_SUPPORTED {
            t!(CATALOG, "session.x11_unsupported")
        } else if cfg.x11_untrusted {
            t!(CATALOG, "session.x11_on_untrusted")
        } else {
            t!(CATALOG, "session.x11_on")
        });
    }

    // Cada salto se conecta con los datos de la sesión (mismo verificador y prompter,
    // mismas credenciales salvo el usuario si el salto trae uno); sin sesiones guardadas.
    let mut jumps: Vec<Handle<Handler>> = Vec::new();
    for hop in &hops {
        let hop_cfg = SessionConfig {
            host: hop.host.clone(),
            port: hop.port,
            user: hop.user.clone().or_else(|| cfg.user.clone()),
            proxy_jump: None,
            forwards: Vec::new(),
            forward_agent: false,
            forward_x11: false,
            ..cfg.clone()
        };
        let (handle, _) = match jumps.last() {
            None => {
                let stream = tcp(&hop_cfg).await?;
                handshake(&hop_cfg, stream, &verifier, &prompter, &mut warnings).await?
            }
            Some(prev) => {
                let stream = through(prev, &hop_cfg).await?;
                handshake(&hop_cfg, stream, &verifier, &prompter, &mut warnings).await?
            }
        };
        jumps.push(handle);
    }

    let (handle, info) = match jumps.last() {
        None => {
            let stream = tcp(cfg).await?;
            handshake(cfg, stream, &verifier, &prompter, &mut warnings).await?
        }
        Some(prev) => {
            let stream = through(prev, cfg).await?;
            handshake(cfg, stream, &verifier, &prompter, &mut warnings).await?
        }
    };
    Ok(Connected {
        handle,
        info,
        warnings,
        jumps,
    })
}

fn timeout_of(cfg: &SessionConfig) -> Duration {
    Duration::from_secs(cfg.connect_timeout_secs.max(1))
}

fn timed_out(cfg: &SessionConfig) -> Error {
    Error::Network(t!(
        CATALOG,
        "session.connect_timeout",
        secs = timeout_of(cfg).as_secs(),
        host = cfg.host,
        port = cfg.port
    ))
}

async fn tcp(cfg: &SessionConfig) -> Result<tokio::net::TcpStream> {
    // Solo el primer TCP de la cadena pasa por `proxy` (los demás saltos van por `through`).
    if let Some(spec) = cfg.proxy.as_deref().filter(|s| !s.trim().is_empty()) {
        return crate::proxy::connect(spec.trim(), &cfg.host, cfg.port, timeout_of(cfg)).await;
    }
    let s = tokio::time::timeout(
        timeout_of(cfg),
        tokio::net::TcpStream::connect((cfg.host.as_str(), cfg.port)),
    )
    .await
    .map_err(|_| timed_out(cfg))?
    .map_err(|e| Error::Network(format!("{}:{}: {e}", cfg.host, cfg.port)))?;
    // Con Nagle, cada petición pequeña de SFTP espera al ACK retardado del servidor (~40 ms).
    let _ = s.set_nodelay(true);
    Ok(s)
}

/// Canal `direct-tcpip` desde `via` hacia `cfg.host:cfg.port`, como flujo para el SSH interno.
async fn through(
    via: &Handle<Handler>,
    cfg: &SessionConfig,
) -> Result<russh::ChannelStream<client::Msg>> {
    let ch = tokio::time::timeout(
        timeout_of(cfg),
        via.channel_open_direct_tcpip(cfg.host.clone(), cfg.port.into(), "127.0.0.1", 0),
    )
    .await
    .map_err(|_| timed_out(cfg))?
    .map_err(|e| {
        Error::Network(t!(
            CATALOG,
            "session.hop_failed",
            host = cfg.host,
            port = cfg.port,
            e = e
        ))
    })?;
    Ok(ch.into_stream())
}

/// Handshake SSH sobre `stream`, verificación de la clave de `cfg.host:cfg.port` y autenticación.
async fn handshake<R>(
    cfg: &SessionConfig,
    stream: R,
    verifier: &Arc<dyn HostKeyVerifier>,
    prompter: &Arc<dyn AuthPrompter>,
    warnings: &mut Vec<String>,
) -> Result<(Handle<Handler>, Arc<Info>)>
where
    R: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let user = cfg
        .user
        .clone()
        .or_else(default_user)
        .ok_or_else(|| Error::Other(t!(CATALOG, "session.no_user")))?;

    let mut policy = AlgorithmPolicy::for_session(cfg);
    policy.prefer_known(&verifier.known_algorithms(&cfg.host, cfg.port));
    let (preferred, skipped): (Preferred, _) = policy.to_preferred();
    debug_assert!(skipped.is_empty(), "russh no conoce: {skipped:?}");
    let config = Arc::new(client::Config {
        preferred,
        keepalive_interval: cfg
            .keepalive_secs
            .filter(|s| *s > 0)
            .map(Duration::from_secs),
        keepalive_max: cfg.keepalive_max as usize,
        ..Default::default()
    });

    let rejected = Arc::new(AtomicBool::new(false));
    let in_dialog = Arc::new(AtomicBool::new(false));
    let info = Arc::new(Info::default());
    info.require_strict
        .store(cfg.require_strict_kex, Ordering::SeqCst);
    info.agent.store(
        cfg.forward_agent && cfg!(any(unix, windows)),
        Ordering::SeqCst,
    );
    info.x11_wanted
        .store(cfg.forward_x11 && X11_SUPPORTED, Ordering::SeqCst);
    info.x11_untrusted
        .store(cfg.x11_untrusted, Ordering::SeqCst);
    let handler = Handler {
        verifier: verifier.clone(),
        host: cfg.host.clone(),
        port: cfg.port,
        rejected: rejected.clone(),
        in_dialog: in_dialog.clone(),
        info: info.clone(),
    };

    let timeout = timeout_of(cfg);
    // El plazo cubre el handshake, pero no mientras el usuario decide sobre la clave
    // de host (`in_dialog`): vencido el plazo con el diálogo abierto se espera sin límite.
    let hs = client::connect_stream(config, stream, handler);
    tokio::pin!(hs);
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    let mut expired = false;
    let res = loop {
        tokio::select! {
            r = &mut hs => break r,
            () = &mut deadline, if !expired => {
                if !in_dialog.load(Ordering::SeqCst) {
                    return Err(timed_out(cfg));
                }
                expired = true;
            }
        }
    };
    let strict_err = || {
        Error::Negotiation(
            "el servidor no anunció strict KEX (kex-strict-s-v00@openssh.com): \
             vulnerable a Terrapin; conexión abortada por require_strict_kex"
                .into(),
        )
    };
    let mut handle = match res {
        Ok(h) => h,
        Err(_) if info.strict_failed() => return Err(strict_err()),
        Err(e) => return Err(classify(e, rejected.load(Ordering::SeqCst))),
    };
    if info.strict_failed() {
        return Err(strict_err());
    }

    for w in info
        .kex_warnings
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain(..)
    {
        warnings.push(format!("{}:{}: {w}", cfg.host, cfg.port));
    }

    crate::auth::authenticate(
        &mut handle,
        cfg,
        &user,
        prompter.as_ref(),
        &rejected,
        warnings,
    )
    .await?;
    Ok((handle, info))
}

/// Órdenes de `ShellWriter` hacia la tarea escritora del canal.
pub(crate) enum ShellCmd {
    Data(Vec<u8>),
    Resize(u16, u16),
}

fn net(e: russh::Error) -> Error {
    classify(e, false)
}

fn io_err(what: &str, e: std::io::Error) -> Error {
    Error::Other(format!("{what}: {e}"))
}

fn signal_name(s: &russh::Sig) -> String {
    match s {
        russh::Sig::Custom(c) => c.clone(),
        other => format!("{other:?}"),
    }
}

/// Espera el `Success`/`Failure` de la última petición del canal (10 s).
async fn wait_reply(channel: &mut russh::Channel<client::Msg>) -> bool {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => return true,
                Some(ChannelMsg::Failure) | None => return false,
                Some(_) => {}
            }
        }
    })
    .await
    .unwrap_or(false)
}

/// Pide `x11-req` con una cookie falsa; si el servidor acepta, queda anotado para atender los canales.
async fn request_x11(channel: &mut russh::Channel<client::Msg>, info: &Arc<Info>) -> Result<()> {
    let display = std::env::var("DISPLAY").unwrap_or_default();
    let Some(d) = crate::x11::parse_display(&display) else {
        info.runtime_warning(t!(
            CATALOG,
            "session.x11_bad_display",
            display = format!("{display:?}")
        ));
        return Ok(());
    };
    let fake = crate::x11::fake_cookie();
    let untrusted = info.x11_untrusted.load(Ordering::SeqCst);
    // Se cuenta desde antes de generar la cookie, para vencer siempre antes que ella.
    let expires = untrusted.then(|| Instant::now() + crate::x11::UNTRUSTED_TIMEOUT);
    let Ok(real) = crate::x11::cookie_for(untrusted, "xauth", &display).await else {
        info.runtime_warning(t!(CATALOG, "session.x11_untrusted_failed"));
        return Ok(());
    };
    if real.is_none() {
        info.runtime_warning(t!(CATALOG, "session.x11_no_cookie"));
    }
    channel
        .request_x11(
            true,
            false,
            crate::x11::PROTO,
            crate::x11::hex(&fake),
            d.screen,
        )
        .await
        .map_err(net)?;
    if wait_reply(channel).await {
        let mut grant = info.x11.lock().unwrap_or_else(PoisonError::into_inner);
        // Otro shell de la misma conexión no alarga el plazo (como OpenSSH).
        let expires = grant.as_ref().and_then(|g| g.expires).or(expires);
        *grant = Some(X11Grant {
            expires,
            fake,
            real,
            target: d.target,
        });
    } else {
        info.runtime_warning(t!(CATALOG, "session.x11_rejected"));
    }
    Ok(())
}

pub(crate) async fn open_shell(
    handle: &Handle<Handler>,
    info: &Arc<Info>,
    term: &str,
    cols: u16,
    rows: u16,
) -> Result<(ShellWriter, ShellReader)> {
    let mut channel = handle.channel_open_session().await.map_err(net)?;
    if info.agent.load(Ordering::SeqCst) {
        channel.agent_forward(true).await.map_err(net)?;
        // La respuesta llega antes que cualquier otro mensaje del canal: así el flag
        // queda fijado antes de que el servidor pueda abrir canales de agente.
        let granted = wait_reply(&mut channel).await;
        info.agent_granted.store(granted, Ordering::SeqCst);
    }
    if info.x11_wanted.load(Ordering::SeqCst) {
        request_x11(&mut channel, info).await?;
    }
    channel
        .request_pty(true, term, cols.into(), rows.into(), 0, 0, &[])
        .await
        .map_err(net)?;
    channel.request_shell(true).await.map_err(net)?;

    // Escritura y lectura independientes: el lector drena siempre a russh, así que
    // ninguna de las dos puede dejar a la otra (ni a la conexión) bloqueada.
    let (mut read_half, write_half) = channel.split();
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<ShellCmd>(WRITE_QUEUE);
    let (ev_tx, ev_rx) = mpsc::unbounded_channel::<ShellEvent>();
    let queued = Arc::new(AtomicUsize::new(0));

    tokio::spawn(async move {
        while let Some(cmd) = cmd_rx.recv().await {
            let r = match cmd {
                ShellCmd::Data(d) => write_half.data_bytes(d).await,
                ShellCmd::Resize(c, r) => write_half.window_change(c.into(), r.into(), 0, 0).await,
            };
            if r.is_err() {
                break; // al soltar `cmd_rx`, `ShellWriter` devuelve error de red
            }
        }
    });

    let info = info.clone();
    let pending = queued.clone();
    tokio::spawn(async move {
        let mut exited = false;
        let last = loop {
            let ev = match read_half.wait().await {
                // stderr: con PTY normalmente no aparece; se muestra igualmente.
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    if pending.fetch_add(data.len(), Ordering::SeqCst) + data.len()
                        > MAX_QUEUED_BYTES
                    {
                        break ShellEvent::Lost(t!(CATALOG, "session.buffer_overflow"));
                    }
                    ShellEvent::Data(data.to_vec())
                }
                Some(ChannelMsg::ExitStatus { exit_status }) => {
                    exited = true;
                    ShellEvent::ExitStatus(exit_status)
                }
                Some(ChannelMsg::ExitSignal {
                    signal_name: s,
                    core_dumped,
                    ..
                }) => {
                    exited = true;
                    ShellEvent::ExitSignal {
                        signal: signal_name(&s),
                        core_dumped,
                    }
                }
                Some(ChannelMsg::Close) | None if exited => break ShellEvent::Closed,
                Some(ChannelMsg::Close) => {
                    break ShellEvent::Lost(
                        info.lost()
                            .unwrap_or_else(|| t!(CATALOG, "session.closed_no_status")),
                    );
                }
                None => {
                    break ShellEvent::Lost(
                        info.lost()
                            .unwrap_or_else(|| t!(CATALOG, "session.connection_lost_server")),
                    );
                }
                Some(_) => continue,
            };
            if ev_tx.send(ev).is_err() {
                return;
            }
        };
        let _ = ev_tx.send(last);
    });

    Ok((
        ShellWriter { tx: cmd_tx },
        ShellReader { rx: ev_rx, queued },
    ))
}

pub(crate) async fn exec_stream<I, O, E>(
    handle: &Handle<Handler>,
    info: &Info,
    command: &str,
    mut stdin: I,
    mut stdout: O,
    mut stderr: E,
) -> Result<ExecStatus>
where
    I: AsyncRead + Unpin,
    O: AsyncWrite + Unpin,
    E: AsyncWrite + Unpin,
{
    let channel = handle.channel_open_session().await.map_err(net)?;
    channel.exec(true, command).await.map_err(net)?;
    let (mut read_half, write_half) = channel.split();
    let mut writer = write_half.make_writer();

    // stdin y salida avanzan a la vez; el EOF se envía al agotarse stdin.
    let sending = async {
        tokio::io::copy(&mut stdin, &mut writer)
            .await
            .map_err(|e| io_err("stdin", e))?;
        write_half.eof().await.map_err(net)
    };
    tokio::pin!(sending);
    let mut sent = false;
    let mut status = ExecStatus::default();
    loop {
        tokio::select! {
            r = &mut sending, if !sent => {
                sent = true;
                r?;
            }
            msg = read_half.wait() => match msg {
                Some(ChannelMsg::Data { data }) => {
                    stdout.write_all(&data).await.map_err(|e| io_err("stdout", e))?;
                }
                Some(ChannelMsg::ExtendedData { data, ext: 1 }) => {
                    stderr.write_all(&data).await.map_err(|e| io_err("stderr", e))?;
                }
                Some(ChannelMsg::ExitStatus { exit_status }) => status.exit_status = Some(exit_status),
                Some(ChannelMsg::ExitSignal { signal_name: s, .. }) => {
                    status.exit_signal = Some(signal_name(&s));
                }
                Some(ChannelMsg::Failure) => {
                    return Err(Error::Other(t!(CATALOG, "session.exec_rejected")));
                }
                Some(ChannelMsg::Close) | None => break,
                Some(_) => {}
            }
        }
    }
    stdout.flush().await.map_err(|e| io_err("stdout", e))?;
    stderr.flush().await.map_err(|e| io_err("stderr", e))?;
    if status.exit_status.is_none() && status.exit_signal.is_none() {
        return Err(Error::Network(t!(
            CATALOG,
            "session.closed_no_signal",
            why = info
                .lost()
                .unwrap_or_else(|| t!(CATALOG, "session.connection_lost"))
        )));
    }
    Ok(status)
}

pub(crate) enum Req<'a> {
    Subsystem(&'a str),
    Exec(&'a str),
}

/// Canal con subsistema o `exec` como flujo de bytes. El estado de salida queda en
/// `ChannelStream::exit_status`; stderr (datos extendidos) se descarta para no
/// mezclarlo con el protocolo que viaja por stdout.
pub(crate) async fn open_channel_stream(
    handle: &Handle<Handler>,
    req: Req<'_>,
) -> Result<crate::ChannelStream> {
    let channel = handle.channel_open_session().await.map_err(net)?;
    match req {
        Req::Subsystem(n) => channel.request_subsystem(true, n).await,
        Req::Exec(c) => channel.exec(true, c).await,
    }
    .map_err(net)?;
    let (mut read_half, write_half) = channel.split();
    // Esperar la respuesta a la petición antes de entregar el flujo.
    loop {
        match read_half.wait().await {
            Some(ChannelMsg::Success) => break,
            Some(ChannelMsg::Failure) => {
                return Err(Error::Other(t!(CATALOG, "session.channel_rejected")));
            }
            Some(ChannelMsg::Close) | None => {
                return Err(Error::Network(t!(CATALOG, "session.channel_closed_early")));
            }
            Some(_) => {}
        }
    }

    Ok(pump(read_half, write_half))
}

/// Canal `direct-tcpip` hacia `host:port` desde `handle`, como flujo de bytes.
pub(crate) async fn open_tcpip(
    handle: &Handle<Handler>,
    host: &str,
    port: u16,
) -> Result<crate::ChannelStream> {
    let channel = handle
        .channel_open_direct_tcpip(host, port.into(), "127.0.0.1", 0)
        .await
        .map_err(|e| {
            Error::Network(t!(
                CATALOG,
                "session.open_failed",
                host = host,
                port = port,
                e = e
            ))
        })?;
    let (read_half, write_half) = channel.split();
    Ok(pump(read_half, write_half))
}

/// Bombea un canal abierto hacia un `duplex` (flujo de bytes `Sync`, que necesita la capa RDP).
fn pump(
    mut read_half: russh::ChannelReadHalf,
    write_half: russh::ChannelWriteHalf<client::Msg>,
) -> crate::ChannelStream {
    let exit = Arc::new(Mutex::new(None));
    let (user_end, pump_end) = tokio::io::duplex(64 * 1024);
    let (mut from_user, mut to_user) = tokio::io::split(pump_end);
    let mut writer = write_half.make_writer();
    tokio::spawn(async move {
        let _ = tokio::io::copy(&mut from_user, &mut writer).await;
        let _ = write_half.eof().await;
    });
    let status = exit.clone();
    tokio::spawn(async move {
        loop {
            match read_half.wait().await {
                Some(ChannelMsg::Data { data }) => {
                    if to_user.write_all(&data).await.is_err() {
                        break;
                    }
                }
                Some(ChannelMsg::ExitStatus { exit_status }) => {
                    *status.lock().unwrap_or_else(PoisonError::into_inner) = Some(exit_status);
                }
                Some(ChannelMsg::Close) | None => break,
                Some(_) => {}
            }
        }
        // El estado de salida ya está guardado cuando el lector ve el EOF.
        let _ = to_user.shutdown().await;
    });
    crate::ChannelStream {
        inner: Box::pin(user_end),
        exit,
    }
}

#[cfg(test)]
mod jump_tests {
    use super::{Hop, parse_jumps};

    fn hop(user: Option<&str>, host: &str, port: u16) -> Hop {
        Hop {
            user: user.map(Into::into),
            host: host.into(),
            port,
        }
    }

    #[test]
    fn parsea_lista_de_saltos() {
        let got = parse_jumps("a@bastion:2200, interno ,[::1]:23,u@[fe80::1]").expect("válido");
        assert_eq!(
            got,
            [
                hop(Some("a"), "bastion", 2200),
                hop(None, "interno", 22),
                hop(None, "::1", 23),
                hop(Some("u"), "fe80::1", 22),
            ]
        );
    }

    #[test]
    fn rechaza_saltos_mal_formados() {
        for bad in ["", "@host", "host:xx", "host:99999", "[::1", ",a", "a,,b"] {
            assert!(parse_jumps(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn canal_x11_no_pedido_se_rechaza_y_el_tope_se_respeta() {
        let info = super::Info::default();
        assert!(info.x11_acquire().is_none(), "sin x11-req concedido");
        *info.x11.lock().unwrap() = Some(super::X11Grant {
            fake: vec![1; 16],
            real: None,
            target: crate::x11::Target::Tcp("localhost".into(), 6000),
            expires: None,
        });
        for _ in 0..crate::x11::MAX_X11_CHANNELS {
            assert!(info.x11_acquire().is_some());
        }
        assert!(info.x11_acquire().is_none(), "tope de canales");
        info.x11_release();
        assert!(info.x11_acquire().is_some());
        // Modo no confiable vencido: ni un canal nuevo.
        info.x11_release();
        info.x11.lock().unwrap().as_mut().unwrap().expires = Some(std::time::Instant::now());
        assert!(info.x11_acquire().is_none(), "plazo vencido");
    }
}
