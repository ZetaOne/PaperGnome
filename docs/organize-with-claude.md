# Organise your whole library with Claude

PaperGnome can be organised by hand (drag items onto collections, hide what you don't want),
but a computer that has collected papers and books for years usually holds thousands of
PDFs mixed with bills, forms, slides and drafts. Claude can sort that out for you.

![Organising a library with Claude Code and PaperGnome](organize-demo.gif)

## What happens

1. **Survey.** A script finds every PDF and e-book on the drives you choose (skipping system
   folders, software and caches) and reads each file's metadata and first pages. Read-only.
2. **Published or personal?** Claude keeps published works (papers, preprints, books,
   chapters, theses, textbooks) and leaves out personal documents (bills, certificates,
   forms, CVs, your drafts and notes, slides, posters, figures). It asks you about anything ambiguous.
3. **Collections.** Claude proposes a set of nested collections shaped around your field,
   you adjust it, and Claude files every item.
4. **Apply.** Claude writes a plan file and runs `papergnome organize plan.json`. PaperGnome
   links your folders where they are, hides the personal files inside them (by content, so
   renaming doesn't bring them back), creates the collections and files every item.

Nothing is moved, copied, renamed or deleted. Everything is reversible from inside the app:
**Hidden files** in the sidebar restores anything that was hidden by mistake, and items can be
dragged to other collections.

## How to run it

You need [Claude Code](https://claude.com/claude-code), PaperGnome installed, and
`poppler-utils` (`sudo apt install poppler-utils` on Debian/Ubuntu, `brew install poppler` on macOS).

```sh
git clone https://github.com/ZetaOne/PaperGnome
cd PaperGnome
claude
```

Then ask:

> Organise all the papers and books on this computer into PaperGnome. Skip /media/backup.
> I work on computational neuroscience of olfaction.

The repository ships a Claude Code skill (`.claude/skills/organize-library`) that tells
Claude exactly how to do this; Claude picks it up automatically. Expect it to ask you which
drives to scan, to show you the proposed collections before filing, and to ask you to close
PaperGnome before it applies the plan.

**Privacy:** file names and the first pages' text of your documents are read by Claude to
decide what each one is. Nothing else is uploaded, and PaperGnome itself makes no network calls.

## The plan format

You can also write or edit plans yourself, or generate them with any script.

```json
{
  "folders": ["/home/me/Papers", "/data/Books"],
  "hide": ["/home/me/Papers/bank-statement.pdf", "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"],
  "collections": [
    { "path": "Neuroscience/Olfaction", "files": ["/home/me/Papers/hopfield1991.pdf"] }
  ],
  "items": [
    { "file": "/data/Books/sporns.pdf", "kind": "book", "title": "Networks of the Brain",
      "authors": ["Olaf Sporns"], "year": 2010 }
  ]
}
```

| Field | Meaning |
|---|---|
| `folders` | Folders to link (indexed in place, watched for changes). |
| `hide` | Files to keep out of the library: paths or SHA-256 hashes. |
| `collections` | `path` is `Parent/Child`; created if missing. Files are added to it. |
| `items` | Metadata fixes: `kind` (`paper`/`book`), `title`, `authors`, `year`. |

```sh
papergnome organize plan.json --dry-run   # check
papergnome organize plan.json             # apply (close the app first, or reopen it after)
papergnome export -o library.json         # dump the library: folders, collections, items
```

Every section is optional and applying a plan twice changes nothing the second time.
