#!/usr/bin/env python3
"""Accessibility and layout checks for the Web UI, in a headless Chrome over the DevTools protocol.

What it checks, on Chat, Rooms, Knowledge, Code, Files and Learn, in the light and the dark theme:
  names      every visible button, link, input, select, textarea and [role=button] has an accessible name
             (text, aria-label, aria-labelledby or a <label>; a placeholder or a title alone does not count)
  ids        no id is used twice in the document
  contrast   every visible piece of text against the background behind it: 4.5:1, or 3:1 for large text
             (WCAG 2.2 AA, 1.4.3); placeholders too; plus the text tokens of app.css against the surface tokens
  dialogs    Settings, the command palette, the shortcut sheet and a confirmation keep Tab inside, close with
             Escape and give the focus back to what opened them; Escape in a dialog does not stop an answer
  narrow     at 360 px wide nothing scrolls sideways and nothing sticks out of the window
  targets    at 360 px every control is at least 24 by 24 px (WCAG 2.2 AA, 2.5.8), inline links excepted
  motion     with "reduce motion" asked for, no animation runs for ever

  service    (built-in stand-in only) the service goes away and comes back: a banner says so, a question that
             failed can be asked again, a page that failed loads by itself; and the same when no model is ready
  streaming  (built-in stand-in only) paragraphs already written are not redrawn as words arrive

Usage: python3 scripts/web_a11y_check.py [--base http://127.0.0.1:8080] [--out DIR] [--shots] [--only pages,dialogs,...]
Without --base it serves rust/crates/nafs-web/assets itself on a free 127.0.0.1 port, with small canned answers
for the API (one chat, one knowledge pack, a few files, the real Learn course), so no gateway and no model is
needed. With --base it checks a running gateway (it only reads; it sends no question). Only the standard library
and Google Chrome are needed. Exit status 0 when every check passes.
"""
import base64, hashlib, http.server, json, os, shutil, socket, struct, subprocess, sys, tempfile, threading, time
import urllib.parse, urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ASSETS = os.path.join(ROOT, "rust", "crates", "nafs-web", "assets")
LEARN = os.path.join(ROOT, "learn")
CHROME = os.environ.get("CHROME", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
args = sys.argv[1:]
BASE = args[args.index("--base") + 1] if "--base" in args else None
OUT = args[args.index("--out") + 1] if "--out" in args else None
SHOTS = "--shots" in args
ONLY = args[args.index("--only") + 1].split(",") if "--only" in args else None  # e.g. --only dialogs,service
PAGES = ["chat", "rooms", "knowledge", "code", "files", "learn"]


# ------------------------------------------------------------------ a stand-in for the gateway
NOW = "2026-12-25T09:00:00Z"
ANSWER = """## Result

The trip takes **145 minutes** [1].

| Leg | Minutes |
|---|---|
| 3:40 pm to 4:00 pm | 20 |
| 4:00 pm to 6:00 pm | 120 |
| 6:00 pm to 6:05 pm | 5 |

```python
def minutes(h1, m1, h2, m2):
    return (h2 * 60 + m2) - (h1 * 60 + m1)
```

In symbols, $t = 60 \\cdot 2 + 25 = 145$. See [the timetable](https://example.org/timetable).

- [x] start and end on the same day
- [ ] no time zone change
"""
REPLY = {
    "reply_id": "r-1", "conversation_id": "c-1", "decision_id": "d-00000001", "message": {"role": "assistant", "content": ANSWER},
    "reasoning_mode": "slow", "assurance": "verified", "domain": "math", "degraded": False, "draft": "About 150 minutes.",
    "reasoning": "From 3:40 to 6:05 is 2 hours 25 minutes.", "states": ["A", "L", "M", "T"], "trace_state": "T",
    "usage": {"wall_ms": 8200, "ttft_ms": 420, "reasoning_tokens": 64, "model_calls": 2, "verifier_calls": 1, "prompt_tokens": 90,
              "completion_tokens": 120, "thinking_budget": 512, "stages": [{"stage": "draft", "ms": 900}, {"stage": "deliberate", "ms": 6800}]},
    "decision": {"rule": "gate", "escalate": True, "explanation": "The draft failed its check.", "e1_hat": 0.6, "e2_hat": 0.1, "delta_c": 7.0,
                 "lambda": 0.2, "backend": "smiley", "calibration_version": "v1", "features": {"domain": "math", "draft_verified": False, "draft_tokens": 8}},
    "verifier": {"verifier": "math_numeric", "passed": True, "exact": True, "evidence": "145 == 145", "duration_ms": 3},
    "sources": [{"chunk_id": "k1", "n": 1, "kb": "kb-1", "kb_name": "Timetables", "doc_id": "doc-1", "doc_title": "Winter timetable",
                 "heading": "Departures", "page": 2, "text": "The 3:40 pm service arrives at 6:05 pm.", "vector_score": 0.71}],
}
CONVS = [{"conversation_id": "c-1", "title": "How long is the trip?", "updated_at": NOW, "pinned": True, "messages": 2},
         {"conversation_id": "c-2", "title": "A much longer chat title that has to be cut somewhere before the buttons", "updated_at": "2026-12-24T09:00:00Z", "pinned": False, "messages": 2}]
CONV = {"conversation_id": "c-1", "title": "How long is the trip?", "training_opt_out": False, "messages": [
    {"role": "user", "content": "A train leaves at 3:40 pm and arrives at 6:05 pm the same day. How many minutes is the trip?", "created_at": NOW},
    {"role": "assistant", "reply": REPLY, "feedback": None, "created_at": NOW}]}
KB = {"id": "kb-1", "name": "Timetables", "description": "Train times for the winter", "documents": 1, "chunks": 12, "chars": 5400}
DOC = {"id": "doc-1", "title": "Winter timetable", "filename": "winter.pdf", "kind": "pdf", "bytes": 48213, "pages": 4, "status": "ready",
       "n_chunks": 12, "n_embedded": 12, "n_graphed": 0, "created_at": NOW}
UNIT = {"id": "u-1", "kb": "kb-1", "kind": "web", "title": "Winter timetable online", "url": "https://example.org/winter", "summary": "Departures and arrivals.",
        "status": "ready", "pages": 1, "passages": 12, "embedded": 12, "graphed": 0, "reading": 0, "gone": 0, "bytes": 48213, "chars": 5400, "refresh": "weekly",
        "plan": {"scope": "page", "max_pages": 1, "max_depth": 0, "focus": "", "picks": [], "only_picks": False, "graph": False},
        "outcome": {"new": 1, "changed": 0, "unchanged": 0, "gone": 0, "fetched": 2, "stopped": False, "error": None, "skipped_total": 1,
                    "skipped": [{"url": "https://example.org/private", "reason": "robots", "detail": "the site asks programs not to read it"}]},
        "created_at": NOW, "checked_at": NOW, "changed_at": NOW}
FS = {"nafs://": [{"uri": "nafs://kb", "name": "kb", "dir": True, "l0": "Your documents"}, {"uri": "nafs://memory", "name": "memory", "dir": True, "l0": "What is remembered"},
                  {"uri": "nafs://skills", "name": "skills", "dir": True, "l0": "Instructions for tasks"}, {"uri": "nafs://sessions", "name": "sessions", "dir": True, "l0": "Chats saved as files"}]}
RUN = {"id": "run-1", "status": "verified", "task": "Write a function median(xs) that returns the median of a list of numbers.", "created_at": NOW, "max_steps": 6,
       "request": {"task": "Write a function median(xs).", "verification": {"tests": ["assert median([1, 3, 2]) == 2"]}, "files": {}},
       "steps": [{"step": 1, "model": "system2", "action": "write", "passed": True, "score": 1.0, "ms": 42000, "samples": 1, "observation": "1 passed"}],
       "result": {"files": {"solution.py": "def median(xs):\n    s = sorted(xs)\n    n = len(s)\n    return s[n // 2] if n % 2 else (s[n // 2 - 1] + s[n // 2]) / 2\n"},
                  "score": 1.0, "wall_ms": 42000, "model_calls": 1, "verifier_calls": 1, "prefill_tokens": 300, "cached_tokens": 0, "decoded_tokens": 80}}
ROOM = {"room_id": "11111111-2222-3333-4444-555555555555", "name": "Planning", "conversation_id": "c-1", "members": 0, "questions": 1,
        "last_activity": NOW, "busy": False, "created_at": NOW}


def learn_json(rel):
    with open(os.path.join(LEARN, rel), encoding="utf-8") as f:
        return json.load(f)


def learn_course():
    c = learn_json("course.json")
    index = {}
    for t in c.get("tracks", []):
        for lid in t.get("lessons", []):
            try:
                l = learn_json(f"lessons/{lid}.json")
            except OSError:
                continue
            index[lid] = {k: l[k] for k in ("title", "mins", "blurb", "track", "keywords", "terms", "prereq") if k in l}
    c["index"] = index
    return c


MODE = {"service": "ok"}  # "ok", "down" (connections are dropped) or "none" (running, with no model ready)


def stub_get(path, q):
    if path == "/healthz":
        up = "ready" if MODE["service"] == "ok" else "down"
        return {"status": "ok", "backend": "smiley", "backends": {"system1": up, "system2": up}}
    if path == "/v1/conversations":
        return [dict(c, snippet="the capital of Japan") for c in CONVS] if q.get("q") else CONVS
    if path.startswith("/v1/conversations/"):
        return CONV if path.endswith("/c-1") else None
    if path == "/v1/kb/status":
        return {"enabled": True, "reachable": True, "memory": False, "upload_max_mb": 50}
    if path == "/v1/kb":
        return {"bases": [KB]}
    if path == "/v1/kb/kb-1/documents":
        return {"documents": [DOC]}
    if path == "/v1/kb/kb-1/units":
        return {"units": [UNIT]}
    if path == "/v1/kb/kb-1/units/u-1":
        return dict(UNIT, documents=[dict(DOC, unit="u-1", url=UNIT["url"], fetched_at=NOW)])
    if path == "/v1/kb/kb-1/criteria":
        return {"about": "", "min_relevance": 0, "include": [], "exclude": [], "min_words": 0, "languages": []}
    if path == "/v1/kb/kb-1/graph/conflicts":
        return {"conflicts": []}
    if path == "/v1/kb/kb-1/graph":
        return {"enabled": True, "source": "model", "nodes": [], "edges": [], "stats": {"entities": 0, "relations": 0, "communities": 0}, "progress": {"passages": 12, "passages_read": 0}}
    if path == "/v1/kb/kb-1":
        return KB
    if path == "/v1/rooms":
        return [ROOM]
    if path.startswith("/v1/rooms/"):
        return ROOM
    if path == "/v1/harness/runs":
        return {"runs": [{k: RUN[k] for k in ("id", "status", "task", "created_at")}]}
    if path.startswith("/v1/harness/runs/"):
        return RUN
    if path == "/v1/fs/ls":
        return {"uri": q.get("uri", "nafs://"), "items": FS.get(q.get("uri", "nafs://"), [])}
    if path == "/v1/fs/read":
        return {"uri": q.get("uri", "nafs://"), "kind": "dir", "meta": {"title": "All"}, "content": "# Everything the assistant knows\n\nDocuments, memories, skills and saved chats, each with an address."}
    if path == "/v1/memory/diff":
        return {"diff": []}
    if path == "/v1/memory":
        return {"enabled": True, "count": 1, "items": [{"id": "m1", "kind": "note", "text": "My server listens on port 8443.", "created_at": NOW, "access_count": 2}]}
    if path == "/v1/persona":
        return {"enabled": False}
    if path == "/v1/models/installed":
        return {"selection": {"system1": "quick-model.gguf", "system2": "reasoning-model.gguf"}, "chosen": {}, "files": []}
    if path == "/v1/models/catalog":
        return {"entries": [], "dir": "/models", "ram_gb": 16, "free_disk_gb": 100, "token": False}
    if path == "/v1/models/downloads":
        return {"downloads": []}
    if path == "/v1/learn/course":
        return learn_course()
    if path == "/v1/learn/glossary":
        return learn_json("glossary.json")
    if path == "/v1/learn/progress":
        return {}
    if path.startswith("/v1/learn/lessons/"):
        name = os.path.basename(path)
        return learn_json(f"lessons/{name}.json") if name.replace("-", "").replace("_", "").isalnum() else None
    return None


class Stub(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def drop(self):
        """End the connection with no answer, at once, as when nothing is listening."""
        self.close_connection = True
        try:
            self.connection.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            self.connection.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass

    def reply(self, code, body, mime="application/json"):
        data = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        u = urllib.parse.urlsplit(self.path)
        path = u.path
        q = {k: v[0] for k, v in urllib.parse.parse_qs(u.query).items()}
        name = "index.html" if path == "/" else path.lstrip("/")
        if name in ("index.html", "app.js", "app.css", "render.js", "learn.js", "packs.js", "learn.css", "nivo.js", "favicon.svg"):
            mime = {"js": "text/javascript; charset=utf-8", "css": "text/css; charset=utf-8", "svg": "image/svg+xml"}.get(name.rsplit(".", 1)[-1], "text/html; charset=utf-8")
            with open(os.path.join(ASSETS, name), "rb") as f:
                return self.reply(200, f.read(), mime)
        if path.startswith("/learn/figures/"):
            p = os.path.normpath(os.path.join(LEARN, "figures", path[len("/learn/figures/"):]))
            if p.startswith(os.path.join(LEARN, "figures")) and os.path.isfile(p):
                with open(p, "rb") as f:
                    return self.reply(200, f.read(), "image/webp")
        if MODE["service"] == "down":  # as when the service is not running: the connection ends with no answer
            return self.drop()
        got = stub_get(path, q)
        if got is None:
            return self.reply(404, {"message": "not found"})
        self.reply(200, got)

    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        self.rfile.read(n)
        if MODE["service"] == "down":
            return self.drop()
        if self.path == "/v1/chat/stream":  # a slow answer, so "while an answer is written" can be checked
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Connection", "close")
            self.end_headers()

            def ev(name, data):
                self.wfile.write(f"event: {name}\ndata: {json.dumps({'data': data})}\n\n".encode())
                self.wfile.flush()
            try:
                ev("start", {"domain": "chat", "backend": "smiley", "conversation_id": "c-9"})
                for i in range(40):
                    ev("token", {"mode": "fast", "text": f"word{i} " + ("\n\n" if i % 10 == 9 else "")})
                    time.sleep(0.2)
                r = json.loads(json.dumps(REPLY))
                r.update(reply_id="r-9", conversation_id="c-9", reasoning_mode="fast", assurance="unverified", draft=None, reasoning="", sources=[])
                r["message"]["content"] = "A finished answer."
                ev("done", r)
            except OSError:
                pass
            self.close_connection = True
            return
        self.reply(200, {})

    do_PUT = do_PATCH = do_DELETE = lambda self: (self.rfile.read(int(self.headers.get("Content-Length") or 0)), self.reply(200, {}))[1]


# ------------------------------------------------------------------ Chrome over the DevTools protocol (standard library only)
class Tab:
    def __init__(self, ws_url):
        u = urllib.parse.urlsplit(ws_url)
        self.s = socket.create_connection((u.hostname, u.port), timeout=120)
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall((f"GET {u.path} HTTP/1.1\r\nHost: {u.hostname}:{u.port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                        f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n").encode())
        head = b""
        while b"\r\n\r\n" not in head:
            head += self.s.recv(1)
        want = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
        if b" 101 " not in head.split(b"\r\n")[0] or want.encode() not in head:
            raise RuntimeError("Chrome refused the DevTools connection")
        self.n = 0

    def _read(self, n):
        buf = b""
        while len(buf) < n:
            part = self.s.recv(n - len(buf))
            if not part:
                raise RuntimeError("Chrome closed the connection")
            buf += part
        return buf

    def _send(self, text):
        data = text.encode()
        mask = os.urandom(4)
        n = len(data)
        head = bytes([0x81]) + (bytes([0x80 | n]) if n < 126 else bytes([0x80 | 126]) + struct.pack(">H", n) if n < 65536 else bytes([0x80 | 127]) + struct.pack(">Q", n))
        self.s.sendall(head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

    def _recv(self):
        out = b""
        while True:
            b0, b1 = self._read(2)
            n = b1 & 0x7F
            if n == 126:
                n = struct.unpack(">H", self._read(2))[0]
            elif n == 127:
                n = struct.unpack(">Q", self._read(8))[0]
            data = self._read(n)
            op = b0 & 0x0F
            if op == 9:  # ping
                continue
            if op == 8:
                raise RuntimeError("Chrome closed the connection")
            out += data
            if b0 & 0x80:
                return out.decode("utf-8", "replace")

    def call(self, method, **params):
        self.n += 1
        self._send(json.dumps({"id": self.n, "method": method, "params": params}))
        while True:
            m = json.loads(self._recv())
            if m.get("id") == self.n:
                if "error" in m:
                    raise RuntimeError(f"{method}: {m['error']}")
                return m.get("result", {})

    def js(self, expr):
        r = self.call("Runtime.evaluate", expression=expr, awaitPromise=True, returnByValue=True)
        if r.get("exceptionDetails"):
            raise RuntimeError(r["exceptionDetails"].get("exception", {}).get("description", "script error"))
        return r.get("result", {}).get("value")

    def until(self, expr, secs):
        end = time.time() + secs
        while time.time() < end:
            try:
                if self.js(expr):
                    return True
            except RuntimeError:
                pass
            time.sleep(0.2)
        return False

    def key(self, key, code=None, vk=0, mods=0, text=None):
        p = dict(key=key, code=code or key, windowsVirtualKeyCode=vk, nativeVirtualKeyCode=vk, modifiers=mods)
        self.call("Input.dispatchKeyEvent", type="keyDown" if text else "rawKeyDown", **p, **({"text": text} if text else {}))
        self.call("Input.dispatchKeyEvent", type="keyUp", **p)
        time.sleep(0.12)

    def tab_key(self, shift=False):
        self.key("Tab", "Tab", 9, 8 if shift else 0)

    def esc(self):
        self.key("Escape", "Escape", 27)

    def go(self, route, ready=None):
        self.js(f"location.hash = {json.dumps('#/' + route)}")
        self.until("!document.querySelector('#view .skel')" + (f" && !!document.querySelector({json.dumps(ready)})" if ready else ""), 20)
        time.sleep(0.7)

    def shot(self, name):
        if not (OUT and SHOTS):
            return
        data = self.call("Page.captureScreenshot", format="png")["data"]
        with open(os.path.join(OUT, name + ".png"), "wb") as f:
            f.write(base64.b64decode(data))


# ------------------------------------------------------------------ what is measured in the page
JS_LIB = r"""
window.__a11y = (() => {
  const shown = (el) => { if (!el.isConnected || el.closest('[hidden],[aria-hidden="true"],[inert]')) return false; const r = el.getBoundingClientRect(); const cs = getComputedStyle(el);
    if (r.width < 1 || r.height < 1 || cs.visibility === 'hidden' || cs.display === 'none') return false;
    for (let p = el; p; p = p.parentElement) { if (p.tagName === 'DETAILS' && !p.open && !(el.closest('summary') && el.closest('summary').parentElement === p)) return false; }
    return true; };
  const where = (el) => { const bits = []; for (let p = el, i = 0; p && p.nodeType === 1 && i < 4; p = p.parentElement, i++) { bits.unshift(p.tagName.toLowerCase() + (p.id ? '#' + p.id : '') + (typeof p.className === 'string' && p.className.trim() ? '.' + p.className.trim().split(/\s+/).slice(0, 2).join('.') : '')); if (p.id) break; } return bits.join(' > '); };
  const text = (el) => (el.innerText || el.textContent || '').replace(/\s+/g, ' ').trim();
  function name(el) {
    const lb = el.getAttribute('aria-labelledby'); if (lb) { const t = lb.split(/\s+/).map((i) => text(document.getElementById(i) || document.createElement('i'))).join(' ').trim(); if (t) return t; }
    const al = (el.getAttribute('aria-label') || '').trim(); if (al) return al;
    if (el.matches('input,select,textarea')) { if (el.matches('input[type=submit],input[type=button]') && el.value) return el.value; return el.labels && el.labels.length ? [...el.labels].map(text).join(' ').trim() : ''; }
    const t = text(el); if (t) return t;
    const alt = el.querySelector('img[alt]:not([alt=""]), svg[aria-label], [aria-label]'); return alt ? (alt.getAttribute('alt') || alt.getAttribute('aria-label') || '').trim() : '';
  }
  // 2.5.3 Label in Name: where a control shows words and also has an aria-label, the label must contain the words shown.
  function labels(root = document) { const bad = []; const norm = (t) => t.toLowerCase().replace(/[^\p{L}\p{N} ]/gu, ' ').replace(/\s+/g, ' ').trim();
    for (const el of root.querySelectorAll('button[aria-label], a[aria-label], [role=button][aria-label]')) { if (!shown(el)) continue; const seen = norm(text(el)); const said = norm(el.getAttribute('aria-label')); if (seen.length > 2 && /\p{L}{3}/u.test(seen) && !said.includes(seen)) bad.push(`${where(el)} shows "${seen.slice(0, 30)}" but is named "${said.slice(0, 40)}"`); } return [...new Set(bad)]; }
  const CONTROLS = 'button, a[href], input:not([type=hidden]), select, textarea, summary, [role=button], [role=option], [role=tab], [role=menuitem], [tabindex="0"]';
  function names(root = document) { const bad = []; for (const el of root.querySelectorAll('button, a[href], input:not([type=hidden]), select, textarea, [role=button], [role=tab], [role=menuitem]')) { if (!shown(el)) continue; if (!name(el)) bad.push(where(el)); } return [...new Set(bad)]; }
  function ids() { const seen = new Map(); for (const el of document.querySelectorAll('[id]')) seen.set(el.id, (seen.get(el.id) || 0) + 1); return [...seen].filter(([, n]) => n > 1).map(([id, n]) => `#${id} ×${n}`); }
  // ---- colour
  // Computed colours come as rgb()/rgba(), or as color(srgb r g b / a) when the style used color-mix().
  const parse = (c) => { let m = /color\(srgb\s+([^)]+)\)/.exec(c); if (m) { const p = m[1].split(/[,/\s]+/).filter(Boolean).map(Number); return [p[0] * 255, p[1] * 255, p[2] * 255, p.length > 3 ? p[3] : 1]; }
    m = /rgba?\(([^)]+)\)/.exec(c); if (!m) throw new Error('a colour this check cannot read: ' + c); const p = m[1].split(/[,/\s]+/).filter(Boolean).map(Number); return [p[0], p[1], p[2], p.length > 3 ? p[3] : 1]; };
  const over = (top, under) => { const a = top[3]; return [top[0] * a + under[0] * (1 - a), top[1] * a + under[1] * (1 - a), top[2] * a + under[2] * (1 - a), 1]; };
  const lum = (c) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }; return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2]); };
  const ratio = (a, b) => { const x = lum(a), y = lum(b); return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); };
  const hex = (c) => '#' + c.slice(0, 3).map((v) => Math.round(v).toString(16).padStart(2, '0')).join('');
  // The colour behind an element: its own and its ancestors' backgrounds, laid over one another. null when a picture or a gradient is in the way.
  function backdrop(el) { const layers = []; for (let p = el; p; p = p.parentElement) { const cs = getComputedStyle(p); if (cs.backgroundImage && cs.backgroundImage !== 'none') return null; const c = parse(cs.backgroundColor); if (c[3] > 0) { layers.push(c); if (c[3] >= 1) break; } }
    let base = [255, 255, 255, 1]; const dark = matchMedia('(prefers-color-scheme: dark)').matches && false; void dark; for (const c of layers.reverse()) base = over(c, base); return base; }
  function contrast(root = document) {
    const bad = new Map(); let n = 0, skipped = 0;
    const one = (el, fgRaw, sample, kind) => { const cs = getComputedStyle(el); const bg = backdrop(el); if (!bg) { skipped++; return; } let fg = parse(fgRaw); let op = 1; for (let p = el; p; p = p.parentElement) op *= +getComputedStyle(p).opacity; fg = over([fg[0], fg[1], fg[2], fg[3] * op], bg);
      const px = parseFloat(cs.fontSize), bold = +cs.fontWeight >= 700; const need = px >= 24 || (px >= 18.66 && bold) ? 3 : 4.5; const r = ratio(fg, bg); n++;
      if (r + 0.005 < need) { const k = `${where(el)} ${hex(fg)} on ${hex(bg)}`; if (!bad.has(k)) bad.set(k, `${r.toFixed(2)}:1 (needs ${need}) ${kind}${where(el)}  ${hex(fg)} on ${hex(bg)}  "${sample.slice(0, 40)}"`); } };
    const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT); let t;
    while ((t = w.nextNode())) { const s = t.nodeValue.replace(/\s+/g, ' ').trim(); if (!s) continue; const el = t.parentElement; if (!el || !shown(el) || el.closest('svg, script, style, option, .sr-only, :disabled, [aria-disabled="true"]')) continue;
      const cs = getComputedStyle(el); if (parseFloat(cs.fontSize) < 1) continue; const r = el.getBoundingClientRect(); if (r.width < 2 || r.height < 2) continue; one(el, cs.color, s, ''); }
    for (const el of root.querySelectorAll('input[placeholder], textarea[placeholder]')) { if (!shown(el) || el.disabled || el.value) continue; one(el, getComputedStyle(el, '::placeholder').color, el.placeholder, 'placeholder '); }
    return { checked: n, skipped, bad: [...bad.values()] };
  }
  function tokens() { const cs = getComputedStyle(document.documentElement); const v = (k) => { const d = document.createElement('i'); d.style.color = `var(${k})`; document.body.appendChild(d); const c = parse(getComputedStyle(d).color); d.remove(); return c; };
    const out = []; const pair = (fg, bg, need = 4.5) => { const r = ratio(over(v(fg), v(bg)), v(bg)); out.push({ pair: `${fg} on ${bg}`, ratio: +r.toFixed(2), ok: r + 0.005 >= need }); };
    for (const bg of ['--bg', '--surface', '--surface-2']) for (const fg of ['--text', '--muted', '--faint', '--accent']) pair(fg, bg);
    pair('--text', '--surface-3'); pair('--muted', '--surface-3'); pair('--accent-ink', '--accent');
    for (const k of ['ok', 'warn', 'bad', 'fast', 'slow']) pair(`--${k}`, `--${k}-bg`); for (const k of ['ok', 'warn', 'bad']) pair(`--${k}`, '--surface');
    void cs; return out; }
  // ---- layout
  function sideways() { const vw = window.innerWidth; const out = []; const de = document.documentElement; if (de.scrollWidth > vw + 1) out.push(`the page is ${de.scrollWidth}px wide in a ${vw}px window`);
    const clipped = (el) => { for (let p = el.parentElement; p; p = p.parentElement) { const o = getComputedStyle(p).overflowX; if (o !== 'visible') return true; } return false; };
    for (const el of document.body.querySelectorAll('*')) { if (!shown(el) || el.closest('svg')) continue; const r = el.getBoundingClientRect(); if (r.right > vw + 1 && r.left < vw && !clipped(el) && getComputedStyle(el).position !== 'fixed') out.push(`${where(el)} reaches ${Math.round(r.right)}px`); if (out.length > 12) break; }
    for (const el of document.querySelectorAll('.view, .page, .msgs, .composer')) { if (shown(el) && el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).overflowX !== 'hidden') out.push(`${where(el)} scrolls sideways (${el.scrollWidth} in ${el.clientWidth})`); }
    return [...new Set(out)]; }
  function targets(min = 24) { const out = []; for (const el of document.querySelectorAll('button, a[href], input:not([type=hidden]), select, textarea, summary, [role=button]')) { if (!shown(el) || el.disabled) continue; const cs = getComputedStyle(el);
      if (cs.display.startsWith('inline') && el.matches('a, button.linkbtn, button.link, button.cite') && el.parentElement && text(el.parentElement).length > text(el).length) continue; // a link inside a sentence (the inline exception of 2.5.8)
      if (el.matches('input[type=checkbox], input[type=radio]') && el.closest('label') && el.closest('label').getBoundingClientRect().height >= min) continue; // the label is the target
      if (el.matches('input[type=range]')) continue; const r = el.getBoundingClientRect(); if (r.width < min - 0.5 || r.height < min - 0.5) out.push(`${where(el)} is ${Math.round(r.width)}×${Math.round(r.height)}`); } return [...new Set(out)]; }
  function inside(sel) { const d = document.querySelector(sel); const a = document.activeElement; return !!d && !!a && (d.contains(a) || a === document.body); }
  function endless() { return document.getAnimations().filter((a) => a.playState === 'running' && a.effect && a.effect.getTiming().iterations === Infinity && a.effect.target && shown(a.effect.target)).map((a) => where(a.effect.target)); }
  return { names, labels, ids, contrast, tokens, sideways, targets, inside, endless, where, CONTROLS };
})();
"""

results = []  # {group, name, ok, detail}


def record(group, name, bad, detail_ok=""):
    bad = list(bad or [])
    results.append({"group": group, "name": name, "ok": not bad, "detail": bad or detail_ok})
    print(f"a11y: {'PASS' if not bad else 'FAIL'} {group}: {name}" + (f" ({detail_ok})" if detail_ok and not bad else ""), flush=True)
    for b in bad[:25]:
        print(f"        {b}", flush=True)
    if len(bad) > 25:
        print(f"        … and {len(bad) - 25} more", flush=True)


def lib(tab):
    if not tab.js("!!window.__a11y"):
        tab.js(JS_LIB)


def theme(tab, name):
    tab.js(f"(() => {{ document.documentElement.dataset.theme = {json.dumps(name)}; }})()")
    time.sleep(0.25)


def open_chat(tab):
    tab.go("chat", "#input")
    tab.js("(() => { const b = [...document.querySelectorAll('#convList .conv-open')].find(x => /How long/.test(x.textContent)); if (b) b.click(); })()")
    tab.until("document.querySelectorAll('#inner .msg.bot').length > 0", 10)
    time.sleep(0.5)


def page_ready(tab, page):
    if page == "chat":
        open_chat(tab)
    else:
        tab.go(page, {"rooms": "#roomList", "knowledge": "#kbList", "code": "#cgForm", "files": "#fsList", "learn": ".learn"}[page])
        time.sleep(0.6)
    lib(tab)


def check_pages(tab):
    for th in ("light", "dark"):
        for page in PAGES:
            page_ready(tab, page)
            theme(tab, th)
            tab.shot(f"{page}-{th}")
            record(f"{page} ({th})", "accessible names", tab.js("__a11y.names()"))
            if th == "light":
                record(f"{page}", "a control's name contains the words it shows", tab.js("__a11y.labels()"))
            if th == "light":
                record(f"{page}", "no id used twice", tab.js("__a11y.ids()"))
            c = tab.js("__a11y.contrast()")
            record(f"{page} ({th})", "text contrast", c["bad"], f"{c['checked']} pieces of text" + (f", {c['skipped']} over a picture not measured" if c["skipped"] else ""))
        toks = tab.js("__a11y.tokens()")
        record(f"tokens ({th})", "text tokens on surface tokens", [f"{t['pair']}: {t['ratio']}:1" for t in toks if not t["ok"]], f"{len(toks)} pairs, lowest {min(t['ratio'] for t in toks)}:1")
    theme(tab, "light")


def check_dialog(tab, label, open_js, sel, opener_js=None, tabs=14):
    """Open, Tab around (forwards and back), Escape, and see where the focus went."""
    bad = []
    tab.js("document.activeElement && document.activeElement.blur && 0")
    if opener_js:
        tab.js(f"({opener_js}).focus()")
    tab.js(open_js)
    if not tab.until(f"(() => {{ const d = document.querySelector({json.dumps(sel)}); return !!d && (d.open === undefined || d.open); }})()", 5):
        record("dialogs", label, ["it did not open"])
        return
    time.sleep(0.3)
    lib(tab)
    tab.shot("dialog-" + label.split(":")[0].replace(" ", "-").lower())
    record("dialogs", f"{label}: accessible names", tab.js(f"__a11y.names(document.querySelector({json.dumps(sel)}))"))
    c = tab.js(f"__a11y.contrast(document.querySelector({json.dumps(sel)}))")
    record("dialogs", f"{label}: text contrast", c["bad"], f"{c['checked']} pieces of text")
    if not tab.js(f"(() => {{ const d = document.querySelector({json.dumps(sel)}); return d.contains(document.activeElement); }})()"):
        bad.append("the focus is not inside it when it opens")
    labelled = tab.js(f"(() => {{ const d = document.querySelector({json.dumps(sel)}); const x = d.matches('dialog,[role=dialog]') ? d : d.querySelector('[role=dialog]'); return !!x && !!(x.getAttribute('aria-label') || document.getElementById(x.getAttribute('aria-labelledby') || '-')); }})()")
    if not labelled:
        bad.append("the dialog has no name")
    for i in range(tabs):
        tab.tab_key(shift=i >= tabs - 4)
        if not tab.js(f"__a11y.inside({json.dumps(sel)})"):
            bad.append(f"Tab number {i + 1} left it: focus on " + str(tab.js("__a11y.where(document.activeElement)")))
            break
    tab.esc()
    time.sleep(0.4)
    if tab.js(f"(() => {{ const d = document.querySelector({json.dumps(sel)}); return !!d && (d.open === undefined || d.open); }})()"):
        bad.append("Escape did not close it")
        tab.js(f"(() => {{ const d = document.querySelector({json.dumps(sel)}); if (d.close) d.close(); else d.remove(); }})()")
    elif opener_js and not tab.js(f"document.activeElement === ({opener_js})"):
        bad.append("the focus did not go back to what opened it: it is on " + str(tab.js("__a11y.where(document.activeElement)")))
    record("dialogs", f"{label}: focus stays inside, Escape closes, focus returns", bad)


def check_dialogs(tab):
    open_chat(tab)
    lib(tab)
    check_dialog(tab, "Settings", "document.querySelector('#settingsBtn').click()", "#modal", "document.querySelector('#settingsBtn')", tabs=40)
    check_dialog(tab, "Command palette", "document.dispatchEvent(new KeyboardEvent('keydown', {key: 'k', ctrlKey: true, bubbles: true}))", "#palette", "document.querySelector('#newConv')")
    check_dialog(tab, "Keyboard shortcuts", "document.dispatchEvent(new KeyboardEvent('keydown', {key: '?', bubbles: true}))", "#modal", "document.querySelector('#newConv')")
    check_dialog(tab, "Service status", "document.querySelector('#backendPill').click()", "#modal", "document.querySelector('#backendPill')")
    check_dialog(tab, "Confirm (put every setting back)", "(async () => { document.querySelector('#settingsBtn').click(); await new Promise(r => setTimeout(r, 300)); document.querySelector('#stResetAll').click(); })()", "#modal2", None, tabs=6)
    tab.js("document.querySelector('#modal').open && document.querySelector('#modal').close()")
    # The shortcut sheet opens from any page, not only from Chat.
    tab.go("files", "#fsList")
    tab.js("document.activeElement.blur(); document.dispatchEvent(new KeyboardEvent('keydown', {key: '?', bubbles: true}))")
    ok = tab.until("document.querySelector('#modal').open && /shortcut/i.test(document.querySelector('#modalContent').textContent)", 3)
    record("dialogs", "the shortcut sheet opens with ? on every page", [] if ok else ["? did nothing on the Files page"])
    tab.js("document.querySelector('#modal').open && document.querySelector('#modal').close()")


def check_escape_keeps_answer(tab):
    """Escape closes the dialog on top; it must not also stop the answer being written behind it."""
    if BASE:
        record("streaming", "Escape in a dialog does not stop the answer (skipped: needs the built-in stand-in, it would send a question)", [])
        return
    tab.go("chat", "#input")
    tab.js("document.querySelector('#newConv').click()")
    time.sleep(0.3)
    tab.js("(() => { const i = document.querySelector('#input'); i.focus(); i.value = 'Say forty words.'; i.dispatchEvent(new Event('input', {bubbles: true})); i.dispatchEvent(new KeyboardEvent('keydown', {key: 'Enter', bubbles: true})); })()")
    busy = "(document.querySelector('#sendBtn')?.getAttribute('aria-label') === 'Stop the answer')"
    bad = []
    if not tab.until(busy + " && /word3/.test(document.querySelector('#inner').innerText)", 10):
        bad.append("the answer did not start")
    else:
        live = tab.js("(() => { const m = document.querySelector('#inner .msg.bot'); return { busy: m.getAttribute('aria-busy'), say: document.querySelector('#chatSay').textContent }; })()")
        if live["busy"] != "true" or not live["say"]:
            bad.append(f"while writing: aria-busy={live['busy']}, announcement={live['say']!r}")
        tab.js("document.querySelector('#settingsBtn').click()")
        time.sleep(0.4)
        tab.esc()
        time.sleep(0.5)
        if tab.js("document.querySelector('#modal').open"):
            bad.append("Escape did not close Settings")
        if tab.js("!!document.querySelector('#inner .stopnote')") or not tab.js(busy + " || /finished answer/.test(document.querySelector('#inner').innerText)"):
            bad.append("Escape in Settings stopped the answer")
        # The page does not pull the reader back down while they scroll up to read.
        tab.js("(() => { const m = document.querySelector('#msgs'); m.scrollTop = 0; })()")
        # Stop works, and says so.
        tab.until("/word2\\d/.test(document.querySelector('#inner').innerText)", 8)
        tab.js("document.querySelector('#sendBtn').click()")
        if not tab.until("!!document.querySelector('#inner .stopnote')", 5):
            bad.append("the Stop button did not stop the answer")
    record("streaming", "an answer being written is announced, survives Escape in a dialog, and stops with Stop", bad)
    tab.until("!" + busy, 12)


def check_narrow(tab):
    tab.call("Emulation.setDeviceMetricsOverride", width=360, height=740, deviceScaleFactor=2, mobile=True)
    tab.call("Emulation.setTouchEmulationEnabled", enabled=True)
    time.sleep(0.5)
    for page in PAGES:
        page_ready(tab, page)
        tab.shot(f"{page}-360")
        record(f"{page} (360 px)", "nothing scrolls sideways", tab.js("__a11y.sideways()"))
        record(f"{page} (360 px)", "controls are at least 24 by 24 px", tab.js("__a11y.targets()"))
        record(f"{page} (360 px)", "accessible names", tab.js("__a11y.names()"))
    # Settings on a phone.
    tab.go("chat", "#input")
    tab.js("document.querySelector('#settingsTop').click()")
    tab.until("document.querySelector('#modal').open", 5)
    time.sleep(0.4)
    lib(tab)
    tab.shot("settings-360")
    record("settings (360 px)", "nothing scrolls sideways", tab.js("(() => { const d = document.querySelector('#modal'); const b = d.querySelector('.modal-body'); const out = __a11y.sideways(); if (b.scrollWidth > b.clientWidth + 1) out.push('the dialog scrolls sideways'); if (d.getBoundingClientRect().right > innerWidth + 1) out.push('the dialog is wider than the window'); return out; })()"))
    record("settings (360 px)", "controls are at least 24 by 24 px", tab.js("__a11y.targets()"))
    tab.js("document.querySelector('#modal').close()")
    tab.call("Emulation.setTouchEmulationEnabled", enabled=False)
    tab.call("Emulation.setDeviceMetricsOverride", width=1280, height=820, deviceScaleFactor=1, mobile=False)


def check_motion(tab):
    tab.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-reduced-motion", "value": "reduce"}])
    bad = []
    for page in ("chat", "learn"):
        page_ready(tab, page)
        time.sleep(0.5)
        bad += [f"{page}: {x}" for x in tab.js("__a11y.endless()")]
    record("motion", "nothing animates for ever when reduced motion is asked for", bad)
    tab.call("Emulation.setEmulatedMedia", features=[])
    # The colour scheme follows the computer when no theme was chosen.
    tab.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-color-scheme", "value": "dark"}])
    tab.js("delete document.documentElement.dataset.theme")
    time.sleep(0.3)
    dark = tab.js("(() => { const c = getComputedStyle(document.body).backgroundColor.match(/\\d+/g).map(Number); return { dark: c[0] + c[1] + c[2] < 200, scheme: getComputedStyle(document.documentElement).colorScheme }; })()")
    record("theme", "follows the computer's dark setting, and tells the browser (color-scheme)", [] if dark["dark"] and "dark" in dark["scheme"] else [f"background dark: {dark['dark']}, color-scheme: {dark['scheme']}"])
    tab.call("Emulation.setEmulatedMedia", features=[])


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


def check_stream_redraw(tab):
    """While an answer is written, the finished paragraphs stay as they are: only the one in progress is redrawn."""
    if BASE:
        return
    tab.go("chat", "#input")
    tab.js("document.querySelector('#newConv').click()")
    time.sleep(0.3)
    tab.js("(() => { const i = document.querySelector('#input'); i.focus(); i.value = 'Forty words again.'; i.dispatchEvent(new Event('input', {bubbles: true})); i.dispatchEvent(new KeyboardEvent('keydown', {key: 'Enter', bubbles: true})); })()")
    bad = []
    if not tab.until("!!document.querySelector('#inner .answer > .ans-done > p')", 15):
        bad.append("no finished paragraph was set apart while the answer was written")
    else:
        tab.js("window.__p1 = document.querySelector('#inner .answer > .ans-done > p'); window.__p1.dataset.keep = '1'; 0")
        tab.until("document.querySelectorAll('#inner .answer > .ans-done > p').length >= 2", 12)
        if not tab.js("window.__p1.isConnected && document.querySelector('#inner .answer > .ans-done > p') === window.__p1"):
            bad.append("the first paragraph was drawn again while later words arrived")
        carets = tab.js("document.querySelectorAll('#inner .answer .caret').length")
        if carets != 1:
            bad.append(f"{carets} writing marks shown while the answer is written (one expected)")
    busy = "(document.querySelector('#sendBtn')?.getAttribute('aria-label') === 'Stop the answer')"
    tab.until("!" + busy, 20)
    time.sleep(0.4)
    end = tab.js("(() => { const a = document.querySelector('#inner .msg.bot .answer'); return { parts: a.querySelectorAll('.ans-done, .ans-tail, .caret').length, text: a.innerText }; })()")
    if end["parts"] or "finished answer" not in end["text"]:
        bad.append(f"the finished answer was not drawn whole: {end}")
    record("streaming", "finished paragraphs are not redrawn as words arrive, and the answer is drawn whole at the end", bad)


def check_service_away(tab):
    """The service goes away, then comes back: the page says so, keeps what was typed, and a failed question can be asked again."""
    if BASE:
        record("service", "service away and back (skipped: needs the built-in stand-in)", [])
        return
    tab.go("chat", "#input")
    tab.js("document.querySelector('#newConv').click()")
    time.sleep(0.3)
    bad = []
    if tab.js("document.hidden"):
        record("service", "service away and back (skipped: this Chrome reports the page as hidden, and a hidden page asks the service nothing)", ["the page is hidden"])
        return
    MODE["service"] = "down"
    try:
        if not tab.until("(() => { const b = document.querySelector('#netBar'); return b && !b.hidden && /Cannot reach the service/.test(b.textContent); })()", 40):
            bad.append("no banner after the service went away (the pill says: " + str(tab.js("document.querySelector('#backendPill').textContent + ' | hidden page: ' + document.hidden")) + ")")
        if "Offline" not in (tab.js("document.querySelector('#backendPill').textContent") or ""):
            bad.append("the status pill does not say Offline")
        bad += [f"banner: {x}" for x in tab.js("__a11y.names(document.querySelector('#netBar'))")]
        tab.js("(() => { const i = document.querySelector('#input'); i.focus(); i.value = 'Asked while away.'; i.dispatchEvent(new Event('input', {bubbles: true})); i.dispatchEvent(new KeyboardEvent('keydown', {key: 'Enter', bubbles: true})); })()")
        if not tab.until("!!document.querySelector('#inner .msg.bot .notice.bad[role=alert] [data-a=regen]')", 15):
            bad.append("a question that could not be sent shows no error with a Try again button")
        elif not tab.js("/could not be reached/.test(document.querySelector('#inner .msg.bot .notice.bad').textContent)"):
            bad.append("the error does not say the service could not be reached: " + tab.js("document.querySelector('#inner .msg.bot .notice.bad').textContent"))
        for pg, sel in (("files", "#fsRetry"), ("knowledge", "#view .notice.bad button, #view .empty button, #view [role=alert] button")):
            tab.go(pg)
            if not tab.until(f"!!document.querySelector({json.dumps(sel)})", 20):
                bad.append(f"{pg}: a page that could not load shows no Try again button")
    finally:
        MODE["service"] = "ok"
    if not tab.until("document.querySelector('#netBar').hidden && document.querySelector('#backendPill').textContent.includes('Ready')", 20):
        bad.append("the banner stayed after the service came back")
    if not tab.until("!!document.querySelector('#kbList .kb-item') && !document.querySelector('#routeRetry')", 20):
        bad.append("the page that failed did not load by itself when the service came back")
    # The same in Chat, where the page is not drawn again (a question that failed stays, with its Try again).
    tab.go("chat", "#input")
    tab.js("document.querySelector('#newConv').click()")
    MODE["service"] = "down"
    try:
        tab.js("(() => { const i = document.querySelector('#input'); i.focus(); i.value = 'Asked while away.'; i.dispatchEvent(new Event('input', {bubbles: true})); i.dispatchEvent(new KeyboardEvent('keydown', {key: 'Enter', bubbles: true})); })()")
        if not tab.until("!!document.querySelector('#inner .msg.bot .notice.bad[role=alert] [data-a=regen]')", 15):
            bad.append("a question that could not be sent shows no error with a Try again button")
        tab.until("document.querySelector('#backendPill').textContent.includes('Offline')", 20)
    finally:
        MODE["service"] = "ok"
    tab.until("document.querySelector('#backendPill').textContent.includes('Ready')", 20)
    time.sleep(0.5)
    if not tab.js("!!document.querySelector('#inner .msg.bot .notice.bad [data-a=regen]')"):
        bad.append("the failed question was taken off the page when the service came back")
    else:
        tab.js("document.querySelector('#inner .msg.bot .notice.bad [data-a=regen]').click()")
        if not tab.until("/finished answer/.test(document.querySelector('#inner').innerText)", 30):
            bad.append("Try again did not get an answer once the service was back")
    MODE["service"] = "none"
    try:
        tab.js("document.dispatchEvent(new Event('visibilitychange'))")
        if not tab.until("(() => { const b = document.querySelector('#netBar'); return b && !b.hidden && !!b.querySelector('#netModels'); })()", 20):
            bad.append("no banner with a way to the models when no model is ready")
    finally:
        MODE["service"] = "ok"
    tab.js("document.querySelector('#netRetry')?.click()")
    if not tab.until("document.querySelector('#netBar').hidden", 20):
        bad.append("the no-model banner stayed after a model was ready")
    record("service", "service away, no model ready, and back: banner, error with Try again, recovery", bad)


def check_menus(tab):
    """A menu opened from a button closes on Escape and gives the focus back; Escape there does nothing else."""
    tab.go("chat", "#input")
    bad = []
    tab.until("!!document.querySelector('#convList .conv')", 10)
    tab.js("document.querySelector('#convList .conv')?.click()")  # the menu belongs to an open chat
    tab.until("!!document.querySelector('#tbMenu') && document.querySelector('#tbMenu').offsetParent !== null", 10)
    if tab.js("!!document.querySelector('#tbMenu') && document.querySelector('#tbMenu').offsetParent !== null"):
        tab.js("document.querySelector('#tbMenu').focus(); document.querySelector('#tbMenu').click()")
        time.sleep(0.3)
        if tab.js("document.querySelector('#tbPop').hidden"):
            bad.append("the chat menu did not open")
        elif not tab.js("document.querySelector('#tbPop').contains(document.activeElement)"):
            bad.append("focus did not move into the chat menu")
        tab.key("ArrowDown", "ArrowDown", 40)
        tab.esc()
        time.sleep(0.2)
        if not tab.js("document.querySelector('#tbPop').hidden"):
            bad.append("Escape did not close the chat menu")
        elif tab.js("document.activeElement?.id") != "tbMenu":
            bad.append("focus did not return to the menu button: " + str(tab.js("__a11y.where ? '' : ''") or "") + str(tab.js("document.activeElement?.id || document.activeElement?.tagName")))
        if tab.js("document.querySelector('#tbMenu').getAttribute('aria-expanded')") != "false":
            bad.append("the menu button still says expanded")
    else:
        bad.append("no chat menu button to test")
    record("menus", "the chat menu: focus moves in, Escape closes, focus returns", bad)


ERR_HOOK = """(() => { const add = (m) => { try { const a = JSON.parse(sessionStorage.getItem('__errs') || '[]'); a.push(String(m).slice(0, 300)); sessionStorage.setItem('__errs', JSON.stringify(a.slice(0, 20))); } catch {} };
  addEventListener('error', (e) => add((e.message || 'error') + ' @ ' + (e.filename || '').split('/').pop() + ':' + e.lineno));
  addEventListener('unhandledrejection', (e) => add('unhandled: ' + (e.reason?.message || e.reason))); })()"""


def main():
    global BASE
    if OUT:
        os.makedirs(OUT, exist_ok=True)
    server = None
    stub = BASE is None
    if stub:
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Stub)
        server.daemon_threads = True
        threading.Thread(target=server.serve_forever, daemon=True).start()
        base = f"http://127.0.0.1:{server.server_address[1]}"
    else:
        base = BASE
    port = free_port()
    prof = tempfile.mkdtemp(prefix="nafs-a11y-")
    chrome = subprocess.Popen([CHROME, "--headless=new", *(["--no-sandbox"] if os.geteuid() == 0 else []), f"--remote-debugging-port={port}", f"--user-data-dir={prof}", "--no-first-run",
                               "--no-default-browser-check", "--window-size=1280,820", "about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    errors = []
    try:
        page = None
        for _ in range(80):
            try:
                tabs = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{port}/json", timeout=2).read())
                page = next(t for t in tabs if t.get("type") == "page")
                break
            except Exception:
                time.sleep(0.5)
        if not page:
            sys.exit("a11y: Chrome did not start")
        tab = Tab(page["webSocketDebuggerUrl"])
        tab.call("Page.enable")
        tab.call("Runtime.enable")
        tab.call("Emulation.setDeviceMetricsOverride", width=1280, height=820, deviceScaleFactor=1, mobile=False)
        # A headless page can count as hidden, and the UI rightly asks the service nothing while it is hidden.
        tab.call("Emulation.setFocusEmulationEnabled", enabled=True)
        tab.call("Page.bringToFront")
        tab.call("Page.addScriptToEvaluateOnNewDocument", source=ERR_HOOK)
        tab.call("Page.addScriptToEvaluateOnNewDocument", source=JS_LIB)  # the measuring helpers, on every load
        tab.call("Page.navigate", url=base + "/#/chat")
        if not tab.until("document.querySelector('#backendPill')?.textContent.includes('Ready')", 60):
            print("a11y: the service did not report Ready; checking the pages as they are", flush=True)
        tab.js("localStorage.setItem('nafs.advanced', 'false'); localStorage.setItem('nafs.conv', 'null')")
        for step in (check_pages, check_dialogs, check_menus, check_escape_keeps_answer, check_stream_redraw, check_service_away, check_narrow, check_motion):
            if ONLY and not any(o in step.__name__ for o in ONLY):
                continue
            try:
                step(tab)
            except Exception as e:  # a broken step is a failure in the report, not a crash
                errors.append(f"{step.__name__}: {e!r}")
                record("run", step.__name__, [repr(e)])
        errs = tab.js("JSON.parse(sessionStorage.getItem('__errs') || '[]')") or []
        record("run", "no uncaught script error", errs)
    finally:
        chrome.terminate()
        try:
            chrome.wait(timeout=10)
        except Exception:
            chrome.kill()
        shutil.rmtree(prof, ignore_errors=True)
        if server:
            server.shutdown()
    passed = sum(r["ok"] for r in results)
    if OUT:
        json.dump({"pass": passed, "total": len(results), "base": base if not stub else "built-in stand-in", "checks": results}, open(os.path.join(OUT, "report.json"), "w"), indent=2)
        md = f"# Web accessibility check\n\n{passed} of {len(results)} checks passed.\n\n| Where | Check | Result | Detail |\n|---|---|---|---|\n"
        for r in results:
            d = r["detail"] if isinstance(r["detail"], str) else "<br>".join(str(x).replace("|", "/") for x in r["detail"][:12])
            md += f"| {r['group']} | {r['name']} | {'pass' if r['ok'] else '**fail**'} | {d} |\n"
        open(os.path.join(OUT, "report.md"), "w").write(md)
    print(f"a11y: {passed} of {len(results)} checks passed" + (f"; report in {OUT}" if OUT else ""))
    sys.exit(0 if passed == len(results) else 1)


if __name__ == "__main__":
    main()
