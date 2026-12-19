<script lang="ts">
  import { onMount } from "svelte";
  import { otpAdd, otpCode, otpList, otpRemove } from "../lib/api";
  import { errorMessage } from "../lib/errors";
  import {
    OTP_ALGORITHMS, formatCode, kindLabel, manualRequest, remainingFraction, validateManual, validateUri,
  } from "../lib/otp-logic";
  import { askConfirm } from "../lib/state.svelte";
  import type { OtpAlgorithm, OtpCode, OtpEntry } from "../lib/types";
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n.svelte";

  /** Código recibido y cuándo (ms). Su caducidad se calcula en el reloj local. */
  interface Shown {
    code: OtpCode;
    at: number;
  }

  let entries = $state<OtpEntry[]>([]);
  let shown = $state<Record<string, Shown>>({});
  let now = $state(Date.now());
  // Pedidos en vuelo: evita dos peticiones a la vez y, sobre todo, dos avances de contador en HOTP.
  const pending = new Set<string>();
  // Entradas cuyo código falló: el tic no las reintenta (evita un aviso del llavero por segundo).
  const failed = new Set<string>();
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);

  let mode = $state<"uri" | "manual">("uri");
  let uri = $state("");
  let label = $state("");
  let issuer = $state("");
  let secret = $state("");
  let digits = $state(6);
  let period = $state(30);
  let algorithm = $state<OtpAlgorithm>("sha1");
  let adding = $state(false);

  const periodOf = (e: OtpEntry) => (e.kind.type === "totp" ? e.kind.period : 0);

  /** Segundos que quedan del código mostrado (0 si no hay o en HOTP). */
  function left(id: string): number {
    const s = shown[id];
    return s ? Math.max(0, Math.ceil(s.code.remaining - (now - s.at) / 1000)) : 0;
  }

  async function fetchCode(id: string) {
    if (pending.has(id)) return;
    pending.add(id);
    try {
      shown[id] = { code: await otpCode(id), at: Date.now() };
      failed.delete(id);
    } catch (e) {
      failed.add(id);
      error = errorMessage(e);
    } finally {
      pending.delete(id);
    }
  }

  /** Un tic por segundo: en TOTP pide el código nuevo cuando el mostrado llega a 0. */
  function tick() {
    now = Date.now();
    for (const e of entries) {
      if (e.kind.type === "totp" && !failed.has(e.id) && left(e.id) <= 0) void fetchCode(e.id);
    }
  }

  async function load() {
    try {
      entries = await otpList();
      failed.clear();
      tick();
    } catch (e) {
      error = errorMessage(e);
    }
  }

  onMount(() => {
    void load();
    const timer = setInterval(tick, 1000);
    return () => clearInterval(timer);
  });

  async function copy(e: OtpEntry) {
    const s = shown[e.id];
    if (!s) return;
    error = null;
    notice = null;
    try {
      await navigator.clipboard.writeText(s.code.code);
      notice = t("cmpOtpList.copied", { label: e.label });
    } catch (err) {
      error = errorMessage(err);
    }
  }

  async function remove(e: OtpEntry) {
    if (!(await askConfirm(t("cmpOtpList.confirmDelete", { label: e.label }), t("cmpOtpList.delete")))) return;
    error = null;
    notice = null;
    try {
      await otpRemove(e.id);
      delete shown[e.id];
      notice = t("cmpOtpList.deleted", { label: e.label });
      await load();
    } catch (err) {
      error = errorMessage(err);
    }
  }

  async function add(ev: SubmitEvent) {
    ev.preventDefault();
    error = null;
    notice = null;
    const form = { label, issuer, secret, digits, period, algorithm };
    const problem = mode === "uri" ? validateUri(uri) : validateManual(form);
    if (problem) {
      error = problem;
      return;
    }
    adding = true;
    try {
      const req = mode === "uri" ? { kind: "uri" as const, uri: uri.trim() } : manualRequest(form);
      const added = await otpAdd(req);
      notice = t("cmpOtpList.added", { label: added.label });
      label = "";
      issuer = "";
      await load();
    } catch (err) {
      error = errorMessage(err);
    } finally {
      // El secreto no se queda en el formulario, haya salido bien o no.
      uri = "";
      secret = "";
      adding = false;
    }
  }
</script>

<section class="otp" aria-labelledby="otp-title">
  <h2 id="otp-title">{t("cmpOtpList.title")}</h2>
  <p class="sub">{t("cmpOtpList.sub")}</p>

  {#if error}<p class="alert" role="alert"><Icon name="alert" />{error}</p>{/if}
  {#if notice}<p class="alert ok" role="status"><Icon name="check" />{notice}</p>{/if}

  <ul class="panel list">
    {#each entries as e (e.id)}
      {@const s = shown[e.id]}
      <li class="row">
        <div class="who">
          <span class="label">{e.label}</span>
          {#if e.issuer}<span class="issuer">{e.issuer}</span>{/if}
          <span class="badge">{kindLabel(e)}</span>
        </div>
        <div class="code">
          <span class="mono">{s ? formatCode(s.code.code) : "· · ·"}</span>
          {#if e.kind.type === "totp" && s}
            <span class="secs" aria-hidden="true">{left(e.id)} s</span>
            <span class="bar" aria-hidden="true"><span class="fill" style:transform="scaleX({remainingFraction(left(e.id), periodOf(e))})"></span></span>
          {/if}
        </div>
        <div class="acts">
          {#if e.kind.type === "hotp"}
            <button type="button" onclick={() => fetchCode(e.id)} aria-label={t("cmpOtpList.generateFor", { label: e.label })}>{t("cmpOtpList.generate")}</button>
          {/if}
          <button type="button" onclick={() => copy(e)} disabled={!s} aria-label={t("cmpOtpList.copyFor", { label: e.label })}>{t("cmpOtpList.copy")}</button>
          <button type="button" class="icon-btn danger-hover" onclick={() => remove(e)} aria-label={t("cmpOtpList.deleteNamed", { label: e.label })} title={t("cmpOtpList.delete")}>
            <Icon name="trash" size={14} />
          </button>
        </div>
      </li>
    {:else}
      <li class="empty">{t("cmpOtpList.empty")}</li>
    {/each}
  </ul>

  <form class="panel add" onsubmit={add}>
    <h3>{t("cmpOtpList.addEntry")}</h3>
    <div class="seg" role="radiogroup" aria-label={t("cmpOtpList.addMode")}>
      <button type="button" role="radio" aria-checked={mode === "uri"} onclick={() => (mode = "uri")}>{t("cmpOtpList.pasteUri")}</button>
      <button type="button" role="radio" aria-checked={mode === "manual"} onclick={() => (mode = "manual")}>{t("cmpOtpList.manual")}</button>
    </div>
    {#if mode === "uri"}
      <label class="field">{t("cmpOtpList.uriLabel")}
        <input type="password" bind:value={uri} autocomplete="off" spellcheck="false" placeholder={t("cmpOtpList.uriPh")} />
      </label>
    {:else}
      <div class="two">
        <label class="field">{t("cmpOtpList.label")} <input bind:value={label} autocomplete="off" /></label>
        <label class="field">{t("cmpOtpList.issuer")} <input bind:value={issuer} autocomplete="off" /></label>
        <label class="field">{t("cmpOtpList.secret")} <input type="password" bind:value={secret} autocomplete="off" spellcheck="false" /></label>
        <label class="field">{t("cmpOtpList.digits")}
          <select bind:value={digits}>
            <option value={6}>6</option>
            <option value={7}>7</option>
            <option value={8}>8</option>
          </select>
        </label>
        <label class="field">{t("cmpOtpList.period")}
          <input type="number" min="1" max="300" bind:value={period} />
        </label>
        <label class="field">{t("cmpOtpList.algorithm")}
          <select bind:value={algorithm}>
            {#each OTP_ALGORITHMS as a (a)}
              <option value={a}>{a.toUpperCase()}</option>
            {/each}
          </select>
        </label>
      </div>
    {/if}
    <div class="foot">
      <button type="submit" class="primary" disabled={adding}>{adding ? t("cmpOtpList.adding") : t("cmpOtpList.add")}</button>
    </div>
  </form>
</section>

<style>
  .otp { display: flex; flex-direction: column; gap: 12px; }
  .otp h2 { font-size: 13.5px; margin: 0; }
  .sub { margin: -6px 0 0; color: var(--fg-dim); font-size: 12.5px; }
  .list { list-style: none; margin: 0; padding: 0; overflow: hidden; }
  .row { display: grid; grid-template-columns: minmax(0, 1fr) minmax(120px, 180px) auto; gap: 12px; align-items: center; padding: 10px 12px; border-top: 1px solid var(--border); }
  .row:first-child { border-top: 0; }
  .who { display: flex; flex-direction: column; align-items: flex-start; gap: 3px; min-width: 0; }
  .label { font-weight: 500; overflow-wrap: anywhere; }
  .issuer { color: var(--fg-dim); font-size: 12px; }
  .code { display: flex; flex-direction: column; gap: 4px; }
  .code .mono { font-size: 18px; letter-spacing: 0.04em; font-variant-numeric: tabular-nums; }
  .secs { color: var(--fg-dim); font-size: 11.5px; font-variant-numeric: tabular-nums; }
  .bar { display: block; height: 4px; border-radius: 2px; background: var(--bg-hover); overflow: hidden; }
  .fill { display: block; height: 100%; background: var(--accent); transform-origin: left; transition: transform 1s linear; }
  @media (prefers-reduced-motion: reduce) { .fill { transition: none; } }
  .acts { display: flex; gap: 6px; }
  .empty { padding: 14px 12px; color: var(--fg-faint); font-size: 13px; }
  .add { padding: 16px; display: flex; flex-direction: column; gap: 12px; }
  .add h3 { font-size: 13px; margin: 0; }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  .foot { display: flex; justify-content: flex-end; }
  @media (max-width: 860px) { .two { grid-template-columns: 1fr; } .row { grid-template-columns: 1fr auto; } .code { grid-column: 1 / -1; order: 3; } }
</style>
