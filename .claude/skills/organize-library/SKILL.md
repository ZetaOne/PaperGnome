---
name: organize-library
description: Find every paper and book on this computer, separate published works from personal documents, design collections, and load the result into PaperGnome. Use when the user asks to organise, collect, sort or categorise their papers/books/PDFs, or to set up their PaperGnome library.
---

# Organise a library into PaperGnome

PaperGnome indexes files **where they are**. You never move, copy, rename or delete the
user's files. You produce a *plan* (JSON) and PaperGnome applies it:
linked folders, hidden personal files, collections and metadata fixes.

Scripts live next to this file in `scripts/`. Work files go in a scratch directory,
never in the user's folders or this repository.

## 0. Before you start

- Check `papergnome --help` works (installed app) or build it (`pnpm tauri build --no-bundle`,
  binary in `src-tauri/target/release/papergnome`). Check `pdfinfo`/`pdftotext` exist (poppler-utils).
- Ask the user which drives/folders to include and which to skip (backups, other people's
  drives, external disks). Default: their home folder plus any data drives under `/data`, `/mnt`
  or `/media` that are not backups.
- Tell them plainly: file names and the first pages' text of each document will be read by
  you (the model) to decide what is published and how to categorise it. Nothing else leaves
  the machine; PaperGnome itself makes no network calls for this.

## 1. Survey (read-only)

```sh
python3 scripts/survey.py --roots ~ /data --exclude "/media/backup" --out "$WORK/docs.jsonl"
```

One line per unique file (duplicates are folded into `copies`), with PDF metadata, the first
~1200 characters of text, DOI/arXiv/ISBN flags, and a first-pass `hint`
(`published` / `personal` / `review`) with a `why`.

Summarise for the user: how many files, where they cluster (group by folder), how many of each hint.

## 2. Published vs personal

The user wants **published works** in the library (papers, preprints, books, chapters,
theses, published reports, textbooks, supplementary material) and **personal documents**
kept out (bills, forms, certificates, bank statements, travel, CVs, their own drafts and
notes, slides, posters, figures, exams/rubrics, scans of paperwork, software manuals).

- Trust strong signals: DOI/arXiv/ISBN, publisher typesetting, e-book formats → published;
  admin words in the path (bills, fees, visa, certificates…) → personal.
- **Read every `review` item yourself** (title + first-page text). Also skim the `published`
  items for the user's own name, "draft", "notes", posters and slides — identifiers in a
  reference list do not make a draft published.
- The user's **own published papers** are published (file them under "My Publications").
- When a whole folder is ambiguous (e.g. course material, someone else's documents), ask.

## 3. Design the collections

Propose a taxonomy from the folder names and titles, 2–3 levels deep, shaped around the
user's field (ask what they work on if unclear), plus a "General Reading" branch for
non-work books. Show it to the user and adjust before classifying. Keep 20–35 leaf collections.

## 4. Classify

Give every kept file exactly one collection path. Decide from title + first-page text;
use the folder only as context (a folder named after a project often contains unrelated
articles from a downloaded journal issue). For more than ~400 items, split into batches and
classify them in parallel with sub-agents, giving each the exact list of allowed paths and
asking for a JSON `{id: path}` output; validate that every id came back.

Write `decisions.json`: `{"/path/to/file.pdf": "Neuroscience/Olfaction", "/path/x.pdf": "HIDE", ...}`.
Optionally write `items.json` with metadata fixes for files with garbage titles:
`{"/path/1-s2.0-S089662.pdf": {"title": "...", "authors": ["..."], "year": 2003, "kind": "paper"}}`.

## 5. Build and check the plan

```sh
python3 scripts/make_plan.py --docs "$WORK/docs.jsonl" --decisions "$WORK/decisions.json" \
    [--items "$WORK/items.json"] --folders ~/Documents ~/Downloads /data/papers --out "$WORK/plan.json"
papergnome organize "$WORK/plan.json" --dry-run
```

Choose linked folders that cover the kept files without dragging in huge unrelated trees
(`make_plan.py` warns about kept files outside them). Every other surveyed file inside a
linked folder goes on the hide list automatically, by content hash, so it stays hidden
if renamed or moved.

## 6. Apply and verify

Ask the user to close PaperGnome, then:

```sh
papergnome organize "$WORK/plan.json"
papergnome export -o "$WORK/after.json"
```

Check `after.json`: items that are in the library but were not in your decisions (files the
survey skipped) — classify or hide them with a small follow-up plan. Then open the app
(`papergnome &`) and tell the user what you did: counts per collection, how many hidden,
and that "Hidden files" in the sidebar lets them restore anything you got wrong.

Plans are idempotent: re-running one changes nothing. To change your mind about a file,
write a small plan with just that change.
