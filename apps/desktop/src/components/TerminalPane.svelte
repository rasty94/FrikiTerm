<script lang="ts">
  import { onMount } from "svelte";
  import { Terminal } from "@xterm/xterm";
  import { FitAddon } from "@xterm/addon-fit";
  import { WebglAddon } from "@xterm/addon-webgl";
  import { SearchAddon } from "@xterm/addon-search";
  import { WebLinksAddon } from "@xterm/addon-web-links";
  import "@xterm/xterm/css/xterm.css";
  import { openUrl, termOpen, termWrite, termResize, termClose, termAck, termLogStart, termLogStop, termSendFiles, termSendCancel, pickUploadFiles, revealPath } from "../lib/api";
  import { acker } from "../lib/flow";
  import type { TermEvent, TermId } from "../lib/types";
  import { app, askConfirm, paneInputs, paneWriters, patchLeaf, pendingRuns, setActiveLeaf, tabById, toast, type Leaf } from "../lib/state.svelte";
  import { broadcastTargets, leavesOf } from "../lib/layout";
  import { ctrlChar, urlAt } from "../lib/extrakeys";
  import Icon from "./Icon.svelte";
  import { effectiveFontSize } from "../lib/settings";
  import { cleanPaste, hasControlChars, needsPasteConfirm } from "../lib/paste";
  import { isAndroid, isMac } from "../lib/shortcuts";
  import { whenQuiet } from "../lib/host-tools";
  import FindBar from "./FindBar.svelte";
  import ContextMenu from "./ContextMenu.svelte";
  import { errMsg } from "../lib/session";
  import { addConn, addTerm, removeTerm } from "../lib/sessions.svelte";
  import { t } from "../lib/i18n.svelte";

  let { leaf, tabId }: { leaf: Leaf; tabId: number } = $props();

  let host: HTMLDivElement;
  let term = $state.raw<Terminal>();
  let fit: FitAddon | undefined;
  let search: SearchAddon | undefined;
  let finding = $state(false);
  let findKey = $state(0);
  let seenFind = app.find.n;
  let menu = $state<{ x: number; y: number } | null>(null);
  const mac = isMac();
  const revealLabel = $derived(t(mac ? "cmpTerminalPane.revealFinder" : /Win/.test(navigator.platform) ? "cmpTerminalPane.revealExplorer" : "cmpTerminalPane.revealFolder"));
  /** Id de la terminal en el backend mientras la sesión vive. */
  let id: TermId | null = null;
  const broadcasting = $derived(tabById(tabId)?.broadcast ?? false);

  let serial = $state(false);
  /** Envío por Xmodem/Ymodem en curso; `percent` es null hasta que el equipo contesta. */
  let sending = $state<{ file: string; percent: number | null } | null>(null);

  async function sendFiles(ymodem: boolean) {
    const paths = await pickUploadFiles();
    if (!paths.length || id === null || sending) return;
    if (!ymodem && paths.length > 1) return toast(t("cmpTerminalPane.xmodemOne"));
    sending = { file: paths[0].split(/[\\/]/).pop()!, percent: null };
    try {
      await termSendFiles(id, ymodem, paths);
    } catch (e) {
      sending = null;
      toast(errMsg(e));
    }
  }

  async function toggleLog() {
    if (id === null) return;
    try {
      if (leaf.log) {
        await termLogStop(id);
        patchLeaf(leaf, { log: null });
      } else {
        patchLeaf(leaf, { log: await termLogStart(id) });
      }
    } catch (e) {
      toast(errMsg(e));
    }
  }

  const monoVar = () => getComputedStyle(document.documentElement).getPropertyValue("--font-mono");
  const fontFamily = () => (app.settings.fontFamily ? `${app.settings.fontFamily}, ${monoVar()}` : monoVar());

  /** Con difusión, los bytes pegados llegan tal cual a los demás paneles: todos deben tener *bracketed paste*. */
  function bracketedEverywhere(): boolean {
    const tab = tabById(tabId);
    const others = tab?.broadcast ? broadcastTargets(leavesOf(tab.root), leaf.id, true) : [];
    return !!term?.modes.bracketedPasteMode && others.every((lid) => !paneWriters.has(lid) || paneInputs.get(lid)?.bracketed());
  }
  /** Única vía de pegado: limpia el texto y confirma si hace falta; `paste` respeta el modo bracketed de la shell. */
  async function pasteText(raw: string) {
    const text = cleanPaste(raw);
    if (!text) return;
    if (needsPasteConfirm(text, bracketedEverywhere())) {
      const key = hasControlChars(text) ? "cmpTerminalPane.pasteConfirmControl" : "cmpTerminalPane.pasteConfirm";
      const shown = text.slice(0, 600).replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/g, "\u2426");
      if (!(await askConfirm(t(key, { text: `${shown}${text.length > 600 ? "…" : ""}` }), t("cmpTerminalPane.paste")))) return;
    }
    term?.paste(text);
  }
  async function pasteFromClipboard() {
    try {
      await pasteText(await navigator.clipboard.readText());
    } catch {
      toast(t("cmpTerminalPane.readClipFailed"));
    }
    term?.focus();
  }
  function copySelection() {
    const sel = term?.getSelection();
    if (sel) navigator.clipboard.writeText(sel).catch(() => toast(t("cmpTerminalPane.copyFailed")));
  }
  function closeFind() {
    finding = false;
    search?.clearDecorations();
    term?.focus();
  }
  function onContextMenu(e: MouseEvent) {
    e.preventDefault();
    if (app.settings.rightClick === "paste") void pasteFromClipboard();
    else menu = { x: e.clientX, y: e.clientY };
  }
  // Cmd/Ctrl+C copia solo con selección (si no, ^C); Ctrl+V / Ctrl+Shift+V dejan pasar el evento nativo `paste`.
  function onKey(e: KeyboardEvent): boolean {
    if (e.type !== "keydown" || e.altKey) return true;
    if (e.code === "KeyC" && (mac ? e.metaKey && !e.ctrlKey : e.ctrlKey)) {
      if (term?.hasSelection()) {
        copySelection();
        term.clearSelection();
        return false;
      }
      if (mac) {
        term?.input("\x03");
        return false;
      }
      return !e.shiftKey; // Ctrl+Shift+C sin selección: no envía nada
    }
    if (e.code === "KeyV" && !mac && e.ctrlKey) return false;
    return true;
  }

  const active = $derived(tabById(tabId)?.activeLeaf === leaf.id);

  let dims = $state("");
  const STATE_LABEL = $derived({ connecting: t("cmpTerminalPane.connecting"), open: t("cmpTerminalPane.open"), closed: t("cmpTerminalPane.stateClosed"), failed: t("cmpTerminalPane.failed") });
  const statusText = $derived.by(() => {
    const s = leaf.status;
    if (s.state === "connecting") return t("cmpTerminalPane.connectingDots");
    if (s.state === "open") return [t("cmpTerminalPane.negotiated", { value: s.negotiated ?? "—" }), ...s.warnings].join(" · ");
    return s.text;
  });

  /** Colores de xterm desde las variables CSS del tema activo. */
  function readTheme() {
    const s = getComputedStyle(document.documentElement);
    const v = (n: string) => s.getPropertyValue(n).trim();
    return {
      background: v("--term-bg"),
      foreground: v("--term-fg"),
      cursor: v("--term-cursor"),
      selectionBackground: v("--term-selection"),
    };
  }

  async function runGaveUp(command: string) {
    if (await askConfirm(t("cmpTerminalPane.runGaveUp", { command }), t("cmpContextMenu.copy"), { unsolicited: true })) {
      navigator.clipboard.writeText(command).catch(() => toast(t("cmpTerminalPane.copyFailed")));
    }
  }

  function onEvent(ev: TermEvent) {
    switch (ev.type) {
      case "opened":
        serial = ev.serial;
        sending = null;
        patchLeaf(leaf, { status: { state: "open", negotiated: ev.negotiated, warnings: ev.warnings } });
        // Las vistas de SFTP, llavero y redirecciones reutilizan esta conexión.
        if (ev.conn !== null) addConn(ev.conn, leaf.title);
        break;
      case "sendProgress":
        sending = { file: ev.file, percent: ev.percent };
        break;
      case "sendDone":
        sending = null;
        if (ev.ok) toast(t("cmpTerminalPane.sent"), "info");
        else if (ev.error) toast(t("cmpTerminalPane.sendFailed", { error: ev.error }));
        term?.focus();
        break;
      case "failed":
        patchLeaf(leaf, { status: { state: "failed", text: ev.error.message } });
        toast(ev.error.message);
        break;
      case "exit":
        patchLeaf(leaf, {
          status: { state: "closed", text: ev.code === null ? t("cmpTerminalPane.processEnded") : t("cmpTerminalPane.processEndedCode", { code: ev.code }) },
        });
        break;
      case "closed":
        patchLeaf(leaf, { status: { state: "closed", text: t("cmpTerminalPane.sessionClosed") } });
        break;
      case "lost":
        patchLeaf(leaf, { status: { state: "closed", text: ev.reason ? t("cmpTerminalPane.lostReason", { reason: ev.reason }) : t("cmpTerminalPane.lost") } });
        break;
    }
  }

  $effect(() => {
    void app.theme;
    if (term) term.options.theme = readTheme();
  });

  // Ajustes en vivo.
  $effect(() => {
    const st = app.settings;
    const size = effectiveFontSize(st.fontSize, app.zoom);
    if (!term) return;
    term.options.fontFamily = fontFamily();
    term.options.fontSize = size;
    term.options.cursorStyle = st.cursorStyle;
    term.options.cursorBlink = st.cursorBlink;
    term.options.scrollback = st.scrollback;
    fit?.fit();
  });

  $effect(() => {
    const f = app.find;
    if (f.n !== seenFind) {
      seenFind = f.n;
      if (f.leaf === leaf.id) {
        finding = true;
        findKey++;
      }
    }
  });

  // El panel activo (clic, atajo o pestaña nueva) toma el foco del teclado.
  $effect(() => {
    if (active && app.view === "terminal" && app.activeTab === tabId && !finding) term?.focus();
  });

  onMount(() => {
    const st = app.settings;
    const t = new Terminal({
      cursorBlink: st.cursorBlink,
      cursorStyle: st.cursorStyle,
      fontSize: effectiveFontSize(st.fontSize, app.zoom),
      fontFamily: fontFamily(),
      scrollback: st.scrollback,
      theme: readTheme(),
    });
    fit = new FitAddon();
    t.loadAddon(fit);
    search = new SearchAddon();
    t.loadAddon(search);
    // Con el dedo los abre onTouchUp: aquí se ignoran para no abrirlos dos veces.
    let touching = false;
    t.loadAddon(new WebLinksAddon((_e, uri) => void (!touching && openUrl(uri).catch((err) => toast(errMsg(err))))));
    t.attachCustomKeyEventHandler(onKey);
    t.open(host);
    try {
      // Si el contexto WebGL se pierde se libera el addon y xterm vuelve al renderer DOM.
      const gl = new WebglAddon();
      gl.onContextLoss(() => gl.dispose());
      t.loadAddon(gl);
    } catch {
      /* sin WebGL2: renderer DOM */
    }
    fit.fit();
    term = t;

    // Todo pegado (atajo, menú del sistema, botón central, arrastre) se intercepta en captura, antes que xterm.
    const onPaste = (ev: ClipboardEvent) => {
      const text = ev.clipboardData?.getData("text") ?? "";
      if (!text) return;
      ev.preventDefault();
      ev.stopPropagation();
      void pasteText(text);
    };
    const onMouseUp = () => {
      if (app.settings.copyOnSelect && t.hasSelection()) copySelection();
    };
    const onDrop = (ev: DragEvent) => {
      ev.preventDefault();
      ev.stopPropagation();
      void pasteText(ev.dataTransfer?.getData("text") ?? "");
    };
    host.addEventListener("paste", onPaste, true);
    host.addEventListener("drop", onDrop, true);
    host.addEventListener("mouseup", onMouseUp);
    // Táctil: el addon de enlaces necesita pasar el ratón por encima; un toque corto abre la URL de debajo.
    let tap: { x: number; y: number; at: number } | null = null;
    const onTouchDown = (e: PointerEvent) => {
      touching = e.pointerType === "touch";
      tap = touching ? { x: e.clientX, y: e.clientY, at: e.timeStamp } : null;
    };
    const onTouchUp = (e: PointerEvent) => {
      const screen = host.querySelector(".xterm-screen");
      if (!tap || !screen || e.pointerType !== "touch") return;
      if (Math.hypot(e.clientX - tap.x, e.clientY - tap.y) > 10 || e.timeStamp - tap.at > 500) return;
      const r = screen.getBoundingClientRect();
      const col = Math.floor(((e.clientX - r.left) * t.cols) / r.width);
      const row = t.buffer.active.viewportY + Math.floor(((e.clientY - r.top) * t.rows) / r.height);
      // Línea lógica: una URL larga ocupa varias filas partidas (isWrapped).
      const buf = t.buffer.active;
      let y = row;
      while (y > 0 && buf.getLine(y)?.isWrapped) y--;
      let text = "";
      let at = -1;
      for (let i = y; ; i++) {
        const l = buf.getLine(i);
        if (!l || (i > y && !l.isWrapped)) break;
        if (i === row) at = text.length + col;
        text += l.translateToString(false);
      }
      const url = urlAt(text, at);
      if (url) openUrl(url).catch((err) => toast(errMsg(err)));
    };
    host.addEventListener("pointerdown", onTouchDown);
    host.addEventListener("pointerup", onTouchUp);

    let closed = false;
    // Sesión terminada: se deja de enviar y la pestaña sale de sessions (SnippetRunner, etc.).
    let dead = false;
    const run = pendingRuns.get(leaf.id);
    pendingRuns.delete(leaf.id);
    const typer = run
      ? whenQuiet(
          () => {
            if (id === null) void runGaveUp(run);
            else termWrite(id, new TextEncoder().encode(`${run}\r`)).catch((e) => toast(errMsg(e)));
          },
          () => void runGaveUp(run),
        )
      : null;
    const endSession = () => {
      dead = true;
      typer?.stop();
      if (id !== null) removeTerm(id);
      id = null;
      patchLeaf(leaf, { log: null });
      paneWriters.delete(leaf.id);
    };
    const sub = t.onData((d) => {
      if (app.ctrlLatch && d.length === 1) {
        d = ctrlChar(d) ?? d;
        app.ctrlLatch = false;
      }
      const bytes = new TextEncoder().encode(d);
      if (id !== null) termWrite(id, bytes).catch((e) => toast(errMsg(e)));
      // Difusión: solo a los demás paneles de la pestaña con sesión abierta (broadcastTargets los filtra).
      const tab = tabById(tabId);
      if (tab?.broadcast) for (const lid of broadcastTargets(leavesOf(tab.root), leaf.id, true)) paneWriters.get(lid)?.(bytes);
    });
    paneInputs.set(leaf.id, { input: (d) => t.input(d, true), appCursor: () => t.modes.applicationCursorKeysMode, bracketed: () => t.modes.bracketedPasteMode });
    dims = `${t.cols}×${t.rows}`;
    const rs = t.onResize(({ cols, rows }) => {
      dims = `${cols}×${rows}`;
      if (id !== null) termResize(id, cols, rows).catch(() => {});
    });
    const ro = new ResizeObserver(() => {
      if (host.clientWidth && host.clientHeight) fit?.fit();
    });
    ro.observe(host);

    patchLeaf(leaf, { status: { state: "connecting" } });
    let acked = 0;
    const ack = acker((n) => {
      acked += n;
      if (id === null) return;
      termAck(id, acked).catch(() => {});
      acked = 0;
    });
    termOpen(
      leaf.target,
      t.cols,
      t.rows,
      (buf) => {
        const data = new Uint8Array(buf);
        // El callback llega cuando xterm lo ha procesado: así el backend no le adelanta sin límite.
        t.write(data, () => ack(data.length));
        typer?.output();
      },
      (ev) => {
        if (ev.type === "opened") typer?.opened();
        if (ev.type === "exit" || ev.type === "closed" || ev.type === "lost" || ev.type === "failed") endSession();
        onEvent(ev);
      },
    )
      .then((tid) => {
        if (closed || dead) return void termClose(tid).catch(() => {});
        id = tid;
        // Lo pintado antes de conocer el id: sin esto, el backend podría quedarse parado esperándolo.
        if (acked > 0) termAck(tid, acked).catch(() => {});
        acked = 0;
        paneWriters.set(leaf.id, (b) => void termWrite(tid, b).catch(() => {}));
        addTerm({ id: tid, label: leaf.title });
        // Por si el panel cambió de tamaño mientras conectaba.
        termResize(tid, t.cols, t.rows).catch(() => {});
      })
      .catch((e) => {
        patchLeaf(leaf, { status: { state: "failed", text: errMsg(e) } });
        toast(errMsg(e));
      });

    return () => {
      closed = true;
      // Antes de endSession, que pone `id` a null: si no, la sesión no se cerraba nunca.
      const tid = id;
      host.removeEventListener("paste", onPaste, true);
      host.removeEventListener("drop", onDrop, true);
      host.removeEventListener("mouseup", onMouseUp);
      host.removeEventListener("pointerdown", onTouchDown);
      host.removeEventListener("pointerup", onTouchUp);
      paneWriters.delete(leaf.id);
      paneInputs.delete(leaf.id);
      endSession();
      ro.disconnect();
      sub.dispose();
      rs.dispose();
      t.dispose();
      term = undefined;
      fit = search = undefined;
      if (tid !== null) termClose(tid).catch(() => {});
    };
  });
</script>

<div class="pane" class:active class:bcast={broadcasting} onfocusin={() => setActiveLeaf(tabId, leaf.id)} role="group" aria-label={t("cmpTerminalPane.terminalOf", { title: leaf.title })}>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="term" bind:this={host} oncontextmenu={onContextMenu}></div>
  {#if finding}
    {#key findKey}
      <FindBar
        onfind={(q, dir, incremental) => (dir === 1 ? search?.findNext(q, { incremental }) : search?.findPrevious(q, { incremental })) ?? false}
        onclose={closeFind}
      />
    {/key}
  {/if}
  {#if menu}
    <ContextMenu
      x={menu.x}
      y={menu.y}
      onclose={() => { menu = null; term?.focus(); }}
      items={[
        ...(term?.hasSelection() ? [{ label: t("cmpContextMenu.copy"), run: copySelection }] : []),
        { label: t("cmpContextMenu.paste"), run: () => void pasteFromClipboard() },
        { label: t("cmpContextMenu.find"), run: () => { finding = true; findKey++; } },
        { label: t("cmpContextMenu.clearTerminal"), run: () => term?.clear() },
        ...(serial && !sending && leaf.status.state === "open"
          ? [
              { label: t("cmpTerminalPane.sendYmodem"), run: () => void sendFiles(true) },
              { label: t("cmpTerminalPane.sendXmodem"), run: () => void sendFiles(false) },
            ]
          : []),
        { label: t("cmpButtonBar.edit"), icon: "pencil" as const, run: () => (app.barEditor = { add: app.buttonBars.length === 0 }) },
        ...(leaf.status.state === "open" ? [{ label: leaf.log ? t("cmpTerminalPane.stopRec") : t("cmpTerminalPane.startRec"), run: () => void toggleLog() }] : []),
      ]}
    />
  {/if}
  <div class="status {leaf.status.state}" role="status">
    <span class="dot {leaf.status.state}" aria-hidden="true"></span>
    <span class="state">{STATE_LABEL[leaf.status.state]}</span>
    {#if leaf.status.state !== "connecting"}<span class="detail">{statusText}</span>{/if}
    {#if leaf.log}
      <span class="rec" title={t("cmpTerminalPane.recording")}><span class="recdot" aria-hidden="true"></span>REC</span>
      <span class="logpath" title={leaf.log}>{leaf.log}</span>
      {#if !isAndroid()}<button class="sbtn" onclick={() => leaf.log && revealPath(leaf.log).catch((e) => toast(errMsg(e)))}>{revealLabel}</button>{/if}
    {/if}
    <span class="right">
    {#if sending && leaf.status.state === "open"}
      <span>{sending.percent === null ? t("cmpTerminalPane.sendWaiting", { file: sending.file }) : t("cmpTerminalPane.sending", { file: sending.file, percent: sending.percent })}</span>
      <button class="sbtn" onclick={() => id !== null && termSendCancel(id).catch(() => {})}>{t("common.cancel")}</button>
    {/if}
    {#if broadcasting}<span class="badge-bc" title={t("cmpTerminalPane.broadcastTitle")}><Icon name="broadcast" size={12} />{t("cmpTabBar.broadcast")}</span>{/if}
    {#if leaf.status.state === "open"}
      <button class="sbtn" aria-pressed={!!leaf.log} onclick={() => void toggleLog()}>{leaf.log ? t("cmpTerminalPane.stopRec") : t("cmpTerminalPane.startRec")}</button>
    {/if}
    {#if dims}<span class="dims" aria-label={t("cmpTerminalPane.dimsLabel")}>{dims}</span>{/if}
    </span>
  </div>
</div>

<style>
  .pane { position: relative; display: flex; flex-direction: column; flex: 1; min-width: 0; min-height: 0; overflow: hidden; background: var(--term-bg); }
  /* Con varios paneles, el activo se marca con una línea de acento; con uno solo no hace falta. */
  :global(.multi > .cell) > .pane::after { content: ""; position: absolute; inset: 0; pointer-events: none; box-shadow: inset 0 0 0 1px transparent; transition: box-shadow 120ms var(--ease-out); }
  :global(.multi > .cell) > .pane.active::after { box-shadow: inset 0 2px 0 0 var(--accent); }
  .term { flex: 1; min-height: 0; padding: 8px 4px 4px 12px; background: var(--term-bg); }
  .status {
    display: flex; align-items: center; gap: 8px; height: 26px; padding: 0 12px; flex: none;
    font-size: 11.5px; color: var(--fg-dim); background: var(--bg-sunken); border-top: 1px solid var(--border); white-space: nowrap; overflow: hidden;
  }
  .state { font-weight: 600; color: var(--fg); }
  .status.failed .state { color: var(--danger); }
  .detail { min-width: 0; overflow: hidden; text-overflow: ellipsis; font-family: var(--font-mono); font-size: 11px; }
  .status.failed .detail, .status.closed .detail { font-family: var(--font-ui); font-size: 11.5px; }
  .pane.bcast::before { content: ""; position: absolute; inset: 0; z-index: 2; pointer-events: none; box-shadow: inset 0 0 0 2px var(--accent); }
  .badge-bc { display: inline-flex; align-items: center; gap: 4px; padding: 1px 7px; border-radius: 999px; font-weight: 600; color: var(--accent-fg, #fff); background: var(--accent); }
  .rec { display: inline-flex; align-items: center; gap: 5px; font-weight: 700; color: var(--danger); }
  .recdot { width: 8px; height: 8px; border-radius: 50%; background: var(--danger); animation: recblink 1.4s ease-in-out infinite; }
  @keyframes recblink { 50% { opacity: 0.35; } }
  @media (prefers-reduced-motion: reduce) { .recdot { animation: none; } }
  .logpath { min-width: 0; overflow: hidden; text-overflow: ellipsis; font-family: var(--font-mono); font-size: 11px; }
  .sbtn { height: 20px; padding: 0 8px; border: 0; border-radius: 4px; background: none; color: var(--fg-dim); font-size: 11.5px; flex: none; }
  .sbtn:hover, .sbtn[aria-pressed="true"] { background: var(--bg-hover); color: var(--fg); }
  .right { display: flex; align-items: center; gap: 8px; margin-left: auto; flex: none; }
  .dims { font-family: var(--font-mono); font-size: 11px; color: var(--fg-faint); font-variant-numeric: tabular-nums; }
</style>
