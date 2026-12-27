// Validación pura del formulario de hosts (sin DOM ni IPC). El backend valida lo mismo en `hosts::validate`.
import type { Forward, SessionConfig } from "./types";
import { isMac } from "./host-tools";
import { t } from "./i18n.svelte";

/** Velocidades habituales; el formulario acepta además cualquier entero positivo. */
export const BAUD_RATES = [300, 1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600] as const;
export const DATA_BITS = [5, 6, 7, 8] as const;
export const STOP_BITS = [1, 2] as const;

export type HostField =
  | "name"
  | "host"
  | "port"
  | "mac"
  | "device"
  | "baud"
  | "dataBits"
  | "stopBits"
  | "timeout"
  | "keepalive"
  | "keepaliveMax"
  | "reconnect"
  | "maxAuth"
  | "forwards"
  | "crl";

/** Mensaje por campo; ausente = válido. */
export type HostErrors = Partial<Record<HostField, string>>;

export const isPort = (n: unknown): boolean => Number.isInteger(n) && (n as number) >= 1 && (n as number) <= 65535;

const intAtLeast = (n: unknown, min: number): boolean => Number.isInteger(n) && (n as number) >= min;

/** Velocidad personalizada: entero positivo. */
export function validateBaud(baud: unknown): string | null {
  return intAtLeast(baud, 1) ? null : t("lib.hostForm.baud");
}

/** Redirección: puertos válidos y, salvo dinámica, destino. Devuelve el primer problema o null. */
export function validateForward(f: Forward): string | null {
  if (!f.bind.trim()) return t("lib.hostForm.fwdBindEmpty");
  if (!isPort(f.port)) return t("lib.hostForm.fwdPort");
  if (f.kind === "dynamic") return null;
  if (!f.host.trim()) return t("lib.hostForm.fwdHost");
  if (!isPort(f.host_port)) return t("lib.hostForm.fwdHostPort");
  return null;
}

/** Errores de un borrador. Solo mira los campos que se editan para el protocolo elegido. */
export function validateSession(s: SessionConfig): HostErrors {
  const e: HostErrors = {};
  if (!s.name.trim()) e.name = t("lib.hostForm.name");

  if (s.protocol === "local-shell") return e;

  if (s.protocol === "serial") {
    if (!s.serial.device.trim()) e.device = t("lib.hostForm.device");
    const baud = validateBaud(s.serial.baud);
    if (baud) e.baud = baud;
    if (!(DATA_BITS as readonly number[]).includes(s.serial.data_bits)) e.dataBits = t("lib.hostForm.dataBits");
    if (!(STOP_BITS as readonly number[]).includes(s.serial.stop_bits)) e.stopBits = t("lib.hostForm.stopBits");
    return e;
  }

  if (!s.host.trim()) e.host = t("lib.hostForm.host");
  if (!isPort(s.port)) e.port = t("lib.hostForm.port");
  if (s.mac && !isMac(s.mac)) e.mac = t("lib.hostForm.mac");
  // El backend también lo rechaza al conectar; aquí se avisa antes de guardar.
  if (s.protocol === "telnet-tls" && s.tls_revocation && s.tls_revocation.mode !== "off" && s.tls_revocation.crl_files.length === 0) {
    e.crl = t("lib.hostForm.crl");
  }

  if (s.protocol === "ssh") {
    if (!intAtLeast(s.connect_timeout_secs, 1)) e.timeout = t("lib.hostForm.int1");
    if (s.keepalive_secs !== null && !intAtLeast(s.keepalive_secs, 0)) e.keepalive = t("lib.hostForm.int0off");
    if (!intAtLeast(s.keepalive_max ?? 3, 1)) e.keepaliveMax = t("lib.hostForm.int1");
    if (!intAtLeast(s.reconnect_attempts ?? 0, 0)) e.reconnect = t("lib.hostForm.int0off");
    if (!intAtLeast(s.max_auth_attempts, 1)) e.maxAuth = t("lib.hostForm.int1");
    const bad = s.forwards.map((f, i) => (validateForward(f) ? i + 1 : 0)).find((i) => i > 0);
    if (bad) e.forwards = t("lib.hostForm.forward", { n: bad, msg: validateForward(s.forwards[bad - 1]) ?? "" });
  }
  return e;
}

export const hasErrors = (e: HostErrors): boolean => Object.values(e).some(Boolean);

/** Líneas de texto a rutas: sin vacías ni espacios sobrantes. */
export const parseIdentityText = (text: string): string[] =>
  text.split("\n").map((s) => s.trim()).filter(Boolean);
