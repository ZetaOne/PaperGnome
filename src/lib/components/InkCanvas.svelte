<script lang="ts" module>
  /** Once a stylus has been seen, fingers scroll instead of drawing (palm rejection). Shared by all canvases. */
  let penSeen = false;
</script>

<script lang="ts">
  import { onMount } from "svelte";
  import type { InkTool, Stroke, ToPx } from "$lib/ink";
  import { bounds, drawStroke, hitStroke, inLasso, isShape, moved, simplify } from "$lib/ink";

  let {
    wPx,
    hPx,
    k,
    strokes,
    toPx,
    toSurf,
    tool = null,
    color,
    width,
    fingerDraw = false,
    scroller,
    onchange,
  }: {
    wPx: number;
    hPx: number;
    /** screen px per surface unit */
    k: number;
    strokes: Stroke[];
    toPx: ToPx;
    toSurf: ToPx;
    /** null = not drawing; pointer events pass through to the page */
    tool?: InkTool | null;
    color: string;
    width: number;
    fingerDraw?: boolean;
    scroller?: HTMLElement;
    onchange: (next: Stroke[]) => void;
  } = $props();

  let canvas: HTMLCanvasElement | undefined = $state();
  let base: HTMLCanvasElement | null = null;
  let dpr = 1;

  let live: Stroke | null = null;
  let lasso: [number, number][] | null = null;
  let selected = $state<Set<number>>(new Set());
  let drag: { sx: number; sy: number; dx: number; dy: number } | null = null;
  let erased = new Set<number>();
  let mode: InkTool | "scroll" | null = null;
  let touchStart: { x: number; y: number; left: number; top: number } | null = null;
  let activePointer: number | null = null;

  onMount(() => {
    base = document.createElement("canvas");
  });

  // Rebuild the cached drawing whenever the strokes, zoom or selection change.
  $effect(() => {
    void strokes; void k; void wPx; void hPx; void selected;
    rebuildBase();
    paint();
  });

  $effect(() => {
    if (!tool || tool !== "lasso") { if (selected.size) selected = new Set(); }
  });

  function size(c: HTMLCanvasElement) {
    dpr = window.devicePixelRatio || 1;
    const w = Math.round(wPx * dpr), h = Math.round(hPx * dpr);
    if (c.width !== w || c.height !== h) { c.width = w; c.height = h; }
    const ctx = c.getContext("2d")!;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    return ctx;
  }

  function rebuildBase() {
    if (!base) return;
    const ctx = size(base);
    ctx.clearRect(0, 0, wPx, hPx);
    strokes.forEach((s, i) => {
      if (!selected.has(i) && !erased.has(i)) drawStroke(ctx, s, toPx, k);
    });
  }

  function paint() {
    if (!canvas || !base) return;
    const ctx = size(canvas);
    ctx.clearRect(0, 0, wPx, hPx);
    ctx.save();
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.drawImage(base, 0, 0);
    ctx.restore();
    if (selected.size) {
      const sel = [...selected].map((i) => strokes[i]).filter(Boolean).map((s) => (drag ? moved(s, drag.dx, drag.dy) : s));
      for (const s of sel) drawStroke(ctx, s, toPx, k);
      const b = bounds(sel);
      if (b) {
        const [ax, ay] = toPx(b[0], b[1]);
        const [bx, by] = toPx(b[2], b[3]);
        ctx.save();
        ctx.setLineDash([5, 4]);
        ctx.strokeStyle = "#3584e4";
        ctx.lineWidth = 1;
        ctx.strokeRect(Math.min(ax, bx) - 6, Math.min(ay, by) - 6, Math.abs(bx - ax) + 12, Math.abs(by - ay) + 12);
        ctx.restore();
      }
    }
    if (live) drawStroke(ctx, live, toPx, k);
    if (lasso && lasso.length > 1) {
      ctx.save();
      ctx.setLineDash([4, 4]);
      ctx.strokeStyle = "#3584e4";
      ctx.fillStyle = "rgb(53 132 228 / 0.08)";
      ctx.beginPath();
      lasso.forEach(([x, y], i) => { const [px, py] = toPx(x, y); if (i) ctx.lineTo(px, py); else ctx.moveTo(px, py); });
      ctx.closePath();
      ctx.fill();
      ctx.stroke();
      ctx.restore();
    }
  }

  function pos(e: PointerEvent): [number, number, number] {
    const r = canvas!.getBoundingClientRect();
    const [x, y] = toSurf(e.clientX - r.left, e.clientY - r.top);
    const pr = e.pointerType === "pen" ? e.pressure || 0.5 : 0.5;
    return [x, y, pr];
  }

  function eraseAt(x: number, y: number) {
    const r = 8 / k;
    let changed = false;
    strokes.forEach((s, i) => {
      if (!erased.has(i) && hitStroke(s, x, y, r)) { erased.add(i); changed = true; }
    });
    if (changed) { rebuildBase(); paint(); }
  }

  function selectionBox() {
    const b = bounds([...selected].map((i) => strokes[i]).filter(Boolean));
    if (!b) return null;
    const pad = 8 / k;
    return [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad];
  }

  function down(e: PointerEvent) {
    if (!tool || activePointer != null) return;
    if (e.pointerType === "touch" && (penSeen || !fingerDraw)) {
      // Palm / finger: scroll the page by hand (the canvas blocks native panning while drawing).
      mode = "scroll";
      touchStart = { x: e.clientX, y: e.clientY, left: scroller?.scrollLeft ?? 0, top: scroller?.scrollTop ?? 0 };
      activePointer = e.pointerId;
      canvas!.setPointerCapture(e.pointerId);
      return;
    }
    if (e.pointerType === "pen") penSeen = true;
    e.preventDefault();
    e.stopPropagation();
    activePointer = e.pointerId;
    canvas!.setPointerCapture(e.pointerId);
    const eraserButton = e.pointerType === "pen" && (e.button === 5 || (e.buttons & 32) !== 0);
    mode = eraserButton ? "eraser" : tool;
    const [x, y, pr] = pos(e);
    if (mode === "pen" || mode === "marker") {
      live = { t: mode, c: color, w: width, p: [x, y, pr] };
    } else if (isShape(mode)) {
      live = { t: mode, c: color, w: width, p: [x, y, 0.5, x, y, 0.5] };
    } else if (mode === "eraser") {
      erased = new Set();
      eraseAt(x, y);
    } else if (mode === "lasso") {
      const b = selectionBox();
      const inside = b && (() => {
        const xs = [b[0], b[2]].sort((a, c) => a - c), ys = [b[1], b[3]].sort((a, c) => a - c);
        return x >= xs[0] && x <= xs[1] && y >= ys[0] && y <= ys[1];
      })();
      if (inside) drag = { sx: x, sy: y, dx: 0, dy: 0 };
      else { selected = new Set(); lasso = [[x, y]]; }
    }
    paint();
  }

  function move(e: PointerEvent) {
    if (e.pointerId !== activePointer) return;
    if (mode === "scroll" && touchStart && scroller) {
      scroller.scrollTop = touchStart.top - (e.clientY - touchStart.y);
      scroller.scrollLeft = touchStart.left - (e.clientX - touchStart.x);
      return;
    }
    e.preventDefault();
    const events = (e.getCoalescedEvents?.() ?? []).length ? e.getCoalescedEvents() : [e];
    for (const ev of events) {
      const [x, y, pr] = pos(ev);
      if (live && (live.t === "pen" || live.t === "marker")) live.p.push(x, y, pr);
      else if (live) { live.p[3] = x; live.p[4] = y; }
      else if (mode === "eraser") eraseAt(x, y);
      else if (drag) { drag.dx = x - drag.sx; drag.dy = y - drag.sy; }
      else if (lasso) lasso.push([x, y]);
    }
    paint();
  }

  function up(e: PointerEvent) {
    if (e.pointerId !== activePointer) return;
    activePointer = null;
    const m = mode;
    mode = null;
    if (m === "scroll") { touchStart = null; return; }
    if (live) {
      const s = live;
      live = null;
      if (s.t === "pen" || s.t === "marker") s.p = simplify(s.p, 0.6 / k);
      const tooSmall = isShape(s.t) && Math.hypot(s.p[3] - s.p[0], s.p[4] - s.p[1]) < 2 / k;
      if (!tooSmall) onchange([...strokes, s]);
      else paint();
    } else if (m === "eraser") {
      if (erased.size) onchange(strokes.filter((_, i) => !erased.has(i)));
      erased = new Set();
    } else if (drag) {
      const { dx, dy } = drag;
      drag = null;
      if (Math.abs(dx) + Math.abs(dy) > 0) onchange(strokes.map((s, i) => (selected.has(i) ? moved(s, dx, dy) : s)));
      else paint();
    } else if (lasso) {
      const poly = lasso;
      lasso = null;
      const pick = new Set<number>();
      if (poly.length > 2) strokes.forEach((s, i) => inLasso(s, poly) && pick.add(i));
      selected = pick;
      paint();
    }
  }

  function onKey(e: KeyboardEvent) {
    if (!selected.size || (e.target as HTMLElement)?.matches?.("input, textarea")) return;
    if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      const sel = selected;
      selected = new Set();
      onchange(strokes.filter((_, i) => !sel.has(i)));
    } else if (e.key === "Escape") {
      selected = new Set();
      e.stopPropagation();
    }
  }
</script>

<svelte:window onkeydowncapture={onKey} />

<canvas bind:this={canvas} class="ink" class:active={!!tool} class:lasso={tool === "lasso"} class:eraser={tool === "eraser"}
        style:width="{wPx}px" style:height="{hPx}px"
        onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}></canvas>

<style>
  .ink { position: absolute; left: 0; top: 0; z-index: 4; pointer-events: none; touch-action: auto; }
  .ink.active { pointer-events: auto; touch-action: none; cursor: crosshair; }
  .ink.lasso { cursor: default; }
  .ink.eraser { cursor: cell; }
</style>
