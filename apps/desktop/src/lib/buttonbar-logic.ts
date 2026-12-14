// Lógica pura de barras de botones: validación (espejo de check_button_bars en Rust),
// bytes de un botón y paneles destino. Sin IPC ni estado: se prueba con `npm test`.
import type { ButtonBar, ButtonRef, SessionConfig, Snippet, TermTarget } from "./types";
import type { Leaf } from "./state.svelte";
import { broadcastTargets } from "./layout";
import { snippetBytes } from "./snippet-logic";

// Mismos límites que keys.rs (MAX_BARS, MAX_BUTTONS, MAX_BAR_TEXT).
export const MAX_BARS = 50;
export const MAX_BUTTONS = 100;
export const MAX_BAR_TEXT = 64;
export const MAX_BUTTON_TEXT = 1024;

const ESCAPES: Record<string, string> = { r: "\r", n: "\n", t: "\t", e: "\x1b", "\\": "\\" };

/** Interpreta los escapes de un texto propio (\r \n \t \e \\ \xHH). null si hay un escape mal formado. */
export function unescapeText(s: string): string | null {
  let out = "";
  for (let i = 0; i < s.length; i++) {
    if (s[i] !== "\\") {
      out += s[i];
      continue;
    }
    const c = s[++i];
    if (c === "x") {
      const hex = s.slice(i + 1, i + 3);
      if (!/^[0-9a-fA-F]{2}$/.test(hex)) return null;
      out += String.fromCharCode(parseInt(hex, 16));
      i += 2;
    } else if (c !== undefined && c in ESCAPES) {
      out += ESCAPES[c];
    } else {
      return null;
    }
  }
  return out;
}

function badText(s: string): boolean {
  const t = s.trim();
  return t === "" || [...t].length > MAX_BAR_TEXT || /[\x00-\x1f\x7f-\x9f]/.test(t);
}

/** Devuelve el primer problema de la lista, o null si es válida. */
export function validateButtonBars(list: ButtonBar[]): string | null {
  if (list.length > MAX_BARS) return "Demasiadas barras de botones";
  const seen = new Set<string>();
  for (const bar of list) {
    const name = bar.name.trim();
    if (badText(name)) return "Cada barra necesita un nombre (hasta 64 caracteres, sin saltos de línea)";
    if (seen.has(name)) return `Nombre de barra duplicado: ${name}`;
    seen.add(name);
    if (bar.buttons.length > MAX_BUTTONS) return `Demasiados botones en «${name}»`;
    for (const b of bar.buttons) {
      if (badText(b.label)) return `Hay un botón sin etiqueta en «${name}»`;
      const text = b.text ?? "";
      if (b.snippet === "") {
        if (text === "") return `El botón «${b.label.trim()}» de «${name}» necesita un snippet o un texto`;
        if ([...text].length > MAX_BUTTON_TEXT) return `El texto del botón «${b.label.trim()}» es demasiado largo`;
        if (unescapeText(text) === null) return `Escape no válido en el botón «${b.label.trim()}» (usa \\r \\n \\t \\e \\\\ o \\xHH)`;
      } else if (badText(b.snippet)) return `Hay un botón sin snippet en «${name}»`;
    }
  }
  return null;
}

/** Bytes que envía un botón, o null si su snippet ya no existe o su texto no es válido (deshabilitado). */
export function buttonBytes(button: ButtonRef, snippets: readonly Snippet[]): Uint8Array | null {
  if (button.snippet === "") {
    const text = unescapeText(button.text ?? "");
    return text ? snippetBytes(text, button.newline) : null;
  }
  const s = snippets.find((x) => x.name === button.snippet);
  return s ? snippetBytes(s.command, button.newline) : null;
}

/**
 * Paneles que reciben un botón: el activo de la pestaña (si tiene sesión abierta) más, con
 * «Enviar a todos» activo, los demás paneles abiertos. Reutiliza `broadcastTargets`, la misma
 * regla que la entrada de teclado.
 */
export function buttonTargets(leaves: readonly Leaf[], active: number, broadcast: boolean): number[] {
  const src = leaves.find((l) => l.id === active);
  if (!src || src.status.state !== "open") return [];
  return [src.id, ...broadcastTargets(leaves, active, broadcast)];
}

/** Barra a mostrar: el primer nombre que siga existiendo, por orden de preferencia; si no, la primera. */
export function pickBar(bars: readonly ButtonBar[], ...names: (string | null | undefined)[]): ButtonBar | null {
  for (const n of names) {
    const b = n ? bars.find((x) => x.name === n) : undefined;
    if (b) return b;
  }
  return bars[0] ?? null;
}

/** Barra por defecto de la sesión de un panel (host guardado o conexión rápida). */
export function sessionBar(target: TermTarget, hosts: readonly SessionConfig[]): string | null {
  if (target.kind === "saved") return hosts.find((h) => h.name === target.name)?.button_bar ?? null;
  if (target.kind === "quick") return target.spec.button_bar ?? null;
  return null;
}
