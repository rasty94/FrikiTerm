// Botón atrás de Android: qué hacer según lo que haya abierto (pura, para probarla sin WebView).
import type { ViewName } from "./state.svelte";

export type BackAction = "closeDialog" | "goHosts" | "background";

export function backAction(dialogOpen: boolean, view: ViewName): BackAction {
  if (dialogOpen) return "closeDialog";
  return view === "hosts" ? "background" : "goHosts";
}
