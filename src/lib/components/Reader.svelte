<script lang="ts">
  import { onMount, tick } from "svelte";
  import * as pdfjs from "pdfjs-dist/legacy/build/pdf.mjs";
  import type { PDFDocumentProxy, PageViewport } from "pdfjs-dist/legacy/build/pdf.mjs";
  import workerSrc from "pdfjs-dist/legacy/build/pdf.worker.min.mjs?url";
  import "$lib/pdf-text-layer.css";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import * as api from "$lib/api";
  import type { Annotation, FocusInfo, HlColor, Paper } from "$lib/api";
  import InkCanvas from "./InkCanvas.svelte";
  import Notebook from "./Notebook.svelte";
  import { INK_COLORS, INK_WIDTHS, type InkTool, type Stroke } from "$lib/ink";

  pdfjs.GlobalWorkerOptions.workerSrc = workerSrc;

  let {
    paper,
    path,
    startPage = 1,
    mobile = false,
    onclose,
    onnotify,
    onfocuschange,
    onrefs,
  }: {
    paper: Paper;
    path: string;
    startPage?: number;
    mobile?: boolean;
    onclose: () => void;
    onnotify: (msg: string) => void;
    onfocuschange: () => void;
    onrefs: () => void;
  } = $props();

  type Rect4 = [number, number, number, number];

  // pdf.js objects must stay out of Svelte's proxies.
  let doc: PDFDocumentProxy | null = null;
  let task: ReturnType<typeof pdfjs.getDocument> | null = null;
  let loadError = $state<string | null>(null);
  let numPages = $state(0);
  let base = $state({ w: 612, h: 792 }); // first page size at scale 1, used for placeholders
  let scale = $state(1.2);
  let vps = $state.raw<Record<number, PageViewport>>({}); // viewports of rendered pages
  let current = $state(1);
  let pageInput = $state("1");

  let annots = $state<Annotation[]>([]);
  let focus = $state<FocusInfo | null>(null);
  type Tool = "select" | "highlight" | "note" | "clip" | InkTool;
  let tool = $state<Tool>("select");
  const INK_TOOLS: InkTool[] = ["pen", "marker", "eraser", "lasso", "line", "arrow", "rect", "ellipse"];
  const inkTool = $derived<InkTool | null>((INK_TOOLS as string[]).includes(tool) ? (tool as InkTool) : null);
  let penColor = $state(INK_COLORS[0]);
  let penWidth = $state(INK_WIDTHS[1].id);
  let fingerDraw = $state(false);
  let shapesOpen = $state(false);
  let notebookOpen = $state(false);
  let inkPdf = $state.raw<Record<number, Stroke[]>>({});
  let notebook = $state.raw<Stroke[][]>([[]]);
  type Undo = { surface: "pdf" | "notebook"; page: number; before: Stroke[]; after: Stroke[] };
  let undoStack: Undo[] = [];
  let redoStack: Undo[] = [];
  let canUndo = $state(false);
  let canRedo = $state(false);
  let live = $state.raw(new Set<number>()); // pages near the viewport (get ink canvases)
  let color = $state<HlColor>("yellow");
  let panelOpen = $state(false);
  let panelFilter = $state<HlColor | "all">("all");

  type Popup =
    | { type: "selection"; x: number; y: number }
    | { type: "annotation"; x: number; y: number; id: number };
  let popup = $state<Popup | null>(null);
  let editingComment = $state("");
  let flashId = $state<number | null>(null);

  let viewer: HTMLDivElement | undefined = $state();
  let innerW = $state(1280);
  const pageEls = new Map<number, HTMLDivElement>();
  const renderedAt = new Map<number, number>(); // page -> scale it was rendered at
  const visible = new Set<number>();
  let observer: IntersectionObserver | null = null;

  const posKey = $derived(`papergnome:pos:${paper.id}`);

  // ---- loading ------------------------------------------------------------------

  onMount(() => {
    let cancelled = false;
    (async () => {
      try {
        const buf = await api.readPaperFile(path);
        task = pdfjs.getDocument({ data: new Uint8Array(buf) });
        const loaded = await task.promise;
        if (cancelled) return;
        doc = loaded;
        const first = await loaded.getPage(1);
        const vp = first.getViewport({ scale: 1 });
        base = { w: vp.width, h: vp.height };
        numPages = loaded.numPages;
        await tick();
        if (!mobile && window.innerWidth > 900) panelOpen = true;
        await tick();
        fitWidth(true);
        let start = startPage;
        if (start <= 1) {
          try { start = Number(localStorage.getItem(posKey)) || 1; } catch {}
        }
        await tick();
        observePages();
        goTo(Math.min(Math.max(1, start), numPages), false);
      } catch (e) {
        loadError = api.errMsg(e);
      }
    })();
    refreshAnnots();
    refreshFocus();
    loadInk();
    return () => {
      cancelled = true;
      observer?.disconnect();
      task?.destroy();
    };
  });

  // Re-fit the page when the notebook pane opens or closes.
  let fittedFor: boolean | null = null;
  $effect(() => {
    const open = notebookOpen;
    if (!numPages || fittedFor === open) return;
    const first = fittedFor === null;
    fittedFor = open;
    if (!first) tick().then(() => fitWidth(true));
  });

  async function loadInk() {
    try {
      const pdf = await api.getInk(paper.id, "pdf");
      inkPdf = Object.fromEntries(pdf.map((p) => [p.page, p.strokes]));
      const nb = await api.getInk(paper.id, "notebook");
      if (nb.length) {
        const pages: Stroke[][] = [];
        for (const p of nb) pages[p.page] = p.strokes;
        notebook = Array.from({ length: pages.length }, (_, i) => pages[i] ?? []);
      }
    } catch (e) { onnotify(api.errMsg(e)); }
  }

  // ---- handwriting -----------------------------------------------------------------------

  const saveTimers = new Map<string, ReturnType<typeof setTimeout>>();
  const pendingSaves = new Map<string, () => Promise<void>>();
  function scheduleSave(surface: "pdf" | "notebook", page: number, strokes: Stroke[]) {
    const key = `${surface}:${page}`;
    clearTimeout(saveTimers.get(key));
    const run = () => api.saveInk(paper.id, surface, page, strokes).catch((e) => onnotify(api.errMsg(e))).finally(() => pendingSaves.delete(key));
    pendingSaves.set(key, run);
    saveTimers.set(key, setTimeout(run, 700));
  }
  async function flushSaves() {
    for (const t of saveTimers.values()) clearTimeout(t);
    await Promise.all([...pendingSaves.values()].map((f) => f()));
  }

  function applyInk(surface: "pdf" | "notebook", page: number, strokes: Stroke[]) {
    if (surface === "pdf") inkPdf = { ...inkPdf, [page]: strokes };
    else notebook = notebook.map((s, i) => (i === page ? strokes : s));
    scheduleSave(surface, page, strokes);
  }

  function inkChange(surface: "pdf" | "notebook", page: number, next: Stroke[]) {
    const before = surface === "pdf" ? inkPdf[page] ?? [] : notebook[page] ?? [];
    undoStack.push({ surface, page, before, after: next });
    if (undoStack.length > 200) undoStack.shift();
    redoStack = [];
    canUndo = true; canRedo = false;
    applyInk(surface, page, next);
  }

  function undo() {
    const u = undoStack.pop();
    if (!u) return;
    redoStack.push(u);
    applyInk(u.surface, u.page, u.before);
    canUndo = undoStack.length > 0; canRedo = true;
  }
  function redo() {
    const u = redoStack.pop();
    if (!u) return;
    undoStack.push(u);
    applyInk(u.surface, u.page, u.after);
    canUndo = true; canRedo = redoStack.length > 0;
  }

  function addNotebookPage() {
    notebook = [...notebook, []];
    scheduleSave("notebook", notebook.length - 1, []);
  }
  async function deleteNotebookPage(i: number) {
    if ((notebook[i]?.length ?? 0) > 0 && !window.confirm(`Delete notebook page ${i + 1}?`)) return;
    await flushSaves();
    try {
      await api.deleteNotebookPage(paper.id, i);
      notebook = notebook.filter((_, j) => j !== i);
      if (!notebook.length) addNotebookPage();
      undoStack = undoStack.filter((u) => u.surface !== "notebook");
      redoStack = redoStack.filter((u) => u.surface !== "notebook");
      canUndo = undoStack.length > 0; canRedo = redoStack.length > 0;
    } catch (e) { onnotify(api.errMsg(e)); }
  }

  // ---- figure clipping -----------------------------------------------------------------------

  let clip = $state<{ page: number; x0: number; y0: number; x1: number; y1: number } | null>(null);
  let clipPointer: number | null = null;

  function clipDown(e: PointerEvent, n: number) {
    if (tool !== "clip") return;
    const el = pageEls.get(n);
    if (!el) return;
    e.preventDefault();
    const b = el.getBoundingClientRect();
    const x = e.clientX - b.left, y = e.clientY - b.top;
    clip = { page: n, x0: x, y0: y, x1: x, y1: y };
    clipPointer = e.pointerId;
    el.setPointerCapture(e.pointerId);
  }
  function clipMove(e: PointerEvent, n: number) {
    if (!clip || clip.page !== n || e.pointerId !== clipPointer) return;
    const b = pageEls.get(n)!.getBoundingClientRect();
    clip = { ...clip, x1: Math.min(Math.max(0, e.clientX - b.left), b.width), y1: Math.min(Math.max(0, e.clientY - b.top), b.height) };
  }
  async function clipUp(e: PointerEvent, n: number) {
    if (!clip || clip.page !== n || e.pointerId !== clipPointer) return;
    clipPointer = null;
    const c = clip;
    const l = Math.min(c.x0, c.x1), t = Math.min(c.y0, c.y1), w = Math.abs(c.x1 - c.x0), h = Math.abs(c.y1 - c.y0);
    if (w < 8 || h < 8 || !doc) { clip = null; return; }
    try {
      const page = await doc.getPage(n);
      const R = 3; // ~216 dpi
      const f = R / scale;
      const vp = page.getViewport({ scale: R, offsetX: -l * f, offsetY: -t * f });
      const canvas = document.createElement("canvas");
      canvas.width = Math.round(w * f);
      canvas.height = Math.round(h * f);
      await page.render({ canvas, viewport: vp }).promise;
      const blob: Blob = await new Promise((res, rej) => canvas.toBlob((b) => (b ? res(b) : rej(new Error("Couldn't make the image"))), "image/png"));
      const path = await api.saveFigure(paper.id, n, new Uint8Array(await blob.arrayBuffer()));
      try { await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]); } catch {}
      onnotify(`Figure saved: ${path.split(/[\\/]/).slice(-2).join("/")}`);
      if (focus?.state !== "active") { await refreshFocus(); onfocuschange(); }
    } catch (err) { onnotify(api.errMsg(err)); }
    clip = null;
  }

  async function refreshAnnots() {
    annots = await api.listAnnotations(paper.id).catch(() => []);
  }
  async function refreshFocus() {
    focus = await api.focusInfo(paper.id).catch(() => null);
  }

  function observePages() {
    observer?.disconnect();
    observer = new IntersectionObserver(
      (entries) => {
        for (const en of entries) {
          const n = Number((en.target as HTMLElement).dataset.page);
          if (en.isIntersecting) { visible.add(n); renderPage(n); }
          else { visible.delete(n); unrenderPage(n); }
        }
        live = new Set(visible);
      },
      { root: viewer, rootMargin: "120% 0px" },
    );
    for (const el of pageEls.values()) observer.observe(el);
  }

  function pageRef(el: HTMLDivElement, n: number) {
    pageEls.set(n, el);
    observer?.observe(el);
    return { destroy() { observer?.unobserve(el); pageEls.delete(n); } };
  }

  async function renderPage(n: number) {
    const el = pageEls.get(n);
    if (!doc || !el || renderedAt.get(n) === scale) return;
    const s = scale;
    renderedAt.set(n, s);
    try {
      const page = await doc.getPage(n);
      const vp = page.getViewport({ scale: s });
      const dpr = window.devicePixelRatio || 1;
      const canvas = document.createElement("canvas");
      canvas.width = Math.floor(vp.width * dpr);
      canvas.height = Math.floor(vp.height * dpr);
      canvas.style.width = `${vp.width}px`;
      canvas.style.height = `${vp.height}px`;
      await page.render({ canvas, viewport: vp, transform: dpr !== 1 ? [dpr, 0, 0, dpr, 0, 0] : undefined }).promise;
      if (renderedAt.get(n) !== s) return; // zoom changed meanwhile
      el.querySelector("canvas")?.remove();
      el.prepend(canvas);
      const tl = el.querySelector(".textLayer") as HTMLDivElement;
      tl.replaceChildren();
      vps = { ...vps, [n]: vp };
      const text = new pdfjs.TextLayer({ textContentSource: page.streamTextContent(), container: tl, viewport: vp });
      await text.render();
      // As in PDF.js's viewer: an end-of-content block keeps drag-selection sane over blank
      // areas (without it WebKit/Chromium jump the selection to the top of the page).
      const end = document.createElement("div");
      end.className = "endOfContent";
      tl.append(end);
      endDivs.set(tl, end);
    } catch (e) {
      renderedAt.delete(n);
      console.warn("page", n, e);
    }
  }

  function unrenderPage(n: number) {
    if (!renderedAt.has(n)) return;
    renderedAt.delete(n);
    const el = pageEls.get(n);
    el?.querySelector("canvas")?.remove();
    const tl = el?.querySelector(".textLayer") as HTMLDivElement | null;
    if (tl) { endDivs.delete(tl); tl.replaceChildren(); }
  }

  // ---- PDF.js selection helper (port of TextLayerBuilder's global selection listener) ----
  const endDivs = new Map<HTMLDivElement, HTMLDivElement>();
  let prevRange: Range | null = null;

  function resetEnd(tl: HTMLDivElement, end: HTMLDivElement) {
    tl.append(end);
    end.style.width = "";
    end.style.height = "";
    tl.classList.remove("selecting");
  }

  function trackSelection() {
    const sel = document.getSelection();
    if (!sel || sel.rangeCount === 0) {
      for (const [tl, end] of endDivs) resetEnd(tl, end);
      return;
    }
    const range = sel.getRangeAt(0);
    for (const [tl, end] of endDivs) {
      if (range.intersectsNode(tl)) tl.classList.add("selecting");
      else resetEnd(tl, end);
    }
    const modifyStart = !!prevRange && (
      range.compareBoundaryPoints(Range.END_TO_END, prevRange) === 0 ||
      range.compareBoundaryPoints(Range.START_TO_END, prevRange) === 0);
    let anchor: Node | null = modifyStart ? range.startContainer : range.endContainer;
    if (anchor?.nodeType === Node.TEXT_NODE) anchor = anchor.parentNode;
    const tl = (anchor as Element | null)?.parentElement?.closest(".textLayer") as HTMLDivElement | null;
    const end = tl ? endDivs.get(tl) : undefined;
    if (tl && end && anchor && anchor !== tl && (anchor as Element).parentElement) {
      end.style.width = tl.style.width;
      end.style.height = tl.style.height;
      (anchor as Element).parentElement!.insertBefore(end, modifyStart ? anchor : anchor.nextSibling);
    }
    prevRange = range.cloneRange();
  }

  function endSelecting() {
    for (const [tl, end] of endDivs) resetEnd(tl, end);
  }

  // ---- navigation & zoom ----------------------------------------------------------

  const pageSize = (n: number) => {
    const vp = vps[n];
    return vp && vp.scale === scale ? { w: vp.width, h: vp.height } : { w: base.w * scale, h: base.h * scale };
  };

  function goTo(n: number, smooth = true) {
    const el = pageEls.get(n);
    if (!el || !viewer) return;
    viewer.scrollTo({ top: el.offsetTop - 12, behavior: smooth ? "smooth" : "auto" });
    current = n;
    pageInput = String(n);
  }

  let scrollRaf = 0;
  function onScroll() {
    cancelAnimationFrame(scrollRaf);
    scrollRaf = requestAnimationFrame(() => {
      if (!viewer) return;
      const y = viewer.scrollTop + viewer.clientHeight * 0.3;
      let lo = 1, hi = numPages;
      while (lo < hi) {
        const mid = Math.ceil((lo + hi) / 2);
        if ((pageEls.get(mid)?.offsetTop ?? 0) <= y) lo = mid; else hi = mid - 1;
      }
      if (current !== lo) {
        current = lo;
        pageInput = String(lo);
        try { localStorage.setItem(posKey, String(lo)); } catch {}
      }
      if (popup?.type === "selection") popup = null;
    });
  }

  async function setScale(s: number) {
    const next = Math.min(4, Math.max(0.4, Math.round(s * 100) / 100));
    if (next === scale) return;
    const keep = current;
    const el = pageEls.get(keep);
    const frac = el && viewer ? (viewer.scrollTop - el.offsetTop) / el.offsetHeight : 0;
    scale = next;
    await tick();
    const el2 = pageEls.get(keep);
    if (el2 && viewer) viewer.scrollTop = el2.offsetTop + frac * el2.offsetHeight;
    for (const n of visible) renderPage(n);
  }

  /** Fit the page width; on first open cap it so wide windows don't get giant pages. */
  function fitWidth(initial = false) {
    if (!viewer) return;
    const avail = viewer.clientWidth - (mobile ? 8 : 48);
    const fit = avail / base.w;
    setScale(initial && !mobile ? Math.min(fit, 1.6) : fit);
  }

  function onWheel(e: WheelEvent) {
    if (!e.ctrlKey) return;
    e.preventDefault();
    setScale(scale * (e.deltaY < 0 ? 1.1 : 1 / 1.1));
  }

  // ---- selection -> highlight ---------------------------------------------------------

  /** Boxes and text of the selected part of each text node; lines are joined with spaces. */
  function textRects(r: Range, root: Element): { rects: DOMRect[]; text: string } {
    const rects: DOMRect[] = [];
    let text = "";
    let lastMid: number | null = null;
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (!r.intersectsNode(node)) continue;
      const sub = document.createRange();
      sub.selectNodeContents(node);
      if (node === r.startContainer) sub.setStart(node, r.startOffset);
      if (node === r.endContainer) sub.setEnd(node, r.endOffset);
      const qs = [...sub.getClientRects()].filter((q) => q.width > 0.5 && q.height > 0.5);
      if (!qs.length) continue;
      rects.push(...qs);
      const piece = sub.toString();
      const mid = (qs[0].top + qs[0].bottom) / 2;
      const newLine = lastMid != null && Math.abs(mid - lastMid) > qs[0].height * 0.6;
      if (newLine && text && !/[\s-]$/.test(text)) text += " ";
      text += piece;
      lastMid = mid;
    }
    return { rects, text: text.replace(/\s+/g, " ").trim() };
  }

  /** Merge word boxes into one box per line. Input/output: [left, top, right, bottom] in page px. */
  function mergeLines(rs: Rect4[]): Rect4[] {
    rs.sort((a, b) => a[1] - b[1] || a[0] - b[0]);
    const out: Rect4[] = [];
    for (const r of rs) {
      const h = r[3] - r[1];
      const last = out[out.length - 1];
      if (last) {
        const lh = last[3] - last[1];
        const sameLine = Math.abs((last[1] + last[3]) / 2 - (r[1] + r[3]) / 2) < Math.min(h, lh) * 0.6;
        if (sameLine && r[0] - last[2] < Math.max(h, lh) * 2) {
          last[0] = Math.min(last[0], r[0]); last[1] = Math.min(last[1], r[1]);
          last[2] = Math.max(last[2], r[2]); last[3] = Math.max(last[3], r[3]);
          continue;
        }
      }
      out.push([...r] as Rect4);
    }
    return out;
  }

  type Part = { page: number; rects: Rect4[]; text: string };
  function selectionParts(): Part[] {
    const sel = getSelection();
    if (!sel || sel.isCollapsed || !sel.rangeCount) return [];
    const range = sel.getRangeAt(0);
    const parts: Part[] = [];
    for (const [n, el] of pageEls) {
      const tl = el.querySelector(".textLayer");
      const vp = vps[n];
      if (!tl || !vp || !range.intersectsNode(tl)) continue;
      const r = range.cloneRange();
      if (!tl.contains(range.startContainer)) r.setStart(tl, 0);
      if (!tl.contains(range.endContainer)) r.setEnd(tl, tl.childNodes.length);
      const box = el.getBoundingClientRect();
      const sel = textRects(r, tl);
      const px = mergeLines(sel.rects.map((q) => [q.left - box.left, q.top - box.top, q.right - box.left, q.bottom - box.top]));
      if (!px.length) continue;
      const rects = px.map(([l, t, rr, b]) => {
        const [x1, y1] = vp.convertToPdfPoint(l, b);
        const [x2, y2] = vp.convertToPdfPoint(rr, t);
        return [Math.min(x1, x2), Math.min(y1, y2), Math.max(x1, x2), Math.max(y1, y2)] as Rect4;
      });
      parts.push({ page: n, rects, text: sel.text });
    }
    return parts.sort((a, b) => a.page - b.page);
  }

  let pointerDown = false;
  let selTimer: ReturnType<typeof setTimeout>;

  function afterSelect() {
    const sel = getSelection();
    if (!sel || sel.isCollapsed || !viewer?.contains(sel.anchorNode)) return;
    if (tool === "highlight") { createFromSelection(color); return; }
    const rects = sel.getRangeAt(0).getClientRects();
    const last = rects[rects.length - 1];
    if (!last) return;
    popup = { type: "selection", ...clampPopup(last.right, last.bottom + 8) };
  }

  function clampPopup(x: number, y: number) {
    return { x: Math.min(Math.max(8, x - 120), window.innerWidth - 270), y: Math.min(y, window.innerHeight - 220) };
  }

  function onSelectionChange() {
    trackSelection();
    clearTimeout(selTimer);
    if (pointerDown) return;
    selTimer = setTimeout(afterSelect, mobile ? 450 : 250); // touch / keyboard selections
  }

  async function createFromSelection(c: HlColor, withNote = false) {
    const parts = selectionParts();
    popup = null;
    if (!parts.length) return;
    getSelection()?.removeAllRanges();
    let last: Annotation | null = null;
    for (const p of parts) {
      try {
        last = await api.addAnnotation({ paper_id: paper.id, page: p.page, kind: "highlight", color: c, rects: p.rects, text: p.text, comment: "" });
        annots = [...annots, last];
      } catch (e) { onnotify(api.errMsg(e)); }
    }
    color = c;
    await refreshFocus();
    if (withNote && last) openAnnotation(last, window.innerWidth / 2, window.innerHeight / 3);
  }

  function copySelection() {
    const t = getSelection()?.toString() ?? "";
    navigator.clipboard?.writeText(t).then(() => onnotify("Copied"), () => {});
    popup = null;
  }

  // ---- clicking on pages: open highlights, place notes ------------------------------------

  function hit(n: number, px: number, py: number): Annotation | null {
    const vp = vps[n];
    if (!vp) return null;
    const [x, y] = vp.convertToPdfPoint(px, py);
    const tol = 3 / scale;
    const onPage = annots.filter((a) => a.page === n);
    return onPage.findLast((a) => a.rects.some((r) =>
      a.kind === "note"
        ? Math.abs(x - r[0]) < 14 / scale + 8 && Math.abs(y - r[1]) < 14 / scale + 8
        : x >= r[0] - tol && x <= r[2] + tol && y >= r[1] - tol && y <= r[3] + tol)) ?? null;
  }

  async function onPageClick(e: MouseEvent, n: number) {
    if (inkTool || tool === "clip") return;
    if (getSelection()?.isCollapsed === false) return;
    const el = pageEls.get(n);
    const vp = vps[n];
    if (!el || !vp) return;
    const box = el.getBoundingClientRect();
    const px = e.clientX - box.left, py = e.clientY - box.top;
    if (tool === "note") {
      const [x, y] = vp.convertToPdfPoint(px, py);
      try {
        const a = await api.addAnnotation({ paper_id: paper.id, page: n, kind: "note", color, rects: [[x, y, x, y]], text: "", comment: "" });
        annots = [...annots, a];
        tool = "select";
        openAnnotation(a, e.clientX, e.clientY);
      } catch (err) { onnotify(api.errMsg(err)); }
      return;
    }
    const a = hit(n, px, py);
    if (a) openAnnotation(a, e.clientX, e.clientY);
    else popup = null;
  }

  async function openAnnotation(a: Annotation, x: number, y: number) {
    editingComment = a.comment;
    popup = { type: "annotation", id: a.id, ...clampPopup(x + 120, y + 12) };
    await tick();
    (document.querySelector(".popup textarea") as HTMLTextAreaElement | null)?.focus();
  }

  const popupAnnot = $derived(popup?.type === "annotation" ? annots.find((a) => a.id === (popup as { id: number }).id) ?? null : null);

  async function patchAnnot(id: number, patch: { color?: HlColor; comment?: string }) {
    try {
      const a = await api.updateAnnotation(id, patch);
      annots = annots.map((x) => (x.id === id ? a : x));
      if (patch.color) color = patch.color;
      if (patch.comment !== undefined) refreshFocus();
    } catch (e) { onnotify(api.errMsg(e)); }
  }

  async function removeAnnot(id: number) {
    try {
      await api.deleteAnnotation(id);
      annots = annots.filter((x) => x.id !== id);
      if (popup?.type === "annotation" && popup.id === id) popup = null;
      refreshFocus();
    } catch (e) { onnotify(api.errMsg(e)); }
  }

  async function saveComment() {
    if (popupAnnot && editingComment !== popupAnnot.comment) await patchAnnot(popupAnnot.id, { comment: editingComment });
  }

  function jumpTo(a: Annotation) {
    goTo(a.page);
    flashId = a.id;
    setTimeout(() => flashId === a.id && (flashId = null), 1600);
    if (mobile) panelOpen = false;
  }

  // ---- overlay geometry ---------------------------------------------------------------------

  function screenRects(n: number, a: Annotation) {
    const vp = vps[n];
    if (!vp || vp.scale !== scale) return [];
    return a.rects.map((r) => {
      const [x1, y1] = vp.convertToViewportPoint(r[0], r[1]);
      const [x2, y2] = vp.convertToViewportPoint(r[2], r[3]);
      return { left: Math.min(x1, x2), top: Math.min(y1, y2), width: Math.abs(x2 - x1), height: Math.abs(y2 - y1) };
    });
  }

  const byPage = $derived.by(() => {
    const m = new Map<number, Annotation[]>();
    for (const a of annots) (m.get(a.page) ?? m.set(a.page, []).get(a.page)!).push(a);
    return m;
  });
  const listed = $derived(
    annots.filter((a) => panelFilter === "all" || a.color === panelFilter)
      .slice().sort((a, b) => a.page - b.page || (b.rects[0]?.[3] ?? 0) - (a.rects[0]?.[3] ?? 0)),
  );

  // ---- Focus ------------------------------------------------------------------------------

  let focusBusy = $state(false);
  async function doFocus() {
    focusBusy = true;
    try {
      focus = await api.makeFocus(paper.id);
      onnotify("Focus folder ready");
      onfocuschange();
    } catch (e) { onnotify(api.errMsg(e)); }
    focusBusy = false;
  }
  async function setFocus(v: "archived" | "dismissed") {
    focus = await api.setFocusState(paper.id, v).catch((e) => (onnotify(api.errMsg(e)), focus));
    onfocuschange();
  }
  async function openNote() {
    if (!focus?.main_note) return;
    try { await openUrl(`obsidian://open?path=${encodeURIComponent(focus.main_note)}`); }
    catch { api.openPath(focus.main_note).catch((e) => onnotify(api.errMsg(e))); }
  }

  async function close() {
    await flushSaves();
    if (focus?.state === "active") await api.syncFocus(paper.id).catch(() => {});
    onclose();
  }

  function onKey(e: KeyboardEvent) {
    const typing = (e.target as HTMLElement)?.matches?.("input, textarea");
    if (e.key === "Escape" && document.querySelector('.dlg[aria-label="References"]')) return;
    if (e.key === "Escape") {
      if (clip) { clip = null; e.stopPropagation(); return; }
      if (popup) { popup = null; getSelection()?.removeAllRanges(); }
      else if (!typing) close();
      e.stopPropagation();
      return;
    }
    if (typing || document.querySelector('.dlg[aria-label="References"]')) return;
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") { e.preventDefault(); if (e.shiftKey) redo(); else undo(); return; }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "y") { e.preventDefault(); redo(); return; }
    if (!e.ctrlKey && !e.metaKey && !e.altKey) {
      const map: Record<string, Tool> = { p: "pen", m: "marker", e: "eraser", l: "lasso", c: "clip" };
      if (map[e.key]) { tool = tool === map[e.key] ? "select" : map[e.key]; return; }
    }
    if ((e.ctrlKey || e.metaKey) && (e.key === "=" || e.key === "+")) { e.preventDefault(); setScale(scale * 1.1); }
    else if ((e.ctrlKey || e.metaKey) && e.key === "-") { e.preventDefault(); setScale(scale / 1.1); }
    else if (e.key === "h") tool = tool === "highlight" ? "select" : "highlight";
    else if (e.key === "n") tool = tool === "note" ? "select" : "note";
    else if (e.key >= "1" && e.key <= "6") {
      if (inkTool) penColor = INK_COLORS[Number(e.key) - 1];
      else if (e.key !== "6") color = api.HL_COLORS[Number(e.key) - 1].id;
    }
    else if (e.key === "PageDown" || e.key === "ArrowRight") { e.preventDefault(); goTo(Math.min(numPages, current + 1)); }
    else if (e.key === "PageUp" || e.key === "ArrowLeft") { e.preventDefault(); goTo(Math.max(1, current - 1)); }
  }
</script>

<svelte:document onselectionchange={onSelectionChange} />
<svelte:window onkeydowncapture={onKey} bind:innerWidth={innerW} />

<div class="reader" class:mobile>
  <header>
    <button class="ghost" onclick={close} title="Back to library (Esc)">‹ Library</button>
    <span class="title" title={paper.title ?? ""}>{paper.title ?? "Untitled"}</span>

    <div class="tools" role="toolbar" aria-label="Annotation tools">
      <button class:active={tool === "select"} onclick={() => (tool = "select")} title="Select text, then pick a colour">𝙸</button>
      <button class:active={tool === "highlight"} onclick={() => (tool = tool === "highlight" ? "select" : "highlight")}
              title="Highlighter (H): every selection becomes a highlight">🖍</button>
      <button class:active={tool === "note"} onclick={() => (tool = tool === "note" ? "select" : "note")}
              title="Sticky note (N): click on the page">🗒</button>
      <span class="sep"></span>
      <button class:active={tool === "pen"} onclick={() => (tool = tool === "pen" ? "select" : "pen")} title="Pen (P): pressure-sensitive handwriting">✒</button>
      <button class:active={tool === "marker"} onclick={() => (tool = tool === "marker" ? "select" : "marker")} title="Marker (M): wide translucent pen">▬</button>
      <div class="shapes">
        <button class:active={["line", "arrow", "rect", "ellipse"].includes(tool)} onclick={() => (shapesOpen = !shapesOpen)}
                title="Shapes: line, arrow, rectangle, ellipse">{tool === "arrow" ? "↗" : tool === "rect" ? "▭" : tool === "ellipse" ? "◯" : "╱"}</button>
        {#if shapesOpen}
          <div class="menu">
            {#each [["line", "╱ Line"], ["arrow", "↗ Arrow"], ["rect", "▭ Rectangle"], ["ellipse", "◯ Ellipse"]] as [id, label]}
              <button class="ghost" onclick={() => { tool = id as Tool; shapesOpen = false; }}>{label}</button>
            {/each}
          </div>
        {/if}
      </div>
      <button class:active={tool === "eraser"} onclick={() => (tool = tool === "eraser" ? "select" : "eraser")} title="Eraser (E): erase whole strokes. A stylus eraser button works too.">⌫</button>
      <button class:active={tool === "lasso"} onclick={() => (tool = tool === "lasso" ? "select" : "lasso")} title="Lasso (L): circle strokes, then drag to move or press Delete">⬚</button>
      <button class:active={tool === "clip"} onclick={() => (tool = tool === "clip" ? "select" : "clip")} title="Clip a figure (C): drag a box; saved to the Focus folder's figures/">✂</button>
      <button onclick={undo} disabled={!canUndo} title="Undo (Ctrl+Z)">↶</button>
      <button onclick={redo} disabled={!canRedo} title="Redo (Ctrl+Shift+Z)">↷</button>
      <span class="sep"></span>
      {#if inkTool && inkTool !== "eraser" && inkTool !== "lasso"}
        {#each INK_COLORS as c, i}
          <button class="dot" class:on={penColor === c} style:--c={c} title="Ink colour ({i + 1})" aria-label="Ink colour {i + 1}"
                  onclick={() => (penColor = c)}></button>
        {/each}
        <select bind:value={penWidth} aria-label="Pen width" class="width">
          {#each INK_WIDTHS as w}<option value={w.id}>{w.label}</option>{/each}
        </select>
      {:else if inkTool}
        <label class="finger" title="Allow drawing with a finger (otherwise fingers scroll; a stylus always draws)">
          <input type="checkbox" bind:checked={fingerDraw} /> finger draws</label>
      {:else}
        {#each api.HL_COLORS as c, i}
          <button class="dot" class:on={color === c.id} style:--c={c.css} title="{c.label} ({i + 1})"
                  aria-label={c.label} onclick={() => (color = c.id)}></button>
        {/each}
      {/if}
    </div>

    <div class="nav">
      <input class="pg" bind:value={pageInput} aria-label="Page"
             onkeydown={(e) => e.key === "Enter" && goTo(Math.min(numPages, Math.max(1, Number(pageInput) || 1)))} />
      <span class="muted">/ {numPages || "…"}</span>
      {#if !mobile}
        <button class="ghost" onclick={() => setScale(scale / 1.1)} title="Zoom out (Ctrl −)">−</button>
        <button class="ghost zoom" onclick={() => fitWidth()} title="Fit width">{Math.round(scale * 100)}%</button>
        <button class="ghost" onclick={() => setScale(scale * 1.1)} title="Zoom in (Ctrl +)">+</button>
      {/if}
      <button onclick={onrefs} title="References & citations">🌳</button>
      <button class:active={notebookOpen} onclick={() => (notebookOpen = !notebookOpen)} title="Handwritten notebook beside the paper">📓</button>
      <button class:active={panelOpen} onclick={() => (panelOpen = !panelOpen)} title="Highlights & Focus">
        ☰ {annots.length || ""}
      </button>
    </div>
  </header>

  {#if focus?.suggest}
    <div class="suggest">
      <span>You've marked this paper heavily ({focus.highlights} highlights{focus.notes ? `, ${focus.notes} notes` : ""}). Give it its own <b>Focus</b> folder with an Obsidian note, an annotated copy and room for references?</span>
      <button class="primary" disabled={focusBusy} onclick={doFocus}>Move to Focus</button>
      <button class="ghost" onclick={() => setFocus("dismissed")}>Not now</button>
    </div>
  {/if}

  <div class="body">
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="viewer" bind:this={viewer} onscroll={onScroll} onwheel={onWheel}
         class:tool-note={tool === "note"} class:tool-hl={tool === "highlight"}
         onpointerdown={(e) => { pointerDown = true; ((e.target as Element).closest?.(".textLayer") as HTMLElement | null)?.classList.add("selecting"); }}
         onpointerup={() => { pointerDown = false; endSelecting(); setTimeout(afterSelect, 10); }}
         onpointercancel={() => (pointerDown = false)}>
      {#if loadError}
        <div class="msg"><h3>Couldn't open this PDF</h3><p class="muted">{loadError}</p></div>
      {:else if !numPages}
        <div class="msg muted">Opening…</div>
      {/if}
      {#each { length: numPages } as _, i (i)}
        {@const n = i + 1}
        {@const sz = pageSize(n)}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <div class="page" data-page={n} use:pageRef={n} style:width="{sz.w}px" style:height="{sz.h}px"
             style:--scale-factor={scale} style:--total-scale-factor={scale} class:clipping={tool === "clip"}
             onclick={(e) => onPageClick(e, n)}
             onpointerdowncapture={(e) => clipDown(e, n)} onpointermove={(e) => clipMove(e, n)} onpointerup={(e) => clipUp(e, n)}>
          <div class="hl-layer">
            {#each byPage.get(n) ?? [] as a (a.id)}
              {#if a.kind === "highlight"}
                {#each screenRects(n, a) as r}
                  <div class="hl" class:flash={flashId === a.id} class:commented={!!a.comment}
                       style:left="{r.left}px" style:top="{r.top}px" style:width="{r.width}px" style:height="{r.height}px"
                       style:--c={api.hlCss(a.color)}></div>
                {/each}
              {/if}
            {/each}
          </div>
          <div class="textLayer"></div>
          <div class="note-layer">
            {#each (byPage.get(n) ?? []).filter((a) => a.kind === "note") as a (a.id)}
              {#each screenRects(n, a) as r}
                <button class="sticky" class:flash={flashId === a.id} style:left="{r.left}px" style:top="{r.top}px"
                        style:--c={api.hlCss(a.color)} title={a.comment || "Note"}
                        onclick={(e) => { e.stopPropagation(); openAnnotation(a, e.clientX, e.clientY); }}>🗒</button>
              {/each}
            {/each}
          </div>
          {#if vps[n] && vps[n].scale === scale && live.has(n) && (inkTool || inkPdf[n]?.length)}
            {@const vp = vps[n]}
            <InkCanvas wPx={vp.width} hPx={vp.height} k={scale} strokes={inkPdf[n] ?? []} tool={inkTool}
                       color={penColor} width={penWidth} {fingerDraw} scroller={viewer}
                       toPx={(x, y) => vp.convertToViewportPoint(x, y) as [number, number]}
                       toSurf={(px, py) => vp.convertToPdfPoint(px, py) as [number, number]}
                       onchange={(next) => inkChange("pdf", n, next)} />
          {/if}
          {#if clip && clip.page === n}
            <div class="clip-box" style:left="{Math.min(clip.x0, clip.x1)}px" style:top="{Math.min(clip.y0, clip.y1)}px"
                 style:width="{Math.abs(clip.x1 - clip.x0)}px" style:height="{Math.abs(clip.y1 - clip.y0)}px"></div>
          {/if}
          <span class="pno">{n}</span>
        </div>
      {/each}
    </div>

    {#if notebookOpen}
      <Notebook pages={notebook} tool={inkTool} color={penColor} width={penWidth} {fingerDraw}
                onchange={(i, next) => inkChange("notebook", i, next)} onaddpage={addNotebookPage}
                ondeletepage={deleteNotebookPage} onclose={() => (notebookOpen = false)} />
    {/if}

    {#if panelOpen && !(notebookOpen && !mobile && innerW < 1400)}
      <aside class="panel">
        <section class="focus">
          {#if focus?.state === "active"}
            <div class="focus-head"><span class="badge">◎ In Focus</span>
              <button class="ghost small" onclick={() => setFocus("archived")} title="Keep the folder; remove from the Focus list">Archive</button></div>
            <div class="row-btns">
              <button onclick={openNote} title="Opens in Obsidian if the Focus folder is in a vault, otherwise your Markdown app">Open note</button>
              <button onclick={() => focus?.dir && api.openPath(focus.dir)}>Open folder</button>
            </div>
            <p class="muted small mono" title={focus.dir ?? ""}>{api.tildify(focus.dir ?? "")}</p>
          {:else}
            <button class="primary wide" disabled={focusBusy} onclick={doFocus}>◎ Focus this paper</button>
            <p class="muted small">Creates a folder named “Author Year – Title” with an Obsidian note, your highlights, an annotated copy of the PDF, and folders for handwriting, figures and references.</p>
          {/if}
        </section>

        <div class="filters">
          <button class:active={panelFilter === "all"} onclick={() => (panelFilter = "all")}>All {annots.length}</button>
          {#each api.HL_COLORS as c}
            {@const k = annots.filter((a) => a.color === c.id).length}
            {#if k}<button class="fdot" class:active={panelFilter === c.id} style:--c={c.css} title={c.label}
                           onclick={() => (panelFilter = panelFilter === c.id ? "all" : c.id)}>{k}</button>{/if}
          {/each}
        </div>

        <ul class="annots">
          {#each listed as a (a.id)}
            <li style:--c={api.hlCss(a.color)}>
              <button class="ghost jump" onclick={() => jumpTo(a)}>
                <span class="pg-tag">p. {a.page}{a.kind === "note" ? " · note" : ""}</span>
                {#if a.text}<span class="quote">{a.text}</span>{/if}
              </button>
              <textarea rows="1" placeholder="Add a comment…" value={a.comment}
                        onchange={(e) => patchAnnot(a.id, { comment: (e.currentTarget as HTMLTextAreaElement).value })}></textarea>
              <button class="ghost del" title="Delete" onclick={() => removeAnnot(a.id)}>✕</button>
            </li>
          {:else}
            <li class="empty muted">Select text to highlight it. Colours: yellow = finding, blue = method, red = question, green = cite.</li>
          {/each}
        </ul>
      </aside>
    {/if}
  </div>

  {#if popup?.type === "selection"}
    <div class="popup" style:left="{popup.x}px" style:top="{popup.y}px" role="dialog" aria-label="Highlight selection">
      <div class="swatches">
        {#each api.HL_COLORS as c}
          <button class="dot big" style:--c={c.css} title={c.label} aria-label={c.label}
                  onmousedown={(e) => e.preventDefault()} onclick={() => createFromSelection(c.id)}></button>
        {/each}
      </div>
      <div class="row-btns">
        <button onmousedown={(e) => e.preventDefault()} onclick={() => createFromSelection(color, true)}>✎ Highlight + note</button>
        <button onmousedown={(e) => e.preventDefault()} onclick={copySelection}>Copy</button>
      </div>
    </div>
  {:else if popup?.type === "annotation" && popupAnnot}
    <div class="popup" style:left="{popup.x}px" style:top="{popup.y}px" role="dialog" aria-label="Edit highlight">
      <div class="swatches">
        {#each api.HL_COLORS as c}
          <button class="dot big" class:on={popupAnnot.color === c.id} style:--c={c.css} title={c.label} aria-label={c.label}
                  onclick={() => patchAnnot(popupAnnot!.id, { color: c.id })}></button>
        {/each}
      </div>
      {#if popupAnnot.text}<p class="quote small">{popupAnnot.text}</p>{/if}
      <textarea rows="3" placeholder="Your note…" bind:value={editingComment} onblur={saveComment}></textarea>
      <div class="row-btns">
        <button class="danger" onclick={() => removeAnnot(popupAnnot!.id)}>Delete</button>
        {#if popupAnnot.text}<button onclick={() => navigator.clipboard?.writeText(popupAnnot!.text).then(() => onnotify("Copied"))}>Copy</button>{/if}
        <button class="primary" onclick={async () => { await saveComment(); popup = null; }}>Done</button>
      </div>
    </div>
  {/if}
</div>

<style>
  .reader { position: fixed; inset: 0; z-index: 40; display: flex; flex-direction: column; background: var(--bg); }
  header {
    display: flex; align-items: center; gap: 10px; padding: 6px 10px; border-bottom: 1px solid var(--border);
    background: var(--sidebar); padding-top: max(6px, env(safe-area-inset-top)); flex-wrap: wrap;
  }
  .title { flex: 1; min-width: 80px; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tools, .nav { display: flex; align-items: center; gap: 4px; }
  .tools button, .nav button { padding: 3px 8px; }
  button.active { background: var(--selection); border-color: var(--accent); }
  .sep { width: 1px; height: 20px; background: var(--border); margin: 0 4px; }
  .dot { width: 18px; height: 18px; padding: 0; border-radius: 50%; background: var(--c); border: 2px solid transparent; }
  .dot.on { border-color: var(--text); }
  .dot.big { width: 26px; height: 26px; }
  .pg { width: 44px; text-align: center; padding: 3px 4px; }
  .zoom { min-width: 54px; font-variant-numeric: tabular-nums; }

  .suggest { display: flex; align-items: center; gap: 10px; padding: 8px 14px; background: var(--selection); font-size: 13px; flex-wrap: wrap; }
  .suggest span { flex: 1; min-width: 200px; }

  .body { flex: 1; display: flex; min-height: 0; }
  .viewer { flex: 1; overflow: auto; background: var(--surface-2); padding: 12px 0 40px; position: relative; }
  .viewer.tool-note .page { cursor: crosshair; }
  .msg { text-align: center; margin-top: 18vh; }
  .page { position: relative; margin: 0 auto 14px; background: white; box-shadow: 0 1px 6px rgb(0 0 0 / 0.22); }
  .page :global(canvas) { display: block; }
  .hl-layer, .note-layer { position: absolute; inset: 0; pointer-events: none; }
  .hl-layer { z-index: 1; mix-blend-mode: multiply; }
  .note-layer { z-index: 3; }
  .hl { position: absolute; background: var(--c); opacity: 0.55; border-radius: 2px; }
  .hl.commented { box-shadow: inset 0 -2px 0 rgb(0 0 0 / 0.35); }
  .hl.flash, .sticky.flash { animation: flash 0.5s ease 3; }
  @keyframes flash { 50% { opacity: 0.1; } }
  .sticky { position: absolute; pointer-events: auto; transform: translate(-50%, -50%); padding: 0 3px; font-size: 16px;
            background: var(--c); border: 1px solid rgb(0 0 0 / 0.25); border-radius: 5px; line-height: 22px; }
  .page :global(.textLayer) { z-index: 2; }
  .viewer.tool-hl .page :global(.textLayer ::selection) { background: rgb(255 214 51 / 0.5); }
  .page.clipping { cursor: crosshair; }
  .page.clipping :global(.textLayer) { pointer-events: none; }
  .clip-box { position: absolute; z-index: 6; border: 2px dashed var(--accent); background: rgb(53 132 228 / 0.12); pointer-events: none; }
  .shapes { position: relative; }
  .shapes .menu { position: absolute; top: calc(100% + 4px); left: 0; z-index: 50; display: flex; flex-direction: column; min-width: 130px;
                  background: var(--surface); border: 1px solid var(--border); border-radius: 10px; padding: 4px; box-shadow: 0 8px 24px rgb(0 0 0 / 0.2); }
  .shapes .menu button { text-align: left; }
  .width { background: var(--surface); border: 1px solid var(--border); border-radius: 8px; padding: 2px 4px; font-size: 12px; }
  .finger { font-size: 12px; display: flex; align-items: center; gap: 4px; color: var(--text-muted); }
  .pno { position: absolute; bottom: -14px; right: 0; font-size: 10px; color: var(--text-muted); }

  .panel { width: 320px; border-left: 1px solid var(--border); background: var(--bg); display: flex; flex-direction: column; min-height: 0; }
  .focus { padding: 12px; border-bottom: 1px solid var(--border); display: flex; flex-direction: column; gap: 8px; }
  .focus-head { display: flex; align-items: center; justify-content: space-between; }
  .badge { font-weight: 700; color: var(--accent); }
  .wide { width: 100%; }
  .small { font-size: 12px; margin: 0; }
  .mono { word-break: break-all; }
  .row-btns { display: flex; gap: 6px; flex-wrap: wrap; }
  .filters { display: flex; gap: 4px; padding: 8px 12px; flex-wrap: wrap; border-bottom: 1px solid var(--border); }
  .filters button { padding: 1px 8px; font-size: 12px; }
  .fdot { border-left: 10px solid var(--c) !important; }
  .annots { list-style: none; margin: 0; padding: 0; overflow: auto; flex: 1; }
  .annots li { position: relative; padding: 8px 30px 8px 12px; border-bottom: 1px solid var(--border); border-left: 4px solid var(--c); }
  .annots li.empty { border-left: none; padding: 16px; font-size: 13px; }
  .jump { display: block; text-align: left; width: 100%; padding: 0; border: none; background: none; }
  .pg-tag { font-size: 11px; color: var(--text-muted); display: block; }
  .quote { display: -webkit-box; -webkit-line-clamp: 4; line-clamp: 4; -webkit-box-orient: vertical; overflow: hidden; font-size: 13px; }
  .annots textarea { width: 100%; margin-top: 4px; font: inherit; font-size: 12.5px; resize: vertical; border: 1px solid transparent; background: transparent; color: var(--text); border-radius: 6px; padding: 2px 4px; }
  .annots textarea:hover, .annots textarea:focus { border-color: var(--border); background: var(--surface); }
  .del { position: absolute; right: 4px; top: 6px; padding: 0 5px; font-size: 12px; color: var(--text-muted); }

  .popup {
    position: fixed; z-index: 60; width: 260px; padding: 10px; border-radius: 12px; display: flex; flex-direction: column; gap: 8px;
    background: var(--surface); border: 1px solid var(--border); box-shadow: 0 8px 28px rgb(0 0 0 / 0.28);
  }
  .swatches { display: flex; gap: 8px; justify-content: space-between; }
  .popup textarea { font: inherit; font-size: 13px; width: 100%; resize: vertical; background: var(--bg); color: var(--text); border: 1px solid var(--border); border-radius: 8px; padding: 6px; }
  .popup .quote { margin: 0; color: var(--text-muted); -webkit-line-clamp: 3; line-clamp: 3; }
  .danger { color: var(--danger); }

  .mobile header { gap: 6px; }
  .mobile .title { order: 0; flex-basis: calc(100% - 100px); }
  .mobile .panel { position: fixed; inset: auto 0 0 0; width: auto; height: 60vh; z-index: 45; border-left: none;
                   border-top: 1px solid var(--border); box-shadow: 0 -8px 30px rgb(0 0 0 / 0.3); border-radius: 14px 14px 0 0;
                   padding-bottom: env(safe-area-inset-bottom); }
  @media (max-width: 900px) { .panel { width: 270px; } }
</style>
