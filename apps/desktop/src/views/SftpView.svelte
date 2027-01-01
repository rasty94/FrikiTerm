<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { t } from "../lib/i18n.svelte";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import FilePane, { type DragPayload } from "../components/FilePane.svelte";
  import TransferQueue from "../components/TransferQueue.svelte";
  import ContextMenu, { type MenuItem } from "../components/ContextMenu.svelte";
  import Icon from "../components/Icon.svelte";
  import {
    connClose,
    connOpen,
    fsList,
    fsMkdir,
    fsRemove,
    fsRename,
    localPickRoot,
    localRoot,
    pickUploadFiles,
    sftpHome,
    sftpOpen,
    xferEnqueue,
    xferUploadPaths,
  } from "../lib/api";
  import { errorMessage } from "../lib/errors";
  import { addConn, dropConnSftp, queueJobs, removeConn, sessions, setConnSftp } from "../lib/sessions.svelte";
  import { app, askConfirm } from "../lib/state.svelte";
  import type { ConnId, EntryDto, FsRef } from "../lib/types";
  import { clashes, dropPoint, isDir, joinPath, pickLocalHint, rootLabel, type SortKey, type SortState } from "../lib/sftp-logic";
  import { isAndroid, isWindows } from "../lib/shortcuts";

  type Side = "local" | "remote";
  interface Pane {
    fs: FsRef | null;
    path: string;
    entries: EntryDto[];
    loading: boolean;
    error: string | null;
    sort: SortState;
    selected: string | null;
  }
  type Op = { kind: "mkdir" } | { kind: "rename"; entry: EntryDto } | { kind: "delete"; entry: EntryDto };

  const newPane = (): Pane => ({
    fs: null,
    path: "/",
    entries: [],
    loading: false,
    error: null,
    sort: { key: "name", dir: "asc" },
    selected: null,
  });

  let local = $state<Pane>(newPane());
  let remote = $state<Pane>(newPane());
  let activeConn = $state<ConnId | null>(null);
  let hostName = $state("");
  let topError = $state<string | null>(null);
  let busy = $state(false);
  let op = $state<{ side: Side; op: Op } | null>(null);
  let opName = $state("");
  let remoteEl = $state<HTMLElement>();
  /** Panel resaltado como destino del arrastre en curso. */
  let over = $state<Side | null>(null);
  let menu = $state<{ x: number; y: number; side: Side; entry: EntryDto | null } | null>(null);

  const fileHosts = $derived(app.hosts.filter((h) => h.protocol === "ssh" || h.protocol === "ftp"));
  /** Nombre de la raíz local; su ruta (`local.path`) es relativa a ella ("" = la raíz). */
  const localName = $derived(local.fs?.kind === "local" ? rootLabel(local.fs.root) : t("sftp.local"));
  /** En Android no se elige carpeta local: el panel trabaja en el directorio de la app (`local_root`). */
  const pickHint = $derived(pickLocalHint(isAndroid(), local.fs?.kind === "local" ? local.fs.root : t("sftp.appDir")));
  /** En Android el selector da `content://`, no rutas: allí se sube desde el panel local. */
  const canPick = !isAndroid();
  const activeInfo = $derived(sessions.conns.find((c) => c.id === activeConn) ?? null);
  /** Valor del selector del panel remoto: "c:<id>" conexión abierta, "h:<nombre>" host guardado. */
  const remoteValue = $derived(activeConn !== null ? `c:${activeConn}` : "");

  async function pickRemote(el: HTMLSelectElement) {
    const v = el.value;
    if (v.startsWith("c:")) await selectConn(Number(v.slice(2)));
    else if (v.startsWith("h:")) {
      hostName = v.slice(2);
      await connectHost();
    }
    el.value = remoteValue; // refleja el estado real si la conexión falla
  }

  function paneOf(side: Side): Pane {
    return side === "local" ? local : remote;
  }

  function selectedEntry(p: Pane): EntryDto | null {
    return p.entries.find((e) => e.path === p.selected) ?? null;
  }

  async function load(p: Pane) {
    if (!p.fs) return;
    p.loading = true;
    p.error = null;
    const path = p.path;
    try {
      const list = await fsList(p.fs, path);
      if (p.path !== path) return; // Se ha navegado a otra carpeta mientras tanto.
      // LocalFs devuelve "./nombre"; el panel local trabaja con rutas relativas a su raíz.
      p.entries = p.fs.kind === "local" ? list.map((e) => ({ ...e, path: joinPath(p.path, e.name) })) : list;
    } catch (e) {
      p.entries = [];
      p.error = errorMessage(e);
    } finally {
      p.loading = false;
    }
  }

  function navigate(p: Pane, path: string) {
    p.path = path;
    p.selected = null;
    void load(p);
  }

  /** Entra en una carpeta, también a través de un enlace. */
  function openEntry(p: Pane, entry: EntryDto) {
    topError = null;
    if (isDir(entry)) navigate(p, entry.path);
    else if (entry.kind === "symlink" && !entry.target) topError = t(p === local ? "sftp.badLinkLocal" : "sftp.badLink", { name: entry.name });
  }

  async function initLocal() {
    try {
      const root = await localRoot();
      local.fs = { kind: "local", root };
      local.path = "";
      await load(local);
    } catch (e) {
      local.error = errorMessage(e);
    }
  }

  async function pickLocalRoot() {
    try {
      const root = await localPickRoot();
      if (!root) return;
      local.fs = { kind: "local", root };
      local.path = "";
      local.selected = null;
      await load(local);
    } catch (e) {
      topError = errorMessage(e);
    }
  }

  async function connectHost() {
    if (!hostName) return;
    topError = null;
    busy = true;
    try {
      const id = await connOpen(hostName);
      addConn(id, hostName, app.hosts.some((h) => h.name === hostName && h.protocol === "ftp"));
      await selectConn(id);
    } catch (e) {
      topError = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  async function selectConn(id: ConnId) {
    topError = null;
    activeConn = id;
    const info = sessions.conns.find((c) => c.id === id);
    if (!info) return;
    try {
      if (info.sftp === null) setConnSftp(id, await sftpOpen(id));
      const sftp = sessions.conns.find((c) => c.id === id)?.sftp;
      if (sftp == null) return;
      remote.fs = { kind: "remote", sftp };
      remote.path = await sftpHome(sftp);
      remote.selected = null;
      await load(remote);
    } catch (e) {
      remote.fs = null;
      remote.entries = [];
      topError = errorMessage(e);
    }
  }

  async function disconnect() {
    if (activeConn === null) return;
    const id = activeConn;
    try {
      if (await connClose(id)) removeConn(id);
      else dropConnSftp(id);
    } catch (e) {
      topError = errorMessage(e);
      return;
    }
    activeConn = null;
    remote = newPane();
  }

  function fileName(path: string): string {
    return path.split(/[\\/]/).pop() ?? path;
  }

  async function enqueue(jobs: { direction: "upload" | "download"; src: string; dst: string; recursive: boolean; name: string }[]) {
    const sftp = activeInfo?.sftp;
    if (sftp == null || !local.fs || local.fs.kind !== "local") {
      topError = t("sftp.needConnAndFolder");
      return;
    }
    topError = null;
    try {
      const ids = await xferEnqueue(
        sftp,
        local.fs.root,
        jobs.map(({ name: _n, ...j }) => j),
      );
      queueJobs(sftp, ids, jobs.map((j) => j.name));
    } catch (e) {
      topError = errorMessage(e);
    }
  }

  /** Pregunta antes de pisar algo en `dir`. Lista de nuevo: el panel puede estar desfasado. */
  async function overwriteOk(fs: FsRef, dir: string, names: string[], renaming?: string): Promise<boolean> {
    const existing = (await fsList(fs, dir)).map((e) => e.name).filter((n) => n !== renaming);
    const hit = clashes(existing, names, fs.kind === "local");
    return hit.length === 0 || askConfirm(t("sftp.overwrite", { names: hit.slice(0, 10).join(", ") + (hit.length > 10 ? "…" : "") }), t("sftp.overwriteOk"));
  }

  /** Pasa una entrada al otro panel: de local a remoto es subida, de remoto a local es descarga. */
  async function transfer(src: DragPayload) {
    const up = src.side === "local";
    const { fs, path } = up ? remote : local;
    if (!fs) return void (topError = t("sftp.needConnAndFolder"));
    const dst = joinPath(path, src.name);
    try {
      if (!(await overwriteOk(fs, path, [src.name]))) return;
    } catch (e) {
      return void (topError = errorMessage(e));
    }
    await enqueue([{ direction: up ? "upload" : "download", src: src.path, dst, recursive: src.dir, name: src.name }]);
  }

  async function pickAndUpload() {
    try {
      const paths = await pickUploadFiles();
      if (paths.length > 0) await uploadOsPaths(paths);
    } catch (e) {
      topError = errorMessage(e);
    }
  }

  // Al terminar una transferencia, los paneles enseñan lo que ha llegado.
  const finished = $derived(sessions.jobs.filter((j) => j.status === "done").length);
  let seen = untrack(() => finished);
  let refresh: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    if (finished > seen) {
      clearTimeout(refresh); // Muchos ficheros seguidos: un solo refresco.
      refresh = setTimeout(() => void Promise.all([load(local), load(remote)]), 250);
    }
    seen = finished;
  });

  function menuItems(side: Side, entry: EntryDto | null): MenuItem[] {
    const items: MenuItem[] = [];
    if (entry && remote.fs) {
      items.push({ label: t(side === "local" ? "sftp.upload" : "sftp.download"), icon: side === "local" ? "upload" : "download", run: () => transfer({ side, name: entry.name, path: entry.path, dir: isDir(entry) }) });
    }
    if (side === "remote" && canPick) items.push({ label: t("sftp.uploadFiles"), icon: "upload", run: () => void pickAndUpload() });
    items.push({ label: t("sftp.reload"), icon: "refresh", run: () => void load(paneOf(side)) });
    items.push({ label: t("sftp.newFolder"), icon: "folderPlus", run: () => openOp(side, { kind: "mkdir" }) });
    if (entry) {
      items.push({ label: t("sftp.rename"), icon: "pencil", run: () => openOp(side, { kind: "rename", entry }) });
      items.push({ label: t("sftp.delete"), icon: "trash", danger: true, run: () => openOp(side, { kind: "delete", entry }) });
    }
    return items;
  }

  function openMenu(e: MouseEvent, side: Side, entry: EntryDto | null) {
    e.preventDefault();
    if (paneOf(side).fs) menu = { x: e.clientX, y: e.clientY, side, entry };
  }

  async function uploadOsPaths(paths: string[]) {
    const sftp = activeInfo?.sftp;
    if (sftp == null) {
      topError = t("sftp.needConn");
      return;
    }
    topError = null;
    const { fs, path } = remote;
    if (!fs) return;
    try {
      if (!(await overwriteOk(fs, path, paths.map(fileName)))) return;
      const ids = await xferUploadPaths(sftp, paths, path);
      queueJobs(sftp, ids, paths.map(fileName));
    } catch (e) {
      topError = errorMessage(e);
    }
  }

  function insideRemote(x: number, y: number): boolean {
    if (!remoteEl) return false;
    const r = remoteEl.getBoundingClientRect();
    const p = dropPoint({ x, y }, window.devicePixelRatio, isWindows());
    return p.x >= r.left && p.x <= r.right && p.y >= r.top && p.y <= r.bottom;
  }

  onMount(() => {
    void initLocal();
    // «Abrir SFTP» desde el menú de un host.
    if (app.sftpHost) {
      hostName = app.sftpHost;
      app.sftpHost = null;
      void connectHost();
    }
    let unlisten: (() => void) | undefined;
    // Fuera de Tauri (vite en navegador) no hay webview nativo: se ignora.
    getCurrentWebview()
      .onDragDropEvent((ev) => {
        const p = ev.payload;
        if (p.type === "enter" || p.type === "over") {
          over = insideRemote(p.position.x, p.position.y) ? "remote" : null;
        } else if (p.type === "drop") {
          const hit = insideRemote(p.position.x, p.position.y);
          over = null;
          if (hit && p.paths.length > 0) void uploadOsPaths(p.paths);
        } else {
          over = null;
        }
      })
      .then((u) => (unlisten = u))
      .catch(() => {});
    return () => unlisten?.();
  });

  function openOp(side: Side, o: Op) {
    opName = o.kind === "rename" ? o.entry.name : "";
    op = { side, op: o };
  }

  async function runOp() {
    if (!op) return;
    const { side, op: o } = op;
    const p = paneOf(side);
    if (!p.fs) return;
    busy = true;
    try {
      if (o.kind === "mkdir") {
        if (!opName.trim()) return;
        await fsMkdir(p.fs, joinPath(p.path, opName.trim()));
      } else if (o.kind === "rename") {
        if (!opName.trim()) return;
        if (!(await overwriteOk(p.fs, p.path, [opName.trim()], o.entry.name))) return;
        await fsRename(p.fs, o.entry.path, joinPath(p.path, opName.trim()));
      } else {
        await fsRemove(p.fs, o.entry.path, o.entry.kind === "dir");
      }
      op = null;
      p.selected = null;
      await load(p);
    } catch (e) {
      topError = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  function setSort(side: Side, key: SortKey) {
    const p = paneOf(side);
    p.sort = p.sort.key === key ? { key, dir: p.sort.dir === "asc" ? "desc" : "asc" } : { key, dir: "asc" };
  }

  const opTitle = $derived(
    op === null
      ? ""
      : op.op.kind === "mkdir"
        ? t("sftp.newFolder")
        : op.op.kind === "rename"
          ? t("sftp.renameTitle", { name: op.op.entry.name })
          : t("sftp.deleteTitle", { name: op.op.entry.name }),
  );
</script>

{#snippet fileOps(side: Side)}
  {@const p = paneOf(side)}
  {@const sel = selectedEntry(p)}
  {@const label = t(side === "local" ? "sftp.upload" : "sftp.download")}
  <button class="icon-btn" title={t("sftp.reload")} aria-label={t("sftp.reload")} onclick={() => void load(p)} disabled={!p.fs || p.loading}><Icon name="refresh" /></button>
  {#if side === "remote" && canPick}
    <button class="icon-btn" title={t("sftp.uploadFiles")} aria-label={t("sftp.uploadFiles")} onclick={pickAndUpload} disabled={!p.fs}><Icon name="upload" /></button>
  {/if}
  <button class="icon-btn" title={label} aria-label={label} onclick={() => sel && transfer({ side, name: sel.name, path: sel.path, dir: isDir(sel) })} disabled={!sel || !remote.fs}><Icon name={side === "local" ? "upload" : "download"} /></button>
  <button class="icon-btn" title={t("sftp.newFolder")} aria-label={t("sftp.newFolder")} onclick={() => openOp(side, { kind: "mkdir" })} disabled={!p.fs}><Icon name="folderPlus" /></button>
  <button class="icon-btn" title={t("sftp.rename")} aria-label={t("sftp.rename")} onclick={() => sel && openOp(side, { kind: "rename", entry: sel })} disabled={!sel}><Icon name="pencil" /></button>
  <button class="icon-btn danger-hover" title={t("sftp.delete")} aria-label={t("sftp.delete")} onclick={() => sel && openOp(side, { kind: "delete", entry: sel })} disabled={!sel}><Icon name="trash" /></button>
{/snippet}

{#snippet noConn()}
  <div class="empty-state">
    <span class="ico"><Icon name={busy ? "refresh" : "server"} size={20} /></span>
    <h3>{busy ? t("sftp.connectingTo", { host: hostName }) : t("sftp.noRemote")}</h3>
    <p>
      {fileHosts.length || sessions.conns.length
        ? t("sftp.pickHost")
        : t("sftp.noHosts")}
    </p>
  </div>
{/snippet}

<section class="sftp">
  {#if topError}
    <p class="alert" role="alert"><Icon name="alert" />{topError}</p>
  {/if}

  <div class="panes">
    <FilePane
      side="local"
      title={t("sftp.local")}
      path={local.path}
      rootName={localName}
      note={pickHint ?? undefined}
      entries={local.entries}
      loading={local.loading}
      error={local.error}
      sort={local.sort}
      selected={local.selected}
      dropHighlight={over === "local"}
      onnavigate={(path) => navigate(local, path)}
      onopen={(entry) => openEntry(local, entry)}
      onsort={(key) => setSort("local", key)}
      onselect={(path) => (local.selected = path)}
      ontransfer={transfer}
      ondragover={(s) => (over = s)}
      onmenu={(e, entry) => openMenu(e, "local", entry)}
    >
      {#snippet headerExtra()}
        <button class="icon-btn" title={pickHint ?? t("sftp.pickFolderTitle")} aria-label={t("sftp.pickFolder")} onclick={pickLocalRoot} disabled={pickHint !== null}><Icon name="folder" /></button>
        <span class="vsep" aria-hidden="true"></span>
        {@render fileOps("local")}
      {/snippet}
    </FilePane>

    <FilePane
      side="remote"
      title={activeInfo ? t("sftp.remoteHost", { host: activeInfo.host }) : t("sftp.remote")}
      path={remote.path}
      entries={remote.entries}
      loading={remote.loading}
      error={remote.error}
      sort={remote.sort}
      selected={remote.selected}
      dropHighlight={over === "remote"}
      placeholder={remote.fs ? undefined : noConn}
      bind:rootEl={remoteEl}
      onnavigate={(path) => navigate(remote, path)}
      onopen={(entry) => openEntry(remote, entry)}
      onsort={(key) => setSort("remote", key)}
      onselect={(path) => (remote.selected = path)}
      ontransfer={transfer}
      ondragover={(s) => (over = s)}
      onmenu={(e, entry) => openMenu(e, "remote", entry)}
    >
      {#snippet heading()}
        <span class="host-pick">
          <span class="dot {activeInfo ? 'open' : busy ? 'connecting' : 'closed'}" aria-hidden="true"></span>
          <select aria-label={t("sftp.remoteHostLabel")} value={remoteValue} disabled={busy} onchange={(e) => void pickRemote(e.currentTarget)}>
            <option value="" disabled>{t(busy ? "sftp.connecting" : "sftp.pickHostOption")}</option>
            {#if sessions.conns.length}
              <optgroup label={t("sftp.openConns")}>
                {#each sessions.conns as c (c.id)}<option value="c:{c.id}">{c.host}</option>{/each}
              </optgroup>
            {/if}
            <optgroup label={t("sftp.savedHosts")}>
              {#each fileHosts as h (h.name)}<option value="h:{h.name}">{h.name}</option>{/each}
            </optgroup>
          </select>
        </span>
      {/snippet}
      {#snippet headerExtra()}
        {@render fileOps("remote")}
        <span class="vsep" aria-hidden="true"></span>
        <button class="icon-btn danger-hover" title={t("sftp.disconnect")} aria-label={t("sftp.disconnect")} onclick={disconnect} disabled={activeConn === null}><Icon name="power" /></button>
      {/snippet}
    </FilePane>
  </div>

  <TransferQueue />

  {#if menu}
    <ContextMenu x={menu.x} y={menu.y} items={menuItems(menu.side, menu.entry)} onclose={() => (menu = null)} />
  {/if}

  {#if op}
    <button class="scrim" aria-label={t("sftp.close")} onclick={() => (op = null)}></button>
    <div class="dialog" role="dialog" aria-label={opTitle}>
      <form onsubmit={(e) => { e.preventDefault(); void runOp(); }}>
        <h3>{opTitle}</h3>
        {#if op.op.kind !== "delete"}
          <!-- svelte-ignore a11y_autofocus -->
          <input bind:value={opName} placeholder={t("sftp.name")} aria-label={t("sftp.name")} autofocus />
        {:else}
          <p>{t("sftp.irreversible")}</p>
        {/if}
        <div class="actions">
          <button type="button" onclick={() => (op = null)}>{t("sftp.cancel")}</button>
          <button type="submit" class={op.op.kind === "delete" ? "danger" : "primary"} disabled={busy}>
            {t(op.op.kind === "delete" ? "sftp.delete" : "sftp.ok")}
          </button>
        </div>
      </form>
    </div>
  {/if}
</section>

<style>
  .sftp { display: flex; flex-direction: column; gap: 12px; height: 100%; min-height: 0; }
  .panes { flex: 1; min-height: 0; display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  .vsep { width: 1px; height: 16px; background: var(--border); margin: 0 4px; }
  .host-pick { position: relative; display: flex; align-items: center; flex: 1; min-width: 0; max-width: 260px; }
  .host-pick .dot { position: absolute; left: 10px; pointer-events: none; }
  .host-pick select { width: 100%; height: 30px; padding-left: 24px; font-weight: 600; background-color: var(--bg-input); }
  .scrim { position: fixed; inset: 0; height: auto; border: 0; border-radius: 0; background: var(--scrim); z-index: var(--z-modal); cursor: default; }
  .scrim:hover:not(:disabled) { background: var(--scrim); }
  .dialog { position: fixed; top: 28%; left: 50%; transform: translateX(-50%); z-index: calc(var(--z-modal) + 1); background: var(--bg-raised); border: 1px solid var(--border-strong); border-radius: 12px; padding: 20px; width: min(360px, calc(100vw - 32px)); box-sizing: border-box; box-shadow: var(--shadow-3); }
  .dialog form { display: flex; flex-direction: column; gap: 14px; }
  .dialog h3 { font-size: 15px; overflow-wrap: anywhere; }
  .dialog p { margin: 0; color: var(--fg-dim); }
  .dialog .actions { display: flex; justify-content: flex-end; gap: 8px; }
  /* En una columna, local y remoto se reparten la altura y cada tabla hace scroll dentro. */
  @media (max-width: 720px) { .panes { grid-template-columns: 1fr; grid-template-rows: minmax(0, 1fr) minmax(0, 1fr); } }
</style>
