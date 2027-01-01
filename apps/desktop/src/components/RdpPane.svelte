<script lang="ts">
  import { onMount } from "svelte";
  import { rdpClose, rdpInput, rdpOpen } from "../lib/api";
  import type { RdpEvent, RdpId, RdpInput } from "../lib/types";
  import { app, patchLeaf, setActiveLeaf, toast, type Leaf } from "../lib/state.svelte";
  import { negotiatedNote, RDP_CLIP_MAX_BYTES, batchResize, clipboardToSend, paintBatch, resizeDebouncer, statsLabel, toRemote, wheelUnits, type RdpStatsView } from "../lib/rdp";
  import { errMsg } from "../lib/session";
  import { RemoteCursor } from "../lib/rdpCursor";
  import { t } from "../lib/i18n.svelte";

  let { leaf, tabId }: { leaf: Leaf; tabId: number } = $props();

  let stage: HTMLDivElement;
  let canvas: HTMLCanvasElement;
  let ctx: CanvasRenderingContext2D | null = null;
  /** Tamaño del escritorio remoto (el del canvas) y el que se muestra tras ajustarlo a la ventana. */
  let remote = $state({ width: 0, height: 0 });
  let shown = $state({ width: 0, height: 0 });
  let stats = $state<RdpStatsView | null>(null);
  const cursor = new RemoteCursor();
  /** Cursor del servidor aplicado al canvas (se recalcula al cambiar la escala del ajuste a la ventana). */
  let cursorCss = $state("default");
  const applyCursor = () => (cursorCss = cursor.css(remote.width ? shown.width / remote.width : 1));
  let id: RdpId | null = null;
  let ended = $state(false);
  /** El servidor admite cambiar la resolución en caliente; si no, el lienzo se escala en el cliente. */
  let dynamic = $state(false);
  /** Portapapeles de texto compartido (opción del host) y el último texto sincronizado en cualquier sentido. */
  let clipboardOn = false;
  let lastClip: string | null = null;
  const active = $derived(app.tabs.find((tb) => tb.id === tabId)?.activeLeaf === leaf.id);

  const send = (input: RdpInput) => {
    if (id !== null) rdpInput(id, input).catch(() => {});
  };
  // El tamaño que se pide es el de la zona útil en píxeles lógicos (CSS), sin multiplicar por devicePixelRatio:
  // un escritorio remoto del tamaño físico en una pantalla 2x pesaría 4 veces más y Windows lo vería a escala 100 %.
  const resizer = resizeDebouncer((size) => send({ type: "resize", ...size }));
  const requestResize = () => {
    if (dynamic && !ended && stage.clientWidth > 0 && stage.clientHeight > 0) resizer.request({ width: stage.clientWidth, height: stage.clientHeight });
  };

  /** El escritorio remoto mide ahora `width` x `height` (al conectar o por un cambio de resolución). */
  function setRemote(width: number, height: number) {
    remote = { width, height };
    canvas.width = width;
    canvas.height = height;
    ctx = canvas.getContext("2d", { alpha: false });
    resizer.setKnown({ width, height });
    fit();
  }

  /** Solo la sesión que se está viendo toca el portapapeles local, en los dos sentidos. */
  const inView = () => active && app.view === "terminal" && app.activeTab === tabId;

  async function writeLocalClipboard(text: string) {
    if (!inView()) return;
    lastClip = text;
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      toast(t("cmpRdpPane.copyFailed"));
    }
  }

  /** Ofrece al servidor el texto que haya en el portapapeles local (al volver a la ventana o al lienzo). */
  async function offerLocalClipboard() {
    if (!clipboardOn || ended || id === null || !inView()) return;
    let text: string;
    try {
      text = await navigator.clipboard.readText();
    } catch {
      return; // sin permiso o sin foco: se reintenta la próxima vez
    }
    const plan = clipboardToSend(text, lastClip);
    if (plan.send) {
      lastClip = text;
      send({ type: "clipboard", text });
    } else if (plan.tooBig && text !== lastClip) {
      lastClip = text;
      toast(t("cmpRdpPane.clipTooBig", { mib: RDP_CLIP_MAX_BYTES / 1024 / 1024 }));
    }
  }

  // Medida de pintado para el modo automático: media por fotograma, enviada cada segundo.
  let painted = 0;
  let paintMs = 0;
  function onFrames(buf: ArrayBuffer) {
    if (!ctx) return;
    const size = batchResize(buf);
    if (size) return setRemote(size.width, size.height);
    const t0 = performance.now();
    try {
      paintBatch(ctx, buf);
    } catch (e) {
      toast(errMsg(e));
      return;
    }
    paintMs += performance.now() - t0;
    painted++;
  }

  function onEvent(ev: RdpEvent) {
    switch (ev.type) {
      case "connected":
        clipboardOn = ev.clipboard;
        setRemote(ev.width, ev.height);
        patchLeaf(leaf, { status: { state: "open", negotiated: ev.negotiated, warnings: [] } });
        break;
      case "display":
        dynamic = ev.dynamic;
        requestResize(); // la ventana pudo cambiar mientras se negociaba el canal
        break;
      case "clipboard":
        void writeLocalClipboard(ev.text);
        break;
      case "stats":
        stats = ev;
        break;
      case "pointerDefault":
        cursor.setDefault();
        applyCursor();
        break;
      case "pointerHidden":
        cursor.setHidden();
        applyCursor();
        break;
      case "pointerImage":
        cursor.setImage(ev.id, ev.width, ev.height, ev.hotX, ev.hotY, ev.rgba);
        applyCursor();
        break;
      case "failed":
        finish({ state: "failed", text: ev.error.message });
        toast(ev.error.message);
        break;
      case "closed":
        finish({ state: "closed", text: ev.reason ? t("cmpRdpPane.endedReason", { reason: ev.reason }) : t("cmpRdpPane.closed") });
        break;
    }
  }

  function finish(status: { state: "closed" | "failed"; text: string }) {
    ended = true;
    id = null;
    stats = null;
    dynamic = false;
    resizer.cancel();
    patchLeaf(leaf, { status });
  }

  /** Ajusta el canvas a la ventana sin deformarlo (el tamaño del escritorio lo fija el servidor al conectar). */
  function fit() {
    if (!remote.width || !stage.clientWidth || !stage.clientHeight) return;
    const k = Math.min(stage.clientWidth / remote.width, stage.clientHeight / remote.height);
    shown = { width: Math.floor(remote.width * k), height: Math.floor(remote.height * k) };
    applyCursor();
  }

  async function start() {
    ended = false;
    dynamic = false;
    remote = { width: 0, height: 0 };
    cursor.reset();
    cursorCss = "default";
    patchLeaf(leaf, { status: { state: "connecting" } });
    if (leaf.target.kind === "local") {
      finish({ state: "failed", text: t("cmpRdpPane.onlySaved") });
      return;
    }
    try {
      const rid = await rdpOpen(leaf.target.kind === "saved" ? leaf.target.name : leaf.target.spec, stage.clientWidth, stage.clientHeight, onFrames, onEvent);
      // La pestaña pudo cerrarse mientras conectaba.
      if (!stage.isConnected) return void rdpClose(rid).catch(() => {});
      id = rid;
    } catch (e) {
      finish({ state: "failed", text: errMsg(e) });
      toast(errMsg(e));
    }
  }

  // ---- Entrada ----
  function onKey(e: KeyboardEvent, down: boolean) {
    // Repeticiones: Windows genera las suyas con la tecla mantenida (un solo KeyPressed repetido es válido).
    e.preventDefault();
    send({ type: "key", code: e.code, down });
  }
  let moveQueued = false;
  let lastMove: PointerEvent | null = null;
  function pos(e: PointerEvent | WheelEvent) {
    return toRemote(e.clientX, e.clientY, canvas.getBoundingClientRect(), remote);
  }
  function onMove(e: PointerEvent) {
    lastMove = e;
    if (moveQueued) return;
    moveQueued = true;
    requestAnimationFrame(() => {
      moveQueued = false;
      if (lastMove) send({ type: "mouseMove", ...pos(lastMove) });
    });
  }
  function onButton(e: PointerEvent, down: boolean) {
    e.preventDefault();
    if (down) canvas.setPointerCapture(e.pointerId);
    send({ type: "mouseMove", ...pos(e) });
    send({ type: "button", button: e.button, down });
  }
  function onWheel(e: WheelEvent) {
    e.preventDefault();
    if (e.deltaY) send({ type: "wheel", vertical: true, delta: wheelUnits(e.deltaY, e.deltaMode) });
    // Horizontal: en RDP positivo = derecha, al contrario que en vertical.
    if (e.deltaX) send({ type: "wheel", vertical: false, delta: -wheelUnits(e.deltaX, e.deltaMode) });
  }

  $effect(() => {
    if (active && app.view === "terminal" && app.activeTab === tabId && !ended) canvas?.focus();
  });

  onMount(() => {
    const ro = new ResizeObserver(() => {
      fit();
      requestResize();
    });
    ro.observe(stage);
    const timer = setInterval(() => {
      if (painted > 0) {
        send({ type: "painted", frames: painted, avgMs: paintMs / painted });
        painted = 0;
        paintMs = 0;
      }
    }, 1000);
    void start();
    return () => {
      clearInterval(timer);
      resizer.cancel();
      ro.disconnect();
      const rid = id;
      id = null;
      if (rid !== null) rdpClose(rid).catch(() => {});
    };
  });

  const STATE_LABEL = $derived({ connecting: t("cmpRdpPane.connecting"), open: t("cmpRdpPane.open"), closed: t("cmpRdpPane.stateClosed"), failed: t("cmpRdpPane.failed") });
</script>

<svelte:window onfocus={() => void offerLocalClipboard()} />

<div class="pane" class:active onfocusin={() => setActiveLeaf(tabId, leaf.id)} role="group" aria-label={t("cmpRdpPane.remoteDesktop", { title: leaf.title })}>
  <div class="stage" bind:this={stage}>
    <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_interactive_element_to_noninteractive_role -->
    <canvas
      bind:this={canvas}
      class:hidden={!remote.width}
      style="width:{shown.width}px;height:{shown.height}px;cursor:{cursorCss}"
      tabindex="0"
      role="application"
      aria-label={t("cmpRdpPane.remoteDesktopOf", { title: leaf.title })}
      onkeydown={(e) => onKey(e, true)}
      onkeyup={(e) => onKey(e, false)}
      onfocus={() => void offerLocalClipboard()}
      onblur={() => send({ type: "releaseAll" })}
      onpointermove={onMove}
      onpointerdown={(e) => onButton(e, true)}
      onpointerup={(e) => onButton(e, false)}
      onwheel={onWheel}
      oncontextmenu={(e) => e.preventDefault()}
    ></canvas>
    {#if !remote.width && leaf.status.state === "connecting"}<p class="msg">{t("cmpRdpPane.connectingRemote")}</p>{/if}
  </div>
  <div class="status {leaf.status.state}" role="status">
    <span class="dot {leaf.status.state}" aria-hidden="true"></span>
    <span class="state">{STATE_LABEL[leaf.status.state]}</span>
    {#if leaf.status.state === "closed" || leaf.status.state === "failed"}
      <span class="detail text">{leaf.status.text}</span>
      <button class="sbtn" onclick={() => void start()}>{t("cmpRdpPane.reconnect")}</button>
    {:else if stats}
      <span class="detail" title={negotiatedNote()}>{statsLabel(stats)}</span>
    {/if}
    {#if remote.width}
      <span class="dims" title={dynamic ? t("cmpRdpPane.dynamicTitle") : t("cmpRdpPane.scaledTitle")}>
        {remote.width}×{remote.height}{dynamic ? "" : t("cmpRdpPane.scaled")}
      </span>
    {/if}
  </div>
</div>

<style>
  .pane { position: relative; display: flex; flex-direction: column; flex: 1; min-width: 0; min-height: 0; overflow: hidden; background: var(--term-bg); }
  .stage { flex: 1; min-height: 0; display: flex; align-items: center; justify-content: center; overflow: hidden; }
  canvas { display: block; background: #000; outline: none; touch-action: none; }
  canvas.hidden { display: none; }
  canvas:focus-visible { box-shadow: 0 0 0 2px var(--accent); }
  .msg { color: var(--fg-dim); font-size: 13px; }
  .status {
    display: flex; align-items: center; gap: 8px; height: 26px; padding: 0 12px; flex: none;
    font-size: 11.5px; color: var(--fg-dim); background: var(--bg-sunken); border-top: 1px solid var(--border); white-space: nowrap; overflow: hidden;
  }
  .state { font-weight: 600; color: var(--fg); }
  .status.failed .state { color: var(--danger); }
  .detail { min-width: 0; overflow: hidden; text-overflow: ellipsis; font-family: var(--font-mono); font-size: 11px; cursor: help; }
  .detail.text { font-family: var(--font-ui); font-size: 11.5px; cursor: default; }
  .sbtn { height: 20px; padding: 0 8px; border: 0; border-radius: 4px; background: none; color: var(--fg-dim); font-size: 11.5px; flex: none; }
  .sbtn:hover { background: var(--bg-hover); color: var(--fg); }
  .dims { margin-left: auto; flex: none; font-family: var(--font-mono); font-size: 11px; color: var(--fg-faint); font-variant-numeric: tabular-nums; }
</style>
