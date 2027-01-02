//! Definición de la línea de órdenes (la usa también `xtask` para man y completions).

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use friki_core::config::{self, Forward, SessionConfig};

#[derive(Debug, Parser)]
#[command(name = "friki", version, about = "Cliente SSH de terminal")]
pub struct Cli {
    /// Sin subcomando abre la TUI con el selector de sesiones.
    #[command(subcommand)]
    pub command: Option<Command>,
    /// Idioma de la interfaz (por defecto, `language` de config.toml o el del sistema).
    #[arg(long, global = true, value_name = "es|en", value_parser = ["es", "en"])]
    pub lang: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Abre una sesión interactiva en la TUI.
    Ssh(SshArgs),
    /// Ejecuta un comando remoto sin TUI y devuelve su estado.
    Exec(ExecArgs),
    /// Gestiona las sesiones guardadas.
    Sessions {
        #[command(subcommand)]
        action: SessionsAction,
    },
    /// Gestiona el fichero known_hosts propio.
    KnownHosts {
        #[command(subcommand)]
        action: KnownHostsAction,
    },
    /// Genera un par de claves Ed25519.
    Keygen(KeygenArgs),
    /// Mantiene redirecciones de puertos (-L/-R/-D) sin TUI hasta Ctrl+C.
    Fwd(FwdArgs),
    /// Lista un directorio remoto por SFTP: `destino:ruta`.
    Ls(LsArgs),
    /// Descarga `destino:ruta` por SFTP.
    Get(GetArgs),
    /// Sube ficheros a `destino:ruta` por SFTP.
    Put(PutArgs),
    /// Copia estilo scp entre local y `destino:ruta` (SFTP; `--scp` fuerza SCP).
    Cp(CpArgs),
    /// Sincroniza una carpeta local con una remota por SFTP.
    Sync(SyncArgs),
    /// FTP y FTPS.
    Ftp {
        #[command(subcommand)]
        action: FtpAction,
    },
    /// Instala una clave pública en `~/.ssh/authorized_keys` (como ssh-copy-id).
    PubkeyInstall(PubkeyArgs),
    /// Ejecuta un script Rhai sin TUI sobre una sesión SSH.
    Script(ScriptArgs),
    /// Abre un puerto serie en la TUI, o con `list` lista los disponibles.
    Serial(SerialArgs),
    /// Abre una sesión Telnet en la TUI.
    Telnet(TelnetArgs),
    /// Abre un shell local (o la orden dada) en la TUI.
    Shell(ShellArgs),
    /// Sirve un directorio por TFTP (firmware y configuraciones para equipos de red).
    TftpServer(TftpServerArgs),
}

/// Separa `a:b:c` en los `:` fuera de corchetes; los corchetes (IPv6) se quitan.
fn split_colon(s: &str) -> Option<Vec<String>> {
    let (mut out, mut cur, mut in_br) = (Vec::new(), String::new(), false);
    for c in s.chars() {
        match c {
            '[' if !in_br && cur.is_empty() => in_br = true,
            ']' if in_br => in_br = false,
            ':' if !in_br => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    (!in_br).then(|| {
        out.push(cur);
        out
    })
}

fn port(s: &str) -> Result<u16, String> {
    s.parse()
        .map_err(|_| friki_i18n::t!(crate::i18n::CATALOG, "msg.invalid_port", value = s))
}

/// `[bind:]puerto:host:puerto_host` (OpenSSH). Devuelve (bind, puerto, host, puerto_host).
fn parse_spec(s: &str) -> Result<(String, u16, String, u16), String> {
    let err = || friki_i18n::t!(crate::i18n::CATALOG, "msg.expected_forward_spec", spec = s);
    let t = split_colon(s).ok_or_else(err)?;
    let (bind, rest) = match t.as_slice() {
        [_, _, _] => (String::new(), &t[..]),
        [b, rest @ ..] if rest.len() == 3 => (b.clone(), rest),
        _ => return Err(err()),
    };
    if rest[1].is_empty() {
        return Err(err());
    }
    Ok((bind, port(&rest[0])?, rest[1].clone(), port(&rest[2])?))
}

pub fn parse_local(s: &str) -> Result<Forward, String> {
    let (bind, port, host, host_port) = parse_spec(s)?;
    Ok(Forward::Local {
        bind,
        port,
        host,
        host_port,
    })
}

pub fn parse_remote(s: &str) -> Result<Forward, String> {
    let (bind, port, host, host_port) = parse_spec(s)?;
    Ok(Forward::Remote {
        bind,
        port,
        host,
        host_port,
    })
}

/// Etiqueta de juego de caracteres que entienda `friki-core` (validada al parsear).
fn parse_encoding(s: &str) -> Result<String, String> {
    if friki_core::config::charset_valido(s) {
        Ok(s.to_string())
    } else {
        Err(friki_i18n::t!(
            crate::i18n::CATALOG,
            "msg.unsupported_charset",
            label = s
        ))
    }
}

/// `[bind:]puerto` (SOCKS5).
pub fn parse_dynamic(s: &str) -> Result<Forward, String> {
    let err = || friki_i18n::t!(crate::i18n::CATALOG, "msg.expected_dynamic_spec", spec = s);
    match split_colon(s).ok_or_else(err)?.as_slice() {
        [p] => Ok(Forward::Dynamic {
            bind: String::new(),
            port: port(p)?,
        }),
        [b, p] => Ok(Forward::Dynamic {
            bind: b.clone(),
            port: port(p)?,
        }),
        _ => Err(err()),
    }
}

/// `[user@]host[:port][,…]`; cada salto debe ser un destino válido.
pub fn parse_jump(s: &str) -> Result<String, String> {
    if s.split(',')
        .any(|hop| config::resolve_target(&[], hop).is_none())
    {
        return Err(friki_i18n::t!(
            crate::i18n::CATALOG,
            "msg.expected_jump_spec",
            spec = s
        ));
    }
    Ok(s.to_string())
}

/// `http://host:puerto` o `socks5://host:puerto` (misma validación que al cargar la sesión).
pub fn parse_proxy(s: &str) -> Result<String, String> {
    config::parse_proxy(s).map(|_| s.to_string())
}

/// Opciones de conexión comunes a `ssh`, `exec`, `fwd`, transferencias y `script`.
#[derive(Debug, Clone, clap::Args)]
pub struct ConnArgs {
    /// Puerto (sobrescribe el de la sesión).
    #[arg(short, long)]
    pub port: Option<u16>,
    /// Usuario (sobrescribe el de la sesión).
    #[arg(short = 'l', long = "user")]
    pub user: Option<String>,
    /// Fichero de clave privada; repetible.
    #[arg(short, long = "identity")]
    pub identity: Vec<PathBuf>,
    /// Permite algoritmos heredados (requiere compilar con la feature `legacy`).
    #[arg(long)]
    pub legacy_algorithms: bool,
    /// Saltos ProxyJump: `[user@]host[:port][,…]`.
    #[arg(short = 'J', long = "jump", value_parser = parse_jump)]
    pub jump: Option<String>,
    /// Proxy de salida para el primer TCP: `http://host:puerto` (CONNECT) o `socks5://host:puerto`.
    /// Sin credenciales. Con `--jump` se aplica al primer salto.
    #[arg(long, value_name = "URL", value_parser = parse_proxy)]
    pub proxy: Option<String>,
    /// Redirección local `[bind:]puerto:host:puerto_host`; repetible.
    #[arg(short = 'L', value_name = "REDIR", value_parser = parse_local)]
    pub fwd_local: Vec<Forward>,
    /// Redirección remota `[bind:]puerto:host:puerto_host`; repetible.
    #[arg(short = 'R', value_name = "REDIR", value_parser = parse_remote)]
    pub fwd_remote: Vec<Forward>,
    /// Proxy SOCKS5 dinámico `[bind:]puerto`; repetible.
    #[arg(short = 'D', value_name = "REDIR", value_parser = parse_dynamic)]
    pub fwd_dynamic: Vec<Forward>,
    /// Reenvía el agente SSH al remoto.
    #[arg(short = 'A', long = "forward-agent")]
    pub forward_agent: bool,
    /// Reenvía X11 (confiable, como `ssh -Y`): el remoto podrá ver tu pantalla y teclado.
    #[arg(short = 'X', long = "forward-x11")]
    pub forward_x11: bool,
    /// Reenvía X11 en modo no confiable (como `ssh -X`): restringido y caduca a los 20 minutos.
    #[arg(long)]
    pub x11_untrusted: bool,
    /// Aborta si el servidor no anuncia strict KEX (Terrapin).
    #[arg(long)]
    pub require_strict_kex: bool,
    /// Módulo PKCS#11 de la smartcard/HSM (requiere compilar con `pkcs11`).
    #[arg(long, value_name = "LIB")]
    pub pkcs11: Option<PathBuf>,
    /// Autenticación GSSAPI/Kerberos (requiere compilar con `gssapi`).
    #[arg(long)]
    pub gssapi: bool,
    /// Delega las credenciales Kerberos al servidor (con --gssapi).
    #[arg(long)]
    pub gssapi_delegate: bool,
    /// Segundos máximos para conectar y autenticar (sobrescribe el de la sesión).
    #[arg(long, value_name = "SEG", value_parser = clap::value_parser!(u64).range(1..))]
    pub connect_timeout: Option<u64>,
    /// Segundos sin tráfico antes de enviar un keepalive; 0 lo desactiva (como ServerAliveInterval).
    #[arg(long, value_name = "SEG")]
    pub keepalive: Option<u64>,
    /// Keepalives sin respuesta tras los que se cierra la conexión (como ServerAliveCountMax).
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    pub keepalive_max: Option<u32>,
    /// Intentos de reconexión automática si se pierde la conexión (0 = desactivada). Solo en `ssh`.
    #[arg(long, value_name = "N")]
    pub reconnect: Option<u32>,
    /// Juego de caracteres del remoto (etiqueta WHATWG: `iso-8859-1`, `shift_jis`, `koi8-r`...).
    #[arg(long, value_name = "ETIQUETA", value_parser = parse_encoding)]
    pub encoding: Option<String>,
}

impl ConnArgs {
    pub fn apply(self, cfg: &mut SessionConfig) {
        if let Some(port) = self.port {
            cfg.port = port;
        }
        if let Some(user) = self.user {
            cfg.user = Some(user);
        }
        cfg.identity_files.extend(self.identity);
        if self.legacy_algorithms {
            cfg.legacy_algorithms = true;
        }
        if self.jump.is_some() {
            cfg.proxy_jump = self.jump;
        }
        if self.proxy.is_some() {
            cfg.proxy = self.proxy;
        }
        cfg.forwards.extend(self.fwd_local);
        cfg.forwards.extend(self.fwd_remote);
        cfg.forwards.extend(self.fwd_dynamic);
        if let Some(t) = self.connect_timeout {
            cfg.connect_timeout_secs = t;
        }
        if let Some(k) = self.keepalive {
            cfg.keepalive_secs = Some(k);
        }
        if let Some(m) = self.keepalive_max {
            cfg.keepalive_max = m;
        }
        if let Some(r) = self.reconnect {
            cfg.reconnect_attempts = r;
        }
        if let Some(e) = self.encoding {
            cfg.encoding = e;
        }
        cfg.forward_agent |= self.forward_agent;
        cfg.forward_x11 |= self.forward_x11 || self.x11_untrusted;
        cfg.x11_untrusted |= self.x11_untrusted;
        cfg.require_strict_kex |= self.require_strict_kex;
        if self.pkcs11.is_some() {
            cfg.pkcs11_provider = self.pkcs11;
        }
        cfg.gssapi |= self.gssapi;
        cfg.gssapi_delegate |= self.gssapi_delegate;
    }
}

#[derive(Debug, clap::Args)]
pub struct SshArgs {
    /// Sesión guardada o `[user@]host[:port]`.
    pub target: String,
    #[command(flatten)]
    pub conn: ConnArgs,
}

#[derive(Debug, clap::Args)]
pub struct ExecArgs {
    /// Sesión guardada o `[user@]host[:port]`.
    pub target: String,
    #[command(flatten)]
    pub conn: ConnArgs,
    /// Comando remoto; se une con espacios.
    #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
    pub command: Vec<String>,
    /// Imprime `{"stdout","stderr","exit_status","exit_signal"}` en vez de la salida cruda.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Subcommand)]
pub enum SessionsAction {
    /// Lista las sesiones guardadas.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Guarda una sesión nueva.
    Add {
        name: String,
        /// `[user@]host[:port]`.
        target: String,
    },
    /// Importa los bloques `Host` concretos de un `ssh_config`.
    ImportSshConfig {
        /// Por defecto `~/.ssh/config`.
        path: Option<PathBuf>,
        /// Sobrescribe sesiones con el mismo nombre.
        #[arg(long)]
        force: bool,
    },
    /// Importa sesiones de PuTTY, SecureCRT o ficheros .rdp de Escritorio remoto (sin sobrescribir las existentes).
    Import {
        /// Herramienta de origen.
        #[arg(long, value_parser = ["putty", "securecrt", "rdp", "mremoteng", "remmina"])]
        from: String,
        /// PuTTY: fichero `.reg` exportado. SecureCRT: carpeta `Sessions`. rdp: un fichero `.rdp` o una carpeta con ellos. mRemoteNG: `confCons.xml`. Remmina: fichero `.remmina` o carpeta.
        path: PathBuf,
        /// Lista lo que se importaría sin guardar nada.
        #[arg(long)]
        dry_run: bool,
    },
    /// Escribe las sesiones SSH como bloques `Host` de `ssh_config` (sin secretos).
    ExportSshConfig {
        /// Fichero de salida; por defecto, la salida estándar.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Permite sobrescribir el fichero de salida si ya existe (p. ej. `~/.ssh/config`).
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum KnownHostsAction {
    /// Añade las entradas de un known_hosts de OpenSSH sin duplicar las existentes.
    Import {
        /// Por defecto `~/.ssh/known_hosts`.
        path: Option<PathBuf>,
    },
    /// Retira las claves guardadas de un host (p. ej. tras reinstalarlo); pide confirmación.
    Remove {
        /// Nombre o IP tal como se usa al conectar.
        host: String,
        #[arg(short, long, default_value_t = 22)]
        port: u16,
    },
}

#[derive(Debug, clap::Args)]
pub struct KeygenArgs {
    /// Ruta de la clave privada (por defecto `~/.ssh/id_ed25519`).
    #[arg(short, long)]
    pub file: Option<PathBuf>,
    /// Comentario de la clave pública.
    #[arg(short = 'C', long, default_value = "FrikiTerm")]
    pub comment: String,
    /// No pedir passphrase.
    #[arg(long)]
    pub no_passphrase: bool,
}

#[derive(Debug, clap::Args)]
pub struct FwdArgs {
    /// Sesión guardada o `[user@]host[:port]`.
    pub target: String,
    #[command(flatten)]
    pub conn: ConnArgs,
}

#[derive(Debug, clap::Args)]
pub struct LsArgs {
    /// `destino:ruta` (ruta vacía = directorio personal).
    pub remote: String,
    #[command(flatten)]
    pub conn: ConnArgs,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, clap::Args)]
pub struct GetArgs {
    /// `destino:ruta`.
    pub remote: String,
    /// Fichero o directorio local (por defecto, el directorio actual).
    pub local: Option<PathBuf>,
    /// Descarga directorios completos.
    #[arg(short = 'r', long)]
    pub recursive: bool,
    #[command(flatten)]
    pub conn: ConnArgs,
    /// Eventos de progreso como JSON (uno por línea) en stdout.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, clap::Args)]
pub struct PutArgs {
    /// Ficheros locales seguidos de `destino:ruta`.
    #[arg(required = true, num_args = 2..)]
    pub paths: Vec<String>,
    #[arg(short = 'r', long)]
    pub recursive: bool,
    #[command(flatten)]
    pub conn: ConnArgs,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, clap::Args)]
pub struct CpArgs {
    /// Orígenes y destino; exactamente un lado es `destino:ruta`.
    #[arg(required = true, num_args = 2..)]
    pub paths: Vec<String>,
    #[arg(short = 'r', long)]
    pub recursive: bool,
    /// Usa el protocolo SCP en vez de SFTP.
    #[arg(long)]
    pub scp: bool,
    #[command(flatten)]
    pub conn: ConnArgs,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, clap::Args)]
pub struct SyncArgs {
    /// Directorio local.
    pub local: PathBuf,
    /// `destino:ruta` del directorio remoto.
    pub remote: String,
    /// Remoto a local.
    #[arg(long, conflicts_with = "both")]
    pub down: bool,
    /// En ambos sentidos (gana la fecha más reciente).
    #[arg(long)]
    pub both: bool,
    /// Borra en el destino lo que no está en el origen.
    #[arg(long)]
    pub delete: bool,
    /// Solo ficheros que cumplan el glob; repetible.
    #[arg(long)]
    pub include: Vec<String>,
    /// Ignora lo que cumpla el glob; repetible.
    #[arg(long)]
    pub exclude: Vec<String>,
    /// Imprime el plan y no cambia nada.
    #[arg(long)]
    pub dry_run: bool,
    /// No pedir confirmación con más de 20 borrados.
    #[arg(long)]
    pub yes: bool,
    #[command(flatten)]
    pub conn: ConnArgs,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Subcommand)]
pub enum FtpAction {
    /// Lista un directorio.
    Ls {
        #[command(flatten)]
        ftp: FtpConn,
        /// Ruta remota.
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Descarga un fichero (o `-r` un directorio).
    Get {
        #[command(flatten)]
        ftp: FtpConn,
        remote: String,
        local: Option<PathBuf>,
        #[arg(short = 'r', long)]
        recursive: bool,
        #[arg(long)]
        json: bool,
    },
    /// Sube un fichero (o `-r` un directorio).
    Put {
        #[command(flatten)]
        ftp: FtpConn,
        local: PathBuf,
        /// Ruta remota (por defecto, el nombre del fichero).
        remote: Option<String>,
        #[arg(short = 'r', long)]
        recursive: bool,
        #[arg(long)]
        json: bool,
    },
}

/// Revocación de certificados TLS por CRL (opt-in; sin OCSP).
#[derive(Debug, Default, clap::Args)]
pub struct RevocationArgs {
    /// `soft`: rechaza lo revocado y avisa de lo que ninguna CRL cubre; `strict`: rechaza también eso.
    #[arg(long, value_parser = parse_revocation, requires = "crl")]
    pub revocation: Option<config::RevocationMode>,
    /// Fichero CRL (PEM o DER); repetible. Exige `--revocation`.
    #[arg(long, requires = "revocation")]
    pub crl: Vec<PathBuf>,
}

impl RevocationArgs {
    pub fn config(&self) -> config::TlsRevocation {
        config::TlsRevocation {
            mode: self.revocation.unwrap_or_default(),
            crl_files: self.crl.clone(),
        }
    }
}

fn parse_revocation(s: &str) -> Result<config::RevocationMode, String> {
    match s {
        "soft" => Ok(config::RevocationMode::Soft),
        "strict" => Ok(config::RevocationMode::Strict),
        _ => Err(friki_i18n::t!(
            crate::i18n::CATALOG,
            "msg.use_soft_or_strict"
        )),
    }
}

/// Conexión FTP. La contraseña va en `FRIKI_FTP_PASSWORD` o se pide por terminal.
#[derive(Debug, clap::Args)]
pub struct FtpConn {
    /// `host[:puerto]`.
    pub host: String,
    #[arg(short = 'u', long, default_value = "anonymous")]
    pub user: String,
    /// FTPS explícito (AUTH TLS).
    #[arg(long)]
    pub tls: bool,
    /// Permite usuario y contraseña en claro (sin `--tls`) para un usuario no anónimo.
    #[arg(long)]
    pub insecure_plaintext: bool,
    #[command(flatten)]
    pub revocation: RevocationArgs,
}

#[derive(Debug, clap::Args)]
pub struct PubkeyArgs {
    /// Sesión guardada o `[user@]host[:port]`.
    pub target: String,
    /// Clave pública a instalar (por defecto la primera de ~/.ssh/id_*.pub).
    #[arg(short = 'i', long = "identity")]
    pub pubkey: Option<PathBuf>,
    /// Clave privada para autenticarse; repetible.
    #[arg(short = 'I', long = "auth-identity")]
    pub auth_identity: Vec<PathBuf>,
    #[arg(short, long)]
    pub port: Option<u16>,
    #[arg(short = 'l', long = "user")]
    pub user: Option<String>,
    #[arg(short = 'J', long = "jump", value_parser = parse_jump)]
    pub jump: Option<String>,
    #[arg(long)]
    pub legacy_algorithms: bool,
    #[arg(long)]
    pub require_strict_kex: bool,
}

#[derive(Debug, clap::Args)]
pub struct ScriptArgs {
    /// Fichero `.rhai`.
    pub file: PathBuf,
    /// Sesión SSH sobre la que corre (sin ella, el script no tiene pantalla).
    #[arg(long)]
    pub target: Option<String>,
    /// Directorio que el script puede leer; repetible.
    #[arg(long)]
    pub allow_read: Vec<PathBuf>,
    /// Directorio donde el script puede escribir; repetible.
    #[arg(long)]
    pub allow_write: Vec<PathBuf>,
    /// Permite `crt.Session.Connect/Disconnect`.
    #[arg(long)]
    pub allow_connect: bool,
    #[command(flatten)]
    pub conn: ConnArgs,
    /// Argumentos del script (`crt.Arguments`), tras `--`.
    #[arg(last = true)]
    pub args: Vec<String>,
}

fn parse_parity(s: &str) -> Result<config::Parity, String> {
    match s {
        "none" => Ok(config::Parity::None),
        "odd" => Ok(config::Parity::Odd),
        "even" => Ok(config::Parity::Even),
        _ => Err(friki_i18n::t!(crate::i18n::CATALOG, "msg.parity_values")),
    }
}

fn parse_flow(s: &str) -> Result<config::FlowControl, String> {
    match s {
        "none" => Ok(config::FlowControl::None),
        "software" => Ok(config::FlowControl::Software),
        "hardware" => Ok(config::FlowControl::Hardware),
        _ => Err(friki_i18n::t!(crate::i18n::CATALOG, "msg.flow_values")),
    }
}

#[derive(Debug, clap::Args)]
pub struct SerialArgs {
    /// Dispositivo (`/dev/ttyUSB0`, `COM3`) o `list` para listar los puertos.
    // ponytail: un dispositivo llamado literalmente `list` se escribe `./list`.
    pub device: String,
    #[arg(short, long, default_value_t = 115_200)]
    pub baud: u32,
    #[arg(long, default_value_t = 8, value_parser = clap::value_parser!(u8).range(5..=8))]
    pub data_bits: u8,
    #[arg(long, default_value = "none", value_parser = parse_parity)]
    pub parity: config::Parity,
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=2))]
    pub stop_bits: u8,
    #[arg(long, default_value = "none", value_parser = parse_flow)]
    pub flow: config::FlowControl,
}

#[derive(Debug, clap::Args)]
pub struct TelnetArgs {
    /// `host[:puerto]` (23, o 992 con `--tls`).
    pub host: String,
    /// Telnet sobre TLS con verificación de certificado.
    #[arg(long)]
    pub tls: bool,
    #[command(flatten)]
    pub revocation: RevocationArgs,
}

#[derive(Debug, clap::Args)]
pub struct TftpServerArgs {
    /// Directorio servido; ninguna ruta puede salir de él.
    #[arg(long)]
    pub root: std::path::PathBuf,
    /// Dirección de escucha; para todas las interfaces, `0.0.0.0:69` explícito.
    #[arg(long, default_value = "127.0.0.1:6969")]
    pub bind: std::net::SocketAddr,
    /// Admite subidas (por defecto solo lectura).
    #[arg(long)]
    pub allow_write: bool,
    /// Con `--allow-write`, permite sustituir ficheros existentes.
    #[arg(long, requires = "allow_write")]
    pub overwrite: bool,
    /// Tamaño máximo de una subida, en bytes (por defecto 1 GiB).
    #[arg(long, default_value_t = 1 << 30)]
    pub max_size: u64,
}

#[derive(Debug, clap::Args)]
pub struct ShellArgs {
    /// Orden a ejecutar (por defecto `$SHELL`).
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub command: Vec<String>,
}

#[cfg(test)]
mod tests_conn {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct W {
        #[command(flatten)]
        c: ConnArgs,
    }

    #[test]
    fn x11_untrusted_activa_el_reenvio_restringido() {
        let mut cfg = SessionConfig::default();
        W::parse_from(["x", "--x11-untrusted"]).c.apply(&mut cfg);
        assert!(cfg.forward_x11 && cfg.x11_untrusted);
        // `-X` a secas sigue siendo confiable y no anula lo guardado en el host.
        W::parse_from(["x", "-X"]).c.apply(&mut cfg);
        assert!(cfg.x11_untrusted);
    }

    #[test]
    fn opciones_de_tiempos_y_reconexion_se_aplican() {
        let w = W::parse_from([
            "x",
            "--connect-timeout=5",
            "--keepalive=10",
            "--keepalive-max=2",
            "--reconnect=4",
        ]);
        let mut cfg = SessionConfig::default();
        w.c.apply(&mut cfg);
        assert_eq!(
            (
                cfg.connect_timeout_secs,
                cfg.keepalive_secs,
                cfg.keepalive_max
            ),
            (5, Some(10), 2)
        );
        assert_eq!(cfg.reconnect_attempts, 4);
        // Sin opciones, la sesión no cambia.
        let mut cfg = SessionConfig::default();
        W::parse_from(["x"]).c.apply(&mut cfg);
        assert_eq!(cfg, SessionConfig::default());
        assert!(W::try_parse_from(["x", "--keepalive-max=0"]).is_err());
    }
}
