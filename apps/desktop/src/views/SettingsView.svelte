<script lang="ts">
  import { app, updateSettings } from "../lib/state.svelte";
  import { t } from "../lib/i18n.svelte";
  import { FONT_MAX, FONT_MIN, LIMITS, SCROLLBACK_MAX } from "../lib/settings";
  import { isMac, SHORTCUTS, shortcutLabel } from "../lib/shortcuts";
  import type { DesktopSettings } from "../lib/types";

  const mac = isMac();
  const s = $derived(app.settings);

  const num = (e: Event) => (e.currentTarget as HTMLInputElement).valueAsNumber;
  const chk = (e: Event) => (e.currentTarget as HTMLInputElement).checked;
  const val = (e: Event) => (e.currentTarget as HTMLInputElement | HTMLSelectElement).value;
  const set = (patch: Partial<DesktopSettings>) => void updateSettings(patch);
</script>

{#snippet seg<T extends string>(label: string, value: T, options: [T, string][], pick: (v: T) => void)}
  <div class="seg" role="radiogroup" aria-label={label}>
    {#each options as [v, text] (v)}
      <button type="button" role="radio" aria-checked={value === v} onclick={() => pick(v)}>{text}</button>
    {/each}
  </div>
{/snippet}

{#snippet param(key: keyof typeof LIMITS, label: string, note: string)}
  <label class="row">
    <span class="lbl">{label} {#if note}<small>{note}</small>{/if}</span>
    <input class="narrow" type="number" min={LIMITS[key][0]} max={LIMITS[key][1]} value={s[key]} onchange={(e) => {
      set({ [key]: num(e) });
      e.currentTarget.value = String(app.settings[key]); // Si se ha acotado al valor que ya había, Svelte no lo repinta.
    }} />
  </label>
{/snippet}

<div class="view settings">
  <header class="view-head">
    <div class="titles">
      <h1>{t("settings.title")}</h1>
      <span class="sub">{t("settings.subtitle", { version: __APP_VERSION__ })}</span>
    </div>
  </header>

  <section class="panel">
    <h2>{t("settings.appearance.title")}</h2>
    <div class="row">
      <span class="lbl">{t("settings.appearance.theme")}</span>
      {@render seg(t("settings.appearance.theme"), s.theme, [["system", t("settings.appearance.system")], ["light", t("settings.appearance.light")], ["dark", t("settings.appearance.dark")]], (v) => set({ theme: v }))}
    </div>
    <div class="row">
      <span class="lbl">{t("settings.appearance.language")}</span>
      {@render seg(t("settings.appearance.language"), s.language, [["auto", t("settings.appearance.auto")], ["es", t("settings.appearance.es")], ["en", t("settings.appearance.en")]], (v) => set({ language: v }))}
    </div>
  </section>

  <section class="panel">
    <h2>{t("settings.terminal.title")}</h2>
    <label class="row">
      <span class="lbl">{t("settings.terminal.font")}</span>
      <input class="wide" value={s.fontFamily} placeholder={t("settings.terminal.fontPlaceholder")} onchange={(e) => set({ fontFamily: val(e) })} />
    </label>
    <label class="row">
      <span class="lbl">{t("settings.terminal.fontSize")} <small>{t("settings.terminal.unitPx", { min: FONT_MIN, max: FONT_MAX })}</small></span>
      <input class="narrow" type="number" min={FONT_MIN} max={FONT_MAX} value={s.fontSize} onchange={(e) => set({ fontSize: num(e) })} />
    </label>
    <div class="row">
      <span class="lbl">{t("settings.terminal.cursor")}</span>
      {@render seg(t("settings.terminal.cursor"), s.cursorStyle, [["block", t("settings.terminal.block")], ["underline", t("settings.terminal.underline")], ["bar", t("settings.terminal.bar")]], (v) => set({ cursorStyle: v }))}
    </div>
    <label class="row">
      <span class="lbl">{t("settings.terminal.blink")}</span>
      <input type="checkbox" checked={s.cursorBlink} onchange={(e) => set({ cursorBlink: chk(e) })} />
    </label>
    <label class="row">
      <span class="lbl">{t("settings.terminal.scrollback")} <small>{t("settings.terminal.unitLines")}</small></span>
      <input class="narrow" type="number" min="0" max={SCROLLBACK_MAX} step="1000" value={s.scrollback} onchange={(e) => set({ scrollback: num(e) })} />
    </label>
    <label class="row">
      <span class="lbl">{t("settings.terminal.copyOnSelect")}</span>
      <input type="checkbox" checked={s.copyOnSelect} onchange={(e) => set({ copyOnSelect: chk(e) })} />
    </label>
    <div class="row">
      <span class="lbl">{t("settings.terminal.rightClick")}</span>
      {@render seg(t("settings.terminal.rightClick"), s.rightClick, [["menu", t("settings.terminal.menu")], ["paste", t("settings.terminal.paste")]], (v) => set({ rightClick: v }))}
    </div>
  </section>

  <section class="panel">
    <h2>{t("settings.sessions.title")}</h2>
    <label class="row">
      <span class="lbl">{t("settings.sessions.confirmClose")}</span>
      <input type="checkbox" checked={s.confirmClose} onchange={(e) => set({ confirmClose: chk(e) })} />
    </label>
    <label class="row">
      <span class="lbl">{t("settings.sessions.restoreQuick")}</span>
      <input type="checkbox" checked={s.restoreQuick} onchange={(e) => set({ restoreQuick: chk(e) })} />
    </label>
  </section>

  <section class="panel">
    <h2>{t("settings.ssh.title")}</h2>
    <p class="hint">{t("settings.ssh.hint")}</p>
    {@render param("sshTimeout", t("settings.ssh.timeout"), t("settings.ssh.seconds"))}
    {@render param("sshKeepalive", t("settings.ssh.keepalive"), t("settings.ssh.secondsOff"))}
    {@render param("sshKeepaliveMax", t("settings.ssh.keepaliveMax"), "")}
    {@render param("sshReconnect", t("settings.ssh.reconnect"), t("settings.ssh.zeroOff"))}
  </section>

  <section class="panel">
    <h2>{t("settings.sftp.title")}</h2>
    <p class="hint">{t("settings.sftp.hint")}</p>
    {@render param("sftpJobs", t("settings.sftp.jobs"), "")}
    {@render param("sftpFiles", t("settings.sftp.files"), t("settings.sftp.filesNote"))}
    {@render param("sftpRetries", t("settings.sftp.retries"), "")}
    {@render param("sftpLimit", t("settings.sftp.limit"), t("settings.sftp.limitUnit"))}
  </section>

  <section class="panel">
    <h2>{t("settings.shortcutsSection.title")}</h2>
    <p class="hint">
      {mac ? t("settings.shortcutsSection.macHint") : t("settings.shortcutsSection.otherHint")}
      {t("settings.shortcutsSection.copyHint", { copy: mac ? "⌘C" : "Ctrl+C", paste: mac ? "⌘V" : "Ctrl+V" })}
    </p>
    <dl>
      {#each SHORTCUTS as d (d.action)}
        <div class="row"><dt>{t(`settings.shortcuts.${d.action}`)}</dt><dd><kbd>{shortcutLabel(d, mac)}</kbd></dd></div>
      {/each}
    </dl>
  </section>
</div>

<style>
  .settings { max-width: 720px; width: 100%; }
  section { padding: 4px 16px; }
  h2 { font-size: 13.5px; padding: 12px 0 8px; }
  .row { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px 16px; min-height: 46px; border-top: 1px solid var(--border); }
  h2 + .row { border-top: 0; }
  .lbl { display: grid; gap: 1px; color: var(--fg); }
  .lbl small { color: var(--fg-faint); font-size: 11.5px; }
  .wide { width: 280px; max-width: 100%; }
  .narrow { width: 96px; text-align: right; font-variant-numeric: tabular-nums; }
  .hint { margin: 0 0 8px; color: var(--fg-dim); font-size: 12.5px; line-height: 1.5; }
  dl { margin: 0; }
  dl .row { min-height: 38px; border-top: 1px solid var(--border); }
  dt { color: var(--fg); }
  dd { margin: 0; }
</style>
