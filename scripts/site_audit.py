#!/usr/bin/env python3
"""Measure the static website in site/ (or any URL) with a headless Chrome, and write the numbers down.

For each page it loads the page with an empty cache and records what a visitor's browser does and sees:

  weight      requests, bytes on the wire, bytes of media (video) counted apart, requests to other hosts
  timing      first paint, first contentful paint, DOMContentLoaded, load, layout shift (from the browser's own
              performance entries; on a busy machine these are slow, so compare runs made together)
  structure   one <h1>, the landmarks (header, nav, main, footer), a skip link, images without alt text,
              images without width and height
  contrast    every visible text node against the background behind it, in the light and in the dark theme
              (WCAG 2.x: 4.5:1, or 3:1 for large text); text over a picture or gradient is counted as "not judged"
  keyboard    Tab through the page; every stop must show a focus ring
  motion      with "reduce motion" asked for, no animation may be running
  narrow      no sideways scrolling at 360 px
  no script   with JavaScript off the text, the navigation and the images are still there

It serves site/ itself on a free local port. Nothing here judges how good the design looks: that is a person's call.

Usage: python3 scripts/site_audit.py                      audit site/, write benchmarks/site/audit.json
       python3 scripts/site_audit.py --pages index.html   only some pages
       python3 scripts/site_audit.py --url https://example.org/ --out benchmarks/site/other.json
       (--url measures another site the same way; nothing is sent to it but ordinary page requests)
Needs Google Chrome and the websocket-client package. Exit code 1 when a check on site/ fails.
"""
import functools, http.server, json, os, shutil, socket, subprocess, sys, tempfile, threading, time, urllib.request
from urllib.parse import urlparse

import websocket

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SITE = os.path.join(REPO, "site")
CHROME = os.environ.get("CHROME", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
MEDIA = (".mp4", ".webm", ".m4v", ".mov", ".m3u8", ".ts", ".m4s")


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a):
        pass


class QuietServer(http.server.ThreadingHTTPServer):
    def handle_error(self, request, client_address):
        pass  # the browser drops a video request once it has the part it wants


def serve(directory):
    port = free_port()
    httpd = QuietServer(("127.0.0.1", port), functools.partial(Quiet, directory=directory))
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    return httpd, port


class Tab:
    """One Chrome tab over the DevTools protocol. Events are kept so that network traffic can be counted."""

    def __init__(self, ws_url):
        self.ws = websocket.create_connection(ws_url, timeout=600, suppress_origin=True)
        self.n = 0
        self.events = []

    def call(self, method, **params):
        if os.environ.get("SITE_AUDIT_TRACE"):
            print(f"  {time.strftime('%H:%M:%S')} {method} {str(params)[:70]}", file=sys.stderr, flush=True)
        self.n += 1
        self.ws.send(json.dumps({"id": self.n, "method": method, "params": params}))
        while True:
            m = json.loads(self.ws.recv())
            if m.get("id") == self.n:
                if "error" in m:
                    raise RuntimeError(f"{method}: {m['error']}")
                return m.get("result", {})
            if "method" in m:
                self.events.append(m)

    def pump(self, secs):
        """Read events for `secs` seconds."""
        end = time.time() + secs
        while time.time() < end:
            self.ws.settimeout(max(0.05, end - time.time()))
            try:
                m = json.loads(self.ws.recv())
                if "method" in m:
                    self.events.append(m)
            except (websocket.WebSocketTimeoutException, socket.timeout):
                break
        self.ws.settimeout(600)

    def js(self, expr):
        r = self.call("Runtime.evaluate", expression=expr, awaitPromise=True, returnByValue=True)
        if r.get("exceptionDetails"):
            d = r["exceptionDetails"]
            raise RuntimeError(d.get("exception", {}).get("description") or d.get("text", "script error"))
        return r.get("result", {}).get("value")


def start_chrome():
    port = free_port()
    profile = tempfile.mkdtemp(prefix="site-audit-")
    proc = subprocess.Popen(
        [CHROME, "--headless=new", *(["--no-sandbox"] if os.geteuid() == 0 else []), f"--remote-debugging-port={port}", f"--user-data-dir={profile}", "--no-first-run",
         "--no-default-browser-check", "--disable-extensions", "--hide-scrollbars", "--mute-audio",
         "--window-size=1366,900", "about:blank"],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(240):
        try:
            tabs = json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json", timeout=2))
            page = [t for t in tabs if t.get("type") == "page"]
            if page:
                return proc, profile, Tab(page[0]["webSocketDebuggerUrl"])
        except Exception:
            pass
        time.sleep(0.5)
    proc.terminate()
    raise SystemExit("Chrome did not start")


def site_of(host):
    """A rough 'same site' key: the last two labels (three for names like example.co.uk)."""
    parts = (host or "").split(".")
    if len(parts) >= 3 and len(parts[-1]) == 2 and len(parts[-2]) <= 3:
        return ".".join(parts[-3:])
    return ".".join(parts[-2:])


def load(tab, url, width=1366, height=900, settle=3.0, limit=90):
    """Navigate with an empty cache; return the network summary once the page has been quiet for `settle` s."""
    tab.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=width < 600)
    tab.call("Network.clearBrowserCache")
    tab.events.clear()
    t0 = time.time()
    tab.call("Page.navigate", url=url)
    last, loaded = time.time(), False
    seen = 0
    while time.time() - t0 < limit:
        tab.pump(0.5)
        if len(tab.events) != seen:
            for e in tab.events[seen:]:
                if e["method"].startswith("Network."):
                    last = time.time()
                if e["method"] == "Page.loadEventFired":
                    loaded = True
            seen = len(tab.events)
        if loaded and time.time() - last > settle:
            break
    reqs = {}
    for e in tab.events:
        m, p = e["method"], e.get("params", {})
        if m == "Network.requestWillBeSent":
            u = p["request"]["url"]
            if u.startswith(("data:", "blob:", "about:", "chrome")):
                continue
            reqs[p["requestId"]] = {"url": u, "bytes": 0, "type": p.get("type", "")}
        elif m == "Network.responseReceived" and p["requestId"] in reqs:
            reqs[p["requestId"]]["type"] = p.get("type", reqs[p["requestId"]]["type"])
            reqs[p["requestId"]]["status"] = p["response"].get("status")
        elif m == "Network.dataReceived" and p["requestId"] in reqs:
            reqs[p["requestId"]]["bytes"] += p.get("encodedDataLength", 0)
        elif m == "Network.loadingFinished" and p["requestId"] in reqs:
            reqs[p["requestId"]]["bytes"] = max(reqs[p["requestId"]]["bytes"], p.get("encodedDataLength", 0))
    here = site_of(urlparse(url).hostname)
    rows = list(reqs.values())
    is_media = lambda r: r["type"] == "Media" or urlparse(r["url"]).path.lower().endswith(MEDIA)
    third = [r for r in rows if site_of(urlparse(r["url"]).hostname) != here]
    by_type = {}
    for r in rows:
        k = "Media" if is_media(r) else (r["type"] or "Other")
        by_type.setdefault(k, [0, 0])
        by_type[k][0] += 1
        by_type[k][1] += r["bytes"]
    return {
        "requests": len(rows),
        "transfer_bytes": sum(r["bytes"] for r in rows),
        "transfer_bytes_without_media": sum(r["bytes"] for r in rows if not is_media(r)),
        "media_requests": sum(1 for r in rows if is_media(r)),
        "third_party_requests": len(third),
        "third_party_hosts": sorted({urlparse(r["url"]).hostname or "" for r in third}),
        "failed_requests": sorted({r["url"] for r in rows if (r.get("status") or 200) >= 400}),
        "by_type": {k: {"requests": v[0], "bytes": v[1]} for k, v in sorted(by_type.items())},
        "settled": loaded,
    }


TIMING = r"""(async () => {
  const paint = Object.fromEntries(performance.getEntriesByType('paint').map(e => [e.name, Math.round(e.startTime)]));
  const nav = performance.getEntriesByType('navigation')[0] || {};
  let cls = 0;
  try {
    await new Promise(res => { const o = new PerformanceObserver(l => { for (const e of l.getEntries()) if (!e.hadRecentInput) cls += e.value; });
      o.observe({type: 'layout-shift', buffered: true}); setTimeout(() => { o.disconnect(); res(); }, 300); });
  } catch (e) {}
  return {first_paint_ms: paint['first-paint'] ?? null, first_contentful_paint_ms: paint['first-contentful-paint'] ?? null,
          dom_content_loaded_ms: Math.round(nav.domContentLoadedEventEnd || 0), load_ms: Math.round(nav.loadEventEnd || 0),
          layout_shift: Math.round(cls * 10000) / 10000, dom_elements: document.getElementsByTagName('*').length};
})()"""

STRUCTURE = r"""(() => {
  const q = s => document.querySelectorAll(s).length;
  const imgs = [...document.images];
  const skip = [...document.querySelectorAll('a[href^="#"]')].slice(0, 3).some(a => /skip/i.test(a.textContent));
  return {h1: q('h1'), header: q('header, [role=banner]'), nav: q('nav, [role=navigation]'), main: q('main, [role=main]'),
          footer: q('footer, [role=contentinfo]'), skip_link: skip, lang: !!document.documentElement.lang,
          images: imgs.length, images_without_alt: imgs.filter(i => !i.hasAttribute('alt')).length,
          images_without_size: imgs.filter(i => !(i.getAttribute('width') && i.getAttribute('height'))).length,
          images_lazy: imgs.filter(i => i.loading === 'lazy').length,
          videos: q('video'), videos_with_captions: [...document.querySelectorAll('video')].filter(v => v.querySelector('track[kind=captions], track[kind=subtitles]')).length,
          videos_autoplay: q('video[autoplay]'),
          meta_description: !!document.querySelector('meta[name=description][content]'),
          open_graph: ['og:title', 'og:description', 'og:image'].every(p => document.querySelector(`meta[property="${p}"][content]`))};
})()"""

# Every visible text node against the colours painted behind it.
CONTRAST = r"""(() => {
  const parse = c => {
    let m = c.match(/^rgba?\(([^)]+)\)/);
    if (m) { const p = m[1].split(/[\s,\/]+/).filter(Boolean).map(parseFloat); return [p[0], p[1], p[2], p.length > 3 ? p[3] : 1]; }
    m = c.match(/^color\(srgb ([^)]+)\)/);
    if (m) { const p = m[1].split(/[\s\/]+/).filter(Boolean).map(parseFloat); return [p[0] * 255, p[1] * 255, p[2] * 255, p.length > 3 ? p[3] : 1]; }
    return null;
  };
  const over = (f, b) => { const a = f[3]; return [f[0] * a + b[0] * (1 - a), f[1] * a + b[1] * (1 - a), f[2] * a + b[2] * (1 - a), 1]; };
  const lum = c => { const f = v => { v /= 255; return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }; return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2]); };
  const ratio = (a, b) => { const x = lum(a), y = lum(b); return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); };
  const dark = matchMedia('(prefers-color-scheme: dark)').matches;
  const canvas = getComputedStyle(document.documentElement).colorScheme.includes('dark') && dark ? [18, 18, 18, 1] : [255, 255, 255, 1];
  const backdrop = el => {
    const layers = []; let unknown = false;
    for (let e = el; e && e.nodeType === 1; e = e.parentElement) {
      const s = getComputedStyle(e);
      if (s.backgroundImage && s.backgroundImage !== 'none') unknown = true;
      if (e.tagName === 'VIDEO' || e.tagName === 'IMG' || e.tagName === 'CANVAS') unknown = true;
      const c = parse(s.backgroundColor);
      if (c && c[3] > 0) { layers.push(c); if (c[3] >= 1) break; }
    }
    let bg = canvas;
    for (let i = layers.length - 1; i >= 0; i--) bg = over(layers[i], bg);
    return [bg, unknown];
  };
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  const seen = new Map(); let judged = 0, skipped = 0, min = 99;
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    if (!n.nodeValue.trim()) continue;
    const el = n.parentElement; if (!el || el.closest('svg, script, style, noscript, [aria-hidden=true]')) continue;
    const s = getComputedStyle(el);
    if (s.visibility === 'hidden' || s.display === 'none') continue;
    const r = el.getBoundingClientRect(); if (r.width < 2 || r.height < 2) continue;
    let hidden = false, op = 1;
    for (let e = el; e && e.nodeType === 1; e = e.parentElement) { const es = getComputedStyle(e); if (es.display === 'none' || es.visibility === 'hidden') hidden = true; op *= parseFloat(es.opacity); }
    if (hidden || op < 0.05) continue;
    const [bg, unknown] = backdrop(el);
    if (unknown) { skipped++; continue; }
    let fg = parse(s.color); if (!fg) { skipped++; continue; }
    fg = [fg[0], fg[1], fg[2], fg[3] * op];
    const cr = ratio(over(fg, bg), bg);
    const px = parseFloat(s.fontSize), bold = parseInt(s.fontWeight) >= 700;
    const need = (px >= 24 || (px >= 18.66 && bold)) ? 3 : 4.5;
    judged++; if (cr < min) min = cr;
    if (cr + 0.005 < need) {
      const key = el.tagName.toLowerCase() + (el.className && typeof el.className === 'string' ? '.' + el.className.trim().split(/\s+/).join('.') : '') + ' ' + s.color + ' on ' + bg.slice(0, 3).map(Math.round).join(',');
      if (!seen.has(key)) seen.set(key, {where: key, ratio: Math.round(cr * 100) / 100, need, sample: n.nodeValue.trim().slice(0, 60), count: 0});
      seen.get(key).count++;
    }
  }
  const fails = [...seen.values()];
  return {text_nodes_judged: judged, text_nodes_not_judged: skipped, lowest_ratio: Math.round(min * 100) / 100,
          failing_text_nodes: fails.reduce((a, f) => a + f.count, 0), failing_styles: fails.slice(0, 12)};
})()"""

SCROLL_ALL = r"""(async () => { const h = document.documentElement.scrollHeight; for (let y = 0; y < h; y += 600) { scrollTo(0, y); await new Promise(r => setTimeout(r, 60)); } scrollTo(0, 0); await new Promise(r => setTimeout(r, 200)); return h; })()"""

FOCUSED = r"""(() => { const e = document.activeElement; if (!e || e === document.body || e === document.documentElement) return null;
  const has = s => s.outlineStyle !== 'none' && parseFloat(s.outlineWidth) >= 1; const s = getComputedStyle(e);
  // A media player's own controls sit in its shadow tree: the ring around them may be drawn by the player's frame.
  const ring = has(s) || (s.boxShadow && s.boxShadow !== 'none') || (e.tagName === 'VIDEO' && !!e.parentElement && has(getComputedStyle(e.parentElement)));
  const r = e.getBoundingClientRect();
  return {tag: e.tagName.toLowerCase(), text: (e.getAttribute('aria-label') || e.textContent || '').trim().slice(0, 40), ring: !!ring, visible: r.width > 0 && r.height > 0}; })()"""

MOTION = r"""(() => document.getAnimations().filter(a => a.playState === 'running' && !(a.effect && a.effect.getComputedTiming && a.effect.getComputedTiming().duration < 20)).length)()"""

NOSCRIPT = r"""(() => { const m = document.querySelector('main') || document.body; const vis = e => { const r = e.getBoundingClientRect(); const s = getComputedStyle(e); return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && parseFloat(s.opacity) > 0.9; };
  const blocks = [...m.querySelectorAll('h1, h2, h3, p, li, figcaption, pre')];
  return {main_text_chars: m.innerText.trim().length, text_blocks: blocks.length, text_blocks_hidden: blocks.filter(b => b.innerText.trim() && !vis(b)).length,
          nav_links_visible: [...document.querySelectorAll('nav a')].filter(vis).length, images: document.images.length}; })()"""


def tab_stops(tab, limit=60):
    stops, bad = 0, []
    first = None
    for _ in range(limit):
        for kind in ("keyDown", "keyUp"):
            tab.call("Input.dispatchKeyEvent", type=kind, key="Tab", code="Tab", windowsVirtualKeyCode=9, nativeVirtualKeyCode=9)
        f = tab.js(FOCUSED)
        if f is None:
            break
        key = (f["tag"], f["text"])
        if first is None:
            first = key
        elif key == first and stops > 2:
            break
        stops += 1
        if not f["ring"] or not f["visible"]:
            bad.append(f)
    return {"tab_stops_tried": stops, "without_visible_focus": len(bad), "examples": bad[:5]}


def audit_page(tab, url, own):
    out = {"url": url}
    net = load(tab, url)
    out["network"] = net
    out["timing"] = tab.js(TIMING)
    out["structure"] = tab.js(STRUCTURE)
    tab.js(SCROLL_ALL)
    out["contrast"] = {}
    for scheme in ("light", "dark"):
        tab.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-color-scheme", "value": scheme}])
        time.sleep(0.4)
        out["contrast"][scheme] = tab.js(CONTRAST)
    tab.call("Emulation.setEmulatedMedia", features=[])
    out["keyboard"] = tab_stops(tab)
    # reduced motion
    out["motion"] = {"running_animations": tab.js(MOTION)}
    tab.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-reduced-motion", "value": "reduce"}])
    tab.call("Page.reload")
    tab.pump(2.5)
    tab.js(SCROLL_ALL)
    out["motion"]["running_animations_when_reduced"] = tab.js(MOTION)
    out["motion"]["smooth_scroll_when_reduced"] = tab.js("getComputedStyle(document.documentElement).scrollBehavior === 'smooth'")
    tab.call("Emulation.setEmulatedMedia", features=[])
    # narrow screen
    tab.call("Emulation.setDeviceMetricsOverride", width=360, height=800, deviceScaleFactor=1, mobile=True)
    tab.call("Page.reload")
    tab.pump(2.5)
    tab.js(SCROLL_ALL)
    out["narrow_360"] = tab.js("(() => { const w = document.documentElement.scrollWidth; const wide = [...document.querySelectorAll('body *')].filter(e => { const r = e.getBoundingClientRect(); if (r.right <= innerWidth + 1 || r.width === 0) return false; for (let p = e.parentElement; p; p = p.parentElement) { const o = getComputedStyle(p).overflowX; if (o === 'auto' || o === 'scroll' || o === 'hidden' || o === 'clip') return false; } return true; }).slice(0, 5).map(e => e.tagName.toLowerCase() + '.' + (typeof e.className === 'string' ? e.className : '')); return {scroll_width: w, viewport: innerWidth, horizontal_scroll: w > innerWidth + 1, overflowing: wide}; })()")
    tab.call("Emulation.setDeviceMetricsOverride", width=1366, height=900, deviceScaleFactor=1, mobile=False)
    # no JavaScript
    tab.call("Emulation.setScriptExecutionDisabled", value=True)
    tab.call("Page.reload")
    tab.pump(3.0)
    tab.call("Emulation.setScriptExecutionDisabled", value=False)
    try:
        ns = tab.js(NOSCRIPT)
    except RuntimeError:
        ns = None
    out["without_javascript"] = ns
    # verdicts (only meaningful as pass/fail for our own pages)
    s, c = out["structure"], out["contrast"]
    checks = {
        "no_third_party_requests": net["third_party_requests"] == 0,
        "no_failed_requests": not net["failed_requests"],
        "one_h1": s["h1"] == 1,
        "landmarks": all(s[k] >= 1 for k in ("header", "nav", "main", "footer")),
        "skip_link": s["skip_link"],
        "images_have_alt": s["images_without_alt"] == 0,
        "images_have_size": s["images_without_size"] == 0,
        "contrast_light": c["light"]["failing_text_nodes"] == 0,
        "contrast_dark": c["dark"]["failing_text_nodes"] == 0,
        "focus_visible": out["keyboard"]["without_visible_focus"] == 0 and out["keyboard"]["tab_stops_tried"] > 0,
        "reduced_motion_respected": out["motion"]["running_animations_when_reduced"] == 0 and not out["motion"]["smooth_scroll_when_reduced"],
        "no_horizontal_scroll_360": not out["narrow_360"]["horizontal_scroll"],
        "works_without_javascript": bool(ns) and ns["main_text_chars"] > 80 and ns["text_blocks_hidden"] == 0 and ns["nav_links_visible"] > 0,
        "videos_captioned_no_autoplay": s["videos"] == s["videos_with_captions"] and s["videos_autoplay"] == 0,
        "layout_shift_under_0.1": out["timing"]["layout_shift"] < 0.1,
    }
    out["checks"] = checks
    out["passed"] = sum(checks.values())
    out["of"] = len(checks)
    return out


def main():
    a = sys.argv[1:]
    if "-h" in a or "--help" in a:
        print(__doc__)
        return 0
    opt = lambda k, d=None: a[a.index(k) + 1] if k in a else d
    url = opt("--url")
    out_path = opt("--out", os.path.join(REPO, "benchmarks", "site", "audit.json"))
    httpd = None
    if url:
        targets = [u for u in url.split(",") if u]
        own = False
    else:
        httpd, port = serve(SITE)
        names = opt("--pages")
        names = names.split(",") if names else sorted(f for f in os.listdir(SITE) if f.endswith(".html"))
        targets = [f"http://127.0.0.1:{port}/{n}" for n in names]
        own = True
    proc, profile, tab = start_chrome()
    pages, failed = [], 0
    try:
        for m in ("Page.enable", "Network.enable", "Runtime.enable"):
            tab.call(m)
        for u in targets:
            t0 = time.time()
            r = None
            for attempt in (1, 2):  # a busy machine can time a page out: try it once more
                try:
                    r = audit_page(tab, u, own)
                    break
                except Exception as e:  # one page failing must not lose the others
                    r = {"url": u, "error": str(e)}
                    tab.ws.settimeout(600)
            r["page"] = urlparse(u).path.rsplit("/", 1)[-1] or "/" if own else u
            r["audit_seconds"] = round(time.time() - t0, 1)
            pages.append(r)
            if "error" in r:
                print(f"ERROR {r['page']}: {r['error']}", flush=True)
                failed += 1
                continue
            n = r["network"]
            bad = [k for k, v in r["checks"].items() if not v]
            print(f"{'ok  ' if not bad else 'FAIL' if own else 'note'} {r['page']}: {n['requests']} requests, "
                  f"{n['transfer_bytes_without_media'] / 1024:.0f} KB (+{(n['transfer_bytes'] - n['transfer_bytes_without_media']) / 1024:.0f} KB media), "
                  f"{n['third_party_requests']} third-party, FCP {r['timing']['first_contentful_paint_ms']} ms, "
                  f"lowest contrast {r['contrast']['light']['lowest_ratio']} / {r['contrast']['dark']['lowest_ratio']}, "
                  f"checks {r['passed']}/{r['of']}" + (": " + ", ".join(bad) if bad else ""), flush=True)
            if own and bad:
                failed += 1
    finally:
        try:
            tab.call("Browser.close")
        except Exception:
            pass
        try:
            proc.wait(timeout=15)
        except Exception:
            proc.terminate()
        shutil.rmtree(profile, ignore_errors=True)
        if httpd:
            httpd.shutdown()
    try:
        load_avg = round(os.getloadavg()[0], 1)
    except OSError:
        load_avg = None
    doc = {
        "what": "scripts/site_audit.py: headless Chrome, empty cache, 1366x900 (360x800 for the narrow check)",
        "date": time.strftime("%Y-%m-%d %H:%M:%S"),
        "target": "site/ served from 127.0.0.1" if own else "remote URL(s)",
        "load_average_1m": load_avg,
        "note": "Timings depend on the machine and, for a remote URL, on the network; compare only runs made together. "
                "Contrast is computed from solid colours; text over pictures or gradients is counted as not judged.",
        "pages": pages,
    }
    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    json.dump(doc, open(out_path, "w"), indent=2)
    print(f"wrote {os.path.relpath(out_path, REPO)}")
    return 1 if (own and failed) else 0


if __name__ == "__main__":
    sys.exit(main())
