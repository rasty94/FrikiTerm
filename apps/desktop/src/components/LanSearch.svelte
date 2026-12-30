<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { lanMac, lanNetworks, lanScan, lanStop } from "../lib/api";
  import { t } from "../lib/i18n.svelte";
  import { byAddress, parsePorts, savedAs } from "../lib/lan";
  import { errMsg } from "../lib/session";
  import { app } from "../lib/state.svelte";
  import type { LanFound, LanNetwork } from "../lib/types";

  let { onpick, onclose }: { onpick: (f: LanFound, mac: string | null) => void; onclose: () => void } = $props();

  // Últimos puertos usados: preferencia de interfaz, como la barra de botones.
  const PORTS_KEY = "friki.lanPorts";
  function savedPorts(): string[] {
    try {
      const v = JSON.parse(localStorage.getItem(PORTS_KEY) ?? "null");
      if (Array.isArray(v) && v.length >= 2 && v.every((x) => typeof x === "string")) return v;
    } catch { /* sin almacenamiento: los de siempre */ }
    return ["22", "3389"];
  }

  // Lo guardado antes de buscar FTP solo trae dos.
  const [ssh0, rdp0, ftp0 = "21"] = savedPorts();
  let sshPorts = $state(ssh0);
  let rdpPorts = $state(rdp0);
  let ftpPorts = $state(ftp0);
  let network = $state("");
  let networks = $state<LanNetwork[]>([]);
  let found = $state<LanFound[]>([]);
  let query = $state("");
  let progress = $state({ done: 0, total: 0 });
  let status = $state<"idle" | "running" | "stopped" | "done">("idle");
  let error = $state("");
  let first = $state<HTMLInputElement>();

  const ssh = $derived(parsePorts(sshPorts));
  const rdp = $derived(parsePorts(rdpPorts));
  const ftp = $derived(parsePorts(ftpPorts));
  const ready = $derived(!!network.trim() && !!ssh && !!rdp && !!ftp && ssh.length + rdp.length + ftp.length > 0);
  const shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return found.filter((f) => `${f.ip} ${f.port} ${f.name ?? ""} ${f.protocol} ${f.software ?? ""}`.toLowerCase().includes(q)).sort(byAddress);
  });

  onMount(() => {
    first?.focus();
    lanNetworks()
      .then((n) => {
        networks = n;
        network ||= n[0]?.network ?? "";
      })
      .catch((e) => (error = errMsg(e)));
  });
  onDestroy(() => {
    if (status === "running") void lanStop();
  });

  async function search(e: SubmitEvent) {
    e.preventDefault();
    if (!ready || status === "running") return;
    try {
      localStorage.setItem(PORTS_KEY, JSON.stringify([sshPorts, rdpPorts, ftpPorts]));
    } catch { /* da igual */ }
    found = [];
    query = "";
    error = "";
    progress = { done: 0, total: 0 };
    status = "running";
    try {
      await lanScan(network, ssh!, rdp!, ftp!, (ev) => {
        if (ev.type === "progress") progress = ev;
        else found.push(ev);
      });
      if (status === "running") status = "done";
    } catch (err) {
      error = errMsg(err);
      status = "idle";
    }
  }

  function stop() {
    status = "stopped";
    void lanStop();
  }

  async function pick(f: LanFound) {
    onpick(f, await lanMac(f.ip).catch(() => null));
  }
</script>

<div class="scrim">
  <div class="modal" role="dialog" aria-modal="true" aria-labelledby="lan-title">
    <h2 id="lan-title">{t("lan.title")}</h2>
    <datalist id="lan-nets">{#each networks as n (n.network)}<option value={n.network}>{n.name}</option>{/each}</datalist>
    <form onsubmit={search} novalidate>
      <label class="net">{t("lan.network")}
        <input bind:this={first} bind:value={network} list="lan-nets" placeholder="192.168.1.0/24" autocomplete="off" spellcheck="false" />
      </label>
      <label>{t("lan.sshPorts")} <input bind:value={sshPorts} placeholder="22, 2222" autocomplete="off" aria-invalid={ssh ? undefined : "true"} /></label>
      <label>{t("lan.rdpPorts")} <input bind:value={rdpPorts} placeholder="3389" autocomplete="off" aria-invalid={rdp ? undefined : "true"} /></label>
      <label>{t("lan.ftpPorts")} <input bind:value={ftpPorts} placeholder="21" autocomplete="off" aria-invalid={ftp ? undefined : "true"} /></label>
      {#if status === "running"}
        <button type="button" onclick={stop}>{t("lan.stop")}</button>
      {:else}
        <button class="primary" disabled={!ready}>{t("lan.search")}</button>
      {/if}
    </form>
    <p class="hint">{t("lan.hint")}</p>
    {#if error}<p class="err" role="alert">{error}</p>{/if}
    {#if status !== "idle"}
      <progress max={progress.total || 1} value={progress.done} aria-label={t("lan.progress")}></progress>
      <p class="hint" role="status">
        {t(status === "running" ? "lan.running" : status === "stopped" ? "lan.stopped" : "lan.done", { n: found.length })}
        {#if status === "done" && !found.length}{t("lan.none")}{/if}
      </p>
    {/if}
    {#if found.length}
      <input type="search" bind:value={query} placeholder={t("lan.filter")} aria-label={t("lan.filter")} />
      <ul>
        {#each shown as f (`${f.ip}:${f.port}:${f.protocol}`)}
          {@const saved = savedAs(f, app.hosts)}
          <li><button type="button" class="hit" onclick={() => pick(f)}>
            <span class="ip">{f.ip}:{f.port}</span>
            <span class="name">{f.name ?? "—"}</span>
            <span class="kind">{f.protocol.toUpperCase()}{f.software ? ` · ${f.software}` : ""}</span>
            {#if saved}<span class="saved">{t("lan.saved", { name: saved })}</span>{/if}
          </button></li>
        {/each}
      </ul>
    {/if}
    <div class="actions"><button type="button" onclick={onclose}>{t("common.cancel")}</button></div>
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: var(--z-modal); }
  .modal { width: min(640px, calc(100vw - 32px)); max-height: calc(100vh - 48px); box-sizing: border-box; background: var(--bg-raised); color: var(--fg); border: 1px solid var(--border-strong); border-radius: 12px; padding: 20px; display: flex; flex-direction: column; gap: 12px; box-shadow: var(--shadow-3); }
  h2 { margin: 0; font-size: 14px; }
  form { display: grid; grid-template-columns: 1.4fr 1fr 1fr 1fr auto; gap: 10px; align-items: end; }
  label { display: grid; gap: 5px; font-size: 12px; font-weight: 500; color: var(--fg-dim); min-width: 0; }
  input { min-width: 0; width: 100%; box-sizing: border-box; }
  .hint, .err { margin: 0; font-size: 12px; color: var(--fg-dim); }
  .err { color: var(--danger); }
  progress { width: 100%; height: 6px; accent-color: var(--accent); }
  ul { list-style: none; margin: 0; padding: 0; overflow: auto; min-height: 60px; }
  .hit { width: 100%; height: auto; display: grid; grid-template-columns: 150px 1fr auto; gap: 2px 12px; align-items: baseline; text-align: left; padding: 7px 8px; background: none; border: 0; border-radius: var(--r-sm); font-size: 13px; }
  .hit:hover { background: var(--bg-hover); }
  .ip { font-family: var(--font-mono); font-size: 12px; }
  .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .kind, .saved { color: var(--fg-dim); font-size: 12px; }
  .saved { grid-column: 2 / -1; }
  .actions { display: flex; justify-content: flex-end; }
  @media (max-width: 620px) {
    form { grid-template-columns: 1fr 1fr; }
    .net { grid-column: 1 / -1; }
    .hit { grid-template-columns: 1fr auto; }
    .name { grid-row: 2; }
    .saved { grid-column: 1 / -1; }
  }
</style>
