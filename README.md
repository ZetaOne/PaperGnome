<p align="center"><img src="assets/icon.png" width="112" alt=""></p>

<h1 align="center">PaperGnome</h1>

<p align="center">A local-first organiser for your <b>papers and books</b>.<br>
It indexes the files already on your computer, where they are, and keeps track of them when you move or rename them.</p>

<p align="center">
  <a href="https://github.com/ZetaOne/PaperGnome/releases/latest"><b>Download</b></a> ·
  <a href="#features">Features</a> ·
  <a href="#organise-everything-with-claude">Organise with Claude</a> ·
  <a href="#build-from-source">Build</a> ·
  <a href="#roadmap">Roadmap</a>
</p>

<p align="center"><img src="docs/organize-demo.gif" width="860" alt="Claude Code surveys a computer's papers and books, separates published works from personal files, proposes collections and applies them; PaperGnome then shows the organised library"></p>

## Features

- **Papers and books together.** PDF, EPUB, MOBI/AZW/AZW3, DjVu and FB2. Each item is detected as a paper (DOI or arXiv ID) or a book (ISBN, long PDF, or e-book format), and you can change it with one click.
- **Your files stay put.** Add folders, including ones on external drives. PaperGnome recognises files by their contents, so it:
  - follows moves and renames,
  - links duplicate copies to the same item,
  - flags missing files instead of forgetting them,
  - marks a folder "offline" when its drive is unplugged.
- **Metadata without going online:** DOI, arXiv ID and checksum-verified ISBN; title, authors, publisher and year from PDF, EPUB, MOBI and FB2 metadata.
- **Fast search** across titles, authors, DOIs, ISBNs and publishers, with partial words allowed (`graph prot`).
- **Collections:** nested collections (`Neuroscience › Olfaction › Receptors`). File items by dragging them onto the sidebar or from the detail pane. An **Unfiled** view shows what still needs a home.
- **Hidden files:** keep personal documents in a linked folder (bills, forms, drafts) out of the library. They're recognised by content, so they stay hidden after a rename, and **Hidden files** in the sidebar restores any of them.
- **Built-in PDF reader with highlights:** select text and pick a colour with a meaning (yellow = key finding, blue = method, red = question, green = cite). Add comments and sticky notes, and see every highlight in a side panel. Your original PDF is never modified.
- **Handwriting, like Xournal:** pen with pressure, marker, line, arrow, rectangle and ellipse tools, plus an eraser, lasso (move or delete) and undo. You can write on the PDF pages or in a ruled notebook beside the paper. With a stylus, your palm and fingers scroll instead of drawing, and the pen's eraser button erases.
- **Focus folders** for papers you study closely. Each gets a folder named `Author Year – Title` containing:
  - an Obsidian-ready note, which PaperGnome writes once and then leaves to you;
  - a highlights note grouped by meaning, where each highlight links back to its page through `papergnome://`;
  - a copy of the PDF with your highlights and handwriting built in, readable in any PDF reader;
  - the notebook as a PDF;
  - clipped figures (✂ tool);
  - one note per reference.
  PaperGnome suggests Focus once a paper has 15 highlights or 3 comments.
- **Reference tree:** see what a paper cites and the most-cited papers that cite it (from OpenAlex, free, no account), with how many are open access and how many you already have.
  - **Download open-access:** fetches all the free ones into the library at once, under `References › <paper>`.
  - **Everything else:** opens through its DOI in your browser, with a one-click **Copy** if the browser can't open.
- **Text size and fonts:** 85–150% text, plus a choice of fonts installed on your computer (system, extra readable, serif, dyslexia-friendly, monospace, or any other).
- **Organising:** star ratings, unread/reading/read status, sorting, and filters for Everything / Papers / Books / each folder.
- **Command line for scripts and AI assistants:** `papergnome export` dumps the library as JSON, and `papergnome organize plan.json` applies a plan (link folders, hide files, create collections, fix metadata).
- **Themes:** follow system, Gnome Light/Dark, Catppuccin Latte/Mocha, Solarized and Nord.
- **Keyboard:** `/` to search, `↑↓` or `j/k` to move, `Enter` to open.
- **Phones:** the same app runs on Android. Phones can't link folders, so you import files into PaperGnome's own library instead.

## Organise everything with Claude

Years of downloads leave thousands of PDFs mixed with bills, forms and drafts. With
[Claude Code](https://claude.com/claude-code), open this repository and ask:

> Organise all the papers and books on this computer into PaperGnome.

The bundled skill (`.claude/skills/organize-library`) has Claude:
1. Survey your drives, read-only.
2. Separate published works from personal documents.
3. Propose collections for your field, and let you adjust them.
4. Apply the plan.

Nothing is moved, copied or deleted. See [docs/organize-with-claude.md](docs/organize-with-claude.md)
for the details, the privacy note and the plan format.

## Install

Grab the file for your system from the [latest release](https://github.com/ZetaOne/PaperGnome/releases/latest):

| Platform | File |
|---|---|
| Windows | `PaperGnome_*_x64-setup.exe` or `.msi` |
| macOS (Apple silicon / Intel) | `PaperGnome_*_aarch64.dmg` / `PaperGnome_*_x64.dmg` |
| Linux | `.AppImage` (any distro), `.deb`, `.rpm` |
| Android | `PaperGnome_*_android.apk` |

The builds are not signed by Apple or Microsoft yet, so your system may warn the first time. The release notes explain how to get past each warning. iOS needs an Apple Developer account to distribute, so for now you build it yourself on a Mac with `pnpm tauri ios build`.

## Build from source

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

## How it works

```
src/            SvelteKit UI (themes in app.css, Tauri calls in lib/api.ts)
src-tauri/src/
  lib.rs        Tauri commands and startup
  db.rs         SQLite schema (+ FTS5 search) and migrations
  indexer.rs    content-hash indexing: moves, renames, duplicates, missing files
  extract.rs    offline metadata for PDF / EPUB / MOBI / FB2 / DjVu; paper-vs-book
  library.rs    queries, edits, imports
  watcher.rs    folder watching (desktop)
```

Your library database lives in the app data folder: `~/.local/share/app.papergnome` on Linux, `~/Library/Application Support/app.papergnome` on macOS, and `%APPDATA%\app.papergnome` on Windows. Files you import are copied into its `Library` subfolder.

## Roadmap

1. ✅ Linked folders, papers and books, many formats, search, ratings, themes, Android
2. Online metadata (Crossref, OpenAlex, arXiv, Open Library)
3. Open-access downloader for any DOI or arXiv link (reference-tree downloads already use OpenAlex/Unpaywall)
4. ✅ Collections, hidden files, plans and the Claude Code skill. Next: one-click AI grouping inside the app
5. ✅ References tree, built-in reader with highlights, handwriting and notebook, Focus folders with Obsidian notes, figure clipping
6. Ask Claude about a paper, related papers from your library, Ctrl+K command palette, BibTeX/RIS export
7. MCP server so Claude can search your library
8. Signed builds and iOS

## License

[MIT](LICENSE)
