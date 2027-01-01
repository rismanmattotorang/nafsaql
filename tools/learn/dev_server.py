#!/usr/bin/env python3
"""A development stand-in for the gateway's Learn API (Phase 43), so the Learn page can be built and tested alone.

Serves on 127.0.0.1:8095:
  /                       tools/learn/dev_index.html (mounts learn.js the way app.js does; ?theme=dark for dark)
  /<asset>                rust/crates/nafs-web/assets/<asset> (app.css, render.js, learn.js, learn.css, ...)
  GET /v1/learn/course    learn/course.json plus `index` built from the lesson files (as the gateway does)
  GET /v1/learn/lessons/{id}, GET /v1/learn/glossary, GET /learn/figures/{anim}/{file}
  GET /v1/learn/progress, PUT /v1/learn/progress/{id} -> 204   (kept in memory; --progress FILE to start from one)

Usage: python3 tools/learn/dev_server.py [--port 8095] [--progress FILE]
Then open http://127.0.0.1:8095/#/learn . Never binds to anything but 127.0.0.1.
"""
import http.server, json, os, re, sys, threading

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ASSETS = os.path.join(ROOT, "rust", "crates", "nafs-web", "assets")
LEARN = os.environ.get("NAFS_LEARN_DIR", os.path.join(ROOT, "learn"))
DEV_INDEX = os.path.join(ROOT, "tools", "learn", "dev_index.html")
PROGRESS = {}
LOCK = threading.Lock()
TYPES = {".js": "text/javascript", ".css": "text/css", ".html": "text/html; charset=utf-8", ".svg": "image/svg+xml",
         ".webp": "image/webp", ".json": "application/json"}
ID = re.compile(r"^[a-z][0-9]{1,3}$")
FILE = re.compile(r"^[a-z0-9-]+/[a-z0-9-]+\.webp$")


def course():
    c = json.load(open(os.path.join(LEARN, "course.json"), encoding="utf-8"))
    idx = {}
    for t in c.get("tracks", []):
        for lid in t.get("lessons", []):
            L = json.load(open(os.path.join(LEARN, "lessons", lid + ".json"), encoding="utf-8"))
            idx[lid] = {k: L.get(k) for k in ("title", "mins", "blurb", "track", "keywords", "terms", "prereq")}
    c["index"] = idx
    return c


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def send(self, code, body=b"", ctype="application/json"):
        self.send_response(code)
        if body:
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Security-Policy", "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:")
        self.end_headers()
        if body:
            self.wfile.write(body)

    def json(self, obj):
        self.send(200, json.dumps(obj).encode())

    def file(self, path):
        if not os.path.isfile(path):
            return self.send(404, b'{"message":"not found"}')
        self.send(200, open(path, "rb").read(), TYPES.get(os.path.splitext(path)[1], "application/octet-stream"))

    def do_GET(self):
        p = self.path.split("?", 1)[0]
        if p in ("/", "/index.html"):
            return self.file(DEV_INDEX)
        if p == "/dev_learn.js":
            return self.file(os.path.join(ROOT, "tools", "learn", "dev_learn.js"))
        if p == "/v1/learn/course":
            return self.json(course())
        if p == "/v1/learn/glossary":
            return self.file(os.path.join(LEARN, "glossary.json"))
        if p == "/v1/learn/progress":
            with LOCK:
                return self.json(PROGRESS)
        m = re.match(r"^/v1/learn/lessons/([^/]+)$", p)
        if m:
            return self.file(os.path.join(LEARN, "lessons", m.group(1) + ".json")) if ID.match(m.group(1)) else self.send(404)
        m = re.match(r"^/learn/figures/(.+)$", p)
        if m:
            return self.file(os.path.join(LEARN, "figures", m.group(1))) if FILE.match(m.group(1)) else self.send(404)
        name = p.lstrip("/")
        if "/" not in name and name:
            return self.file(os.path.join(ASSETS, name))
        self.send(404)

    def do_PUT(self):
        m = re.match(r"^/v1/learn/progress/([^/]+)$", self.path.split("?", 1)[0])
        if not m or not ID.match(m.group(1)):
            return self.send(404)
        n = int(self.headers.get("Content-Length") or 0)
        try:
            obj = json.loads(self.rfile.read(n) or b"null")
            assert isinstance(obj, dict)
        except Exception:
            return self.send(400, b'{"message":"the body must be a JSON object"}')
        with LOCK:
            PROGRESS[m.group(1)] = obj
        self.send(204)


def main():
    a = sys.argv[1:]
    if "-h" in a or "--help" in a:
        print(__doc__)
        return
    port = int(a[a.index("--port") + 1]) if "--port" in a else 8095
    if "--progress" in a:
        PROGRESS.update(json.load(open(a[a.index("--progress") + 1])))
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", port), H)
    print(f"learn dev server on http://127.0.0.1:{port}/#/learn")
    srv.serve_forever()


if __name__ == "__main__":
    main()
