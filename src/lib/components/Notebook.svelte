<script lang="ts">
  import InkCanvas from "./InkCanvas.svelte";
  import type { InkTool, Stroke } from "$lib/ink";
  import { NOTEBOOK_H, NOTEBOOK_W, RULE_GAP } from "$lib/ink";

  let {
    pages,
    tool,
    color,
    width,
    fingerDraw,
    onchange,
    onaddpage,
    ondeletepage,
    onclose,
  }: {
    pages: Stroke[][];
    tool: InkTool | null;
    color: string;
    width: number;
    fingerDraw: boolean;
    onchange: (page: number, next: Stroke[]) => void;
    onaddpage: () => void;
    ondeletepage: (page: number) => void;
    onclose: () => void;
  } = $props();

  let scroller: HTMLDivElement | undefined = $state();
  let paneW = $state(400);
  const k = $derived(Math.max(0.3, (paneW - 28) / NOTEBOOK_W));
</script>

<aside class="nb">
  <header>
    <span class="t">📓 Notebook</span>
    <span class="muted small">{pages.length} page{pages.length === 1 ? "" : "s"}</span>
    <span class="grow"></span>
    <button class="ghost" onclick={onclose} aria-label="Close notebook">✕</button>
  </header>
  {#if !tool}<p class="hint muted small">Pick ✒ Pen in the toolbar to write. With a stylus, your palm and fingers scroll instead of drawing.</p>{/if}
  <div class="pages" bind:this={scroller} bind:clientWidth={paneW}>
    {#each pages as strokes, i (i)}
      <div class="page" style:width="{NOTEBOOK_W * k}px" style:height="{NOTEBOOK_H * k}px"
           style:--k={k} style:--gap="{RULE_GAP * k}px">
        <InkCanvas wPx={NOTEBOOK_W * k} hPx={NOTEBOOK_H * k} {k} {strokes} {tool} {color} {width} {fingerDraw}
                   scroller={scroller}
                   toPx={(x, y) => [x * k, y * k]} toSurf={(px, py) => [px / k, py / k]}
                   onchange={(next) => onchange(i, next)} />
        <span class="pno">{i + 1}</span>
        {#if pages.length > 1}
          <button class="ghost del" title="Delete this page" onclick={() => ondeletepage(i)}>🗑</button>
        {/if}
      </div>
    {/each}
    <button class="add" onclick={onaddpage}>＋ Add page</button>
  </div>
</aside>

<style>
  .nb { width: 44%; min-width: 300px; max-width: 760px; border-left: 1px solid var(--border); background: var(--surface-2); display: flex; flex-direction: column; min-height: 0; }
  header { display: flex; align-items: center; gap: 8px; padding: 6px 10px; border-bottom: 1px solid var(--border); background: var(--sidebar); }
  .t { font-weight: 600; }
  .grow { flex: 1; }
  .small { font-size: 12px; }
  .hint { margin: 6px 12px 0; }
  .pages { flex: 1; overflow: auto; padding: 12px 14px 40px; }
  .page {
    position: relative; margin: 0 auto 14px; box-shadow: 0 1px 6px rgb(0 0 0 / 0.2);
    /* Ruled paper matching the exported notebook.pdf: red margin at 72pt, blue lines every 24pt from 72pt. */
    background:
      linear-gradient(to right, transparent calc(var(--k) * 72px - 1px), #eba3a3 calc(var(--k) * 72px - 1px), #eba3a3 calc(var(--k) * 72px), transparent calc(var(--k) * 72px)),
      repeating-linear-gradient(to bottom, transparent 0, transparent calc(var(--gap) - 1px), #c9d6e8 calc(var(--gap) - 1px), #c9d6e8 var(--gap))
        0 calc(var(--k) * 48px) / 100% calc(var(--k) * 770px) no-repeat,
      white;
  }
  .pno { position: absolute; bottom: 4px; right: 8px; font-size: 10px; color: #999; }
  .del { position: absolute; top: 4px; right: 4px; font-size: 12px; opacity: 0.4; z-index: 5; }
  .del:hover { opacity: 1; }
  .add { display: block; margin: 0 auto; }
  @media (max-width: 760px) {
    .nb { position: fixed; inset: 0; width: auto; max-width: none; z-index: 46; padding-top: env(safe-area-inset-top); }
  }
</style>
