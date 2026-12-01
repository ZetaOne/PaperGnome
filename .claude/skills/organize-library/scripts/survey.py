#!/usr/bin/env python3
"""Survey a computer for papers and books, read-only.

Writes one JSON line per unique file (by SHA-256) with metadata, the start of the
first pages' text, and a first-pass hint: "published", "personal" or "review".
Nothing is sent anywhere; the output stays on disk for the assistant to read.

    python3 survey.py --roots ~ /data --exclude "/media/backup" --out docs.jsonl

Needs `pdfinfo` and `pdftotext` (poppler-utils) for PDFs.
"""
import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
from concurrent.futures import ProcessPoolExecutor

EXTS = {".pdf", ".epub", ".mobi", ".azw", ".azw3", ".djvu", ".djv", ".fb2"}
# Software, caches and package manuals: full of PDFs that are not anyone's library.
SKIP_NAMES = {
    "node_modules", "site-packages", "dist-packages", ".cache", "Trash", ".Trash-1000", ".Trash-1001", ".Trash-0",
    ".cargo", ".rustup", ".npm", ".pnpm-store", "pkgs", "texmf-dist", ".git", ".vscode", ".mozilla", "renv",
    ".julia", ".conda", "miniconda3", "anaconda3", "lost+found", ".local", "snap", ".config", ".thunderbird",
    ".var", ".pixi", ".emsdk", "__MACOSX", ".PlayOnLinux", ".wine", "R", "x86_64-pc-linux-gnu-library",
}
SKIP_PREFIXES = ("/proc", "/sys", "/dev", "/run", "/snap", "/usr", "/lib", "/boot", "/etc", "/var", "/tmp", "/opt")

DOI = re.compile(r"\b10\.\d{4,9}/[^\s\"'<>]+", re.I)
ARXIV = re.compile(r"arXiv:\s?\d{4}\.\d{4,5}", re.I)
ISBN = re.compile(r"ISBN(?:-1[03])?[:\s]*(?:97[89][\s-]?)?(?:\d[\s-]?){9}[\dX]", re.I)
PUBLISHER_TOOL = re.compile(
    r"elsevier|springer|arbortext|3b2|^xpp|atypon|wiley|ieee|acs|aip|iop|taylor|sage|plos|frontiers|mdpi|"
    r"adobe indesign|quarkxpress|antenna house|typeset|cenveo|calibre", re.I)
PERSONAL_TOOL = re.compile(
    r"matplotlib|cairo|canva|google sheets|google docs|print to pdf|xournal|inkscape|powerpoint|camscanner|"
    r"scanner|ilovepdf|smallpdf|gnuplot|graphpad|biorender|keynote", re.I)
PERSONAL_WORDS = re.compile(
    r"\b(bill|invoice|receipt|certificate|ticket|boarding|passport|visa|bank|statement|salary|payslip|stipend|"
    r"fees?|refund|reimburse\w*|admission|marksheet|transcript|scholarship|resume|cv|poster|slides?|"
    r"assignment|homework|exam|rubric|lab ?notes?|draft|form|application|insurance|prescription|tax)\b", re.I)
PUBLISHED_TEXT = re.compile(
    r"PII:|doi\.org|Copyright|©|Proc\. Natl|Journal of|Vol\. \d+|pp\. \d+|Published (online|by)|"
    r"Author manuscript|Downloaded from|Supporting Information|Supplementary|intentionally left blank|"
    r"Series Editor|Digitized by|University Press|bioRxiv|arXiv", re.I)


def walk(roots, excludes):
    seen = set()
    for root in roots:
        for d, dirs, files in os.walk(root):
            if d.startswith(SKIP_PREFIXES) or any(d == x or d.startswith(x.rstrip("/") + "/") for x in excludes):
                dirs[:] = []
                continue
            dirs[:] = [x for x in dirs if x not in SKIP_NAMES]
            for f in files:
                if os.path.splitext(f)[1].lower() in EXTS:
                    p = os.path.join(d, f)
                    rp = os.path.realpath(p)
                    if rp not in seen and os.path.isfile(rp):
                        seen.add(rp)
                        yield p


def run(cmd, timeout=25):
    try:
        return subprocess.run(cmd, capture_output=True, timeout=timeout).stdout.decode("utf-8", "replace")
    except Exception:
        return ""


def hint(r):
    ident = r.get("doi") or r.get("arxiv") or r.get("isbn")
    tool = f"{r.get('producer', '')} {r.get('creator', '')}"
    name = r["path"].rsplit("/", 1)[-1]
    pages = int(r.get("pages") or 0)
    if r["ext"] != "pdf":
        return "published", "e-book format"
    if ident:
        return "published", "has DOI/arXiv/ISBN"
    if PUBLISHER_TOOL.search(tool):
        return "published", "publisher typesetting"
    if PERSONAL_WORDS.search(name):
        return "personal", "file name"
    if PERSONAL_TOOL.search(tool):
        return "personal", "made with office/plot tool"
    if PUBLISHED_TEXT.search(r.get("text", "")):
        return "published", "publication markers"
    if 0 < pages <= 2:
        return "personal", "1-2 pages, no identifier"
    if pages >= 150:
        return "published", "long document"
    return "review", "unclear"


def info(path):
    rec = {"path": path, "ext": os.path.splitext(path)[1].lower().lstrip(".")}
    try:
        rec["size"] = os.stat(path).st_size
        h = hashlib.sha256()
        with open(path, "rb") as fh:
            for block in iter(lambda: fh.read(1 << 20), b""):
                h.update(block)
        rec["sha"] = h.hexdigest()
    except Exception as e:
        rec["error"] = str(e)
        return rec
    if rec["ext"] == "pdf":
        for line in run(["pdfinfo", path]).splitlines():
            k, _, v = line.partition(":")
            if k in ("Title", "Author", "Creator", "Producer", "Pages"):
                rec[k.lower()] = v.strip()
        text = run(["pdftotext", "-l", "3", "-q", path, "-"])
        rec["text"] = re.sub(r"\s+", " ", text)[:1200]
        rec["doi"] = bool(DOI.search(text))
        rec["arxiv"] = bool(ARXIV.search(text))
        rec["isbn"] = bool(ISBN.search(text))
    rec["hint"], rec["why"] = hint(rec)
    return rec


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--roots", nargs="+", default=[os.path.expanduser("~")])
    ap.add_argument("--exclude", nargs="*", default=[], help="folders to skip entirely (e.g. backup drives)")
    ap.add_argument("--out", default="docs.jsonl")
    ap.add_argument("--workers", type=int, default=min(32, os.cpu_count() or 4))
    a = ap.parse_args()
    paths = list(walk(a.roots, a.exclude))
    print(f"{len(paths)} files found; reading metadata…", file=sys.stderr)
    by_sha = {}
    with ProcessPoolExecutor(a.workers) as ex:
        for rec in ex.map(info, paths, chunksize=8):
            key = rec.get("sha") or rec["path"]
            if key in by_sha:
                by_sha[key].setdefault("copies", []).append(rec["path"])
            else:
                by_sha[key] = rec
    with open(a.out, "w") as fh:
        for rec in by_sha.values():
            fh.write(json.dumps(rec, ensure_ascii=False) + "\n")
    counts = {}
    for r in by_sha.values():
        counts[r.get("hint", "error")] = counts.get(r.get("hint", "error"), 0) + 1
    print(f"{len(by_sha)} unique files -> {a.out}  {counts}", file=sys.stderr)


if __name__ == "__main__":
    main()
