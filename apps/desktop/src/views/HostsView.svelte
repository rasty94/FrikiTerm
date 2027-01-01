<script lang="ts">
  import { onMount } from "svelte";
  import { hostCheck, hostDelete, hostSave, hostWake, hostsImport, hostsImportSshConfig, hostsMeta, hostKeysSaved, hostKeysForget } from "../lib/api";
  import type { SessionConfig } from "../lib/types";
  import { navTarget, recentHosts, sortHosts, type MetaMap, type SortMode, type ViewMode } from "../lib/hostMeta";
  import { t } from "../lib/i18n.svelte";
  import { app, askConfirm, fetchHosts, openTab, toast } from "../lib/state.svelte";
  import { errMsg } from "../lib/session";
  import { buildFolderTree, hostsInFolder } from "../lib/folderTree";
  import { filterHosts } from "../lib/search";
  import { sshCommand } from "../lib/host-tools";
  import FolderTree from "../components/FolderTree.svelte";
  import HostRow from "../components/HostRow.svelte";
  import HostCard from "../components/HostCard.svelte";
  import KeyInstallModal from "../components/KeyInstallModal.svelte";
  import HostForm from "../components/HostForm.svelte";
  import SearchBox from "../components/SearchBox.svelte";
  import ContextMenu, { type MenuItem } from "../components/ContextMenu.svelte";
  import Icon from "../components/Icon.svelte";
  import { isAndroid } from "../lib/shortcuts";

  const android = isAndroid();

  let folder = $state<string | null>(null);
  let query = $state("");
  let editor = $state<{ host: SessionConfig | null } | null>(null);
  let menu = $state<{ x: number; y: number; host: SessionConfig } | null>(null);
  let installFor = $state<string | null>(null);
  let loaded = $state(false);
  let meta = $state<MetaMap>({});
  let searchEl = $state<HTMLInputElement>();
  let itemsEl = $state<HTMLElement>();

  // Preferencias de vista: por usuario, en localStorage (puede no estar disponible).
  function pref<T extends string>(key: string, ok: readonly T[], def: T): T {
    try {
      const v = localStorage.getItem(key) as T | null;
      return v && ok.includes(v) ? v : def;
    } catch {
      return def;
    }
  }
  let view = $state<ViewMode>(pref("friki.hostsView", ["list", "grid"], "list"));
  let sort = $state<SortMode>(pref("friki.hostsSort", ["name", "recent"], "name"));
  $effect(() => {
    try {
      localStorage.setItem("friki.hostsView", view);
      localStorage.setItem("friki.hostsSort", sort);
    } catch {
      /* sin almacenamiento: la preferencia vale solo esta sesión */
    }
  });

  const tree = $derived(buildFolderTree(app.hosts));
  const folders = $derived(
    [...new Set(app.hosts.map((h) => h.folder).filter(Boolean))].sort(),
  );
  const visible = $derived(sortHosts(filterHosts(hostsInFolder(app.hosts, folder), query), meta, sort));
  // "Recientes" solo en la vista completa y sin filtrar: es un atajo, no un resultado de búsqueda.
  const recents = $derived(folder === null && !query.trim() ? recentHosts(app.hosts, meta) : []);

  async function refresh() {
    try {
      app.hosts = await fetchHosts();
    } catch (e) {
      toast(errMsg(e));
    }
    try {
      meta = await hostsMeta();
    } catch {
      /* los metadatos son opcionales */
    }
    loaded = true;
  }

  const connect = (h: SessionConfig) => openTab({ kind: "saved", name: h.name }, h.name);

  function onkeydown(e: KeyboardEvent) {
    const t = e.target as HTMLElement | null;
    const typing = !!t && (t.matches("input, textarea, select") || t.isContentEditable);
    if (e.key === "/" && !typing && !e.metaKey && !e.ctrlKey && !e.altKey) {
      e.preventDefault();
      searchEl?.focus();
      return;
    }
    if (editor || installFor || menu || !itemsEl) return;
    const items = [...itemsEl.querySelectorAll<HTMLElement>("[data-nav]")];
    const i = items.indexOf(document.activeElement as HTMLElement);
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "e" && i >= 0) {
      e.preventDefault();
      const h = app.hosts.find((x) => x.name === items[i].dataset.name);
      if (h) editor = { host: h };
      return;
    }
    const arrow = ["ArrowDown", "ArrowUp", "Home", "End", ...(view === "grid" ? ["ArrowLeft", "ArrowRight"] : [])];
    // Desde el buscador, ↓ salta al primer host.
    const fromSearch = t === searchEl && e.key === "ArrowDown";
    if (!arrow.includes(e.key) || e.metaKey || e.ctrlKey || e.altKey || (typing && !fromSearch)) return;
    const rects = items.map((el) => {
      const r = el.getBoundingClientRect();
      return { left: r.left, top: r.top };
    });
    const to = navTarget(e.key, fromSearch ? -1 : i, rects, view === "grid");
    if (to >= 0) {
      e.preventDefault();
      items[to].focus();
      items[to].scrollIntoView?.({ block: "nearest" });
    }
  }

  function openSftp(h: SessionConfig) {
    app.sftpHost = h.name;
    app.view = "sftp";
  }

  async function check(h: SessionConfig) {
    try {
      const r = await hostCheck(h.name);
      toast(t("hosts.checkOk", { name: h.name, ip: r.ip, port: h.port, ms: r.ms }), "info");
    } catch (e) {
      // "invalid" no es un fallo del host: por un salto o un proxy no se puede comprobar desde aquí.
      toast((e as { kind?: string })?.kind === "invalid" ? errMsg(e) : t("hosts.checkFail", { name: h.name, error: errMsg(e) }));
    }
  }

  async function wake(h: SessionConfig) {
    try {
      await hostWake(h.name);
      toast(t("hosts.wakeSent", { name: h.name }), "info");
    } catch (e) {
      toast(errMsg(e));
    }
  }

  async function copy(raw: string) {
    // Un perfil ajeno puede traer retornos o escapes que se ejecutarían al pegar.
    const text = raw.replace(/\p{Cc}/gu, "");
    try {
      await navigator.clipboard.writeText(text);
      toast(t("hosts.copied", { text }), "info");
    } catch (e) {
      toast(errMsg(e));
    }
  }

  async function duplicate(h: SessionConfig) {
    const names = new Set(app.hosts.map((x) => x.name));
    let name = t("hosts.copyName", { name: h.name });
    for (let i = 2; names.has(name); i++) name = t("hosts.copyNameN", { name: h.name, n: i });
    try {
      await hostSave({ ...h, name }, null);
      await refresh();
    } catch (e) {
      toast(errMsg(e));
    }
  }

  async function remove(h: SessionConfig) {
    if (!(await askConfirm(t("hosts.confirmDelete", { name: h.name }), t("hosts.delete")))) return;
    try {
      await hostDelete(h.name);
      editor = null;
      await refresh();
    } catch (e) {
      toast(errMsg(e));
    }
  }

  // No reconecta: el usuario vuelve a conectar y comprueba la huella nueva antes de aceptarla.
  async function forgetKey(h: SessionConfig) {
    try {
      const { keys, manualLines } = await hostKeysSaved(h.name);
      const manual = manualLines.length ? t("hosts.forgetKeyManual", { lines: manualLines.join(", ") }) : "";
      if (keys.length === 0) return toast(manual || t("hosts.forgetKeyNone"), "info");
      const list = keys.map((k) => `${k.algorithm} ${k.fingerprint}`).join("\n");
      const text = [t("hosts.forgetKeyConfirm", { name: h.name, keys: list }), manual].filter(Boolean).join("\n");
      if (!(await askConfirm(text, t("hosts.forgetKeyOk"), { safe: true }))) return;
      await hostKeysForget(h.name, keys.map((k) => k.fingerprint));
      toast(t("hosts.forgetKeyDone"), "info");
    } catch (e) {
      toast(errMsg(e));
    }
  }

  async function importSsh() {
    try {
      const r = await hostsImportSshConfig();
      toast(t("hosts.imported", { n: r.added }), "info");
      if (r.warnings.length) toast(r.warnings.join(" · "), "info");
      await refresh();
    } catch (e) {
      toast(errMsg(e));
    }
  }

  // Importación de PuTTY/SecureCRT: el backend abre el diálogo (carpeta para SecureCRT).
  async function importFrom(e: Event) {
    const select = e.currentTarget as HTMLSelectElement;
    const source = select.value as "putty" | "securecrt" | "rdp" | "mremoteng" | "remmina" | "";
    const nombres = { putty: "PuTTY", securecrt: "SecureCRT", rdp: t("hosts.rdpName"), mremoteng: "mRemoteNG", remmina: "Remmina" };
    select.value = "";
    if (!source) return;
    try {
      const r = await hostsImport(source);
      toast(t("hosts.importedFrom", { n: r.added, source: nombres[source] }), "info");
      if (r.warnings.length) toast(r.warnings.join(" · "), "info");
      await refresh();
    } catch (err) {
      toast(errMsg(err));
    }
  }

  onMount(() => {
    refresh();
  });

  // Función y no `items` en línea: el menú se cierra (menu = null) antes de ejecutar la acción.
  function menuItems(h: SessionConfig): MenuItem[] {
    const ssh = h.protocol === "ssh";
    const net = h.protocol !== "serial" && h.protocol !== "local-shell";
    return [
      { label: t("cmpContextMenu.connect"), run: () => connect(h) },
      ...(ssh ? [{ label: t("cmpContextMenu.openSftp"), run: () => openSftp(h) }] : []),
      ...(ssh ? [{ label: t("hosts.info"), icon: "server" as const, run: () => (app.hostInfo = h.name) }] : []),
      ...(net ? [{ label: t("hosts.check"), icon: "zap" as const, run: () => void check(h) }] : []),
      ...(net && h.mac ? [{ label: t("hosts.wake"), icon: "power" as const, run: () => void wake(h) }] : []),
      ...(net ? [{ label: t("hosts.copyAddress"), icon: "copy" as const, run: () => void copy(h.host) }] : []),
      ...(ssh ? [{ label: t("hosts.copySsh"), icon: "copy" as const, run: () => void copy(sshCommand(h)) }] : []),
      ...(ssh ? [{ label: t("hosts.installKey"), icon: "key" as const, run: () => (installFor = h.name) }] : []),
      ...(ssh ? [{ label: t("hosts.forgetKey"), icon: "key" as const, run: () => void forgetKey(h) }] : []),
      { label: t("cmpContextMenu.duplicate"), run: () => void duplicate(h) },
      { label: t("cmpContextMenu.edit"), run: () => (editor = { host: h }) },
      { label: t("cmpContextMenu.delete"), danger: true, run: () => void remove(h) },
    ];
  }
</script>

<svelte:window {onkeydown} />

<div class="hosts">
  <aside class="folders" aria-label={t("hosts.folders")}>
    <button class="all" class:on={folder === null} aria-pressed={folder === null} onclick={() => (folder = null)}>
      <Icon name="layers" size={15} />
      <span class="lbl">{t("hosts.allHosts")}</span>
      <span class="count">{app.hosts.length}</span>
    </button>
    {#if tree.children.length}
      <h2 class="group">{t("hosts.folders")}</h2>
      <FolderTree nodes={tree.children} selected={folder} onselect={(p) => (folder = p)} />
    {/if}
  </aside>

  {#if loaded && app.hosts.length === 0}
    <section class="empty-state first">
      <span class="ico"><Icon name="server" size={22} /></span>
      <h2>{t("hosts.welcome")}</h2>
      {#if android}
        <p>{t("hosts.firstAndroid")}</p>
      {:else}
        <p>{@html t("hosts.first")}</p>
      {/if}
      <div class="cta">
        {#if !android}<button class="primary" onclick={importSsh}><Icon name="download" />{t("hosts.importSshConfig")}</button>{/if}
        <button class:primary={android} onclick={() => (editor = { host: null })}><Icon name="plus" />{t("hosts.newHost")}</button>
      </div>
    </section>
  {:else}
  <section class="list">
    <header class="view-head">
      <div class="titles">
        <h1>{folder ?? t("hosts.title")}</h1>
        <span class="sub">{visible.length} {visible.length === 1 ? t("hosts.hostOne") : t("hosts.hostMany")}</span>
      </div>
      <SearchBox bind:value={query} bind:input={searchEl} />
      <div class="actions">
        <select class="sort" bind:value={sort} aria-label={t("hosts.sort")}>
          <option value="name">{t("hosts.sortName")}</option>
          <option value="recent">{t("hosts.sortRecent")}</option>
        </select>
        <div class="seg" role="group" aria-label={t("hosts.view")}>
          <button class="icon-btn" class:on={view === "list"} aria-pressed={view === "list"} aria-label={t("hosts.viewList")} title={t("hosts.list")} onclick={() => (view = "list")}><Icon name="list" size={15} /></button>
          <button class="icon-btn" class:on={view === "grid"} aria-pressed={view === "grid"} aria-label={t("hosts.viewGrid")} title={t("hosts.grid")} onclick={() => (view = "grid")}><Icon name="grid" size={15} /></button>
        </div>
        {#if !android}<button class="ghost" onclick={importSsh} title={t("hosts.importSshTitle")}><Icon name="download" />{t("hosts.import")}</button>{/if}
        {#if !android}
          <select class="sort" aria-label={t("hosts.importApp")} title={t("hosts.importAppTitle")} onchange={importFrom}>
            <option value="">{t("hosts.importFrom")}</option>
            <option value="putty">{t("hosts.putty")}</option>
            <option value="securecrt">{t("hosts.securecrt")}</option>
            <option value="rdp">{t("hosts.rdp")}</option>
            <option value="mremoteng">{t("hosts.mremoteng")}</option>
            <option value="remmina">{t("hosts.remmina")}</option>
          </select>
        {/if}
        <button class="primary" onclick={() => (editor = { host: null })}><Icon name="plus" />{t("hosts.newHost")}</button>
      </div>
    </header>
    <div class="items" bind:this={itemsEl}>
      {#snippet entry(h: SessionConfig, title?: string)}
        {#if view === "grid"}
          <HostCard host={h} {title} meta={meta[h.name]} onconnect={() => connect(h)} oncontext={(e) => (menu = { x: e.clientX, y: e.clientY, host: h })} />
        {:else}
          <HostRow
            host={h}
            {title}
            meta={meta[h.name]}
            onconnect={() => connect(h)}
            onedit={() => (editor = { host: h })}
            oncontext={(e) => (menu = { x: e.clientX, y: e.clientY, host: h })}
          />
        {/if}
      {/snippet}
      {#if recents.length}
        <h2 class="group">{t("hosts.recents")}</h2>
        <ul class:grid={view === "grid"} aria-label={t("hosts.recents")} data-section="recents">
          {#each recents as h (h.name)}{@render entry(h, `Reciente: ${h.name}`)}{/each}
        </ul>
        <h2 class="group">{t("hosts.allHosts")}</h2>
      {/if}
      <ul class:grid={view === "grid"} aria-label={t("hosts.title")} data-section="all">
        {#each visible as h (h.name)}{@render entry(h)}
        {:else}
          <li class="empty-state">
            <span class="ico"><Icon name="search" size={20} /></span>
            <h3>{t(app.hosts.length ? "hosts.noResults" : "hosts.emptyFolder")}</h3>
            <p>{query ? t("hosts.noMatch", { query }) : t("hosts.folderNone")}</p>
          </li>
        {/each}
      </ul>
    </div>
  </section>
  {/if}

  {#if menu}
    <ContextMenu x={menu.x} y={menu.y} onclose={() => (menu = null)} items={menuItems(menu.host)} />
  {/if}

  {#if installFor}
    <KeyInstallModal host={installFor} onclose={() => (installFor = null)} />
  {/if}

  {#if editor}
    <HostForm
      host={editor.host}
      {folders}
      sesiones={app.hosts}
      onclose={() => (editor = null)}
      onsaved={async () => {
        editor = null;
        await refresh();
      }}
      ondelete={remove}
    />
  {/if}
</div>

<style>
  .hosts { flex: 1; min-height: 0; display: grid; grid-template-columns: 208px minmax(0, 1fr); gap: 28px; }
  .folders { overflow: auto; display: grid; gap: 1px; align-content: start; }
  .all { width: 100%; height: 30px; justify-content: flex-start; gap: 9px; border: 0; background: none; padding: 0 10px; color: var(--fg-dim); font-weight: 500; }
  .all .lbl { flex: 1; text-align: left; color: var(--fg); }
  .all.on, .all.on:hover:not(:disabled) { background: var(--bg-active); color: var(--accent); }
  .group { font-size: 11.5px; font-weight: 500; color: var(--fg-faint); margin: 18px 10px 6px; }
  .count { color: var(--fg-faint); font-size: 11.5px; font-variant-numeric: tabular-nums; }
  .list { display: flex; flex-direction: column; gap: var(--sp-4); min-width: 0; min-height: 0; }
  .items { overflow: auto; margin: 0 -10px; padding: 0 10px 0 10px; min-height: 0; }
  .items .group { margin: 12px 0 6px; }
  .items .group:first-child { margin-top: 0; }
  ul { list-style: none; margin: 0 -10px; padding: 0; display: grid; gap: 2px; align-content: start; }
  ul.grid { margin: 0; gap: var(--sp-3); grid-template-columns: repeat(auto-fill, minmax(196px, 1fr)); padding: 2px; }
  .sort { width: auto; height: var(--ctl-h); }
  .seg { display: inline-flex; padding: 2px; gap: 2px; border: 1px solid var(--border); border-radius: var(--r); background: var(--bg-sunken); }
  .seg button { border: 0; width: 26px; height: 24px; }
  .seg button.on { background: var(--bg-elev); color: var(--fg); box-shadow: var(--shadow-1); }
  .first { grid-column: 2; }
  /* Móvil: una columna; las carpetas arriba, con altura limitada. */
  @media (max-width: 640px) {
    .hosts { grid-template-columns: minmax(0, 1fr); grid-template-rows: auto minmax(0, 1fr); gap: var(--sp-3); }
    .folders { max-height: 28vh; }
    .first { grid-column: 1; }
  }
</style>
