// Cursor del servidor RDP sobre el canvas: imagen RGBA (con hotspot) -> `cursor: url(...) hx hy`.
//
// El backend manda cada imagen una sola vez por `id` (base64 RGBA sin premultiplicar) y luego solo
// el `id`; aquí se guarda y se rasteriza al tamaño con que se ve el escritorio: si el canvas se
// muestra a escala `k` (ajuste a la ventana), el cursor también. Los navegadores ignoran cursores
// CSS de más de 128×128, así que ese es el tope; por encima se reduce, y si no cabe, cursor normal.

export const MAX_CURSOR = 128;

export interface CursorImage {
  width: number;
  height: number;
  hotX: number;
  hotY: number;
  rgba: Uint8ClampedArray<ArrayBuffer>;
}

export function decodeRgba(b64: string): Uint8ClampedArray<ArrayBuffer> {
  const bin = atob(b64);
  const out = new Uint8ClampedArray(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** Tamaño y hotspot en píxeles CSS para la escala `k` del canvas (1 = un píxel remoto por píxel CSS). */
export function cursorBox(img: Pick<CursorImage, "width" | "height" | "hotX" | "hotY">, k: number): { w: number; h: number; hx: number; hy: number } | null {
  if (!(k > 0) || img.width < 1 || img.height < 1) return null;
  // Tope del navegador: se reduce la escala hasta que quepa.
  const s = Math.min(k, MAX_CURSOR / img.width, MAX_CURSOR / img.height);
  const w = Math.max(1, Math.round(img.width * s));
  const h = Math.max(1, Math.round(img.height * s));
  const clamp = (v: number, max: number) => Math.max(0, Math.min(max - 1, Math.round(v * s)));
  return { w, h, hx: clamp(img.hotX, w), hy: clamp(img.hotY, h) };
}

/** Valor de `cursor` para una imagen; `toUrl` rasteriza al tamaño pedido (se sustituye en pruebas). */
export function cursorCss(img: CursorImage, k: number, toUrl: (img: CursorImage, w: number, h: number) => string | null): string {
  const box = cursorBox(img, k);
  const url = box && toUrl(img, box.w, box.h);
  return box && url ? `url(${url}) ${box.hx} ${box.hy}, auto` : "default";
}

/** Rasteriza con un canvas auxiliar (PNG en data URL). */
export function canvasToUrl(img: CursorImage, w: number, h: number): string | null {
  const src = document.createElement("canvas");
  src.width = img.width;
  src.height = img.height;
  const sctx = src.getContext("2d");
  if (!sctx) return null;
  sctx.putImageData(new ImageData(img.rgba, img.width, img.height), 0, 0);
  if (w === img.width && h === img.height) return src.toDataURL("image/png");
  const dst = document.createElement("canvas");
  dst.width = w;
  dst.height = h;
  const dctx = dst.getContext("2d");
  if (!dctx) return null;
  dctx.imageSmoothingQuality = "high";
  dctx.drawImage(src, 0, 0, w, h);
  return dst.toDataURL("image/png");
}

/** Estado del cursor remoto: lo último que pidió el servidor y las imágenes ya recibidas. */
export class RemoteCursor {
  private images = new Map<number, CursorImage>();
  private mode: "default" | "hidden" | number = "default";
  private cached: { key: string; css: string } | null = null;

  /** Al reconectar los `id` empiezan de cero: se olvida todo. */
  reset() {
    this.images.clear();
    this.mode = "default";
    this.cached = null;
  }
  setDefault() {
    this.mode = "default";
  }
  setHidden() {
    this.mode = "hidden";
  }
  /** `rgba` nulo = el `id` ya se envió antes; si no se conoce, se queda el cursor normal. */
  setImage(id: number, width: number, height: number, hotX: number, hotY: number, rgba: string | null) {
    if (rgba !== null) {
      const data = decodeRgba(rgba);
      if (data.length !== width * height * 4) return;
      // Misma cota que la caché del servidor (25) con holgura; al llenarse se vacía.
      if (this.images.size >= 128) this.images.clear();
      this.images.set(id, { width, height, hotX, hotY, rgba: data });
    }
    this.mode = this.images.has(id) ? id : "default";
  }

  /** Valor CSS de `cursor` para la escala `k` del canvas. */
  css(k: number, toUrl = canvasToUrl): string {
    if (this.mode === "hidden") return "none";
    if (this.mode === "default") return "default";
    const img = this.images.get(this.mode);
    if (!img) return "default";
    const key = `${this.mode}@${k.toFixed(3)}`;
    if (this.cached?.key !== key) this.cached = { key, css: cursorCss(img, k, toUrl) };
    return this.cached.css;
  }
}
