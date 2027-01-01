<script lang="ts">
  import { fwdList, fwdStart, fwdStop } from "../lib/api";
  import { errorMessage } from "../lib/errors";
  import { isLoopbackBind, validateForward, type FwdDraft } from "../lib/forward-logic";
  import { sessions, sshConns } from "../lib/sessions.svelte";
  import type { ConnId, Forward, ForwardStatus } from "../lib/types";
  import Icon from "../components/Icon.svelte";
  import { t } from "../lib/i18n.svelte";
  import { app } from "../lib/state.svelte";

  let conn = $state<ConnId | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);

  let draft = $state<FwdDraft>({ kind: "local", bind: "", port: "", host: "", hostPort: "" });
  const check = $derived(validateForward(draft));

  const list = $derived<ForwardStatus[]>(conn === null ? [] : (sessions.forwards[conn] ?? []));

  // Elige la primera conexión abierta, y vuelve a ella si la elegida se cierra.
  $effect(() => {
    if (!sshConns().some((c) => c.id === conn)) conn = sshConns()[0]?.id ?? null;
  });

  $effect(() => {
    const id = conn;
    if (id === null) return;
    fwdList(id)
      .then((l) => {
        if (conn === id) sessions.forwards[id] = l;
      })
      .catch((e) => (error = errorMessage(e)));
  });

  function describe(spec: Forward): string {
    if (spec.kind === "dynamic") return t("forwards.socksOn", { addr: `${spec.bind}:${spec.port}` });
    const arrow = spec.kind === "local" ? "→" : "←";
    return `${spec.bind}:${spec.port} ${arrow} ${spec.host}:${spec.host_port}`;
  }

  function kindLabel(k: Forward["kind"]): string {
    return k === "local" ? "-L" : k === "remote" ? "-R" : "-D";
  }

  function upsert(id: ConnId, st: ForwardStatus, replaceId?: number) {
    const cur = sessions.forwards[id] ?? [];
    const key = replaceId ?? st.id;
    const i = cur.findIndex((f) => f.id === key);
    if (i >= 0) cur[i] = st;
    else cur.push(st);
    sessions.forwards[id] = cur;
  }

  async function toggle(f: ForwardStatus) {
    if (conn === null || busy) return;
    const id = conn;
    busy = true;
    error = null;
    try {
      if (f.active) {
        await fwdStop(id, f.id);
        upsert(id, { ...f, active: false });
      } else {
        const st = await fwdStart(id, f.spec);
        upsert(id, st, f.id);
      }
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  async function add() {
    if (conn === null || !check.ok) return;
    const id = conn;
    busy = true;
    error = null;
    try {
      const st = await fwdStart(id, check.spec);
      upsert(id, st);
      draft = { ...draft, port: "", host: "", hostPort: "" };
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }
</script>

<section class="view">
  <header class="view-head">
    <div class="titles">
      <h1>{t("forwards.title")}</h1>
      <span class="sub">{t("forwards.subtitle")}</span>
    </div>
    <div class="actions">
      <span class="conn">
        <span class="dot {conn === null ? 'closed' : 'open'}" aria-hidden="true"></span>
        <select bind:value={conn} aria-label={t("forwards.connection")}>
          <option value={null} disabled>{sshConns().length ? t("forwards.openConn") : t("forwards.noConns")}</option>
          {#each sshConns() as c (c.id)}
            <option value={c.id}>{c.host}</option>
          {/each}
        </select>
      </span>
    </div>
  </header>

  {#if error}<p class="alert" role="alert"><Icon name="alert" />{error}</p>{/if}

  {#if conn === null}
    <div class="empty-state">
      <span class="ico"><Icon name="arrows" size={20} /></span>
      <h3>{t("forwards.emptyTitle")}</h3>
      <p>{t("forwards.emptyHint")}</p>
      <div class="cta"><button class="primary" onclick={() => (app.view = "hosts")}><Icon name="server" />{t("forwards.goHosts")}</button></div>
    </div>
  {:else}
    <div class="panel table-wrap">
      <table class="table">
        <thead><tr><th>{t("forwards.colType")}</th><th>{t("forwards.colForward")}</th><th>{t("forwards.colListen")}</th><th>{t("forwards.colState")}</th><th class="right">{t("forwards.colActive")}</th></tr></thead>
        <tbody>
          {#each list as f (f.id)}
            <tr>
              <td><span class="badge kind">{kindLabel(f.spec.kind)}</span></td>
              <td class="mono">
                {describe(f.spec)}
                {#if !isLoopbackBind(f.spec.bind)}<span class="badge warn" title={t("forwards.reachable")}>{t("forwards.noLoopback")}</span>{/if}
              </td>
              <td class="mono dim">{f.listen}</td>
              <td>
                {#if f.error}<span class="state err"><span class="dot failed"></span>{f.error}</span>
                {:else}<span class="state"><span class="dot {f.active ? 'open' : 'closed'}"></span>{f.active ? t("forwards.active") : t("forwards.stopped")}</span>{/if}
              </td>
              <td class="right">
                <label class="switch" title={f.active ? t("forwards.stop") : t("forwards.start")}>
                  <input type="checkbox" role="switch" checked={f.active} onchange={() => toggle(f)} disabled={busy} aria-label="{f.active ? t('forwards.stop') : t('forwards.start')} {describe(f.spec)}" />
                  <span></span>
                </label>
              </td>
            </tr>
          {:else}
            <tr class="none"><td colspan="5" class="center">{t("forwards.none")}</td></tr>
          {/each}
        </tbody>
      </table>
    </div>

    <form class="panel card" onsubmit={(e) => { e.preventDefault(); void add(); }}>
      <h2>{t("forwards.new")}</h2>
      <div class="fields">
        <label class="field">{t("forwards.colType")}
          <select bind:value={draft.kind}>
            <option value="local">{t("forwards.kindLocal")}</option>
            <option value="remote">{t("forwards.kindRemote")}</option>
            <option value="dynamic">{t("forwards.kindDynamic")}</option>
          </select>
        </label>
        <label class="field">{t("forwards.colListen")} <input bind:value={draft.bind} placeholder="127.0.0.1" /></label>
        <label class="field">{t("forwards.port")} <input bind:value={draft.port} inputmode="numeric" placeholder="8080" /></label>
        {#if draft.kind !== "dynamic"}
          <label class="field">{t("forwards.destHost")} <input bind:value={draft.host} placeholder="db.internal" /></label>
          <label class="field">{t("forwards.destPort")} <input bind:value={draft.hostPort} inputmode="numeric" placeholder="5432" /></label>
        {/if}
      </div>
      {#if !check.ok && (draft.port || draft.host || draft.hostPort)}<p class="alert">{check.error}</p>{/if}
      {#if check.ok && check.warning}<p class="alert warn">{t("forwards.nonLoopback")}</p>{/if}
      <div class="foot"><button type="submit" class="primary" disabled={!check.ok || busy}><Icon name="plus" />{t("forwards.add")}</button></div>
    </form>
  {/if}
</section>

<style>
  .conn { position: relative; display: flex; align-items: center; }
  .conn .dot { position: absolute; left: 10px; pointer-events: none; }
  .conn select { padding-left: 24px; min-width: 200px; font-weight: 500; }
  .table-wrap { overflow: auto; flex: none; }
  .table td { white-space: nowrap; }
  .kind { font-family: var(--font-mono); text-transform: none; color: var(--accent); background: var(--accent-soft); }
  .badge.warn { margin-left: 8px; }
  .dim { color: var(--fg-dim); }
  .right { text-align: right; }
  .center { text-align: center; color: var(--fg-faint); height: 64px; }
  tbody tr.none:hover { background: none; }
  .state { display: inline-flex; align-items: center; gap: 7px; }
  .state.err { color: var(--danger); white-space: normal; }
  .card { padding: 16px; display: flex; flex-direction: column; gap: 12px; }
  .card h2 { font-size: 13.5px; }
  .fields { display: grid; grid-template-columns: repeat(auto-fit, minmax(150px, 1fr)); gap: 12px; }
  .foot { display: flex; justify-content: flex-end; }
  .switch { position: relative; display: inline-block; width: 34px; height: 20px; vertical-align: middle; }
  .switch input { position: absolute; opacity: 0; width: 100%; height: 100%; margin: 0; cursor: pointer; z-index: 1; }
  .switch span { position: absolute; inset: 0; background: var(--border-strong); border-radius: 20px; transition: background-color 0.2s var(--ease-out); }
  .switch span::before { content: ""; position: absolute; width: 16px; height: 16px; left: 2px; top: 2px; background: #fff; border-radius: 50%; box-shadow: var(--shadow-1); transition: transform 0.2s var(--ease-out); }
  .switch input:checked + span { background: var(--accent-strong); }
  .switch input:checked + span::before { transform: translateX(14px); }
  .switch input:focus-visible + span { outline: 2px solid var(--accent); outline-offset: 2px; }
  .switch input:disabled + span { opacity: 0.5; }
</style>
