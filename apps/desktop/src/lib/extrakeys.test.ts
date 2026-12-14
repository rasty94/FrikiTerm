import { describe, expect, it } from "vitest";
import { ctrlChar, keySeq, urlAt } from "./extrakeys";

describe("keySeq", () => {
  it("flechas en modo normal y en modo de cursor de aplicación", () => {
    expect(keySeq("up", false)).toBe("\x1b[A");
    expect(keySeq("left", false)).toBe("\x1b[D");
    expect(keySeq("up", true)).toBe("\x1bOA");
    expect(keySeq("end", true)).toBe("\x1bOF");
  });
  it("Esc y Tab no dependen del modo", () => {
    expect(keySeq("esc", true)).toBe("\x1b");
    expect(keySeq("tab", false)).toBe("\t");
  });
});

describe("ctrlChar", () => {
  it("letras en minúscula o mayúscula", () => {
    expect(ctrlChar("c")).toBe("\x03");
    expect(ctrlChar("C")).toBe("\x03");
    expect(ctrlChar("a")).toBe("\x01");
    expect(ctrlChar("z")).toBe("\x1a");
  });
  it("símbolos de control y DEL", () => {
    expect(ctrlChar("[")).toBe("\x1b");
    expect(ctrlChar("@")).toBe("\x00");
    expect(ctrlChar(" ")).toBe("\x00");
    expect(ctrlChar("?")).toBe("\x7f");
  });
  it("sin equivalente: null", () => {
    expect(ctrlChar("1")).toBeNull();
    expect(ctrlChar("ñ")).toBeNull();
    expect(ctrlChar("ab")).toBeNull();
  });
});

describe("urlAt", () => {
  const line = "ver https://example.com/a?b=1, y (http://x.es/doc).";
  it("devuelve la URL bajo la columna, sin la puntuación final", () => {
    expect(urlAt(line, 4)).toBe("https://example.com/a?b=1");
    expect(urlAt(line, 28)).toBe("https://example.com/a?b=1");
    expect(urlAt(line, 35)).toBe("http://x.es/doc");
  });
  it("fuera de una URL o sobre su puntuación final: null", () => {
    expect(urlAt(line, 0)).toBeNull();
    expect(urlAt(line, 29)).toBeNull();
    expect(urlAt("sin enlaces", 3)).toBeNull();
  });
});
