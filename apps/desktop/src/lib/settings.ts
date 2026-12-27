import type { DesktopSettings } from "./types";

export const FONT_MIN = 8;
export const FONT_MAX = 32;
export const SCROLLBACK_MAX = 100_000;

export const DEFAULT_SETTINGS: DesktopSettings = {
  theme: "system",
  fontFamily: "",
  fontSize: 13,
  cursorStyle: "block",
  cursorBlink: true,
  scrollback: 10_000,
  copyOnSelect: false,
  rightClick: "menu",
  confirmClose: true,
  restoreQuick: false,
  language: "auto",
  sshTimeout: 15,
  sshKeepalive: 30,
  sshKeepaliveMax: 3,
  sshReconnect: 0,
  sftpJobs: 2,
  sftpFiles: 8,
  sftpRetries: 3,
  sftpLimit: 0,
};

/** Mínimo y máximo de cada parámetro de SSH y SFTP (los mismos que valida el backend). */
export const LIMITS = {
  sshTimeout: [1, 300],
  sshKeepalive: [0, 3_600],
  sshKeepaliveMax: [1, 100],
  sshReconnect: [0, 100],
  sftpJobs: [1, 8],
  sftpFiles: [1, 16],
  sftpRetries: [0, 20],
  sftpLimit: [0, 1_000_000],
} as const;

const pick = <T extends string>(v: unknown, all: readonly T[], d: T): T =>
  all.includes(v as T) ? (v as T) : d;
const num = (v: unknown, min: number, max: number, d: number): number =>
  typeof v === "number" && Number.isFinite(v) ? Math.min(max, Math.max(min, Math.round(v))) : d;
const bool = (v: unknown, d: boolean): boolean => (typeof v === "boolean" ? v : d);

/** Acepta cualquier valor (p. ej. un campo vacío del formulario) y devuelve ajustes válidos para el backend. */
export function normalizeSettings(raw: Partial<Record<keyof DesktopSettings, unknown>> | null | undefined): DesktopSettings {
  const r = raw ?? {};
  const d = DEFAULT_SETTINGS;
  const fam = typeof r.fontFamily === "string" ? r.fontFamily.replace(/\p{Cc}/gu, "").trim().slice(0, 200) : d.fontFamily;
  const net = (k: keyof typeof LIMITS) => num(r[k], LIMITS[k][0], LIMITS[k][1], d[k]);
  return {
    theme: pick(r.theme, ["system", "light", "dark"], d.theme),
    fontFamily: fam,
    fontSize: num(r.fontSize, FONT_MIN, FONT_MAX, d.fontSize),
    cursorStyle: pick(r.cursorStyle, ["block", "underline", "bar"], d.cursorStyle),
    cursorBlink: bool(r.cursorBlink, d.cursorBlink),
    scrollback: num(r.scrollback, 0, SCROLLBACK_MAX, d.scrollback),
    copyOnSelect: bool(r.copyOnSelect, d.copyOnSelect),
    rightClick: pick(r.rightClick, ["paste", "menu"], d.rightClick),
    confirmClose: bool(r.confirmClose, d.confirmClose),
    restoreQuick: bool(r.restoreQuick, d.restoreQuick),
    language: pick(r.language, ["auto", "es", "en"], d.language),
    sshTimeout: net("sshTimeout"),
    sshKeepalive: net("sshKeepalive"),
    sshKeepaliveMax: net("sshKeepaliveMax"),
    sshReconnect: net("sshReconnect"),
    sftpJobs: net("sftpJobs"),
    sftpFiles: net("sftpFiles"),
    sftpRetries: net("sftpRetries"),
    sftpLimit: net("sftpLimit"),
  };
}

/** Tamaño efectivo: ajuste base + zoom temporal (Cmd/Ctrl +/-), acotado. */
export const effectiveFontSize = (base: number, zoom: number): number =>
  Math.min(FONT_MAX, Math.max(FONT_MIN, base + zoom));
