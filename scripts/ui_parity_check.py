#!/usr/bin/env python3
"""Compare the Web and the Desktop tours: the same steps must exist in both and pass in both.

Usage: python3 scripts/ui_parity_check.py WEB_DIR DESKTOP_DIR [--md OUT.md]
WEB_DIR comes from scripts/web_tour.py, DESKTOP_DIR from the desktop app run with NAFS_DESKTOP_TOUR=DIR (built with
`cargo build --features tour`). Prints a table, writes it as Markdown with --md, and exits non-zero when a step is
missing from one side or fails on either.
"""
import json, os, sys

args = sys.argv[1:]
md_out = args[args.index("--md") + 1] if "--md" in args else None
dirs = [a for a in args if not a.startswith("--") and a != md_out]
if len(dirs) != 2:
    sys.exit(__doc__)
web, desk = (json.load(open(os.path.join(d, "report.json"))) for d in dirs)
W = {r["step"]: r for r in web["steps"]}
D = {r["step"]: r for r in desk["steps"]}
order = [s["step"] for s in desk["steps"]] + [s for s in W if s not in D]

# Steps that exist on one side only by nature (a browser tab has no Dock icon).
ONE_SIDE = {"dock-icon": "desktop"}

bad = 0
lines = ["| Step | Web | Desktop | Web detail | Desktop detail |", "|---|---|---|---|---|"]
for s in order:
    w, d = W.get(s), D.get(s)
    side = ONE_SIDE.get(s)
    cell = lambda r: ("n/a" if side else "missing") if r is None else ("pass" if r["ok"] else "**fail**")
    if side:
        r = d if side == "desktop" else w
        ok = r is not None and r["ok"]
    else:
        ok = w is not None and d is not None and w["ok"] and d["ok"]
    bad += not ok
    det = lambda r: "" if r is None else r["detail"].replace("|", "/").replace("\n", " ")[:90]
    lines.append(f"| {s} | {cell(w)} | {cell(d)} | {det(w)} | {det(d)} |")
head = f"{len(order) - bad} of {len(order)} steps pass on both the Web and the Desktop."
text = head + "\n\n" + "\n".join(lines) + "\n"
print(text)
if md_out:
    open(md_out, "w").write("# Web and Desktop parity run\n\n" + text)
sys.exit(1 if bad else 0)
