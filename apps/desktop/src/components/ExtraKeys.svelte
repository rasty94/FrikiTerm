<script lang="ts">
  import { app, leaves, paneInputs, tabById } from "../lib/state.svelte";
  import { t } from "../lib/i18n.svelte";
  import { EXTRA_KEYS, EXTRA_SYMBOLS, keySeq, type ExtraKey } from "../lib/extrakeys";

  // Van al panel activo como si fueran del teclado: la difusión y el Ctrl fijado los aplica TerminalPane.
  const tab = $derived(tabById(app.activeTab));
  const leafId = $derived(tab && leaves(tab.root).some((l) => l.id === tab.activeLeaf) ? tab.activeLeaf : null);
  const pane = () => (leafId === null ? undefined : paneInputs.get(leafId));

  function key(k: ExtraKey) {
    const p = pane();
    p?.input(keySeq(k, p.appCursor()));
  }

  // Sin esto el botón se lleva el foco y el teclado en pantalla se cierra.
  const keepFocus = (e: PointerEvent) => e.preventDefault();
</script>

{#if leafId !== null}
  <div class="extrakeys" role="toolbar" aria-label={t("cmpExtraKeys.label")}>
    <button type="button" class="k" class:on={app.ctrlLatch} aria-pressed={app.ctrlLatch} title={t("cmpExtraKeys.ctrlTitle")} onpointerdown={keepFocus} onclick={() => (app.ctrlLatch = !app.ctrlLatch)}>Ctrl</button>
    {#each EXTRA_KEYS as k (k.key)}
      <button type="button" class="k" aria-label={k.name} title={k.name} onpointerdown={keepFocus} onclick={() => key(k.key)}>{k.label}</button>
    {/each}
    {#each EXTRA_SYMBOLS as s (s)}
      <button type="button" class="k" aria-label={t("cmpExtraKeys.type", { s })} onpointerdown={keepFocus} onclick={() => pane()?.input(s)}>{s}</button>
    {/each}
  </div>
{/if}

<style>
  .extrakeys { display: flex; gap: 4px; flex: none; padding: 4px 6px; overflow-x: auto; border-top: 1px solid var(--border); background: var(--bg-sunken); }
  .k { flex: none; min-width: 40px; height: 36px; padding: 0 8px; font-family: var(--font-mono); font-size: 13px; }
  .k.on { background: var(--accent-soft); color: var(--accent); border-color: var(--accent); }
  /* Solo con pantalla táctil o ventana de móvil: en escritorio sobra. */
  @media not ((pointer: coarse) or (max-width: 640px)) {
    .extrakeys { display: none; }
  }
</style>
