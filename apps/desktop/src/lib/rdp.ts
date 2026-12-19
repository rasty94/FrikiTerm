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

/** Marca de "cambio de tamaño" en el campo de número de rectángulos (ver `friki-rdp::rects::encode_resize`). */
const RESIZE_MARK = 0xffff;

/** Si el mensaje es un cambio de tamaño del escritorio (`u16 0xFFFF, w, h`), sus medidas; si es un lote, `null`. */
export function batchResize(buf: ArrayBuffer): { width: number; height: number } | null {
  if (buf.byteLength !== 6) return null;
  const view = new DataView(buf);
  if (view.getUint16(0, true) !== RESIZE_MARK) return null;
  return { width: view.getUint16(2, true), height: view.getUint16(4, true) };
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
  const profile = s.auto ? `auto · ${s.negotiated}` + (s.level !== s.negotiated ? t("lib.rdp.now", { level: s.level }) : "") : s.negotiated;
  const rtt = s.rttMs === null ? "—" : `${s.rttMs} ms`;
  const rate = s.kbps >= 1000 ? `${(s.kbps / 1000).toFixed(1)} Mb/s` : `${s.kbps} kb/s`;
  return `${profile} · ${s.fps} fps · ${rtt} · ${rate}`;
}

import { t } from "./i18n.svelte";

/** Lo que no cambia en caliente: se negocia al conectar. */
export const negotiatedNote = (): string => t("lib.rdp.negotiatedNote");
/** Obsoleto: usar `negotiatedNote()`, que sigue al idioma. */
export const NEGOTIATED_NOTE = "La profundidad de color y los efectos del escritorio se negocian al conectar: cambian al reconectar. Los fotogramas por segundo y el agrupado se ajustan en vivo.";

/** Espera tras el último cambio de tamaño de la ventana antes de pedírselo al servidor. */
export const RESIZE_DEBOUNCE_MS = 400;

/**
 * Antirrebote del tamaño de la vista: llama a `send` con el último tamaño cuando pasan `ms` sin
 * cambios, y solo si difiere del que ya tiene el escritorio remoto (o el último pedido). Los
 * límites del protocolo (200..8192, ancho par, área máxima) los aplica el backend.
 * Píxeles lógicos (CSS), sin multiplicar por `devicePixelRatio`.
 */
export function resizeDebouncer(
  send: (size: { width: number; height: number }) => void,
  ms = RESIZE_DEBOUNCE_MS,
  timers: { set: (f: () => void, ms: number) => unknown; clear: (t: unknown) => void } = {
    set: (f, t) => setTimeout(f, t),
    clear: (t) => clearTimeout(t as ReturnType<typeof setTimeout>),
  },
) {
  let timer: unknown = null;
  let known = { width: 0, height: 0 };
  return {
    /** Tamaño que tiene el escritorio ahora (al conectar o tras un cambio del servidor). */
    setKnown(size: { width: number; height: number }) {
      known = size;
    },
    request(size: { width: number; height: number }) {
      if (timer !== null) timers.clear(timer);
      timer = timers.set(() => {
        timer = null;
        const w = Math.floor(size.width);
        const h = Math.floor(size.height);
        if (w <= 0 || h <= 0 || (w === known.width && h === known.height)) return;
        known = { width: w, height: h };
        send({ width: w, height: h });
      }, ms);
    },
    cancel() {
      if (timer !== null) timers.clear(timer);
      timer = null;
    },
  };
}

/** Cota del portapapeles de texto en cada sentido (bytes en UTF-8); la misma que `friki-rdp::clip::MAX_CLIP_BYTES`. */
export const RDP_CLIP_MAX_BYTES = 1024 * 1024;

/**
 * ¿Hay que ofrecer este texto local al servidor? No si está vacío, si es el último que ya se
 * sincronizó (lo enviado o lo recibido del servidor: evita que vuelva en bucle) o si pasa la cota.
 */
export function clipboardToSend(text: string, last: string | null): { send: true } | { send: false; tooBig: boolean } {
  if (!text || text === last) return { send: false, tooBig: false };
  if (new TextEncoder().encode(text).length > RDP_CLIP_MAX_BYTES) return { send: false, tooBig: true };
  return { send: true };
}
