import { describe, expect, it, vi } from "vitest";
import { paintBatch, parseBatch, statsLabel, toRemote, wheelUnits } from "./rdp";

/** Lote como el que escribe `friki-rdp::rects::encode_batch`. */
function batch(rects: { x: number; y: number; w: number; h: number; px: number[] }[]): ArrayBuffer {
  const parts: number[] = [rects.length & 0xff, rects.length >> 8];
  for (const r of rects) {
    for (const v of [r.x, r.y, r.w, r.h]) parts.push(v & 0xff, v >> 8);
    for (let i = 0; i < r.w * r.h; i++) parts.push(...r.px);
  }
  return new Uint8Array(parts).buffer;
}

describe("parseBatch", () => {
  it("lee varios rectángulos con sus píxeles", () => {
    const r = parseBatch(batch([
      { x: 10, y: 20, w: 2, h: 1, px: [1, 2, 3, 255] },
      { x: 300, y: 4, w: 1, h: 1, px: [9, 8, 7, 255] },
    ]));
    expect(r.map((q) => [q.x, q.y, q.w, q.h])).toEqual([[10, 20, 2, 1], [300, 4, 1, 1]]);
    expect(Array.from(r[0].data)).toEqual([1, 2, 3, 255, 1, 2, 3, 255]);
    expect(Array.from(r[1].data)).toEqual([9, 8, 7, 255]);
  });
  it("rechaza lotes truncados o con sobrantes", () => {
    const ok = batch([{ x: 0, y: 0, w: 1, h: 1, px: [1, 2, 3, 255] }]);
    expect(() => parseBatch(ok.slice(0, ok.byteLength - 1))).toThrow(/truncado/);
    const extra = new Uint8Array(ok.byteLength + 1);
    extra.set(new Uint8Array(ok));
    expect(() => parseBatch(extra.buffer)).toThrow(/sobrantes/);
    expect(() => parseBatch(new ArrayBuffer(0))).toThrow();
  });
});

describe("paintBatch", () => {
  it("pinta cada rectángulo en su sitio con putImageData", () => {
    const put = vi.fn();
    const mk = vi.fn((data: Uint8ClampedArray, w: number, h: number) => ({ data, width: w, height: h }) as unknown as ImageData);
    const n = paintBatch(
      { putImageData: put },
      batch([{ x: 5, y: 6, w: 2, h: 2, px: [255, 0, 0, 255] }, { x: 0, y: 0, w: 1, h: 1, px: [0, 0, 255, 255] }]),
      mk,
    );
    expect(n).toBe(2);
    expect(put).toHaveBeenCalledTimes(2);
    expect(put.mock.calls[0][1]).toBe(5);
    expect(put.mock.calls[0][2]).toBe(6);
    expect(mk.mock.calls[0].slice(1)).toEqual([2, 2]);
    expect(Array.from(mk.mock.calls[0][0].slice(0, 4))).toEqual([255, 0, 0, 255]);
  });
});

describe("toRemote", () => {
  const box = { left: 100, top: 50, width: 400, height: 300 };
  it("escala del elemento al escritorio remoto", () => {
    expect(toRemote(300, 200, box, { width: 800, height: 600 })).toEqual({ x: 400, y: 300 });
  });
  it("no se sale del escritorio", () => {
    expect(toRemote(-50, 9999, box, { width: 800, height: 600 })).toEqual({ x: 0, y: 599 });
  });
});

describe("wheelUnits", () => {
  it("hacia abajo es negativo y una muesca son 120", () => {
    expect(wheelUnits(100, 0)).toBe(-120);
    expect(wheelUnits(-100, 0)).toBe(120);
    expect(wheelUnits(3, 1)).toBe(-120);
  });
});

describe("statsLabel", () => {
  it("fijo: perfil y medidas", () => {
    expect(statsLabel({ negotiated: "high", level: "high", auto: false, fps: 31, rttMs: 12, kbps: 640 })).toBe("high · 31 fps · 12 ms · 640 kb/s");
  });
  it("auto: muestra el nivel actual si difiere de lo negociado", () => {
    expect(statsLabel({ negotiated: "medium", level: "low", auto: true, fps: 9, rttMs: null, kbps: 2400 })).toBe("auto · medium (ahora low) · 9 fps · — · 2.4 Mb/s");
  });
});
