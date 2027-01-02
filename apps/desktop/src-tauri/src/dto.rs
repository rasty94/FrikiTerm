//! DTO del contrato Rust <-> UI. Espejo exacto de `src/lib/types.ts` (solo T0 lo toca).
//! Los tipos de friki-core (`SessionConfig`, `Forward`) conservan su serde nativo.

use friki_core::config::{Forward, SessionConfig};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{CmdError, ErrorKind};

pub type TermId = u64;
pub type ConnId = u64;
pub type RdpId = u64;
pub type SftpId = u64;
pub type PromptId = u64;
pub type JobId = u64;
pub type ForwardId = u64;

// ---- Prompts y eventos globales ----

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbdPrompt {
    pub text: String,
    pub echo: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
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

/// Tipo de respuesta que espera un prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    HostKey,
    Secret,
    Multi,
}

impl Prompt {
    pub fn kind(&self) -> PromptKind {
        match self {
            Prompt::HostKeyUnknown { .. } | Prompt::HostKeyChanged { .. } => PromptKind::HostKey,
            Prompt::Password { .. } | Prompt::Passphrase { .. } => PromptKind::Secret,
            Prompt::KbdInteractive { .. } => PromptKind::Multi,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HostKeyDecision {
    Reject,
    AcceptOnce,
    AcceptAndSave,
}

/// Los secretos se deserializan directamente a `Zeroizing`.
#[derive(Debug, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PromptAnswer {
    HostKey {
        decision: HostKeyDecision,
    },
    Secret {
        value: Option<Zeroizing<String>>,
        remember: bool,
    },
    Multi {
        values: Option<Vec<Zeroizing<String>>>,
    },
}

impl PromptAnswer {
    pub fn kind(&self) -> PromptKind {
        match self {
            PromptAnswer::HostKey { .. } => PromptKind::HostKey,
            PromptAnswer::Secret { .. } => PromptKind::Secret,
            PromptAnswer::Multi { .. } => PromptKind::Multi,
        }
    }
}

/// Refleja `friki_xfer::queue::QueueEvent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TransferEvent {
    Started {
        id: JobId,
        file: String,
        total: Option<u64>,
        /// Bytes que ya estaban en el destino (reanudación).
        offset: u64,
    },
    Progress {
        id: JobId,
        file: String,
        done: u64,
    },
    Retrying {
        id: JobId,
        attempt: u32,
        error: String,
    },
    Finished {
        id: JobId,
        bytes: u64,
    },
    Failed {
        id: JobId,
        error: String,
        error_kind: ErrorKind,
    },
    Cancelled {
        id: JobId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardStatus {
    pub id: ForwardId,
    pub spec: Forward,
    pub listen: String,
    pub active: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AppEvent {
    Prompt {
        id: PromptId,
        prompt: Prompt,
    },
    Transfer {
        sftp: SftpId,
        ev: TransferEvent,
    },
    Forward {
        conn: ConnId,
        status: ForwardStatus,
    },
    ConnClosed {
        conn: ConnId,
        reason: Option<String>,
    },
    /// El prompt ya no espera respuesta (plazo vencido o cancelado): la UI debe cerrar su modal.
    PromptDone {
        id: PromptId,
    },
    /// Aviso para mostrar tal cual (ya traducido).
    Notice {
        message: String,
    },
}

// ---- Terminal ----

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TermTarget {
    Saved { name: String },
    Quick { spec: Box<SessionConfig> },
    Local,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TermEvent {
    Opened {
        conn: Option<ConnId>,
        warnings: Vec<String>,
        negotiated: Option<String>,
        forwards: Vec<ForwardStatus>,
        /// Sesión serie: admite enviar ficheros por Xmodem/Ymodem.
        serial: bool,
    },
    SendProgress {
        file: String,
        percent: u64,
    },
    /// Fin del envío. Sin `ok` ni `error`, lo ha cancelado el usuario.
    SendDone {
        ok: bool,
        error: Option<String>,
    },
    Failed {
        error: CmdError,
    },
    Exit {
        code: Option<i32>,
    },
    Closed,
    Lost {
        reason: Option<String>,
    },
}

// ---- RDP ----

/// Eventos de una sesión RDP (los rectángulos van aparte, por el canal binario).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RdpEvent {
    Connected {
        width: u16,
        height: u16,
        /// Perfil negociado (`low`, `medium`, `high`): no cambia hasta reconectar.
        negotiated: String,
        /// El host comparte el portapapeles de texto (opción `rdp_clipboard`).
        clipboard: bool,
    },
    /// Si el servidor admite cambiar la resolución en caliente (Display Control). Sin él, la
    /// vista escala el lienzo en el cliente.
    Display {
        dynamic: bool,
    },
    /// Texto que se ha copiado en el servidor: la vista lo pone en el portapapeles local.
    Clipboard {
        text: String,
    },
    /// Medidas por segundo: `level` es el nivel en caliente (fps y agrupado), que en `auto` varía.
    Stats {
        negotiated: String,
        level: String,
        auto: bool,
        fps: u32,
        rtt_ms: Option<u32>,
        kbps: u32,
    },
    /// Cursor del servidor: sin imagen (`default`, `hidden`) o con ella (`image`).
    PointerDefault,
    PointerHidden,
    /// `rgba` (RGBA sin premultiplicar, base64) va solo la primera vez que se ve el `id`.
    PointerImage {
        id: u32,
        width: u16,
        height: u16,
        hot_x: u16,
        hot_y: u16,
        rgba: Option<String>,
    },
    Failed {
        error: CmdError,
    },
    Closed {
        reason: Option<String>,
    },
}

/// Entrada de la vista RDP hacia el backend.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RdpInput {
    Key {
        code: String,
        down: bool,
    },
    MouseMove {
        x: u16,
        y: u16,
    },
    Button {
        button: u8,
        down: bool,
    },
    Wheel {
        vertical: bool,
        delta: i16,
    },
    ReleaseAll,
    /// La vista ha pintado `frames` fotogramas más, con `avg_ms` de media por fotograma.
    Painted {
        frames: u32,
        avg_ms: f64,
    },
    /// La vista ha cambiado de tamaño (píxeles lógicos, ya con antirrebote).
    Resize {
        width: u32,
        height: u32,
    },
    /// Texto del portapapeles local para ofrecerlo al servidor.
    Clipboard {
        text: String,
    },
}

// ---- Hosts ----

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportReport {
    pub added: u32,
    pub warnings: Vec<String>,
}

// ---- SFTP y transferencias ----

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FsRef {
    Local { root: String },
    Remote { sftp: SftpId },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    File,
    Dir,
    Symlink,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryDto {
    pub name: String,
    pub path: String,
    pub kind: EntryKind,
    /// En un enlace, a qué apunta. `None` = roto, o fuera de la carpeta local.
    pub target: Option<EntryKind>,
    /// En un enlace a un fichero, el tamaño del fichero.
    pub size: u64,
    pub mtime: Option<i64>,
    pub mode: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Upload,
    Download,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XferJob {
    pub direction: Direction,
    pub src: String,
    pub dst: String,
    pub recursive: bool,
}

// ---- Llavero y snippets ----

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyInfo {
    pub path: String,
    pub algorithm: String,
    pub comment: String,
    pub fingerprint: String,
    pub encrypted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    pub name: String,
    pub command: String,
}

/// Barra de botones (SecureCRT): cada botón envía un snippet por nombre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButtonBar {
    pub name: String,
    #[serde(default)]
    pub buttons: Vec<ButtonRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButtonRef {
    pub label: String,
    /// Nombre de un snippet. Si ya no existe, el botón se muestra deshabilitado (no es error).
    /// Vacío = el botón envía `text`.
    #[serde(default)]
    pub snippet: String,
    /// Texto propio con escapes (`\r \n \t \e \\ \xHH`); solo cuenta si `snippet` está vacío.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default)]
    pub newline: bool,
}

// ---- OTP ----

/// Alta de una entrada OTP: una URI `otpauth://` o los campos a mano (TOTP).
/// El secreto llega solo aquí (webview → Rust). Sin `Debug`: que no acabe en un registro.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum OtpAddReq {
    Uri {
        uri: Zeroizing<String>,
    },
    Manual {
        label: String,
        issuer: Option<String>,
        secret: Zeroizing<String>,
        digits: u8,
        period: u32,
        algorithm: friki_core::otp::Algorithm,
    },
}

/// Código actual de una entrada (`otp_code`). `period` es 0 en HOTP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OtpCode {
    pub code: String,
    pub remaining: u32,
    pub period: u32,
}

// ---- Puertos serie ----

/// Puerto serie detectado (`serial_ports`). `description` es orientativa (USB, Bluetooth...) y puede ir vacía.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SerialPortInfo {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorStyle {
    Block,
    Underline,
    Bar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RightClick {
    Paste,
    Menu,
}

/// Preferencias de la app de escritorio (`config_dir/desktop.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DesktopSettings {
    pub theme: ThemePref,
    pub font_family: String,
    pub font_size: u8,
    pub cursor_style: CursorStyle,
    pub cursor_blink: bool,
    pub scrollback: u32,
    pub copy_on_select: bool,
    pub right_click: RightClick,
    pub confirm_close: bool,
    /// Incluir las conexiones rápidas (sin secretos) al restaurar el espacio de trabajo.
    pub restore_quick: bool,
    /// Idioma de la interfaz: `auto` (el del sistema), `es` o `en`.
    pub language: String,
    /// Valores generales de SSH: valen para los hosts que conservan el de fábrica.
    pub ssh_timeout: u64,
    /// Segundos entre keepalives; 0 = desactivado.
    pub ssh_keepalive: u64,
    pub ssh_keepalive_max: u32,
    /// Intentos de reconexión automática; 0 = desactivada.
    pub ssh_reconnect: u32,
    /// Transferencias a la vez por servidor y carpeta local.
    pub sftp_jobs: usize,
    /// Ficheros a la vez dentro de una carpeta.
    pub sftp_files: usize,
    pub sftp_retries: u32,
    /// KB/s; 0 = sin límite.
    pub sftp_limit: u64,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            theme: ThemePref::System,
            font_family: String::new(),
            font_size: 13,
            cursor_style: CursorStyle::Block,
            cursor_blink: true,
            scrollback: 10_000,
            copy_on_select: false,
            right_click: RightClick::Menu,
            confirm_close: true,
            restore_quick: false,
            language: "auto".into(),
            ssh_timeout: 15,
            ssh_keepalive: 30,
            ssh_keepalive_max: 3,
            ssh_reconnect: 0,
            sftp_jobs: 2,
            sftp_files: 8,
            sftp_retries: 3,
            sftp_limit: 0,
        }
    }
}

/// Clave de `known_hosts` que se puede retirar.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedHostKey {
    pub algorithm: String,
    pub fingerprint: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedHostKeys {
    pub keys: Vec<SavedHostKey>,
    /// Líneas con patrones que también valen para otros hosts: se editan a mano.
    pub manual_lines: Vec<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formas_json_del_contrato() {
        let ev = AppEvent::Prompt {
            id: 7,
            prompt: Prompt::HostKeyChanged {
                host: "h".into(),
                port: 22,
                algorithm: "ssh-ed25519".into(),
                fingerprint: "a".into(),
                previous_fingerprint: "b".into(),
            },
        };
        assert_eq!(
            serde_json::to_string(&ev).unwrap(),
            r#"{"type":"prompt","id":7,"prompt":{"kind":"hostKeyChanged","host":"h","port":22,"algorithm":"ssh-ed25519","fingerprint":"a","previousFingerprint":"b"}}"#
        );
        let t = TransferEvent::Failed {
            id: 1,
            error: "x".into(),
            error_kind: ErrorKind::Network,
        };
        assert_eq!(
            serde_json::to_string(&t).unwrap(),
            r#"{"type":"failed","id":1,"error":"x","errorKind":"network"}"#
        );
        let a: PromptAnswer =
            serde_json::from_str(r#"{"kind":"secret","value":"pw","remember":true}"#).unwrap();
        assert_eq!(a.kind(), PromptKind::Secret);
        let a: PromptAnswer =
            serde_json::from_str(r#"{"kind":"hostKey","decision":"acceptAndSave"}"#).unwrap();
        assert_eq!(a.kind(), PromptKind::HostKey);
        let t: TermTarget = serde_json::from_str(r#"{"kind":"local"}"#).unwrap();
        assert_eq!(t, TermTarget::Local);
        let f: FsRef = serde_json::from_str(r#"{"kind":"local","root":"/"}"#).unwrap();
        assert!(matches!(f, FsRef::Local { .. }));
    }

    #[test]
    fn sesion_con_otp_ida_y_vuelta_en_el_toml_de_hosts() {
        use friki_core::config::OtpLink;
        // Los hosts viajan como SessionConfig nativo: el enlace OTP debe sobrevivir al guardado.
        let s = SessionConfig {
            name: "h".into(),
            otp: Some(OtpLink {
                entry: "acme".into(),
                prompt: "code".into(),
            }),
            ..SessionConfig::default()
        };
        let text = toml::to_string_pretty(&s).unwrap();
        let back: SessionConfig = toml::from_str(&text).unwrap();
        assert_eq!(back.otp, s.otp);
        // Sin enlace no se escribe el campo (los hosts antiguos siguen igual).
        let plain = toml::to_string_pretty(&SessionConfig::default()).unwrap();
        assert!(!plain.contains("otp"));
    }
}
