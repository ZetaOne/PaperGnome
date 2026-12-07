<script lang="ts">
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { cloudId, displayPath, isCloud, revealPath, type Collection, type Paper, type PaperPatch } from "$lib/api";

  let {
    paper,
    mobile = false,
    collections,
    labels,
    onpatch,
    oncollection,
    onhide,
    onread,
    onrefs,
    onopenfile,
  }: {
    paper: Paper;
    mobile?: boolean;
    collections: Collection[];
    labels: Map<number, string>;
    onpatch: (changes: PaperPatch) => void;
    oncollection: (collectionId: number, add: boolean) => void;
    onhide: () => void;
    onread: (path: string) => void;
    onrefs: () => void;
    onopenfile: (path: string) => void;
  } = $props();

  const mine = $derived(paper.collections ?? []);
  const others = $derived(
    collections
      .filter((c) => !mine.includes(c.id))
      .map((c) => ({ id: c.id, label: labels.get(c.id) ?? c.name }))
      .sort((a, b) => a.label.localeCompare(b.label)),
  );

  let title = $state("");
  $effect(() => { title = paper.title ?? ""; });

  const fmtSize = (n: number) => (n > 1e6 ? `${(n / 1e6).toFixed(1)} MB` : `${Math.round(n / 1e3)} KB`);
  const STATUSES = [["unread", "Unread"], ["reading", "Reading"], ["read", "Read"]] as const;
  const KINDS = [["paper", "📄 Paper"], ["book", "📚 Book"]] as const;
  const fmtIsbn = (s: string) => (s.length === 13 ? `${s.slice(0, 3)}-${s.slice(3)}` : s);
</script>

<section>
  <textarea class="title" rows="3" bind:value={title}
            onblur={() => title.trim() && title !== paper.title && onpatch({ title: title.trim() })}
            onkeydown={(e) => e.key === "Enter" && (e.preventDefault(), (e.currentTarget as HTMLElement).blur())}
            aria-label="Title"></textarea>

  {#if paper.authors.length}
    <p class="authors">{paper.authors.join(", ")}</p>
  {:else}
    <p class="muted">No authors found yet. Online metadata lookup is coming in the next milestone.</p>
  {/if}

  <div class="stars" role="radiogroup" aria-label="Rating">
    {#each [1, 2, 3, 4, 5] as n}
      <button class="ghost star" class:on={paper.rating >= n} role="radio" aria-checked={paper.rating === n}
              title="{n} star{n > 1 ? 's' : ''}" onclick={() => onpatch({ rating: paper.rating === n ? 0 : n })}>★</button>
    {/each}
  </div>

  <div class="segmented" role="radiogroup" aria-label="Kind">
    {#each KINDS as [v, label]}
      <button class:active={paper.kind === v} role="radio" aria-checked={paper.kind === v}
              onclick={() => onpatch({ kind: v })}>{label}</button>
    {/each}
  </div>

  <div class="segmented" role="radiogroup" aria-label="Reading status">
    {#each STATUSES as [v, label]}
      <button class:active={paper.read_status === v} role="radio" aria-checked={paper.read_status === v}
              onclick={() => onpatch({ read_status: v })}>{label}</button>
    {/each}
  </div>

  <div class="cols">
    {#each mine as cid (cid)}
      <span class="chip">{labels.get(cid) ?? "?"}<button class="ghost x" title="Remove from collection"
            onclick={() => oncollection(cid, false)}>×</button></span>
    {/each}
    {#if others.length}
      <select class="add" aria-label="Add to collection" value=""
              onchange={(e) => { const v = Number((e.currentTarget as HTMLSelectElement).value); if (v) oncollection(v, true); (e.currentTarget as HTMLSelectElement).value = ""; }}>
        <option value="" disabled>＋ Add to collection…</option>
        {#each others as o (o.id)}<option value={o.id}>{o.label}</option>{/each}
      </select>
    {:else if !collections.length}
      <span class="muted small">Create a collection in the sidebar to file this item.</span>
    {/if}
  </div>

  <dl>
    {#if paper.doi}
      <dt>DOI</dt>
      <dd><a href="https://doi.org/{paper.doi}" onclick={(e) => { e.preventDefault(); openUrl(`https://doi.org/${paper.doi}`); }} class="mono">{paper.doi}</a></dd>
    {/if}
    {#if paper.arxiv_id}
      <dt>arXiv</dt>
      <dd><a href="https://arxiv.org/abs/{paper.arxiv_id}" onclick={(e) => { e.preventDefault(); openUrl(`https://arxiv.org/abs/${paper.arxiv_id}`); }} class="mono">{paper.arxiv_id}</a></dd>
    {/if}
    {#if paper.isbn}
      <dt>ISBN</dt>
      <dd><a href="https://openlibrary.org/isbn/{paper.isbn}" onclick={(e) => { e.preventDefault(); openUrl(`https://openlibrary.org/isbn/${paper.isbn}`); }} class="mono">{fmtIsbn(paper.isbn)}</a></dd>
    {/if}
    {#if paper.publisher}<dt>Publisher</dt><dd>{paper.publisher}</dd>{/if}
    {#if paper.year}<dt>Year</dt><dd>{paper.year}</dd>{/if}
    {#if paper.pages}<dt>Pages</dt><dd>{paper.pages}</dd>{/if}
    {#if paper.venue}<dt>Venue</dt><dd>{paper.venue}</dd>{/if}
    <dt>Added</dt><dd>{paper.added_at.slice(0, 10)}</dd>
  </dl>

  {#if paper.kind === "paper"}
    <button class="refs" onclick={onrefs} title="What this paper cites and who cites it; download the free ones">🌳 References & citations</button>
  {/if}

  <h3>Files</h3>
  {#each paper.files ?? [] as f (f.id)}
    <div class="file" class:missing={f.missing}>
      <div class="path mono" title={isCloud(f.path) ? "Stays in Google Drive; downloaded when you open it" : f.path}>{isCloud(f.path) ? "☁ " : ""}{displayPath(f.path)}</div>
      <div class="file-actions">
        <span class="muted">{f.format.toUpperCase()} · {f.missing ? "missing" : fmtSize(f.size)}</span>
        {#if f.format === "pdf"}
          <button class="primary" disabled={!!f.missing} onclick={() => onread(f.path)} title="Read and highlight in PaperGnome">Read</button>
        {/if}
        <button disabled={!!f.missing} onclick={() => onopenfile(f.path)} title="Open in your default app">Open</button>
        {#if isCloud(f.path)}
          <button onclick={() => openUrl(`https://drive.google.com/file/d/${cloudId(f.path)}/view`)}>Open in Drive</button>
        {:else if !mobile}<button disabled={!!f.missing} onclick={() => revealPath(f.path)}>Show in folder</button>{/if}
      </div>
    </div>
  {/each}

  <button class="ghost hide" title="Keep this file out of the library (e.g. a personal document). It is not deleted."
          onclick={onhide}>⊘ Hide from library</button>
</section>

<style>
  .cols { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
  .chip { display: inline-flex; align-items: center; gap: 2px; padding: 2px 4px 2px 9px; border-radius: 999px;
          background: var(--selection); font-size: 12.5px; }
  .x { padding: 0 5px; line-height: 18px; border-radius: 999px; }
  .add { font-size: 12.5px; border: 1px dashed var(--border); background: transparent; border-radius: 999px; padding: 2px 8px; color: var(--text-muted); max-width: 100%; }
  .small { font-size: 12px; }
  .refs { align-self: flex-start; }
  .hide { align-self: flex-start; color: var(--text-muted); font-size: 12.5px; margin-top: 6px; }
  section { padding: 16px; overflow: auto; display: flex; flex-direction: column; gap: 12px; }
  .title {
    font: inherit; font-size: 17px; font-weight: 700; line-height: 1.3; resize: none;
    background: transparent; color: var(--text); border: 1px solid transparent; border-radius: 8px; padding: 4px 6px; margin: -4px -6px;
  }
  .title:hover { border-color: var(--border); }
  .title:focus { background: var(--surface); border-color: var(--accent); outline: none; }
  .authors { margin: 0; color: var(--text-muted); }
  .stars { display: flex; gap: 0; margin-left: -6px; }
  .star { font-size: 20px; padding: 0 4px; color: var(--border); }
  .star.on { color: var(--star); }
  .segmented { display: inline-flex; border: 1px solid var(--border); border-radius: 8px; overflow: hidden; align-self: flex-start; }
  .segmented button { border: none; border-radius: 0; background: var(--surface); }
  .segmented button + button { border-left: 1px solid var(--border); }
  .segmented button.active { background: var(--accent); color: var(--accent-contrast); }
  dl { display: grid; grid-template-columns: 74px 1fr; gap: 4px 10px; margin: 0; }
  dt { color: var(--text-muted); }
  dd { margin: 0; word-break: break-all; }
  a { color: var(--accent); }
  h3 { margin: 6px 0 0; font-size: 12px; text-transform: uppercase; letter-spacing: 0.04em; color: var(--text-muted); }
  .file { border: 1px solid var(--border); border-radius: 10px; padding: 8px 10px; background: var(--surface); }
  .file.missing { border-style: dashed; }
  .path { word-break: break-all; margin-bottom: 6px; }
  .file-actions { display: flex; align-items: center; gap: 6px; }
  .file-actions span { margin-right: auto; font-size: 12px; }
</style>
