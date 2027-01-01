#!/usr/bin/env python3
"""Check the Learn course in learn/ against the nafs-learn/1 schema (docs/spec/learn_schema.md).

For every lesson: required fields and types, the id matches the file and its track, body blocks are well formed,
every figure is placed exactly once, scene element ids are unique and every id a step, variant or arrow names exists,
props are valid for their primitive, tones are palette names, frame files exist on disk, each question has exactly
one right option and a reason on every option, exercise answers are well formed, readings have http(s) urls, and
[[term|..]] / [[lesson:..|..]] links resolve. For the course: every track's lessons exist, every lesson is listed
once, glossary cross-references resolve.

Usage: python3 scripts/learn_check.py [--dir learn] [--only n1,n2]      (exit code 1 when something is wrong)
--only checks just those lesson files (while a course is being written): course listing is not checked, glossary keys
also resolve against tools/learn/glossary_n*.json, and lesson links against the ported lesson ids.
"""
import json, math, os, re, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCHEMA = "nafs-learn/1"
TONES = {"text", "muted", "accent", "blue", "green", "red", "purple", "c6", "c7", "c8"}
COMMON = {"opacity", "tone"}
PRIM = {
    "box": {"x", "y", "w", "h", "text", "sub", "fill", "r", "size"},
    "token": {"x", "y", "text", "w", "h", "size"},
    "arrow": {"from", "to", "points", "dashed", "progress", "label", "width", "head"},
    "bars": {"x", "y", "w", "h", "values", "labels", "max", "tones", "orient", "format", "showValues", "ref"},
    "label": {"x", "y", "text", "size", "weight", "mono", "align"},
    "highlight": {"target", "rect", "pad"},
}
NUMERIC = {"x", "y", "w", "h", "r", "size", "opacity", "progress", "max", "pad", "width", "format", "weight"}
BLOCK_KEYS = {"md", "h", "callout", "code", "anim"}
TERM_RE = re.compile(r"\[\[([a-z0-9_]+)\|[^\]]+\]\]", re.I)
LESSON_RE = re.compile(r"\[\[lesson:([a-z0-9]+)\|[^\]]+\]\]", re.I)


# The Smiley lessons the course ports (docs/research/smiley_learn_assessment.md section 5).
PORTED = ("a1 a2 a4 a5 a6 a7 a8 b1 b2 b3 b4 b5 c1 c2 c3 c4 c5 c6 c7 c8 c9 c10 c11 c12 r1 r2 r3 r4 r5 r6 "
          "d1 d2 d3 d4 d5 d6 d7 d8 d9 s1 s2 s3 s4 s5 s6 e1 e2 e3 e4 e5 e6 e7 p1 p2 p3 p4 p5 p6 g4 g8 g9 f1 f4").split()


class Checker:
    def __init__(self, base, verbose=False):
        self.base, self.verbose = base, verbose
        self.problems = []
        self.links = []  # (where, kind, key)

    def err(self, where, msg):
        self.problems.append(f"{where}: {msg}")

    def text_links(self, where, s):
        if not isinstance(s, str):
            return
        for m in LESSON_RE.finditer(s):
            self.links.append((where, "lesson", m.group(1)))
        for m in TERM_RE.finditer(s):
            if not m.group(0).lower().startswith("[[lesson:"):
                self.links.append((where, "term", m.group(1)))

    def need_str(self, where, obj, key, allow_empty=False):
        v = obj.get(key)
        if not isinstance(v, str) or (not allow_empty and not v.strip()):
            self.err(where, f"'{key}' must be a non-empty string")
            return False
        return True

    def need_list(self, where, obj, key, min_len=0, of=str):
        v = obj.get(key)
        if not isinstance(v, list) or len(v) < min_len or any(not isinstance(x, of) for x in v):
            self.err(where, f"'{key}' must be a list of {of.__name__} with at least {min_len} entries")
            return []
        return v

    # ---------------- figures ----------------
    def check_tone(self, where, t):
        if t is not None and t not in TONES:
            self.err(where, f"tone '{t}' is not a palette name")

    def check_props(self, where, prim, props, ids, base=False):
        if not isinstance(props, dict):
            self.err(where, "props must be an object")
            return
        allowed = PRIM[prim] | COMMON
        for k, v in props.items():
            if k not in allowed:
                self.err(where, f"'{k}' is not a property of {prim}")
                continue
            if k == "tone":
                self.check_tone(where, v)
            elif k == "tones":
                if v is not None and (not isinstance(v, list) or any(t is not None and t not in TONES for t in v)):
                    self.err(where, "'tones' must be a list of palette names")
            elif k in NUMERIC:
                if not isinstance(v, (int, float)) or isinstance(v, bool) or not math.isfinite(v):
                    self.err(where, f"'{k}' must be a number")
                elif k in ("opacity", "progress") and not 0 <= v <= 1:
                    self.err(where, f"'{k}' must be within 0..1")
            elif k == "values":
                if not isinstance(v, list) or any(not isinstance(x, (int, float)) or isinstance(x, bool) for x in v):
                    self.err(where, "'values' must be a list of numbers")
            elif k == "labels":
                if not isinstance(v, list) or any(not isinstance(x, str) for x in v):
                    self.err(where, "'labels' must be a list of strings")
            elif k in ("text", "sub", "label"):
                if not isinstance(v, str):
                    self.err(where, f"'{k}' must be a string")
            elif k in ("from", "to"):
                if isinstance(v, str):
                    if v not in ids:
                        self.err(where, f"arrow end '{v}' is not an element")
                elif not (isinstance(v, list) and len(v) == 2 and all(isinstance(x, (int, float)) for x in v)):
                    self.err(where, f"'{k}' must be an element id or [x, y]")
            elif k == "target":
                if v not in ids:
                    self.err(where, f"highlight target '{v}' is not an element")
            elif k == "rect":
                if not (isinstance(v, list) and len(v) == 4 and all(isinstance(x, (int, float)) for x in v)):
                    self.err(where, "'rect' must be [x, y, w, h]")
            elif k == "points":
                if not (isinstance(v, list) and len(v) >= 2 and all(isinstance(p, list) and len(p) == 2 for p in v)):
                    self.err(where, "'points' must be a list of [x, y]")
            elif k == "fill" and v not in ("soft", "solid", "none"):
                self.err(where, "'fill' must be soft, solid or none")
            elif k == "orient" and v not in ("v", "h"):
                self.err(where, "'orient' must be v or h")
            elif k == "align" and v not in ("left", "center", "right"):
                self.err(where, "'align' must be left, center or right")
            elif k == "ref" and v is not None:
                if not isinstance(v, dict) or not isinstance(v.get("value"), (int, float)):
                    self.err(where, "'ref' must be {value, label?, tone?}")
                else:
                    self.check_tone(where, v.get("tone"))
            elif k in ("dashed", "mono", "showValues", "head") and not isinstance(v, bool):
                self.err(where, f"'{k}' must be true or false")
        if base:
            need = {"box": ("x", "y", "w", "h"), "token": ("x", "y", "text"), "bars": ("x", "y", "w", "h", "values"),
                    "label": ("x", "y", "text")}.get(prim, ())
            for k in need:
                if k not in props:
                    self.err(where, f"{prim} needs '{k}'")
            if prim == "arrow" and not ("points" in props or ("from" in props and "to" in props)):
                self.err(where, "arrow needs from and to, or points")
            if prim == "highlight" and not ("target" in props or "rect" in props):
                self.err(where, "highlight needs target or rect")

    def check_scene(self, where, f):
        view = f.get("view")
        if not (isinstance(view, list) and len(view) == 2 and all(isinstance(x, (int, float)) and x > 0 for x in view)):
            self.err(where, "'view' must be [w, h]")
        els = f.get("elements")
        if not isinstance(els, list) or not els:
            self.err(where, "'elements' must be a non-empty list")
            return
        ids, prims = set(), {}
        for e in els:
            if isinstance(e, dict) and isinstance(e.get("id"), str):
                if e["id"] in ids:
                    self.err(where, f"element id '{e['id']}' is used twice")
                ids.add(e["id"])
        for i, e in enumerate(els):
            w = f"{where} element {e.get('id', i) if isinstance(e, dict) else i}"
            if not isinstance(e, dict) or not isinstance(e.get("id"), str):
                self.err(w, "an element needs an id")
                continue
            kinds = [k for k in e if k in PRIM]
            extra = [k for k in e if k not in PRIM and k != "id"]
            if len(kinds) != 1 or extra:
                self.err(w, f"an element has exactly one primitive ({', '.join(PRIM)})")
                continue
            prims[e["id"]] = kinds[0]
            self.check_props(w, kinds[0], e[kinds[0]], ids, base=True)
        steps = f.get("steps")
        if not isinstance(steps, list) or not steps:
            self.err(where, "'steps' must be a non-empty list")
            steps = []
        for k, s in enumerate(steps):
            w = f"{where} step {k + 1}"
            if not isinstance(s, dict):
                self.err(w, "a step is an object")
                continue
            self.need_str(w, s, "label")
            for key in ("ms", "hold"):
                if key in s and (not isinstance(s[key], (int, float)) or s[key] < 0):
                    self.err(w, f"'{key}' must be a non-negative number")
            self.check_set(w, s.get("set", {}), prims, ids)
        for key in ("ms", "hold"):
            if key in f and (not isinstance(f[key], (int, float)) or f[key] < 0):
                self.err(where, f"'{key}' must be a non-negative number")
        ctrls = f.get("controls") or []
        variants = f.get("variants")
        if ctrls:
            combos = [""]
            for c in ctrls:
                if not isinstance(c, dict) or c.get("type") not in ("seg", "select") or not isinstance(c.get("key"), str):
                    self.err(where, "a control is {key, type: seg|select, label, options, value}")
                    return
                opts = c.get("options")
                if not isinstance(opts, list) or not opts or any(not isinstance(o, str) for o in opts):
                    self.err(where, f"control '{c['key']}' needs string options")
                    return
                if c.get("value") not in opts:
                    self.err(where, f"control '{c['key']}' value is not one of its options")
                combos = [(p + "&" if p else "") + f"{c['key']}={o}" for p in combos for o in opts]
            if not isinstance(variants, dict):
                self.err(where, "controls need 'variants'")
                return
            for key in combos:
                if key not in variants:
                    self.err(where, f"no variant for '{key}'")
            for key, v in variants.items():
                if key not in combos:
                    self.err(where, f"variant '{key}' matches no control setting")
                self.check_set(f"{where} variant {key}", (v or {}).get("set", {}), prims, ids)
        elif variants:
            self.err(where, "'variants' without 'controls'")

    def check_set(self, where, st, prims, ids):
        if not isinstance(st, dict):
            self.err(where, "'set' must be an object")
            return
        for eid, props in st.items():
            if eid not in prims:
                self.err(where, f"set names '{eid}', which is not an element")
                continue
            self.check_props(f"{where} {eid}", prims[eid], props, ids)

    def check_frames(self, where, f):
        size = f.get("size")
        if not (isinstance(size, list) and len(size) == 2 and all(isinstance(x, (int, float)) and x > 0 for x in size)):
            self.err(where, "'size' must be [w, h]")
        if f.get("mode") not in ("steps", "time", "still"):
            self.err(where, "'mode' must be steps, time or still")
        def frames(w, fr):
            if not isinstance(fr, list) or not fr:
                self.err(w, "'frames' must be a non-empty list")
                return 0
            n = 0
            for i, x in enumerate(fr):
                if not isinstance(x, dict) or not isinstance(x.get("src"), str):
                    self.err(f"{w} frame {i}", "a frame needs 'src'")
                    continue
                if not isinstance(x.get("label", ""), str):
                    self.err(f"{w} frame {i}", "'label' must be a string")
                p = os.path.join(self.base, "figures", x["src"])
                if ".." in x["src"].split("/") or not os.path.isfile(p):
                    self.err(f"{w} frame {i}", f"missing file figures/{x['src']}")
                else:
                    n += os.path.getsize(p)
            return n
        size_total = frames(where, f.get("frames"))
        v = f.get("variants")
        if v is not None:
            if not isinstance(v, dict) or not isinstance(v.get("options"), list) or not v["options"]:
                self.err(where, "'variants' must be {label, options: [{key, label, frames}]}")
            else:
                keys = set()
                for o in v["options"]:
                    if not isinstance(o, dict) or not isinstance(o.get("key"), str) or not isinstance(o.get("label"), str):
                        self.err(where, "a variant option needs key and label")
                        continue
                    if o["key"] in keys:
                        self.err(where, f"variant key '{o['key']}' is used twice")
                    keys.add(o["key"])
                    size_total += frames(f"{where} variant {o['key']}", o.get("frames"))
        return size_total

    # ---------------- lessons ----------------
    def check_lesson(self, lid, L, all_ids, anim_ids):
        w = f"lessons/{lid}.json"
        if L.get("schema") != SCHEMA:
            self.err(w, f"schema must be '{SCHEMA}'")
        if L.get("id") != lid:
            self.err(w, "'id' does not match the file name")
        if not re.fullmatch(r"[a-z][0-9]+", str(L.get("id", ""))) or not str(L.get("id", "")).startswith(str(L.get("track", "?"))):
            self.err(w, "'id' must be <track><n> and start with the track")
        for k in ("title", "blurb", "track"):
            self.need_str(w, L, k)
        self.text_links(w, L.get("blurb"))
        if not isinstance(L.get("mins"), int) or not 3 <= L["mins"] <= 20:
            self.err(w, "'mins' must be an integer from 3 to 20")
        for k, n in (("goals", 2), ("takeaways", 3)):
            for s in self.need_list(w, L, k, n):
                self.text_links(w, s)
        self.need_list(w, L, "keywords", 1)
        for t in self.need_list(w, L, "terms"):
            self.links.append((w, "term", t))
        for p in self.need_list(w, L, "prereq"):
            self.links.append((w, "lesson", p))
        anims = L.get("anims")
        if not isinstance(anims, list) or not anims:
            self.err(w, "'anims' must be a non-empty list")
            anims = []
        by_id = {}
        fig_bytes = 0
        for f in anims:
            if not isinstance(f, dict) or not isinstance(f.get("id"), str):
                self.err(w, "a figure needs an id")
                continue
            fw = f"{w} figure {f['id']}"
            if f["id"] in by_id or f["id"] in anim_ids:
                self.err(fw, "figure id is used twice in the course")
            by_id[f["id"]] = f
            anim_ids.add(f["id"])
            self.need_str(fw, f, "title")
            self.need_str(fw, f, "caption")
            self.text_links(fw, f.get("caption"))
            if f.get("kind") == "scene":
                self.check_scene(fw, f)
            elif f.get("kind") == "frames":
                fig_bytes += self.check_frames(fw, f)
            else:
                self.err(fw, "'kind' must be scene or frames")
        body = L.get("body")
        if not isinstance(body, list) or not body:
            self.err(w, "'body' must be a non-empty list")
            body = []
        placed = []
        for i, b in enumerate(body):
            bw = f"{w} body[{i}]"
            if not isinstance(b, dict) or not (set(b) & BLOCK_KEYS):
                self.err(bw, "a block is one of md, h, callout, code, anim")
                continue
            if "anim" in b:
                placed.append(b["anim"])
                if b["anim"] not in by_id:
                    self.err(bw, f"figure '{b['anim']}' is not in anims")
            elif "callout" in b:
                if b["callout"] not in ("note", "warn", "aside"):
                    self.err(bw, "callout must be note, warn or aside")
                self.need_str(bw, b, "md")
                self.text_links(bw, b.get("md"))
            elif "md" in b:
                self.need_str(bw, b, "md")
                self.text_links(bw, b["md"])
            elif "h" in b:
                self.need_str(bw, b, "h")
            elif "code" in b:
                self.need_str(bw, b, "code")
        if not placed:
            self.err(w, "the body places no figure")
        for fid in by_id:
            if placed.count(fid) != 1:
                self.err(w, f"figure '{fid}' is placed {placed.count(fid)} times")
        words = sum(len(str(b.get("md", "")).split()) for b in body if isinstance(b, dict))
        if words < 150:
            self.err(w, f"the body has only {words} words")
        # exercises
        for i, x in enumerate(L.get("exercises") or []):
            xw = f"{w} exercise {i + 1}"
            if not isinstance(x, dict):
                self.err(xw, "an exercise is an object")
                continue
            self.need_str(xw, x, "q")
            self.need_str(xw, x, "solution")
            for k in ("q", "hint", "solution"):
                self.text_links(xw, x.get(k))
            a = x.get("answer")
            if not isinstance(a, dict) or (("num" in a) == ("text" in a)):
                self.err(xw, "answer must be {num, tol?, abs?} or {text: [...]}")
            elif "num" in a:
                if not isinstance(a["num"], (int, float)) or isinstance(a["num"], bool) or not math.isfinite(a["num"]):
                    self.err(xw, "answer.num must be a finite number")
                for k in ("tol", "abs"):
                    if k in a and (not isinstance(a[k], (int, float)) or a[k] < 0):
                        self.err(xw, f"answer.{k} must be a non-negative number")
                if not judge(a, fmt(a.get("num", 0))):
                    self.err(xw, "the answer does not accept its own value")
                if judge(a, fmt(a.get("num", 0) * 1.5 + 1)):
                    self.err(xw, "the answer accepts a clearly wrong value")
            else:
                if not isinstance(a["text"], list) or not a["text"] or any(not isinstance(t, str) or not t.strip() for t in a["text"]):
                    self.err(xw, "answer.text must be a non-empty list of strings")
        if not isinstance(L.get("exercises", []), list):
            self.err(w, "'exercises' must be a list")
        # quiz
        qs = L.get("quiz")
        if not isinstance(qs, list) or not qs:
            self.err(w, "'quiz' must be a non-empty list")
            qs = []
        for i, q in enumerate(qs):
            qw = f"{w} question {i + 1}"
            if not isinstance(q, dict):
                self.err(qw, "a question is an object")
                continue
            self.need_str(qw, q, "q")
            self.text_links(qw, q.get("q"))
            opts = q.get("options")
            if not isinstance(opts, list) or len(opts) < 2:
                self.err(qw, "a question needs at least two options")
                continue
            right = sum(1 for o in opts if isinstance(o, dict) and o.get("right") is True)
            if right != 1:
                self.err(qw, f"exactly one option must be right (found {right})")
            for o in opts:
                if not isinstance(o, dict) or not isinstance(o.get("label"), str) or not isinstance(o.get("why"), str) or not o["why"].strip():
                    self.err(qw, "every option needs a label and a why")
                else:
                    self.text_links(qw, o["label"])
                    self.text_links(qw, o["why"])
        # readings
        for i, r in enumerate(L.get("readings") or []):
            rw = f"{w} reading {i + 1}"
            if not isinstance(r, dict) or not isinstance(r.get("title"), str):
                self.err(rw, "a reading needs a title")
                continue
            if r.get("url") is not None and not re.match(r"^https?://", str(r["url"])):
                self.err(rw, "url must be http(s)")
        if not L.get("readings"):
            self.err(w, "'readings' must not be empty")
        src = L.get("source")
        if not isinstance(src, dict) or not isinstance(src.get("from"), str):
            self.err(w, "'source' must be {from, ...}")
        return fig_bytes


def fmt(v):
    return repr(float(v))


def parse_num(v):
    t = re.sub(r"\s+", "", str(v).strip().replace(",", ""))
    m = re.fullmatch(r"([-+]?\d*\.?\d+(?:e[-+]?\d+)?)([kmgtb%]?)", t, re.I)
    if not m:
        return float("nan")
    mult = {"k": 1e3, "m": 1e6, "g": 1e9, "b": 1e9, "t": 1e12, "%": 1}.get(m.group(2).lower(), 1)
    return float(m.group(1)) * mult


def judge(a, v):
    x = parse_num(v)
    if not math.isfinite(x):
        return False
    tol = a.get("tol", 0.02)
    return abs(x - a["num"]) <= max(abs(a["num"]) * tol, a.get("abs", 1e-9))


def main():
    args = sys.argv[1:]
    if "-h" in args or "--help" in args:
        print(__doc__)
        return 0
    base = os.path.join(ROOT, args[args.index("--dir") + 1]) if "--dir" in args else os.path.join(ROOT, "learn")
    c = Checker(base, "-v" in args)
    def load(rel):
        try:
            with open(os.path.join(base, rel), encoding="utf-8") as f:
                return json.load(f)
        except (OSError, ValueError) as e:
            c.err(rel, f"cannot be read: {e}")
            return None
    course = load("course.json") or {}
    gloss = load("glossary.json") or {}
    if course.get("schema") != SCHEMA:
        c.err("course.json", f"schema must be '{SCHEMA}'")
    if gloss.get("schema") != SCHEMA:
        c.err("glossary.json", f"schema must be '{SCHEMA}'")
    terms = gloss.get("terms") if isinstance(gloss.get("terms"), dict) else {}
    files = sorted(f[:-5] for f in os.listdir(os.path.join(base, "lessons")) if f.endswith(".json")) if os.path.isdir(os.path.join(base, "lessons")) else []
    only = args[args.index("--only") + 1].split(",") if "--only" in args else None
    if only:
        import glob
        for extra in sorted(glob.glob(os.path.join(ROOT, "tools", "learn", "glossary_n*.json"))):
            terms = dict(terms, **json.load(open(extra, encoding="utf-8")).get("terms", {}))
        known = files + [x for t in (course.get("tracks") or []) for x in t.get("lessons", [])] + PORTED
        c.problems = [p for p in c.problems if not p.startswith(("course.json", "glossary.json"))]
        anim_ids, n = set(), 0
        for lid in only:
            L = load(f"lessons/{lid}.json")
            if L is not None:
                c.check_lesson(lid, L, known, anim_ids)
                n += 1
        for where, kind, key in c.links:
            if kind == "term" and key not in terms:
                c.err(where, f"glossary term '{key}' does not exist")
            if kind == "lesson" and key not in known:
                c.err(where, f"lesson '{key}' does not exist")
        print("\n".join(c.problems) or f"learn_check --only: ok — {n} lessons")
        return 1 if c.problems else 0
    listed, track_of = [], {}
    tracks = course.get("tracks") if isinstance(course.get("tracks"), list) else []
    if not tracks:
        c.err("course.json", "'tracks' must be a non-empty list")
    track_ids = set()
    for t in tracks:
        if not isinstance(t, dict) or not isinstance(t.get("id"), str):
            c.err("course.json", "a track needs an id")
            continue
        tw = f"course.json track {t['id']}"
        if t["id"] in track_ids:
            c.err(tw, "track id is used twice")
        track_ids.add(t["id"])
        c.need_str(tw, t, "title")
        c.need_str(tw, t, "blurb")
        c.check_tone(tw, t.get("tone"))
        for lid in c.need_list(tw, t, "lessons", 1):
            listed.append(lid)
            track_of[lid] = t["id"]
            if lid not in files:
                c.err(tw, f"lesson '{lid}' has no file")
    for p in course.get("paths") or []:
        for tid in p.get("tracks", []):
            if tid not in track_ids:
                c.err(f"course.json path {p.get('id')}", f"track '{tid}' does not exist")
    for lid in set(listed):
        if listed.count(lid) > 1:
            c.err("course.json", f"lesson '{lid}' is listed {listed.count(lid)} times")
    for lid in files:
        if lid not in listed:
            c.err("course.json", f"lesson '{lid}' is not listed in any track")
    anim_ids, fig_bytes, nfig = set(), 0, {"frames": 0, "scene": 0}
    for lid in files:
        L = load(f"lessons/{lid}.json")
        if L is None:
            continue
        if lid in track_of and L.get("track") != track_of[lid]:
            c.err(f"lessons/{lid}.json", f"track '{L.get('track')}' but listed under '{track_of[lid]}'")
        fig_bytes += c.check_lesson(lid, L, files, anim_ids)
        for f in L.get("anims") or []:
            if isinstance(f, dict) and f.get("kind") in nfig:
                nfig[f["kind"]] += 1
    for k, t in terms.items():
        if not isinstance(t, dict) or not isinstance(t.get("term"), str) or not isinstance(t.get("short"), str):
            c.err(f"glossary.json {k}", "a term needs 'term' and 'short'")
            continue
        for s in t.get("see") or []:
            if s not in terms:
                c.err(f"glossary.json {k}", f"see '{s}' is not a term")
        if t.get("lesson") and t["lesson"] not in files:
            c.err(f"glossary.json {k}", f"lesson '{t['lesson']}' does not exist")
        c.text_links(f"glossary.json {k}", t.get("body"))
        c.text_links(f"glossary.json {k}", t.get("short"))
    for where, kind, key in c.links:
        if kind == "term" and key not in terms:
            c.err(where, f"glossary term '{key}' does not exist")
        if kind == "lesson" and key not in files:
            c.err(where, f"lesson '{key}' does not exist")
    total = 0
    for dp, _, fs in os.walk(os.path.join(base, "figures")):
        total += sum(os.path.getsize(os.path.join(dp, f)) for f in fs)
    if c.problems:
        print("\n".join(c.problems))
        print(f"\nlearn_check: {len(c.problems)} problem(s)")
        return 1
    print(f"learn_check: ok — {len(files)} lessons in {len(track_ids)} tracks, {nfig['frames']} captured figures, "
          f"{nfig['scene']} scenes, {len(terms)} glossary terms, figures {total / 1e6:.1f} MB")
    return 0


if __name__ == "__main__":
    sys.exit(main())
