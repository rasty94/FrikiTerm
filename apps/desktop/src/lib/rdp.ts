// Lógica de la vista RDP sin DOM propio: decodificar lotes de rectángulos y pintarlos en un canvas.
//
// Formato del lote (little-endian, lo escribe `friki-rdp::rects::encode_batch`): `u16 n` y, por
// rectángulo, `u16 x, y, w, h` seguido de `w*h*4` bytes RGBA con las filas compactadas.

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
  /** RGBA, `w * h * 4` bytes. */
  data: Uint8ClampedArray;
}

/** Descodifica un lote; lanza si está truncado o le sobran bytes. */
export function parseBatch(buf: ArrayBuffer): Rect[] {
  const view = new DataView(buf);
  if (view.byteLength < 2) throw new Error("lote RDP vacío");
  const n = view.getUint16(0, true);
  let at = 2;
  const out: Rect[] = [];
  for (let i = 0; i < n; i++) {
    if (at + 8 > view.byteLength) throw new Error("lote RDP truncado");
    const x = view.getUint16(at, true);
    const y = view.getUint16(at + 2, true);
    const w = view.getUint16(at + 4, true);
    const h = view.getUint16(at + 6, true);
    at += 8;
    const len = w * h * 4;
    if (at + len > view.byteLength) throw new Error("lote RDP truncado");
    out.push({ x, y, w, h, data: new Uint8ClampedArray(buf, at, len) });
    at += len;
  }
  if (at !== view.byteLength) throw new Error("lote RDP con bytes sobrantes");
  return out;
}

export interface PaintTarget {
  putImageData(image: ImageData, dx: number, dy: number): void;
}

/** Pinta cada rectángulo con `putImageData`; devuelve cuántos. `mk` se puede sustituir en pruebas. */
export function paintBatch(
  ctx: PaintTarget,
  buf: ArrayBuffer,
  mk: (data: Uint8ClampedArray<ArrayBuffer>, w: number, h: number) => ImageData = (d, w, h) => new ImageData(d, w, h),
): number {
  const rects = parseBatch(buf);
  for (const r of rects) ctx.putImageData(mk(r.data as Uint8ClampedArray<ArrayBuffer>, r.w, r.h), r.x, r.y);
  return rects.length;
}

/** Coordenada de ratón del elemento -> píxel del escritorio remoto (el canvas se escala por CSS). */
export function toRemote(clientX: number, clientY: number, box: { left: number; top: number; width: number; height: number }, size: { width: number; height: number }): { x: number; y: number } {
  const clamp = (v: number, max: number) => Math.max(0, Math.min(max - 1, Math.floor(v)));
  return {
    x: clamp(((clientX - box.left) * size.width) / box.width, size.width),
    y: clamp(((clientY - box.top) * size.height) / box.height, size.height),
  };
}

/** `WheelEvent.deltaY/X` (positivo = abajo/derecha) -> unidades de RDP (120 por muesca; positivo = arriba). */
export function wheelUnits(delta: number, deltaMode: number): number {
  // deltaMode 0 = píxeles (≈ 100 por muesca en la mayoría de los ratones), 1 = líneas (3 por muesca), 2 = páginas.
  const notches = deltaMode === 1 ? delta / 3 : deltaMode === 2 ? delta * 3 : delta / 100;
  const units = Math.round(-notches * 120);
  return Math.max(-32768, Math.min(32767, units));
}


export interface RdpStatsView {
  negotiated: string;
  level: string;
  auto: boolean;
  fps: number;
  rttMs: number | null;
  kbps: number;
}

/** Texto discreto de la barra de estado: perfil efectivo y medidas. */
export function statsLabel(s: RdpStatsView): string {
  const profile = s.auto ? `auto · ${s.negotiated}` + (s.level !== s.negotiated ? ` (ahora ${s.level})` : "") : s.negotiated;
  const rtt = s.rttMs === null ? "—" : `${s.rttMs} ms`;
  const rate = s.kbps >= 1000 ? `${(s.kbps / 1000).toFixed(1)} Mb/s` : `${s.kbps} kb/s`;
  return `${profile} · ${s.fps} fps · ${rtt} · ${rate}`;
}

/** Lo que no cambia en caliente: se negocia al conectar. */
export const NEGOTIATED_NOTE = "La profundidad de color y los efectos del escritorio se negocian al conectar: cambian al reconectar. Los fotogramas por segundo y el agrupado se ajustan en vivo.";
