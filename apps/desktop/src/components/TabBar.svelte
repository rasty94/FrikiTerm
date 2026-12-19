<script lang="ts">
  import { tick } from "svelte";
  import { app, closeOtherTabs, closePane, duplicateTab, moveTab, renameTab, requestCloseTab, splitPane, tabById, toggleBroadcast } from "../lib/state.svelte";
  import { leavesOf } from "../lib/layout";
  import Icon from "./Icon.svelte";
  import ContextMenu from "./ContextMenu.svelte";
  import NewTabMenu from "./NewTabMenu.svelte";
  import { t } from "../lib/i18n.svelte";

  let adding = $state<{ left: number; top: number } | null>(null);
  let plus = $state<HTMLButtonElement>();
  function openMenu() {
    const r = plus?.getBoundingClientRect();
    adding = { left: Math.max(8, Math.min((r?.left ?? 8), innerWidth - 338)), top: (r?.bottom ?? 40) + 4 };
  }
  let seenQuick = app.quick;
  $effect(() => {
    if (app.quick !== seenQuick) {
      seenQuick = app.quick;
      app.view = "terminal";
      tick().then(openMenu);
    }
  });
  const active = $derived(tabById(app.activeTab));
  const stateOf = (tb: (typeof app.tabs)[number]) =>
    (leavesOf(tb.root).find((l) => l.id === tb.activeLeaf) ?? leavesOf(tb.root)[0])?.status.state ?? "closed";

  // Renombrar (doble clic), reordenar (arrastrar) y menú contextual de pestaña.
  let renaming = $state<number | null>(null);
  let draft = $state("");
  let dragFrom = $state<number | null>(null);
  let over = $state<number | null>(null);
  let ctx = $state<{ x: number; y: number; id: number } | null>(null);
  function startRename(id: number) {
    renaming = id;
    draft = tabById(id)?.title ?? "";
    tick().then(() => document.querySelector<HTMLInputElement>(".rename")?.select());
  }
  function endRename(save: boolean) {
    if (renaming !== null && save) renameTab(renaming, draft);
    renaming = null;
  }
  function onDrop(i: number) {
    if (dragFrom !== null) moveTab(dragFrom, i);
    dragFrom = over = null;
  }

  // `id` es un valor, no estado: el menú cierra (ctx = null) antes de ejecutar la acción.
  function ctxItems(id: number) {
    const bc = tabById(id)?.broadcast;
    return [
      { label: t("cmpTabBar.rename"), run: () => startRename(id) },
      { label: t("cmpTabBar.duplicate"), run: () => duplicateTab(id) },
      { label: bc ? t("cmpTabBar.broadcastOff") : t("cmpTabBar.broadcastOn"), run: () => toggleBroadcast(id) },
      { label: t("cmpTabBar.close"), run: () => void requestCloseTab(id), danger: true },
      ...(app.tabs.length > 1 ? [{ label: t("cmpTabBar.closeOthers"), run: () => void closeOtherTabs(id), danger: true }] : []),
    ];
  }
</script>

<div class="bar">
  <div class="tabs" role="tablist">
    {#each app.tabs as tb, i (tb.id)}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="tab" class:on={tb.id === app.activeTab} class:over={over === i && dragFrom !== i} class:dragging={dragFrom === i}
        draggable={renaming !== tb.id}
        ondragstart={(e) => { dragFrom = i; e.dataTransfer?.setData("text/plain", tb.title); }}
        ondragover={(e) => { if (dragFrom !== null) { e.preventDefault(); over = i; } }}
        ondrop={(e) => { e.preventDefault(); onDrop(i); }}
        ondragend={() => (dragFrom = over = null)}
        oncontextmenu={(e) => { e.preventDefault(); ctx = { x: e.clientX, y: e.clientY, id: tb.id }; }}
      >
        <span class="dot {stateOf(tb)}" aria-hidden="true"></span>
        {#if renaming === tb.id}
          <input class="rename" bind:value={draft} maxlength="60" aria-label={t("cmpTabBar.tabName")}
            onkeydown={(e) => { if (e.key === "Enter") endRename(true); else if (e.key === "Escape") endRename(false); }} onblur={() => endRename(true)} />
        {:else}
          <button role="tab" class="label" aria-selected={tb.id === app.activeTab} onclick={() => (app.activeTab = tb.id)} ondblclick={() => startRename(tb.id)} title={t("cmpTabBar.renameHint", { title: tb.title })}>{tb.title}</button>
        {/if}
        {#if tb.broadcast}<span class="bc" title={t("cmpTabBar.broadcastActive")} role="img" aria-label={t("cmpTabBar.broadcastActive")}><Icon name="broadcast" size={13} /></span>{/if}
        <button class="icon-btn close" aria-label={t("cmpTabBar.closeNamed", { title: tb.title })} title={t("cmpTabBar.closeTab")} onclick={() => requestCloseTab(tb.id)}><Icon name="x" size={13} /></button>
      </div>
    {/each}
    <button class="icon-btn plus" data-newtab-btn bind:this={plus} aria-label={t("cmpNewTabMenu.newTab")} title={t("cmpNewTabMenu.newTab")} aria-expanded={adding !== null} aria-haspopup="dialog" onclick={() => (adding ? (adding = null) : openMenu())}><Icon name="plus" /></button>
  </div>
  {#if active}
    <div class="splits">
      <button class="icon-btn bcbtn" class:on={active.broadcast} aria-pressed={active.broadcast} onclick={() => toggleBroadcast(active.id)} title={t("cmpTabBar.broadcastAll")} aria-label={t("cmpTabBar.broadcast")}><Icon name="broadcast" /></button>
      <button class="icon-btn" onclick={() => splitPane(active.id, active.activeLeaf, "row")} title={t("cmpTabBar.splitRight")} aria-label={t("cmpTabBar.splitRight")}><Icon name="splitRight" /></button>
      <button class="icon-btn" onclick={() => splitPane(active.id, active.activeLeaf, "col")} title={t("cmpTabBar.splitDown")} aria-label={t("cmpTabBar.splitDown")}><Icon name="splitDown" /></button>
      <button class="icon-btn danger-hover" onclick={() => closePane(active.id, active.activeLeaf)} title={t("cmpTabBar.closePane")} aria-label={t("cmpTabBar.closePane")}><Icon name="x" /></button>
    </div>
  {/if}
</div>

{#if adding}<NewTabMenu left={adding.left} top={adding.top} onclose={() => (adding = null)} />{/if}
{#if ctx}
  <ContextMenu x={ctx.x} y={ctx.y} onclose={() => (ctx = null)} items={ctxItems(ctx.id)} />
{/if}

<style>
  .bar { display: flex; align-items: stretch; gap: 8px; height: 40px; padding: 0 8px 0 0; border-bottom: 1px solid var(--border); background: var(--bg-sunken); flex: none; }
  .tabs { display: flex; align-items: stretch; flex: 1; min-width: 0; overflow-x: auto; scrollbar-width: none; }
  .tab {
    position: relative; display: flex; align-items: center; gap: 8px; min-width: 120px; max-width: 220px; padding: 0 6px 0 14px;
    border-right: 1px solid var(--border); color: var(--fg-dim);
    transition: background-color 120ms var(--ease-out), color 120ms var(--ease-out);
  }
  .tab:hover { background: var(--bg-hover); color: var(--fg); }
  .tab.on { background: var(--term-bg); color: var(--fg); margin-bottom: -1px; }
  .tab.on::before { content: ""; position: absolute; left: 0; right: 0; top: 0; height: 2px; background: var(--accent); }
  .tab .label { flex: 1; min-width: 0; height: 100%; justify-content: flex-start; padding: 0; border: 0; background: none; color: inherit; font-weight: 500; overflow: hidden; text-overflow: ellipsis; }
  .tab .label:focus-visible { outline-offset: -2px; }
  .tab .close { width: 22px; height: 22px; opacity: 0; }
  .tab:hover .close, .tab.on .close, .tab .close:focus-visible { opacity: 1; }
  .plus { align-self: center; margin-left: 6px; }
  .tab.dragging { opacity: 0.45; }
  .tab.over { box-shadow: inset 2px 0 0 var(--accent); }
  .rename { flex: 1; min-width: 0; height: 24px; padding: 0 6px; font-weight: 500; }
  .bc { display: flex; color: var(--accent); }
  .bcbtn.on { color: var(--accent-fg); background: var(--accent); }
  .splits { display: flex; align-items: center; gap: 2px; padding-left: 8px; border-left: 1px solid var(--border); margin: 8px 0; }
  /* Móvil: sin paneles divididos (no caben); la pestaña se cierra con su ×. */
  @media (max-width: 640px) { .splits { display: none; } }
</style>
