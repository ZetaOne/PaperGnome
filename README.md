<p align="center"><img src="assets/icon.png" width="120" alt=""></p>

<h1 align="center">PaperGnome</h1>

<p align="center"><b>Your papers and books, organised: read, highlight, handwrite, and let Claude or ChatGPT do the filing.</b><br>
A local-first library that indexes the files already on your computer, right where they are.</p>

<p align="center">
  <a href="https://github.com/ZetaOne/PaperGnome/releases/latest"><img alt="Download" src="https://img.shields.io/github/v/release/ZetaOne/PaperGnome?label=download&color=3584e4"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/Linux%20·%20Windows%20·%20macOS%20·%20Android-555">
  <img alt="Built with Tauri" src="https://img.shields.io/badge/Tauri%202-Rust%20%2B%20Svelte-24c8db">
  <a href="LICENSE"><img alt="MIT licence" src="https://img.shields.io/badge/licence-MIT-2ea043"></a>
</p>

<p align="center">
  <a href="#-quick-start">Quick start</a> ·
  <a href="#-organise-with-ai">Organise with AI</a> ·
  <a href="#-read-highlight-and-handwrite">Reader</a> ·
  <a href="#-focus-folders-and-obsidian">Focus & Obsidian</a> ·
  <a href="#-reference-tree">References</a> ·
  <a href="#-google-drive">Google Drive</a> ·
  <a href="#-make-it-yours">Themes</a> ·
  <a href="#install">Install</a>
</p>

<p align="center"><img src="docs/screenshot-reader.png" width="900" alt="PaperGnome's reader: a paper with yellow, blue and red highlights, a handwritten circle and arrow, and the highlights panel showing the paper is in Focus"></p>

## Why PaperGnome?

| | |
|---|---|
| 📂 **Your files stay put** | Point it at the folders you already use, including external drives. Files are recognised by their contents, so moves, renames and duplicates are followed and nothing is copied. |
| 📚 **Papers *and* books** | PDF, EPUB, MOBI/AZW3, DjVu and FB2. DOI, arXiv and ISBN are read offline, and papers and books are told apart automatically. |
| ✨ **AI does the filing** | Claude or ChatGPT proposes collections using the subscription you already have. You approve every change. |
| 🖍 **Read like you mean it** | Highlights with meanings, notes, a pressure-sensitive pen, a notebook, and figure clipping. |
| 🌳 **Follow the citations** | See a paper's references and who cites it, and download every open-access one in a click. |
| 🔒 **Local-first** | One SQLite file on your machine. No account, no cloud, no telemetry. |

---

## 🚀 Quick start

1. **Install** PaperGnome from the [latest release](https://github.com/ZetaOne/PaperGnome/releases/latest) (details under [Install](#install)).
2. **Add a folder:** click **Add folder** and pick where you keep papers (Downloads, Documents, a Zotero storage folder, a USB drive…). Add as many as you like. Nothing is moved.
3. **Search** with <kbd>/</kbd>, **double-click** a paper to read it, and drag items onto **Collections** in the sidebar.
4. Too many to sort by hand? Press **✨ Organise** (next section).

---

## ✨ Organise with AI

<p align="center"><img src="docs/organize-ai.gif" width="860" alt="Organise with AI: the user types what they work on, Claude Code reads the library with read-only access, proposes collections and personal files to hide, the user reviews the plan and applies it, and the sidebar shows the new collections"></p>

PaperGnome can't sign in to Claude.ai or ChatGPT itself, because those services don't offer their login to other apps. Instead it works **through the AI apps you are already signed into**, so there's no API key and no extra bill.

**In the app**
1. Install [Claude Code](https://claude.com/claude-code) or Codex (ChatGPT's coding tool) and sign in once in a terminal (`claude` or `codex`).
2. In PaperGnome, press **✨ Organise**, choose *Unfiled items*, *The whole library* or *One collection*, and optionally say what you work on.
3. A progress bar shows how far it is, with an estimate of the time left. The AI gets **read-only** access to your library: no shell, no file access, and it can't change anything. It reads titles, authors and the first page of unclear items, then sends back a plan.
4. Review the plan: untick any collection or paper. Hiding personal files is opt-in. Press **Apply**.

**From the Claude app, Claude Code or Codex**

Under **✨ Organise → Connect apps**, connect PaperGnome to the Claude desktop app, Claude Code or Codex. Then just ask:

> *Look at my unfiled papers in PaperGnome and file them into sensible collections for my field. Show me the plan before filing.*

PaperGnome refreshes by itself as the AI files things. Under the hood this is an [MCP](https://modelcontextprotocol.io) server built into the app (`papergnome mcp`). To set it up by hand:

<details><summary>Manual setup for Claude desktop, Claude Code and Codex</summary>

```jsonc
// Claude desktop: claude_desktop_config.json
{ "mcpServers": { "papergnome": { "command": "papergnome", "args": ["mcp"] } } }
```
```sh
# Claude Code
claude mcp add --scope user papergnome -- papergnome mcp
```
```toml
# Codex: ~/.codex/config.toml
[mcp_servers.papergnome]
command = "papergnome"
args = ["mcp"]
```
The tools are `library_overview`, `search_papers` and `get_papers` (reading), plus `file_papers`, `unfile_paper`, `create_collection`, `rename_collection`, `update_paper` and `hide_paper`. `papergnome mcp --read-only` offers only the reading tools.
</details>

**Sorting a whole computer at once** (thousands of PDFs mixed with bills and drafts)? Open this repository in Claude Code and ask *"Organise all the papers and books on this computer into PaperGnome."* A bundled skill surveys your drives read-only, separates published work from personal files, and agrees the collections with you. [How it works →](docs/organize-with-claude.md)

<details><summary>Watch the whole-computer workflow</summary>
<p align="center"><img src="docs/organize-demo.gif" width="820" alt="Claude Code surveys a computer, separates published works from personal files, proposes collections and applies them"></p>
</details>

---

## 🖍 Read, highlight and handwrite

<p align="center"><img src="docs/reader.gif" width="860" alt="The reader: text is highlighted yellow, blue and red, a question is attached to the red highlight, a red pen circles a word and draws an arrow, a sketch in the notebook is lassoed and moved, and the paper is moved to Focus"></p>

**Double-click any PDF** (or press **Read** in the detail pane).

| Do this | How |
|---|---|
| Highlight | Select text and pick a colour: 🟡 key finding · 🔵 method · 🔴 question · 🟢 to cite · 🟣 other |
| Add a note | Click a highlight and type, or use **✎ Highlight + note** |
| Sticky note | 🗒 tool (<kbd>N</kbd>), then click anywhere on the page |
| Handwrite | ✒ pen (<kbd>P</kbd>) with pressure, ▬ marker (<kbd>M</kbd>), and line, arrow, box and ellipse shapes |
| Fix it | ⌫ eraser (<kbd>E</kbd>, or your stylus's eraser button), ⬚ lasso (<kbd>L</kbd>) to move or delete, <kbd>Ctrl</kbd>+<kbd>Z</kbd> |
| Notebook | 📓 opens ruled pages beside the paper, for derivations and sketches |
| Clip a figure | ✂ (<kbd>C</kbd>), then drag a box; the image is saved to the paper's Focus folder |
| Zoom | <kbd>Ctrl</kbd>+scroll, <kbd>Ctrl</kbd> <kbd>+</kbd>/<kbd>−</kbd>, or the % button to fit the width |

**Tablets and pen displays:** with a stylus, your palm and fingers scroll and only the pen draws. Tick *finger draws* if you have no stylus. Your original PDF is never modified: highlights and ink live in the library and are written into a *copy* in the Focus folder.

---

## ◎ Focus folders and Obsidian

Press **◎ Focus this paper** in the reader (PaperGnome suggests it once a paper has 15 highlights or 3 comments). The paper gets its own folder:

```
~/Documents/PaperGnome/Focus/
└── Hopfield 1982 – Neural networks and physical systems…/
    ├── Hopfield 1982 – … .md              your note: written once, then it's yours
    ├── Hopfield 1982 – … – highlights.md  grouped by meaning, each linking back to its page
    ├── paper.pdf                          highlights + handwriting built in (any PDF reader)
    ├── ink/notebook.pdf                   your notebook pages
    ├── figures/                           clipped figures
    └── references/cited/ · citing/        one note per reference
```

**Use it with Obsidian:** in Obsidian choose *Open folder as vault* and pick `~/Documents/PaperGnome`. The notes, highlights and references then appear in Obsidian's graph. Every highlight carries a `papergnome://` link that opens the paper at that page.

---

## 🌳 Reference tree

<p align="center"><img src="docs/references.gif" width="860" alt="The reference tree: a paper's references and the papers citing it from OpenAlex, with open-access PDFs marked; one click downloads them all into the library under a References collection"></p>

Click **🌳 References & citations** on any paper:
- **References**: what the paper cites. **Cited by**: the most-cited papers that cite it.
- Counts of how many are **🔓 open access** and how many are **📗 already in your library**.
- **Download open-access** fetches every free PDF into your library under *References › that paper*, with proper titles and authors.
- For everything else, **DOI ↗** opens the publisher page; if no browser opens, the link appears ready to **copy**.

The data comes from [OpenAlex](https://openalex.org) (with Crossref as a backup): free, and no account needed. Only the paper's DOI or title is sent.

---

## ☁ Google Drive

Keep papers in Google Drive? Click **☁ Google Drive** in the sidebar, then **Sign in with Google**. Your browser opens Google's page; pick your account, press **Allow**, and you're done. Then **Add a Drive folder**: browse *My Drive* or *Shared with me*, and press **Sync** on the folders that hold your papers.

- **Your files stay in Drive.** PaperGnome reads each new PDF or e-book once (title, authors, first page) to catalogue it, then deletes its copy. The items appear under **Unfiled** with a ☁ badge, ready for **✨ Organise**.
- **Opening downloads it.** Only the 25 most recently opened Drive files are kept on your computer, so a large Drive takes almost no disk space. **Open in Drive** opens the file in your browser instead.
- PaperGnome checks for new or changed files **every time it starts**, or when you press **↻ Sync now**.
- **Read-only:** nothing in your Drive is ever changed.

<details><summary>First time: create your free Google "app ID" (about 10 minutes, once)</summary>

Google requires every app that reads Drive to be registered. Release builds can carry a shared ID (set the `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` repository secrets); otherwise PaperGnome walks you through creating your own:

1. In the [Google Cloud console](https://console.cloud.google.com/projectcreate), create a project called *PaperGnome*.
2. Enable the [Google Drive API](https://console.cloud.google.com/apis/library/drive.googleapis.com).
3. In [Google Auth Platform](https://console.cloud.google.com/auth/overview), click *Get started*, choose **External**, then under **Audience** press **Publish app** (otherwise sign-ins expire after 7 days).
4. Under **Clients**, create a **Desktop app** client and paste its ID and secret into PaperGnome.

On first sign-in Google shows "Google hasn't verified this app"; choose *Advanced → Go to PaperGnome*. That warning is normal for personal apps.
</details>

---

## 🎨 Make it yours

<p align="center"><img src="docs/themes.gif" width="860" alt="Cycling through the themes (Gnome Light, Catppuccin Mocha, Nord, Solarized, Catppuccin Latte, Gnome Dark), then larger text and a serif font"></p>

Click **Aa** at the bottom of the sidebar for seven themes (or follow the system), text size from 85% to 150% (<kbd>Ctrl</kbd> <kbd>+</kbd>/<kbd>−</kbd>/<kbd>0</kbd>), and fonts: system, extra readable, serif, dyslexia-friendly, monospace, or any font installed on your computer.

---

## More features

- **Collections**, nested as deep as you like, with drag and drop and an **Unfiled** view.
- **Hidden files** keep bills, forms and drafts in a linked folder out of the library, even after a rename. Restore them from **Hidden files**.
- **Ratings**, unread/reading/read status, sorting, and per-folder views.
- **Command line:** `papergnome export` (the library as JSON), `papergnome organize plan.json` (apply a plan), and `papergnome mcp` (the AI connector).
- **Android:** the same app on phones and tablets. Phones can't link folders, so you import files into PaperGnome's own library.

### Keyboard

| Library | | Reader | |
|---|---|---|---|
| <kbd>/</kbd> or <kbd>Ctrl</kbd>+<kbd>F</kbd> | search | <kbd>H</kbd> <kbd>N</kbd> <kbd>P</kbd> <kbd>M</kbd> <kbd>E</kbd> <kbd>L</kbd> <kbd>C</kbd> | highlighter, note, pen, marker, eraser, lasso, clip |
| <kbd>↑</kbd> <kbd>↓</kbd> / <kbd>J</kbd> <kbd>K</kbd> | move | <kbd>1</kbd>–<kbd>6</kbd> | colour |
| <kbd>Enter</kbd> | open | <kbd>Ctrl</kbd>+<kbd>Z</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Z</kbd> | undo / redo |
| <kbd>Ctrl</kbd> <kbd>+</kbd>/<kbd>−</kbd>/<kbd>0</kbd> | text size | <kbd>PgUp</kbd> <kbd>PgDn</kbd>, <kbd>Esc</kbd> | pages, back to library |

## Privacy

- Your library is one SQLite file in your app data folder. PaperGnome has no account, no server and no telemetry.
- **Network use is opt-in, per action:** the reference tree asks OpenAlex and Crossref about one paper, and "Download open-access" fetches public PDFs.
- **Google Drive:** read-only access to the folders you choose. The sign-in is kept in `google-drive.json` in the app data folder, readable only by you. **Sign out** removes it.
- **AI:** only the AI tool *you* run sees what it reads through PaperGnome's tools: titles, authors and the first page of items it looks at. That data goes to your own Claude or ChatGPT account.

## Install

Grab the file for your system from the [latest release](https://github.com/ZetaOne/PaperGnome/releases/latest):

| Platform | File |
|---|---|
| Windows | `PaperGnome_*_x64-setup.exe` or `.msi` |
| macOS (Apple silicon / Intel) | `PaperGnome_*_aarch64.dmg` / `PaperGnome_*_x64.dmg` |
| Linux | `.AppImage` (any distro), `.deb`, `.rpm` |
| Android | `PaperGnome_*_android.apk` |

The builds are not signed by Apple or Microsoft yet, so your system may warn the first time; the release notes explain how to get past each warning. iOS needs an Apple Developer account to distribute, so for now you build it yourself on a Mac with `pnpm tauri ios build`.

<details><summary><b>Build from source</b></summary>

Requirements: [Rust](https://rustup.rs) (stable), Node 20+, [pnpm](https://pnpm.io), and the [Tauri system dependencies](https://v2.tauri.app/start/prerequisites/) for your OS.

```sh
pnpm install
pnpm tauri dev        # run the desktop app
pnpm test             # Rust tests
pnpm check            # Svelte/TypeScript checks
pnpm tauri build      # installers for this machine
pnpm tauri android init && pnpm tauri android dev   # Android (needs Android SDK + NDK)
```

Pushing a tag `vX.Y.Z` makes GitHub Actions build every platform and publish a release.

**Developing on an exFAT/FAT drive:** `pnpm-workspace.yaml` already avoids symlinks. Use `pnpm app` instead of `pnpm tauri dev`; it keeps the Rust build folder on your internal disk.
</details>

<details><summary><b>How it works</b></summary>

```
src/                  SvelteKit UI (themes in app.css, Tauri calls in lib/api.ts)
  lib/components/     Reader, InkCanvas, Notebook, References, OrganizeAI, …
src-tauri/src/
  lib.rs              Tauri commands and startup
  db.rs               SQLite schema (+ FTS5 search) and migrations
  indexer.rs          content-hash indexing: moves, renames, duplicates, missing files
  extract.rs          offline metadata for PDF / EPUB / MOBI / FB2 / DjVu; paper vs book
  library.rs          queries, edits, imports
  annotations.rs      highlights and notes
  ink.rs              handwriting storage, PDF Ink annotations, notebook PDF
  focus.rs            Focus folders, Obsidian notes, annotated PDF copies
  refs.rs             reference tree (OpenAlex / Crossref) and open-access downloads
  mcp.rs              `papergnome mcp`: the library as an MCP server
  ai.rs               "Organise with AI": connections and the read-only plan runs
  gdrive.rs           "Sign in with Google" (PKCE, loopback) and one-way Drive folder sync
  watcher.rs          folder watching (desktop)
```

Your library lives in the app data folder: `~/.local/share/app.papergnome` on Linux, `~/Library/Application Support/app.papergnome` on macOS, and `%APPDATA%\app.papergnome` on Windows.
</details>

## Roadmap

- [x] Linked folders, papers and books, many formats, search, ratings, themes, Android
- [x] Collections, hidden files, plans, and the Claude Code skill
- [x] Reader with highlights, handwriting, notebook, figure clipping, Focus folders, Obsidian notes
- [x] Reference tree with open-access downloads
- [x] Organise with AI (Claude Code / Codex) and the MCP connector
- [x] Google Drive: sign in and auto-sync chosen folders
- [ ] Online metadata for any item (Crossref, OpenAlex, arXiv, Open Library)
- [ ] Open-access download for any DOI or arXiv link
- [ ] Ask the AI about a paper; related papers from your library
- [ ] <kbd>Ctrl</kbd>+<kbd>K</kbd> command palette, BibTeX/RIS export
- [ ] Signed builds and iOS

## License

[MIT](LICENSE). The demo GIFs use made-up sample files, not anyone's real library.
