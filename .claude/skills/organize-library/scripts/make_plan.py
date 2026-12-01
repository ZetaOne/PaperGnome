#!/usr/bin/env python3
"""Turn survey results + per-file decisions into a PaperGnome library plan.

    python3 make_plan.py --docs docs.jsonl --decisions decisions.json \
        --folders ~/Papers /data/Books  --out plan.json

decisions.json maps a file path (or SHA-256) to a collection path ("Neuroscience/Olfaction")
or to "HIDE" for personal files. Optional "items" overrides can be given as
{"<path>": {"kind": "book", "title": "...", "authors": [...], "year": 2001}} in --items.

Linked folders: pass --folders explicitly, or --auto-depth N to link each kept file's
ancestor N levels below / (e.g. 3 -> /home/me/Documents). Every surveyed file inside a
linked folder that is not kept is added to "hide", so personal files never show up.
"""
import argparse
import json
import os
import sys


def under(path, folder):
    return path == folder or path.startswith(folder.rstrip("/") + "/")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--docs", required=True)
    ap.add_argument("--decisions", required=True)
    ap.add_argument("--items", help="optional JSON of per-file metadata overrides")
    ap.add_argument("--folders", nargs="*", default=[])
    ap.add_argument("--auto-depth", type=int, default=0)
    ap.add_argument("--out", default="plan.json")
    a = ap.parse_args()

    docs = [json.loads(l) for l in open(a.docs)]
    decisions = json.load(open(a.decisions))
    by_path, by_sha = {}, {}
    for d in docs:
        for p in [d["path"], *d.get("copies", [])]:
            by_path[p] = d
        if d.get("sha"):
            by_sha[d["sha"]] = d

    keep, hide_docs = {}, []
    for key, target in decisions.items():
        d = by_path.get(key) or by_sha.get(key)
        if d is None:
            print(f"warning: {key} is not in the survey", file=sys.stderr)
            continue
        if target == "HIDE":
            hide_docs.append(d)
        else:
            keep[d["path"]] = (d, target)

    folders = [os.path.realpath(os.path.expanduser(f)) for f in a.folders]
    if a.auto_depth:
        for path in keep:
            parts = path.split("/")
            folders.append("/".join(parts[: a.auto_depth + 1]) if len(parts) > a.auto_depth + 1 else os.path.dirname(path))
    # Drop duplicates and folders nested inside other folders.
    folders = sorted(set(folders))
    folders = [f for f in folders if not any(o != f and under(f, o) for o in folders)]

    outside = [p for p in keep if not any(under(p, f) for f in folders)]
    if outside:
        print(f"warning: {len(outside)} kept files are outside the linked folders, e.g. {outside[:3]}", file=sys.stderr)

    # Everything surveyed inside a linked folder that we are not keeping is hidden.
    kept_shas = {d.get("sha") for d, _ in keep.values()}
    hide = set()
    for d in docs:
        paths = [d["path"], *d.get("copies", [])]
        if d.get("sha") in kept_shas:
            continue
        if any(under(p, f) for p in paths for f in folders):
            hide.add(d.get("sha") or d["path"])
    for d in hide_docs:
        hide.add(d.get("sha") or d["path"])

    collections = {}
    for path, (d, target) in keep.items():
        collections.setdefault(target, []).append(path)
    plan = {
        "folders": folders,
        "hide": sorted(hide),
        "collections": [{"path": k, "files": sorted(v)} for k, v in sorted(collections.items())],
    }
    if a.items:
        plan["items"] = [{"file": p, **meta} for p, meta in json.load(open(a.items)).items()]
    json.dump(plan, open(a.out, "w"), indent=2, ensure_ascii=False)
    print(f"{a.out}: {len(folders)} folders, {len(keep)} items in {len(collections)} collections, "
          f"{len(hide)} hidden files", file=sys.stderr)


if __name__ == "__main__":
    main()
