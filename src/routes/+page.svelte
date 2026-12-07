<script lang="ts">
  import { onMount } from "svelte";
  import { open as openDialog, confirm } from "@tauri-apps/plugin-dialog";
  import { readFile } from "@tauri-apps/plugin-fs";
  import * as api from "$lib/api";
  import type { Collection, Folder, Paper, PaperPatch, PlatformInfo, ScanStatus, Stats, View } from "$lib/api";
  import Sidebar from "$lib/components/Sidebar.svelte";
  import HiddenList from "$lib/components/HiddenList.svelte";
  import PaperTable from "$lib/components/PaperTable.svelte";
  import DetailPane from "$lib/components/DetailPane.svelte";
  import Reader from "$lib/components/Reader.svelte";
  import References from "$lib/components/References.svelte";
  import OrganizeAI from "$lib/components/OrganizeAI.svelte";
  import GoogleDrive from "$lib/components/GoogleDrive.svelte";
  import { TEXT_SIZES, theme } from "$lib/theme.svelte";
  import { onOpenUrl, getCurrent as currentDeepLinks } from "@tauri-apps/plugin-deep-link";

  const PAGE = 200;

  let ready = $state(false);
  let fatal = $state<string | null>(null);
  let toast = $state<string | null>(null);
  let platform = $state<PlatformInfo | null>(null);

  let folders = $state<Folder[]>([]);
  let papers = $state<Paper[]>([]);
  let total = $state(0);
  let counts = $state<Stats | null>(null);
  let view = $state<View>({ type: "all" });
  let collections = $state<Collection[]>([]);
  const labels = $derived(api.collectionLabels(collections));
  let q = $state("");
  let sort = $state("added");
  let selectedId = $state<number | null>(null);
  let detail = $state<Paper | null>(null);
  let scan = $state<ScanStatus | null>(null);
  let navOpen = $state(false);
  let searchEl: HTMLInputElement | undefined = $state();
  let reading = $state<{ paper: Paper; path: string; page: number } | null>(null);
  let refsFor = $state<Paper | null>(null);
  let aiOpen = $state(false);
  let driveOpen = $state(false);

  const mobile = $derived(platform?.mobile ?? false);

  function notify(msg: string) {
    toast = msg;
    setTimeout(() => toast === msg && (toast = null), 4000);
  }

  async function loadFolders() {
    [folders, collections, counts] = await Promise.all([api.listFolders(), api.listCollections(), api.stats()]);
  }

  async function loadPapers(append = false) {
    if (view.type === "hidden") { papers = []; total = counts?.hidden ?? 0; return; }
    const res = await api.listPapers({
      q, sort, limit: PAGE, offset: append ? papers.length : 0,
      kind: view.type === "kind" ? view.kind : null,
      folder_id: view.type === "folder" ? view.id : null,
      collection_id: view.type === "collection" ? view.id : null,
      unfiled: view.type === "unfiled",
      focus: view.type === "focus",
    });
    total = res.total;
    papers = append ? [...papers, ...res.items] : res.items;
  }

  async function loadDetail(id: number | null) {
    detail = id == null ? null : await api.getPaper(id).catch(() => null);
  }

  // Re-query when search, sort or folder change (search is debounced).
  let debounce: ReturnType<typeof setTimeout>;
  $effect(() => {
    void q; void sort; void view;
    if (!ready) return;
    clearTimeout(debounce);
    debounce = setTimeout(() => loadPapers().catch((e) => notify(api.errMsg(e))), 180);
  });

  $effect(() => { if (ready) loadDetail(selectedId); });

  // Poll indexing status; refresh lists while a scan runs and once when it ends.
  async function pollScan() {
    try {
      const s = await api.scanStatus();
      const wasBusy = scan?.running || (scan?.queued ?? 0) > 0;
      const busy = s.running || s.queued > 0;
      scan = s;
      if (busy || wasBusy) {
        await Promise.all([loadFolders(), loadPapers()]);
        if (!busy && selectedId != null) loadDetail(selectedId);
      }
    } catch {}
  }

  // AI apps connected through `papergnome mcp` write the library from another process:
  // notice it and refresh.
  let lastVersion: number | null = null;
  let driveWasRunning = false;
  function watchExternal() {
    setInterval(async () => {
      try {
        const v = await api.libraryVersion();
        if (lastVersion != null && v !== lastVersion) {
          await loadFolders();
          await loadPapers();
          if (selectedId != null) loadDetail(selectedId);
        }
        lastVersion = v;
        // A Google Drive sync (e.g. the one at start-up) just finished: show what it fetched.
        if (!mobile) {
          const d = await api.driveStatus();
          if (driveWasRunning && !d.sync.running) {
            await refreshAll();
            if (d.sync.downloaded && !driveOpen) notify(`Google Drive: ${d.sync.downloaded} new file${d.sync.downloaded === 1 ? "" : "s"}`);
          }
          driveWasRunning = d.sync.running;
        }
      } catch {}
    }, 3000);
  }

  onMount(() => {
    let timer: ReturnType<typeof setInterval>;
    (async () => {
      try {
        platform = await api.platformInfo();
        api.setHome(platform.home);
        await Promise.all([loadFolders(), loadPapers()]);
        ready = true;
        timer = setInterval(pollScan, 1200);
        watchExternal();
        // papergnome://open?paper=12&page=4 links (from Obsidian notes).
        currentDeepLinks().then((u) => u && handleLinks(u)).catch(() => {});
        onOpenUrl(handleLinks).catch(() => {});
      } catch (e) {
        fatal = api.errMsg(e);
      }
    })();
    return () => clearInterval(timer);
  });

  async function addFolder() {
    const picked = await openDialog({ directory: true, multiple: false, title: "Add a folder of papers" });
    if (typeof picked !== "string") return;
    try {
      await api.addFolder(picked);
      await loadFolders();
      notify("Folder added. Indexing…");
    } catch (e) {
      notify(api.errMsg(e));
    }
  }

  async function importPdfs() {
    // Android pickers filter by MIME type and can hide e-books, so phones get an unfiltered picker.
    const filters = mobile ? undefined : [{ name: "Papers & books", extensions: api.FORMATS }];
    const picked = await openDialog({ multiple: true, title: "Import papers and books", filters });
    const list = picked == null ? [] : Array.isArray(picked) ? picked : [picked];
    if (!list.length) return;
    try {
      if (mobile) {
        // Phones hand us content:// URIs; read the bytes and send them to the core.
        for (const uri of list) {
          const name = decodeURIComponent(uri.split("/").pop() ?? "");
          await api.importBytes(name, await readFile(uri));
        }
      } else {
        await api.importFiles(list);
      }
      notify(`Imported ${list.length} file${list.length > 1 ? "s" : ""}. Indexing…`);
    } catch (e) {
      notify(api.errMsg(e));
    }
  }

  async function removeFolder(f: Folder) {
    const ok = await confirm(
      `Remove “${f.path}” from the library?\n\nYour files are not touched; only PaperGnome's records for them are removed.`,
      { title: "Remove folder", kind: "warning", okLabel: "Remove" });
    if (!ok) return;
    try {
      await api.removeFolder(f.id);
      if (view.type === "folder" && view.id === f.id) view = { type: "all" };
      await Promise.all([loadFolders(), loadPapers()]);
    } catch (e) {
      notify(api.errMsg(e));
    }
  }

  async function rescan(id: number) {
    await api.scanFolder(id).catch((e) => notify(api.errMsg(e)));
    notify("Rescanning…");
  }

  async function patch(changes: PaperPatch) {
    if (detail == null) return;
    try {
      const updated = await api.patchPaper(detail.id, changes);
      detail = updated;
      papers = papers.map((p) => (p.id === updated.id ? { ...p, ...changes } : p));
    } catch (e) {
      notify(api.errMsg(e));
    }
  }

  async function setCollection(collectionId: number, add: boolean) {
    if (detail == null) return;
    try {
      if (add) await api.addToCollection(collectionId, [detail.id]);
      else await api.removeFromCollection(collectionId, detail.id);
      await Promise.all([loadDetail(detail.id), loadFolders()]);
      if (!add && view.type === "collection") await loadPapers();
    } catch (e) {
      notify(api.errMsg(e));
    }
  }

  async function fileItems(collectionId: number, ids: number[]) {
    const n = await api.addToCollection(collectionId, ids).catch((e) => (notify(api.errMsg(e)), 0));
    notify(n ? `Added to ${labels.get(collectionId)}` : `Already in ${labels.get(collectionId)}`);
    await loadFolders();
    if (detail && ids.includes(detail.id)) loadDetail(detail.id);
  }

  async function hideCurrent() {
    if (detail == null) return;
    const ok = await confirm(
      `Hide “${detail.title}” from the library?\n\nThe file is not deleted. It stays hidden even if renamed; restore it from “Hidden files” in the sidebar.`,
      { title: "Hide from library", kind: "warning", okLabel: "Hide" });
    if (!ok) return;
    await api.hidePaper(detail.id).catch((e) => notify(api.errMsg(e)));
    selectedId = null;
    await Promise.all([loadFolders(), loadPapers()]);
  }

  async function refreshAll() {
    await loadFolders();
    await loadPapers();
  }

  /** Local copy of a file (Google Drive items download on demand), or null on failure. */
  async function local(path: string): Promise<string | null> {
    if (!api.isCloud(path)) return path;
    notify("Downloading from Google Drive…");
    try { return await api.localFile(path); }
    catch (e) { notify(api.errMsg(e)); return null; }
  }

  async function readPaperAt(p: Paper, path: string, page = 1) {
    const l = await local(path);
    if (l) reading = { paper: p, path: l, page };
  }

  async function openFile(path: string) {
    const l = await local(path);
    if (l) api.openPath(l).catch((e) => notify(api.errMsg(e)));
  }

  function openPaper(p: Paper, page = 1) {
    if (!p.file_path || p.missing) { notify("This item's file is missing."); return; }
    if (p.format === "pdf") readPaperAt(p, p.file_path, page);
    else openFile(p.file_path);
  }

  async function handleLinks(urls: string[]) {
    for (const raw of urls) {
      try {
        const u = new URL(raw);
        const id = Number(u.searchParams.get("paper"));
        if (u.protocol !== "papergnome:" || !id) continue;
        const p = await api.getPaper(id);
        selectedId = id;
        openPaper(p, Number(u.searchParams.get("page")) || 1);
      } catch (e) {
        notify(`Couldn't open link: ${api.errMsg(e)}`);
      }
    }
  }

  function onKey(e: KeyboardEvent) {
    if (reading || refsFor || aiOpen || driveOpen) return;
    if (e.ctrlKey || e.metaKey) {
      const i = TEXT_SIZES.indexOf(theme.size);
      if (e.key === "=" || e.key === "+") { e.preventDefault(); theme.setSize(TEXT_SIZES[Math.min(TEXT_SIZES.length - 1, i + 1)]); return; }
      if (e.key === "-") { e.preventDefault(); theme.setSize(TEXT_SIZES[Math.max(0, i - 1)]); return; }
      if (e.key === "0") { e.preventDefault(); theme.setSize(1); return; }
    }
    const typing = (e.target as HTMLElement)?.matches?.("input, textarea");
    if ((e.key === "/" && !typing) || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f")) {
      e.preventDefault();
      searchEl?.focus();
      searchEl?.select();
      return;
    }
    if (e.key === "Escape" && typing && e.target === searchEl) { q = ""; searchEl?.blur(); return; }
    if (typing || papers.length === 0) return;
    const i = papers.findIndex((p) => p.id === selectedId);
    if (e.key === "ArrowDown" || e.key === "j") {
      e.preventDefault();
      selectedId = papers[Math.min(i + 1, papers.length - 1)].id;
    } else if (e.key === "ArrowUp" || e.key === "k") {
      e.preventDefault();
      selectedId = papers[Math.max(i - 1, 0)].id;
    } else if (e.key === "Enter" && i >= 0) {
      openPaper(papers[i]);
    }
  }

  const scanning = $derived(!!scan && (scan.running || scan.queued > 0));
  const linkedFolders = $derived(folders.filter((f) => !f.managed));
  const viewTitle = $derived(
    view.type === "all" ? "Everything"
    : view.type === "kind" ? (view.kind === "book" ? "Books" : "Papers")
    : view.type === "unfiled" ? "Unfiled"
    : view.type === "hidden" ? "Hidden"
    : view.type === "focus" ? "Focus"
    : view.type === "collection" ? (labels.get(view.id) ?? "Collection")
    : (folders.find((f) => f.id === (view as { id: number }).id)?.path.split(/[\\/]/).pop() ?? "Folder"),
  );
</script>

<svelte:window onkeydown={onKey} />

{#if fatal}
  <div class="center">
    <h2>Couldn't open the library</h2>
    <p class="muted">{fatal}</p>
  </div>
{:else if !ready}
  <div class="center muted">Waking the gnome…</div>
{:else}
  <div class="app" class:has-detail={detail != null}>
    <div class="nav" class:open={navOpen}>
      <Sidebar {folders} {collections} {mobile} {counts} {view}
               onview={(v) => { view = v; selectedId = null; navOpen = false; }}
               onadd={addFolder} onrescan={rescan} onremove={removeFolder}
               onchange={refreshAll} ondropitems={fileItems} ondrive={() => (driveOpen = true)} />
    </div>
    {#if navOpen}<button class="scrim" aria-label="Close menu" onclick={() => (navOpen = false)}></button>{/if}

    <main>
      <header>
        <button class="ghost menu-btn" aria-label="Menu" onclick={() => (navOpen = true)}>☰</button>
        <input type="search" placeholder={mobile ? "Search library" : "Search titles, authors, DOIs, ISBNs…  ( / )"}
               bind:value={q} bind:this={searchEl} />
        <select bind:value={sort} aria-label="Sort by">
          <option value="added">Recent</option>
          <option value="title">Title</option>
          <option value="year">Year</option>
          <option value="rating">Rating</option>
        </select>
        {#if !mobile}<button onclick={() => (aiOpen = true)} title="Organise your library with Claude or ChatGPT, using the account you already have">✨ Organise</button>{/if}
        <button onclick={importPdfs} title="Copy papers or books into the PaperGnome library">Import</button>
        {#if !mobile}<button class="primary" onclick={addFolder}>Add folder</button>{/if}
      </header>

      <div class="list">
        {#if view.type === "hidden"}
          <HiddenList onchange={refreshAll} />
        {:else if papers.length}
          <PaperTable {papers} {selectedId} compact={mobile} onselect={(id) => (selectedId = id)} onopen={openPaper} />
          {#if papers.length < total}
            <div class="more"><button onclick={() => loadPapers(true)}>Load more ({total - papers.length} left)</button></div>
          {/if}
        {:else if q}
          <div class="empty muted">Nothing matches “{q}”.</div>
        {:else if (counts?.items ?? 0) === 0 && !scanning}
          <div class="empty">
            <h2>Your library is empty</h2>
            {#if mobile}
              <p class="muted">Import papers and books (PDF, EPUB, MOBI, AZW3, DjVu, FB2) from your phone's files or downloads.</p>
              <button class="primary" onclick={importPdfs}>Import files</button>
            {:else}
              <p class="muted">Point PaperGnome at folders where you already keep papers and books: PDF, EPUB, MOBI, AZW3, DjVu or FB2. Nothing is moved or copied, and new or renamed files are picked up automatically.</p>
              <div class="row-buttons">
                <button class="primary" onclick={addFolder}>Add a folder</button>
                <button onclick={importPdfs}>Import files</button>
              </div>
              {#if linkedFolders.length === 0}<p class="muted small">Imported files are copied to {api.tildify(platform?.library_dir ?? "")}</p>{/if}
            {/if}
          </div>
        {:else}
          <div class="empty muted">{scanning ? "Indexing…" : view.type === "collection" ? "This collection is empty. Drag items onto it in the sidebar." : view.type === "unfiled" ? "Everything is filed into a collection." : view.type === "focus" ? "No Focus papers yet. Open a PDF, highlight it, and press “Focus this paper”." : "Nothing here yet."}</div>
        {/if}
      </div>

      <footer class="status">
        <span>{viewTitle} · {total} {view.type === "kind" && view.kind === "book" ? (total === 1 ? "book" : "books") : view.type === "kind" ? (total === 1 ? "paper" : "papers") : view.type === "hidden" ? "hidden files" : (total === 1 ? "item" : "items")}{q ? " matching" : ""}</span>
        {#if scanning && scan}
          <span class="scan"><span class="spinner"></span>Indexing · {scan.seen} files · {scan.added} new{scan.queued ? ` · ${scan.queued} queued` : ""}</span>
        {:else if scan?.errors?.length}
          <span class="warn" title={scan.errors.join("\n")}>{scan.errors.length} problem{scan.errors.length > 1 ? "s" : ""} in last scan</span>
        {/if}
        {#if !mobile}<span class="keys muted">/ search · ↑↓ move · Enter open</span>{/if}
      </footer>
    </main>

    <aside class="detail">
      {#if detail}
        <button class="ghost back" onclick={() => (selectedId = null)}>‹ Back</button>
        <DetailPane paper={detail} {mobile} {collections} {labels} onpatch={patch}
                    oncollection={setCollection} onhide={hideCurrent}
                    onread={(path) => detail && readPaperAt(detail, path)}
                    onopenfile={openFile}
                    onrefs={() => (refsFor = detail)} />
      {:else}
        <div class="center muted">Select a paper or book</div>
      {/if}
    </aside>
  </div>
{/if}

{#if reading}
  {#key reading.path + reading.page}
    <Reader paper={reading.paper} path={reading.path} startPage={reading.page} {mobile}
            onclose={() => (reading = null)} onnotify={notify}
            onfocuschange={() => { loadFolders(); if (view.type === "focus") loadPapers(); }}
            onrefs={() => reading && (refsFor = reading.paper)} />
  {/key}
{/if}

{#if refsFor}
  <References paper={refsFor} onclose={() => (refsFor = null)} onnotify={notify} onlibrarychange={refreshAll}
              onopenpaper={async (id) => { refsFor = null; selectedId = id; const p = await api.getPaper(id).catch(() => null); if (p) openPaper(p); }} />
{/if}

{#if driveOpen}
  <GoogleDrive onclose={() => (driveOpen = false)} onnotify={notify} onchange={refreshAll} />
{/if}

{#if aiOpen}
  <OrganizeAI {collections} {labels} {counts} onclose={() => (aiOpen = false)} onnotify={notify} onapplied={refreshAll} />
{/if}

{#if toast}<div class="toast" role="status">{toast}</div>{/if}

<style>
  .app { display: grid; grid-template-columns: 240px minmax(0, 1fr) 340px; height: 100vh; height: 100dvh; }
  .nav { display: flex; min-height: 0; min-width: 0; }
  .nav > :global(aside) { flex: 1; }
  main { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  header { display: flex; gap: 8px; padding: 10px 14px; border-bottom: 1px solid var(--border); padding-top: max(10px, env(safe-area-inset-top)); }
  header input { flex: 1; min-width: 0; }
  .menu-btn { display: none; font-size: 18px; padding: 2px 8px; }
  select { background: var(--surface); border: 1px solid var(--border); border-radius: 8px; padding: 5px 8px; }
  .list { flex: 1; overflow: auto; }
  .more { padding: 12px; text-align: center; }
  .empty { max-width: 440px; margin: 12vh auto; text-align: center; padding: 0 16px; }
  .empty h2 { margin-bottom: 6px; }
  .row-buttons { display: flex; gap: 8px; justify-content: center; }
  .small { font-size: 12px; word-break: break-all; }
  .status {
    display: flex; gap: 16px; align-items: center; padding: 5px 14px; font-size: 12px;
    border-top: 1px solid var(--border); background: var(--sidebar); color: var(--text-muted);
    padding-bottom: max(5px, env(safe-area-inset-bottom));
  }
  .status .keys { margin-left: auto; }
  .scan { display: flex; align-items: center; gap: 6px; color: var(--accent); }
  .warn { color: var(--warning); cursor: help; }
  .spinner { width: 10px; height: 10px; border: 2px solid currentColor; border-right-color: transparent; border-radius: 50%; animation: spin 0.8s linear infinite; }
  @keyframes spin { to { transform: rotate(360deg); } }
  .detail { border-left: 1px solid var(--border); background: var(--bg); display: flex; flex-direction: column; min-height: 0; }
  .back { display: none; align-self: flex-start; margin: 8px 8px 0; }
  .scrim { display: none; }
  .center { height: 100%; min-height: 50vh; display: flex; flex-direction: column; align-items: center; justify-content: center; text-align: center; padding: 24px; }
  .toast {
    position: fixed; bottom: 48px; left: 50%; transform: translateX(-50%); z-index: 50;
    background: var(--text); color: var(--bg); padding: 8px 14px; border-radius: 10px; font-size: 13px;
    box-shadow: 0 6px 20px rgb(0 0 0 / 0.25); max-width: 86vw;
  }
  @media (max-width: 1080px) { .app { grid-template-columns: 220px minmax(0, 1fr) 290px; } }

  /* Phones and narrow windows: drawer sidebar, full-screen detail. */
  @media (max-width: 760px) {
    .app { grid-template-columns: minmax(0, 1fr); }
    .menu-btn, .back { display: inline-block; }
    .nav {
      position: fixed; inset: 0 auto 0 0; width: min(82vw, 300px); z-index: 30;
      transform: translateX(-100%); transition: transform 0.2s ease;
      padding-top: env(safe-area-inset-top);
      background: var(--sidebar);
    }
    .nav.open { transform: none; box-shadow: 0 0 40px rgb(0 0 0 / 0.3); }
    .scrim { display: block; position: fixed; inset: 0; z-index: 25; background: rgb(0 0 0 / 0.35); border: none; border-radius: 0; }
    .detail { display: none; }
    .has-detail .detail {
      display: flex; position: fixed; inset: 0; z-index: 20; border: none;
      padding-top: env(safe-area-inset-top); padding-bottom: env(safe-area-inset-bottom);
    }
    header { padding: 8px 10px; gap: 6px; }
  }
</style>
