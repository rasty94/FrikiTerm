// Lógica pura de snippets: validación de la lista y bytes que se envían a term_write.
import type { Snippet } from "./types";
import { t } from "./i18n.svelte";

/** Devuelve el primer problema de la lista, o null si es válida. */
export function validateSnippets(list: Snippet[]): string | null {
  const seen = new Set<string>();
  for (const s of list) {
    const name = s.name.trim();
    if (name === "") return t("lib.snippet.nameRequired");
    if (seen.has(name)) return t("lib.snippet.duplicate", { name });
    seen.add(name);
    if (s.command.trim() === "") return t("lib.snippet.empty", { name });
  }
  return null;
}

/** Bytes para term_write. Con `newline`, se añade el "\r" que espera un terminal al pulsar Enter. */
export function snippetBytes(command: string, newline: boolean): Uint8Array {
  return new TextEncoder().encode(newline ? `${command}\r` : command);
}
