<script lang="ts" module>
  export interface DragPayload {
    side: "local" | "remote";
    name: string;
    path: string;
    /** Carpeta, o enlace a una carpeta. */
    dir: boolean;
  }
</script>

<script lang="ts">
  import type { EntryDto, EntryKind } from "../lib/types";
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n.svelte";
  import { breadcrumb, formatMtime, formatSize, isDir, parentPath, relBreadcrumb, relParent, sortEntries, type SortKey, type SortState } from "../lib/sftp-logic";

  interface Props {
    side: "local" | "remote";
    title: string;
    path: string;
    entries: EntryDto[];
    loading: boolean;
    error: string | null;
    sort: SortState;
    selected: string | null;
    /** Resaltado mientras se arrastra un fichero del sistema sobre este panel. */
    dropHighlight?: boolean;
    rootEl?: HTMLElement;
    /** Si se da, `path` es relativa a una raíz con este nombre ("" = la raíz). */
    rootName?: string;
    headerExtra?: import("svelte").Snippet;
    /** Texto secundario bajo la cabecera (visible también en táctil, donde no hay `title`). */
    note?: string;
    /** Sustituye al título visible (p. ej. el selector de host del panel remoto). */
    heading?: import("svelte").Snippet;
    /** Si se da, ocupa el lugar de la tabla (estado sin conexión). */
    placeholder?: import("svelte").Snippet;
    onnavigate: (path: string) => void;
    /** Doble clic o Intro sobre una entrada. */
    onopen: (entry: EntryDto) => void;
    onsort: (key: SortKey) => void;
    onselect: (path: string) => void;
    /** Una fila de este panel se ha soltado sobre el otro. */
    ontransfer: (src: DragPayload) => void;
    /** Panel que recibiría la fila que se está arrastrando. */
    ondragover: (side: "local" | "remote" | null) => void;
    /** Clic derecho: sobre una fila o, con `null`, en el hueco de la tabla. */
    onmenu: (e: MouseEvent, entry: EntryDto | null) => void;
  }

  let {
    side,
    title,
    path,
    entries,
    loading,
    error,
    sort,
    selected,
    dropHighlight = false,
    rootEl = $bindable(),
    rootName,
    headerExtra,
    note,
    heading,
    placeholder,
    onnavigate,
    onopen,
    onsort,
    onselect,
    ontransfer,
    ondragover,
    onmenu,
  }: Props = $props();

  const sorted = $derived(sortEntries(entries, sort));
  const relative = $derived(rootName !== undefined);
  const crumbs = $derived(relative ? relBreadcrumb(rootName ?? "", path) : breadcrumb(path));
  const atTop = $derived(relative ? path === "" : path === "/");


  // Con eventos de puntero y no con HTML5 DnD: Tauri captura los arrastres nativos (para recibir
  // ficheros del sistema) y a la página no le llegan los suyos.
  let press: { x: number; y: number; src: DragPayload } | null = null;
  let dragging = $state(false);

  function onRowDown(e: PointerEvent, entry: EntryDto) {
    if (e.button !== 0 || e.pointerType === "touch") return;
    press = { x: e.clientX, y: e.clientY, src: { side, name: entry.name, path: entry.path, dir: isDir(entry) } };
  }

  /** El otro panel, si el puntero está encima. */
  function otherAt(e: PointerEvent): "local" | "remote" | null {
    const s = document.elementFromPoint(e.clientX, e.clientY)?.closest<HTMLElement>("[data-side]")?.dataset.side;
    return (s === "local" || s === "remote") && s !== side ? s : null;
  }

  function onMove(e: PointerEvent) {
    if (!press) return;
    if (!dragging && Math.hypot(e.clientX - press.x, e.clientY - press.y) < 6) return;
    dragging = true;
    ondragover(otherAt(e));
  }

  function endDrag(e?: PointerEvent) {
    const src = dragging ? press?.src : undefined;
    press = null;
    if (!dragging) return;
    dragging = false;
    ondragover(null);
    if (src && e && otherAt(e)) ontransfer(src);
  }

  function formatKind(kind: EntryKind): string {
    return t(kind === "dir" ? "cmpFilePane.kindDir" : kind === "symlink" ? "cmpFilePane.kindLink" : kind === "other" ? "cmpFilePane.kindOther" : "cmpFilePane.kindFile");
  }
</script>

{#snippet th(key: SortKey, label: string, cls = "")}
  <th class={cls} aria-sort={sort.key === key ? (sort.dir === "asc" ? "ascending" : "descending") : undefined}>
    <button class="sort" class:on={sort.key === key} onclick={() => onsort(key)}>
      {label}<span class="arrow"><Icon name={sort.key === key && sort.dir === "desc" ? "chevronDown" : "chevronUp"} size={12} /></span>
    </button>
  </th>
{/snippet}

<svelte:window onpointermove={onMove} onpointerup={endDrag} onpointercancel={() => endDrag()} onkeydown={(e) => e.key === "Escape" && endDrag()} />

<section
  class="pane panel"
  class:drop={dropHighlight}
  class:dragging
  data-side={side}
  bind:this={rootEl}
  aria-label={title}
>
  <header class="panel-head">
    {#if heading}{@render heading()}{:else}<span class="title"><Icon name="monitor" size={15} />{title}</span>{/if}
    <div class="extra">{@render headerExtra?.()}</div>
  </header>
  {#if note}<p class="note">{note}</p>{/if}

  {#if placeholder}
    {@render placeholder()}
  {:else}
    <nav class="crumbs" aria-label={t("cmpFilePane.path")}>
      <button class="icon-btn up" title={t("cmpFilePane.parent")} aria-label={t("cmpFilePane.parent")} onclick={() => onnavigate(relative ? relParent(path) : parentPath(path))} disabled={atTop}><Icon name="up" size={15} /></button>
      <div class="trail">
        {#each crumbs as c, i (c.path)}
          {#if i > 0 && crumbs[i - 1].label !== "/"}<span class="sep" aria-hidden="true">/</span>{/if}
          <button class="crumb" class:last={i === crumbs.length - 1} onclick={() => onnavigate(c.path)}>{c.label}</button>
        {/each}
      </div>
    </nav>

    {#if error}
      <p class="alert"><Icon name="alert" size={15} />{error}</p>
    {/if}

    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="table-wrap" oncontextmenu={(e) => onmenu(e, null)}>
      <table class="table">
        <thead>
          <tr>
            {@render th("name", t("cmpFilePane.name"))}
            {@render th("size", t("cmpFilePane.size"), "num size")}
            {@render th("mtime", t("cmpFilePane.modified"), "date")}
          </tr>
        </thead>
        <tbody>
          {#each sorted as entry (entry.path)}
            <tr
              class:selected={selected === entry.path}
              onpointerdown={(e) => onRowDown(e, entry)}
              oncontextmenu={(e) => { e.stopPropagation(); onselect(entry.path); onmenu(e, entry); }}
              onclick={() => onselect(entry.path)}
              ondblclick={() => onopen(entry)}
              onkeydown={(e) => {
                if (e.key === "Enter") onopen(entry);
              }}
              tabindex="0"
              title={entry.target ? `${formatKind(entry.kind)} → ${formatKind(entry.target)}` : formatKind(entry.kind)}
            >
              <td class="name"><div class="cellf">
                <span class="ico {isDir(entry) ? 'dir' : entry.kind}"><Icon name={isDir(entry) ? "folder" : entry.kind === "symlink" && !entry.target ? "link" : "file"} size={16} /></span>
                <span class="fname">{entry.name}</span>
                {#if entry.kind === "symlink" && entry.target}<span class="lnk"><Icon name="link" size={12} /></span>{/if}
              </div></td>
              <td class="num">{isDir(entry) ? "—" : formatSize(entry.size)}</td>
              <td class="date">{formatMtime(entry.mtime)}</td>
            </tr>
          {:else}
            <tr class="none"><td colspan="3" class="empty">{loading ? t("cmpFilePane.loading") : error ? "" : t("cmpFilePane.empty")}</td></tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</section>

<style>
  .pane { display: flex; flex-direction: column; min-width: 0; min-height: 0; overflow: hidden; transition: box-shadow 120ms var(--ease-out); }
  .pane.drop { box-shadow: inset 0 0 0 2px var(--accent); background: var(--accent-soft); }
  .pane tbody tr { user-select: none; -webkit-user-select: none; }
  .pane.dragging, .pane.dragging :global(*) { cursor: grabbing; }
  .panel-head { padding: 0 8px 0 14px; gap: 10px; }
  .title { display: flex; align-items: center; gap: 8px; font-weight: 600; color: var(--fg); }
  .title :global(svg) { color: var(--fg-dim); }
  .extra { display: flex; gap: 2px; margin-left: auto; align-items: center; }
  .note { margin: 0; padding: 4px 14px 0; font-size: 12px; color: var(--fg-dim); }
  .lnk { display: flex; flex: none; color: var(--fg-faint); }
  .crumbs { display: flex; align-items: center; gap: 6px; padding: 6px 10px 6px 6px; border-bottom: 1px solid var(--border); }
  .up { width: 26px; height: 26px; }
  .trail {
    flex: 1; min-width: 0; display: flex; align-items: center; overflow-x: auto; scrollbar-width: none;
    height: 26px; padding: 0 4px; border-radius: var(--r-sm); background: var(--bg-input); border: 1px solid var(--border);
    font-family: var(--font-mono); font-size: 12px;
  }
  .crumb { height: 20px; padding: 0 2px; border: 0; background: none; border-radius: 4px; font: inherit; color: var(--fg-dim); }
  .crumb:hover:not(:disabled) { background: var(--bg-hover); color: var(--fg); }
  .crumb.last { color: var(--fg); font-weight: 600; }
  .sep { color: var(--fg-faint); padding: 0 1px; }
  .alert { margin: 8px 10px 0; }
  .table-wrap { flex: 1; overflow: auto; min-height: 0; }
  th { padding: 0; }
  th.size { width: 84px; }
  th.date { width: 150px; }
  .sort { width: 100%; height: 30px; justify-content: flex-start; gap: 3px; padding: 0 12px; border: 0; border-radius: 0; background: none; font: inherit; font-weight: 500; color: var(--fg-dim); }
  th.num .sort { justify-content: flex-end; }
  .sort:hover:not(:disabled) { background: var(--bg-hover); color: var(--fg); }
  .sort.on { color: var(--fg); }
  .arrow { display: flex; opacity: 0; }
  .sort.on .arrow { opacity: 1; }
  .sort:hover .arrow { opacity: 0.5; }
  .sort.on:hover .arrow { opacity: 1; }
  td { height: 30px; border-bottom: 0; white-space: nowrap; }
  tbody tr { cursor: default; }
  tbody tr:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  tbody tr.selected, tbody tr.selected:hover { background: var(--accent-soft); }
  tbody tr.selected .fname { color: var(--accent); font-weight: 500; }
  tbody tr.none:hover { background: none; }
  td.name { max-width: 0; width: 100%; }
  .cellf { display: flex; align-items: center; gap: 9px; min-width: 0; }
  .fname { overflow: hidden; text-overflow: ellipsis; }
  .ico { display: flex; color: var(--fg-faint); }
  .ico.dir { color: var(--accent); }
  .ico.dir :global(svg) { fill: var(--accent-soft); }
  td.num { color: var(--fg-dim); font-size: 12px; }
  td.date { color: var(--fg-dim); font-size: 12px; font-variant-numeric: tabular-nums; }
  .empty { color: var(--fg-faint); text-align: center; height: 80px; }
</style>
