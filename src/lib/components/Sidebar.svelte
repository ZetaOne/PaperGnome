<script lang="ts">
  import { confirm } from "@tauri-apps/plugin-dialog";
  import * as api from "$lib/api";
  import type { Collection, Folder, Stats, View } from "$lib/api";
  import ThemePicker from "./ThemePicker.svelte";

  let {
    folders,
    collections,
    mobile = false,
    view,
    counts,
    onview,
    onadd,
    ondrive,
    onrescan,
    onremove,
    onchange,
    ondropitems,
  }: {
    folders: Folder[];
    collections: Collection[];
    mobile?: boolean;
    view: View;
    counts: Stats | null;
    onview: (v: View) => void;
    onadd: () => void;
    ondrive?: () => void;
    onrescan: (id: number) => void;
    onremove: (f: Folder) => void;
    onchange: () => void;
    ondropitems: (collectionId: number, paperIds: number[]) => void;
  } = $props();

  const shortName = (p: string) => p.split(/[\\/]/).filter(Boolean).pop() ?? p;
  const is = (v: View) => api.sameView(v, view);

  // Tree helpers
  const children = $derived.by(() => {
    const m = new Map<number | null, Collection[]>();
    for (const c of collections) {
      const k = c.parent_id ?? null;
      if (!m.has(k)) m.set(k, []);
      m.get(k)!.push(c);
    }
    return m;
  });
  function total(id: number): number {
    const c = collections.find((x) => x.id === id);
    return (c?.count ?? 0) + (children.get(id) ?? []).reduce((n, k) => n + total(k.id), 0);
  }
  let open = $state<Record<number, boolean>>({});
  const isOpen = (id: number) => open[id] ?? false;

  // Inline create / rename
  let editing = $state<{ mode: "new"; parent: number | null } | { mode: "rename"; id: number } | null>(null);
  let draft = $state("");
  let err = $state<string | null>(null);

  function startNew(parent: number | null) {
    editing = { mode: "new", parent };
    draft = "";
    if (parent != null) open[parent] = true;
  }
  function startRename(c: Collection) {
    editing = { mode: "rename", id: c.id };
    draft = c.name;
  }
  async function commit() {
    const e = editing;
    editing = null;
    if (!e || !draft.trim()) return;
    try {
      if (e.mode === "new") await api.createCollection(draft.trim(), e.parent);
      else await api.renameCollection(e.id, draft.trim());
      err = null;
      onchange();
    } catch (x) {
      err = api.errMsg(x);
    }
  }
  async function remove(c: Collection) {
    const n = total(c.id);
    const subs = children.get(c.id)?.length ? " and its sub-collections" : "";
    const ok = await confirm(`Delete collection “${c.name}”${subs}?\n\n${n} item(s) stay in your library.`,
      { title: "Delete collection", kind: "warning", okLabel: "Delete" });
    if (!ok) return;
    await api.deleteCollection(c.id);
    if (is({ type: "collection", id: c.id })) onview({ type: "all" });
    onchange();
  }
  function autofocus(node: HTMLInputElement) {
    node.focus();
    node.select();
  }

  // Drag items from the list onto a collection
  let dropTarget = $state<number | null>(null);
  function onDrop(e: DragEvent, id: number) {
    e.preventDefault();
    dropTarget = null;
    const raw = e.dataTransfer?.getData("application/x-papergnome-items");
    if (raw) ondropitems(id, JSON.parse(raw));
  }
</script>

{#snippet editor()}
  <input class="edit" use:autofocus bind:value={draft} placeholder="Collection name"
         onkeydown={(e) => { if (e.key === "Enter") commit(); if (e.key === "Escape") editing = null; }}
         onblur={commit} />
{/snippet}

{#snippet tree(parent: number | null, depth: number)}
  {#each children.get(parent) ?? [] as c (c.id)}
    {@const kids = children.get(c.id) ?? []}
    <div class="row" class:active={is({ type: "collection", id: c.id })} class:drop={dropTarget === c.id}
         style:--depth={depth}
         ondragover={(e) => { e.preventDefault(); dropTarget = c.id; }}
         ondragleave={() => dropTarget === c.id && (dropTarget = null)}
         ondrop={(e) => onDrop(e, c.id)} role="treeitem" tabindex="-1" aria-selected={is({ type: "collection", id: c.id })}
         aria-expanded={kids.length ? isOpen(c.id) : undefined}>
      {#if editing?.mode === "rename" && editing.id === c.id}
        {@render editor()}
      {:else}
        <button class="twisty ghost" aria-label={isOpen(c.id) ? "Collapse" : "Expand"}
                style:visibility={kids.length ? "visible" : "hidden"}
                onclick={() => (open[c.id] = !isOpen(c.id))}>{isOpen(c.id) ? "▾" : "▸"}</button>
        <button class="item" title={c.name} onclick={() => onview({ type: "collection", id: c.id })}
                ondblclick={() => startRename(c)}>
          <span class="name">{c.name}</span><span class="count">{total(c.id)}</span>
        </button>
        <div class="actions">
          <button class="ghost icon" title="New sub-collection" onclick={() => startNew(c.id)}>＋</button>
          <button class="ghost icon" title="Rename" onclick={() => startRename(c)}>✎</button>
          <button class="ghost icon" title="Delete collection" onclick={() => remove(c)}>✕</button>
        </div>
      {/if}
    </div>
    {#if editing?.mode === "new" && editing.parent === c.id}
      <div class="row" style:--depth={depth + 1}>{@render editor()}</div>
    {/if}
    {#if kids.length && isOpen(c.id)}{@render tree(c.id, depth + 1)}{/if}
  {/each}
{/snippet}

<aside>
  <div class="brand">
    <img src="/favicon.png" alt="" width="28" height="28" />
    <span>PaperGnome</span>
  </div>

  <nav>
    <button class="item top" class:active={is({ type: "all" })} onclick={() => onview({ type: "all" })}>
      <span class="ico" aria-hidden="true">▤</span><span>Everything</span><span class="count">{counts?.items ?? 0}</span>
    </button>
    <button class="item top" class:active={is({ type: "kind", kind: "paper" })} onclick={() => onview({ type: "kind", kind: "paper" })}>
      <span class="ico" aria-hidden="true">📄</span><span>Papers</span><span class="count">{counts?.papers ?? 0}</span>
    </button>
    <button class="item top" class:active={is({ type: "kind", kind: "book" })} onclick={() => onview({ type: "kind", kind: "book" })}>
      <span class="ico" aria-hidden="true">📚</span><span>Books</span><span class="count">{counts?.books ?? 0}</span>
    </button>
    <button class="item top" class:active={is({ type: "focus" })} onclick={() => onview({ type: "focus" })}
            title="Papers you study closely: each has its own folder with notes, highlights and references">
      <span class="ico" aria-hidden="true">◎</span><span>Focus</span><span class="count">{counts?.focus ?? 0}</span>
    </button>
    {#if collections.length}
      <button class="item top" class:active={is({ type: "unfiled" })} onclick={() => onview({ type: "unfiled" })}>
        <span class="ico" aria-hidden="true">◌</span><span>Unfiled</span><span class="count">{counts?.unfiled ?? 0}</span>
      </button>
    {/if}

    <div class="section">
      <span>Collections</span>
      <button class="ghost icon" title="New collection" onclick={() => startNew(null)}>＋</button>
    </div>
    {#if editing?.mode === "new" && editing.parent === null}<div class="row" style:--depth={0}>{@render editor()}</div>{/if}
    {#if err}<p class="error">{err}</p>{/if}
    <div role="tree" aria-label="Collections">{@render tree(null, 0)}</div>
    {#if !collections.length && editing == null}
      <p class="muted hint">Group papers and books into collections. Drag items here, or use the detail pane.</p>
    {/if}

    <div class="section">
      <span>{mobile ? "Library" : "Folders"}</span>
      {#if !mobile}<button class="ghost icon" title="Add a folder" onclick={onadd}>＋</button>{/if}
    </div>
    {#each folders as f (f.id)}
      <div class="row" class:active={is({ type: "folder", id: f.id })} style:--depth={0}>
        <button class="item" title={api.tildify(f.path)} onclick={() => onview({ type: "folder", id: f.id })}>
          <span class="name" class:unreachable={!f.reachable}>{f.managed ? "Imported" : shortName(f.path)}</span>
          {#if !f.reachable}<span class="badge" title="Drive not mounted or folder moved">offline</span>{/if}
          <span class="count">{f.file_count}</span>
        </button>
        <div class="actions">
          <button class="ghost icon" title="Rescan" onclick={() => onrescan(f.id)}>↻</button>
          {#if !f.managed}
            <button class="ghost icon" title="Remove from library (files are not deleted)" onclick={() => onremove(f)}>✕</button>
          {/if}
        </div>
      </div>
    {/each}

    {#if !mobile && ondrive}
      <button class="item top drive" onclick={ondrive} title="Sync folders from your Google Drive">
        <span class="ico" aria-hidden="true">☁</span><span>Google Drive</span>
      </button>
    {/if}

    {#if (counts?.hidden ?? 0) > 0}
      <button class="item top hidden-link" class:active={is({ type: "hidden" })} onclick={() => onview({ type: "hidden" })}>
        <span class="ico" aria-hidden="true">⊘</span><span>Hidden files</span><span class="count">{counts?.hidden}</span>
      </button>
    {/if}
  </nav>

  <footer><ThemePicker /></footer>
</aside>

<style>
  aside { background: var(--sidebar); border-right: 1px solid var(--border); display: flex; flex-direction: column; min-height: 0; min-width: 0; overflow: hidden; }
  .brand { display: flex; align-items: center; gap: 8px; padding: 14px 14px 10px; font-weight: 700; font-size: 15px; }
  .brand img { border-radius: 6px; }
  nav { flex: 1; overflow-y: auto; overflow-x: hidden; padding: 4px 8px 12px; }
  .section {
    display: flex; align-items: center; justify-content: space-between;
    margin: 14px 6px 4px; font-size: 12px; font-weight: 600; text-transform: uppercase;
    letter-spacing: 0.04em; color: var(--text-muted);
  }
  .item {
    flex: 1; min-width: 0; display: flex; align-items: center; gap: 6px; text-align: left;
    border: none; background: transparent; padding: 5px 8px; border-radius: 8px;
  }
  .item.top { width: 100%; }
  .item:hover { background: var(--surface-2); }
  .item.active, .row.active .item { background: var(--selection); }
  .row { position: relative; display: flex; align-items: center; min-width: 0; padding-left: calc(var(--depth, 0) * 14px); border-radius: 8px; }
  .row.drop { outline: 2px dashed var(--accent); outline-offset: -2px; }
  .row .actions { position: absolute; right: 2px; top: 50%; transform: translateY(-50%); display: none;
                  background: var(--sidebar); border-radius: 6px; }
  .row:hover .actions, .actions:focus-within { display: flex; }
  /* The buttons take the place of the count, never the name. */
  .row:hover .count, .row:has(.actions:focus-within) .count { visibility: hidden; }
  .row:has(.actions) .name { padding-right: 4px; }
  .twisty { padding: 0 2px; width: 18px; font-size: 11px; color: var(--text-muted); border: none; }
  .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; }
  .unreachable { color: var(--text-muted); text-decoration: line-through; }
  .ico { width: 18px; text-align: center; font-size: 13px; flex: none; }
  .count { margin-left: auto; color: var(--text-muted); font-size: 12px; font-variant-numeric: tabular-nums; }
  .badge { font-size: 10px; color: var(--warning); border: 1px solid currentColor; border-radius: 6px; padding: 0 4px; }
  .icon { padding: 0 6px; line-height: 22px; font-size: 13px; }
  .hint { padding: 2px 8px; font-size: 12.5px; margin: 4px 0; }
  .error { color: var(--danger); font-size: 12px; margin: 2px 8px; }
  .edit { flex: 1; margin: 2px 0 2px 18px; padding: 4px 8px; font-size: 13px; }
  .drive { margin-top: 4px; color: var(--text-muted); }
  .hidden-link { margin-top: 14px; color: var(--text-muted); }
  footer { padding: 8px; border-top: 1px solid var(--border); }
</style>
