<script lang="ts">
  import { app, saveButtonBars } from "../lib/state.svelte";
  import { errorMessage } from "../lib/errors";
  import { reorder } from "../lib/layout";
  import type { ButtonBar, ButtonRef } from "../lib/types";
  import Icon from "./Icon.svelte";

  // Copia de trabajo: nada llega a app.buttonBars hasta «Aplicar cambios».
  let draft = $state<ButtonBar[]>(structuredClone($state.snapshot(app.buttonBars)) as ButtonBar[]);
  let sel = $state<number | null>(draft.length > 0 ? 0 : null);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);

  const snippetNames = $derived(app.snippets.map((s) => s.name));
  const current = $derived(sel === null ? null : (draft[sel] ?? null));

  function addBar() {
    draft.push({ name: `barra-${draft.length + 1}`, buttons: [] });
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
    draft[sel].buttons.push({ label: snippetNames[0] ?? "Botón", snippet: snippetNames[0] ?? "", text: "", newline: true } satisfies ButtonRef);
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

  async function save() {
    error = null;
    notice = null;
    try {
      await saveButtonBars($state.snapshot(draft) as ButtonBar[]);
      notice = "Barras de botones guardadas";
    } catch (e) {
      error = errorMessage(e);
    }
  }
</script>

<div class="panel bbe">
  <header class="head">
    <div class="titles">
      <h3>Barras de botones</h3>
      <span class="sub">Grupos de botones bajo el terminal. Cada botón envía un snippet o un texto propio.</span>
    </div>
    <div class="actions">
      <button onclick={addBar}><Icon name="plus" />Nueva barra</button>
      <button class="primary" onclick={save}><Icon name="save" />Aplicar cambios</button>
    </div>
  </header>

  {#if error}<p class="alert" role="alert"><Icon name="alert" />{error}</p>{/if}
  {#if notice}<p class="alert ok" role="status"><Icon name="check" />{notice}</p>{/if}

  {#if current && sel !== null}
    <div class="bar-head">
      <label class="field">Barra
        <select value={String(sel)} onchange={(e) => (sel = Number(e.currentTarget.value))}>
          {#each draft as b, i (i)}<option value={String(i)}>{b.name || "(sin nombre)"}</option>{/each}
        </select>
      </label>
      <label class="field grow">Nombre <input bind:value={draft[sel].name} /></label>
      <button class="icon-btn danger-hover" onclick={removeBar} title="Borrar barra" aria-label="Borrar barra"><Icon name="trash" /></button>
    </div>

    <ul class="buttons">
      {#each draft[sel].buttons as b, i (i)}
        <li class="row">
          <label class="field">Etiqueta <input bind:value={b.label} /></label>
          <label class="field">Envía
            <select bind:value={b.snippet}>
              <option value="">Texto propio</option>
              {#each snippetNames as n (n)}<option value={n}>{n}</option>{/each}
              {#if b.snippet && !snippetNames.includes(b.snippet)}<option value={b.snippet}>{b.snippet} (no existe)</option>{/if}
            </select>
          </label>
          {#if b.snippet === ""}
            <label class="field grow">Texto
              <input bind:value={b.text} placeholder="ls -la" autocomplete="off" spellcheck="false" aria-describedby="bbe-esc" />
            </label>
          {/if}
          <label class="check"><input type="checkbox" bind:checked={b.newline} /> Enter</label>
          <div class="ctl">
            <button class="icon-btn" onclick={() => move(i, i - 1)} disabled={i === 0} title="Subir" aria-label="Subir botón"><Icon name="up" /></button>
            <button class="icon-btn" onclick={() => move(i, i + 1)} disabled={i === draft[sel].buttons.length - 1} title="Bajar" aria-label="Bajar botón"><span class="flip"><Icon name="up" /></span></button>
            <button class="icon-btn danger-hover" onclick={() => removeButton(i)} title="Quitar botón" aria-label="Quitar botón"><Icon name="trash" /></button>
          </div>
        </li>
      {:else}
        <li class="dim">Sin botones. Añade uno y elige un snippet o escribe su texto.</li>
      {/each}
    </ul>
    <p id="bbe-esc" class="dim">En el texto propio: <code>\r</code> Enter, <code>\t</code> tabulador, <code>\e</code> Esc, <code>\x03</code> Ctrl+C (cualquier byte con <code>\xHH</code>), <code>\\</code> barra invertida.</p>
    <div>
      <button onclick={addButton}><Icon name="plus" />Añadir botón</button>
    </div>
  {:else}
    <p class="dim">Sin barras todavía. Crea una con «Nueva barra».</p>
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
