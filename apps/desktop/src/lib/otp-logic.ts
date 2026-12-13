// Lógica pura del OTP (sin DOM ni IPC). `validateManual` espeja `check_entry` y `to_entry` de cmd/otp.rs.
import type { OtpAddReq, OtpAlgorithm, OtpEntry, SessionConfig } from "./types";

export const OTP_ALGORITHMS: OtpAlgorithm[] = ["sha1", "sha256", "sha512"];
export const MAX_TEXT = 64;
export const MAX_PERIOD = 300;

/** Código en dos mitades: `123456` → `123 456`. Códigos de 3 o menos cifras, tal cual. */
export function formatCode(code: string): string {
  if (code.length <= 3) return code;
  const half = Math.ceil(code.length / 2);
  return `${code.slice(0, half)} ${code.slice(half)}`;
}

/** Fracción de periodo que queda (1 = periodo entero, 0 = a punto de cambiar). */
export function remainingFraction(remaining: number, period: number): number {
  if (period <= 0) return 0;
  return Math.min(1, Math.max(0, remaining / period));
}

/** Etiqueta corta del tipo de entrada. */
export function kindLabel(e: OtpEntry): string {
  return e.kind.type === "totp" ? `TOTP · ${e.kind.period} s` : "HOTP";
}

export interface ManualForm {
  label: string;
  issuer: string;
  secret: string;
  digits: number;
  period: number;
  algorithm: OtpAlgorithm;
}

/** Primer problema del alta a mano, o `null`. El secreto nunca aparece en el mensaje. */
export function validateManual(f: ManualForm): string | null {
  const label = f.label.trim();
  if (label.length === 0 || [...label].length > MAX_TEXT) return "La etiqueta debe tener entre 1 y 64 caracteres";
  if ([...f.issuer.trim()].length > MAX_TEXT) return "El emisor no puede pasar de 64 caracteres";
  if (!Number.isInteger(f.digits) || f.digits < 6 || f.digits > 8) return "Los dígitos deben ser 6, 7 u 8";
  if (!Number.isInteger(f.period) || f.period < 1 || f.period > MAX_PERIOD) return "El periodo debe estar entre 1 y 300 segundos";
  const clean = f.secret.replace(/[\s=]/g, "").toUpperCase();
  if (!clean) return "Falta el secreto (Base32)";
  if (!/^[A-Z2-7]+$/.test(clean)) return "El secreto no es Base32 válido";
  return null;
}

/** Una URI `otpauth://` como mínimo; el resto lo valida el backend. */
export function validateUri(uri: string): string | null {
  return uri.trim().startsWith("otpauth://") ? null : "Pega una URI que empiece por otpauth://";
}

/** Alta de la pestaña «Manual» ya validada. Emisor vacío = sin emisor. */
export function manualRequest(f: ManualForm): OtpAddReq {
  return {
    kind: "manual",
    label: f.label.trim(),
    issuer: f.issuer.trim() || null,
    secret: f.secret,
    digits: f.digits,
    period: f.period,
    algorithm: f.algorithm,
  };
}

/** Enlace OTP del host. Sin entrada se quita el campo (sesión sin MFA); prompt vacío = "code". */
export function withOtpLink(s: SessionConfig, entry: string, prompt: string): SessionConfig {
  const next: SessionConfig = { ...s };
  if (entry) next.otp = { entry, prompt: prompt.trim() || "code" };
  else delete next.otp;
  return next;
}
