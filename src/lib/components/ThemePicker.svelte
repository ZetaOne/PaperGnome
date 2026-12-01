<script lang="ts">
  import { FONTS, TEXT_SIZES, THEMES, theme } from "$lib/theme.svelte";

  let open = $state(false);
  let custom = $state(theme.customFont);
  const label = $derived(THEMES.find((t) => t.id === theme.current)?.label ?? "Theme");
  const sizeIdx = $derived(Math.max(0, TEXT_SIZES.indexOf(theme.size)));
</script>

<svelte:window onclick={() => (open = false)} />

<div class="picker">
  <button class="ghost trigger" onclick={(e) => { e.stopPropagation(); open = !open; }}
          aria-haspopup="dialog" aria-expanded={open} title="Theme, font and text size">
    <span class="dot" style:--a={THEMES.find((t) => t.id === theme.current)?.swatch[0]}
          style:--b={THEMES.find((t) => t.id === theme.current)?.swatch[1]}></span>
    <span class="lbl">{label}</span>
    <span class="aa" aria-hidden="true">Aa</span>
  </button>
  {#if open}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="menu" role="dialog" aria-label="Appearance" tabindex="-1" onclick={(e) => e.stopPropagation()}>
      <h4>Theme</h4>
      <ul role="listbox" aria-label="Theme">
        {#each THEMES as t (t.id)}
          <li>
            <button class="ghost" role="option" aria-selected={theme.current === t.id} onclick={() => theme.set(t.id)}>
              <span class="dot" style:--a={t.swatch[0]} style:--b={t.swatch[1]}></span>
              {t.label}
              {#if theme.current === t.id}<span class="check">✓</span>{/if}
            </button>
          </li>
        {/each}
      </ul>

      <h4>Text size</h4>
      <div class="size">
        <button class="ghost" aria-label="Smaller text" disabled={sizeIdx === 0}
                onclick={() => theme.setSize(TEXT_SIZES[sizeIdx - 1])}>A−</button>
        <span class="pct">{Math.round(theme.size * 100)}%</span>
        <button class="ghost" aria-label="Larger text" disabled={sizeIdx === TEXT_SIZES.length - 1}
                onclick={() => theme.setSize(TEXT_SIZES[sizeIdx + 1])}>A+</button>
        {#if theme.size !== 1}<button class="ghost reset" onclick={() => theme.setSize(1)}>Reset</button>{/if}
      </div>

      <h4>Font</h4>
      <select value={theme.font} aria-label="Font"
              onchange={(e) => theme.setFont((e.currentTarget as HTMLSelectElement).value)}>
        {#each FONTS as f (f.id)}<option value={f.id} style:font-family={f.stack || undefined}>{f.label}</option>{/each}
      </select>
      {#if theme.font === "custom"}
        <input placeholder="Font name, e.g. Fira Sans" bind:value={custom}
               onchange={() => theme.setFont("custom", custom)} />
      {/if}
      <p class="sample">The quick gnome reads 42 papers.</p>
    </div>
  {/if}
</div>

<style>
  .picker { position: relative; }
  .trigger { width: 100%; display: flex; align-items: center; gap: 8px; color: var(--text-muted); }
  .lbl { flex: 1; text-align: left; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .aa { font-size: 12px; font-weight: 700; }
  .dot {
    width: 14px; height: 14px; border-radius: 50%; flex: none;
    background: linear-gradient(135deg, var(--a) 50%, var(--b) 50%);
    border: 1px solid var(--border);
  }
  .menu {
    position: absolute; bottom: calc(100% + 6px); left: 0; right: 0; z-index: 20; padding: 6px 8px 10px;
    background: var(--surface); border: 1px solid var(--border); border-radius: 10px;
    box-shadow: 0 8px 24px rgb(0 0 0 / 0.18); max-height: 80vh; overflow: auto;
  }
  h4 { margin: 8px 4px 4px; font-size: 11px; text-transform: uppercase; letter-spacing: 0.04em; color: var(--text-muted); }
  ul { list-style: none; margin: 0; padding: 0; }
  ul button { width: 100%; display: flex; align-items: center; gap: 8px; text-align: left; }
  .check { margin-left: auto; color: var(--accent); }
  .size { display: flex; align-items: center; gap: 6px; padding: 0 4px; }
  .size button { font-weight: 700; }
  .pct { min-width: 44px; text-align: center; font-variant-numeric: tabular-nums; }
  .reset { font-weight: 400 !important; font-size: 12px; color: var(--text-muted); }
  select, input { width: 100%; margin-top: 2px; background: var(--bg); border: 1px solid var(--border); border-radius: 8px; padding: 5px 8px; }
  input { margin-top: 6px; }
  .sample { margin: 8px 4px 0; color: var(--text-muted); }
</style>
