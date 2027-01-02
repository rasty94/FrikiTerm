// Copia a mano de los DTO de src-tauri/src/dto.rs. Solo T0 lo toca; un cambio de contrato se pide al coordinador.
// Los tipos de friki-core (SessionConfig, Forward) conservan su serde nativo (campos snake_case, enums kebab-case).

export type TermId = number;
export type ConnId = number;
export type SftpId = number;
export type PromptId = number;
export type JobId = number;
export type ForwardId = number;

export type ErrorKind =
  | "auth"
  | "hostkey"
  | "network"
  | "notfound"
  | "denied"
  | "invalid"
  | "unsupported"
  | "other";

export interface CmdError {
  kind: ErrorKind;
  message: string;
}

// ---- friki-core (serde nativo) ----

export type AuthMethod = "agent" | "public-key" | "keyboard-interactive" | "password";
export type Protocol = "ssh" | "telnet" | "telnet-tls" | "raw" | "tn3270" | "serial" | "local-shell" | "rdp" | "ftp";
/** Cifrado de FTP: `tls` (AUTH TLS, por defecto), `implicit` (TLS desde el inicio, puerto 990) o `plain`. */
export type FtpSecurity = "tls" | "implicit" | "plain";
export type Parity = "none" | "odd" | "even";
export type FlowControl = "none" | "software" | "hardware";
export type Emulation =
  | "xterm" | "vt100" | "vt220" | "linux" | "ansi" | "sco-ansi" | "wyse50" | "wyse60" | "tvi910" | "tvi925";
export type BackspaceMode = "delete" | "ctrl-h";

export interface LogConfig {
  path: string;
  append: boolean;
  log_input: boolean;
}

export interface SerialConfig {
  device: string;
  baud: number;
  data_bits: number;
  parity: Parity;
  stop_bits: number;
  flow: FlowControl;
}

export interface TerminalProfile {
  emulation: Emulation;
  scrollback: number;
  backspace: BackspaceMode;
  theme: string;
  keymap: Record<string, string>;
}

export type Forward =
  | { kind: "local"; bind: string; port: number; host: string; host_port: number }
  | { kind: "remote"; bind: string; port: number; host: string; host_port: number }
  | { kind: "dynamic"; bind: string; port: number };

export interface SessionConfig {
  name: string;
  host: string;
  port: number;
  user: string | null;
  auth: AuthMethod[];
  identity_files: string[];
  proxy_jump: string | null;
  proxy: string | null;
  legacy_algorithms: boolean;
  term: string;
  max_auth_attempts: number;
  connect_timeout_secs: number;
  keepalive_secs: number | null;
  log: LogConfig | null;
  terminal: TerminalProfile;
  folder: string;
  /** Nombre de la sesión de la que se heredan los campos que no escribe. */
  template?: string | null;
  is_template?: boolean;
  protocol: Protocol;
  serial: SerialConfig;
  local_command: string | null;
  forwards: Forward[];
  forward_agent: boolean;
  forward_x11: boolean;
  x11_untrusted?: boolean;
  require_strict_kex: boolean;
  pkcs11_provider: string | null;
  gssapi: boolean;
  gssapi_delegate: boolean;
  /** Entrada OTP que responde el prompt de MFA (ausente = ninguna). */
  otp?: OtpLink | null;
  /** Barra de botones por defecto al abrir la sesión (ausente = la última usada). */
  button_bar?: string | null;
  /** Dirección MAC para encender el equipo por red (ausente = no se ofrece). */
  mac?: string | null;
  /** Solo con RDP: perfil de rendimiento (ausente = `auto`). */
  rdp_quality?: RdpQuality;
  /** Último perfil negociado en `auto` (lo escribe la app). */
  rdp_last_profile?: RdpQuality | null;
  /** Solo con RDP: portapapeles de texto compartido con el servidor (ausente = activado). */
  rdp_clipboard?: boolean;
  /** Solo con RDP: reproducir el sonido del equipo remoto (ausente = desactivado). */
  rdp_audio?: boolean;
  /** Solo con RDP: carpeta local compartida como unidad (ausente o null = ninguna). */
  rdp_drive?: string | null;
  /** El servidor puede escribir en `rdp_drive` (ausente = solo lectura). */
  rdp_drive_write?: boolean;
  /** Solo con RDP: nombre de una sesión SSH guardada que sirve de bastión (ausente o null = directo). */
  rdp_via?: string | null;
  /** Keepalives sin respuesta tras los que se da la conexión por perdida (ausente = 3). */
  keepalive_max?: number;
  /** Intentos de reconexión automática de SSH (ausente o 0 = desactivada). */
  reconnect_attempts?: number;
  /** Juego de caracteres del remoto, etiqueta WHATWG (ausente = "utf-8"). */
  encoding?: string;
  ftp_security?: FtpSecurity;
  /** El servidor abre el canal de datos hacia este equipo (ausente = modo pasivo). */
  ftp_active?: boolean;
  /** Solo con Telnet TLS: revocación por CRL (ausente = desactivada). */
  tls_revocation?: TlsRevocation;
}

/** `off` no comprueba; `soft` acepta lo que ninguna CRL cubre (con aviso); `strict` lo rechaza. */
export type RevocationMode = "off" | "soft" | "strict";

export interface TlsRevocation {
  mode: RevocationMode;
  crl_files: string[];
}

export type RdpQuality = "auto" | "low" | "medium" | "high";
export type RdpProfile = "low" | "medium" | "high";
export type RdpId = number;

/** Eventos de una sesión RDP (los rectángulos van por el canal binario). */
export type RdpEvent =
  | { type: "connected"; width: number; height: number; negotiated: RdpProfile; clipboard: boolean }
  | { type: "display"; dynamic: boolean }
  | { type: "clipboard"; text: string }
  | { type: "stats"; negotiated: RdpProfile; level: RdpProfile; auto: boolean; fps: number; rttMs: number | null; kbps: number }
  | { type: "pointerDefault" }
  | { type: "pointerHidden" }
  | { type: "pointerImage"; id: number; width: number; height: number; hotX: number; hotY: number; rgba: string | null }
  | { type: "failed"; error: CmdError }
  | { type: "closed"; reason: string | null };

/** Entrada hacia el backend: `code` es `KeyboardEvent.code`; la rueda va en múltiplos de 120 (positivo = arriba). */
export type RdpInput =
  | { type: "key"; code: string; down: boolean }
  | { type: "mouseMove"; x: number; y: number }
  | { type: "button"; button: number; down: boolean }
  | { type: "wheel"; vertical: boolean; delta: number }
  | { type: "releaseAll" }
  | { type: "painted"; frames: number; avgMs: number }
  | { type: "resize"; width: number; height: number }
  | { type: "clipboard"; text: string };

// ---- Prompts y eventos globales (camelCase) ----

export interface KbdPrompt {
  text: string;
  echo: boolean;
}

export type Prompt =
  | { kind: "hostKeyUnknown"; host: string; port: number; algorithm: string; fingerprint: string }
  | {
      kind: "hostKeyChanged";
      host: string;
      port: number;
      algorithm: string;
      fingerprint: string;
      previousFingerprint: string;
    }
  | { kind: "password"; user: string; host: string; port: number }
  | { kind: "passphrase"; keyPath: string }
  | { kind: "kbdInteractive"; host: string; name: string; instructions: string; prompts: KbdPrompt[] };

export type HostKeyDecision = "reject" | "acceptOnce" | "acceptAndSave";

export type PromptAnswer =
  | { kind: "hostKey"; decision: HostKeyDecision }
  | { kind: "secret"; value: string | null; remember: boolean }
  | { kind: "multi"; values: string[] | null };

export type TransferEvent =
  | { type: "started"; id: JobId; file: string; total: number | null; offset: number }
  | { type: "progress"; id: JobId; file: string; done: number }
  | { type: "retrying"; id: JobId; attempt: number; error: string }
  | { type: "finished"; id: JobId; bytes: number }
  | { type: "failed"; id: JobId; error: string; errorKind: ErrorKind }
  | { type: "cancelled"; id: JobId };

export interface ForwardStatus {
  id: ForwardId;
  spec: Forward;
  listen: string;
  active: boolean;
  error: string | null;
}

export type AppEvent =
  | { type: "prompt"; id: PromptId; prompt: Prompt }
  | { type: "transfer"; sftp: SftpId; ev: TransferEvent }
  | { type: "forward"; conn: ConnId; status: ForwardStatus }
  | { type: "connClosed"; conn: ConnId; reason: string | null }
  | { type: "promptDone"; id: PromptId }
  | { type: "notice"; message: string };

// ---- Terminal ----

export type TermTarget =
  | { kind: "saved"; name: string }
  | { kind: "quick"; spec: SessionConfig }
  | { kind: "local" };

export type TermEvent =
  | {
      type: "opened";
      conn: ConnId | null;
      warnings: string[];
      negotiated: string | null;
      forwards: ForwardStatus[];
      /** Sesión serie: admite enviar ficheros por Xmodem/Ymodem. */
      serial: boolean;
    }
  | { type: "sendProgress"; file: string; percent: number }
  /** Sin `ok` ni `error`, lo ha cancelado el usuario. */
  | { type: "sendDone"; ok: boolean; error: string | null }
  | { type: "failed"; error: CmdError }
  | { type: "exit"; code: number | null }
  | { type: "closed" }
  | { type: "lost"; reason: string | null };

// ---- Hosts ----

export interface ImportReport {
  added: number;
  warnings: string[];
}

// ---- SFTP y transferencias ----

export type FsRef = { kind: "local"; root: string } | { kind: "remote"; sftp: SftpId };

export type EntryKind = "file" | "dir" | "symlink" | "other";

export interface EntryDto {
  name: string;
  path: string;
  kind: EntryKind;
  /** En un enlace, a qué apunta. `null` = roto, o fuera de la carpeta local. */
  target: EntryKind | null;
  size: number;
  mtime: number | null;
  mode: number | null;
}

export type Direction = "upload" | "download";

export interface XferJob {
  direction: Direction;
  src: string;
  dst: string;
  recursive: boolean;
}

// ---- Llavero y snippets ----

export interface KeyInfo {
  path: string;
  algorithm: string;
  comment: string;
  fingerprint: string;
  encrypted: boolean;
}

export interface Snippet {
  name: string;
  command: string;
}

/** Barra de botones: cada botón envía un snippet (por nombre) al terminal activo. */
export interface ButtonBar {
  name: string;
  buttons: ButtonRef[];
}
export interface ButtonRef {
  label: string;
  /** Nombre del snippet. Si ya no existe, el botón se muestra deshabilitado. Vacío = envía `text`. */
  snippet: string;
  /** Texto propio con escapes (\r \n \t \e \\ \xHH); solo cuenta si `snippet` está vacío. */
  text?: string;
  newline: boolean;
}

// ---- OTP (`otp_list`, `otp_add`, `otp_remove`, `otp_code`; secretos en el llavero) ----

/** Vínculo de un host con una entrada OTP (`SessionConfig.otp`). */
export interface OtpLink {
  entry: string;
  /** Subcadena del prompt que pide el código; "" = "code". */
  prompt: string;
}
export type OtpAlgorithm = "sha1" | "sha256" | "sha512";
export type OtpKind = { type: "totp"; period: number } | { type: "hotp"; counter: number };
/** Metadatos de una entrada (nunca el secreto). */
export interface OtpEntry {
  id: string;
  label: string;
  issuer?: string;
  algorithm: OtpAlgorithm;
  digits: number;
  kind: OtpKind;
}
/** Alta: una URI `otpauth://` o los campos a mano (TOTP). El secreto solo sale hacia Rust. */
export type OtpAddReq =
  | { kind: "uri"; uri: string }
  | {
      kind: "manual";
      label: string;
      issuer: string | null;
      secret: string;
      digits: number;
      period: number;
      algorithm: OtpAlgorithm;
    };
export interface OtpCode {
  code: string;
  /** Segundos hasta que cambia el código (0 en HOTP). */
  remaining: number;
  /** 0 en HOTP. */
  period: number;
}

// ---- Ajustes de escritorio (`settings_get` / `settings_save`, `config_dir/desktop.toml`) ----

export type ThemePref = "system" | "light" | "dark";
export type CursorStyle = "block" | "underline" | "bar";
export type RightClick = "paste" | "menu";

export interface DesktopSettings {
  theme: ThemePref;
  /** "" = fuente monoespaciada del sistema. */
  fontFamily: string;
  /** 8-32. */
  fontSize: number;
  cursorStyle: CursorStyle;
  cursorBlink: boolean;
  /** 0-100000 líneas. */
  scrollback: number;
  copyOnSelect: boolean;
  rightClick: RightClick;
  confirmClose: boolean;
  /** Restaurar también las conexiones rápidas (usuario@host:puerto; nunca guardan contraseñas). */
  restoreQuick: boolean;
  /** Idioma de la interfaz: "auto" = el del sistema. */
  language: "auto" | "es" | "en";
  /** Valores generales de SSH (segundos e intentos): para los hosts que conservan el de fábrica. */
  sshTimeout: number;
  sshKeepalive: number;
  sshKeepaliveMax: number;
  sshReconnect: number;
  sftpJobs: number;
  sftpFiles: number;
  sftpRetries: number;
  /** KB/s; 0 = sin límite. */
  sftpLimit: number;
}

/** Metadatos de un host (no secretos); los escribe el backend. `hosts_meta()` -> Record<nombre, HostMeta>. */
export interface HostMeta {
  /** Segundos Unix de la última conexión correcta. */
  lastConnected?: number;
  /** "linux" | distro ("debian", "ubuntu"...) | "macos" | "freebsd" | "windows"... */
  os?: string;
  connectCount: number;
}

// ---- Formulario de hosts: puertos serie y ficheros de identidad (`serial_ports`, `pick_identity_file`) ----
export interface SerialPortInfo {
  name: string;
  /** Orientativa (USB, Bluetooth...); puede estar vacía. */
  description: string;
}

/** Ficha del host (`host_info`): lo que falte en el servidor llega a null o vacío. */
export interface HostInfo {
  os: string;
  root: boolean;
  /** `sudo`, `doas` o vacío. */
  privilege: string;
  uptimeSecs: number | null;
  load: number | null;
  cpus: number | null;
  memPct: number | null;
  disks: { mount: string; pct: number; totalKb: number }[];
  pkg: string | null;
  /** null = sin systemd. */
  services: { name: string; failed: boolean; description: string }[] | null;
  ports: number[];
  engine: "docker" | "podman" | null;
  engineError: string | null;
  containers: { name: string; state: string; image: string }[];
}

// ---- Búsqueda en la LAN ----

export interface LanNetwork { name: string; network: string }
export interface LanFound { ip: string; port: number; protocol: "ssh" | "rdp" | "ftp"; name: string | null; software: string | null }
export type LanEvent = { type: "progress"; done: number; total: number } | ({ type: "found" } & LanFound);
