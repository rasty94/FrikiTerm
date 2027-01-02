// Único sitio que llama a `invoke`. Un envoltorio tipado por comando de Rust.
import { Channel, invoke } from "@tauri-apps/api/core";
import type {
  AppEvent, ConnId, DesktopSettings, EntryDto, Forward, ForwardId, ForwardStatus, FsRef, HostInfo, HostMeta, ImportReport, JobId,
  ButtonBar, KeyInfo, PromptAnswer, PromptId, RdpEvent, RdpId, RdpInput, SessionConfig, SftpId, Snippet, TermEvent, TermId, TermTarget,
  XferJob,
} from "./types";
import type { LanEvent, LanNetwork } from "./types";
import type { SerialPortInfo } from "./types";
import type { OtpAddReq, OtpCode, OtpEntry } from "./types";

// ---- Eventos globales ----

export function appSubscribe(onEvent: (e: AppEvent) => void): Promise<void> {
  const events = new Channel<AppEvent>();
  events.onmessage = onEvent;
  return invoke("app_subscribe", { events });
}

export const promptAnswer = (id: PromptId, answer: PromptAnswer): Promise<void> =>
  invoke("prompt_answer", { id, answer });

// ---- Hosts ----

export const hostsList = (): Promise<{ hosts: SessionConfig[]; skipped: string[] }> => invoke("hosts_list");
export const hostSave = (host: SessionConfig, previousName: string | null): Promise<void> =>
  invoke("host_save", { host, previousName });
/** Contraseña de un host guardado, en el llavero del sistema. `null` la olvida. */
export const hostPasswordSet = (name: string, password: string | null): Promise<void> =>
  invoke("host_password_set", { name, password });
export interface SavedHostKeys {
  keys: { algorithm: string; fingerprint: string }[];
  manualLines: number[];
}
export const hostKeysSaved = (name: string): Promise<SavedHostKeys> => invoke("host_keys_saved", { name });
export const hostKeysForget = (name: string, fingerprints: string[]): Promise<SavedHostKeys> => invoke("host_keys_forget", { name, fingerprints });
export const hostDelete = (name: string): Promise<void> => invoke("host_delete", { name });
/** Abre un TCP al puerto del host, sin identificarse. */
export const hostCheck = (name: string): Promise<{ ip: string; ms: number }> => invoke("host_check", { name });
/** Envía el paquete de encendido por red (Wake-on-LAN). No hay respuesta que esperar. */
export const hostWake = (name: string): Promise<void> => invoke("host_wake", { name });
/** Redes privadas de este equipo, para buscar en ellas. */
export const lanNetworks = (): Promise<LanNetwork[]> => invoke("lan_networks");
/** Prueba los puertos en toda la red. Termina al acabar o con `lanStop`. */
export function lanScan(network: string, sshPorts: number[], rdpPorts: number[], ftpPorts: number[], onEvent: (e: LanEvent) => void): Promise<void> {
  const events = new Channel<LanEvent>();
  events.onmessage = onEvent;
  return invoke("lan_scan", { network, sshPorts, rdpPorts, ftpPorts, events });
}
export const lanStop = (): Promise<void> => invoke("lan_stop");
export const lanMac = (ip: string): Promise<string | null> => invoke("lan_mac", { ip });
/** Estado del servidor, sin cambiar nada en él. */
export const hostInfo = (conn: ConnId): Promise<HostInfo> => invoke("host_info", { conn });
export const hostsImportSshConfig = (): Promise<ImportReport> => invoke("hosts_import_ssh_config");
/** Importa de PuTTY, SecureCRT, Escritorio remoto (.rdp), mRemoteNG o Remmina. Sin `path` abre el diálogo nativo (carpeta para SecureCRT y Remmina, `.xml` para mRemoteNG). */
export const hostsImport = (source: "putty" | "securecrt" | "rdp" | "mremoteng" | "remmina", path?: string): Promise<ImportReport> =>
  invoke("hosts_import", { source, path });

// ---- Terminal ----

/** `onOutput` recibe bytes crudos (ArrayBuffer); `onEvent` los TermEvent. Vuelve al momento. */
export function termOpen(
  target: TermTarget,
  cols: number,
  rows: number,
  onOutput: (data: ArrayBuffer) => void,
  onEvent: (e: TermEvent) => void,
): Promise<TermId> {
  const output = new Channel<ArrayBuffer>();
  output.onmessage = onOutput;
  const events = new Channel<TermEvent>();
  events.onmessage = onEvent;
  return invoke("term_open", { target, cols, rows, output, events });
}

// Vec<u8> en Rust: se manda como array JSON (solo teclado/snippets, trozos pequeños).
// En cola por terminal: dos invoke seguidos pueden llegar a Rust en otro orden (letras cambiadas al teclear rápido).
const writeQueues = new Map<TermId, Promise<void>>();
export const termWrite = (id: TermId, data: Uint8Array): Promise<void> => {
  const prev = writeQueues.get(id) ?? Promise.resolve();
  const p = prev.catch(() => {}).then(() => invoke<void>("term_write", { id, data: Array.from(data) }));
  writeQueues.set(id, p);
  void p.catch(() => {}).finally(() => writeQueues.get(id) === p && writeQueues.delete(id));
  return p;
};
export const termAck = (id: TermId, bytes: number): Promise<void> => invoke("term_ack", { id, bytes });
export const termResize = (id: TermId, cols: number, rows: number): Promise<void> =>
  invoke("term_resize", { id, cols, rows });
export const termClose = (id: TermId): Promise<void> => invoke("term_close", { id });

// ---- RDP (Escritorio remoto de Windows) ----

/** `onFrames` recibe lotes binarios de rectángulos (ver `lib/rdp.ts`); `onEvent`, los RdpEvent. Vuelve al momento. */
export function rdpOpen(
  host: string | Pick<SessionConfig, "host" | "port" | "user">,
  width: number,
  height: number,
  onFrames: (data: ArrayBuffer) => void,
  onEvent: (e: RdpEvent) => void,
): Promise<RdpId> {
  const frames = new Channel<ArrayBuffer>();
  frames.onmessage = onFrames;
  const events = new Channel<RdpEvent>();
  events.onmessage = onEvent;
  const quick = typeof host === "string" ? null : { host: host.host, port: host.port, user: host.user };
  return invoke("rdp_open", { host: typeof host === "string" ? host : "", quick, width, height, frames, events });
}
export const rdpInput = (id: RdpId, input: RdpInput): Promise<void> => invoke("rdp_input", { id, input });
export const rdpClose = (id: RdpId): Promise<void> => invoke("rdp_close", { id });

// ---- Conexiones (solo SSH) ----

/** Con `tool` no activa las redirecciones del host ni cuenta como conexión reciente. */
export const connOpen = (host: string, tool = false): Promise<ConnId> => invoke("conn_open", { host, tool });
/** `false`: la conexión es de un terminal abierto y sigue viva; solo se ha cerrado SFTP. */
export const connClose = (conn: ConnId): Promise<boolean> => invoke("conn_close", { conn });

// ---- SFTP y transferencias ----

export const sftpOpen = (conn: ConnId): Promise<SftpId> => invoke("sftp_open", { conn });
/** Carpeta personal en el servidor (`/` si no la da). */
export const sftpHome = (sftp: SftpId): Promise<string> => invoke("sftp_home", { sftp });
export const localRoot = (): Promise<string> => invoke("local_root");
export const localPickRoot = (): Promise<string | null> => invoke("local_pick_root");
export const fsList = (fs: FsRef, path: string): Promise<EntryDto[]> =>
  invoke("fs_list", { fs, path });
export const fsMkdir = (fs: FsRef, path: string): Promise<void> => invoke("fs_mkdir", { fs, path });
export const fsRename = (fs: FsRef, from: string, to: string): Promise<void> =>
  invoke("fs_rename", { fs, from, to });
export const fsRemove = (fs: FsRef, path: string, recursive: boolean): Promise<void> =>
  invoke("fs_remove", { fs, path, recursive });
export const xferEnqueue = (sftp: SftpId, localRoot: string, jobs: XferJob[]): Promise<JobId[]> =>
  invoke("xfer_enqueue", { sftp, localRoot, jobs });
export const xferUploadPaths = (sftp: SftpId, paths: string[], remoteDir: string): Promise<JobId[]> =>
  invoke("xfer_upload_paths", { sftp, paths, remoteDir });
/** Diálogo nativo para elegir ficheros que subir. Vacío = cancelado. */
export const pickUploadFiles = (): Promise<string[]> => invoke("pick_upload_files");
export const xferCancel = (sftp: SftpId, job: JobId): Promise<void> =>
  invoke("xfer_cancel", { sftp, job });
export const xferPause = (sftp: SftpId, paused: boolean): Promise<void> =>
  invoke("xfer_pause", { sftp, paused });

// ---- Llavero y snippets ----

export const keysList = (): Promise<KeyInfo[]> => invoke("keys_list");
export const keyGenerate = (name: string, comment: string, passphrase: string | null): Promise<KeyInfo> =>
  invoke("key_generate", { name, comment, passphrase });
/** Android: manda la app al fondo (como el botón Inicio). En escritorio no hace nada. */
export const appToBack = (): Promise<void> => invoke("app_to_back");
export const keyImport = (): Promise<KeyInfo | null> => invoke("key_import");
export const keyInstall = (conn: ConnId, keyPath: string): Promise<boolean> =>
  invoke("key_install", { conn, keyPath });
export const snippetsList = (): Promise<Snippet[]> => invoke("snippets_list");
export const snippetsSave = (snippets: Snippet[]): Promise<void> =>
  invoke("snippets_save", { snippets });
export const buttonbarsList = (): Promise<ButtonBar[]> => invoke("buttonbars_list");
export const buttonbarsSave = (bars: ButtonBar[]): Promise<void> => invoke("buttonbars_save", { bars });

// ---- Redirecciones ----

export const fwdList = (conn: ConnId): Promise<ForwardStatus[]> => invoke("fwd_list", { conn });
export const fwdStart = (conn: ConnId, spec: Forward): Promise<ForwardStatus> =>
  invoke("fwd_start", { conn, spec });
export const fwdStop = (conn: ConnId, id: ForwardId): Promise<void> => invoke("fwd_stop", { conn, id });

// ---- OTP ----

export const otpList = (): Promise<OtpEntry[]> => invoke("otp_list");
export const otpAdd = (req: OtpAddReq): Promise<OtpEntry> => invoke("otp_add", { req });
export const otpRemove = (id: string): Promise<void> => invoke("otp_remove", { id });
/** En HOTP avanza el contador: solo desde el botón «Generar». */
export const otpCode = (id: string): Promise<OtpCode> => invoke("otp_code", { id });

// ---- Ajustes y utilidades ----

export const hostsMeta = (): Promise<Record<string, HostMeta>> => invoke("hosts_meta");

export const settingsGet = (): Promise<DesktopSettings> => invoke("settings_get");
export const settingsSave = (settings: DesktopSettings): Promise<void> =>
  invoke("settings_save", { settings });
/** Idioma de los mensajes del backend: "auto" | "es" | "en". */
export const setLanguage = (lang: string): Promise<void> => invoke("set_language", { lang });
/** Solo http(s); el backend lo abre en el navegador del SO. */
export const termSendFiles = (id: TermId, ymodem: boolean, paths: string[]): Promise<void> => invoke("term_send_files", { id, ymodem, paths });
export const termSendCancel = (id: TermId): Promise<void> => invoke("term_send_cancel", { id });
export const termLogStart = (id: TermId): Promise<string> => invoke("term_log_start", { id });
export const termLogStop = (id: TermId): Promise<void> => invoke("term_log_stop", { id });
export const revealPath = (path: string): Promise<void> => invoke("reveal_path", { path });
/** Cierra la app (botón atrás de Android estando en Hosts). */
export const openUrl = (url: string): Promise<void> => invoke("open_url", { url });

// ---- Formulario de hosts ----
/** Puertos serie detectados (`friki serial list`). */
export const serialPorts = (): Promise<SerialPortInfo[]> => invoke("serial_ports");
/** Diálogo nativo en Rust, empezando en ~/.ssh. `null` si se cancela. */
export const pickIdentityFile = (): Promise<string | null> => invoke("pick_identity_file");
export const pickRdpFolder = (): Promise<string | null> => invoke("pick_rdp_folder");
