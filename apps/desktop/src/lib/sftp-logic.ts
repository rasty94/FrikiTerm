// Lógica pura del explorador SFTP/local: orden, rutas y formato. Sin dependencias de Svelte ni Tauri.
import type { EntryDto } from "./types";
import { t } from "./i18n.svelte";

export type SortKey = "name" | "size" | "mtime";
export interface SortState {
  key: SortKey;
  dir: "asc" | "desc";
}

/** Se puede entrar en ella: carpeta, o enlace a una carpeta. */
export const isDir = (e: Pick<EntryDto, "kind" | "target">): boolean => e.kind === "dir" || e.target === "dir";

/** Carpetas primero siempre; el orden de columna se aplica dentro de cada grupo. */
export function sortEntries(entries: EntryDto[], s: SortState): EntryDto[] {
  const sign = s.dir === "asc" ? 1 : -1;
  return [...entries].sort((a, b) => {
    const group = (isDir(a) ? 0 : 1) - (isDir(b) ? 0 : 1);
    if (group !== 0) return group;
    let c: number;
    if (s.key === "size") c = a.size - b.size;
    else if (s.key === "mtime") c = (a.mtime ?? 0) - (b.mtime ?? 0);
    else c = a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" });
    return c * sign || a.name.localeCompare(b.name);
  });
}

/** Une una ruta base con un nombre usando "/" (sirve para rutas remotas y locales POSIX). */
export function joinPath(base: string, name: string): string {
  if (base === "") return name;
  return `${base.endsWith("/") ? base : `${base}/`}${name}`;
}

/** Padre de una ruta; el padre de la raíz es la raíz. */
export function parentPath(path: string): string {
  const trimmed = path.replace(/\/+$/, "");
  const idx = trimmed.lastIndexOf("/");
  if (idx <= 0) return "/";
  return trimmed.slice(0, idx);
}

export interface Crumb {
  label: string;
  path: string;
}

/** Migas de pan desde la raíz hasta `path`. */
export function breadcrumb(path: string): Crumb[] {
  const crumbs: Crumb[] = [{ label: "/", path: "/" }];
  let acc = "";
  for (const seg of path.split("/").filter((s) => s !== "")) {
    acc = `${acc}/${seg}`;
    crumbs.push({ label: seg, path: acc });
  }
  return crumbs;
}

/**
 * Rutas locales: relativas a la raíz del panel, donde "" es la propia raíz.
 * El backend (LocalFs) sólo acepta rutas relativas; la raíz absoluta vive en `FsRef.root`.
 */
export function relParent(rel: string): string {
  const idx = rel.lastIndexOf("/");
  return idx < 0 ? "" : rel.slice(0, idx);
}

/** Nombre visible de una raíz absoluta ("/Users/x" -> "x", "/" -> "/"). */
export function rootLabel(root: string): string {
  return root.split(/[\\/]/).filter((s) => s !== "").pop() ?? "/";
}

/** Migas de una ruta local relativa: la primera es la raíz, etiquetada con `rootName`. */
export function relBreadcrumb(rootName: string, rel: string): Crumb[] {
  const crumbs: Crumb[] = [{ label: rootName, path: "" }];
  let acc = "";
  for (const seg of rel.split("/").filter((s) => s !== "")) {
    acc = joinPath(acc, seg);
    crumbs.push({ label: seg, path: acc });
  }
  return crumbs;
}

const UNITS = ["B", "KB", "MB", "GB", "TB"];

/** 1536 -> "1.5 KB". Base 1024. */
export function formatSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "—";
  let v = bytes;
  let i = 0;
  while (v >= 1024 && i < UNITS.length - 1) {
    v /= 1024;
    i++;
  }
  return i === 0 ? `${v} B` : `${v.toFixed(1)} ${UNITS[i]}`;
}

// Locale del usuario, formato compacto: "14 nov 2023, 23:13" en es-ES.
const MTIME_FMT = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

/** mtime llega en segundos Unix (null si el servidor no lo da). */
export function formatMtime(secs: number | null): string {
  if (secs === null) return "—";
  return MTIME_FMT.format(new Date(secs * 1000));
}

/** Aviso del botón «Elegir carpeta local»: en Android no se elige carpeta, los ficheros van al directorio de la app. */
export function pickLocalHint(android: boolean, root: string): string | null {
  return android ? t("lib.sftp.androidHint", { root }) : null;
}

/**
 * Punto CSS de un arrastre nativo. Tauri lo llama `PhysicalPosition`, pero wry solo da píxeles
 * físicos en Windows: en macOS y Linux ya son lógicos.
 */
export function dropPoint(pos: { x: number; y: number }, dpr: number, windows: boolean): { x: number; y: number } {
  const k = windows ? dpr || 1 : 1;
  return { x: pos.x / k, y: pos.y / k };
}

/** Nombres de `names` que ya existen. `ignoreCase`: el disco local (macOS, Windows) no distingue mayúsculas ni formas Unicode. */
export function clashes(existing: string[], names: string[], ignoreCase: boolean): string[] {
  const key = (n: string) => (ignoreCase ? n.normalize().toLowerCase() : n);
  const have = new Set(existing.map(key));
  return names.filter((n) => have.has(key(n)));
}
