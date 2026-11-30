<p align="center"><img src="assets/icon.png" width="112" alt=""></p>

<h1 align="center">PaperGnome</h1>

<p align="center">A local-first organiser for your <b>papers and books</b>.<br>
It indexes the files already on your computer, where they are, and keeps track of them when you move or rename them.</p>

<p align="center">
  <a href="https://github.com/ZetaOne/PaperGnome/releases/latest"><b>Download</b></a> ·
  <a href="#features">Features</a> ·
  <a href="#build-from-source">Build</a> ·
  <a href="#roadmap">Roadmap</a>
</p>

## Features

- **Papers and books together.** PDF, EPUB, MOBI/AZW/AZW3, DjVu and FB2. Each item is detected as a paper (DOI or arXiv ID) or a book (ISBN, long PDF, or e-book format), and you can change it with one click.
- **Your files stay put.** Add folders, including ones on external drives. PaperGnome recognises files by their contents, so it:
  - follows moves and renames,
  - links duplicate copies to the same item,
  - flags missing files instead of forgetting them,
  - marks a folder "offline" when its drive is unplugged.
- **Metadata without going online:** DOI, arXiv ID and checksum-verified ISBN; title, authors, publisher and year from PDF, EPUB, MOBI and FB2 metadata.
- **Fast search** across titles, authors, DOIs, ISBNs and publishers, with partial words allowed (`graph prot`).
- **Organising:** star ratings, unread/reading/read status, sorting, and filters for Everything / Papers / Books / each folder.
- **Themes:** follow system, Gnome Light/Dark, Catppuccin Latte/Mocha, Solarized and Nord.
- **Keyboard:** `/` to search, `↑↓` or `j/k` to move, `Enter` to open.
- **Phones:** the same app runs on Android. Phones can't link folders, so you import files into PaperGnome's own library instead.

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
3. Open-access downloader (Unpaywall → OpenAlex → arXiv/PMC/bioRxiv → CORE/Zenodo)
4. Collections and AI grouping (Claude / OpenAI suggestions you accept or reject)
5. Built-in reader, Ctrl+K command palette, BibTeX/RIS export
6. MCP server so Claude can search your library
7. Signed builds and iOS

## License

[MIT](LICENSE)
