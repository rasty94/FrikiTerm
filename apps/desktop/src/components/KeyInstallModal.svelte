<script lang="ts">
  import { onMount } from "svelte";
  import { connClose, connOpen, keyInstall, keysList } from "../lib/api";
  import { errorMessage } from "../lib/errors";
  import { t } from "../lib/i18n.svelte";
  import { toast } from "../lib/state.svelte";
  import type { KeyInfo } from "../lib/types";

  let { host, onclose }: { host: string; onclose: () => void } = $props();

  let keys = $state<KeyInfo[] | null>(null);
  let key = $state("");
  let busy = $state(false);
  let error = $state("");
  let select = $state<HTMLSelectElement>();

  onMount(async () => {
    try {
      keys = await keysList();
      key = keys[0]?.path ?? "";
    } catch (e) {
      keys = [];
      error = errorMessage(e);
    }
  });
  $effect(() => select?.focus());

  async function install() {
    busy = true;
    error = "";
    try {
      const conn = await connOpen(host, true);
      try {
        toast(t((await keyInstall(conn, key)) ? "keychain.added" : "keychain.alreadyThere"), "info");
      } finally {
        await connClose(conn).catch(() => {});
      }
      onclose();
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="scrim" onkeydown={(e) => e.key === "Escape" && !busy && onclose()}>
  <div class="modal" role="dialog" aria-modal="true" aria-labelledby="ki-title">
  <form onsubmit={(e) => { e.preventDefault(); void install(); }}>
    <h2 id="ki-title">{t("hosts.installKeyTitle", { name: host })}</h2>
    {#if keys?.length}
      <label class="field">{t("keychain.key")}
        <select bind:this={select} bind:value={key} disabled={busy}>
          {#each keys as k (k.path)}<option value={k.path}>{k.comment || k.path} · {k.algorithm}</option>{/each}
        </select>
      </label>
      <p class="hint">{t("hosts.installKeyHint")}</p>
    {:else if keys}
      <p class="hint">{t("keychain.empty")}</p>
    {/if}
    {#if error}<p class="alert" role="alert">{error}</p>{/if}
    <div class="actions">
      <button type="button" onclick={onclose} disabled={busy}>{t("common.cancel")}</button>
      <button class="primary" disabled={busy || !key}>{t(busy ? "hosts.installing" : "keychain.install")}</button>
    </div>
  </form>
  </div>
</div>

<style>
  /* Por debajo de los modales de contraseña y clave del servidor, que salen al conectar. */
  .scrim { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: calc(var(--z-modal) - 1); }
  .modal { width: min(440px, calc(100vw - 32px)); box-sizing: border-box; background: var(--bg-raised); color: var(--fg); border: 1px solid var(--border-strong); border-radius: 12px; padding: 20px; box-shadow: var(--shadow-3); }
  form { display: grid; gap: 14px; }
  h2 { margin: 0; font-size: 14px; }
  .hint { margin: 0; color: var(--fg-dim); font-size: 12.5px; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; }
</style>
