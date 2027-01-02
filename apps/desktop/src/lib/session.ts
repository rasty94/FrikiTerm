import type { SessionConfig } from "./types";

/** SessionConfig con los mismos valores por defecto que friki-core. */
export function defaultSession(p: Partial<SessionConfig> & { host: string }): SessionConfig {
  return {
    name: p.host,
    port: 22,
    user: null,
    auth: ["agent", "public-key", "keyboard-interactive", "password"],
    identity_files: [],
    proxy_jump: null,
    proxy: null,
    legacy_algorithms: false,
    term: "xterm-256color",
    max_auth_attempts: 3,
    connect_timeout_secs: 15,
    keepalive_secs: 30,
    log: null,
    terminal: { emulation: "xterm", scrollback: 10000, backspace: "delete", theme: "", keymap: {} },
    folder: "",
    protocol: "ssh",
    serial: { device: "", baud: 115200, data_bits: 8, parity: "none", stop_bits: 1, flow: "none" },
    local_command: null,
    forwards: [],
    forward_agent: false,
    forward_x11: false,
    x11_untrusted: false,
    require_strict_kex: false,
    pkcs11_provider: null,
    gssapi: false,
    gssapi_delegate: false,
    rdp_quality: "auto",
    rdp_clipboard: true,
    rdp_via: null,
    keepalive_max: 3,
    reconnect_attempts: 0,
    encoding: "utf-8",
    ...p,
  };
}

/**
 * `usuario@host:puerto`; usuario y puerto son opcionales. Con el prefijo `rdp://` es RDP (puerto
 * 3389 por defecto; el usuario puede ser `DOMINIO\\usuario`). null si no encaja.
 */
export function parseQuickSpec(
  spec: string,
): { user: string | null; host: string; port: number; protocol: "ssh" | "rdp" } | null {
  const rdp = /^rdp:\/\//i.test(spec.trim());
  const m = /^(?:([^@\s]+)@)?([^:@\s]+)(?::(\d{1,5}))?$/.exec(spec.trim().replace(/^rdp:\/\//i, ""));
  if (!m) return null;
  const port = m[3] ? Number(m[3]) : rdp ? 3389 : 22;
  if (port < 1 || port > 65535) return null;
  return { user: m[1] ?? null, host: m[2], port, protocol: rdp ? "rdp" : "ssh" };
}

/** Los comandos Tauri rechazan con un CmdError `{ kind, message }`; cualquier otra cosa se convierte a texto. */
export function errMsg(e: unknown): string {
  if (e && typeof e === "object" && "message" in e && typeof e.message === "string") return e.message;
  return String(e);
}
