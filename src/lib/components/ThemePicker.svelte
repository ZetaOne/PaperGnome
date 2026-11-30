<script lang="ts">
  import { THEMES, theme } from "$lib/theme.svelte";

  let open = $state(false);
  const label = $derived(THEMES.find((t) => t.id === theme.current)?.label ?? "Theme");
</script>

<svelte:window onclick={() => (open = false)} />

<div class="picker">
  <button class="ghost trigger" onclick={(e) => { e.stopPropagation(); open = !open; }}
          aria-haspopup="listbox" aria-expanded={open}>
    <span class="dot" style:--a={THEMES.find((t) => t.id === theme.current)?.swatch[0]}
          style:--b={THEMES.find((t) => t.id === theme.current)?.swatch[1]}></span>
    {label}
  </button>
  {#if open}
    <ul class="menu" role="listbox" aria-label="Theme">
      {#each THEMES as t (t.id)}
        <li>
          <button class="ghost" role="option" aria-selected={theme.current === t.id}
                  onclick={() => { theme.set(t.id); open = false; }}>
            <span class="dot" style:--a={t.swatch[0]} style:--b={t.swatch[1]}></span>
            {t.label}
            {#if theme.current === t.id}<span class="check">✓</span>{/if}
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .picker { position: relative; }
  .trigger { width: 100%; display: flex; align-items: center; gap: 8px; color: var(--text-muted); }
  .dot {
    width: 14px; height: 14px; border-radius: 50%; flex: none;
    background: linear-gradient(135deg, var(--a) 50%, var(--b) 50%);
    border: 1px solid var(--border);
  }
  .menu {
    position: absolute; bottom: calc(100% + 6px); left: 0; right: 0; z-index: 20;
    list-style: none; margin: 0; padding: 4px;
    background: var(--surface); border: 1px solid var(--border); border-radius: 10px;
    box-shadow: 0 8px 24px rgb(0 0 0 / 0.18);
  }
  .menu button { width: 100%; display: flex; align-items: center; gap: 8px; text-align: left; }
  .check { margin-left: auto; color: var(--accent); }
</style>
