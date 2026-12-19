// Idioma de la interfaz. El español es el original; el inglés debe tener siempre las mismas claves.
// Diccionarios en `src/locales/<idioma>/<área>.json` (anidados); la clave completa es `área.ruta.anidada`.
// Ver docs/I18N.md.

export type Lang = "es" | "en";
export type LangPref = "auto" | Lang;
export type Dict = Record<string, string>;

/** Aplana `{a: {b: "x"}}` de un fichero `área.json` a `{"área.a.b": "x"}`. */
export function flatten(area: string, tree: unknown, out: Dict = {}): Dict {
  if (typeof tree === "string") out[area] = tree;
  else if (tree && typeof tree === "object") for (const [k, v] of Object.entries(tree)) flatten(`${area}.${k}`, v, out);
  return out;
}

/** Une los ficheros de un idioma (`ruta/área.json` → módulo) en un único diccionario plano. */
export function buildDict(files: Record<string, unknown>): Dict {
  const out: Dict = {};
  for (const [path, mod] of Object.entries(files)) flatten(path.split("/").pop()!.replace(/\.json$/, ""), mod, out);
  return out;
}

/** Preferencia explícita > idioma del navegador/SO (`es*` → español, el resto → inglés). */
export function resolveLang(pref: string | undefined, navigatorLang: string | undefined): Lang {
  if (pref === "es" || pref === "en") return pref;
  return (navigatorLang ?? "").toLowerCase().startsWith("es") ? "es" : "en";
}

/** Sustituye `{nombre}` por `params.nombre`. */
export function interpolate(text: string, params?: Record<string, string | number>): string {
  return params ? text.replace(/\{(\w+)\}/g, (m, k: string) => (k in params ? String(params[k]) : m)) : text;
}

const load = (files: Record<string, unknown>) => buildDict(files);
export const dicts: Record<Lang, Dict> = {
  es: load(import.meta.glob("../locales/es/*.json", { eager: true, import: "default" })),
  en: load(import.meta.glob("../locales/en/*.json", { eager: true, import: "default" })),
};

const state = $state({ pref: "auto" as LangPref, nav: typeof navigator === "undefined" ? "" : navigator.language });
const current = $derived(resolveLang(state.pref, state.nav));
const warned = new Set<string>();

/** Idioma activo (reactivo). */
export const lang = (): Lang => current;

/** Cambia la preferencia (`auto` | `es` | `en`) y actualiza `<html lang>`. */
export function setLangPref(pref: string): void {
  state.pref = pref === "es" || pref === "en" ? pref : "auto";
  if (typeof document !== "undefined") document.documentElement.lang = resolveLang(state.pref, state.nav);
}

/** Traduce `clave` (reactivo al idioma). Falta en inglés: español; falta en ambos: la clave. */
export function t(key: string, params?: Record<string, string | number>): string {
  const l = current;
  let text = dicts[l][key];
  if (text === undefined && l !== "es") {
    text = dicts.es[key];
    if (import.meta.env.DEV && !warned.has(key)) {
      warned.add(key);
      console.warn(`[i18n] falta la clave "${key}" en ${l}`);
    }
  }
  return interpolate(text ?? key, params);
}

setLangPref("auto"); // <html lang> acorde desde el primer momento (antes de cargar los ajustes)
