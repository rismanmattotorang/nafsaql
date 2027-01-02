#!/usr/bin/env python3
"""Capture the figures of the ported Smiley lessons as WebP frame sequences (Learn module, Phase 43).

Smiley's figures are imperative Canvas 2D code. Rather than redraw them, this script photographs Smiley's own drawing
code: it serves tools/learn/harness/ (our page) plus Smiley's ui/ files on 127.0.0.1, drives a headless Google Chrome
over the DevTools protocol, mounts one figure at a time with Smiley's Viz.stage in the light theme, moves it to each
step (steppers), to keyframes of its timeline (timed figures) or to 2-4 control settings (slider figures), and saves
the figure body as WebP (quality 80, 2x density, 720 CSS px wide) under learn/figures/<anim-id>/. It writes
tools/learn/figures_manifest.json, which tools/learn/convert_smiley.mjs turns into "kind": "frames" figures.

Usage: python3 tools/learn/capture_figures.py [--only a1-dot,c2-qkv] [--quality 80] [--keep]
  then: node tools/learn/convert_smiley.mjs
--only re-captures those figures and keeps the rest of the manifest. Needs Google Chrome, node and websocket-client.
Nothing is fetched from another host; the page only loads files from this checkout.
"""
import base64, functools, http.server, json, math, os, shutil, subprocess, sys, tempfile, threading, time, urllib.request

import websocket

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
HARNESS = os.path.join(ROOT, "tools", "learn", "harness")
SMILEY_UI = os.path.join(ROOT, "third_party", "smiley-learn", "smiley", "ui")
OUT = os.path.join(ROOT, "learn", "figures")
MANIFEST = os.path.join(ROOT, "tools", "learn", "figures_manifest.json")
CHROME = os.environ.get("CHROME", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
HTTP_PORT, CDP_PORT = 8097, 9341
WIDTH = 720

# Keyframes of a timed figure, as fractions of its timeline.
TIME_KEYS = [0.12, 0.36, 0.6, 0.84, 1.0]
TIME_KEYS_LOOP = [0.06, 0.28, 0.5, 0.72, 0.94]

# Where the generic choice of frames or settings would not show what the lesson is about. Keys:
#   vary: control key to vary; values: its settings (otherwise picked from the control's range or options)
#   presses: [[button label, variant label], ...] variants made by pressing a preset button
#   train: [button, [seconds, ...]] press once, then photograph after each wait (a live simulation)
#   repeat: [button, [presses, ...], unit] photograph after each cumulative number of presses
#   still: true  photograph one frame only
PLAN = {
    "a1-space": {"presses": [["Rotation", "a rotation"], ["Flatten", "a flattening"]]},
    "a2-layer": {"vary": "k", "values": [1, 2, 6]},
    "a7-gap": {"train": ["Train", [0, 2.5, 8]]},
    "b2-train": {"train": ["Train", [0, 4, 12]]},
    "d1-train": {"train": ["Train", [0, 15, 45]]},
    "d8-distil": {"train": ["Train both", [0, 3, 9]]},
    "r1-grid": {"vary": "k", "values": [1, 20, 60]},
    "r2-qlearn": {"repeat": ["Run 50 episodes", [0, 1, 4], "episodes", 50]},
    "d3-lora": {"vary": "rank", "values": [1, 16]},
    "d5-ppo": {"vary": "beta", "values": [0]},
    "s1-cost": {"vary": "gpu", "values": ["A100", "B200"]},
    "s4-plan": {"vary": "sched", "values": ["gpipe"]},
    "s6-fit": {"presses": [["Two smallest budgets", "two smallest budgets"], ["Two largest budgets", "two largest budgets"]]},
    "e1-quant": {"vary": "bits", "values": [2, 3, 8]},
    "p3-rag": {"vary": "method", "values": ["bm25", "dense"]},
    "g9-draft": {"vary": "acc", "values": [0.5]},
}


class Handler(http.server.SimpleHTTPRequestHandler):
    """The harness at /, Smiley's ui/ files under /css /js /vendor /assets. Nothing else."""

    def translate_path(self, path):
        p = path.split("?", 1)[0].split("#", 1)[0]
        parts = [x for x in p.split("/") if x and x not in (".", "..")]
        if parts and parts[0] in ("css", "js", "vendor", "assets"):
            return os.path.join(SMILEY_UI, *parts)
        return os.path.join(HARNESS, *(parts or ["index.html"]))

    def log_message(self, *a):
        pass

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()


Handler.extensions_map = dict(http.server.SimpleHTTPRequestHandler.extensions_map, **{".js": "text/javascript", ".wasm": "application/wasm"})


class Tab:
    def __init__(self, ws_url):
        self.ws = websocket.create_connection(ws_url, timeout=120, suppress_origin=True)
        self.n = 0

    def call(self, method, **params):
        self.n += 1
        self.ws.send(json.dumps({"id": self.n, "method": method, "params": params}))
        while True:
            m = json.loads(self.ws.recv())
            if m.get("id") == self.n:
                if "error" in m:
                    raise RuntimeError(f"{method}: {m['error']}")
                return m.get("result", {})

    def js(self, expr):
        r = self.call("Runtime.evaluate", expression=expr, awaitPromise=True, returnByValue=True)
        if r.get("exceptionDetails"):
            raise RuntimeError(r["exceptionDetails"].get("exception", {}).get("description", "js error"))
        return r.get("result", {}).get("value")


def fmt(v):
    if isinstance(v, bool):
        return "on" if v else "off"
    if isinstance(v, (int, float)):
        if float(v).is_integer():
            return str(int(v))
        return f"{v:.3g}"
    return str(v)


def pick_values(c, n):
    """Up to n settings of control c other than its default."""
    d = c.get("value")
    if c["type"] in ("seg", "select"):
        return [o["value"] for o in c.get("options") or [] if o["value"] != d and o["value"] != ""][:n]
    if c["type"] == "check":
        return [not d]
    if c["type"] == "range":
        lo, hi, st = float(c["min"]), float(c["max"]), c.get("step")
        cand = [lo + 0.12 * (hi - lo), hi - 0.12 * (hi - lo)]
        out = []
        for x in cand:
            if isinstance(st, (int, float)) and st > 0:
                x = round(round((x - lo) / st) * st + lo, 10)
            else:
                x = float(f"{x:.3g}")
            if d is None or abs(x - float(d)) > 1e-9 * max(1, abs(hi - lo)):
                if x not in out:
                    out.append(x)
        return out[:n]
    return []


def opt_label(c, v):
    for o in c.get("options") or []:
        if o["value"] == v:
            return o["label"]
    return fmt(v)


def plan_for(s):
    p = PLAN.get(s["id"], {})
    if p.get("train"):
        return "time", None, []
    if s["steps"]:
        mode = "steps"
    elif s["transport"]:
        mode = "time"
    else:
        mode = "still"
    if p.get("still") or p.get("repeat"):
        return mode, None, []
    if p.get("presses"):
        return mode, {"label": "preset", "default": "as first shown"}, [("press", b, lab) for b, lab in p["presses"]]
    ctrls = [c for c in s["controls"] if c["type"] in ("seg", "select", "range", "check")]
    c = None
    if p.get("vary"):
        c = next(x for x in ctrls if x["key"] == p["vary"])
    else:
        for kind in (("seg", "select"), ("range",), ("check",)) if mode == "still" else (("seg", "select"), ("check",)):
            c = next((x for x in ctrls if x["type"] in kind), None)
            if c:
                break
    if not c:
        return mode, None, []
    n = 3 if mode == "still" else 1
    vals = p.get("values") or pick_values(c, n)
    if not vals:
        return mode, None, []
    head = {"label": c["label"], "default": opt_label(c, c.get("value")) if c["type"] != "check" else fmt(c.get("value"))}
    return mode, head, [("set", c["key"], v, opt_label(c, v) if c["type"] != "check" else fmt(v)) for v in vals]


def main():
    args = sys.argv[1:]
    if "-h" in args or "--help" in args:
        print(__doc__)
        return 0
    only = set(args[args.index("--only") + 1].split(",")) if "--only" in args else None
    quality = int(args[args.index("--quality") + 1]) if "--quality" in args else 80
    specs_file = os.path.join(tempfile.mkdtemp(prefix="nafs-learn-"), "figs.json")
    subprocess.run(["node", os.path.join(ROOT, "tools", "learn", "convert_smiley.mjs"), "--dump-figs", specs_file], check=True)
    specs = json.load(open(specs_file))
    manifest = json.load(open(MANIFEST)) if os.path.isfile(MANIFEST) else {}

    srv = http.server.ThreadingHTTPServer(("127.0.0.1", HTTP_PORT), Handler)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    prof = tempfile.mkdtemp(prefix="nafs-learn-chrome-")
    chrome = subprocess.Popen([CHROME, "--headless=new", *(["--no-sandbox"] if os.geteuid() == 0 else []), f"--remote-debugging-port={CDP_PORT}", f"--user-data-dir={prof}",
                               "--no-first-run", "--no-default-browser-check", "--hide-scrollbars", "--window-size=900,1200",
                               "--disable-background-timer-throttling", "--disable-renderer-backgrounding", "about:blank"],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    failed = []
    try:
        page = None
        for _ in range(100):
            try:
                tabs = json.load(urllib.request.urlopen(f"http://127.0.0.1:{CDP_PORT}/json"))
                page = next(t for t in tabs if t["type"] == "page")
                break
            except Exception:
                time.sleep(0.2)
        tab = Tab(page["webSocketDebuggerUrl"])
        tab.call("Page.enable")
        tab.call("Runtime.enable")
        tab.call("Emulation.setDeviceMetricsOverride", width=900, height=1200, deviceScaleFactor=2, mobile=False)
        tab.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-reduced-motion", "value": "no-preference"}, {"name": "prefers-color-scheme", "value": "light"}])
        tab.call("Page.navigate", url=f"http://127.0.0.1:{HTTP_PORT}/index.html")
        for _ in range(100):
            if tab.js("document.readyState === 'complete' && !!window.H"):
                break
            time.sleep(0.2)
        time.sleep(1.0)

        def mount(fid):
            r = tab.js(f"H.mount({json.dumps(fid)})")
            if not r or not r.get("ok"):
                raise RuntimeError((r or {}).get("err", "mount failed"))
            for _ in range(150):  # the micro-model and the model catalogue arrive by fetch
                if not tab.js("H.busy()"):
                    break
                time.sleep(0.2)
            time.sleep(0.5)

        def shot(fid, name):
            rc = tab.js("H.rect()")
            h = max(60, math.ceil(rc["h"]))
            tab.call("Emulation.setDeviceMetricsOverride", width=900, height=max(1200, h + 40), deviceScaleFactor=2, mobile=False)
            time.sleep(0.15)
            rc = tab.js("H.rect()")
            data = tab.call("Page.captureScreenshot", format="webp", quality=quality, captureBeyondViewport=True,
                            clip={"x": rc["x"], "y": rc["y"], "width": WIDTH, "height": math.ceil(rc["h"]), "scale": 1})["data"]
            os.makedirs(os.path.join(OUT, fid), exist_ok=True)
            with open(os.path.join(OUT, fid, name), "wb") as f:
                f.write(base64.b64decode(data))
            return [WIDTH, math.ceil(rc["h"])], f"{fid}/{name}"

        def frames_for(s, mode, prefix, setup=None):
            """Photograph one sequence; `setup` runs after mount (a control setting or a preset)."""
            fid = s["id"]
            mount(fid)
            if setup:
                setup()
            out, size = [], None
            p = PLAN.get(fid, {})
            if p.get("train"):
                btn, waits = p["train"]
                tab.js("H.seek(1)")
                t0 = None
                for k, w in enumerate(waits):
                    if w > 0 and t0 is None:
                        tab.js(f"H.press({json.dumps(btn)})")
                        tab.js("H.play()")  # the simulation advances in the stage's frame loop
                        t0 = time.time()
                    if t0 is not None:
                        time.sleep(max(0.0, t0 + w - time.time()))
                    size, src = shot(fid, f"{prefix}{k}.webp")
                    out.append({"src": src, "label": "before training" if w == 0 else f"after {fmt(w)} s of training"})
                tab.js(f"H.press({json.dumps(btn)})")  # stop the run
                tab.js("H.pause()")
                return out, size
            if p.get("repeat"):
                btn, counts, unit, per = p["repeat"]
                tab.js("H.seek(1)")
                done = 0
                for k, n in enumerate(counts):
                    while done < n:
                        tab.js(f"H.press({json.dumps(btn)})")
                        done += 1
                        time.sleep(0.4)
                    tab.js("H.seek(1)")
                    size, src = shot(fid, f"{prefix}{k}.webp")
                    out.append({"src": src, "label": f"{n * per} {unit}"})
                return out, size
            if mode == "steps":
                for k, st in enumerate(s["steps"]):
                    tab.js(f"H.step({k})")
                    size, src = shot(fid, f"{prefix}{k}.webp")
                    fr = {"src": src, "label": st["label"]}
                    if st.get("caption"):
                        fr["caption"] = st["caption"]
                    out.append(fr)
            elif mode == "time":
                keys = TIME_KEYS_LOOP if s["loop"] else TIME_KEYS
                for k, t in enumerate(keys):
                    tab.js(f"H.seek({t})")
                    size, src = shot(fid, f"{prefix}{k}.webp")
                    out.append({"src": src, "label": f"{t * s['duration']:.1f} s"})
            else:
                tab.js("H.seek(1)")
                size, src = shot(fid, f"{prefix}0.webp")
                out.append({"src": src, "label": "as shown"})
            return out, size

        n_frames = 0
        for s in specs:
            fid = s["id"]
            if only and fid not in only:
                continue
            try:
                shutil.rmtree(os.path.join(OUT, fid), ignore_errors=True)
                mode, head, alts = plan_for(s)
                frames, size = frames_for(s, mode, "")
                ink = tab.js("H.ink()")
                errs = tab.js("H.errors()")
                if errs or (ink is not None and ink < 0.002):
                    raise RuntimeError(f"figure did not draw (ink {ink:.4f}) {errs or ''}")
                entry = {"lesson": s["lesson"], "title": s["title"], "size": size, "mode": mode, "loop": s["loop"],
                         "ms": 1800 if mode == "steps" else 1400 if mode == "time" else 1600, "frames": frames}
                if alts:
                    opts = []
                    for i, a in enumerate(alts, 1):
                        if a[0] == "press":
                            setup = functools.partial(lambda b: (tab.js(f"H.press({json.dumps(b)})"), time.sleep(0.6)), a[1])
                            key, lab = f"preset={a[2]}", a[2]
                        else:
                            setup = functools.partial(lambda k, v: (tab.js(f"H.set({json.dumps(k)}, {json.dumps(v)})"), time.sleep(0.4)), a[1], a[2])
                            key, lab = f"{a[1]}={fmt(a[2])}", a[3]
                        fr, sz = frames_for(s, mode, f"v{i}-", setup)
                        if sz != size:  # a variant that changes the figure's height is letterboxed by the player
                            for f in fr:
                                f["size"] = sz
                        opts.append({"key": key, "label": lab, "frames": fr})
                    entry["variants"] = dict(head, options=opts)
                manifest[fid] = entry
                n = len(frames) + sum(len(o["frames"]) for o in entry.get("variants", {}).get("options", []))
                n_frames += n
                print(f"capture: {fid:14s} {mode:5s} {n} frame(s) {size}")
            except Exception as e:  # noqa: BLE001 - report and continue with the next figure
                failed.append((fid, str(e)[:200]))
                print(f"capture: {fid} FAILED: {e}")
        with open(MANIFEST, "w") as f:
            json.dump(manifest, f, indent=1, sort_keys=True)
            f.write("\n")
    finally:
        chrome.terminate()
        try:
            chrome.wait(10)
        except subprocess.TimeoutExpired:
            chrome.kill()
        srv.shutdown()
        shutil.rmtree(prof, ignore_errors=True)
    total = sum(os.path.getsize(os.path.join(dp, f)) for dp, _, fs in os.walk(OUT) for f in fs)
    print(f"capture: {n_frames} frames this run; learn/figures holds {total / 1e6:.1f} MB")
    if failed:
        print("capture: not captured: " + "; ".join(f"{a} ({b})" for a, b in failed))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
