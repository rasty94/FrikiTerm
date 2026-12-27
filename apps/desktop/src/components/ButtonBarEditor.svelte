<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { app, saveButtonBars } from "../lib/state.svelte";
  import { errorMessage } from "../lib/errors";
  import { reorder } from "../lib/layout";
  import type { ButtonBar, ButtonRef } from "../lib/types";
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n.svelte";

  interface Props {
    /** Barra y botón con los que se abre. */
    bar?: string;
    button?: number;
    /** Empieza añadiendo un botón (y una barra, si no hay ninguna). */
    add?: boolean;
    /** En una ventana: cancelar no pasa nada; al guardar, el nombre de la barra editada. */
    onclose?: (saved?: string) => void;
  }
  let { bar, button, add = false, onclose }: Props = $props();

  // Copia de trabajo: nada llega a app.buttonBars hasta «Aplicar cambios».
  let draft = $state<ButtonBar[]>(structuredClone($state.snapshot(app.buttonBars)) as ButtonBar[]);
  let sel = $state<number | null>(untrack(() => (draft.length > 0 ? Math.max(0, draft.findIndex((b) => b.name === bar)) : null)));
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);

  const snippetNames = $derived(app.snippets.map((s) => s.name));
  const current = $derived(sel === null ? null : (draft[sel] ?? null));

  function addBar() {
    draft.push({ name: t("cmpButtonBarEditor.newName", { n: draft.length + 1 }), buttons: [] });
    sel = draft.length - 1;
    notice = null;
  }

  function removeBar() {
    if (sel === null) return;
    draft.splice(sel, 1);
    sel = draft.length > 0 ? Math.min(sel, draft.length - 1) : null;
    notice = null;
  }

  function addButton() {
    if (sel === null) return;
    // Sin snippets, el botón nace como texto propio.
    draft[sel].buttons.push({ label: snippetNames[0] ?? t("cmpButtonBarEditor.defaultLabel"), snippet: snippetNames[0] ?? "", text: "", newline: true } satisfies ButtonRef);
    notice = null;
  }

  function move(i: number, to: number) {
    if (sel === null || to < 0 || to >= draft[sel].buttons.length) return;
    draft[sel].buttons = reorder(draft[sel].buttons, i, to);
  }

  function removeButton(i: number) {
    if (sel !== null) draft[sel].buttons.splice(i, 1);
    notice = null;
  }

  let list = $state<HTMLUListElement>();
  onMount(() => {
    if (!onclose) return;
    if (add) {
      if (sel === null) addBar();
      addButton();
    }
    const i = add && sel !== null ? draft[sel].buttons.length - 1 : (button ?? 0);
    // El foco además lleva la fila a la vista.
    void tick().then(() => list?.querySelectorAll<HTMLInputElement>(".row > .field:first-child input")[i]?.select());
  });

  async function save() {
    error = null;
    notice = null;
    try {
      await saveButtonBars($state.snapshot(draft) as ButtonBar[]);
      notice = t("cmpButtonBarEditor.saved");
      onclose?.(current?.name ?? "");
    } catch (e) {
      error = errorMessage(e);
    }
  }
</script>

<div class="panel bbe">
  <header class="head">
    <div class="titles">
      <h3>{t("cmpButtonBarEditor.title")}</h3>
      <span class="sub">{t("cmpButtonBarEditor.subtitle")}</span>
    </div>
    <div class="actions">
      <button onclick={addBar}><Icon name="plus" />{t("cmpButtonBarEditor.newBar")}</button>
      {#if onclose}<button onclick={() => onclose()}>{t("common.cancel")}</button>{/if}
      <button class="primary" onclick={save}><Icon name="save" />{t("cmpButtonBarEditor.apply")}</button>
    </div>
  </header>

  {#if error}<p class="alert" role="alert"><Icon name="alert" />{error}</p>{/if}
  {#if notice}<p class="alert ok" role="status"><Icon name="check" />{notice}</p>{/if}

  {#if current && sel !== null}
    <div class="bar-head">
      <label class="field">{t("cmpButtonBarEditor.bar")}
        <select value={String(sel)} onchange={(e) => (sel = Number(e.currentTarget.value))}>
          {#each draft as b, i (i)}<option value={String(i)}>{b.name || t("cmpButtonBarEditor.unnamed")}</option>{/each}
        </select>
      </label>
      <label class="field grow">{t("cmpButtonBarEditor.name")} <input bind:value={draft[sel].name} /></label>
      <button class="icon-btn danger-hover" onclick={removeBar} title={t("cmpButtonBarEditor.deleteBar")} aria-label={t("cmpButtonBarEditor.deleteBar")}><Icon name="trash" /></button>
    </div>

    <ul class="buttons" bind:this={list}>
      {#each draft[sel].buttons as b, i (i)}
        <li class="row">
          <label class="field">{t("cmpButtonBarEditor.label")} <input bind:value={b.label} /></label>
          <label class="field">{t("cmpButtonBarEditor.sends")}
            <select bind:value={b.snippet}>
              <option value="">{t("cmpButtonBarEditor.ownText")}</option>
              {#each snippetNames as n (n)}<option value={n}>{n}</option>{/each}
              {#if b.snippet && !snippetNames.includes(b.snippet)}<option value={b.snippet}>{b.snippet} {t("cmpButtonBarEditor.missing")}</option>{/if}
            </select>
          </label>
          {#if b.snippet === ""}
            <label class="field grow">{t("cmpButtonBarEditor.text")}
              <input bind:value={b.text} placeholder="ls -la" autocomplete="off" spellcheck="false" aria-describedby="bbe-esc" />
            </label>
          {/if}
          <label class="check"><input type="checkbox" bind:checked={b.newline} /> Enter</label>
          <div class="ctl">
            <button class="icon-btn" onclick={() => move(i, i - 1)} disabled={i === 0} title={t("cmpButtonBarEditor.up")} aria-label={t("cmpButtonBarEditor.upButton")}><Icon name="up" /></button>
            <button class="icon-btn" onclick={() => move(i, i + 1)} disabled={i === draft[sel].buttons.length - 1} title={t("cmpButtonBarEditor.down")} aria-label={t("cmpButtonBarEditor.downButton")}><span class="flip"><Icon name="up" /></span></button>
            <button class="icon-btn danger-hover" onclick={() => removeButton(i)} title={t("cmpButtonBarEditor.removeButton")} aria-label={t("cmpButtonBarEditor.removeButton")}><Icon name="trash" /></button>
          </div>
        </li>
      {:else}
        <li class="dim">{t("cmpButtonBarEditor.noButtons")}</li>
      {/each}
    </ul>
    <p id="bbe-esc" class="dim">{@html t("cmpButtonBarEditor.escapes")}</p>
    <div>
      <button onclick={addButton}><Icon name="plus" />{t("cmpButtonBarEditor.addButton")}</button>
    </div>
  {:else}
    <p class="dim">{t("cmpButtonBarEditor.noBars", { newBar: t("cmpButtonBarEditor.newBar") })}</p>
  {/if}
</div>

<style>
  .bbe { padding: 16px; display: grid; gap: 12px; }
  .head { display: flex; align-items: flex-start; gap: 12px; flex-wrap: wrap; }
  .titles { flex: 1; min-width: 0; display: grid; gap: 2px; }
  h3 { font-size: 13.5px; margin: 0; }
  .sub, .dim { color: var(--fg-dim); font-size: 12.5px; }
  .dim { color: var(--fg-faint); }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; }
  .bar-head { display: flex; flex-wrap: wrap; align-items: flex-end; gap: 8px; }
  .grow { flex: 1; min-width: 0; }
  .buttons { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; }
  /* Flex y no rejilla: con «Texto propio» la fila tiene un campo más. */
  .row { display: flex; flex-wrap: wrap; gap: 10px; align-items: end; }
  .row > .field { flex: 1 1 140px; }
  .row > .field.grow { flex: 2 1 200px; }
  .ctl { display: flex; gap: 2px; }
  .flip { display: inline-flex; transform: rotate(180deg); }
  @media (max-width: 720px) { .row > .field { flex-basis: 100%; } }
</style>
