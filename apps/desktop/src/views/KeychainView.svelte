<script lang="ts">
  import { onMount } from "svelte";
  import { keyGenerate, keyImport, keyInstall, keysList } from "../lib/api";
  import { t } from "../lib/i18n.svelte";
  import { errorMessage } from "../lib/errors";
  import { sessions } from "../lib/sessions.svelte";
  import type { ConnId, KeyInfo } from "../lib/types";
  import Icon from "../components/Icon.svelte";
  import OtpList from "../components/OtpList.svelte";

  let keys = $state<KeyInfo[]>([]);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);

  let name = $state("");
  let comment = $state("");
  let passphrase = $state("");
  let confirm = $state("");
  let generating = $state(false);

  let installConn = $state<ConnId | null>(null);
  let installKey = $state<string | null>(null);

  const genError = $derived(
    name.trim() === ""
      ? ""
      : /[\\/]/.test(name) || name.startsWith(".")
        ? t("keychain.badName")
        : passphrase !== confirm
          ? t("keychain.passMismatch")
          : "",
  );

  async function refresh() {
    loading = true;
    error = null;
    try {
      keys = await keysList();
    } catch (e) {
      error = errorMessage(e);
    } finally {
      loading = false;
    }
  }

  async function generate() {
    if (!name.trim() || genError) return;
    generating = true;
    error = null;
    notice = null;
    try {
      const info = await keyGenerate(name.trim(), comment.trim(), passphrase === "" ? null : passphrase);
      notice = t("keychain.generated", { fingerprint: info.fingerprint });
      name = "";
      comment = "";
      passphrase = "";
      confirm = "";
      await refresh();
    } catch (e) {
      error = errorMessage(e);
    } finally {
      generating = false;
    }
  }

  async function importKey() {
    error = null;
    notice = null;
    try {
      const info = await keyImport();
      if (info) {
        notice = t("keychain.imported", { path: info.path });
        await refresh();
      }
    } catch (e) {
      error = errorMessage(e);
    }
  }

  async function install() {
    if (installConn === null || !installKey) return;
    error = null;
    notice = null;
    try {
      const added = await keyInstall(installConn, installKey);
      notice = t(added ? "keychain.added" : "keychain.alreadyThere");
    } catch (e) {
      error = errorMessage(e);
    }
  }

  onMount(() => {
    void refresh();
  });
</script>

<section class="view">
  <header class="view-head">
    <div class="titles">
      <h1>{t("keychain.title")}</h1>
      <span class="sub">{t("keychain.subtitle")}</span>
    </div>
    <div class="actions">
      <button class="icon-btn" onclick={refresh} disabled={loading} title={t("keychain.refresh")} aria-label={t("keychain.refresh")}><Icon name="refresh" /></button>
      <button onclick={importKey}><Icon name="download" />{t("keychain.import")}</button>
    </div>
  </header>

  {#if error}<p class="alert" role="alert"><Icon name="alert" />{error}</p>{/if}
  {#if notice}<p class="alert ok" role="status"><Icon name="check" />{notice}</p>{/if}

  <div class="panel table-wrap">
    <table class="table">
      <thead>
        <tr><th class="ic"></th><th>{t("keychain.colAlgo")}</th><th>{t("keychain.colComment")}</th><th>{t("keychain.colFingerprint")}</th><th>{t("keychain.colState")}</th></tr>
      </thead>
      <tbody>
        {#each keys as k (k.path)}
          <tr class:picked={installKey === k.path} onclick={() => (installKey = k.path)} title={k.path}>
            <td class="ic"><span class="kico"><Icon name="key" size={15} /></span></td>
            <td class="algo">{k.algorithm}</td>
            <td>{k.comment || "—"}</td>
            <td class="mono fp">{k.fingerprint}</td>
            <td>{#if k.encrypted}<span class="badge accent"><Icon name="lock" size={11} />{t("keychain.encrypted")}</span>{:else}<span class="badge">{t("keychain.unencrypted")}</span>{/if}</td>
          </tr>
        {:else}
          <tr class="none"><td colspan="5" class="center">{loading ? t("keychain.loading") : t("keychain.empty")}</td></tr>
        {/each}
      </tbody>
    </table>
  </div>

  <div class="grid">
    <form class="panel card" onsubmit={(e) => { e.preventDefault(); void generate(); }}>
      <h2>{t("keychain.genTitle")}</h2>
      <div class="two">
        <label class="field">{t("keychain.name")} <input bind:value={name} placeholder="id_work" autocomplete="off" /></label>
        <label class="field">{t("keychain.comment")} <input bind:value={comment} placeholder={t("keychain.commentPlaceholder")} /></label>
        <label class="field">{t("keychain.passphrase")} <input type="password" bind:value={passphrase} autocomplete="new-password" /></label>
        <label class="field">{t("keychain.repeat")} <input type="password" bind:value={confirm} autocomplete="new-password" /></label>
      </div>
      {#if genError}<p class="alert">{genError}</p>{/if}
      <div class="foot"><button type="submit" class="primary" disabled={!name.trim() || !!genError || generating}><Icon name="plus" />{t(generating ? "keychain.generating" : "keychain.generate")}</button></div>
    </form>

    <div class="panel card">
      <h2>{t("keychain.installTitle")}</h2>
      <p class="sub">{@html t("keychain.installHint")}</p>
      <label class="field">{t("keychain.connection")}
        <select bind:value={installConn}>
          <option value={null}>{t(sessions.conns.length ? "keychain.pickConn" : "keychain.noConns")}</option>
          {#each sessions.conns as c (c.id)}
            <option value={c.id}>{c.host}</option>
          {/each}
        </select>
      </label>
      <div class="field">{t("keychain.key")}
        <span class="picked-key" class:none={!installKey}>{installKey ?? t("keychain.selectKey")}</span>
      </div>
      <div class="foot"><button class="primary" onclick={install} disabled={installConn === null || !installKey}><Icon name="send" />{t("keychain.install")}</button></div>
    </div>
  </div>
  <OtpList />
</section>

<style>
  .table-wrap { overflow: auto; flex: none; }
  .ic { width: 20px; padding-right: 0; }
  .kico { display: flex; color: var(--fg-faint); }
  tbody tr { cursor: pointer; }
  tbody tr.picked, tbody tr.picked:hover { background: var(--accent-soft); }
  tbody tr.picked .kico { color: var(--accent); }
  tbody tr.none { cursor: default; }
  tbody tr.none:hover { background: none; }
  .algo { font-weight: 500; white-space: nowrap; }
  .fp { color: var(--fg-dim); word-break: break-all; }
  .center { text-align: center; color: var(--fg-faint); height: 64px; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 16px; align-items: start; }
  .card { padding: 16px; display: flex; flex-direction: column; gap: 12px; }
  .card h2 { font-size: 13.5px; }
  .sub { margin: -6px 0 0; color: var(--fg-dim); font-size: 12.5px; }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  .picked-key { font-family: var(--font-mono); font-size: 12px; color: var(--fg); padding: 7px 9px; border-radius: var(--r-sm); background: var(--bg-input); border: 1px dashed var(--border-strong); word-break: break-all; font-weight: 400; }
  .picked-key.none { color: var(--fg-faint); font-family: var(--font-ui); }
  .foot { display: flex; justify-content: flex-end; }
  @media (max-width: 860px) { .grid, .two { grid-template-columns: 1fr; } }
</style>
