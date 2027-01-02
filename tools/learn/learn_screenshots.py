#!/usr/bin/env python3
"""Screenshots of the Learn page (Phase 43) from tools/learn/dev_server.py, in headless Chrome over the DevTools protocol.

Writes docs/shared/screenshots/learn_{course,frames,scene,quiz,dark}.png and prints any console errors.
Usage: python3 tools/learn/dev_server.py &   then   python3 tools/learn/learn_screenshots.py [--base http://127.0.0.1:8095]
"""
import base64, json, os, shutil, subprocess, sys, tempfile, time, urllib.request

import websocket

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(ROOT, "docs", "shared", "screenshots")
CHROME = os.environ.get("CHROME", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
PORT, W, H = 9343, 1360, 900


class Tab:
    def __init__(self, url):
        self.ws = websocket.create_connection(url, timeout=60, suppress_origin=True)
        self.n, self.console = 0, []

    def call(self, method, **params):
        self.n += 1
        self.ws.send(json.dumps({"id": self.n, "method": method, "params": params}))
        while True:
            m = json.loads(self.ws.recv())
            if m.get("method") == "Runtime.exceptionThrown":
                self.console.append(m["params"]["exceptionDetails"].get("exception", {}).get("description", "exception"))
            if m.get("method") == "Runtime.consoleAPICalled" and m["params"]["type"] in ("error", "warning"):
                self.console.append(" ".join(str(a.get("value", a.get("description", ""))) for a in m["params"]["args"]))
            if m.get("id") == self.n:
                if "error" in m:
                    raise RuntimeError(f"{method}: {m['error']}")
                return m.get("result", {})

    def js(self, expr):
        r = self.call("Runtime.evaluate", expression=expr, awaitPromise=True, returnByValue=True)
        return r.get("result", {}).get("value")

    def wait(self, expr, timeout=20):
        t = time.time()
        while time.time() - t < timeout:
            if self.js(expr):
                return True
            time.sleep(0.25)
        return False

    def shot(self, name):
        data = self.call("Page.captureScreenshot", format="png")["data"]
        open(os.path.join(OUT, name + ".png"), "wb").write(base64.b64decode(data))
        print("wrote", f"docs/shared/screenshots/{name}.png")


def main():
    a = sys.argv[1:]
    base = a[a.index("--base") + 1] if "--base" in a else "http://127.0.0.1:8095"
    os.makedirs(OUT, exist_ok=True)
    prof = tempfile.mkdtemp(prefix="nafs-learn-shots-")
    chrome = subprocess.Popen([CHROME, "--headless=new", *(["--no-sandbox"] if os.geteuid() == 0 else []), f"--remote-debugging-port={PORT}", f"--user-data-dir={prof}", "--no-first-run",
                               "--hide-scrollbars", f"--window-size={W},{H}", "about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(100):
            try:
                page = next(t for t in json.load(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/json")) if t["type"] == "page")
                break
            except Exception:
                time.sleep(0.2)
        tab = Tab(page["webSocketDebuggerUrl"])
        for d in ("Page", "Runtime"):
            tab.call(f"{d}.enable")
        tab.call("Emulation.setDeviceMetricsOverride", width=W, height=H, deviceScaleFactor=1, mobile=False)
        tab.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-color-scheme", "value": "light"}])

        def go(url, ready):
            tab.call("Page.navigate", url=url)
            tab.wait("document.readyState === 'complete'")
            tab.wait(ready)
            time.sleep(1.0)

        def scroll_to(sel, off=70):
            tab.js(f"(() => {{ const e = document.querySelector({json.dumps(sel)}); const v = document.getElementById('view'); v.scrollTop = e.getBoundingClientRect().top - v.getBoundingClientRect().top + v.scrollTop - {off}; return true; }})()")
            time.sleep(0.8)

        # Course map, with a little progress so the rings and Continue show.
        for lid, p in (("a1", {"seen": True, "done": True}), ("a2", {"seen": True, "done": True}), ("a4", {"seen": True, "done": False, "quiz": {"0": 0}}), ("n1", {"seen": True, "done": True})):
            urllib.request.urlopen(urllib.request.Request(f"{base}/v1/learn/progress/{lid}", data=json.dumps(dict(p, updated_at="2026-12-20T10:00:00Z")).encode(), method="PUT", headers={"Content-Type": "application/json"}))
        go(f"{base}/#/learn", "!!document.querySelector('.l-card')")
        tab.shot("learn_course")
        # A ported lesson with a captured frame figure (a stepper), on its third step.
        go(f"{base}/#/learn/a4", "!!document.querySelector('.l-frames-box img.on')")
        scroll_to('[data-fig="a4-chain"]')
        tab.js("document.querySelector('[data-fig=\"a4-chain\"] .l-step[data-i=\"2\"]').click()")
        time.sleep(1.0)
        tab.shot("learn_frames")
        # A Track N lesson with a scene, stopped part-way through.
        go(f"{base}/#/learn/n4", "!!document.querySelector('.l-scene svg *')")
        scroll_to('.l-scene')
        tab.js("(() => { const f = document.querySelector('.l-scene').closest('.l-fig'); f.querySelector('.l-step[data-i=\"2\"]').click(); return true; })()")
        time.sleep(1.4)
        tab.js("(() => { const f = document.querySelector('.l-scene').closest('.l-fig'); f.querySelector('.l-tx-play').click(); return true; })()")
        time.sleep(1.9)  # into the last step's tween: the bars are growing
        tab.js("(() => { const f = document.querySelector('.l-scene').closest('.l-fig'); f.querySelector('.l-tx-play').click(); return true; })()")
        tab.shot("learn_scene")
        # The quiz, answered (one wrong pick, then the right one on the second question).
        go(f"{base}/#/learn/n2", "!!document.querySelector('.l-q-opt')")
        tab.js("""(() => { const qs = document.querySelectorAll('.l-q'); const L = qs[0]; const opts = [...L.querySelectorAll('.l-q-opt')];
          opts.find(o => o.dataset.i !== '0').click(); const o2 = [...qs[1].querySelectorAll('.l-q-opt')].find(o => o.dataset.i === '0'); o2.click(); return true; })()""")
        scroll_to('.l-quiz')
        tab.shot("learn_quiz")
        # Dark theme, a ported lesson with a slider figure and its variants.
        go(f"{base}/?theme=dark#/learn/e4", "!!document.querySelector('.l-frames-box img.on')")
        scroll_to('[data-fig="e4-spec"]')
        tab.js("(() => { const b = document.querySelectorAll('[data-fig=\"e4-spec\"] .l-ctl button')[1]; b && b.click(); return true; })()")
        time.sleep(0.8)
        tab.shot("learn_dark")
        if tab.console:
            print("console:\n  " + "\n  ".join(tab.console[:20]))
    finally:
        chrome.terminate()
        shutil.rmtree(prof, ignore_errors=True)


if __name__ == "__main__":
    main()
