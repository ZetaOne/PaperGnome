<script lang="ts">
  import type { Paper } from "$lib/api";

  let {
    papers,
    selectedId,
    compact = false,
    onselect,
    onopen,
  }: {
    papers: Paper[];
    selectedId: number | null;
    compact?: boolean;
    onselect: (id: number) => void;
    onopen: (p: Paper) => void;
  } = $props();

  const authorLine = (a: string[]) =>
    a.length === 0 ? "" : a.length <= 2 ? a.join(", ") : `${a[0]} et al.`;

  $effect(() => {
    if (selectedId != null) {
      document.getElementById(`paper-${selectedId}`)?.scrollIntoView({ block: "nearest" });
    }
  });
</script>

<div class="table" class:compact role="grid" aria-label="Papers">
  <div class="head" role="row">
    <span role="columnheader">Title</span>
    <span role="columnheader">Authors</span>
    <span role="columnheader">Year</span>
    <span role="columnheader" class="r">Rating</span>
  </div>
  {#each papers as p (p.id)}
    <div id="paper-{p.id}" class="row" role="row" tabindex="-1"
         class:selected={p.id === selectedId} class:missing={p.missing}
         onclick={() => onselect(p.id)} ondblclick={() => onopen(p)} onkeydown={() => {}}
         draggable="true" ondragstart={(e) => {
           e.dataTransfer?.setData("application/x-papergnome-items", JSON.stringify([p.id]));
           e.dataTransfer?.setData("text/plain", p.title ?? "");
         }}>
      <span class="title" role="gridcell">
        {#if p.read_status === "unread"}<span class="unread" title="Unread"></span>{/if}
        {#if p.kind === "book"}<span class="kind" title="Book" aria-label="Book">📚</span>{/if}
        {p.title}
        {#if p.format && p.format !== "pdf"}<span class="tag fmt">{p.format.toUpperCase()}</span>{/if}
        {#if p.file_path?.startsWith("gdrive:")}<span class="cloud" title="In Google Drive: downloaded when you open it">☁</span>{/if}
        {#if p.missing}<span class="tag warn">file missing</span>{/if}
        {#if (p.file_count ?? 0) > 1}<span class="tag">{p.file_count} copies</span>{/if}
      </span>
      <span class="muted ellipsis authors" role="gridcell">{authorLine(p.authors)}{compact && p.year ? ` · ${p.year}` : ""}</span>
      <span class="muted" role="gridcell">{p.year ?? ""}</span>
      <span class="r stars" role="gridcell">{"★".repeat(p.rating)}</span>
    </div>
  {/each}
</div>

<style>
  .table { display: flex; flex-direction: column; }
  .head, .row {
    display: grid; grid-template-columns: minmax(0, 3fr) minmax(0, 1.4fr) 56px 70px;
    gap: 12px; align-items: center; padding: 0 14px;
  }
  .head {
    position: sticky; top: 0; z-index: 1; height: 32px;
    background: var(--bg); border-bottom: 1px solid var(--border);
    font-size: 12px; font-weight: 600; color: var(--text-muted);
  }
  .row { height: 38px; border-bottom: 1px solid color-mix(in srgb, var(--border) 50%, transparent); cursor: default; }
  .row:hover { background: var(--surface-2); }
  .row.selected { background: var(--selection); }
  .row.missing .title { color: var(--text-muted); }
  .title { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; display: flex; align-items: center; gap: 6px; }
  .ellipsis { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .unread { width: 7px; height: 7px; border-radius: 50%; background: var(--accent); flex: none; }
  .tag { font-size: 11px; border: 1px solid var(--border); border-radius: 6px; padding: 0 5px; color: var(--text-muted); flex: none; }
  .kind { font-size: 12px; flex: none; }
  .tag.fmt { color: var(--accent); border-color: color-mix(in srgb, var(--accent) 45%, transparent); }
  .tag.warn { color: var(--warning); border-color: currentColor; }
  .r { text-align: right; }
  .stars { color: var(--star); letter-spacing: 1px; }

  /* Phones: two-line rows, title over authors. */
  .compact .head { display: none; }
  .compact .row { grid-template-columns: minmax(0, 1fr) auto; grid-template-rows: auto auto; height: auto; padding: 9px 14px; row-gap: 2px; }
  .compact .title { grid-column: 1; white-space: normal; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; }
  .compact .authors { grid-column: 1; grid-row: 2; font-size: 12px; }
  .compact .row > :nth-child(3) { display: none; }
  .compact .stars { grid-column: 2; grid-row: 1 / span 2; }
  .cloud { margin-left: 6px; color: var(--accent); font-size: 12px; }
</style>
