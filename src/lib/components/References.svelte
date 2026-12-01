<script lang="ts">
  import { onMount } from "svelte";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { confirm } from "@tauri-apps/plugin-dialog";
  import * as api from "$lib/api";
  import type { Paper, Ref, RefJob, RefTree } from "$lib/api";

  let {
    paper,
    onclose,
    onnotify,
    onopenpaper,
    onlibrarychange,
  }: {
    paper: Paper;
    onclose: () => void;
    onnotify: (msg: string) => void;
    onopenpaper: (id: number) => void;
    onlibrarychange: () => void;
  } = $props();

  let tree = $state<RefTree | null>(null);
  let tab = $state<"cited" | "citing">("cited");
  let busy = $state(false);
  let error = $state<string | null>(null);
  let job = $state<RefJob | null>(null);
  let filter = $state("");
  /** Links that couldn't open in a browser: shown as copyable text instead. */
  let fallback = $state<Record<number, string>>({});
  let copied = $state<number | null>(null);
  let bulkLinks = $state<string[] | null>(null);

  onMount(() => {
    api.listReferences(paper.id).then((t) => {
      tree = t;
      if (!t.fetched_at) fetchNow();
    }).catch((e) => (error = api.errMsg(e)));
    const timer = setInterval(pollJob, 800);
    pollJob();
    return () => clearInterval(timer);
  });

  async function fetchNow() {
    busy = true; error = null;
    try { tree = await api.fetchReferences(paper.id); }
    catch (e) { error = api.errMsg(e); }
    busy = false;
  }

  async function pollJob() {
    const was = job?.running;
    job = await api.referencesJob().catch(() => null);
    if (was && job && !job.running && job.paper_id === paper.id) {
      tree = await api.listReferences(paper.id);
      onnotify(`Downloaded ${job.ok} of ${job.total}${job.failed ? ` (${job.failed} need the browser)` : ""}`);
      onlibrarychange();
    }
  }

  const list = $derived((tab === "cited" ? tree?.cited : tree?.citing) ?? []);
  const shown = $derived(
    filter ? list.filter((r) => `${r.title} ${r.authors.join(" ")} ${r.year} ${r.doi}`.toLowerCase().includes(filter.toLowerCase())) : list,
  );
  const have = (r: Ref) => r.library_id != null;
  const canDownload = (r: Ref) => r.is_oa && !have(r) && r.status !== "downloaded";
  // Bulk download skips links that already gave a web page; those go to the browser instead.
  const toDownload = $derived(list.filter((r) => canDownload(r) && r.status !== "failed"));
  const notFree = $derived(list.filter((r) => !have(r) && r.status !== "downloaded" && (!r.is_oa || r.status === "failed")));
  const inLib = $derived(list.filter(have).length);
  const oaCount = $derived(list.filter((r) => r.is_oa).length);

  async function downloadAll() {
    const n = toDownload.length;
    if (!n) return;
    const ok = await confirm(
      `Download ${n} open-access PDF${n > 1 ? "s" : ""}?\n\nThey are saved in your PaperGnome library under References › ${paper.title ?? "this paper"} and indexed automatically.`,
      { title: "Download open-access references", okLabel: "Download" });
    if (ok) start(toDownload.map((r) => r.id));
  }

  async function start(ids: number[]) {
    try { await api.downloadReferences(paper.id, ids); pollJob(); }
    catch (e) { onnotify(api.errMsg(e)); }
  }

  const linkFor = (r: Ref) => (r.doi ? `https://doi.org/${r.doi}` : r.landing_url ?? (r.title ? `https://scholar.google.com/scholar?q=${encodeURIComponent(r.title)}` : null));

  async function openLink(r: Ref) {
    const url = linkFor(r);
    if (!url) return;
    try { await openUrl(url); }
    catch { fallback = { ...fallback, [r.id]: url }; }
  }

  async function copy(text: string, id: number) {
    try {
      await navigator.clipboard.writeText(text);
      copied = id;
      setTimeout(() => copied === id && (copied = null), 1500);
    } catch { onnotify("Select the text and copy it with Ctrl+C"); }
  }

  async function openRemaining() {
    const links = notFree.map(linkFor).filter((x): x is string => !!x);
    if (!links.length) return;
    if (links.length > 10) {
      const ok = await confirm(`Open ${links.length} pages in your browser?`, { title: "Open in browser", okLabel: "Open all" });
      if (!ok) return;
    }
    let failed = false;
    for (const u of links) {
      try { await openUrl(u); } catch { failed = true; break; }
      await new Promise((res) => setTimeout(res, 150));
    }
    if (failed) bulkLinks = links;
  }

  const authorsShort = (a: string[]) => (a.length > 3 ? `${a.slice(0, 3).join(", ")} et al.` : a.join(", "));
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && (e.stopPropagation(), onclose())} />

<div class="scrim" role="presentation" onclick={onclose}></div>
<div class="dlg" role="dialog" aria-label="References">
  <header>
    <div class="root">
      <span class="muted small">Reference tree</span>
      <h2 title={paper.title ?? ""}>{paper.title ?? "Untitled"}</h2>
      <span class="muted small">
        {#if tree?.fetched_at}From OpenAlex · updated {tree.fetched_at.slice(0, 10)}{#if tree.doi} · doi:{tree.doi}{/if}{:else if busy}Looking it up…{/if}
      </span>
    </div>
    <button class="ghost" onclick={fetchNow} disabled={busy} title="Fetch again from OpenAlex">{busy ? "…" : "↻ Refresh"}</button>
    <button class="ghost close" onclick={onclose} aria-label="Close">✕</button>
  </header>

  {#if error}
    <div class="error">
      <p>{error}</p>
      <button onclick={fetchNow}>Try again</button>
    </div>
  {/if}

  {#if tree?.fetched_at}
    <div class="tabs" role="tablist">
      <button role="tab" aria-selected={tab === "cited"} class:active={tab === "cited"} onclick={() => (tab = "cited")}>
        References <span class="n">{tree.cited.length}</span></button>
      <button role="tab" aria-selected={tab === "citing"} class:active={tab === "citing"} onclick={() => (tab = "citing")}>
        Cited by <span class="n">{tree.citing_total > tree.citing.length ? `top ${tree.citing.length} of ${tree.citing_total}` : tree.citing.length}</span></button>
      <input type="search" placeholder="Filter" bind:value={filter} />
    </div>

    <div class="summary">
      <span><b>{list.length}</b> {tab === "cited" ? "references" : "citing papers"}</span>
      <span class="oa">🔓 <b>{oaCount}</b> open access</span>
      <span class="lib">📗 <b>{inLib}</b> in your library</span>
      <span class="grow"></span>
      {#if job?.running && job.paper_id === paper.id}
        <span class="prog"><span class="bar" style:width="{(job.done / Math.max(1, job.total)) * 100}%"></span></span>
        <span class="muted small">{job.done}/{job.total}</span>
      {:else}
        <button class="primary" disabled={!toDownload.length} onclick={downloadAll}>Download {toDownload.length} open-access</button>
        <button disabled={!notFree.length} onclick={openRemaining} title="Open the rest in your browser (via DOI)">Open other {notFree.length} in browser</button>
      {/if}
    </div>
    {#if bulkLinks}
      <div class="bulk">
        <p class="small">Couldn't open the browser. Copy these links instead:</p>
        <textarea readonly rows="4" value={bulkLinks.join("\n")}></textarea>
        <div class="row"><button onclick={() => copy(bulkLinks!.join("\n"), -1)}>{copied === -1 ? "Copied ✓" : "Copy all links"}</button>
          <button class="ghost" onclick={() => (bulkLinks = null)}>Close</button></div>
      </div>
    {/if}

    <ul class="tree">
      {#each shown as r (r.id)}
        <li class:have={have(r)}>
          <div class="main">
            <div class="t">{r.title ?? "(untitled reference)"}</div>
            <div class="meta muted">
              {authorsShort(r.authors)}{r.year ? ` · ${r.year}` : ""}{r.venue ? ` · ${r.venue}` : ""}
            </div>
            <div class="badges">
              {#if have(r)}<span class="b lib">📗 In library</span>
              {:else if r.status === "downloaded"}<span class="b lib">⬇ Downloaded</span>
              {:else if r.status === "failed"}<span class="b fail" title="The free link gave a web page instead of a PDF">Needs browser</span>
              {:else if r.is_oa}<span class="b oa">🔓 Free PDF</span>
              {:else}<span class="b">Not free</span>{/if}
              {#if r.doi}<span class="mono doi">{r.doi}</span>{/if}
            </div>
            {#if fallback[r.id]}
              <div class="fb">
                <input readonly value={fallback[r.id]} onfocus={(e) => (e.currentTarget as HTMLInputElement).select()} />
                <button onclick={() => copy(fallback[r.id], r.id)}>{copied === r.id ? "Copied ✓" : "Copy"}</button>
              </div>
            {/if}
          </div>
          <div class="acts">
            {#if have(r)}
              <button class="primary" onclick={() => onopenpaper(r.library_id!)}>Open</button>
            {:else if canDownload(r)}
              <button disabled={job?.running} onclick={() => start([r.id])}>Download</button>
            {/if}
            {#if linkFor(r)}
              <button class="ghost" onclick={() => openLink(r)} title="Open in browser">{r.doi ? "DOI ↗" : "Search ↗"}</button>
              <button class="ghost" onclick={() => copy(linkFor(r)!, r.id)} title="Copy link">{copied === r.id ? "✓" : "⧉"}</button>
            {/if}
          </div>
        </li>
      {:else}
        <li class="empty muted">{filter ? "Nothing matches." : tab === "cited" ? "OpenAlex has no reference list for this paper." : "No citing papers found yet."}</li>
      {/each}
    </ul>
  {:else if busy}
    <div class="loading muted"><span class="spinner"></span> Looking up references on OpenAlex…</div>
  {/if}
</div>

<style>
  .scrim { position: fixed; inset: 0; z-index: 55; background: rgb(0 0 0 / 0.35); }
  .dlg {
    position: fixed; z-index: 56; inset: 5vh 50% auto auto; transform: translateX(50%);
    width: min(860px, 94vw); height: 88vh; display: flex; flex-direction: column;
    background: var(--bg); border: 1px solid var(--border); border-radius: 14px; box-shadow: 0 20px 60px rgb(0 0 0 / 0.35);
  }
  header { display: flex; align-items: flex-start; gap: 8px; padding: 14px 16px 10px; border-bottom: 1px solid var(--border); }
  .root { flex: 1; min-width: 0; }
  h2 { margin: 2px 0; font-size: 16px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .small { font-size: 12px; }
  .close { font-size: 14px; }
  .error { padding: 12px 16px; color: var(--danger); display: flex; gap: 10px; align-items: center; }
  .error p { margin: 0; flex: 1; }
  .tabs { display: flex; gap: 6px; padding: 10px 16px 0; align-items: center; }
  .tabs button { border-radius: 8px 8px 0 0; border-bottom: none; }
  .tabs button.active { background: var(--selection); border-color: var(--accent); }
  .tabs input { margin-left: auto; width: 180px; }
  .n { color: var(--text-muted); font-size: 12px; }
  .summary { display: flex; gap: 14px; align-items: center; padding: 10px 16px; border-top: 1px solid var(--border); border-bottom: 1px solid var(--border); background: var(--sidebar); flex-wrap: wrap; font-size: 13px; }
  .grow { flex: 1; }
  .prog { width: 160px; height: 8px; border-radius: 4px; background: var(--surface-2); overflow: hidden; }
  .bar { display: block; height: 100%; background: var(--accent); transition: width 0.3s; }
  .bulk { padding: 10px 16px; border-bottom: 1px solid var(--border); }
  .bulk textarea { width: 100%; font: 12px ui-monospace, monospace; background: var(--surface); color: var(--text); border: 1px solid var(--border); border-radius: 8px; }
  .bulk p { margin: 0 0 6px; }
  .row { display: flex; gap: 6px; margin-top: 6px; }
  .tree { list-style: none; margin: 0; padding: 6px 16px 16px 28px; overflow: auto; flex: 1; position: relative; }
  .tree li { position: relative; display: flex; gap: 10px; padding: 9px 0 9px 14px; border-bottom: 1px solid var(--border); }
  /* tree lines from the root paper */
  .tree li::before { content: ""; position: absolute; left: -12px; top: 0; bottom: 0; border-left: 1px solid var(--border); }
  .tree li::after { content: ""; position: absolute; left: -12px; top: 20px; width: 20px; border-top: 1px solid var(--border); }
  .tree li.empty { padding: 20px; }
  .tree li.empty::after { display: none; }
  .main { flex: 1; min-width: 0; }
  .t { font-weight: 600; font-size: 13.5px; }
  .meta { font-size: 12px; margin-top: 2px; }
  .badges { display: flex; gap: 8px; align-items: center; margin-top: 4px; flex-wrap: wrap; }
  .b { font-size: 11px; padding: 1px 7px; border-radius: 999px; border: 1px solid var(--border); color: var(--text-muted); }
  .b.oa { color: var(--success, #2e7d32); border-color: currentColor; }
  .b.lib { color: var(--accent); border-color: currentColor; }
  .b.fail { color: var(--warning); border-color: currentColor; }
  .doi { font-size: 11px; color: var(--text-muted); word-break: break-all; }
  .fb { display: flex; gap: 6px; margin-top: 6px; }
  .fb input { flex: 1; font: 12px ui-monospace, monospace; }
  .acts { display: flex; gap: 4px; align-items: flex-start; flex: none; }
  .acts button { padding: 3px 8px; font-size: 12.5px; }
  .loading { display: flex; gap: 8px; align-items: center; justify-content: center; margin-top: 20vh; }
  .spinner { width: 12px; height: 12px; border: 2px solid currentColor; border-right-color: transparent; border-radius: 50%; animation: spin 0.8s linear infinite; }
  @keyframes spin { to { transform: rotate(360deg); } }
  @media (max-width: 760px) {
    .dlg { inset: 0; transform: none; width: auto; height: auto; border-radius: 0; padding-top: env(safe-area-inset-top); }
    .tree li { flex-direction: column; }
    .tabs input { width: 100%; order: 3; }
    .tabs { flex-wrap: wrap; }
  }
</style>
