<script lang="ts">
  import { app, askConfirm, leaves, paneWriters, saveButtonBars, tabById, toast } from "../lib/state.svelte";
  import { buttonBytes, buttonTargets, pickBar, sessionBar } from "../lib/buttonbar-logic";
  import type { ButtonBar, ButtonRef } from "../lib/types";
  import { t } from "../lib/i18n.svelte";
  import { errorMessage } from "../lib/errors";
  import ButtonBarEditor from "./ButtonBarEditor.svelte";
  import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
  import Icon from "./Icon.svelte";

  // Última barra elegida: preferencia de interfaz, como el tema (localStorage).
  const LAST_KEY = "friki.buttonBar";
  let picked = $state<string | null>(readLast());
  // Elección manual por pestaña: manda sobre la barra por defecto del host mientras la pestaña viva.
  let chosen = $state<Record<number, string>>({});

  const tab = $derived(tabById(app.activeTab));
  const activeTarget = $derived(tab ? leaves(tab.root).find((l) => l.id === tab.activeLeaf)?.target : undefined);
  const hostBar = $derived(activeTarget ? sessionBar(activeTarget, app.hosts) : null);
  const bar = $derived(pickBar(app.buttonBars, tab ? chosen[tab.id] : null, hostBar, picked));
  // Mismos destinos que la entrada de teclado: el panel activo, y con «Enviar a todos» los demás.
  const targets = $derived(tab ? buttonTargets(leaves(tab.root), tab.activeLeaf, tab.broadcast) : []);

  function readLast(): string | null {
    try {
      return localStorage.getItem(LAST_KEY);
    } catch {
      return null;
    }
  }

  function choose(name: string) {
    picked = name;
    if (tab) chosen[tab.id] = name;
    try {
      localStorage.setItem(LAST_KEY, name);
    } catch {
      /* sin almacenamiento: solo se pierde la preferencia */
    }
  }

  function send(b: ButtonRef) {
    const bytes = buttonBytes(b, app.snippets);
    if (!bytes) return;
    for (const id of targets) paneWriters.get(id)?.(bytes);
  }

  let menu = $state<{ x: number; y: number; bar: string; button: number } | null>(null);

  function openMenu(e: MouseEvent, button: number) {
    e.preventDefault();
    if (bar) menu = { x: e.clientX, y: e.clientY, bar: bar.name, button };
  }

  // Función y no `items` en línea: el menú se cierra (menu = null) antes de ejecutar la acción.
  function menuItems(bar: string, button: number): MenuItem[] {
    return [
      { label: t("cmpButtonBar.editOne"), icon: "pencil", run: () => (app.barEditor = { bar, button }) },
      { label: t("cmpButtonBar.add"), icon: "plus", run: () => (app.barEditor = { bar, add: true }) },
      { label: t("cmpButtonBar.remove"), icon: "trash", danger: true, run: () => void removeButton(bar, button) },
    ];
  }

  async function removeButton(name: string, i: number) {
    const label = app.buttonBars.find((b) => b.name === name)?.buttons[i]?.label ?? "";
    if (!(await askConfirm(t("cmpButtonBar.confirmRemove", { label }), t("cmpButtonBar.remove")))) return;
    const bars = $state.snapshot(app.buttonBars) as ButtonBar[];
    bars.find((b) => b.name === name)?.buttons.splice(i, 1);
    try {
      await saveButtonBars(bars);
    } catch (e) {
      toast(errorMessage(e));
    }
  }

  function closeEditor(saved?: string) {
    app.barEditor = null;
    if (saved) choose(saved);
  }

  function modal(el: HTMLDialogElement) {
    el.showModal();
  }

  function tip(b: ButtonRef, ok: boolean): string {
    if (!ok) return b.snippet ? t("cmpButtonBar.snippetGone", { name: b.snippet }) : t("cmpButtonBar.invalidText");
    if (targets.length === 0) return t("cmpButtonBar.noPane");
    return t(b.newline ? "cmpButtonBar.sendEnter" : "cmpButtonBar.send", { what: b.snippet || b.text || "" });
  }
</script>

{#if bar}
  <div class="buttonbar" role="toolbar" aria-label={t("cmpButtonBar.label")}>
    <select class="bar-select" aria-label={t("cmpButtonBar.label")} value={bar.name} onchange={(e) => choose(e.currentTarget.value)}>
      {#each app.buttonBars as b (b.name)}
        <option value={b.name}>{b.name}</option>
      {/each}
    </select>
    {#if bar.buttons.length === 0}
      <span class="dim">{t("cmpButtonBar.empty")}</span>
    {:else}
      {#each bar.buttons as b, i (i)}
        {@const ok = buttonBytes(b, app.snippets) !== null}
        <button type="button" class="bb" disabled={!ok || targets.length === 0} title={tip(b, ok)} onclick={() => send(b)} oncontextmenu={(e) => openMenu(e, i)}>{b.label}</button>
      {/each}
    {/if}
    <button type="button" class="icon-btn" title={t("cmpButtonBar.add")} aria-label={t("cmpButtonBar.add")} onclick={() => (app.barEditor = { bar: bar.name, add: true })}><Icon name="plus" size={15} /></button>
    <button type="button" class="icon-btn" title={t("cmpButtonBar.edit")} aria-label={t("cmpButtonBar.edit")} onclick={() => (app.barEditor = { bar: bar.name })}><Icon name="pencil" size={14} /></button>
  </div>
{/if}

{#if menu}
  <ContextMenu x={menu.x} y={menu.y} onclose={() => (menu = null)} items={menuItems(menu.bar, menu.button)} />
{/if}

{#if app.barEditor}
  <!-- Escape: el nativo llega por `cancel`; el del botón atrás de Android, como tecla. -->
  <dialog
    use:modal
    aria-modal="true"
    aria-label={t("cmpButtonBar.edit")}
    oncancel={(e) => { e.preventDefault(); closeEditor(); }}
    onkeydown={(e) => { if (e.key === "Escape") { e.preventDefault(); closeEditor(); } }}
  >
    <ButtonBarEditor {...app.barEditor} onclose={closeEditor} />
  </dialog>
{/if}

<style>
  .buttonbar { display: flex; align-items: center; gap: 6px; flex: none; min-width: 0; padding: 6px 10px; overflow-x: auto; border-top: 1px solid var(--border); background: var(--bg-elev); }
  .bar-select { flex: none; width: auto; max-width: 180px; height: 26px; font-size: 12.5px; }
  .bb { flex: none; height: 26px; padding: 0 10px; font-size: 12.5px; font-family: var(--font-mono); }
  .buttonbar .icon-btn { flex: none; width: 26px; height: 26px; }
  dialog { width: min(860px, calc(100vw - 32px)); max-height: calc(100dvh - 48px); padding: 0; overflow: auto; border: 1px solid var(--border-strong); border-radius: 12px; background: var(--bg-raised); color: var(--fg); }
  dialog::backdrop { background: var(--scrim); }
  dialog > :global(.panel) { border: 0; }
  .dim { color: var(--fg-faint); font-size: 12.5px; }
</style>
