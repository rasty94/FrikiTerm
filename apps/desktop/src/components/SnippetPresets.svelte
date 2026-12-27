<script lang="ts">
  import { untrack } from "svelte";
  import { t } from "../lib/i18n.svelte";
  import { missingPresets } from "../lib/snippet-presets";
  import type { Snippet } from "../lib/types";

  let { have, onadd, onclose }: { have: readonly Snippet[]; onadd: (s: Snippet[]) => void; onclose: () => void } = $props();

  const list = untrack(() => missingPresets(have));
  let picked = $state<string[]>([]);
  let first = $state<HTMLButtonElement>();
  $effect(() => first?.focus());
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="scrim" onkeydown={(e) => e.key === "Escape" && onclose()}>
  <div class="modal" role="dialog" aria-modal="true" aria-labelledby="sp-title">
    <h2 id="sp-title">{t("snippets.presetsTitle")}</h2>
    <p class="hint">{t(list.length ? "snippets.presetsHint" : "snippets.presetsAll")}</p>
    <div class="list">
      {#each list as s (s.name)}
        <label><input type="checkbox" value={s.name} bind:group={picked} /><span>{s.name}<code>{s.command}</code></span></label>
      {/each}
    </div>
    <div class="actions">
      <button bind:this={first} onclick={onclose}>{t("common.cancel")}</button>
      <button class="primary" disabled={!picked.length} onclick={() => onadd(list.filter((s) => picked.includes(s.name)))}>{t("snippets.presetsAdd", { n: picked.length })}</button>
    </div>
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: var(--z-modal); }
  .modal { width: min(560px, calc(100vw - 32px)); max-height: calc(100vh - 48px); box-sizing: border-box; background: var(--bg-raised); color: var(--fg); border: 1px solid var(--border-strong); border-radius: 12px; padding: 20px; display: flex; flex-direction: column; gap: 14px; box-shadow: var(--shadow-3); }
  h2 { margin: 0; font-size: 14px; }
  .hint { margin: 0; color: var(--fg-dim); font-size: 12.5px; }
  .list { overflow: auto; display: grid; gap: 2px; min-height: 0; }
  label { display: flex; align-items: flex-start; gap: 10px; padding: 6px 4px; font-size: 13px; border-radius: var(--r-sm); }
  label:hover { background: var(--bg-hover); }
  label span { display: grid; gap: 2px; min-width: 0; }
  code { font-family: var(--font-mono); font-size: 11.5px; color: var(--fg-dim); overflow-wrap: anywhere; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; }
</style>
