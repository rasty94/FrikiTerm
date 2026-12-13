<script lang="ts">
  import { app, leaves, paneWriters, tabById } from "../lib/state.svelte";
  import { buttonBytes, buttonTargets, pickBar } from "../lib/buttonbar-logic";
  import type { ButtonRef } from "../lib/types";

  // Última barra elegida: preferencia de interfaz, como el tema (localStorage).
  const LAST_KEY = "friki.buttonBar";
  let picked = $state<string | null>(readLast());

  const bar = $derived(pickBar(app.buttonBars, picked));
  const tab = $derived(tabById(app.activeTab));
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

  function tip(b: ButtonRef, ok: boolean): string {
    if (!ok) return `El snippet «${b.snippet}» ya no existe`;
    if (targets.length === 0) return "No hay un panel de terminal abierto";
    return `Enviar «${b.snippet}»${b.newline ? " y pulsar Enter" : ""}`;
  }
</script>

{#if bar}
  <div class="buttonbar" role="toolbar" aria-label="Barra de botones">
    <select class="bar-select" aria-label="Barra de botones" value={bar.name} onchange={(e) => choose(e.currentTarget.value)}>
      {#each app.buttonBars as b (b.name)}
        <option value={b.name}>{b.name}</option>
      {/each}
    </select>
    {#if bar.buttons.length === 0}
      <span class="dim">Esta barra no tiene botones. Añádelos en Snippets.</span>
    {:else}
      {#each bar.buttons as b, i (i)}
        {@const ok = buttonBytes(b, app.snippets) !== null}
        <button type="button" class="bb" disabled={!ok || targets.length === 0} title={tip(b, ok)} onclick={() => send(b)}>{b.label}</button>
      {/each}
    {/if}
  </div>
{/if}

<style>
  .buttonbar { display: flex; align-items: center; gap: 6px; flex: none; min-width: 0; padding: 6px 10px; overflow-x: auto; border-top: 1px solid var(--border); background: var(--bg-elev); }
  .bar-select { flex: none; width: auto; max-width: 180px; height: 26px; font-size: 12.5px; }
  .bb { flex: none; height: 26px; padding: 0 10px; font-size: 12.5px; font-family: var(--font-mono); }
  .dim { color: var(--fg-faint); font-size: 12.5px; }
</style>
