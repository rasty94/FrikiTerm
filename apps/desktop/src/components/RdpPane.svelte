<script lang="ts">
  import { onMount } from "svelte";
  import { rdpClose, rdpInput, rdpOpen } from "../lib/api";
  import type { RdpEvent, RdpId, RdpInput } from "../lib/types";
  import { app, patchLeaf, setActiveLeaf, toast, type Leaf } from "../lib/state.svelte";
  import { NEGOTIATED_NOTE, paintBatch, statsLabel, toRemote, wheelUnits, type RdpStatsView } from "../lib/rdp";
  import { errMsg } from "../lib/session";
  import { RemoteCursor } from "../lib/rdpCursor";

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
  const active = $derived(app.tabs.find((t) => t.id === tabId)?.activeLeaf === leaf.id);

  const send = (input: RdpInput) => {
    if (id !== null) rdpInput(id, input).catch(() => {});
  };

  // Medida de pintado para el modo automático: media por fotograma, enviada cada segundo.
  let painted = 0;
  let paintMs = 0;
  function onFrames(buf: ArrayBuffer) {
    if (!ctx) return;
    const t = performance.now();
    try {
      paintBatch(ctx, buf);
    } catch (e) {
      toast(errMsg(e));
      return;
    }
    paintMs += performance.now() - t;
    painted++;
  }

  function onEvent(ev: RdpEvent) {
    switch (ev.type) {
      case "connected":
        remote = { width: ev.width, height: ev.height };
        canvas.width = ev.width;
        canvas.height = ev.height;
        ctx = canvas.getContext("2d", { alpha: false });
        fit();
        patchLeaf(leaf, { status: { state: "open", negotiated: ev.negotiated, warnings: [] } });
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
        finish({ state: "closed", text: ev.reason ? `Sesión terminada: ${ev.reason}` : "Sesión cerrada" });
        break;
    }
  }

  function finish(status: { state: "closed" | "failed"; text: string }) {
    ended = true;
    id = null;
    stats = null;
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
    remote = { width: 0, height: 0 };
    cursor.reset();
    cursorCss = "default";
    patchLeaf(leaf, { status: { state: "connecting" } });
    if (leaf.target.kind !== "saved") {
      finish({ state: "failed", text: "RDP solo se abre desde un host guardado" });
      return;
    }
    try {
      const rid = await rdpOpen(leaf.target.name, stage.clientWidth, stage.clientHeight, onFrames, onEvent);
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
    const ro = new ResizeObserver(fit);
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
      ro.disconnect();
      const rid = id;
      id = null;
      if (rid !== null) rdpClose(rid).catch(() => {});
    };
  });

  const STATE_LABEL = { connecting: "Conectando", open: "Conectado", closed: "Cerrada", failed: "Error" } as const;
</script>

<div class="pane" class:active onfocusin={() => setActiveLeaf(tabId, leaf.id)} role="group" aria-label="Escritorio remoto {leaf.title}">
  <div class="stage" bind:this={stage}>
    <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_interactive_element_to_noninteractive_role -->
    <canvas
      bind:this={canvas}
      class:hidden={!remote.width}
      style="width:{shown.width}px;height:{shown.height}px;cursor:{cursorCss}"
      tabindex="0"
      role="application"
      aria-label="Escritorio remoto de {leaf.title}"
      onkeydown={(e) => onKey(e, true)}
      onkeyup={(e) => onKey(e, false)}
      onblur={() => send({ type: "releaseAll" })}
      onpointermove={onMove}
      onpointerdown={(e) => onButton(e, true)}
      onpointerup={(e) => onButton(e, false)}
      onwheel={onWheel}
      oncontextmenu={(e) => e.preventDefault()}
    ></canvas>
    {#if !remote.width && leaf.status.state === "connecting"}<p class="msg">Conectando con el escritorio remoto…</p>{/if}
  </div>
  <div class="status {leaf.status.state}" role="status">
    <span class="dot {leaf.status.state}" aria-hidden="true"></span>
    <span class="state">{STATE_LABEL[leaf.status.state]}</span>
    {#if leaf.status.state === "closed" || leaf.status.state === "failed"}
      <span class="detail text">{leaf.status.text}</span>
      <button class="sbtn" onclick={() => void start()}>Reconectar</button>
    {:else if stats}
      <span class="detail" title={NEGOTIATED_NOTE}>{statsLabel(stats)}</span>
    {/if}
    {#if remote.width}<span class="dims">{remote.width}×{remote.height}</span>{/if}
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
