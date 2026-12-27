<script lang="ts">
  import { onMount } from "svelte";
  import { connClose, connOpen, hostInfo } from "../lib/api";
  import { errorMessage } from "../lib/errors";
  import * as cmd from "../lib/host-tools";
  import { t } from "../lib/i18n.svelte";
  import type { IconName } from "../lib/icons";
  import { app, askConfirm, openTab } from "../lib/state.svelte";
  import type { ConnId, HostInfo } from "../lib/types";
  import Icon from "../components/Icon.svelte";

  let { name }: { name: string } = $props();

  let info = $state<HostInfo | null>(null);
  let error = $state<string | null>(null);
  let loading = $state(false);
  let query = $state("");
  let conn: ConnId | null = null;
  let gone = false;

  const drop = () => {
    if (conn !== null) void connClose(conn).catch(() => {});
    conn = null;
  };

  async function load() {
    loading = true;
    error = null;
    try {
      if (conn === null) {
        const id = await connOpen(name, true);
        // Se salió de la ficha mientras conectaba.
        if (gone) return void connClose(id).catch(() => {});
        conn = id;
      }
      info = await hostInfo(conn);
    } catch (e) {
      error = errorMessage(e);
      // Puede haberse caído: «Actualizar» vuelve a conectar.
      drop();
    } finally {
      loading = false;
    }
  }
  onMount(() => {
    void load();
    return () => {
      gone = true;
      drop();
    };
  });

  const failed = $derived(info?.services?.filter((s) => s.failed) ?? []);
  const found = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return q ? (info?.services ?? []).filter((s) => `${s.name} ${s.description}`.toLowerCase().includes(q)).slice(0, 50) : failed;
  });
  const update = $derived(info && cmd.updateCommand(info));

  function uptime(s: number): string {
    const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600);
    return d > 0 ? t("hostInfo.days", { n: d }) : h > 0 ? t("hostInfo.hours", { n: h }) : t("hostInfo.minutes", { n: Math.floor(s / 60) });
  }

  const run = (command: string) => openTab({ kind: "saved", name }, name, command);
  /** Lo que cambia algo se confirma con el host y el comando a la vista. */
  async function change(action: string, command: string) {
    if (await askConfirm(t("hostInfo.confirm", { action, name, command }), action)) run(command);
  }
</script>

{#snippet act(label: string, icon: IconName, onclick: () => void, danger = false)}
  <button class="small" class:risky={danger} onclick={onclick}><Icon name={icon} size={13} />{label}</button>
{/snippet}

<section class="view">
  <header class="view-head">
    <button class="icon-btn back" onclick={() => (app.hostInfo = null)} title={t("hostInfo.back")} aria-label={t("hostInfo.back")}><Icon name="chevronRight" /></button>
    <div class="titles">
      <h1>{name}</h1>
      <span class="sub">
        {#if info}{info.os}{#if info.uptimeSecs !== null}{" · "}{t("hostInfo.uptime", { time: uptime(info.uptimeSecs) })}{/if}
        {:else if loading}{t("hostInfo.loading")}{/if}
      </span>
    </div>
    <div class="actions">
      <button onclick={load} disabled={loading}><Icon name="refresh" />{t("hostInfo.refresh")}</button>
      <button class="primary" onclick={() => openTab({ kind: "saved", name }, name)}><Icon name="terminal" />{t("cmpContextMenu.connect")}</button>
    </div>
  </header>

  {#if error}<p class="alert" role="alert"><Icon name="alert" />{error}</p>{/if}

  {#if info}
    {@const i = info}
    <dl class="stats">
      {#if i.load !== null}<div class="panel"><dt>{t("hostInfo.load")}</dt><dd>{i.load.toLocaleString()}</dd><small>{i.cpus !== null ? t("hostInfo.cpus", { n: i.cpus }) : ""}</small></div>{/if}
      {#if i.memPct !== null}<div class="panel" class:warn={i.memPct >= 90}><dt>{t("hostInfo.memory")}</dt><dd>{i.memPct} %</dd></div>{/if}
      {#each i.disks as d (d.mount)}
        <div class="panel" class:warn={d.pct >= 90}><dt title={d.mount}>{t("hostInfo.disk", { mount: d.mount })}</dt><dd>{d.pct} %</dd><small>{t("hostInfo.of", { size: Math.round(d.totalKb / 1024 / 1024) })}</small></div>
      {/each}
    </dl>

    <div class="panel">
      <div class="panel-head">
        <h2>{t("hostInfo.services")}</h2>
        {#if i.services}
          <span class="badge" class:danger={failed.length} class:ok={!failed.length}>{failed.length ? t("hostInfo.failed", { n: failed.length }) : t("hostInfo.noneFailed")}</span>
          <input class="search" type="search" bind:value={query} placeholder={t("hostInfo.search", { n: i.services.length })} aria-label={t("hostInfo.searchLabel")} />
        {/if}
      </div>
      {#if !i.services}<p class="none">{t("hostInfo.noSystemd")}</p>
      {:else if query.trim() && !found.length}<p class="none">{t("hostInfo.noMatch")}</p>{/if}
      <ul>
        {#each found as s (s.name)}
          <li>
            <span class="who"><b>{s.name}</b><small>{s.description}</small></span>
            {#if s.failed}<span class="badge danger">{t("hostInfo.failedOne")}</span>{/if}
            {#if cmd.safeName(s.name)}
              <span class="acts">
                {@render act(t("hostInfo.status"), "info", () => run(cmd.serviceStatus(s.name)))}
                {@render act(t("hostInfo.log"), "list", () => run(cmd.serviceLog(i, s.name)))}
                {@render act(t("hostInfo.restart"), "refresh", () => void change(t("hostInfo.restartOf", { what: s.name }), cmd.serviceRestart(i, s.name)))}
              </span>
            {/if}
          </li>
        {/each}
      </ul>
    </div>

    {#if i.engine}
      {@const e = i.engine}
      <div class="panel">
        <div class="panel-head"><h2>{t("hostInfo.containers", { engine: e === "docker" ? "Docker" : "Podman" })}</h2></div>
        {#if i.engineError}<p class="none">{t("hostInfo.engineError", { error: i.engineError })}</p>
        {:else if !i.containers.length}<p class="none">{t("hostInfo.noContainers")}</p>{/if}
        {#if e === "podman" && !i.root}<p class="none">{t("hostInfo.rootless")}</p>{/if}
        <ul>
          {#each i.containers as c (c.name)}
            {@const on = c.state === "running"}
            <li>
              <span class="who"><b>{c.name}</b><small>{c.image}</small></span>
              <span class="badge" class:ok={on}>{on ? t("hostInfo.running") : c.state}</span>
              {#if cmd.safeName(c.name)}
                <span class="acts">
                  {@render act(t("hostInfo.log"), "list", () => run(cmd.containerLog(e, c.name)))}
                  {#if on}{@render act(t("hostInfo.enter"), "terminal", () => run(cmd.containerEnter(e, c.name)))}{/if}
                  {@render act(t("hostInfo.restart"), "refresh", () => void change(t("hostInfo.restartOf", { what: c.name }), cmd.containerRestart(e, c.name)))}
                </span>
              {/if}
            </li>
          {/each}
        </ul>
      </div>
    {/if}

    {#if i.ports.length}
      <div class="panel">
        <div class="panel-head"><h2>{t("hostInfo.ports")}</h2></div>
        <p class="ports">{i.ports.join(", ")}</p>
      </div>
    {/if}

    <div class="panel">
      <div class="panel-head"><h2>{t("hostInfo.system")}</h2></div>
      <div class="sys">
        {#if update}{@render act(t("hostInfo.update"), "download", () => void change(t("hostInfo.update"), update))}{/if}
        {@render act(t("hostInfo.reboot"), "refresh", () => void change(t("hostInfo.reboot"), cmd.rebootCommand(i)), true)}
        {@render act(t("hostInfo.poweroff"), "power", () => void change(t("hostInfo.poweroff"), cmd.poweroffCommand(i)), true)}
      </div>
    </div>
  {/if}
</section>

<style>
  .back { transform: rotate(180deg); }
  .stats { margin: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 12px; }
  .stats .panel { padding: 12px 14px; display: grid; gap: 2px; align-content: start; min-width: 0; }
  dt { color: var(--fg-dim); font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  dd { margin: 0; font-size: 20px; font-weight: 600; font-variant-numeric: tabular-nums; }
  .stats .warn dd { color: var(--danger); }
  small { color: var(--fg-dim); font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .search { margin-left: auto; width: min(240px, 50%); }
  ul { list-style: none; margin: 0; padding: 0; max-height: 340px; overflow: auto; }
  li { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; padding: 8px 14px; border-top: 1px solid var(--border); }
  .who { display: grid; gap: 1px; flex: 1 1 180px; min-width: 0; }
  .who b { font-family: var(--font-mono); font-size: 12.5px; font-weight: 500; overflow-wrap: anywhere; }
  .acts, .sys { display: flex; flex-wrap: wrap; gap: 6px; }
  .small { height: 28px; padding: 0 10px; font-size: 12px; }
  .risky { color: var(--danger); }
  .none, .ports { margin: 0; padding: 10px 14px; color: var(--fg-dim); font-size: 12.5px; border-top: 1px solid var(--border); }
  .ports { font-family: var(--font-mono); color: var(--fg); }
  .sys { padding: 12px 14px; border-top: 1px solid var(--border); }
</style>
