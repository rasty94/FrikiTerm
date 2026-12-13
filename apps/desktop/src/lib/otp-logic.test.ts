import { describe, expect, test } from "vitest";
import type { OtpEntry, SessionConfig } from "./types";
import { formatCode, kindLabel, manualRequest, remainingFraction, validateManual, validateUri, withOtpLink } from "./otp-logic";
import type { ManualForm } from "./otp-logic";

const ok: ManualForm = { label: "ana", issuer: "Acme", secret: "JBSWY3DPEHPK3PXP", digits: 6, period: 30, algorithm: "sha1" };

describe("formatCode", () => {
  test("parte en dos mitades y deja los cortos tal cual", () => {
    expect(formatCode("123456")).toBe("123 456");
    expect(formatCode("12345678")).toBe("1234 5678");
    expect(formatCode("1234567")).toBe("1234 567");
    expect(formatCode("123")).toBe("123");
  });
});

describe("remainingFraction", () => {
  test("fracción del periodo, acotada", () => {
    expect(remainingFraction(30, 30)).toBe(1);
    expect(remainingFraction(15, 30)).toBe(0.5);
    expect(remainingFraction(45, 30)).toBe(1);
    expect(remainingFraction(-1, 30)).toBe(0);
    expect(remainingFraction(0, 0)).toBe(0);
  });
});

describe("validateManual", () => {
  test("acepta un alta válida", () => {
    expect(validateManual(ok)).toBeNull();
    expect(validateManual({ ...ok, secret: " jbsw y3dp=== " })).toBeNull();
  });
  test("reglas de Rust: etiqueta, emisor, dígitos y periodo", () => {
    expect(validateManual({ ...ok, label: "   " })).not.toBeNull();
    expect(validateManual({ ...ok, label: "a".repeat(65) })).not.toBeNull();
    expect(validateManual({ ...ok, label: "a".repeat(64) })).toBeNull();
    expect(validateManual({ ...ok, issuer: "b".repeat(65) })).not.toBeNull();
    expect(validateManual({ ...ok, digits: 5 })).not.toBeNull();
    expect(validateManual({ ...ok, digits: 9 })).not.toBeNull();
    expect(validateManual({ ...ok, period: 0 })).not.toBeNull();
    expect(validateManual({ ...ok, period: 301 })).not.toBeNull();
    expect(validateManual({ ...ok, period: 300 })).toBeNull();
  });
  test("secreto vacío o fuera de Base32", () => {
    expect(validateManual({ ...ok, secret: " = " })).toBe("Falta el secreto (Base32)");
    expect(validateManual({ ...ok, secret: "NO-ES-BASE32!!" })).toBe("El secreto no es Base32 válido");
    expect(validateManual({ ...ok, secret: "NO-ES-BASE32!!" })).not.toContain("NO-ES");
  });
  test("validateUri exige el esquema", () => {
    expect(validateUri("  otpauth://totp/a?secret=X")).toBeNull();
    expect(validateUri("https://x")).not.toBeNull();
  });
});

describe("manualRequest", () => {
  test("recorta y manda el emisor vacío como null", () => {
    expect(manualRequest({ ...ok, label: " ana ", issuer: "  " })).toEqual({
      kind: "manual", label: "ana", issuer: null, secret: "JBSWY3DPEHPK3PXP", digits: 6, period: 30, algorithm: "sha1",
    });
  });
});

describe("withOtpLink", () => {
  const host = { name: "web" } as SessionConfig;
  test("sin entrada quita el campo", () => {
    const withLink = { ...host, otp: { entry: "acme", prompt: "code" } } as SessionConfig;
    const next = withOtpLink(withLink, "", "code");
    expect("otp" in next).toBe(false);
    expect("otp" in withLink).toBe(true);
  });
  test("con entrada guarda el enlace y pone 'code' si el prompt va vacío", () => {
    expect(withOtpLink(host, "acme", "  ").otp).toEqual({ entry: "acme", prompt: "code" });
    expect(withOtpLink(host, "acme", " Verification ").otp).toEqual({ entry: "acme", prompt: "Verification" });
  });
});

describe("kindLabel", () => {
  test("TOTP con periodo y HOTP", () => {
    const base = { id: "a", label: "a", algorithm: "sha1", digits: 6 } as const;
    expect(kindLabel({ ...base, kind: { type: "totp", period: 30 } } as OtpEntry)).toBe("TOTP · 30 s");
    expect(kindLabel({ ...base, kind: { type: "hotp", counter: 3 } } as OtpEntry)).toBe("HOTP");
  });
});
