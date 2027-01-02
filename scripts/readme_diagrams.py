#!/usr/bin/env python3
"""Draw the README's three diagrams as SVG, one file per GitHub theme: docs/shared/diagrams/*-{light,dark}.svg.

Usage: python3 scripts/readme_diagrams.py
"""
import os
from xml.sax.saxutils import escape

OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "docs", "shared", "diagrams")
FONT = "-apple-system,BlinkMacSystemFont,'Segoe UI',Helvetica,Arial,sans-serif"

# name -> (fill, stroke, title, subtitle)
THEMES = {
    "light": {
        "bg": "#ffffff", "frame": "#d8dee4", "line": "#7d8793", "note": "#57606a",
        "plain": ("#f6f8fa", "#c9d1d9", "#1f2328", "#57606a"),
        "quick": ("#e6f6f4", "#0f766e", "#0b4f4a", "#0f6b63"),
        "deep": ("#fdf0d5", "#b87400", "#5c3a00", "#834e00"),
        "ok": ("#e9f7ec", "#1a7f37", "#0f5323", "#1a7f37"),
        "warn": ("#fdecee", "#b4384d", "#6d1426", "#9c1f35"),
    },
    "dark": {
        "bg": "#0d1117", "frame": "#30363d", "line": "#8b949e", "note": "#9da7b3",
        "plain": ("#161b22", "#3d444d", "#e6edf3", "#9da7b3"),
        "quick": ("#0c2d2a", "#2dd4bf", "#ccfbf1", "#7ee7d8"),
        "deep": ("#33260c", "#f2b544", "#fdeccb", "#f0c674"),
        "ok": ("#0f2a17", "#3fb950", "#d2f4da", "#7ee191"),
        "warn": ("#341820", "#f5909f", "#fde0e4", "#f5a9b4"),
    },
}


class Svg:
    def __init__(self, t, w, h, label):
        self.t, self.w, self.h = t, w, h
        self.parts = [
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" role="img" '
            f'aria-label="{escape(label)}" font-family="{FONT}">',
            f'<rect x="0.5" y="0.5" width="{w - 1}" height="{h - 1}" rx="14" fill="{t["bg"]}" stroke="{t["frame"]}"/>',
            f'<defs><marker id="a" viewBox="0 0 10 10" refX="8.5" refY="5" markerWidth="7" markerHeight="7" '
            f'orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" fill="{t["line"]}"/></marker></defs>',
        ]

    def text(self, x, y, s, size=14, color=None, weight=400, anchor="middle"):
        self.parts.append(
            f'<text x="{x}" y="{y}" font-size="{size}" font-weight="{weight}" text-anchor="{anchor}" '
            f'fill="{color or self.t["note"]}">{escape(s)}</text>')

    def box(self, x, y, w, h, title, sub=(), kind="plain", dashed=False):
        fill, stroke, tc, sc = self.t[kind]
        dash = ' stroke-dasharray="6 4"' if dashed else ""
        self.parts.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="10" fill="{fill}" '
                          f'stroke="{stroke}" stroke-width="1.4"{dash}/>')
        sub = [sub] if isinstance(sub, str) else list(sub)
        top = y + h / 2 - (len(sub) * 17) / 2 + 5
        self.text(x + w / 2, top, title, 15.5, tc, 600)
        for i, line in enumerate(sub):
            self.text(x + w / 2, top + 19 + i * 17, line, 13, sc)

    def arrow(self, points, dashed=False):
        d = "M" + " L".join(f"{x} {y}" for x, y in points)
        dash = ' stroke-dasharray="5 4"' if dashed else ""
        self.parts.append(f'<path d="{d}" fill="none" stroke="{self.t["line"]}" stroke-width="1.5"{dash} '
                          f'marker-end="url(#a)"/>')

    def save(self, name, theme):
        with open(os.path.join(OUT, f"{name}-{theme}.svg"), "w") as f:
            f.write("\n".join(self.parts) + "\n</svg>\n")


def answer(t):
    s = Svg(t, 960, 400, "A small model drafts every question. A checker or the gate decides whether a reasoning "
                         "model is worth the wait. The answer is labelled, or the assistant says it is not sure.")
    s.box(28, 120, 138, 76, "Your question", "and your files")
    s.box(208, 120, 168, 76, "System 1", ["small model", "answers at once"], "quick")
    s.box(424, 120, 160, 76, "Checker + gate", ["is it good enough?", "worth the wait?"])
    s.box(640, 40, 292, 68, "Answer, labelled", "Checked · Cross-checked · Not checked", "ok")
    s.box(424, 270, 160, 76, "System 2", ["reasoning model", "thinks it through"], "deep")
    s.box(640, 270, 130, 76, "Checker", "or judge")
    s.box(806, 270, 126, 76, "“Not sure”", "says so", "warn")
    s.arrow([(166, 158), (206, 158)])
    s.arrow([(376, 158), (422, 158)])
    s.arrow([(504, 120), (504, 74), (638, 74)])
    s.text(566, 64, "yes", 13)
    s.arrow([(504, 196), (504, 268)])
    s.text(514, 238, "no, and worth it", 13, anchor="start")
    s.arrow([(584, 308), (638, 308)])
    s.arrow([(705, 270), (705, 110)])
    s.text(715, 196, "passes", 13, anchor="start")
    s.arrow([(770, 308), (804, 308)])
    s.text(787, 362, "nothing passes", 13)
    s.text(28, 366, "Where an answer can be checked (maths, code against tests, data against a schema),", 13, anchor="start")
    s.text(28, 384, "the checker decides, not the model.", 13, anchor="start")
    return s


def architecture(t):
    s = Svg(t, 960, 470, "Web app, desktop app, terminal client and MCP clients talk to one gateway on your machine, "
                         "which runs two models, exact checkers, a knowledge base and memory.")
    for i, (title, sub) in enumerate([("Web app", "browser"), ("Desktop app", "macOS · Windows · Linux"),
                                      ("Terminal", "nafs"), ("MCP clients", "Claude, Codex, …")]):
        s.box(28 + i * 232, 24, 208, 62, title, sub)
        s.arrow([(132 + i * 232, 86), (132 + i * 232, 122)])
    s.box(28, 124, 904, 76, "Gateway  ·  one API, on 127.0.0.1",
          "gate and routing  ·  code agent  ·  limits and audit  ·  rooms", "plain")
    for x in (170, 480, 790):
        s.arrow([(x, 200), (x, 240)])
    s.box(28, 242, 284, 112, "Semantic Duo", ["System 1: Qwen3-1.7B", "System 2: Qwen3-4B-Thinking",
                                              "on Smiley Core or Peregrine"], "quick")
    s.box(338, 242, 284, 112, "Checkers", ["maths  ·  code in a sandbox", "schema  ·  Lean proofs",
                                           "rubric judge for the rest"], "ok")
    s.box(648, 242, 284, 112, "Knowledge and memory", ["SurrealDB: passages and graph", "embedding model",
                                                       "memory files you can edit"], "deep")
    s.box(28, 380, 904, 62, "Your computer: 4 CPU cores", "no GPU  ·  no API key  ·  nothing leaves the machine",
          "plain", dashed=True)
    return s


def documents(t):
    s = Svg(t, 960, 196, "Files are read by layout into passages, searched by words and meaning, answered with "
                         "citations, and each sentence is checked against the passages.")
    steps = [("Your files", ["PDF, Office, CSV,", "LaTeX, web, notes"], "plain"),
             ("Read by layout", ["headings, columns,", "tables kept"], "plain"),
             ("Search", ["words + meaning,", "sentence by sentence"], "deep"),
             ("Cited answer", ["each claim points", "at its passage"], "quick"),
             ("Support check", ["unsupported", "sentences flagged"], "ok")]
    for i, (title, sub, kind) in enumerate(steps):
        x = 28 + i * 188
        s.box(x, 36, 152, 96, title, sub, kind)
        if i < 4:
            s.arrow([(x + 152, 84), (x + 186, 84)])
    s.arrow([(292, 132), (292, 160), (340, 160)], dashed=True)
    s.text(348, 165, "a map of what your documents talk about, drawn with no model call", 13, anchor="start")
    return s


os.makedirs(OUT, exist_ok=True)
for theme, colours in THEMES.items():
    for name, draw in (("answer", answer), ("architecture", architecture), ("documents", documents)):
        draw(colours).save(name, theme)
print("wrote 6 files to", OUT)
