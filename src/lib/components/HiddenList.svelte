<script lang="ts">
  import * as api from "$lib/api";
  import type { HiddenFile } from "$lib/api";

  let { onchange }: { onchange: () => void } = $props();

  let items = $state<HiddenFile[]>([]);
  let filter = $state("");
  const load = async () => (items = await api.listHidden());
  $effect(() => { load(); });

  const shown = $derived(
    items.filter((h) => !filter || (h.paths.join(" ") + (h.note ?? "")).toLowerCase().includes(filter.toLowerCase())),
  );
  const label = (h: HiddenFile) => api.tildify(h.paths[0] ?? h.note ?? h.sha256.slice(0, 12));

  async function restore(h: HiddenFile) {
    await api.unhide(h.sha256);
    await load();
    onchange();
  }
</script>

<div class="wrap">
  <p class="muted intro">
    These files sit inside your linked folders but are kept out of the library (personal documents, forms, slides…).
    They stay hidden even if renamed or moved. Restore one to index it as a normal item.
  </p>
  <input type="search" placeholder="Filter hidden files" bind:value={filter} />
  <ul>
    {#each shown.slice(0, 500) as h (h.sha256)}
      <li>
        <span class="mono path" title={h.paths.join("\n")}>{label(h)}</span>
        {#if h.paths.length > 1}<span class="muted">+{h.paths.length - 1} copies</span>{/if}
        <button onclick={() => restore(h)}>Restore</button>
      </li>
    {/each}
  </ul>
  {#if shown.length > 500}<p class="muted">Showing 500 of {shown.length}. Filter to find others.</p>{/if}
</div>

<style>
  .wrap { padding: 14px; display: flex; flex-direction: column; gap: 10px; }
  .intro { margin: 0; max-width: 70ch; }
  ul { list-style: none; margin: 0; padding: 0; }
  li { display: flex; align-items: center; gap: 10px; padding: 6px 0; border-bottom: 1px solid var(--border); }
  .path { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
