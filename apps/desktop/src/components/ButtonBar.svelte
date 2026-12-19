<script lang="ts">
  import { app, leaves, paneWriters, tabById } from "../lib/state.svelte";
  import { buttonBytes, buttonTargets, pickBar, sessionBar } from "../lib/buttonbar-logic";
  import type { ButtonRef } from "../lib/types";
  import { t } from "../lib/i18n.svelte";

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
