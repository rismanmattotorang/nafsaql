#!/usr/bin/env python3
"""Render the introduction film (film.html) to numbered pictures, one per frame, with a headless Chrome.

The film is a web page whose every property is set from a time t. For frame i this script asks the page for
t = i * 1000 / fps, waits until the browser has drawn it, and saves a screenshot. Frames that already exist are
skipped, so a render that was stopped can be started again. A frame identical to the one before it (a hold) is
linked instead of photographed again. If the film's sources changed since the frames were made, the frames are
thrown away first.

Usage: python3 render.py [--scale 1] [--fps 30] [--from S] [--to S] [--out DIR] [--assets DIR]
       --scale 0.5 --fps 10 makes a quick draft (960x540).
       --assets DIR also writes the poster picture, the captions (WebVTT) and the social card there.
Needs Google Chrome and the websocket-client package. It serves the repository on a local port; nothing else.
"""
import base64, functools, hashlib, http.server, json, os, shutil, socket, subprocess, sys, tempfile, threading, time, urllib.request

import websocket

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
CHROME = os.environ.get("CHROME", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
SOURCES = ["film.html", "film.js"]
W, H = 1920, 1080


def opt(name, default=None):
    a = sys.argv[1:]
    return a[a.index(name) + 1] if name in a else default


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a):
        pass


class Tab:
    def __init__(self, ws_url):
        self.ws = websocket.create_connection(ws_url, timeout=600, suppress_origin=True)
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
            d = r["exceptionDetails"]
            raise RuntimeError(d.get("exception", {}).get("description") or d.get("text", "script error"))
        return r.get("result", {}).get("value")

    def shot(self, w, h, scale=1.0, fmt="jpeg", quality=93):
        p = dict(format=fmt, clip={"x": 0, "y": 0, "width": w, "height": h, "scale": scale}, captureBeyondViewport=False)
        if fmt == "jpeg":
            p["quality"] = quality
        return base64.b64decode(self.call("Page.captureScreenshot", **p)["data"])


def stamp():
    h = hashlib.sha256()
    for f in SOURCES:
        h.update(open(os.path.join(HERE, f), "rb").read())
    # the pictures the film shows, by name, size and time of change
    js = open(os.path.join(HERE, "film.js"), encoding="utf-8").read()
    import re
    for name in sorted(set(re.findall(r'"([\w.-]+\.(?:png|ans))"', js))):
        for d in ("site/assets/img", "docs/shared/tui"):
            p = os.path.join(REPO, d, name)
            if os.path.isfile(p):
                st = os.stat(p)
                h.update(f"{name}:{st.st_size}:{int(st.st_mtime)}".encode())
    return h.hexdigest()[:16]


def write(path, data):
    tmp = path + ".part"
    with open(tmp, "wb") as f:
        f.write(data)
    os.replace(tmp, path)


def main():
    if "-h" in sys.argv or "--help" in sys.argv:
        print(__doc__)
        return 0
    scale, fps = float(opt("--scale", "1")), int(opt("--fps", "30"))
    out = opt("--out") or os.path.join(HERE, "out", f"frames-{int(W * scale)}x{int(H * scale)}-{fps}fps")
    assets = opt("--assets")
    os.makedirs(out, exist_ok=True)
    mark, now = os.path.join(out, ".stamp"), stamp()
    if os.path.isfile(mark) and open(mark).read().strip() != now:
        print("the film changed since these frames were made: starting again", flush=True)
        shutil.rmtree(out)
        os.makedirs(out)
    open(mark, "w").write(now)

    port = free_port()
    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", port), functools.partial(Quiet, directory=REPO))
    httpd.handle_error = lambda *a: None
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    dport, profile = free_port(), tempfile.mkdtemp(prefix="intro-video-")
    proc = subprocess.Popen(
        [CHROME, "--headless=new", *(["--no-sandbox"] if os.geteuid() == 0 else []), f"--remote-debugging-port={dport}", f"--user-data-dir={profile}", "--no-first-run",
         "--no-default-browser-check", "--disable-extensions", "--hide-scrollbars", "--mute-audio",
         "--force-color-profile=srgb", "--force-device-scale-factor=1", f"--window-size={W},{H}", "about:blank"],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    tab = None
    try:
        for _ in range(600):
            try:
                tabs = json.load(urllib.request.urlopen(f"http://127.0.0.1:{dport}/json", timeout=2))
                page = [t for t in tabs if t.get("type") == "page"]
                if page:
                    tab = Tab(page[0]["webSocketDebuggerUrl"])
                    break
            except Exception:
                pass
            time.sleep(0.5)
        if tab is None:
            raise SystemExit("Chrome did not start")
        tab.call("Page.enable")
        tab.call("Emulation.setDeviceMetricsOverride", width=W, height=H, deviceScaleFactor=1, mobile=False)
        base = f"http://127.0.0.1:{port}/tools/intro-video/"
        tab.call("Page.navigate", url=base + "film.html")
        for _ in range(600):
            try:
                if tab.js("typeof FILM === 'object'"):
                    break
            except RuntimeError:
                pass
            time.sleep(0.5)
        tab.js("FILM.ready")
        duration = tab.js("FILM.duration")
        first = int(float(opt("--from", "0")) * fps)
        last = min(int(float(opt("--to", str(duration / 1000))) * fps), int(duration * fps / 1000))
        made = linked = kept = 0
        prev_sig, prev_file, t0 = None, None, time.time()
        for i in range(first, last):
            path = os.path.join(out, f"{i:05d}.jpg")
            t = i * 1000.0 / fps
            if os.path.isfile(path):
                kept += 1
                prev_sig, prev_file = None, path
                continue
            if prev_sig is None and prev_file is not None:
                prev_sig = tab.js(f"FILM.seek({(i - 1) * 1000.0 / fps})")
            sig = tab.js(f"FILM.seek({t})")
            if sig == prev_sig and prev_file:
                try:
                    os.link(prev_file, path)
                except OSError:
                    shutil.copyfile(prev_file, path)
                linked += 1
            else:
                tab.js(f"FILM.frame({t})")
                write(path, tab.shot(W, H, scale))
                made += 1
            prev_sig, prev_file = sig, path
            if (made + linked) % 50 == 0:
                done = i - first + 1
                rate = (time.time() - t0) / max(1, made + linked)
                print(f"frame {i + 1}/{last}: {made} drawn, {linked} holds, {kept} kept, {rate:.2f} s a frame, "
                      f"about {rate * (last - first - done) / 60:.0f} min left", flush=True)
        print(f"frames {first}..{last - 1} in {out}: {made} drawn, {linked} holds, {kept} already there, "
              f"{time.time() - t0:.0f} s", flush=True)
        if assets:
            os.makedirs(assets, exist_ok=True)
            tab.js("FILM.frame(FILM.posterAt)")
            write(os.path.join(assets, "intro-poster.jpg"), tab.shot(W, H, 1.0, quality=88))
            open(os.path.join(assets, "intro.en.vtt"), "w", encoding="utf-8").write(tab.js("FILM.vtt()"))
            # the social card: its own small page, brand graphics and words only
            tab.call("Emulation.setDeviceMetricsOverride", width=1200, height=630, deviceScaleFactor=1, mobile=False)
            tab.call("Page.navigate", url=base + "card.html")
            time.sleep(2.5)
            tab.js("document.fonts.ready.then(() => true)")
            card = os.path.join(REPO, "site", "assets", "img", "social-card.png")
            write(card, tab.shot(1200, 630, 1.0, fmt="png"))
            print(f"poster, captions and social card written", flush=True)
    finally:
        try:
            if tab:
                tab.call("Browser.close")
        except Exception:
            pass
        try:
            proc.wait(timeout=20)
        except Exception:
            proc.terminate()
        shutil.rmtree(profile, ignore_errors=True)
        httpd.shutdown()
    return 0


if __name__ == "__main__":
    sys.exit(main())
