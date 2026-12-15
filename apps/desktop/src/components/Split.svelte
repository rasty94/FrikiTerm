<script lang="ts">
  import TerminalPane from "./TerminalPane.svelte";
  import RdpPane from "./RdpPane.svelte";
  import { app } from "../lib/state.svelte";
  import { gridLayout, leavesOf } from "../lib/layout";
  import type { Leaf, Tab } from "../lib/state.svelte";

  let { tab }: { tab: Tab } = $props();

  // Hojas planas en un único CSS grid: dividir no re-monta los terminales.
  const layout = $derived(gridLayout(tab.root));
  const leaves = $derived(leavesOf(tab.root));
  /** Un host guardado de tipo RDP se muestra con su vista gráfica en lugar del terminal. */
  const isRdp = (leaf: Leaf) => leaf.target.kind === "quick" ? leaf.target.spec.protocol === "rdp" : leaf.target.kind === "saved" && app.hosts.find((h) => h.name === (leaf.target as { name: string }).name)?.protocol === "rdp";
</script>

<div class="stage" class:multi={leaves.length > 1} style="grid-template-columns:{layout.columns};grid-template-rows:{layout.rows}">
  {#each leaves as leaf (leaf.id)}
    <div class="cell" style="grid-column:{layout.slots[leaf.id].column};grid-row:{layout.slots[leaf.id].row}">
      {#if isRdp(leaf)}<RdpPane {leaf} tabId={tab.id} />{:else}<TerminalPane {leaf} tabId={tab.id} />{/if}
    </div>
  {/each}
</div>

<style>
  .stage { flex: 1; min-width: 0; min-height: 0; display: grid; gap: 1px; background: var(--border); }
  .cell { display: flex; min-width: 0; min-height: 0; }
</style>
