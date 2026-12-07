<script lang="ts">
  import { onMount } from "svelte";
  import * as api from "$lib/api";
  import type { AiJob, AiPlan, AiStatus, Collection, Stats } from "$lib/api";

  let {
    collections,
    labels,
    counts,
    onclose,
    onnotify,
    onapplied,
  }: {
    collections: Collection[];
    labels: Map<number, string>;
    counts: Stats | null;
    onclose: () => void;
    onnotify: (msg: string) => void;
    onapplied: () => void;
  } = $props();

  let tab = $state<"organise" | "connect">("organise");
  let status = $state<AiStatus | null>(null);
  let job = $state<AiJob | null>(null);
  let engine = $state<"claude" | "codex">("claude");
  let scope = $state<"unfiled" | "all" | "collection">("unfiled");
  let scopeCollection = $state("");
  let instructions = $state("");
  let busy = $state<string | null>(null);
  let error = $state<string | null>(null);

  // Review state: what the user keeps from the plan.
  let keepCol = $state<Record<string, boolean>>({});
  let dropPaper = $state<Record<string, boolean>>({}); // `${path}#${id}` -> unticked
  let keepHide = $state<Record<number, boolean>>({});
  let keepUpd = $state<Record<number, boolean>>({});
  let open = $state<Record<string, boolean>>({});
  let reviewedFor: string | null = null; // the plan the review ticks belong to

  const colPaths = $derived([...labels.values()].map((l) => l.replaceAll(" › ", "/")).sort());

  onMount(() => {
    api.aiStatus().then((s) => {
      status = s;
      if (s.engines.length && !s.engines.includes(engine)) engine = s.engines[0];
      if (!s.engines.length) tab = "connect";
    }).catch((e) => (error = api.errMsg(e)));
    const timer = setInterval(poll, 900);
    poll();
    return () => clearInterval(timer);
  });

  async function poll() {
    try {
      job = await api.aiOrganizeStatus();
      const p = job.preview;
      const key = p ? JSON.stringify(p.plan) : null;
      if (p && reviewedFor !== key) {
        reviewedFor = key;
        keepCol = Object.fromEntries(p.collections.map((c) => [c.path, true]));
        keepHide = Object.fromEntries(p.hide.map(([x]) => [x.id, false])); // hiding is opt-in
        keepUpd = Object.fromEntries(p.updates.map(([x]) => [x.id, true]));
        dropPaper = {};
      }
    } catch {}
  }

  async function start() {
    error = null;
    if (scope === "collection" && !scopeCollection) { error = "Pick a collection."; return; }
    try {
      await api.aiOrganizeStart({ engine, scope, collection: scope === "collection" ? scopeCollection : null, instructions });
      poll();
    } catch (e) { error = api.errMsg(e); }
  }

  function finalPlan(): AiPlan | null {
    const p = job?.preview;
    if (!p) return null;
    return {
      summary: p.plan.summary,
      collections: p.collections.filter((c) => keepCol[c.path])
        .map((c) => ({ path: c.path, paper_ids: c.papers.filter((x) => !dropPaper[`${c.path}#${x.id}`]).map((x) => x.id) }))
        .filter((c) => c.paper_ids.length),
      hide: p.hide.filter(([x]) => keepHide[x.id]).map(([x, reason]) => ({ id: x.id, reason })),
      updates: p.updates.filter(([x]) => keepUpd[x.id]).map(([, u]) => u),
    };
  }
  const chosen = $derived.by(() => {
    void keepCol; void dropPaper; void keepHide; void keepUpd;
    const f = finalPlan();
    return f ? { files: f.collections.reduce((n, c) => n + c.paper_ids.length, 0), cols: f.collections.length, hide: f.hide.length, upd: f.updates.length } : null;
  });

  async function applyPlan() {
    const plan = finalPlan();
    if (!plan) return;
    busy = "apply";
    try {
      const r = await api.aiApplyPlan(plan);
      onnotify(`Filed ${r.filed} item${r.filed === 1 ? "" : "s"}${r.collections_created ? `, ${r.collections_created} new collections` : ""}${r.hidden ? `, ${r.hidden} hidden` : ""}${r.updated ? `, ${r.updated} titles fixed` : ""}`);
      await api.aiOrganizeClear();
      onapplied();
      onclose();
    } catch (e) { error = api.errMsg(e); }
    busy = null;
  }

  async function discard() {
    await api.aiOrganizeClear();
    reviewedFor = null;
    poll();
  }

  async function connect(id: string, on: boolean) {
    busy = id; error = null;
    try {
      status = await api.aiConnect(id, on);
      if (on) onnotify(id === "claude_desktop" ? "Connected. Restart the Claude app to see PaperGnome." : "Connected.");
    } catch (e) { error = api.errMsg(e); }
    busy = null;
  }

  const example = "Look at my unfiled papers in PaperGnome and file them into sensible collections for my field. Show me the plan before filing.";
  let copied = $state(false);
  function copyExample() {
    navigator.clipboard?.writeText(example).then(() => { copied = true; setTimeout(() => (copied = false), 1500); });
  }
  const fmtEta = (s: number) => (s < 45 ? "less than a minute left" : s < 90 ? "about 1 minute left" : `about ${Math.round(s / 60)} minutes left`);
  const fmtTime = (s: number) => (s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${s % 60}s`);
  const engineName = (e: string) => (e === "codex" ? "Codex (ChatGPT)" : "Claude Code");
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && !job?.running && onclose()} />

<div class="scrim" role="presentation" onclick={() => !job?.running && onclose()}></div>
<div class="dlg" role="dialog" aria-label="Organise with AI">
  <header>
    <h2>✨ Organise with AI</h2>
    <div class="tabs" role="tablist">
      <button role="tab" class:active={tab === "organise"} aria-selected={tab === "organise"} onclick={() => (tab = "organise")}>Organise</button>
      <button role="tab" class:active={tab === "connect"} aria-selected={tab === "connect"} onclick={() => (tab = "connect")}>Connect apps</button>
    </div>
    <button class="ghost close" aria-label="Close" onclick={onclose}>✕</button>
  </header>

  {#if error}<p class="error">{error}</p>{/if}

  {#if tab === "organise"}
    <div class="body">
      {#if job?.preview}
        {@const p = job.preview}
        <section class="review">
          <p class="summary">{p.plan.summary || "Here is the proposed organisation."}</p>
          <p class="muted small">Untick anything you don't want. Nothing changes until you press Apply. Files are never moved.</p>

          <h3>Collections ({p.collections.length})</h3>
          <ul class="cols">
            {#each p.collections as c (c.path)}
              <li>
                <div class="crow">
                  <input type="checkbox" bind:checked={keepCol[c.path]} aria-label="Use {c.path}" />
                  <button class="ghost twisty" onclick={() => (open[c.path] = !open[c.path])}>{open[c.path] ? "▾" : "▸"}</button>
                  <span class="path">{c.path.split("/").join(" › ")}</span>
                  {#if !c.exists}<span class="new">new</span>{/if}
                  <span class="n muted">{c.papers.filter((x) => !dropPaper[`${c.path}#${x.id}`]).length}</span>
                </div>
                {#if open[c.path]}
                  <ul class="papers">
                    {#each c.papers as x (x.id)}
                      <li><label><input type="checkbox" checked={!dropPaper[`${c.path}#${x.id}`]} disabled={!keepCol[c.path]}
                        onchange={(e) => (dropPaper[`${c.path}#${x.id}`] = !(e.currentTarget as HTMLInputElement).checked)} />
                        {x.title}{x.year ? ` (${x.year})` : ""}</label></li>
                    {/each}
                  </ul>
                {/if}
              </li>
            {/each}
          </ul>

          {#if p.updates.length}
            <h3>Fix titles ({p.updates.length})</h3>
            <ul class="plain">
              {#each p.updates as [x, u] (x.id)}
                <li><label><input type="checkbox" bind:checked={keepUpd[x.id]} />
                  <span class="muted strike">{x.title}</span> → {u.title ?? x.title}{u.year ? ` (${u.year})` : ""}</label></li>
              {/each}
            </ul>
          {/if}

          {#if p.hide.length}
            <h3>Suggested to hide ({p.hide.length})</h3>
            <p class="muted small">Personal documents. Tick to hide them; they stay on disk and can be restored from Hidden files.</p>
            <ul class="plain">
              {#each p.hide as [x, reason] (x.id)}
                <li><label><input type="checkbox" bind:checked={keepHide[x.id]} /> {x.title} <span class="muted">· {reason}</span></label></li>
              {/each}
            </ul>
          {/if}
          {#if p.unknown_ids.length}<p class="muted small">Ignored {p.unknown_ids.length} item id(s) the AI made up.</p>{/if}
        </section>
        <footer>
          <button class="ghost" onclick={discard}>Discard</button>
          <span class="grow"></span>
          <span class="muted small">{chosen?.files} items into {chosen?.cols} collections{chosen?.hide ? ` · hide ${chosen.hide}` : ""}{chosen?.upd ? ` · ${chosen.upd} titles` : ""}</span>
          <button class="primary" disabled={busy === "apply" || !chosen?.files && !chosen?.hide && !chosen?.upd} onclick={applyPlan}>Apply</button>
        </footer>
      {:else if job?.running || (job?.log.length && !job?.error)}
        <section class="running">
          <div class="spin-row"><span class="spinner"></span><b>{engineName(job.engine)} is organising {job.total} item{job.total === 1 ? "" : "s"}…</b></div>
          <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(job.progress * 100)}>
            <span style:width="{Math.max(3, job.progress * 100)}%"></span>
          </div>
          <div class="eta">
            <span>{job.phase || "Starting"}</span>
            <span class="muted">{Math.round(job.progress * 100)}% · {fmtTime(job.seconds)} so far{job.eta_seconds != null ? ` · ${fmtEta(job.eta_seconds)}` : ""}</span>
          </div>
          <ol class="log">{#each job.log.slice(-12) as l}<li>{l}</li>{/each}</ol>
          <p class="muted small">It can only read: it has no access to your files or shell, and changes nothing. A large library can take a few minutes.</p>
        </section>
        <footer><span class="grow"></span><button onclick={() => api.aiOrganizeCancel().then(poll)}>Cancel</button></footer>
      {:else}
        <section class="form">
          {#if job?.error}<p class="error">{job.error}</p>{/if}
          {#if !status}
            <p class="muted">Checking which AI tools are installed…</p>
          {:else if !status.engines.length}
            <div class="empty">
              <p><b>No AI command-line tool found.</b> “Organise” uses <b>Claude Code</b> or <b>Codex</b> with the account you already pay for.</p>
              <ul class="muted small">
                <li>Claude Code: install from claude.com/claude-code, then run <code>claude</code> once in a terminal to sign in.</li>
                <li>Codex (ChatGPT): install it, then run <code>codex</code> once to sign in with ChatGPT.</li>
              </ul>
              <p class="muted small">Or use <b>Connect apps</b> to work with your library from the Claude desktop app.</p>
            </div>
          {:else}
            <label class="field"><span>Use</span>
              <select bind:value={engine}>
                {#each status.engines as e}<option value={e}>{engineName(e)} (your account)</option>{/each}
              </select>
            </label>
            <fieldset>
              <legend>What to organise</legend>
              <label><input type="radio" bind:group={scope} value="unfiled" /> Unfiled items <span class="muted">({counts?.unfiled ?? 0})</span></label>
              <label><input type="radio" bind:group={scope} value="all" /> The whole library <span class="muted">({counts?.items ?? 0}, may reshuffle collections)</span></label>
              <label><input type="radio" bind:group={scope} value="collection" /> One collection
                <select bind:value={scopeCollection} disabled={scope !== "collection"}>
                  <option value="">Choose…</option>
                  {#each colPaths as p}<option value={p}>{p.split("/").join(" › ")}</option>{/each}
                </select></label>
            </fieldset>
            <label class="field col"><span>Your wishes <span class="muted">(optional)</span></span>
              <textarea rows="3" bind:value={instructions}
                placeholder="e.g. I work on olfaction and dynamical systems. Group by topic, 2 levels deep, and keep textbooks separate."></textarea>
            </label>
            <p class="muted small">The AI reads titles, authors and the first page of unclear items, then proposes collections. You review everything before it is applied.</p>
          {/if}
        </section>
        <footer>
          <span class="grow"></span>
          <button class="primary" disabled={!status?.engines.length} onclick={start}>Ask for a plan</button>
        </footer>
      {/if}
    </div>
  {:else}
    <div class="body">
      <section class="connect">
        <p>Let AI apps you're already signed into read and organise PaperGnome. They talk to it through MCP, on this computer only. No API key or extra cost.</p>
        {#each status?.targets ?? [] as t (t.id)}
          <div class="card">
            <div class="ct">
              <b>{t.name}</b>
              {#if t.connected}<span class="ok">✓ connected</span>{:else if !t.available}<span class="muted small">not installed</span>{/if}
            </div>
            <p class="muted small">
              {#if t.id === "claude_desktop"}Adds PaperGnome to the Claude app's connectors. Restart the app afterwards.
              {:else if t.id === "claude_code"}Adds PaperGnome for every Claude Code session (user scope).
              {:else}Adds PaperGnome to Codex, which signs in with your ChatGPT account.{/if}
            </p>
            {#if t.connected}
              <button disabled={busy === t.id} onclick={() => connect(t.id, false)}>Disconnect</button>
            {:else}
              <button class="primary" disabled={!t.available || busy === t.id} onclick={() => connect(t.id, true)}>Connect</button>
            {/if}
          </div>
        {/each}
        <div class="try">
          <span class="muted small">Then ask, for example:</span>
          <blockquote>{example}</blockquote>
          <button class="ghost small" onclick={copyExample}>{copied ? "Copied ✓" : "Copy"}</button>
        </div>
        <p class="muted small">The ChatGPT app itself only connects to online services, so for ChatGPT use Codex. Your library stays on this computer either way; the AI sees what it reads through these tools.</p>
      </section>
    </div>
  {/if}
</div>

<style>
  .scrim { position: fixed; inset: 0; z-index: 55; background: rgb(0 0 0 / 0.35); }
  .dlg {
    position: fixed; z-index: 56; left: 50%; top: 6vh; transform: translateX(-50%);
    width: min(720px, 94vw); max-height: 88vh; display: flex; flex-direction: column;
    background: var(--bg); border: 1px solid var(--border); border-radius: 14px; box-shadow: 0 20px 60px rgb(0 0 0 / 0.35);
  }
  header { display: flex; align-items: center; gap: 12px; padding: 12px 16px; border-bottom: 1px solid var(--border); }
  h2 { margin: 0; font-size: 16px; }
  .tabs { display: flex; gap: 4px; margin-left: 8px; }
  .tabs button.active { background: var(--selection); border-color: var(--accent); }
  .close { margin-left: auto; }
  .body { display: flex; flex-direction: column; min-height: 0; flex: 1; }
  section { padding: 14px 16px; overflow: auto; }
  footer { display: flex; align-items: center; gap: 10px; padding: 10px 16px; border-top: 1px solid var(--border); background: var(--sidebar); border-radius: 0 0 14px 14px; }
  .grow { flex: 1; }
  .small { font-size: 12px; }
  .error { color: var(--danger); margin: 10px 16px 0; }
  .field { display: flex; gap: 10px; align-items: center; margin-bottom: 12px; }
  .field.col { flex-direction: column; align-items: stretch; }
  .field textarea { font: inherit; background: var(--surface); color: var(--text); border: 1px solid var(--border); border-radius: 8px; padding: 8px; resize: vertical; }
  select { background: var(--surface); border: 1px solid var(--border); border-radius: 8px; padding: 4px 8px; max-width: 320px; }
  fieldset { border: 1px solid var(--border); border-radius: 10px; padding: 8px 12px 10px; margin: 0 0 12px; display: flex; flex-direction: column; gap: 6px; }
  legend { font-size: 12px; color: var(--text-muted); padding: 0 4px; }
  .empty ul { padding-left: 18px; }
  code { font-family: ui-monospace, monospace; font-size: 12px; background: var(--surface-2); padding: 1px 5px; border-radius: 5px; }
  .running .spin-row { display: flex; gap: 10px; align-items: center; }
  .spinner { width: 14px; height: 14px; border: 2px solid var(--accent); border-right-color: transparent; border-radius: 50%; animation: spin 0.8s linear infinite; }
  @keyframes spin { to { transform: rotate(360deg); } }
  .bar { height: 10px; border-radius: 6px; background: var(--surface-2); overflow: hidden; margin: 14px 0 6px; }
  .bar span { display: block; height: 100%; border-radius: 6px; background: linear-gradient(90deg, var(--accent), color-mix(in srgb, var(--accent) 60%, white)); transition: width 0.8s ease; }
  .eta { display: flex; justify-content: space-between; gap: 10px; font-size: 13px; flex-wrap: wrap; }
  .log { margin: 12px 0; padding-left: 20px; font-size: 13px; color: var(--text-muted); }
  .log li:last-child { color: var(--text); }
  .summary { margin: 0 0 4px; }
  h3 { font-size: 12px; text-transform: uppercase; letter-spacing: 0.04em; color: var(--text-muted); margin: 14px 0 6px; }
  .cols, .papers, .plain { list-style: none; margin: 0; padding: 0; }
  .crow { display: flex; align-items: center; gap: 6px; padding: 3px 0; }
  .twisty { padding: 0 4px; font-size: 11px; }
  .path { font-weight: 600; }
  .new { font-size: 10px; color: var(--accent); border: 1px solid currentColor; border-radius: 6px; padding: 0 5px; }
  .n { margin-left: auto; font-variant-numeric: tabular-nums; }
  .papers { margin: 2px 0 6px 52px; font-size: 13px; }
  .papers li, .plain li { padding: 2px 0; }
  .plain { font-size: 13px; }
  .strike { text-decoration: line-through; }
  .connect p { margin-top: 0; }
  .card { border: 1px solid var(--border); border-radius: 10px; padding: 10px 12px; margin: 10px 0; background: var(--surface); }
  .card p { margin: 4px 0 8px; }
  .ct { display: flex; gap: 10px; align-items: center; }
  .ok { color: var(--accent); font-size: 12px; font-weight: 600; }
  .try { display: flex; flex-direction: column; gap: 4px; margin: 14px 0 8px; }
  .try .ghost { align-self: flex-start; }
  blockquote { margin: 0; padding: 8px 12px; border-left: 3px solid var(--accent); background: var(--surface-2); border-radius: 6px; font-size: 13px; }
  @media (max-width: 760px) { .dlg { inset: 0; top: 0; transform: none; width: auto; max-height: none; border-radius: 0; } }
</style>
