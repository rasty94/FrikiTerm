import { t } from "./i18n.svelte";

// Atajos globales. macOS usa Cmd; el resto Ctrl+Shift para no pisar los de la shell (^C, ^W, ^D…).
export type ShortcutAction =
  | "newTab" | "closeTab" | "nextTab" | "prevTab" | "splitRight" | "splitDown" | "nextPane"
  | "broadcast" | "find" | "zoomIn" | "zoomOut" | "zoomReset"
  | "view:hosts" | "view:terminal" | "view:sftp" | "view:keychain" | "view:snippets" | "view:forwards" | "view:settings";

interface Def {
  action: ShortcutAction;
  label: string;
  /** Combinación: modificadores en minúscula + `KeyboardEvent.code` (independiente del layout). */
  mac: string[];
  other: string[];
}

export const SHORTCUTS: Def[] = [
  { action: "newTab", get label() { return t("lib.shortcuts.newTab"); }, mac: ["meta+KeyT"], other: ["ctrl+shift+KeyT"] },
  { action: "closeTab", get label() { return t("lib.shortcuts.closeTab"); }, mac: ["meta+KeyW"], other: ["ctrl+shift+KeyW"] },
  { action: "nextTab", get label() { return t("lib.shortcuts.nextTab"); }, mac: ["ctrl+Tab", "meta+shift+BracketRight"], other: ["ctrl+Tab", "ctrl+PageDown"] },
  { action: "prevTab", get label() { return t("lib.shortcuts.prevTab"); }, mac: ["ctrl+shift+Tab", "meta+shift+BracketLeft"], other: ["ctrl+shift+Tab", "ctrl+PageUp"] },
  { action: "splitRight", get label() { return t("lib.shortcuts.splitRight"); }, mac: ["meta+KeyD"], other: ["ctrl+shift+KeyD"] },
  { action: "splitDown", get label() { return t("lib.shortcuts.splitDown"); }, mac: ["meta+shift+KeyD"], other: ["ctrl+shift+KeyE"] },
  { action: "nextPane", get label() { return t("lib.shortcuts.nextPane"); }, mac: ["meta+BracketRight"], other: ["ctrl+shift+KeyO"] },
  { action: "broadcast", get label() { return t("lib.shortcuts.broadcast"); }, mac: ["meta+shift+KeyB"], other: ["ctrl+shift+KeyB"] },
  { action: "find", get label() { return t("lib.shortcuts.find"); }, mac: ["meta+KeyF"], other: ["ctrl+shift+KeyF"] },
  { action: "zoomIn", get label() { return t("lib.shortcuts.zoomIn"); }, mac: ["meta+Equal", "meta+shift+Equal"], other: ["ctrl+shift+Equal"] },
  { action: "zoomOut", get label() { return t("lib.shortcuts.zoomOut"); }, mac: ["meta+Minus"], other: ["ctrl+shift+Minus"] },
  { action: "zoomReset", get label() { return t("lib.shortcuts.zoomReset"); }, mac: ["meta+Digit0"], other: ["ctrl+shift+Digit0"] },
  { action: "view:hosts", get label() { return t("lib.shortcuts.view_hosts"); }, mac: ["meta+Digit1"], other: ["ctrl+shift+Digit1"] },
  { action: "view:terminal", get label() { return t("lib.shortcuts.view_terminal"); }, mac: ["meta+Digit2"], other: ["ctrl+shift+Digit2"] },
  { action: "view:sftp", get label() { return t("lib.shortcuts.view_sftp"); }, mac: ["meta+Digit3"], other: ["ctrl+shift+Digit3"] },
  { action: "view:keychain", get label() { return t("lib.shortcuts.view_keychain"); }, mac: ["meta+Digit4"], other: ["ctrl+shift+Digit4"] },
  { action: "view:snippets", get label() { return t("lib.shortcuts.view_snippets"); }, mac: ["meta+Digit5"], other: ["ctrl+shift+Digit5"] },
  { action: "view:forwards", get label() { return t("lib.shortcuts.view_forwards"); }, mac: ["meta+Digit6"], other: ["ctrl+shift+Digit6"] },
  { action: "view:settings", get label() { return t("lib.shortcuts.view_settings"); }, mac: ["meta+Comma"], other: ["ctrl+shift+Comma"] },
];

export interface KeyLike {
  code: string;
  metaKey: boolean;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
}

/** Android: sin `~/.ssh`, sin puertos serie ni gestor de ficheros al que mandar una ruta. */
export const isAndroid = (): boolean => typeof navigator !== "undefined" && /Android/.test(navigator.userAgent);
export const isWindows = (): boolean => typeof navigator !== "undefined" && /Windows/.test(navigator.userAgent);
export const isMac = (): boolean => typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);

function matches(combo: string, e: KeyLike): boolean {
  const parts = combo.split("+");
  const code = parts.pop();
  const mods = new Set(parts);
  return (
    e.code === code &&
    e.metaKey === mods.has("meta") &&
    e.ctrlKey === mods.has("ctrl") &&
    e.shiftKey === mods.has("shift") &&
    e.altKey === mods.has("alt")
  );
}

export function matchShortcut(e: KeyLike, mac: boolean): ShortcutAction | null {
  for (const d of SHORTCUTS) if ((mac ? d.mac : d.other).some((c) => matches(c, e))) return d.action;
  return null;
}

const CODE_LABEL: Record<string, string> = {
  BracketRight: "]", BracketLeft: "[", Equal: "+", Minus: "-", Comma: ",", Tab: "Tab", };

/** "meta+shift+KeyD" -> "⌘⇧D" (mac) o "Ctrl+Shift+D". */
export function formatCombo(combo: string, mac: boolean): string {
  const parts = combo.split("+");
  const code = parts.pop() ?? "";
  const key = CODE_LABEL[code] ?? (code === "PageDown" ? t("lib.shortcuts.pageDown") : code === "PageUp" ? t("lib.shortcuts.pageUp") : code).replace(/^(Key|Digit)/, "");
  const mod = (m: string) => (mac ? { meta: "⌘", ctrl: "⌃", shift: "⇧", alt: "⌥" }[m] : { meta: "Win", ctrl: "Ctrl", shift: "Shift", alt: "Alt" }[m]);
  const mods = parts.map(mod);
  return mac ? mods.join("") + key : [...mods, key].join("+");
}

export const shortcutLabel = (d: Def, mac: boolean): string => formatCombo((mac ? d.mac : d.other)[0], mac);
