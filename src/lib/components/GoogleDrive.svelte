<script lang="ts">
  import { onMount } from "svelte";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import * as api from "$lib/api";
  import type { DriveStatus } from "$lib/api";

  let { onclose, onnotify, onchange }: { onclose: () => void; onnotify: (m: string) => void; onchange: () => void } = $props();

  let st = $state<DriveStatus | null>(null);
  let error = $state<string | null>(null);
  let signingIn = $state(false);
  let setup = $state(false);
  let clientId = $state("");
  let clientSecret = $state("");

  // folder browser
  let browsing = $state(false);
  let path = $state<{ id: string; name: string }[]>([]);
  let root = $state<"root" | "shared">("root");
  let list = $state<{ id: string; name: string }[] | null>(null);
  let loadingList = $state(false);

  let wasRunning = false;

  onMount(() => {
    refresh();
    const t = setInterval(refresh, 1500);
    return () => clearInterval(t);
  });

  async function refresh() {
    try {
      st = await api.driveStatus();
      if (wasRunning && !st.sync.running) {
        onchange();
        if (!st.sync.error) onnotify(st.sync.downloaded ? `Google Drive: ${st.sync.downloaded} new file${st.sync.downloaded === 1 ? "" : "s"}` : "Google Drive is up to date");
      }
      wasRunning = st.sync.running;
    } catch (e) { error = api.errMsg(e); }
  }

  async function saveClient() {
    error = null;
    try {
      await api.driveSetClient(clientId, clientSecret);
      setup = false;
      await refresh();
    } catch (e) { error = api.errMsg(e); }
  }

  async function signIn() {
    error = null; signingIn = true;
    try {
      const email = await api.driveSignIn();
      onnotify(`Signed in as ${email}`);
      await refresh();
    } catch (e) { error = api.errMsg(e); }
    signingIn = false;
  }

  async function signOut() {
    await api.driveSignOut();
    browsing = false;
    refresh();
  }

  const current = $derived(path.length ? path[path.length - 1] : { id: root, name: root === "root" ? "My Drive" : "Shared with me" });

  async function load() {
    loadingList = true; list = null; error = null;
    try { list = await api.driveFolders(current.id); }
    catch (e) { error = api.errMsg(e); }
    loadingList = false;
  }
  function openBrowser() { browsing = true; path = []; root = "root"; load(); }
  function enter(f: { id: string; name: string }) { path = [...path, f]; load(); }
  function goTo(i: number) { path = path.slice(0, i); load(); }
  function switchRoot(r: "root" | "shared") { root = r; path = []; load(); }

  async function syncThis(f: { id: string; name: string }) {
    try {
      await api.driveAddFolder(f.id, f.name);
      onnotify(`Syncing “${f.name}”…`);
      browsing = false;
      refresh();
    } catch (e) { error = api.errMsg(e); }
  }

  async function remove(id: string, name: string) {
    if (!window.confirm(`Stop syncing “${name}”?\n\nFiles already downloaded stay in your library.`)) return;
    await api.driveRemoveFolder(id).catch((e) => (error = api.errMsg(e)));
    refresh();
  }

  const synced = $derived(new Set(st?.folders.map((f) => f.id) ?? []));
  const link = (u: string) => (e: MouseEvent) => { e.preventDefault(); openUrl(u).catch(() => {}); };
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && onclose()} />

<div class="scrim" role="presentation" onclick={onclose}></div>
<div class="dlg" role="dialog" aria-label="Google Drive">
  <header>
    <svg class="logo" viewBox="0 0 87.3 78" aria-hidden="true"><path d="m6.6 66.85 3.85 6.65c.8 1.4 1.95 2.5 3.3 3.3l13.75-23.8h-27.5c0 1.55.4 3.1 1.2 4.5z" fill="#0066da"/><path d="m43.65 25-13.75-23.8c-1.35.8-2.5 1.9-3.3 3.3l-25.4 44a9.06 9.06 0 0 0 -1.2 4.5h27.5z" fill="#00ac47"/><path d="m73.55 76.8c1.35-.8 2.5-1.9 3.3-3.3l1.6-2.75 7.65-13.25c.8-1.4 1.2-2.95 1.2-4.5h-27.502l5.852 11.5z" fill="#ea4335"/><path d="m43.65 25 13.75-23.8c-1.35-.8-2.9-1.2-4.5-1.2h-18.5c-1.6 0-3.15.45-4.5 1.2z" fill="#00832d"/><path d="m59.8 53h-32.3l-13.75 23.8c1.35.8 2.9 1.2 4.5 1.2h50.8c1.6 0 3.15-.45 4.5-1.2z" fill="#2684fc"/><path d="m73.4 26.5-12.7-22c-.8-1.4-1.95-2.5-3.3-3.3l-13.75 23.8 16.15 28h27.45c0-1.55-.4-3.1-1.2-4.5z" fill="#ffba00"/></svg>
    <h2>Google Drive</h2>
    <button class="ghost close" aria-label="Close" onclick={onclose}>✕</button>
  </header>

  <div class="body">
    {#if error}<p class="error">{error}</p>{/if}

    {#if !st}
      <p class="muted">Loading…</p>
    {:else if !st.configured || setup}
      <section>
        <h3>One-time setup</h3>
        <p>Google requires every app that reads Drive to have its own free “app ID”. You create it once, about 10 minutes; after that, signing in is one click.</p>
        <ol class="steps">
          <li>Open the <a href="https://console.cloud.google.com/projectcreate" onclick={link("https://console.cloud.google.com/projectcreate")}>Google Cloud console</a> and create a project called <b>PaperGnome</b>.</li>
          <li>Enable the <a href="https://console.cloud.google.com/apis/library/drive.googleapis.com" onclick={link("https://console.cloud.google.com/apis/library/drive.googleapis.com")}>Google Drive API</a> for it.</li>
          <li>Open <a href="https://console.cloud.google.com/auth/overview" onclick={link("https://console.cloud.google.com/auth/overview")}>Google Auth Platform</a>, click <i>Get started</i>, name the app <b>PaperGnome</b>, choose <b>External</b>, and add your email.</li>
          <li>Under <b>Audience</b>, press <b>Publish app</b>, so sign-ins don't expire every 7 days. (You'll see an “unverified app” notice when signing in; that's normal for personal apps.)</li>
          <li>Under <b>Clients</b>: <i>Create client</i>, type <b>Desktop app</b>, then copy the <b>Client ID</b> and <b>Client secret</b> here.</li>
        </ol>
        <label class="field"><span>Client ID</span><input bind:value={clientId} placeholder="1234-abc….apps.googleusercontent.com" /></label>
        <label class="field"><span>Client secret</span><input bind:value={clientSecret} placeholder="GOCSPX-…" /></label>
        <p class="muted small">For a desktop app this “secret” isn't really secret; Google says so itself. It stays on this computer.</p>
        <div class="row">
          {#if st.configured}<button class="ghost" onclick={() => (setup = false)}>Cancel</button>{/if}
          <span class="grow"></span>
          <button class="primary" disabled={!clientId.trim()} onclick={saveClient}>Save</button>
        </div>
      </section>
    {:else if !st.signed_in}
      <section class="signin">
        <p>Sign in to sync folders from your Google Drive into PaperGnome. Access is <b>read-only</b>: nothing in your Drive is changed.</p>
        <button class="google" disabled={signingIn} onclick={signIn}>
          <svg viewBox="0 0 48 48" width="20" height="20" aria-hidden="true"><path fill="#EA4335" d="M24 9.5c3.5 0 6.6 1.2 9.1 3.6l6.8-6.8C35.8 2.4 30.3 0 24 0 14.6 0 6.6 5.4 2.6 13.2l7.9 6.2C12.4 13.7 17.7 9.5 24 9.5z"/><path fill="#4285F4" d="M46.1 24.6c0-1.6-.1-3.1-.4-4.6H24v9h12.4c-.5 2.9-2.2 5.3-4.6 7l7.4 5.7c4.3-4 6.9-9.9 6.9-17.1z"/><path fill="#FBBC05" d="M10.5 28.6c-.5-1.4-.8-3-.8-4.6s.3-3.2.8-4.6l-7.9-6.2C1 16.4 0 20.1 0 24s1 7.6 2.6 10.8l7.9-6.2z"/><path fill="#34A853" d="M24 48c6.5 0 11.9-2.1 15.9-5.8l-7.4-5.7c-2.1 1.4-4.8 2.3-8.5 2.3-6.3 0-11.6-4.2-13.5-9.9l-7.9 6.2C6.6 42.6 14.6 48 24 48z"/></svg>
          {signingIn ? "Finish in your browser…" : "Sign in with Google"}
        </button>
        {#if signingIn}<p class="muted small">Pick your account and press <b>Allow</b> in the browser tab that just opened. If you see “Google hasn't verified this app”, choose <i>Advanced → Go to PaperGnome</i>.</p>{/if}
        {#if !st.built_in_client}<button class="ghost small" onclick={() => { setup = true; clientId = st?.client_id ?? ""; }}>Change app ID</button>{/if}
      </section>
    {:else}
      <section>
        <div class="acct">
          <div class="avatar">{(st.name || st.email || "?").slice(0, 1).toUpperCase()}</div>
          <div class="who"><b>{st.name || "Google account"}</b><span class="muted small">{st.email}</span></div>
          <button class="ghost small" onclick={signOut}>Sign out</button>
        </div>

        {#if browsing}
          <div class="browser">
            <div class="roots">
              <button class:active={root === "root"} onclick={() => switchRoot("root")}>My Drive</button>
              <button class:active={root === "shared"} onclick={() => switchRoot("shared")}>Shared with me</button>
              <span class="grow"></span>
              <button class="ghost small" onclick={() => (browsing = false)}>Done</button>
            </div>
            <nav class="crumbs">
              <button class="ghost" onclick={() => goTo(0)}>{root === "root" ? "My Drive" : "Shared with me"}</button>
              {#each path as p, i}<span>›</span><button class="ghost" onclick={() => goTo(i + 1)}>{p.name}</button>{/each}
            </nav>
            {#if path.length}
              <div class="here">
                <span>📁 <b>{current.name}</b></span>
                {#if synced.has(current.id)}<span class="ok">✓ syncing</span>
                {:else}<button class="primary" onclick={() => syncThis(current)}>Sync this folder</button>{/if}
              </div>
            {/if}
            <ul class="folders">
              {#if loadingList}<li class="muted">Loading…</li>
              {:else if list && !list.length}<li class="muted">No sub-folders here.</li>{/if}
              {#each list ?? [] as f (f.id)}
                <li>
                  <button class="ghost name" onclick={() => enter(f)}>📁 {f.name}</button>
                  {#if synced.has(f.id)}<span class="ok small">✓ syncing</span>
                  {:else}<button class="small" onclick={() => syncThis(f)}>Sync</button>{/if}
                </li>
              {/each}
            </ul>
          </div>
        {:else}
          <h3>Synced folders</h3>
          {#if st.folders.length}
            <ul class="synced">
              {#each st.folders as f (f.id)}
                <li>
                  <span class="fname">📁 {f.name}</span>
                  <span class="muted small">{f.files} item{f.files === 1 ? "" : "s"}{f.last_sync ? ` · ${f.last_sync.slice(5, 16)}` : " · not checked yet"}</span>
                  <button class="ghost x" title="Stop syncing (keeps downloaded files)" onclick={() => remove(f.id, f.name)}>✕</button>
                </li>
              {/each}
            </ul>
          {:else}
            <p class="muted">No folders yet. Pick the Drive folders where you keep papers and books.</p>
          {/if}
          <div class="row">
            <button class="primary" onclick={openBrowser}>＋ Add a Drive folder</button>
            <span class="grow"></span>
            {#if st.folders.length}<button disabled={st.sync.running} onclick={() => api.driveSync().then(refresh).catch((e) => (error = api.errMsg(e)))}>↻ Sync now</button>{/if}
          </div>
          {#if st.sync.running}
            <div class="progress"><span class="spinner"></span>
              <span>{st.sync.folder ? `“${st.sync.folder}”: ` : ""}{st.sync.downloaded} catalogued · {st.sync.checked} checked</span>
            </div>
            {#if st.sync.current}<p class="muted small cur">{st.sync.current}</p>{/if}
          {:else if st.sync.error}
            <p class="error">{st.sync.error}</p>
          {/if}
          <p class="muted small">Your files <b>stay in Google Drive</b>. PaperGnome reads each new PDF or e-book once (title, authors, first page) to catalogue it, then deletes its copy. New items appear under <b>Unfiled</b>, ready for <b>✨ Organise</b>. Opening one downloads it; only the {st.cache_keep} most recently opened stay on this computer{st.cache_files ? ` (now ${st.cache_files}, ${(st.cache_bytes / 1e6).toFixed(0)} MB)` : ""}. New files are picked up at every start. Nothing in your Drive is ever changed.</p>
        {/if}
      </section>
    {/if}
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; z-index: 55; background: rgb(0 0 0 / 0.35); }
  .dlg { position: fixed; z-index: 56; left: 50%; top: 7vh; transform: translateX(-50%); width: min(600px, 94vw); max-height: 86vh;
         display: flex; flex-direction: column; background: var(--bg); border: 1px solid var(--border); border-radius: 14px; box-shadow: 0 20px 60px rgb(0 0 0 / 0.35); }
  header { display: flex; align-items: center; gap: 10px; padding: 12px 16px; border-bottom: 1px solid var(--border); }
  .logo { width: 22px; height: 22px; }
  h2 { margin: 0; font-size: 16px; }
  .close { margin-left: auto; }
  .body { overflow: auto; padding: 14px 16px 16px; }
  h3 { font-size: 12px; text-transform: uppercase; letter-spacing: 0.04em; color: var(--text-muted); margin: 14px 0 6px; }
  .small { font-size: 12px; }
  .error { color: var(--danger); margin: 0 0 8px; }
  .steps { padding-left: 20px; display: flex; flex-direction: column; gap: 6px; font-size: 13.5px; }
  a { color: var(--accent); }
  .field { display: flex; flex-direction: column; gap: 3px; margin: 8px 0; font-size: 13px; }
  .field input { font: inherit; padding: 6px 8px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); color: var(--text); }
  .row { display: flex; gap: 8px; align-items: center; margin-top: 10px; }
  .grow { flex: 1; }
  .signin { display: flex; flex-direction: column; align-items: flex-start; gap: 12px; }
  .google { display: inline-flex; align-items: center; gap: 10px; padding: 9px 16px; font-weight: 600; border-radius: 999px; background: #fff; color: #1f1f1f; border: 1px solid #dadce0; }
  .google:hover { background: #f8faff; }
  .acct { display: flex; align-items: center; gap: 10px; padding: 8px 10px; border: 1px solid var(--border); border-radius: 12px; background: var(--surface); }
  .avatar { width: 34px; height: 34px; border-radius: 50%; display: grid; place-items: center; background: #4285f4; color: white; font-weight: 700; }
  .who { display: flex; flex-direction: column; flex: 1; min-width: 0; }
  .synced, .folders { list-style: none; margin: 0; padding: 0; }
  .synced li { display: flex; align-items: center; gap: 10px; padding: 7px 4px; border-bottom: 1px solid var(--border); }
  .fname { font-weight: 600; flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .x { padding: 0 6px; font-size: 12px; }
  .progress { display: flex; align-items: center; gap: 8px; margin-top: 12px; font-size: 13px; color: var(--accent); }
  .cur { margin: 4px 0 0 20px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .spinner { width: 12px; height: 12px; border: 2px solid currentColor; border-right-color: transparent; border-radius: 50%; animation: spin 0.8s linear infinite; }
  @keyframes spin { to { transform: rotate(360deg); } }
  .browser { margin-top: 12px; border: 1px solid var(--border); border-radius: 12px; overflow: hidden; }
  .roots { display: flex; gap: 4px; padding: 8px; background: var(--sidebar); border-bottom: 1px solid var(--border); }
  .roots .active { background: var(--selection); border-color: var(--accent); }
  .crumbs { display: flex; flex-wrap: wrap; align-items: center; gap: 2px; padding: 6px 8px; font-size: 13px; }
  .crumbs button { padding: 2px 6px; }
  .here { display: flex; align-items: center; justify-content: space-between; gap: 10px; padding: 8px 12px; background: var(--surface-2); }
  .folders { max-height: 42vh; overflow: auto; }
  .folders li { display: flex; align-items: center; gap: 8px; padding: 2px 8px; border-top: 1px solid var(--border); }
  .folders li.muted { padding: 10px 12px; }
  .name { flex: 1; text-align: left; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .ok { color: var(--accent); font-weight: 600; }
  @media (max-width: 760px) { .dlg { inset: 0; top: 0; transform: none; width: auto; max-height: none; border-radius: 0; } }
</style>
