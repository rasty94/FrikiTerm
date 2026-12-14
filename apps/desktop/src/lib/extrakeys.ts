// Teclas extra para el teclado en pantalla (móvil): las que no trae o cuestan de escribir.

export type ExtraKey = "esc" | "tab" | "up" | "down" | "left" | "right" | "home" | "end";

export const EXTRA_KEYS: { key: ExtraKey; label: string; name: string }[] = [
  { key: "esc", label: "Esc", name: "Escape" },
  { key: "tab", label: "Tab", name: "Tabulador" },
  { key: "left", label: "←", name: "Flecha izquierda" },
  { key: "down", label: "↓", name: "Flecha abajo" },
  { key: "up", label: "↑", name: "Flecha arriba" },
  { key: "right", label: "→", name: "Flecha derecha" },
  { key: "home", label: "Inicio", name: "Inicio" },
  { key: "end", label: "Fin", name: "Fin" },
];

/** Símbolos que el teclado en pantalla esconde en otra página. */
export const EXTRA_SYMBOLS = ["-", "/", "|", "~", "*", "$"];

const ARROW: Partial<Record<ExtraKey, string>> = { up: "A", down: "B", right: "C", left: "D", home: "H", end: "F" };

/** Secuencia de la tecla; con el modo de cursor de aplicación (DECCKM) las flechas van como SS3, igual que xterm. */
export function keySeq(key: ExtraKey, appCursor: boolean): string {
  if (key === "esc") return "\x1b";
  if (key === "tab") return "\t";
  return (appCursor ? "\x1bO" : "\x1b[") + ARROW[key];
}

/** Ctrl+carácter: letras, espacio y @[\]^_ van a 0x00-0x1f; «?» es DEL. Otro carácter: null. */
export function ctrlChar(ch: string): string | null {
  if (ch.length !== 1) return null;
  if (ch === "?") return "\x7f";
  if (ch === " ") return "\x00";
  const c = ch.toUpperCase().charCodeAt(0);
  return c >= 0x40 && c <= 0x5f ? String.fromCharCode(c & 0x1f) : null;
}

/** URL http(s) que cubre la columna `col` de una línea lógica, sin la puntuación final que la cierra. */
export function urlAt(line: string, col: number): string | null {
  for (const m of line.matchAll(/https?:\/\/[^\s"'<>`]+/g)) {
    const url = m[0].replace(/[.,;:!?)\]}]+$/, "");
    if (col >= m.index && col < m.index + url.length) return url;
  }
  return null;
}
