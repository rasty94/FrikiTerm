<script lang="ts">
  import { app, updateSettings, type ViewName } from "../lib/state.svelte";
  import type { IconName } from "../lib/icons";
  import type { ThemePref } from "../lib/types";
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n.svelte";

  const items: { name: ViewName; label: string; icon: IconName }[] = $derived([
    { name: "hosts", label: t("cmpNavRail.hosts"), icon: "server" },
    { name: "terminal", label: t("cmpNavRail.terminal"), icon: "terminal" },
    { name: "sftp", label: t("cmpNavRail.files"), icon: "folder" },
    { name: "keychain", label: t("cmpNavRail.keychain"), icon: "key" },
    { name: "snippets", label: t("cmpNavRail.snippets"), icon: "braces" },
    { name: "forwards", label: t("cmpNavRail.forwards"), icon: "arrows" },
  ]);

  // Mismo vocabulario que el selector de Ajustes; el ciclo es sistema -> claro -> oscuro -> sistema.
  const THEME_NEXT: Record<ThemePref, ThemePref> = { system: "light", light: "dark", dark: "system" };
  const THEME: Record<ThemePref, { label: string; icon: IconName }> = $derived({
    system: { label: t("cmpNavRail.themeSystem"), icon: "monitor" },
    light: { label: t("cmpNavRail.themeLight"), icon: "sun" },
    dark: { label: t("cmpNavRail.themeDark"), icon: "moon" },
  });
  const theme = $derived(THEME[app.settings.theme]);

  function cycleTheme() {
    void updateSettings({ theme: THEME_NEXT[app.settings.theme] });
  }
</script>

{#snippet item(name: ViewName, label: string, icon: IconName)}
  <button
    class="item"
    class:active={app.view === name}
    aria-current={app.view === name ? "page" : undefined}
    aria-label={label}
    title={label}
    onclick={() => (app.view = name)}
  >
    <span class="tile"><Icon name={icon} size={19} /></span>
    <span class="label">{label}</span>
  </button>
{/snippet}

<nav class="rail" aria-label={t("cmpNavRail.main")}>
  <div class="mark" aria-hidden="true"><Icon name="terminal" size={18} /></div>
  {#each items as it (it.name)}
    {@render item(it.name, it.label, it.icon)}
  {/each}
  <div class="bottom">
    {@render item("settings", t("cmpNavRail.settings"), "sliders")}
    <button
      class="item theme"
      aria-label={t("cmpNavRail.themeChange", { label: theme.label })}
      title={t("cmpNavRail.theme", { label: theme.label })}
      onclick={cycleTheme}
    >
      <span class="tile"><Icon name={theme.icon} size={17} /></span>
      <span class="label">{theme.label}</span>
    </button>
  </div>
</nav>

<style>
  .rail { display: flex; flex-direction: column; align-items: stretch; gap: 2px; width: 88px; flex: none; padding: 12px 4px; box-sizing: border-box; background: var(--bg-sunken); border-right: 1px solid var(--border); }
  .mark { display: grid; place-items: center; width: 32px; height: 32px; margin: 0 auto 14px; border-radius: 9px; background: var(--accent-strong); color: var(--accent-fg); box-shadow: var(--shadow-1); }
  .item { display: flex; flex-direction: column; align-items: center; gap: 3px; height: auto; padding: 6px 2px 7px; border: 0; background: none; color: var(--fg-dim); font-size: 10.5px; font-weight: 500; min-width: 0; }
  .item:hover:not(:disabled) { background: none; color: var(--fg); }
  .item:active:not(:disabled) { background: none; }
  .tile { display: grid; place-items: center; width: 34px; height: 26px; border-radius: 8px; transition: background-color var(--ease-out), color var(--ease-out); }
  .item:hover .tile { background: var(--bg-hover); }
  .item.active { color: var(--fg); }
  .item.active .tile { background: var(--accent-soft); color: var(--accent); }
  .label { max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .bottom { margin-top: auto; display: flex; flex-direction: column; gap: 2px; }

  /* Ventanas estrechas: solo iconos (el nombre queda en aria-label y title). */
  @media (max-width: 1099px) {
    .rail { width: 56px; }
    .mark { margin-bottom: 10px; }
    .label { display: none; }
    .item { padding: 5px 0 6px; }
  }

  /* Móvil: barra inferior; el tema sigue en Ajustes. */
  @media (max-width: 640px) {
    .rail { flex-direction: row; width: 100%; padding: 4px 4px calc(4px + env(safe-area-inset-bottom)); border-right: 0; border-top: 1px solid var(--border); }
    .rail > .item, .bottom { flex: 1 1 0; }
    .mark, .theme { display: none; }
    .bottom { margin: 0; flex-direction: row; }
    .bottom .item { flex: 1; }
    .item { min-height: 44px; justify-content: center; }
  }
</style>
