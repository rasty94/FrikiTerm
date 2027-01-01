import { describe, expect, it } from "vitest";
import { cleanPaste, needsPasteConfirm } from "./paste";

describe("cleanPaste", () => {
  it("quita ESC y CSI: no se puede cerrar el pegado entre corchetes", () => {
    expect(cleanPaste("echo a\x1b[201~rm -rf x\r")).toBe("echo a[201~rm -rf x\r");
    expect(cleanPaste("a\x9b201~b")).toBe("a201~b");
  });
});

describe("needsPasteConfirm", () => {
  it("una línea no pide confirmación", () => {
    expect(needsPasteConfirm("ls -la", true)).toBe(false);
    expect(needsPasteConfirm("ls\t-la", false)).toBe(false);
    expect(needsPasteConfirm("", false)).toBe(false);
  });
  it("un salto final solo se admite con bracketed paste", () => {
    expect(needsPasteConfirm("ls\n", true)).toBe(false);
    expect(needsPasteConfirm("ls\r\n", true)).toBe(false);
    expect(needsPasteConfirm("ls\n", false)).toBe(true);
    expect(needsPasteConfirm("ls\r", false)).toBe(true);
  });
  it("varias líneas sí", () => {
    for (const b of [true, false]) {
      expect(needsPasteConfirm("a\nb", b)).toBe(true);
      expect(needsPasteConfirm("a\r\nb\r\n", b)).toBe(true);
      expect(needsPasteConfirm("\n\n", b)).toBe(true);
    }
  });
  it("los caracteres de control también", () => {
    expect(needsPasteConfirm("ls\x03", true)).toBe(true);
    expect(needsPasteConfirm("ls\x7f", true)).toBe(true);
    expect(needsPasteConfirm("ls\x85", true)).toBe(true);
  });
});
