<script lang="ts">
  import type { Folder, Kind, Stats } from "$lib/api";
  import ThemePicker from "./ThemePicker.svelte";

  let {
    folders,
    mobile = false,
    selected,
    kind,
    counts,
    onselect,
    onkind,
    onadd,
    onrescan,
    onremove,
  }: {
    folders: Folder[];
    mobile?: boolean;
    selected: number | null;
    kind: Kind | null;
    counts: Stats | null;
    onselect: (id: number | null) => void;
    onkind: (k: Kind | null) => void;
    onadd: () => void;
    onrescan: (id: number) => void;
    onremove: (f: Folder) => void;
  } = $props();

  const shortName = (p: string) => p.split(/[\\/]/).filter(Boolean).pop() ?? p;
</script>

<aside>
  <div class="brand">
    <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true">
      <path d="M12 2 5 13h14L12 2Z" fill="var(--danger)" />
      <circle cx="12" cy="16" r="5" fill="var(--star)" opacity=".9" />
      <rect x="7" y="13" width="10" height="2.2" rx="1.1" fill="var(--text)" opacity=".85" />
    </svg>
    <span>PaperGnome</span>
  </div>

  <nav>
    <button class="item" class:active={selected === null && kind === null} onclick={() => onkind(null)}>
      <span class="ico" aria-hidden="true">▤</span><span>Everything</span><span class="count">{counts?.items ?? 0}</span>
    </button>
    <button class="item" class:active={selected === null && kind === "paper"} onclick={() => onkind("paper")}>
      <span class="ico" aria-hidden="true">📄</span><span>Papers</span><span class="count">{counts?.papers ?? 0}</span>
    </button>
    <button class="item" class:active={selected === null && kind === "book"} onclick={() => onkind("book")}>
      <span class="ico" aria-hidden="true">📚</span><span>Books</span><span class="count">{counts?.books ?? 0}</span>
    </button>

    <div class="section">
      <span>{mobile ? "Library" : "Folders"}</span>
      {#if !mobile}<button class="ghost icon" title="Add a folder" onclick={onadd}>＋</button>{/if}
    </div>

    {#each folders as f (f.id)}
      <div class="row" class:active={selected === f.id}>
        <button class="item" title={f.path} onclick={() => onselect(f.id)}>
          <span class="name" class:unreachable={!f.reachable}>
            {f.managed ? "Imported" : shortName(f.path)}
          </span>
          {#if !f.reachable}<span class="badge" title="Drive not mounted or folder moved">offline</span>{/if}
          <span class="count">{f.file_count}</span>
        </button>
        <div class="actions">
          <button class="ghost icon" title="Rescan" onclick={() => onrescan(f.id)}>↻</button>
          {#if !f.managed}
            <button class="ghost icon" title="Remove from library (files are not deleted)"
                    onclick={() => onremove(f)}>✕</button>
          {/if}
        </div>
      </div>
    {/each}
    {#if !mobile && folders.every((f) => f.managed)}
      <p class="muted hint">Add a folder of papers or books. Files stay where they are.</p>
    {/if}
  </nav>

  <footer><ThemePicker /></footer>
</aside>

<style>
  aside {
    background: var(--sidebar); border-right: 1px solid var(--border);
    display: flex; flex-direction: column; min-height: 0;
  }
  .brand { display: flex; align-items: center; gap: 8px; padding: 14px 14px 10px; font-weight: 700; font-size: 15px; }
  nav { flex: 1; overflow: auto; padding: 4px 8px; }
  .section {
    display: flex; align-items: center; justify-content: space-between;
    margin: 14px 6px 4px; font-size: 12px; font-weight: 600; text-transform: uppercase;
    letter-spacing: 0.04em; color: var(--text-muted);
  }
  .item {
    width: 100%; display: flex; align-items: center; gap: 6px; text-align: left;
    border: none; background: transparent; padding: 6px 8px; border-radius: 8px;
  }
  .item:hover { background: var(--surface-2); }
  .item.active, .row.active .item { background: var(--selection); }
  .row { position: relative; }
  .row .actions { position: absolute; right: 34px; top: 2px; display: none; }
  .row:hover .actions { display: flex; }
  .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; }
  .unreachable { color: var(--text-muted); text-decoration: line-through; }
  .ico { width: 18px; text-align: center; font-size: 13px; flex: none; }
  .count { margin-left: auto; color: var(--text-muted); font-size: 12px; font-variant-numeric: tabular-nums; }
  .badge { font-size: 10px; color: var(--warning); border: 1px solid currentColor; border-radius: 6px; padding: 0 4px; }
  .icon { padding: 0 6px; line-height: 22px; font-size: 13px; }
  .hint { padding: 4px 8px; font-size: 13px; }
  footer { padding: 8px; border-top: 1px solid var(--border); }
</style>
