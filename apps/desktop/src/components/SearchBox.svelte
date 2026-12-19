<script lang="ts">
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n.svelte";

  let { value = $bindable(""), input = $bindable(), placeholder }: { value?: string; input?: HTMLInputElement; placeholder?: string } = $props();
</script>

<label class="search">
  <span class="ico"><Icon name="search" size={15} /></span>
  <input type="search" bind:value bind:this={input} placeholder={placeholder ?? t("cmpSearchBox.placeholder")} aria-label={t("cmpSearchBox.label")} />
</label>

<style>
  .search { position: relative; flex: 1; min-width: 180px; max-width: 420px; display: flex; }
  .ico { position: absolute; left: 9px; top: 50%; transform: translateY(-50%); display: flex; color: var(--fg-faint); pointer-events: none; }
  input { width: 100%; padding-left: 31px; }
</style>
