//! Sesiones guardadas en TOML (una por fichero) e importación de `~/.ssh/config`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::i18n::CATALOG;
use crate::{Error, Result};
use friki_i18n::t;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AuthMethod {
    Agent,
    PublicKey,
    KeyboardInteractive,
    Password,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogConfig {
    /// Admite `%S` (sesión), `%H` (host) y `%D` (fecha AAAA-MM-DD).
    pub path: PathBuf,
    pub append: bool,
    /// Registrar también lo que teclea el usuario. Aun así, la entrada tras un
    /// aviso de contraseña nunca se escribe (TODO.md §3).
    pub log_input: bool,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            path: PathBuf::from("%S-%D.log"),
            append: true,
            log_input: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionConfig {
    pub name: String,
    pub host: String,
    pub port: u16,
    /// `None` = usuario local.
    pub user: Option<String>,
    /// Orden de intento.
    pub auth: Vec<AuthMethod>,
    pub identity_files: Vec<PathBuf>,
    /// Certificados de usuario OpenSSH (`*-cert.pub`) además de los `<clave>-cert.pub`
    /// que se buscan junto a cada clave. Se asocian a su clave por la clave pública.
    pub certificate_files: Vec<PathBuf>,
    pub proxy_jump: Option<String>,
    /// Proxy de salida para el primer TCP (`http://host:puerto` = HTTP CONNECT, o
    /// `socks5://host:puerto`). Sin credenciales: no se admiten (ver `parse_proxy`).
    /// Con `proxy_jump` se aplica al primer salto; el resto va por el túnel SSH.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
    /// Solo tiene efecto si friki-ssh se compila con la feature `legacy`.
    pub legacy_algorithms: bool,
    pub term: String,
    /// Juego de caracteres del remoto (etiqueta WHATWG: `iso-8859-1`, `shift_jis`...). El
    /// emulador y el teclado van en UTF-8; la conversión la hace `friki-term`.
    #[serde(
        default = "default_encoding",
        skip_serializing_if = "is_default_encoding"
    )]
    pub encoding: String,
    /// Intentos máximos sumando todos los métodos (TODO.md §2).
    pub max_auth_attempts: u32,
    pub connect_timeout_secs: u64,
    pub keepalive_secs: Option<u64>,
    /// Keepalives seguidos sin respuesta tras los que se da la conexión por perdida
    /// (`ServerAliveCountMax`). Con `keepalive_secs` ausente o 0 no tiene efecto.
    #[serde(
        default = "default_keepalive_max",
        skip_serializing_if = "is_keepalive_max"
    )]
    pub keepalive_max: u32,
    /// Reconexión automática de SSH al perderse la conexión: intentos máximos con espera
    /// creciente (1 s, 2 s, 4 s... hasta 30 s). 0 = desactivada (por defecto).
    #[serde(default, skip_serializing_if = "is_default")]
    pub reconnect_attempts: u32,
    pub log: Option<LogConfig>,
    /// Perfil de terminal de la sesión (fase 2). Ausente en el TOML = valores por defecto.
    pub terminal: TerminalProfile,
    /// Carpeta lógica en el gestor de sesiones, con `/` como separador (`"clientes/acme"`).
    /// Vacía = raíz. No forma parte del nombre del fichero (TODO.md §8).
    pub folder: String,
    /// Nombre de otra sesión de la que se heredan los campos que este fichero no escribe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// Plantilla: solo sirve para que listados y selectores la distingan; se conecta igual.
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_template: bool,
    /// Protocolo de la sesión (fase 4). Ausente en el TOML = SSH.
    pub protocol: Protocol,
    /// Solo con `Protocol::Serial`; `host`/`port` se ignoran.
    pub serial: SerialConfig,
    /// Solo con `Protocol::LocalShell`: orden a ejecutar (`None` = `$SHELL` / `%COMSPEC%`).
    pub local_command: Option<String>,
    /// Redirecciones de puertos SSH de la sesión (fase 4).
    pub forwards: Vec<Forward>,
    /// Reenvío del agente SSH al remoto (opt-in, TODO.md §2).
    pub forward_agent: bool,
    /// Reenvío de X11 (opt-in), confiable como `ssh -Y` salvo `x11_untrusted`: el remoto accede a
    /// tu pantalla y teclado mientras dure la sesión. Solo en escritorio.
    pub forward_x11: bool,
    /// Con `forward_x11`: modo no confiable, como `ssh -X` (extensión SECURITY, caduca a los 20 min).
    #[serde(default, skip_serializing_if = "is_default")]
    pub x11_untrusted: bool,
    /// Exigir strict KEX: si el servidor no lo anuncia, se aborta (mitigación Terrapin).
    pub require_strict_kex: bool,
    /// Módulo PKCS#11 (smartcard/HSM). Solo con la feature `pkcs11` de friki-ssh.
    /// El PIN nunca va aquí: se pide al conectar.
    pub pkcs11_provider: Option<PathBuf>,
    /// Autenticación GSSAPI/Kerberos (`gssapi-with-mic`). Solo con la feature `gssapi` (Unix).
    pub gssapi: bool,
    /// Delegar el TGT al servidor (opt-in, como `GSSAPIDelegateCredentials`).
    pub gssapi_delegate: bool,
    /// Entrada OTP que responde el prompt de MFA de keyboard-interactive (opt-in por host).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub otp: Option<OtpLink>,
    /// Barra de botones que muestra Desktop al abrir esta sesión (por nombre; la TUI la ignora).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button_bar: Option<String>,
    /// Dirección MAC para encender el equipo por red (Wake-on-LAN).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
    /// Solo con `Protocol::Rdp`: perfil de rendimiento (`auto` por defecto).
    #[serde(default, skip_serializing_if = "is_default")]
    pub rdp_quality: RdpQuality,
    /// Último perfil negociado en `auto` para este host (lo recuerda la app; no se edita a mano).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rdp_last_profile: Option<RdpQuality>,
    /// Solo con `Protocol::Rdp`: portapapeles de texto compartido con el servidor (activado por
    /// defecto). Es un canal por el que pueden salir datos: se puede desactivar por host.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub rdp_clipboard: bool,
    /// Solo con `Protocol::Rdp`: reproducir aquí el sonido del equipo remoto (desactivado).
    #[serde(default, skip_serializing_if = "is_default")]
    pub rdp_audio: bool,
    /// Solo con `Protocol::Rdp`: carpeta local que el servidor ve como unidad (ninguna por
    /// defecto). El servidor no es de confianza: no puede salir de ella.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rdp_drive: Option<PathBuf>,
    /// Permite al servidor escribir y borrar en `rdp_drive`; sin esto es de solo lectura.
    #[serde(default, skip_serializing_if = "is_default")]
    pub rdp_drive_write: bool,
    /// Solo con `Protocol::Rdp`: nombre de una sesión SSH guardada que sirve de bastión. El RDP
    /// se abre por un canal `direct-tcpip` de esa sesión, sin exponer el 3389 (la verificación de
    /// la clave del bastión es la de cualquier sesión SSH).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rdp_via: Option<String>,
    /// Solo con `Protocol::Ftp`: cifrado (`tls` = AUTH TLS, por defecto).
    #[serde(default, skip_serializing_if = "is_default")]
    pub ftp_security: FtpSecurity,
    /// Solo con `Protocol::Ftp`: modo activo (el servidor abre la conexión de datos hacia aquí).
    #[serde(default, skip_serializing_if = "is_default")]
    pub ftp_active: bool,
    /// Revocación de certificados (CRL) en Telnet/TLS. Desactivada por defecto (TODO.md §9).
    #[serde(default, skip_serializing_if = "is_default")]
    pub tls_revocation: TlsRevocation,
}

/// Cuánto exige la comprobación de revocación con CRL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RevocationMode {
    /// Sin comprobación (por defecto).
    #[default]
    Off,
    /// Un certificado revocado se rechaza siempre; si ninguna CRL cubre al emisor se acepta,
    /// pero la conexión avisa de que no se pudo comprobar.
    Soft,
    /// Además se rechaza lo que ninguna CRL permite comprobar.
    Strict,
}

/// Revocación por CRL con ficheros locales (PEM o DER). No hay OCSP: rustls/webpki no valida la
/// respuesta grapada y consultar al respondedor exigiría un cliente HTTP propio.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TlsRevocation {
    pub mode: RevocationMode,
    pub crl_files: Vec<PathBuf>,
}

pub const DEFAULT_KEEPALIVE_MAX: u32 = 3;

fn default_keepalive_max() -> u32 {
    DEFAULT_KEEPALIVE_MAX
}

fn is_keepalive_max(v: &u32) -> bool {
    *v == DEFAULT_KEEPALIVE_MAX
}

fn default_true() -> bool {
    true
}

fn default_encoding() -> String {
    "utf-8".into()
}

fn is_default_encoding(v: &str) -> bool {
    v == "utf-8"
}

/// Codificación de una etiqueta de juego de caracteres. Solo las compatibles con ASCII y con
/// salida propia: UTF-16 y `replacement` se descartan (`encoding_rs` las codifica en UTF-8).
pub fn encoding_for(label: &str) -> Option<&'static encoding_rs::Encoding> {
    let enc = encoding_rs::Encoding::for_label(label.as_bytes())?;
    (enc.output_encoding() == enc && enc.is_ascii_compatible()).then_some(enc)
}

/// CP437 (IBM PC) no está en `encoding_rs`: su tabla vive en `friki-term`; aquí solo se acepta la etiqueta.
pub fn is_cp437(label: &str) -> bool {
    ["cp437", "ibm437", "437"]
        .iter()
        .any(|l| l.eq_ignore_ascii_case(label))
}

/// Etiqueta válida como juego de caracteres de sesión: WHATWG soportada o CP437.
pub fn charset_valido(label: &str) -> bool {
    is_cp437(label) || encoding_for(label).is_some()
}

fn is_true(v: &bool) -> bool {
    *v
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// Perfil de rendimiento de una sesión RDP. `Auto` mide en vivo y ajusta; el resto son fijos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RdpQuality {
    #[default]
    Auto,
    Low,
    Medium,
    High,
}

/// Cifrado de una sesión FTP. Nunca se pasa a `Plain` sin que el usuario lo elija.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FtpSecurity {
    /// FTPS explícito: `AUTH TLS` en el puerto 21.
    #[default]
    Tls,
    /// FTPS implícito: TLS desde el primer byte, normalmente en el 990 (equipos antiguos).
    Implicit,
    /// Sin cifrar: la contraseña y los ficheros viajan en claro.
    Plain,
}

/// Vincula una sesión con una entrada de `otp.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtpLink {
    /// `id` de la entrada OTP.
    pub entry: String,
    /// Subcadena (sin distinguir mayúsculas) del texto del prompt que pide el código.
    #[serde(default = "default_otp_prompt")]
    pub prompt: String,
}

fn default_otp_prompt() -> String {
    "code".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Protocol {
    #[default]
    Ssh,
    Telnet,
    /// Telnet sobre TLS con verificación de certificado y nombre (TODO.md §9).
    TelnetTls,
    /// TCP sin negociación.
    Raw,
    /// TN3270 (IBM 3270) sobre TCP: negociación y flujo los hace `friki-tn3270`.
    Tn3270,
    Serial,
    LocalShell,
    /// Escritorio remoto de Windows (RDP con NLA); lo conduce `friki-rdp`.
    Rdp,
    /// FTP o FTPS (según `ftp_security`): solo ficheros, sin terminal.
    Ftp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Parity {
    #[default]
    None,
    Odd,
    Even,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FlowControl {
    #[default]
    None,
    /// XON/XOFF.
    Software,
    /// RTS/CTS. DTR/DSR no se ofrece: no existe en macOS ni Linux.
    Hardware,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SerialConfig {
    /// `/dev/ttyUSB0`, `/dev/cu.usbserial-…`, `COM3`.
    pub device: String,
    pub baud: u32,
    /// 5..=8
    pub data_bits: u8,
    pub parity: Parity,
    /// 1 o 2
    pub stop_bits: u8,
    pub flow: FlowControl,
}

impl Default for SerialConfig {
    fn default() -> Self {
        Self {
            device: String::new(),
            baud: 115_200,
            data_bits: 8,
            parity: Parity::None,
            stop_bits: 1,
            flow: FlowControl::None,
        }
    }
}

/// Redirección de puertos SSH. Direcciones de escucha por defecto en `127.0.0.1`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Forward {
    /// `-L [bind:]port:host:hostport`
    Local {
        bind: String,
        port: u16,
        host: String,
        host_port: u16,
    },
    /// `-R [bind:]port:host:hostport` (escucha en el servidor)
    Remote {
        bind: String,
        port: u16,
        host: String,
        host_port: u16,
    },
    /// `-D [bind:]port` (SOCKS5)
    Dynamic { bind: String, port: u16 },
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            host: String::new(),
            port: 22,
            user: None,
            auth: vec![
                AuthMethod::Agent,
                AuthMethod::PublicKey,
                AuthMethod::KeyboardInteractive,
                AuthMethod::Password,
            ],
            identity_files: Vec::new(),
            certificate_files: Vec::new(),
            proxy_jump: None,
            proxy: None,
            legacy_algorithms: false,
            term: "xterm-256color".into(),
            encoding: default_encoding(),
            max_auth_attempts: 3,
            connect_timeout_secs: 15,
            keepalive_secs: Some(30),
            keepalive_max: DEFAULT_KEEPALIVE_MAX,
            reconnect_attempts: 0,
            log: None,
            terminal: TerminalProfile::default(),
            folder: String::new(),
            template: None,
            is_template: false,
            protocol: Protocol::Ssh,
            serial: SerialConfig::default(),
            local_command: None,
            forwards: Vec::new(),
            forward_agent: false,
            forward_x11: false,
            x11_untrusted: false,
            require_strict_kex: false,
            pkcs11_provider: None,
            gssapi: false,
            gssapi_delegate: false,
            otp: None,
            button_bar: None,
            mac: None,
            rdp_quality: RdpQuality::Auto,
            rdp_last_profile: None,
            rdp_clipboard: true,
            rdp_audio: false,
            rdp_drive: None,
            rdp_drive_write: false,
            rdp_via: None,
            ftp_security: FtpSecurity::Tls,
            ftp_active: false,
            tls_revocation: TlsRevocation::default(),
        }
    }
}

/// Emulación de terminal (TODO.md §3). Determina sobre todo cómo se codifican las teclas
/// y qué se anuncia; el intérprete de secuencias es el mismo (xterm compatible).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Emulation {
    #[default]
    Xterm,
    Vt100,
    Vt220,
    Linux,
    Ansi,
    /// Consola de SCO Unix/OpenServer (`TERM=scoansi`).
    ScoAnsi,
    Wyse50,
    Wyse60,
    Tvi910,
    Tvi925,
}

/// Qué envía la tecla Retroceso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BackspaceMode {
    /// 0x7F (habitual en xterm y Linux).
    #[default]
    Delete,
    /// 0x08 (^H).
    CtrlH,
}

/// Tecla con modificadores escrita como texto: `"ctrl+shift+t"`, `"alt+f4"`, `"ctrl+]"`.
pub type KeyChord = String;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalProfile {
    pub emulation: Emulation,
    /// Líneas de scrollback (0 = sin scrollback).
    pub scrollback: usize,
    pub backspace: BackspaceMode,
    /// Nombre del tema de colores (`"default"` o uno de `themes()`).
    pub theme: String,
    /// Reasignaciones de teclas enviadas al remoto: tecla → bytes a enviar, con escapes
    /// `\e`, `\r`, `\n`, `\t`, `\xNN` (ver `parse_key_bytes`).
    pub keymap: std::collections::BTreeMap<KeyChord, String>,
}

impl Default for TerminalProfile {
    fn default() -> Self {
        Self {
            emulation: Emulation::Xterm,
            scrollback: 10_000,
            backspace: BackspaceMode::Delete,
            theme: "default".into(),
            keymap: Default::default(),
        }
    }
}

/// Convierte el texto de un valor de `keymap` en bytes (`"\eOP"` → `[0x1b, b'O', b'P']`).
/// Error si hay un escape desconocido o un `\x` incompleto.
pub fn parse_key_bytes(s: &str) -> std::result::Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match chars.next() {
            Some('e') => out.push(0x1b),
            Some('r') => out.push(b'\r'),
            Some('n') => out.push(b'\n'),
            Some('t') => out.push(b'\t'),
            Some('\\') => out.push(b'\\'),
            Some('x') => match (
                chars.next().and_then(|c| c.to_digit(16)),
                chars.next().and_then(|c| c.to_digit(16)),
            ) {
                // Dos dígitos hexadecimales => máximo 0xFF, cabe en u8.
                (Some(hi), Some(lo)) => out.push((hi * 16 + lo) as u8),
                _ => {
                    return Err(t!(CATALOG, "config.escape_hex", s = s));
                }
            },
            Some(other) => return Err(t!(CATALOG, "config.escape_unknown", other = other, s = s)),
            None => return Err(t!(CATALOG, "config.escape_trailing", s = s)),
        }
    }
    Ok(out)
}

/// Versión del esquema de los TOML de sesión y de `config.toml`. Un fichero sin clave
/// `version` es v1 (todos los anteriores a este campo). No se escribe mientras sea 1:
/// así los ficheros no cambian y siguen abriéndose con versiones anteriores; una futura
/// v2 sí la estampará al guardar.
pub const SCHEMA_VERSION: u32 = 1;

/// Único punto de migración: lleva `doc` de la versión `from` a [`SCHEMA_VERSION`],
/// un salto cada vez. Hoy no hay nada que migrar.
pub fn migrate(doc: toml::Value, from: u32) -> toml::Value {
    for _paso in from..SCHEMA_VERSION {
        // Aquí irá `match _paso { 1 => ..., }` cuando exista la v2.
    }
    doc
}

/// Lee un TOML versionado: rechaza versiones futuras, migra las antiguas y
/// deserializa. `version` es una clave desconocida para los structs y se ignora.
fn parse_versioned<T: serde::de::DeserializeOwned>(text: &str, path: &Path) -> Result<T> {
    let perr = |msg: String| Error::Parse {
        path: path.display().to_string(),
        msg,
    };
    let doc: toml::Value = toml::from_str(text).map_err(|e| perr(e.to_string()))?;
    let from = match doc.get("version") {
        None => 1,
        Some(toml::Value::Integer(n)) if *n >= 1 => u32::try_from(*n).unwrap_or(u32::MAX),
        Some(v) => return Err(perr(t!(CATALOG, "config.version_invalid", v = v))),
    };
    if from > SCHEMA_VERSION {
        return Err(perr(t!(
            CATALOG,
            "config.schema_too_new",
            from = from,
            max = SCHEMA_VERSION
        )));
    }
    migrate(doc, from)
        .try_into()
        .map_err(|e: toml::de::Error| perr(e.to_string()))
}

/// Configuración global de la aplicación (`config_dir()/config.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Prefijo de los atajos de la TUI (por defecto `ctrl+]`).
    pub prefix: KeyChord,
    /// Acción → tecla tras el prefijo. Acciones: `quit`, `help`, `new-tab`, `close-pane`,
    /// `next-tab`, `prev-tab`, `split-horizontal`, `split-vertical`, `focus-next`,
    /// `focus-prev`, `scroll-up`, `scroll-down`, `search`, `copy-mode`, `sessions`, `rename-tab`, `zmodem-send`, `kermit-send`, `kermit-recv`, `run-script`, `language`.
    pub bindings: std::collections::BTreeMap<String, KeyChord>,
    /// Perfil de los destinos ad hoc (`user@host`), que no tienen fichero de sesión.
    pub default_terminal: TerminalProfile,
    /// Idioma de la interfaz: `auto` (el del sistema), `es` o `en`.
    pub language: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        let b = |a: &str, k: &str| (a.to_string(), k.to_string());
        Self {
            prefix: "ctrl+]".into(),
            bindings: [
                b("quit", "q"),
                b("help", "?"),
                b("new-tab", "c"),
                b("close-pane", "x"),
                b("next-tab", "n"),
                b("prev-tab", "p"),
                b("split-horizontal", "\""),
                b("split-vertical", "%"),
                b("focus-next", "o"),
                b("focus-prev", "shift+o"),
                b("scroll-up", "pageup"),
                b("scroll-down", "pagedown"),
                b("search", "/"),
                b("copy-mode", "["),
                b("sessions", "s"),
                b("rename-tab", ","),
                b("zmodem-send", "z"),
                b("kermit-send", "y"),
                b("kermit-recv", "shift+y"),
                b("run-script", "r"),
                b("language", "l"),
            ]
            .into_iter()
            .collect(),
            default_terminal: TerminalProfile::default(),
            language: "auto".into(),
        }
    }
}

/// Fija `language` en `path` tocando solo esa línea: el resto del fichero (comentarios,
/// otras opciones) queda tal cual. Si no existe la clave, se añade antes de la primera tabla.
pub fn set_language_pref(path: &Path, lang: &str) -> Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let new = format!("language = \"{lang}\"");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let top = lines
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .unwrap_or(lines.len());
    let found = lines[..top].iter().position(|l| {
        l.trim_start()
            .strip_prefix("language")
            .is_some_and(|r| r.trim_start().starts_with('='))
    });
    match found {
        Some(i) => lines[i] = new,
        None => lines.insert(top, new),
    }
    let tmp = path.with_extension("toml.tmp");
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&tmp, lines.join("\n") + "\n")?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Lee `path`; inexistente = `AppConfig::default()`. Las acciones que falten en `bindings`
/// toman su valor por defecto; acciones desconocidas o teclas repetidas = `Error::Parse`.
pub fn load_app_config(path: &Path) -> Result<AppConfig> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(AppConfig::default()),
        Err(e) => return Err(e.into()),
    };
    let perr = |msg: String| Error::Parse {
        path: path.display().to_string(),
        msg,
    };
    let mut cfg: AppConfig = parse_versioned(&text, path)?;
    let defaults = AppConfig::default();
    if let Some(a) = cfg
        .bindings
        .keys()
        .find(|a| !defaults.bindings.contains_key(*a))
    {
        return Err(perr(t!(CATALOG, "config.action_unknown", a = a)));
    }
    for (action, key) in defaults.bindings {
        cfg.bindings.entry(action).or_insert(key);
    }
    // Mapa ordenado: el primer conflicto encontrado es siempre el mismo.
    let mut by_key: std::collections::BTreeMap<&str, &str> = Default::default();
    for (action, key) in &cfg.bindings {
        if let Some(other) = by_key.insert(key.as_str(), action.as_str()) {
            return Err(perr(t!(
                CATALOG,
                "config.binding_conflict",
                other = other,
                action = action,
                key = key
            )));
        }
    }
    Ok(cfg)
}

/// Árbol de carpetas del gestor de sesiones: (carpeta, sesiones) ordenado por carpeta y
/// después por nombre; la raíz es `""`. Incluye las carpetas intermedias aunque estén vacías.
pub fn session_tree(sessions: &[SessionConfig]) -> Vec<(String, Vec<&SessionConfig>)> {
    let mut map: std::collections::BTreeMap<String, Vec<&SessionConfig>> = Default::default();
    for s in sessions {
        // Carpeta inválida = raíz, igual que al cargar.
        let folder = normalize_folder(&s.folder).unwrap_or_default();
        let mut acc = String::new();
        for seg in folder.split('/').filter(|seg| !seg.is_empty()) {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(seg);
            map.entry(acc.clone()).or_default();
        }
        map.entry(folder).or_default().push(s);
    }
    map.into_iter()
        .map(|(folder, mut list)| {
            list.sort_by(|a, b| a.name.cmp(&b.name));
            (folder, list)
        })
        .collect()
}

/// Normaliza una carpeta: sin `/` inicial ni final, sin segmentos vacíos, `.` ni `..`.
/// `None` si no es válida.
pub fn normalize_folder(folder: &str) -> Option<String> {
    let mut segs = Vec::new();
    for seg in folder.split('/') {
        match seg {
            "" => {}
            "." | ".." => return None,
            _ => segs.push(seg),
        }
    }
    Some(segs.join("/"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyKind {
    /// HTTP `CONNECT`.
    Http,
    /// SOCKS5 sin autenticación; el proxy resuelve el nombre del destino.
    Socks5,
}

/// Valida `http://host:puerto` o `socks5://host:puerto` (IPv6 entre corchetes). El puerto es
/// obligatorio. Se rechazan credenciales (`user:pass@`), ruta, consulta y otros esquemas:
/// no se soportan y es mejor fallar que conectar sin el proxy o filtrar una contraseña al TOML.
pub fn parse_proxy(s: &str) -> std::result::Result<(ProxyKind, String, u16), String> {
    let bad = |why: String| t!(CATALOG, "config.proxy_invalid", s = s, why = why);
    let (kind, rest) = if let Some(r) = s.strip_prefix("http://") {
        (ProxyKind::Http, r)
    } else if let Some(r) = s.strip_prefix("socks5://") {
        (ProxyKind::Socks5, r)
    } else {
        return Err(bad(t!(CATALOG, "config.proxy_why.scheme")));
    };
    if rest.contains(['@', '/', '?', '#']) {
        return Err(bad(t!(CATALOG, "config.proxy_why.no_extras")));
    }
    let (host, port) = if let Some(r) = rest.strip_prefix('[') {
        let (h, tail) = r
            .split_once(']')
            .ok_or_else(|| bad(t!(CATALOG, "config.proxy_why.ipv6_unclosed")))?;
        (
            h,
            tail.strip_prefix(':')
                .ok_or_else(|| bad(t!(CATALOG, "config.proxy_why.port_missing")))?,
        )
    } else {
        rest.rsplit_once(':')
            .ok_or_else(|| bad(t!(CATALOG, "config.proxy_why.port_missing")))?
    };
    let port: u16 = port
        .parse()
        .ok()
        .filter(|p| *p != 0)
        .ok_or_else(|| bad(t!(CATALOG, "config.proxy_why.port")))?;
    if host.is_empty()
        || host.contains(char::is_whitespace)
        || (!rest.starts_with('[') && host.contains(':'))
    {
        return Err(bad(t!(CATALOG, "config.proxy_why.host")));
    }
    Ok((kind, host.to_string(), port))
}

fn check_encoding(label: &str) -> std::result::Result<(), String> {
    if charset_valido(label) {
        return Ok(());
    }
    Err(t!(CATALOG, "config.charset_unsupported", label = label))
}

/// Profundidad máxima de la cadena `template` (sesión, plantilla, plantilla de la plantilla…).
pub const MAX_TEMPLATE_DEPTH: usize = 8;

/// Claves que no se heredan: identifican a la sesión o la marcan como plantilla.
const NO_HEREDADAS: &[&str] = &["name", "template", "is_template", "version"];

/// Un TOML de sesión ya migrado pero sin resolver plantillas: (nombre, ruta, tabla).
type Crudo = (String, PathBuf, toml::Table);

/// Los ficheros leídos y los que no se han podido leer.
type Leidas = (Vec<Crudo>, Vec<(PathBuf, Error)>);

/// Lee los `*.toml` de `dir` (inexistente = lista vacía), ordenados por nombre, sin resolver plantillas.
fn leer_crudos(dir: &Path) -> Result<Leidas> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(e) => return Err(e.into()),
    };
    let mut files = Vec::new();
    for entry in rd {
        let p = entry?.path();
        if p.extension().is_some_and(|e| e == "toml") && p.is_file() {
            files.push(p);
        }
    }
    files.sort();
    let mut out = Vec::with_capacity(files.len());
    let mut rotas = Vec::new();
    for p in files {
        // Un fichero roto no puede dejar sin los demás.
        let leido = std::fs::read_to_string(&p)
            .map_err(|e| Error::Parse {
                path: p.display().to_string(),
                msg: e.to_string(),
            })
            .and_then(|text| parse_versioned::<toml::Table>(&text, &p));
        let tabla = match leido {
            Ok(t) => t,
            Err(e) => {
                rotas.push((p, e));
                continue;
            }
        };
        let nombre = tabla
            .get("name")
            .and_then(toml::Value::as_str)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                p.file_stem()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
        out.push((nombre, p, tabla));
    }
    Ok((out, rotas))
}

/// Mezcla `sobre` en `base` clave a clave; las sub-tablas (`[terminal]`…) se mezclan a su vez.
fn superponer(base: &mut toml::Table, sobre: &toml::Table) {
    for (k, v) in sobre {
        match (base.get_mut(k), v) {
            (Some(toml::Value::Table(b)), toml::Value::Table(s)) => superponer(b, s),
            _ => {
                base.insert(k.clone(), v.clone());
            }
        }
    }
}

/// Tabla de `nombre` con su cadena de plantillas superpuesta: lo que escribe la sesión gana.
/// `cadena` son las sesiones ya visitadas, para detectar ciclos.
fn tabla_efectiva(crudos: &[Crudo], nombre: &str, cadena: &mut Vec<String>) -> Result<toml::Table> {
    let Some((_, path, propia)) = crudos.iter().find(|c| c.0 == nombre) else {
        return Err(Error::Parse {
            path: nombre.to_string(),
            msg: t!(CATALOG, "config.session_not_found"),
        });
    };
    let perr = |msg: String| Error::Parse {
        path: path.display().to_string(),
        msg,
    };
    cadena.push(nombre.to_string());
    let mut tabla = toml::Table::new();
    if let Some(t) = propia.get("template").and_then(toml::Value::as_str) {
        if cadena.iter().any(|c| c.as_str() == t) {
            return Err(perr(t!(
                CATALOG,
                "config.template_cycle",
                chain = cadena.join(" -> "),
                t = t
            )));
        }
        if cadena.len() >= MAX_TEMPLATE_DEPTH {
            return Err(perr(t!(
                CATALOG,
                "config.template_depth",
                max = MAX_TEMPLATE_DEPTH
            )));
        }
        if !crudos.iter().any(|c| c.0 == t) {
            return Err(perr(t!(CATALOG, "config.template_missing", t = t)));
        }
        tabla = tabla_efectiva(crudos, t, cadena)?;
        tabla.retain(|k, _| !NO_HEREDADAS.contains(&k));
    }
    cadena.pop();
    superponer(&mut tabla, propia);
    Ok(tabla)
}

fn a_sesion(tabla: toml::Table, path: &Path) -> Result<SessionConfig> {
    toml::Value::Table(tabla)
        .try_into()
        .map_err(|e: toml::de::Error| Error::Parse {
            path: path.display().to_string(),
            msg: e.to_string(),
        })
}

/// Lee todos los `*.toml` de `dir` (inexistente = lista vacía), ordenados por nombre.
/// Las sesiones con `template` heredan de su plantilla (ver [`tabla_efectiva`]).
/// Los ficheros con errores se omiten; [`load_sessions_with_errors`] dice cuáles.
pub fn load_sessions(dir: &Path) -> Result<Vec<SessionConfig>> {
    load_sessions_with_errors(dir).map(|(s, _)| s)
}

/// Como [`load_sessions`], y además un error por cada fichero omitido, para avisar de él.
pub fn load_sessions_with_errors(dir: &Path) -> Result<(Vec<SessionConfig>, Vec<Error>)> {
    let (crudos, rotas) = leer_crudos(dir)?;
    let mut rotas: Vec<Error> = rotas.into_iter().map(|(_, e)| e).collect();
    let mut out = Vec::with_capacity(crudos.len());
    for (nombre, path, _) in &crudos {
        match cargar(&crudos, nombre, path) {
            Ok(s) => out.push(s),
            Err(e) => rotas.push(e),
        }
    }
    Ok((out, rotas))
}

fn cargar(crudos: &[Crudo], nombre: &str, path: &Path) -> Result<SessionConfig> {
    // Un fallo de la plantilla se atribuye al fichero que la usa.
    let tabla = tabla_efectiva(crudos, nombre, &mut Vec::new()).map_err(|e| Error::Parse {
        path: path.display().to_string(),
        msg: e.to_string(),
    })?;
    let mut s = a_sesion(tabla, path)?;
    s.name = nombre.to_string();
    if let Some(px) = s.proxy.as_deref().filter(|p| !p.trim().is_empty()) {
        parse_proxy(px).map_err(|msg| Error::Parse {
            path: path.display().to_string(),
            msg,
        })?;
    }
    check_encoding(&s.encoding).map_err(|msg| Error::Parse {
        path: path.display().to_string(),
        msg,
    })?;
    // Carpeta inválida al cargar = raíz; no rompe la carga.
    s.folder = normalize_folder(&s.folder).unwrap_or_default();
    Ok(s)
}

/// `<dir>/<name>.toml`, rechazando nombres que no valen como nombre de fichero.
fn session_path(dir: &Path, name: &str) -> Result<PathBuf> {
    let bad = name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']);
    if bad {
        return Err(Error::Parse {
            path: name.to_string(),
            msg: t!(CATALOG, "config.session_name_invalid"),
        });
    }
    Ok(dir.join(format!("{name}.toml")))
}

/// Borra `<dir>/<name>.toml`; si ya no existe no es un error.
pub fn delete_session(dir: &Path, name: &str) -> Result<()> {
    let path = session_path(dir, name)?;
    // Borrar una plantilla en uso dejaría sin cargar todas las sesiones (plantilla inexistente).
    let usan: Vec<String> = leer_crudos(dir)?
        .0
        .into_iter()
        .filter(|(_, _, t)| t.get("template").and_then(toml::Value::as_str) == Some(name))
        .map(|(n, _, _)| n)
        .collect();
    if !usan.is_empty() {
        return Err(Error::Parse {
            path: path.display().to_string(),
            msg: t!(CATALOG, "config.template_in_use", users = usan.join(", ")),
        });
    }
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Cuenta del llavero que usa la conexión de esta sesión; `None` = no pide contraseña.
fn session_account(s: &SessionConfig, default_user: Option<&str>) -> Option<String> {
    let user = match s.protocol {
        Protocol::Ssh => s.user.as_deref().or(default_user)?,
        Protocol::Rdp => s.user.as_deref().unwrap_or_default(),
        Protocol::Ftp => s.user.as_deref().filter(|u| !u.trim().is_empty())?,
        _ => return None,
    };
    Some(crate::secrets::password_account(user, &s.host, s.port))
}

/// [`delete_session`] y además olvida su contraseña con `forget` (en la app,
/// [`crate::secrets::delete`]) si ninguna otra sesión guardada usa la misma entrada.
/// `default_user` es el usuario SSH de las sesiones sin `user`. Si hay sesiones
/// ilegibles no se olvida nada: podrían usarla.
///
/// `Err` = la sesión no se ha borrado. `Ok(Some(e))` = borrada, pero falló `forget`.
pub fn delete_session_and_password(
    dir: &Path,
    name: &str,
    default_user: Option<&str>,
    forget: impl FnOnce(&str) -> Result<()>,
) -> Result<Option<Error>> {
    let (sessions, errors) = load_sessions_with_errors(dir)?;
    delete_session(dir, name)?;
    let (gone, rest): (Vec<_>, Vec<_>) = sessions.into_iter().partition(|s| s.name == name);
    let Some(account) = gone.first().and_then(|s| session_account(s, default_user)) else {
        return Ok(None);
    };
    let shared = !errors.is_empty()
        || rest
            .iter()
            .any(|s| session_account(s, default_user).as_ref() == Some(&account));
    Ok(if shared { None } else { forget(&account).err() })
}

/// Escribe `<dir>/<name>.toml` de forma atómica y devuelve la ruta.
pub fn save_session(dir: &Path, session: &SessionConfig) -> Result<PathBuf> {
    let path = session_path(dir, &session.name)?;
    let perr = |msg: String| Error::Parse {
        path: path.display().to_string(),
        msg,
    };
    let folder = normalize_folder(&session.folder).ok_or_else(|| {
        perr(t!(
            CATALOG,
            "config.folder_invalid",
            folder = session.folder
        ))
    })?;
    if let Some(px) = session.proxy.as_deref().filter(|p| !p.trim().is_empty()) {
        parse_proxy(px).map_err(perr)?;
    }
    check_encoding(&session.encoding).map_err(|msg| Error::Parse {
        path: path.display().to_string(),
        msg,
    })?;
    // Un fichero con errores no se ve en la lista: guardar encima lo destruiría sin querer.
    let (crudos, rotas) = leer_crudos(dir)?;
    let roto = match crudos.iter().find(|c| c.1 == path) {
        Some((nombre, p, _)) => cargar(&crudos, nombre, p).err(),
        None => rotas.into_iter().find(|r| r.0 == path).map(|r| r.1),
    };
    if let Some(e) = roto {
        return Err(perr(t!(CATALOG, "config.session_broken", e = e)));
    }
    let mut session = session.clone();
    session.folder = folder;
    let text = match session.template.clone() {
        None => toml::to_string_pretty(&session).map_err(|e| perr(e.to_string()))?,
        Some(t) => {
            // Con plantilla se escriben solo los campos que difieren de ella, para no aplanar
            // la herencia. Antes se valida la cadena que resultaría (ciclos, plantilla ausente).
            let (mut crudos, _) = leer_crudos(dir)?;
            crudos.retain(|c| c.0 != session.name);
            let propia = toml::Table::try_from(&session).map_err(|e| perr(e.to_string()))?;
            crudos.push((session.name.clone(), path.clone(), propia.clone()));
            tabla_efectiva(&crudos, &session.name, &mut Vec::new())?;
            let base = a_sesion(tabla_efectiva(&crudos, &t, &mut Vec::new())?, &path)?;
            let base = toml::Table::try_from(&base).map_err(|e| perr(e.to_string()))?;
            // shortcut: un campo opcional que la sesión deja vacío (None, se omite al escribir)
            // vuelve a heredar el de la plantilla, y las sub-tablas se escriben enteras si
            // difieren. Upgrade: si la UI permite borrar un campo heredado, escribir un valor vacío.
            let mut escrita = propia;
            escrita.retain(|k, v| NO_HEREDADAS.contains(&k) || base.get(k) != Some(&*v));
            toml::to_string_pretty(&escrita).map_err(|e| perr(e.to_string()))?
        }
    };
    crate::fsutil::write_atomic(&path, text.as_bytes())?;
    Ok(path)
}

fn expand_tilde(p: &str, home: Option<&Path>) -> PathBuf {
    match p.strip_prefix('~') {
        Some("") => home.map_or_else(|| PathBuf::from(p), Path::to_path_buf),
        Some(rest) if rest.starts_with('/') => home.map_or_else(
            || PathBuf::from(p),
            |h| h.join(rest.trim_start_matches('/')),
        ),
        _ => PathBuf::from(p),
    }
}

/// Expande `%h` (alias), `%%`, `%d` (home), `%u` (usuario local) y `%r`
/// (usuario remoto, si ya se conoce). Devuelve el token no soportado en `Err`.
fn expand_tokens(
    val: &str,
    alias: &str,
    home: Option<&Path>,
    local_user: Option<&str>,
    remote_user: Option<&str>,
) -> std::result::Result<String, String> {
    let mut out = String::with_capacity(val.len());
    let mut it = val.chars();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let t = it.next();
        let rep = match t {
            Some('%') => Some("%".to_string()),
            Some('h') => Some(alias.to_string()),
            Some('d') => home.map(|h| h.display().to_string()),
            Some('u') => local_user.map(str::to_string),
            Some('r') => remote_user.map(str::to_string),
            _ => None,
        };
        match rep {
            Some(r) => out.push_str(&r),
            None => return Err(format!("%{}", t.unwrap_or(' ')).trim_end().to_string()),
        }
    }
    Ok(out)
}

/// `Clave valor` o `Clave=valor`, con comillas opcionales en el valor.
fn split_directive(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let i = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let key = line[..i].to_ascii_lowercase();
    let val = line[i..]
        .trim_start_matches(|c: char| c.is_whitespace() || c == '=')
        .trim();
    let val = val
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(val);
    (!val.is_empty()).then(|| (key, val.to_string()))
}

/// Directivas con efecto de seguridad o de red que no se importan.
const IGNORED_DIRECTIVES: &[&str] = &[
    "proxycommand",
    "hostkeyalias",
    "userknownhostsfile",
    "globalknownhostsfile",
    "identitiesonly",
    "identityagent",
    "certificatefile",
    "stricthostkeychecking",
    "forwardagent",
    "forwardx11",
    "forwardx11trusted",
    "localforward",
    "remoteforward",
    "dynamicforward",
    "localcommand",
    "permitlocalcommand",
    "remotecommand",
    "include",
    "match",
];

/// Convierte los bloques `Host` concretos (sin comodines) de un `ssh_config`.
/// Soporta HostName, User, Port, IdentityFile y CertificateFile (con `~` y `%h %d %u %r %%`) y
/// ProxyJump. `Include`, `Match`, bloques con comodines y el resto de
/// directivas se ignoran; use [`import_ssh_config_report`] para saber cuáles.
pub fn import_ssh_config(path: &Path) -> Result<Vec<SessionConfig>> {
    import_ssh_config_report(path).map(|(s, _)| s)
}

/// Como [`import_ssh_config`], y además devuelve avisos legibles: directivas
/// ignoradas (con el bloque `Host` donde aparecen) y tokens `%x` no soportados.
pub fn import_ssh_config_report(path: &Path) -> Result<(Vec<SessionConfig>, Vec<String>)> {
    let home = directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf());
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .ok();
    import_with_env(path, home.as_deref(), user.as_deref())
}

/// Recuento de [`guardar_importadas`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Guardadas {
    pub escritas: u32,
    /// Omitidas porque ya había una sesión con ese nombre (y no se usó `force`).
    pub omitidas: u32,
}

/// Guarda sesiones importadas sin pisar las que ya tienen ese nombre (salvo `force`).
/// Lo usan `sessions import-ssh-config`, `sessions import --from` y las importaciones de escritorio.
/// Un error al escribir una sesión va a `avisos` y no detiene el resto.
pub fn guardar_importadas(
    dir: &Path,
    importadas: &[SessionConfig],
    force: bool,
    avisos: &mut Vec<String>,
) -> Result<Guardadas> {
    let mut nombres: std::collections::HashSet<String> =
        load_sessions(dir)?.into_iter().map(|s| s.name).collect();
    let mut g = Guardadas::default();
    for s in importadas {
        if !force && nombres.contains(&s.name) {
            g.omitidas += 1;
            continue;
        }
        match save_session(dir, s) {
            Ok(_) => {
                g.escritas += 1;
                nombres.insert(s.name.clone());
            }
            Err(e) => avisos.push(format!("{}: {e}", s.name)),
        }
    }
    Ok(g)
}

fn import_with_env(
    path: &Path,
    home: Option<&Path>,
    local_user: Option<&str>,
) -> Result<(Vec<SessionConfig>, Vec<String>)> {
    let text = String::from_utf8_lossy(&std::fs::read(path)?).into_owned();
    let mut out: Vec<SessionConfig> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    // Un alias repetido en varios bloques `Host` se fusiona en una sola sesión.
    let mut by_alias: std::collections::HashMap<String, usize> = Default::default();
    // Índices en `out` del bloque abierto.
    let mut current: Vec<usize> = Vec::new();
    let mut label = t!(CATALOG, "config.import.global");
    let mut seen: Vec<std::collections::HashSet<&'static str>> = Vec::new();
    for line in text.lines() {
        let Some((key, val)) = split_directive(line) else {
            continue;
        };
        if IGNORED_DIRECTIVES.contains(&key.as_str()) {
            warnings.push(t!(
                CATALOG,
                "config.import.directive_ignored",
                label = label,
                key = key,
                val = val
            ));
        }
        match key.as_str() {
            "host" => {
                current.clear();
                label = val.clone();
                for h in val.split_whitespace() {
                    if h.contains(['*', '?', '!']) {
                        warnings.push(t!(CATALOG, "config.import.wildcard_skipped", h = h));
                        continue;
                    }
                    let i = *by_alias.entry(h.to_string()).or_insert_with(|| {
                        out.push(SessionConfig {
                            name: h.into(),
                            host: h.into(),
                            ..Default::default()
                        });
                        seen.push(Default::default());
                        out.len() - 1
                    });
                    if !current.contains(&i) {
                        current.push(i);
                    }
                }
            }
            "match" => {
                current.clear();
                label = format!("Match {val}");
            }
            _ => {
                for &i in &current {
                    // ssh_config: el primer valor obtenido gana.
                    let (s, seen) = (&mut out[i], &mut seen[i]);
                    let alias = s.name.clone();
                    let mut expand = |v: &str, user: Option<&str>| {
                        expand_tokens(v, &alias, home, local_user, user).map_err(|t| {
                            warnings.push(t!(
                                CATALOG,
                                "config.import.token_unsupported",
                                alias = alias,
                                key = key,
                                t = t
                            ))
                        })
                    };
                    match key.as_str() {
                        "hostname" if !seen.contains("hostname") => {
                            if let Ok(v) = expand(&val, s.user.as_deref()) {
                                s.host = v;
                                seen.insert("hostname");
                            }
                        }
                        "user" if seen.insert("user") => s.user = Some(val.clone()),
                        "port" if !seen.contains("port") => {
                            if let Ok(p) = val.parse() {
                                s.port = p;
                                seen.insert("port");
                            }
                        }
                        "identityfile" => {
                            if let Ok(v) = expand(&val, s.user.as_deref()) {
                                s.identity_files.push(expand_tilde(&v, home));
                            }
                        }
                        "certificatefile" => {
                            if let Ok(v) = expand(&val, s.user.as_deref()) {
                                s.certificate_files.push(expand_tilde(&v, home));
                            }
                        }
                        "proxyjump" if seen.insert("proxyjump") => s.proxy_jump = Some(val.clone()),
                        _ => {}
                    }
                }
            }
        }
    }
    // Los saltos se conectan tal como están escritos: un alias se sustituye por sus datos.
    let originales = out.clone();
    for s in &mut out {
        let Some(spec) = s.proxy_jump.take() else {
            continue;
        };
        if spec.trim().eq_ignore_ascii_case("none") {
            continue;
        }
        let mut usados = vec![s.name.clone()];
        let saltos = expandir_saltos(&spec, &originales, &by_alias, local_user, &mut usados);
        for j in usados[1..].iter().filter_map(|a| by_alias.get(a)) {
            let j = &originales[*j];
            if !j.identity_files.is_empty() && j.identity_files != s.identity_files {
                warnings.push(t!(
                    CATALOG,
                    "config.import.jump_identity",
                    label = s.name,
                    jump = j.name
                ));
            }
        }
        s.proxy_jump = Some(saltos);
    }
    Ok((out, warnings))
}

/// Cambia cada alias de `spec` por `[user@]host[:port]`. Como `ssh`, el `ProxyJump` propio de
/// un salto solo cuenta para el primero. `usados` evita ciclos.
fn expandir_saltos(
    spec: &str,
    sesiones: &[SessionConfig],
    by_alias: &std::collections::HashMap<String, usize>,
    local_user: Option<&str>,
    usados: &mut Vec<String>,
) -> String {
    let mut saltos = Vec::new();
    for (n, salto) in spec.split(',').map(str::trim).enumerate() {
        let (user, resto) = match salto.rsplit_once('@') {
            Some((u, r)) => (Some(u), r),
            None => (None, salto),
        };
        let (alias, port) = match resto.split_once(':') {
            Some((a, p)) => (a, p.parse::<u16>().ok()),
            None => (resto, None),
        };
        let Some(j) = by_alias.get(alias).map(|i| &sesiones[*i]) else {
            saltos.push(salto.to_string());
            continue;
        };
        if usados.iter().any(|u| u == alias) && n == 0 && j.proxy_jump.is_some() {
            saltos.push(salto.to_string());
            continue;
        }
        usados.push(alias.to_string());
        if n == 0
            && let Some(previos) = j.proxy_jump.as_deref()
            && !previos.eq_ignore_ascii_case("none")
        {
            saltos.push(expandir_saltos(
                previos, sesiones, by_alias, local_user, usados,
            ));
        }
        let user = user.or(j.user.as_deref()).or(local_user);
        let user = user.map_or_else(String::new, |u| format!("{u}@"));
        let host = if j.host.contains(':') {
            format!("[{}]", j.host)
        } else {
            j.host.clone()
        };
        let port = match port.unwrap_or(j.port) {
            22 => String::new(),
            p => format!(":{p}"),
        };
        saltos.push(format!("{user}{host}{port}"));
    }
    saltos.join(",")
}

/// Escapa un valor para `ssh_config`: `%` → `%%` (lo expanden `ssh` y el import) y
/// entrecomilla si lleva espacios. `None` si no se puede escribir sin romper la
/// línea (salto de línea, control o comillas dentro).
fn ssh_value(v: &str, escape_percent: bool) -> Option<String> {
    if v.is_empty() || v.contains('"') || v.chars().any(char::is_control) {
        return None;
    }
    let v = if escape_percent {
        v.replace('%', "%%")
    } else {
        v.to_string()
    };
    Some(if v.contains(char::is_whitespace) {
        format!("\"{v}\"")
    } else {
        v
    })
}

/// `host` con corchetes si es IPv6, para `bind:port` y `host:port` de los forwards.
fn ssh_hostport(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Lado de escucha de un forward. Vacío en FrikiTerm es `127.0.0.1`; en `ssh_config`
/// `:puerto` significa todas las interfaces, así que se escribe solo el puerto.
fn ssh_bind(bind: &str, port: u16) -> String {
    if bind.is_empty() {
        port.to_string()
    } else {
        ssh_hostport(bind, port)
    }
}

/// Genera bloques `Host` de `ssh_config` a partir de las sesiones SSH. Las demás
/// (telnet, serie…) y los nombres o valores que no caben en una línea se omiten con
/// un aviso. Nunca se exporta nada secreto: ni contraseñas ni PIN ni OTP (las
/// sesiones solo guardan rutas de claves). Es la inversa de [`import_ssh_config`]
/// para HostName, Port, User, IdentityFile y ProxyJump; además escribe
/// ForwardAgent, los forwards, ServerAliveInterval y ConnectTimeout.
pub fn export_ssh_config(sessions: &[SessionConfig]) -> (String, Vec<String>) {
    let mut out = String::new();
    let mut warns = Vec::new();
    for s in sessions {
        if s.protocol != Protocol::Ssh {
            warns.push(t!(CATALOG, "config.export.not_ssh", name = s.name));
            continue;
        }
        if s.name.is_empty()
            || s.name.contains(['*', '?', '!', '"'])
            || s.name.contains(char::is_whitespace)
            || s.name.chars().any(char::is_control)
        {
            warns.push(t!(
                CATALOG,
                "config.export.bad_alias",
                name = format!("{:?}", s.name)
            ));
            continue;
        }
        // ssh_config no tiene clave para un proxy HTTP/SOCKS (solo ProxyCommand, que depende
        // de la herramienta instalada): exportarla sin él conectaría directo sin avisar.
        if s.proxy.is_some() {
            warns.push(t!(CATALOG, "config.export.proxy", name = s.name));
            continue;
        }
        let mut lines: Vec<(&str, String)> = Vec::new();
        let mut put = |key: &'static str, val: Option<String>, raw: &str| match val {
            Some(v) => lines.push((key, v)),
            None => warns.push(t!(
                CATALOG,
                "config.export.not_exportable",
                name = s.name,
                key = key,
                raw = raw
            )),
        };
        put("HostName", ssh_value(&s.host, true), &s.host);
        if s.port != 22 {
            put("Port", Some(s.port.to_string()), "");
        }
        if let Some(u) = &s.user {
            put("User", ssh_value(u, true), u);
        }
        for f in &s.identity_files {
            let f = f.to_string_lossy();
            put("IdentityFile", ssh_value(&f, true), &f);
        }
        for f in &s.certificate_files {
            let f = f.to_string_lossy();
            put("CertificateFile", ssh_value(&f, true), &f);
        }
        if let Some(j) = &s.proxy_jump {
            put("ProxyJump", ssh_value(j, false), j);
        }
        if s.forward_agent {
            put("ForwardAgent", Some("yes".into()), "");
        }
        if s.forward_x11 {
            put("ForwardX11", Some("yes".into()), "");
            // Sin esta línea `ssh` reenviaría en modo no confiable.
            let trusted = if s.x11_untrusted { "no" } else { "yes" };
            put("ForwardX11Trusted", Some(trusted.into()), "");
        }
        for f in &s.forwards {
            let (key, val) = match f {
                Forward::Local {
                    bind,
                    port,
                    host,
                    host_port,
                } => (
                    "LocalForward",
                    format!(
                        "{} {}",
                        ssh_bind(bind, *port),
                        ssh_hostport(host, *host_port)
                    ),
                ),
                Forward::Remote {
                    bind,
                    port,
                    host,
                    host_port,
                } => (
                    "RemoteForward",
                    format!(
                        "{} {}",
                        ssh_bind(bind, *port),
                        ssh_hostport(host, *host_port)
                    ),
                ),
                Forward::Dynamic { bind, port } => ("DynamicForward", ssh_bind(bind, *port)),
            };
            // Sin entrecomillar: ssh_config separa origen y destino por espacio.
            if val.chars().any(char::is_control) || val.contains('"') {
                put(key, None, &val);
            } else {
                put(key, Some(val), "");
            }
        }
        if let Some(k) = s.keepalive_secs {
            put("ServerAliveInterval", Some(k.to_string()), "");
            if s.keepalive_max != DEFAULT_KEEPALIVE_MAX {
                put("ServerAliveCountMax", Some(s.keepalive_max.to_string()), "");
            }
        }
        put(
            "ConnectTimeout",
            Some(s.connect_timeout_secs.to_string()),
            "",
        );
        out.push_str(&format!("Host {}\n", s.name));
        for (k, v) in lines {
            out.push_str(&format!("    {k} {v}\n"));
        }
        out.push('\n');
    }
    (out, warns)
}

/// Resuelve un nombre de sesión guardada o `[user@]host[:port]`.
/// `None` si no es ni una sesión ni un destino válido.
pub fn resolve_target(sessions: &[SessionConfig], target: &str) -> Option<SessionConfig> {
    if let Some(s) = sessions.iter().find(|s| s.name == target) {
        return Some(s.clone());
    }
    let (user, hostport) = match target.rsplit_once('@') {
        Some((u, h)) if !u.is_empty() => (Some(u.to_string()), h),
        Some(_) => return None,
        None => (None, target),
    };
    let (host, port) = if let Some(rest) = hostport.strip_prefix('[') {
        let (h, after) = rest.split_once(']')?;
        let port = match after {
            "" => None,
            _ => Some(after.strip_prefix(':')?),
        };
        (h, port)
    } else if hostport.matches(':').count() == 1 {
        let (h, p) = hostport.split_once(':')?;
        (h, Some(p))
    } else {
        // Sin dos puntos, o IPv6 sin corchetes (sin puerto posible).
        (hostport, None)
    };
    if host.is_empty() || host.contains(char::is_whitespace) || host.contains(['@', '[', ']']) {
        return None;
    }
    let port = match port {
        None => 22,
        Some(p) => p.parse::<u16>().ok().filter(|&p| p != 0)?,
    };
    Some(SessionConfig {
        name: host.into(),
        host: host.into(),
        port,
        user,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {

    /// El primer fichero roto como error.
    fn estricta(dir: &Path) -> Result<Vec<SessionConfig>> {
        let (s, rotas) = load_sessions_with_errors(dir)?;
        rotas.into_iter().next().map_or(Ok(s), Err)
    }

    #[test]
    fn un_fichero_roto_no_oculta_los_demas_ni_se_sobrescribe() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("buena.toml"), "host = \"h\"\n").unwrap();
        std::fs::write(d.path().join("rota.toml"), "host = \"h\n").unwrap();
        std::fs::write(d.path().join("bin.toml"), [0xff, 0xfe]).unwrap();
        let nombres: Vec<String> = load_sessions(d.path())
            .unwrap()
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(nombres, ["buena"]);
        assert_eq!(load_sessions_with_errors(d.path()).unwrap().1.len(), 2);
        let nueva = SessionConfig {
            name: "rota".into(),
            host: "otro".into(),
            ..Default::default()
        };
        assert!(save_session(d.path(), &nueva).is_err());
        assert_eq!(
            std::fs::read_to_string(d.path().join("rota.toml")).unwrap(),
            "host = \"h\n"
        );
    }

    #[test]
    fn import_ssh_config_resuelve_el_alias_del_salto() {
        let d = tempfile::tempdir().unwrap();
        let cfg = d.path().join("config");
        std::fs::write(
            &cfg,
            "Host web\n ProxyJump bastion\nHost suelta\n ProxyJump ops@otro:23\n\
             Host sin\n ProxyJump none\n\
             Host bastion\n HostName 10.0.0.1\n User salto\n Port 2222\n ProxyJump fuera\n\
             Host fuera\n HostName ::1\n IdentityFile /k\n",
        )
        .unwrap();
        let (s, avisos) = import_with_env(&cfg, None, Some("yo")).unwrap();
        let salto = |n: &str| s.iter().find(|s| s.name == n).unwrap().proxy_jump.clone();
        assert_eq!(
            salto("web").as_deref(),
            Some("yo@[::1],salto@10.0.0.1:2222")
        );
        assert_eq!(salto("suelta").as_deref(), Some("ops@otro:23"));
        assert_eq!(salto("sin"), None);
        assert!(avisos.iter().any(|a| a.contains("fuera")), "{avisos:?}");
    }
    use super::*;

    fn s(name: &str) -> SessionConfig {
        SessionConfig {
            name: name.into(),
            host: format!("{name}.example"),
            ..Default::default()
        }
    }

    #[test]
    fn emulaciones_wyse_tvi_en_kebab_case() {
        for (nombre, e) in [
            ("sco-ansi", Emulation::ScoAnsi),
            ("wyse50", Emulation::Wyse50),
            ("wyse60", Emulation::Wyse60),
            ("tvi910", Emulation::Tvi910),
            ("tvi925", Emulation::Tvi925),
        ] {
            let t: TerminalProfile = toml::from_str(&format!("emulation = \"{nombre}\"")).unwrap();
            assert_eq!(t.emulation, e);
        }
    }

    #[test]
    fn proxy_valida_y_rechaza() {
        assert_eq!(
            parse_proxy("http://px.local:3128").unwrap(),
            (ProxyKind::Http, "px.local".into(), 3128)
        );
        assert_eq!(
            parse_proxy("socks5://[::1]:1080").unwrap(),
            (ProxyKind::Socks5, "::1".into(), 1080)
        );
        for malo in [
            "px:3128",
            "https://px:1",
            "http://px",
            "http://u:p@px:1",
            "http://px:1/x",
            "socks5://:1",
            "socks5://px:0",
            "socks5://px:70000",
        ] {
            assert!(parse_proxy(malo).is_err(), "{malo}");
        }
    }

    #[test]
    fn proxy_invalido_falla_al_cargar_y_el_ausente_no() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.toml"), "host = \"h\"\n").unwrap();
        assert_eq!(estricta(d.path()).unwrap()[0].proxy, None);
        std::fs::write(
            d.path().join("b.toml"),
            "host = \"h\"\nproxy = \"ftp://x:1\"\n",
        )
        .unwrap();
        assert!(estricta(d.path()).is_err());
    }

    #[test]
    fn encoding_por_defecto_y_validacion() {
        let old: SessionConfig = toml::from_str("name = \"a\"\nhost = \"h\"\n").unwrap();
        assert_eq!(old.encoding, "utf-8");
        assert!(!toml::to_string_pretty(&old).unwrap().contains("encoding"));
        assert!(encoding_for("iso-8859-1").is_some());
        assert!(encoding_for("Shift_JIS").is_some());
        assert!(encoding_for("utf-16le").is_none());
        assert!(encoding_for("no-existe").is_none());

        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("a.toml"),
            "host = \"h\"\nencoding = \"latin7-no\"\n",
        )
        .unwrap();
        assert!(estricta(d.path()).is_err());
        std::fs::remove_file(d.path().join("a.toml")).unwrap();
        std::fs::write(
            d.path().join("b.toml"),
            "host = \"h\"\nencoding = \"koi8-r\"\n",
        )
        .unwrap();
        assert_eq!(estricta(d.path()).unwrap()[0].encoding, "koi8-r");
    }

    #[test]
    fn ftp_is_encrypted_by_default_and_only_writes_what_changes() {
        let s: SessionConfig = toml::from_str("name = \"a\"\nprotocol = \"ftp\"\n").unwrap();
        assert_eq!(
            (s.protocol, s.ftp_security, s.ftp_active),
            (Protocol::Ftp, FtpSecurity::Tls, false)
        );
        assert!(!toml::to_string_pretty(&s).unwrap().contains("ftp_"));
        let p: SessionConfig =
            toml::from_str("name = \"a\"\nprotocol = \"ftp\"\nftp_security = \"plain\"\n").unwrap();
        assert_eq!(p.ftp_security, FtpSecurity::Plain);
    }

    #[test]
    fn rdp_fields_are_optional_and_roundtrip() {
        let old: SessionConfig = toml::from_str("name = \"a\"\nhost = \"h\"\n").unwrap();
        assert_eq!(old.rdp_quality, RdpQuality::Auto);
        assert!(!toml::to_string_pretty(&old).unwrap().contains("rdp"));
        let s: SessionConfig =
            toml::from_str("name = \"a\"\nprotocol = \"rdp\"\nrdp_quality = \"low\"\n").unwrap();
        assert_eq!(
            (s.protocol, s.rdp_quality),
            (Protocol::Rdp, RdpQuality::Low)
        );
        let back: SessionConfig = toml::from_str(&toml::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn rdp_via_is_optional_and_only_written_when_set() {
        let old: SessionConfig = toml::from_str("name = \"a\"\nprotocol = \"rdp\"\n").unwrap();
        assert_eq!(old.rdp_via, None);
        assert!(!toml::to_string_pretty(&old).unwrap().contains("rdp_via"));
        let via: SessionConfig =
            toml::from_str("name = \"a\"\nprotocol = \"rdp\"\nrdp_via = \"bastion\"\n").unwrap();
        assert_eq!(via.rdp_via.as_deref(), Some("bastion"));
        assert!(
            toml::to_string_pretty(&via)
                .unwrap()
                .contains("rdp_via = \"bastion\"")
        );
    }

    #[test]
    fn rdp_audio_and_drive_are_off_by_default_and_only_written_when_on() {
        let s: SessionConfig = toml::from_str("name = \"a\"\nprotocol = \"rdp\"\n").unwrap();
        assert!(!s.rdp_audio && s.rdp_drive.is_none() && !s.rdp_drive_write);
        let text = toml::to_string(&s).unwrap();
        assert!(!text.contains("rdp_audio") && !text.contains("rdp_drive"));
        let on: SessionConfig = toml::from_str(
            "name = \"a\"\nprotocol = \"rdp\"\nrdp_audio = true\nrdp_drive = \"/tmp/x\"\n",
        )
        .unwrap();
        assert!(on.rdp_audio && !on.rdp_drive_write);
        assert_eq!(
            on.rdp_drive.as_deref(),
            Some(std::path::Path::new("/tmp/x"))
        );
    }

    #[test]
    fn rdp_clipboard_is_on_by_default_and_only_written_when_off() {
        let s: SessionConfig = toml::from_str("name = \"a\"\nprotocol = \"rdp\"\n").unwrap();
        assert!(s.rdp_clipboard);
        let off: SessionConfig =
            toml::from_str("name = \"a\"\nprotocol = \"rdp\"\nrdp_clipboard = false\n").unwrap();
        assert!(!off.rdp_clipboard);
        assert!(
            toml::to_string_pretty(&off)
                .unwrap()
                .contains("rdp_clipboard = false")
        );
        assert!(
            !toml::to_string_pretty(&s)
                .unwrap()
                .contains("rdp_clipboard")
        );
    }

    #[test]
    fn load_missing_dir_is_empty() {
        let d = tempfile::tempdir().unwrap();
        assert!(load_sessions(&d.path().join("nope")).unwrap().is_empty());
    }

    #[test]
    fn otp_link_is_optional_and_prompt_defaults_to_code() {
        // Sesión antigua, sin el campo `otp`: carga y no vincula nada.
        let old: SessionConfig = toml::from_str("name = \"a\"\nhost = \"h\"\n").unwrap();
        assert_eq!(old.otp, None);
        // Sin `prompt`, el patrón es "code".
        let s: SessionConfig = toml::from_str("name = \"a\"\n[otp]\nentry = \"acme\"\n").unwrap();
        assert_eq!(
            s.otp,
            Some(OtpLink {
                entry: "acme".into(),
                prompt: "code".into()
            })
        );
        // Sin vínculo no se escribe la tabla.
        assert!(!toml::to_string_pretty(&old).unwrap().contains("otp"));
        let back: SessionConfig = toml::from_str(&toml::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn save_then_load_sorted_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("sessions");
        let mut b = s("b");
        b.user = Some("root".into());
        b.log = Some(LogConfig::default());
        b.identity_files = vec![PathBuf::from("/k/id")];
        let pb = save_session(&dir, &b).unwrap();
        assert_eq!(pb, dir.join("b.toml"));
        save_session(&dir, &s("a")).unwrap();
        std::fs::write(dir.join("notes.txt"), "ignorar").unwrap();
        // Sobrescribir es válido.
        save_session(&dir, &b).unwrap();
        let got = load_sessions(&dir).unwrap();
        assert_eq!(got, vec![s("a"), b]);
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            3,
            "sin temporales"
        );
    }

    #[test]
    fn load_partial_toml_uses_defaults_and_stem_name() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("x.toml"), "host = \"h\"\nport = 2200\n").unwrap();
        let got = load_sessions(d.path()).unwrap();
        assert_eq!(
            (got[0].name.as_str(), got[0].host.as_str(), got[0].port),
            ("x", "h", 2200)
        );
        assert_eq!(got[0].max_auth_attempts, 3);
    }

    #[test]
    fn load_invalid_toml_is_parse_error() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("bad.toml"), "port = \"no\"").unwrap();
        assert!(matches!(estricta(d.path()), Err(Error::Parse { .. })));
    }

    #[test]
    fn delete_removes_file_and_is_idempotent() {
        let d = tempfile::tempdir().unwrap();
        save_session(d.path(), &s("uno")).unwrap();
        delete_session(d.path(), "uno").unwrap();
        assert!(load_sessions(d.path()).unwrap().is_empty());
        delete_session(d.path(), "uno").unwrap();
        for n in ["", "..", "a/b"] {
            assert!(delete_session(d.path(), n).is_err(), "{n:?}");
        }
    }

    #[test]
    fn save_rejects_path_traversal_names() {
        let d = tempfile::tempdir().unwrap();
        for n in ["", "..", "a/b", "a\\b"] {
            assert!(save_session(d.path(), &s(n)).is_err(), "{n:?}");
        }
    }

    #[test]
    fn import_ssh_config_basic() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config");
        std::fs::write(
            &p,
            r#"
# global
Include ~/.ssh/conf.d/*
ServerAliveInterval 60

Host web
    HostName 10.0.0.5
    User deploy
    Port 2222
    IdentityFile ~/.ssh/id_web
    IdentityFile "/abs/key"
    CertificateFile ~/.ssh/id_web-cert.pub
    ProxyJump bastion
    ForwardAgent yes
    HostName ignored.later
    Port 99

Host db cache
    HostName=db.internal

Host *.wild
    User nobody

Host *
    User everyone

Match host foo
    User matched

Host bare
Host late
    Port nope
    Port 2200
"#,
        )
        .unwrap();
        let got = import_ssh_config(&p).unwrap();
        let names: Vec<_> = got.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["web", "db", "cache", "bare", "late"]);
        let web = &got[0];
        assert_eq!((web.host.as_str(), web.port), ("10.0.0.5", 2222));
        assert_eq!(web.user.as_deref(), Some("deploy"));
        assert_eq!(web.proxy_jump.as_deref(), Some("bastion"));
        assert_eq!(web.identity_files.len(), 2);
        assert_eq!(web.certificate_files.len(), 1);
        assert!(web.certificate_files[0].ends_with(".ssh/id_web-cert.pub"));
        assert!(!web.identity_files[0].to_string_lossy().starts_with('~'));
        assert!(web.identity_files[0].ends_with(".ssh/id_web"));
        assert_eq!(web.identity_files[1], PathBuf::from("/abs/key"));
        assert_eq!(
            (got[1].host.as_str(), got[2].host.as_str()),
            ("db.internal", "db.internal")
        );
        assert_eq!(
            (got[3].host.as_str(), got[3].port, got[3].user.clone()),
            ("bare", 22, None)
        );
        assert_eq!(got[4].port, 2200);
    }

    #[test]
    fn import_merges_repeated_aliases_first_value_wins() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config");
        std::fs::write(
            &p,
            "Host web\n HostName 10.0.0.5\n\nHost web db\n User deploy\n HostName other\n",
        )
        .unwrap();
        let got = import_ssh_config(&p).unwrap();
        let names: Vec<_> = got.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["web", "db"]);
        assert_eq!(got[0].host, "10.0.0.5");
        assert_eq!(got[0].user.as_deref(), Some("deploy"));
        assert_eq!(got[1].host, "other");
    }

    #[test]
    fn import_expands_tokens_and_warns_on_unknown() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config");
        std::fs::write(
            &p,
            "Host web\n User bob\n HostName %h.example.com\n IdentityFile %d/.ssh/%r_%u_100%%\n IdentityFile ~/k\n IdentityFile /x/%p\n",
        )
        .unwrap();
        let (got, warns) = import_with_env(&p, Some(Path::new("/home/me")), Some("local")).unwrap();
        assert_eq!(got[0].host, "web.example.com");
        assert_eq!(
            got[0].identity_files,
            [
                PathBuf::from("/home/me/.ssh/bob_local_100%"),
                PathBuf::from("/home/me/k")
            ]
        );
        assert!(warns.iter().any(|w| w.contains("web") && w.contains("%p")));
        // Token desconocido en HostName: se omite y se conserva el alias.
        std::fs::write(&p, "Host a\n HostName %z\n").unwrap();
        let (got, warns) = import_with_env(&p, None, None).unwrap();
        assert_eq!(got[0].host, "a");
        assert_eq!(warns.len(), 1);
    }

    #[test]
    fn import_report_lists_ignored_security_directives() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config");
        std::fs::write(
            &p,
            "Include conf.d/*\nHost web\n ProxyCommand nc %h 22\n ForwardAgent yes\n StrictHostKeyChecking no\n HostKeyAlias x\n UserKnownHostsFile /dev/null\n IdentitiesOnly yes\nMatch host foo\n User m\n",
        )
        .unwrap();
        let (got, warns) = import_ssh_config_report(&p).unwrap();
        assert_eq!(got.len(), 1);
        for dir in [
            "include",
            "proxycommand",
            "forwardagent",
            "stricthostkeychecking",
            "hostkeyalias",
            "userknownhostsfile",
            "identitiesonly",
            "match",
        ] {
            assert!(
                warns.iter().any(|w| w.contains(dir)),
                "falta aviso de {dir}"
            );
        }
        assert!(
            warns
                .iter()
                .any(|w| w.starts_with("web:") && w.contains("proxycommand"))
        );
        assert_eq!(got[0].user, None);
    }

    #[test]
    fn import_ssh_config_missing_file_errors_and_empty_ok() {
        let d = tempfile::tempdir().unwrap();
        assert!(import_ssh_config(&d.path().join("nope")).is_err());
        let p = d.path().join("empty");
        std::fs::write(&p, "").unwrap();
        assert!(import_ssh_config(&p).unwrap().is_empty());
    }

    #[test]
    fn resolve_saved_session_wins() {
        let mut saved = s("prod");
        saved.port = 2022;
        let got = resolve_target(&[saved.clone()], "prod").unwrap();
        assert_eq!(got, saved);
    }

    #[test]
    fn resolve_adhoc_targets() {
        let r = |t| resolve_target(&[], t);
        let h = r("example.com").unwrap();
        assert_eq!((h.host.as_str(), h.port, h.user), ("example.com", 22, None));
        let h = r("bob@example.com:2222").unwrap();
        assert_eq!(
            (h.host.as_str(), h.port, h.user.as_deref()),
            ("example.com", 2222, Some("bob"))
        );
        let h = r("[::1]:2200").unwrap();
        assert_eq!((h.host.as_str(), h.port), ("::1", 2200));
        let h = r("u@[fe80::1]").unwrap();
        assert_eq!(
            (h.host.as_str(), h.port, h.user.as_deref()),
            ("fe80::1", 22, Some("u"))
        );
        let h = r("2001:db8::1").unwrap();
        assert_eq!((h.host.as_str(), h.port), ("2001:db8::1", 22));
    }

    #[test]
    fn parse_key_bytes_escapes_and_utf8() {
        assert_eq!(parse_key_bytes("\\eOP").unwrap(), vec![0x1b, b'O', b'P']);
        assert_eq!(
            parse_key_bytes("\\r\\n\\t\\\\").unwrap(),
            b"\r\n\t\\".to_vec()
        );
        assert_eq!(
            parse_key_bytes("\\x7f\\x1B\\xfF").unwrap(),
            vec![0x7f, 0x1b, 0xff]
        );
        assert_eq!(parse_key_bytes("ñ€").unwrap(), "ñ€".as_bytes().to_vec());
        assert_eq!(parse_key_bytes("").unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn parse_key_bytes_rejects_bad_escapes() {
        for bad in ["\\q", "\\x", "\\x4", "\\xZZ", "\\x4G", "fin\\"] {
            assert!(parse_key_bytes(bad).is_err(), "{bad}");
        }
        assert!(parse_key_bytes("\\q").unwrap_err().contains("desconocido"));
        assert!(parse_key_bytes("\\x4").unwrap_err().contains("incompleto"));
    }

    #[test]
    fn app_config_missing_file_is_default() {
        let d = tempfile::tempdir().unwrap();
        let got = load_app_config(&d.path().join("config.toml")).unwrap();
        assert_eq!(got, AppConfig::default());
    }

    #[test]
    fn app_config_partial_keeps_default_bindings() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        std::fs::write(&p, "[bindings]\nquit = \"w\"\n").unwrap();
        let got = load_app_config(&p).unwrap();
        let def = AppConfig::default();
        assert_eq!(got.bindings.get("quit").map(String::as_str), Some("w"));
        assert_eq!(got.bindings.len(), def.bindings.len());
        assert_eq!(got.bindings.get("help"), def.bindings.get("help"));
        assert_eq!(got.prefix, def.prefix);
    }

    #[test]
    fn app_config_changed_prefix_and_terminal_defaults() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        std::fs::write(
            &p,
            "prefix = \"ctrl+a\"\n[default_terminal]\nscrollback = 5\n",
        )
        .unwrap();
        let got = load_app_config(&p).unwrap();
        assert_eq!(got.prefix, "ctrl+a");
        assert_eq!(got.bindings, AppConfig::default().bindings);
        assert_eq!(got.default_terminal.scrollback, 5);
        assert_eq!(got.default_terminal.theme, "default");
        // Ficheros antiguos sin `language`: automático.
        assert_eq!(got.language, "auto");
    }

    #[test]
    fn set_language_pref_conserva_el_resto() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        std::fs::write(
            &p,
            "# mi config\nprefix = \"ctrl+b\"\nlanguage = \"es\"\n\n[bindings]\nquit = \"w\"\n",
        )
        .unwrap();
        set_language_pref(&p, "en").unwrap();
        let txt = std::fs::read_to_string(&p).unwrap();
        assert!(txt.starts_with("# mi config\n"));
        let c = load_app_config(&p).unwrap();
        assert_eq!((c.language.as_str(), c.prefix.as_str()), ("en", "ctrl+b"));
        assert_eq!(c.bindings["quit"], "w");
        // Sin clave: se añade antes de la primera tabla; sin fichero: se crea.
        std::fs::write(&p, "[bindings]\nquit = \"w\"\n").unwrap();
        set_language_pref(&p, "auto").unwrap();
        assert_eq!(load_app_config(&p).unwrap().bindings["quit"], "w");
        let q = d.path().join("nuevo.toml");
        set_language_pref(&q, "es").unwrap();
        assert_eq!(load_app_config(&q).unwrap().language, "es");
    }

    #[test]
    fn app_config_language_se_lee() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        std::fs::write(&p, "language = \"en\"\n").unwrap();
        assert_eq!(load_app_config(&p).unwrap().language, "en");
    }

    #[test]
    fn app_config_unknown_action_is_parse_error() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        std::fs::write(&p, "[bindings]\nfly = \"f\"\n").unwrap();
        let err = load_app_config(&p).unwrap_err();
        assert!(
            matches!(&err, Error::Parse { msg, .. } if msg.contains("fly")),
            "{err}"
        );
    }

    #[test]
    fn app_config_duplicate_key_is_parse_error() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        // quit pasa a "c", que ya es new-tab por defecto.
        std::fs::write(&p, "[bindings]\nquit = \"c\"\n").unwrap();
        let err = load_app_config(&p).unwrap_err();
        assert!(
            matches!(&err, Error::Parse { msg, .. } if msg.contains("misma tecla")),
            "{err}"
        );
    }

    #[test]
    fn normalize_folder_rules() {
        assert_eq!(normalize_folder("/a//b/"), Some("a/b".into()));
        assert_eq!(normalize_folder(""), Some(String::new()));
        assert_eq!(normalize_folder("/"), Some(String::new()));
        assert_eq!(normalize_folder("a/./b"), None);
        assert_eq!(normalize_folder("a/../b"), None);
    }

    #[test]
    fn session_tree_includes_intermediate_folders() {
        let mk = |name: &str, folder: &str| SessionConfig {
            folder: folder.into(),
            ..s(name)
        };
        let v = vec![
            mk("z", "a/b/c"),
            mk("y", ""),
            mk("x", "a/b/c"),
            mk("w", "bad/.."),
        ];
        let tree = session_tree(&v);
        let keys: Vec<&str> = tree.iter().map(|(f, _)| f.as_str()).collect();
        assert_eq!(keys, vec!["", "a", "a/b", "a/b/c"]);
        let (_, leaf) = &tree[3];
        assert_eq!(
            leaf.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["x", "z"]
        );
        assert!(tree[1].1.is_empty() && tree[2].1.is_empty());
        assert_eq!(tree[0].1[0].name, "w", "carpeta inválida = raíz");
    }

    #[test]
    fn save_normalizes_folder_and_rejects_invalid() {
        let d = tempfile::tempdir().unwrap();
        let mut a = s("a");
        a.folder = "/clientes//acme/".into();
        save_session(d.path(), &a).unwrap();
        assert_eq!(load_sessions(d.path()).unwrap()[0].folder, "clientes/acme");
        a.folder = "x/../y".into();
        assert!(matches!(
            save_session(d.path(), &a),
            Err(Error::Parse { .. })
        ));
    }

    #[test]
    fn load_invalid_folder_becomes_root() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("f.toml"),
            "host = \"h\"\nfolder = \"a/../b\"\n",
        )
        .unwrap();
        let got = load_sessions(d.path()).unwrap();
        assert_eq!(got[0].folder, "");
    }

    #[test]
    fn pre_phase2_session_toml_loads_with_defaults() {
        let d = tempfile::tempdir().unwrap();
        let text = "name = \"vieja\"\nhost = \"h.example\"\nport = 22\nuser = \"ana\"\n\
            auth = [\"agent\", \"public-key\"]\nidentity_files = []\nlegacy_algorithms = false\n\
            term = \"xterm-256color\"\nmax_auth_attempts = 3\nconnect_timeout_secs = 15\n\
            keepalive_secs = 30\n";
        std::fs::write(d.path().join("vieja.toml"), text).unwrap();
        let got = load_sessions(d.path()).unwrap();
        assert_eq!(got[0].terminal, TerminalProfile::default());
        assert_eq!(got[0].folder, "");
        assert_eq!(got[0].user.as_deref(), Some("ana"));
    }

    #[test]
    fn tls_revocation_is_off_by_default_and_parses() {
        let vacia: SessionConfig = toml::from_str("host = \"h\"").unwrap();
        assert_eq!(vacia.tls_revocation.mode, RevocationMode::Off);
        // Por defecto no se escribe en el fichero.
        assert!(!toml::to_string(&vacia).unwrap().contains("tls_revocation"));
        let s: SessionConfig = toml::from_str(
            "host = \"h\"\n[tls_revocation]\nmode = \"strict\"\ncrl_files = [\"/x/a.crl\"]\n",
        )
        .unwrap();
        assert_eq!(s.tls_revocation.mode, RevocationMode::Strict);
        assert_eq!(s.tls_revocation.crl_files, [PathBuf::from("/x/a.crl")]);
    }

    #[test]
    fn keepalive_y_reconexion_con_defaults_y_roundtrip() {
        // Un fichero anterior a estos campos carga con los valores por defecto.
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("v.toml"), "host = \"h\"\n").unwrap();
        let s = &load_sessions(d.path()).unwrap()[0];
        assert_eq!(s.keepalive_max, 3);
        assert_eq!(s.reconnect_attempts, 0);
        // Con los valores por defecto no se serializan; con otros, sí y vuelven iguales.
        let txt = toml::to_string(s).unwrap();
        assert!(!txt.contains("keepalive_max") && !txt.contains("reconnect_attempts"));
        let c = SessionConfig {
            keepalive_max: 5,
            reconnect_attempts: 4,
            ..s.clone()
        };
        let back: SessionConfig = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn partial_terminal_table_keeps_other_defaults() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("t.toml"),
            "host = \"h\"\n[terminal]\nscrollback = 7\n",
        )
        .unwrap();
        let got = load_sessions(d.path()).unwrap();
        let def = TerminalProfile::default();
        assert_eq!(got[0].terminal.scrollback, 7);
        assert_eq!(got[0].terminal.emulation, def.emulation);
        assert_eq!(got[0].terminal.backspace, def.backspace);
        assert_eq!(got[0].terminal.theme, def.theme);
        assert!(got[0].terminal.keymap.is_empty());
    }

    #[test]
    fn resolve_rejects_garbage() {
        for t in [
            "",
            "@host",
            "host:",
            "host:0",
            "host:99999",
            "host:abc",
            "[::1",
            "[::1]x",
            "a b",
            "[]:22",
        ] {
            assert!(resolve_target(&[], t).is_none(), "{t:?}");
        }
    }

    #[test]
    fn esquema_sin_version_es_v1_y_carga_igual() {
        let d = tempfile::tempdir().unwrap();
        let antiguo = "name = \"a\"\nhost = \"h\"\nport = 2200\nuser = \"root\"\n";
        std::fs::write(d.path().join("a.toml"), antiguo).unwrap();
        let directo: SessionConfig = toml::from_str(antiguo).unwrap();
        assert_eq!(load_sessions(d.path()).unwrap(), vec![directo]);
        // Con `version = 1` explícita, idéntico.
        std::fs::write(d.path().join("a.toml"), format!("version = 1\n{antiguo}")).unwrap();
        assert_eq!(load_sessions(d.path()).unwrap()[0].port, 2200);
        // Guardar no escribe la versión mientras sea 1.
        save_session(d.path(), &s("b")).unwrap();
        let b = std::fs::read_to_string(d.path().join("b.toml")).unwrap();
        assert!(!b.contains("version"));
    }

    #[test]
    fn esquema_futuro_o_invalido_se_rechaza() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x.toml");
        for malo in [
            "version = 2\nhost = \"h\"",
            "version = \"1\"",
            "version = 0",
        ] {
            std::fs::write(&f, malo).unwrap();
            let e = estricta(d.path()).unwrap_err().to_string();
            assert!(
                e.contains("version") || e.contains("esquema"),
                "{malo}: {e}"
            );
        }
        std::fs::write(&f, "version = 2").unwrap();
        assert!(
            estricta(d.path())
                .unwrap_err()
                .to_string()
                .contains("actualiza")
        );
        let cfg = d.path().join("config.toml");
        std::fs::write(&cfg, "version = 9\nprefix = \"ctrl+a\"").unwrap();
        assert!(load_app_config(&cfg).is_err());
        std::fs::write(&cfg, "prefix = \"ctrl+a\"").unwrap();
        assert_eq!(load_app_config(&cfg).unwrap().prefix, "ctrl+a");
    }

    #[test]
    fn migrate_sin_pasos_devuelve_el_documento() {
        let doc: toml::Value = toml::from_str("host = \"h\"").unwrap();
        assert_eq!(migrate(doc.clone(), 1), doc);
    }

    #[test]
    fn export_ssh_config_distingue_el_modo_x11() {
        for (x11_untrusted, linea) in [
            (false, "ForwardX11Trusted yes"),
            (true, "ForwardX11Trusted no"),
        ] {
            let c = SessionConfig {
                name: "x".into(),
                host: "h".into(),
                forward_x11: true,
                x11_untrusted,
                ..Default::default()
            };
            let (texto, _) = export_ssh_config(&[c]);
            assert!(texto.contains(linea), "{texto}");
        }
    }

    #[test]
    fn export_ssh_config_ida_y_vuelta() {
        let a = SessionConfig {
            name: "prod".into(),
            host: "10.0.0.5".into(),
            port: 2222,
            user: Some("deploy".into()),
            identity_files: vec![PathBuf::from("/k/id 1"), PathBuf::from("/k/100%")],
            proxy_jump: Some("bastion".into()),
            forward_agent: true,
            forwards: vec![
                Forward::Local {
                    bind: "127.0.0.1".into(),
                    port: 8080,
                    host: "::1".into(),
                    host_port: 80,
                },
                Forward::Dynamic {
                    bind: "127.0.0.1".into(),
                    port: 1080,
                },
            ],
            ..Default::default()
        };
        let b = s("simple");
        let telnet = SessionConfig {
            name: "t".into(),
            protocol: Protocol::Telnet,
            ..Default::default()
        };
        let raro = SessionConfig {
            name: "con espacio".into(),
            ..Default::default()
        };
        let (texto, avisos) = export_ssh_config(&[a.clone(), b.clone(), telnet, raro]);
        assert_eq!(avisos.len(), 2, "{avisos:?}");
        assert!(
            texto.contains("IdentityFile \"/k/id 1\"") && texto.contains("ServerAliveInterval 30")
        );
        assert!(texto.contains("LocalForward 127.0.0.1:8080 [::1]:80"));
        // Bind vacío (127.0.0.1 en FrikiTerm) nunca como `:puerto`, que en ssh_config es «todas las interfaces».
        let local = SessionConfig {
            name: "local".into(),
            host: "h".into(),
            forwards: vec![
                Forward::Local {
                    bind: String::new(),
                    port: 8081,
                    host: "web".into(),
                    host_port: 80,
                },
                Forward::Dynamic {
                    bind: String::new(),
                    port: 1081,
                },
            ],
            ..Default::default()
        };
        let con_proxy = SessionConfig {
            name: "px".into(),
            host: "h".into(),
            proxy: Some("socks5://127.0.0.1:1080".into()),
            ..Default::default()
        };
        let con_cert = SessionConfig {
            name: "cert".into(),
            host: "h".into(),
            certificate_files: vec!["/k/id-cert.pub".into()],
            ..Default::default()
        };
        let (t3, w3) = export_ssh_config(&[con_proxy, con_cert]);
        assert!(
            !t3.contains("Host px") && w3.iter().any(|w| w.contains("proxy")),
            "{t3}"
        );
        assert!(t3.contains("CertificateFile /k/id-cert.pub"), "{t3}");
        let (t2, _) = export_ssh_config(&[local]);
        assert!(
            t2.contains("LocalForward 8081 web:80") && t2.contains("DynamicForward 1081"),
            "{t2}"
        );
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config");
        std::fs::write(&p, &texto).unwrap();
        let (got, w) = import_with_env(&p, None, None).unwrap();
        let campos = |s: &SessionConfig| {
            (
                s.name.clone(),
                s.host.clone(),
                s.port,
                s.user.clone(),
                s.identity_files.clone(),
                s.proxy_jump.clone(),
            )
        };
        assert_eq!(
            got.iter().map(campos).collect::<Vec<_>>(),
            vec![campos(&a), campos(&b)]
        );
        // El import avisa de lo que ignora a propósito (ForwardAgent y forwards), nada más.
        assert!(w.iter().all(|x| x.contains("forward")), "{w:?}");
    }

    #[test]
    fn export_ssh_config_no_inyecta_directivas() {
        let a = SessionConfig {
            name: "x".into(),
            host: "h\nProxyCommand evil".into(),
            ..Default::default()
        };
        let (texto, avisos) = export_ssh_config(&[a]);
        assert!(!texto.contains("evil") && avisos.len() == 1);
    }

    /// Escribe `<dir>/<nombre>.toml` a mano, como lo haría el usuario.
    fn escribe(dir: &Path, nombre: &str, toml: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(format!("{nombre}.toml")), toml).unwrap();
    }

    #[test]
    fn plantilla_simple_hereda_lo_que_el_fichero_no_escribe() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        escribe(
            dir,
            "base",
            "host = \"base.example\"\nport = 2200\nterm = \"linux\"\nis_template = true\n",
        );
        escribe(dir, "web", "template = \"base\"\nhost = \"web.example\"\n");
        let got = load_sessions(dir).unwrap();
        let web = got.iter().find(|s| s.name == "web").unwrap();
        assert_eq!(web.host, "web.example");
        assert_eq!(web.port, 2200);
        assert_eq!(web.term, "linux");
        assert_eq!(web.template.as_deref(), Some("base"));
        assert!(!web.is_template);
        let base = got.iter().find(|s| s.name == "base").unwrap();
        assert!(base.is_template && base.template.is_none());
    }

    #[test]
    fn plantilla_en_cadena_y_sobrescritura() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        escribe(
            dir,
            "a",
            "port = 2200\nterm = \"linux\"\n[terminal]\ntheme = \"solarized\"\n",
        );
        escribe(
            dir,
            "b",
            "template = \"a\"\nterm = \"vt100\"\n[terminal]\nscrollback = 500\n",
        );
        escribe(
            dir,
            "c",
            "template = \"b\"\nhost = \"c.example\"\nport = 22\n",
        );
        let got = load_sessions(dir).unwrap();
        let c = got.iter().find(|s| s.name == "c").unwrap();
        assert_eq!(
            (c.host.as_str(), c.port, c.term.as_str()),
            ("c.example", 22, "vt100")
        );
        assert_eq!(c.terminal.theme, "solarized", "sub-tabla heredada de a");
        assert_eq!(c.terminal.scrollback, 500, "sub-tabla de b");
    }

    #[test]
    fn plantilla_ciclo_y_profundidad_son_error_claro() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        escribe(dir, "x", "template = \"y\"\n");
        escribe(dir, "y", "template = \"x\"\n");
        let msg = estricta(dir).unwrap_err().to_string();
        assert!(
            msg.contains("circular") && msg.contains("x -> y -> x"),
            "{msg}"
        );

        let d2 = tempfile::tempdir().unwrap();
        escribe(d2.path(), "s0", "port = 1\n");
        for i in 1..=MAX_TEMPLATE_DEPTH {
            escribe(
                d2.path(),
                &format!("s{i}"),
                &format!("template = \"s{}\"\n", i - 1),
            );
        }
        let msg = estricta(d2.path()).unwrap_err().to_string();
        assert!(msg.contains("más profunda"), "{msg}");
    }

    #[test]
    fn plantilla_en_uso_no_se_borra() {
        let d = tempfile::tempdir().unwrap();
        escribe(d.path(), "base", "port = 2200\n");
        escribe(d.path(), "web", "template = \"base\"\nhost = \"h\"\n");
        let msg = delete_session(d.path(), "base").unwrap_err().to_string();
        assert!(msg.contains("plantilla de: web"), "{msg}");
        delete_session(d.path(), "web").unwrap();
        delete_session(d.path(), "base").unwrap();
        assert!(load_sessions(d.path()).unwrap().is_empty());
    }

    #[test]
    fn plantilla_inexistente_nombra_la_plantilla() {
        let d = tempfile::tempdir().unwrap();
        escribe(d.path(), "web", "template = \"fantasma\"\nhost = \"h\"\n");
        let msg = estricta(d.path()).unwrap_err().to_string();
        assert!(msg.contains("`fantasma` no existe"), "{msg}");
    }

    #[test]
    fn guardar_con_plantilla_no_aplana_la_herencia() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("sessions");
        escribe(&dir, "base", "host = \"base.example\"\nport = 2200\n");
        let mut web = s("web");
        web.host = "base.example".into();
        web.port = 2200;
        web.template = Some("base".into());
        save_session(&dir, &web).unwrap();
        let texto = std::fs::read_to_string(dir.join("web.toml")).unwrap();
        assert!(
            !texto.contains("port") && !texto.contains("host"),
            "{texto}"
        );
        assert_eq!(load_sessions(&dir).unwrap()[1], web);
    }

    #[test]
    fn guardar_importadas_no_pisa_salvo_force() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("sessions");
        let uno = SessionConfig {
            name: "uno".into(),
            host: "10.0.0.1".into(),
            ..Default::default()
        };
        let dos = SessionConfig {
            name: "dos".into(),
            ..uno.clone()
        };
        let mut avisos = Vec::new();
        let importadas = [uno.clone(), dos.clone(), uno.clone()];
        // Dentro del mismo lote, el segundo «uno» también se omite.
        let g = guardar_importadas(&dir, &importadas, false, &mut avisos).unwrap();
        assert_eq!(
            g,
            Guardadas {
                escritas: 2,
                omitidas: 1
            }
        );
        let g = guardar_importadas(&dir, &[dos], false, &mut avisos).unwrap();
        assert_eq!(
            g,
            Guardadas {
                escritas: 0,
                omitidas: 1
            }
        );
        let g = guardar_importadas(&dir, &[uno], true, &mut avisos).unwrap();
        assert_eq!(
            g,
            Guardadas {
                escritas: 1,
                omitidas: 0
            }
        );
        assert!(avisos.is_empty());
    }
    #[test]
    fn borrar_un_host_olvida_su_contrasena_solo_si_nadie_la_usa() {
        let d = tempfile::tempdir().unwrap();
        for (n, user) in [
            ("a", "user = \"ana\"\n"),
            ("b", "user = \"ana\"\n"),
            ("c", ""),
        ] {
            std::fs::write(
                d.path().join(format!("{n}.toml")),
                format!("host = \"srv\"\n{user}"),
            )
            .unwrap();
        }
        let mut olvidadas = Vec::new();
        let mut borrar = |n: &str| {
            delete_session_and_password(d.path(), n, Some("yo"), |a| {
                olvidadas.push(a.to_string());
                Ok(())
            })
            .unwrap();
        };
        borrar("a"); // "b" usa la misma entrada
        borrar("b");
        borrar("c"); // sin usuario: el local
        borrar("c"); // ya no existe
        assert_eq!(olvidadas, ["password:ana@srv:22", "password:yo@srv:22"]);
    }
}
