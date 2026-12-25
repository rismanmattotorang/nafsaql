#!/usr/bin/env python3
"""Conformance session for the Nafs-Aql MCP server (docs/spec/mcp_server_spec.md).

Starts `nafs-mcp --stdio`, runs a scripted session and prints PASS, FAIL or SKIP per check.
Exit status is 0 when nothing failed.

The server needs a gateway behind it. If one answers at --gateway (default http://127.0.0.1:8080)
it is used, and the checks that call a model are skipped unless --with-models is given (a careful
answer can take minutes on a CPU). Otherwise a small stand-in gateway is started in this process,
so the script needs no models at all.

    python3 scripts/mcp_conformance.py                    # debug build, live gateway or stand-in
    python3 scripts/mcp_conformance.py --mock             # always the stand-in
    python3 scripts/mcp_conformance.py --bin rust/target/release/nafs-mcp --with-models

Standard library only.
"""
import argparse
import json
import os
import queue
import subprocess
import sys
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MODERN = "2026-07-28"
PV = "io.modelcontextprotocol/protocolVersion"
CAPS = "io.modelcontextprotocol/clientCapabilities"
WRITE_TOOLS = {"fs_write", "memory_add", "memory_forget", "code_agent", "code_run_stop"}


# ----------------------------------------------------------------------------- stand-in gateway

class MockGateway(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    dropped = threading.Event()

    def log_message(self, *args):
        pass

    def _json(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def _body(self):
        n = int(self.headers.get("Content-Length") or 0)
        return json.loads(self.rfile.read(n) or b"{}")

    def do_GET(self):
        u = urlparse(self.path)
        q = {k: v[0] for k, v in parse_qs(u.query).items()}
        if u.path == "/healthz":
            return self._json(200, {"status": "ok", "backend": "mock",
                                    "backends": {"system1": "ready", "system2": "ready"}})
        if u.path == "/v1/system":
            return self._json(200, {"version": "0.3.0", "active_backend": "mock", "uptime_s": 1, "inflight": 0,
                                    "auth_enabled": False, "knowledge": {"enabled": True},
                                    "security": {"sandbox_isolation": True}})
        if u.path == "/v1/kb":
            return self._json(200, {"bases": [{"id": "papers", "name": "Papers", "documents": 2}]})
        if u.path == "/v1/fs/ls":
            uri = q.get("uri", "nafs://")
            if uri == "nafs://":
                items = [{"uri": "nafs://" + s, "name": s, "dir": True, "l0": s}
                         for s in ("kb", "memory", "skills", "sessions")]
            elif uri == "nafs://kb":
                items = [{"uri": "nafs://kb/papers", "name": "papers", "dir": True, "l0": "Research papers"}]
            else:
                return self._json(404, {"code": "E_NOT_FOUND", "message": "no such folder"})
            return self._json(200, {"uri": uri, "parent": None, "items": items})
        if u.path == "/v1/fs/read":
            if q.get("uri") == "nafs://memory/profile/name":
                return self._json(200, {"uri": q["uri"], "kind": "memory", "level": 2,
                                        "content": "The user is called Ada.", "meta": {}})
            return self._json(404, {"code": "E_NOT_FOUND", "message": "nothing at this address"})
        return self._json(404, {"code": "E_NOT_FOUND", "message": "no such route"})

    def do_POST(self):
        u = urlparse(self.path)
        body = self._body()
        if u.path.startswith("/v1/kb/") and u.path.endswith("/search"):
            if u.path.split("/")[3] != "papers":
                return self._json(404, {"code": "E_KB_NOT_FOUND", "message": "no such knowledge base"})
            return self._json(200, {"query": body.get("query"), "hits": [
                {"rank": 1, "score": 1.0, "document": "dual-process.pdf", "text": "A passage."}]})
        if u.path == "/v1/chat/stream":
            return self._chat(body)
        return self._json(404, {"code": "E_NOT_FOUND", "message": "no such route"})

    def _chat(self, body):
        question = body["messages"][-1]["content"]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()

        def event(name, data):
            frame = "event: %s\ndata: %s\n\n" % (name, json.dumps({"event": name, "data": data}))
            self.wfile.write(frame.encode())
            self.wfile.flush()

        try:
            event("start", {"request_id": "r", "conversation_id": None, "domain": "math", "backend": "mock"})
            event("phase", {"state": "drafting", "label": "Drafting with System 1"})
            if "slow" in question:
                # Keep the turn open until the caller goes away; a write to a closed socket ends it.
                for _ in range(600):
                    time.sleep(0.1)
                    self.wfile.write(b": keep-alive\n\n")
                    self.wfile.flush()
            event("token", {"text": "4", "mode": "fast", "reasoning": False, "round": 0})
            event("done", {"reply_id": "00000000-0000-0000-0000-000000000001", "conversation_id": None,
                           "decision_id": "00000000-0000-0000-0000-000000000002", "reasoning_mode": "fast",
                           "assurance": "unverified", "message": {"role": "assistant", "content": "4"},
                           "usage": {"prompt_tokens": 1, "completion_tokens": 1, "reasoning_tokens": 0,
                                     "wall_ms": 1, "model_calls": 1, "verifier_calls": 0},
                           "domain": "math", "degraded": False})
        except (BrokenPipeError, ConnectionResetError):
            MockGateway.dropped.set()
        self.close_connection = True


def start_mock():
    server = ThreadingHTTPServer(("127.0.0.1", 0), MockGateway)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return "http://127.0.0.1:%d" % server.server_address[1]


def gateway_is_up(url):
    try:
        with urllib.request.urlopen(url + "/healthz", timeout=3) as r:
            return r.status == 200
    except Exception:
        return False


# ----------------------------------------------------------------------------- the MCP client side

class Session:
    def __init__(self, binary, gateway, extra_env=None):
        env = dict(os.environ)
        for k in ("NAFS_MCP_ALLOW_WRITE", "NAFS_MCP_TOOLSETS"):
            env.pop(k, None)
        env["NAFS_GATEWAY_URL"] = gateway
        env.update(extra_env or {})
        self.proc = subprocess.Popen([binary, "--stdio"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.PIPE, env=env)
        self.lines = queue.Queue()
        self.bad_lines = []
        self.stderr = []
        threading.Thread(target=self._read_out, daemon=True).start()
        threading.Thread(target=self._read_err, daemon=True).start()
        self.next_id = 0

    def _read_out(self):
        for raw in self.proc.stdout:
            try:
                msg = json.loads(raw)
                if not isinstance(msg, dict) or msg.get("jsonrpc") != "2.0":
                    raise ValueError("not a JSON-RPC message")
                self.lines.put(msg)
            except ValueError:
                self.bad_lines.append(raw[:200])
        self.lines.put(None)

    def _read_err(self):
        for raw in self.proc.stderr:
            self.stderr.append(raw.decode(errors="replace"))

    def send_raw(self, text):
        self.proc.stdin.write(text.encode() + b"\n")
        self.proc.stdin.flush()

    def send(self, msg):
        self.send_raw(json.dumps(msg))

    def read(self, timeout=20.0):
        try:
            return self.lines.get(timeout=timeout)
        except queue.Empty:
            return None

    def request(self, method, params=None, timeout=20.0, modern=False, collect=None):
        """Send one request and return its response; notifications seen on the way go to `collect`."""
        self.next_id += 1
        rid = self.next_id
        params = dict(params or {})
        if modern:
            meta = dict(params.get("_meta") or {})
            meta[PV] = MODERN
            meta[CAPS] = {}
            params["_meta"] = meta
        self.send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
        deadline = time.time() + timeout
        while time.time() < deadline:
            msg = self.read(max(0.05, deadline - time.time()))
            if msg is None:
                return None
            if msg.get("id") == rid and "method" not in msg:
                return msg
            if collect is not None:
                collect.append(msg)
        return None

    def call(self, name, arguments=None, **kw):
        return self.request("tools/call", {"name": name, "arguments": arguments or {}, **kw.pop("extra", {})}, **kw)

    def close(self):
        try:
            self.proc.stdin.close()
        except OSError:
            pass
        try:
            return self.proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            return None


class Report:
    def __init__(self):
        self.failed = 0
        self.passed = 0
        self.skipped = 0

    def check(self, name, ok, detail=""):
        if ok:
            self.passed += 1
            print("PASS  %s" % name)
        else:
            self.failed += 1
            print("FAIL  %s%s" % (name, ("  -- " + str(detail)[:300]) if detail else ""))

    def skip(self, name, why):
        self.skipped += 1
        print("SKIP  %s  -- %s" % (name, why))


def err_code(msg):
    return (msg or {}).get("error", {}).get("code")


def result(msg):
    return (msg or {}).get("result") or {}


def run(args):
    binary = args.bin or os.path.join(ROOT, "rust", "target", "debug", "nafs-mcp")
    if not os.path.exists(binary):
        print("nafs-mcp is not built at %s (run: cd rust && cargo build -p nafs-mcp)" % binary)
        return 2
    live = (not args.mock) and gateway_is_up(args.gateway)
    gateway = args.gateway if live else start_mock()
    models = args.with_models or not live
    print("server:  %s" % binary)
    print("gateway: %s (%s)\n" % (gateway, "live" if live else "stand-in"))

    rep = Report()
    s = Session(binary, gateway)

    # --- 2026-07-28: no handshake -------------------------------------------------------------
    r = s.request("server/discover", modern=True)
    res = result(r)
    rep.check("discover answers without a handshake", MODERN in res.get("supportedVersions", []), r)
    rep.check("discover result is complete and names the server",
              res.get("resultType") == "complete"
              and res.get("_meta", {}).get("io.modelcontextprotocol/serverInfo", {}).get("name") == "nafs-aql", r)
    rep.check("discover carries caching hints",
              isinstance(res.get("ttlMs"), int) and res.get("cacheScope") in ("public", "private"), r)
    r = s.request("tools/list", {"_meta": {PV: "2030-01-01", CAPS: {}}})
    rep.check("an unknown version is refused with -32022 and the supported list",
              err_code(r) == -32022 and MODERN in r["error"].get("data", {}).get("supported", []), r)
    r = s.request("tools/list", {"_meta": {PV: MODERN}})
    rep.check("missing clientCapabilities is -32602", err_code(r) == -32602, r)
    r = s.request("ping", modern=True)
    rep.check("ping does not exist in 2026-07-28 (-32601)", err_code(r) == -32601, r)
    r = s.request("tools/list", modern=True)
    rep.check("modern tools/list is complete with caching hints",
              result(r).get("resultType") == "complete" and "ttlMs" in result(r), r)

    # --- handshake revisions ------------------------------------------------------------------
    r = s.request("tools/list")
    rep.check("a legacy request before initialize is refused (-32600)", err_code(r) == -32600, r)
    r = s.request("initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                                 "clientInfo": {"name": "mcp_conformance", "version": "1"}})
    res = result(r)
    rep.check("initialize echoes 2025-11-25", res.get("protocolVersion") == "2025-11-25", r)
    caps = res.get("capabilities", {})
    rep.check("capabilities name tools, resources and prompts",
              all(k in caps for k in ("tools", "resources", "prompts")), caps)
    rep.check("no deprecated logging capability", "logging" not in caps, caps)
    s.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
    r = s.request("ping")
    rep.check("ping answers {} and the notification got no reply", r is not None and r.get("result") == {}, r)

    # --- tools --------------------------------------------------------------------------------
    r = s.request("tools/list")
    tools = result(r).get("tools", [])
    names = [t.get("name") for t in tools]
    rep.check("tools/list returns tools", len(tools) > 0, r)
    rep.check("every tool has an object input schema, an output schema and annotations",
              all(t.get("inputSchema", {}).get("type") == "object" and t.get("outputSchema", {}).get("type") == "object"
                  and isinstance(t.get("annotations", {}).get("readOnlyHint"), bool) for t in tools))
    rep.check("no write tool is offered by default", not (WRITE_TOOLS & set(names)), names)
    rep.check("tools/list is the same on a second call", result(s.request("tools/list")).get("tools") == tools)
    r = s.request("tools/list", {"cursor": "not-a-cursor"})
    rep.check("an invalid cursor is -32602", err_code(r) == -32602, r)
    r = s.call("no_such_tool")
    rep.check("an unknown tool is a protocol error (-32602)", err_code(r) == -32602, r)
    r = s.call("fs_write", {"uri": "nafs://memory/profile/x", "content": "x"})
    rep.check("a write tool is refused without --allow-write",
              err_code(r) == -32602 and "--allow-write" in r["error"]["message"], r)
    r = s.call("kb_search", {"kb": "papers"})
    rep.check("bad arguments are a tool error the model can read",
              result(r).get("isError") is True and "Invalid arguments" in result(r)["content"][0]["text"], r)
    r = s.call("system_status")
    res = result(r)
    rep.check("system_status returns structured content and the same data as text",
              res.get("isError") is False and "status" in res.get("structuredContent", {})
              and json.loads(res["content"][0]["text"]) == res["structuredContent"], r)
    r = s.call("kb_list")
    if result(r).get("isError") is False:
        rep.check("kb_list lists knowledge bases", isinstance(result(r)["structuredContent"].get("bases"), list), r)
    elif live:
        rep.skip("kb_list lists knowledge bases", "the live gateway has no knowledge service: "
                 + result(r).get("content", [{}])[0].get("text", "")[:120])
    else:
        rep.check("kb_list lists knowledge bases", False, r)
    r = s.call("fs_ls")
    rep.check("fs_ls lists the context root",
              result(r).get("isError") is False and isinstance(result(r)["structuredContent"].get("items"), list), r)

    # --- resources ----------------------------------------------------------------------------
    r = s.request("resources/list")
    uris = [x.get("uri") for x in result(r).get("resources", [])]
    rep.check("resources/list includes the status resource and the context root",
              "nafs-aql://status" in uris and "nafs://" in uris, uris)
    r = s.request("resources/templates/list")
    rep.check("resource templates include nafs://{+path}",
              "nafs://{+path}" in [t.get("uriTemplate") for t in result(r).get("resourceTemplates", [])], r)
    r = s.request("resources/read", {"uri": "nafs-aql://status"})
    contents = result(r).get("contents", [{}])
    rep.check("the status resource reads as JSON",
              contents[0].get("mimeType") == "application/json" and "status" in json.loads(contents[0].get("text", "{}")), r)
    r = s.request("resources/read", {"uri": "nafs-aql://no-such-thing"})
    rep.check("a missing resource is -32002 for a handshake client", err_code(r) == -32002, r)
    r = s.request("resources/read", {"uri": "nafs-aql://no-such-thing"}, modern=True)
    rep.check("a missing resource is -32602 under 2026-07-28", err_code(r) == -32602, r)

    # --- prompts ------------------------------------------------------------------------------
    r = s.request("prompts/list")
    prompts = [p.get("name") for p in result(r).get("prompts", [])]
    rep.check("prompts/list returns prompts", "answer_from_knowledge" in prompts, r)
    r = s.request("prompts/get", {"name": "answer_from_knowledge", "arguments": {"question": "What is X?", "kb": "papers"}})
    msgs = result(r).get("messages", [{}])
    rep.check("prompts/get fills the template",
              msgs[0].get("role") == "user" and "What is X?" in msgs[0].get("content", {}).get("text", ""), r)
    r = s.request("prompts/get", {"name": "answer_from_knowledge", "arguments": {}})
    rep.check("a missing prompt argument is -32602", err_code(r) == -32602, r)

    # --- malformed input ----------------------------------------------------------------------
    s.send_raw("{this is not json")
    r = s.read()
    rep.check("bad JSON is -32700 with no id", err_code(r) == -32700 and "id" not in r, r)
    s.send_raw(json.dumps([{"jsonrpc": "2.0", "id": 1, "method": "ping"}]))
    rep.check("a batch is refused (-32600)", err_code(s.read()) == -32600)
    r = s.request("no/such/method")
    rep.check("an unknown method is -32601", err_code(r) == -32601, r)

    # --- a model turn, progress and cancellation -----------------------------------------------
    if models:
        notes = []
        r = s.call("ask", {"question": "What is 2 + 2? Answer with the number only.", "mode": "fast", "max_tokens": 16},
                   extra={"_meta": {"progressToken": "conf-1"}}, timeout=args.turn_timeout, collect=notes)
        res = result(r)
        rep.check("ask returns an answer with its path and assurance",
                  res.get("isError") is False and res["structuredContent"].get("answer", "") != ""
                  and "assurance" in res["structuredContent"] and "reasoning_mode" in res["structuredContent"], r)
        prog = [n["params"] for n in notes if n.get("method") == "notifications/progress"]
        values = [p.get("progress") for p in prog]
        rep.check("progress notifications arrive before the answer and only go up",
                  len(prog) >= 1 and all(p.get("progressToken") == "conf-1" for p in prog)
                  and values == sorted(values) and len(set(values)) == len(values), notes[:3])
    else:
        rep.skip("ask returns an answer with its path and assurance", "calls a model; pass --with-models")
        rep.skip("progress notifications arrive before the answer and only go up", "calls a model; pass --with-models")

    if not live:
        s.send({"jsonrpc": "2.0", "id": "slow-1", "method": "tools/call",
                "params": {"name": "ask", "arguments": {"question": "a slow one"}, "_meta": {"progressToken": "c"}}})
        first = s.read(10)
        # Let the progress lines that were already on their way arrive, so the silence checked below is the
        # silence after the cancellation.
        time.sleep(0.5)
        while s.read(0.05) is not None:
            pass
        s.send({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": "slow-1", "reason": "test"}})
        quiet = s.read(1.0) is None
        rep.check("a cancelled request sends nothing more",
                  first is not None and first.get("method") == "notifications/progress" and quiet, first)
        rep.check("the gateway sees the cancelled turn close", MockGateway.dropped.wait(5))
        r = s.request("ping")
        rep.check("the connection still works after a cancellation", r is not None and r.get("result") == {}, r)
    else:
        for name in ("a cancelled request sends nothing more", "the gateway sees the cancelled turn close",
                     "the connection still works after a cancellation"):
            rep.skip(name, "needs the stand-in gateway; run with --mock")

    # --- shutdown and stream hygiene ------------------------------------------------------------
    code = s.close()
    rep.check("the server exits cleanly when stdin closes", code == 0, "exit status %r" % code)
    rep.check("stdout carried nothing but JSON-RPC messages", not s.bad_lines, s.bad_lines[:2])
    rep.check("logs went to stderr", any("nafs-mcp" in line for line in s.stderr), s.stderr[:2])

    # --- the write switch -----------------------------------------------------------------------
    w = Session(binary, gateway, {"NAFS_MCP_ALLOW_WRITE": "true"})
    w.request("initialize", {"protocolVersion": "2025-11-25", "capabilities": {}})
    names = {t.get("name") for t in result(w.request("tools/list")).get("tools", [])}
    rep.check("NAFS_MCP_ALLOW_WRITE offers the write tools", WRITE_TOOLS <= names, sorted(names))
    w.close()

    print("\n%d passed, %d failed, %d skipped" % (rep.passed, rep.failed, rep.skipped))
    return 1 if rep.failed else 0


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--bin", help="path to nafs-mcp (default: rust/target/debug/nafs-mcp)")
    ap.add_argument("--gateway", default=os.environ.get("NAFS_GATEWAY_URL", "http://127.0.0.1:8080"))
    ap.add_argument("--mock", action="store_true", help="use the stand-in gateway even when a live one is up")
    ap.add_argument("--with-models", action="store_true", help="on a live gateway, also run the checks that call a model")
    ap.add_argument("--turn-timeout", type=float, default=600.0, help="seconds to wait for a model turn")
    sys.exit(run(ap.parse_args()))
