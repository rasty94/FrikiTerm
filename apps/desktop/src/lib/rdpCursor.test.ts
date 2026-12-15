import { describe, expect, it } from "vitest";
import { cursorBox, cursorCss, decodeRgba, RemoteCursor } from "./rdpCursor";

const b64 = (bytes: number[]) => btoa(String.fromCharCode(...bytes));
const img = { width: 32, height: 32, hotX: 10, hotY: 4, rgba: new Uint8ClampedArray(32 * 32 * 4) };

describe("cursorBox", () => {
  it("a escala 1 no cambia nada", () => {
    expect(cursorBox(img, 1)).toEqual({ w: 32, h: 32, hx: 10, hy: 4 });
  });
  it("con el canvas a la mitad, el cursor y su hotspot también", () => {
    expect(cursorBox(img, 0.5)).toEqual({ w: 16, h: 16, hx: 5, hy: 2 });
  });
  it("por encima de 128 se reduce y el hotspot sigue dentro", () => {
    const big = { width: 384, height: 384, hotX: 383, hotY: 0 };
    expect(cursorBox(big, 1)).toEqual({ w: 128, h: 128, hx: 127, hy: 0 });
    expect(cursorBox({ ...big, width: 256 }, 2)).toEqual({ w: 85, h: 128, hx: 84, hy: 0 });
  });
  it("sin escala válida no hay cursor", () => {
    expect(cursorBox(img, 0)).toBeNull();
    expect(cursorBox(img, NaN)).toBeNull();
  });
});

describe("cursorCss", () => {
  it("compone url, hotspot y alternativa", () => {
    expect(cursorCss(img, 1, () => "data:image/png;base64,AA")).toBe("url(data:image/png;base64,AA) 10 4, auto");
  });
  it("si no se puede rasterizar, cursor normal", () => {
    expect(cursorCss(img, 1, () => null)).toBe("default");
  });
});

describe("RemoteCursor", () => {
  const px = [1, 2, 3, 255]; // 1×1
  it("por defecto, oculto e imagen cacheada por id", () => {
    const c = new RemoteCursor();
    const urls: string[] = [];
    const toUrl = () => {
      urls.push("x");
      return "data:u";
    };
    expect(c.css(1, toUrl)).toBe("default");
    c.setHidden();
    expect(c.css(1, toUrl)).toBe("none");
    c.setImage(7, 1, 1, 0, 0, b64(px));
    expect(c.css(1, toUrl)).toBe("url(data:u) 0 0, auto");
    expect(c.css(1, toUrl)).toBe("url(data:u) 0 0, auto");
    expect(urls.length).toBe(1); // misma escala: no se rasteriza de nuevo
    c.setHidden();
    c.setImage(7, 1, 1, 0, 0, null); // reutilizado por id, sin datos
    expect(c.css(1, toUrl)).toBe("url(data:u) 0 0, auto");
    c.css(2, toUrl);
    expect(urls.length).toBe(2); // otra escala: se rasteriza de nuevo
  });
  it("un id desconocido sin datos deja el cursor normal; datos de tamaño incorrecto se ignoran", () => {
    const c = new RemoteCursor();
    c.setImage(9, 1, 1, 0, 0, null);
    expect(c.css(1)).toBe("default");
    c.setImage(3, 2, 2, 0, 0, b64(px));
    expect(c.css(1)).toBe("default");
  });
  it("decodeRgba", () => {
    expect([...decodeRgba(b64([0, 255, 128]))]).toEqual([0, 255, 128]);
  });
});
