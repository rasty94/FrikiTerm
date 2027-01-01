<script lang="ts">
  import { tick } from "svelte";
  import { app, toast } from "../lib/state.svelte";
  import { promptAnswer } from "../lib/api";
  import type { PromptAnswer } from "../lib/types";
  import { errMsg } from "../lib/session";
  import { typingInTerminal } from "../lib/dialogFocus";
  import { t } from "../lib/i18n.svelte";

  const cur = $derived(app.prompts[0]);
  let secret = $state("");
  let remember = $state(false);
  let values = $state<string[]>([]);
  let dialog = $state<HTMLDivElement>();

  // Cada prompt nuevo empieza limpio y con foco dentro del modal.
  $effect(() => {
    const p = cur?.prompt;
    secret = "";
    remember = false;
    values = p?.kind === "kbdInteractive" ? p.prompts.map(() => "") : [];
    // Si se estaba tecleando en un terminal, el foco va al diálogo (se anuncia) y no a un control.
    const busy = typingInTerminal();
    if (p) tick().then(() => (busy ? dialog : dialog?.querySelector<HTMLElement>("input, button"))?.focus());
  });

  function send(a: PromptAnswer) {
    const p = app.prompts.shift();
    if (!p) return;
    promptAnswer(p.id, a).catch((e) => toast(errMsg(e)));
  }

  /** Cancelar equivale a rechazar (host) o a no responder (secretos). */
  function cancel() {
    const p = cur?.prompt;
    if (!p) return;
    if (p.kind === "hostKeyUnknown" || p.kind === "hostKeyChanged") send({ kind: "hostKey", decision: "reject" });
    else if (p.kind === "kbdInteractive") send({ kind: "multi", values: null });
    else send({ kind: "secret", value: null, remember: false });
  }

  function submitSecret(e: SubmitEvent) {
    e.preventDefault();
    send({ kind: "secret", value: secret, remember });
  }

  function submitMulti(e: SubmitEvent) {
    e.preventDefault();
    send({ kind: "multi", values: [...values] });
  }

  /** Focus trap: Tab y Shift+Tab no salen del diálogo; Escape cancela. */
  function trap(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      cancel();
      return;
    }
    if (e.key !== "Tab" || !dialog) return;
    const els = [...dialog.querySelectorAll<HTMLElement>("input, button, select, textarea")].filter(
      (el) => !el.hasAttribute("disabled"),
    );
    if (els.length === 0) return;
    const first = els[0];
    const last = els[els.length - 1];
    if (e.shiftKey && (document.activeElement === first || document.activeElement === dialog)) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  }
</script>

{#if cur}
  {@const p = cur.prompt}
  <div class="scrim">
    <div class="modal" role="dialog" tabindex="-1" aria-modal="true" aria-labelledby="pm-title" bind:this={dialog} onkeydown={trap}>
      {#if p.kind === "hostKeyUnknown"}
        <h2 id="pm-title">{t("cmpPromptModal.unknownHost")}</h2>
        <p>{t("cmpPromptModal.unknownHostPre")}<strong>{p.host}:{p.port}</strong>{t("cmpPromptModal.unknownHostPost", { algorithm: p.algorithm })}</p>
        <code class="fp">{p.fingerprint}</code>
        <div class="actions">
          <button type="button" onclick={cancel}>{t("cmpPromptModal.reject")}</button>
          <button type="button" onclick={() => send({ kind: "hostKey", decision: "acceptOnce" })}>{t("cmpPromptModal.acceptOnce")}</button>
          <button type="button" class="primary" onclick={() => send({ kind: "hostKey", decision: "acceptAndSave" })}>{t("cmpPromptModal.acceptSave")}</button>
        </div>
      {:else if p.kind === "hostKeyChanged"}
        <h2 id="pm-title" class="danger-title">{t("cmpPromptModal.keyChanged")}</h2>
        <p class="warn">{t("cmpPromptModal.mitm")}</p>
        <p><strong>{p.host}:{p.port}</strong> ({p.algorithm})</p>
        <p>{t("cmpPromptModal.oldFingerprint")}</p>
        <code class="fp">{p.previousFingerprint}</code>
        <p>{t("cmpPromptModal.newFingerprint")}</p>
        <code class="fp">{p.fingerprint}</code>
        <div class="actions">
          <button type="button" class="primary" onclick={cancel}>{t("cmpPromptModal.reject")}</button>
          <button type="button" class="danger" onclick={() => send({ kind: "hostKey", decision: "acceptOnce" })}>{t("cmpPromptModal.acceptOnce")}</button>
        </div>
      {:else if p.kind === "password"}
        <form onsubmit={submitSecret}>
          <h2 id="pm-title">{t("cmpPromptModal.password")}</h2>
          <p>{p.user}@{p.host}</p>
          <label class="field">{t("cmpPromptModal.password")}
            <input type="password" bind:value={secret} autocomplete="off" />
          </label>
          <label class="check"><input type="checkbox" bind:checked={remember} /> {t("cmpPromptModal.remember")}</label>
          <div class="actions">
            <button type="button" onclick={cancel}>{t("common.cancel")}</button>
            <button class="primary">{t("common.ok")}</button>
          </div>
        </form>
      {:else if p.kind === "passphrase"}
        <form onsubmit={submitSecret}>
          <h2 id="pm-title">{t("cmpPromptModal.keyPassphrase")}</h2>
          <p><code>{p.keyPath}</code></p>
          <label class="field">{t("cmpPromptModal.passphrase")}
            <input type="password" bind:value={secret} autocomplete="off" />
          </label>
          <label class="check"><input type="checkbox" bind:checked={remember} /> {t("cmpPromptModal.remember")}</label>
          <div class="actions">
            <button type="button" onclick={cancel}>{t("common.cancel")}</button>
            <button class="primary">{t("common.ok")}</button>
          </div>
        </form>
      {:else}
        <form onsubmit={submitMulti}>
          <h2 id="pm-title">{p.name || t("cmpPromptModal.interactive")}</h2>
          <p><strong>{p.host}</strong></p>
          {#if p.instructions}<p>{p.instructions}</p>{/if}
          {#each p.prompts as q, i (i)}
            <label class="field">{q.text}
              <input type={q.echo ? "text" : "password"} bind:value={values[i]} autocomplete="off" />
            </label>
          {/each}
          <div class="actions">
            <button type="button" onclick={cancel}>{t("common.cancel")}</button>
            <button class="primary">{t("cmpPromptModal.send")}</button>
          </div>
        </form>
      {/if}
    </div>
  </div>
{/if}

<style>
  .scrim { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: var(--z-modal); animation: fade 140ms var(--ease-out); }
  .modal { width: min(460px, calc(100vw - 32px)); box-sizing: border-box; background: var(--bg-raised); color: var(--fg); border: 1px solid var(--border-strong); border-radius: 12px; padding: 22px; display: grid; gap: 12px; box-shadow: var(--shadow-3); animation: pop 180ms var(--ease-out); }
  h2 { margin: 0 0 2px; font-size: 15px; }
  .danger-title { color: var(--danger); }
  .warn { color: var(--danger); background: var(--danger-soft); padding: 8px 12px; border-radius: var(--r-sm); }
  p { margin: 0; color: var(--fg-dim); overflow-wrap: anywhere; line-height: 1.5; }
  p strong { color: var(--fg); }
  .fp { display: block; font-family: var(--font-mono); font-size: 12px; background: var(--bg-input); border: 1px solid var(--border); padding: 8px 10px; border-radius: var(--r-sm); word-break: break-all; color: var(--fg); }
  form { display: grid; gap: 12px; }
  .field { display: grid; gap: 5px; color: var(--fg-dim); font-size: 12px; font-weight: 500; }
  .check { display: flex; align-items: center; gap: 8px; color: var(--fg); }
  .actions { display: flex; justify-content: flex-end; gap: 8px; flex-wrap: wrap; margin-top: 8px; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes pop { from { opacity: 0; transform: scale(0.97) translateY(4px); } }
</style>
