#!/usr/bin/env python3
"""Load and concurrency test of the gateway that needs no model (Phase 47, docs/spec/nonfunctional_spec.md).

It starts a mock model server (every call waits, then fails) and a gateway of its own on free ports, with its own
database in a temporary directory, and checks what a busy or stopping gateway must do:

  L1  a burst far above `max_inflight_requests` is answered at once with 503 + Retry-After, never queued without bound
  L2  after the burst no slot is held (`/readyz` inflight = 0) and the next request is admitted
  L3  a client that disconnects mid-request frees its slot and the call to the model server is dropped
  L4  a token is held to its burst and rate, with Retry-After (429)
  L5  model-free routes stay fast while chat requests are held (p95 reported)
  L6  SIGTERM: the request in flight finishes, then the process exits; an open idle connection does not hold it
  L7  SIGTERM with a request that outlives `shutdown_grace_s`: the process exits at the grace, not later

Nothing here touches a running gateway, a model or the project's data.
Usage: python3 -I scripts/gateway_load_test.py [--bin rust/target/release/nafs-gateway] [--burst 200]
Exit code 0 when every check passes."""
import concurrent.futures, http.client, http.server, json, os, re, shutil, signal, socket, subprocess, sys, tempfile, threading, time

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
def arg(name, default):
    return sys.argv[sys.argv.index(name) + 1] if name in sys.argv else default
if "-h" in sys.argv or "--help" in sys.argv:
    print(__doc__); sys.exit(0)
BIN = arg("--bin", "")
if not BIN:
    for c in ("rust/target/release/nafs-gateway", "rust/target/debug/nafs-gateway"):
        if os.path.exists(os.path.join(ROOT, c)):
            BIN = os.path.join(ROOT, c); break
if not BIN or not os.path.exists(BIN):
    print("no gateway binary: build one (cd rust && cargo build -p nafs-gateway) or pass --bin"); sys.exit(2)
BIN = os.path.abspath(BIN)
BURST = int(arg("--burst", "200"))
CAP, TOKEN = 4, "load-test-token-0123456789"
results = []
def check(id_, desc, ok, detail):
    results.append(bool(ok)); print(f"{'PASS' if ok else 'FAIL'}  {id_}  {desc}: {detail}", flush=True)

def free_port():
    s = socket.socket(); s.bind(("127.0.0.1", 0)); p = s.getsockname()[1]; s.close(); return p

# ---- the mock model server: every call waits HOLD seconds, then answers 500
class Mock(http.server.BaseHTTPRequestHandler):
    hold, active, peak, hits, lock = 1.0, 0, 0, 0, threading.Lock()
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def _serve(self):
        n = int(self.headers.get("Content-Length") or 0)
        if n: self.rfile.read(n)
        with Mock.lock:
            Mock.active += 1; Mock.hits += 1; Mock.peak = max(Mock.peak, Mock.active)
        try:
            end = time.time() + Mock.hold
            while time.time() < end:
                # Notice a caller that has gone (the gateway dropping a cancelled call).
                self.connection.settimeout(0.05)
                try:
                    if self.connection.recv(1, socket.MSG_PEEK) == b"": return
                except (socket.timeout, BlockingIOError): pass
                except OSError: return
            body = b'{"error":{"message":"mock"}}'
            self.send_response(500); self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
        except OSError: pass
        finally:
            with Mock.lock: Mock.active -= 1
    do_GET = do_POST = _serve
class Threaded(http.server.ThreadingHTTPServer):
    daemon_threads = True; request_queue_size = 256
mock_port = free_port()
mock = Threaded(("127.0.0.1", mock_port), Mock)
threading.Thread(target=mock.serve_forever, daemon=True).start()

# ---- a gateway of its own
tmp = tempfile.mkdtemp(prefix="nafs-load-")
def config(grace):
    t = open(os.path.join(ROOT, "config/nafs-aql.toml")).read()
    t = re.sub(r'url = "http://127\.0\.0\.1:\d+/v1"', f'url = "http://127.0.0.1:{mock_port}/v1"', t)
    t = t.replace("max_prompt_tokens = 4096", f"max_prompt_tokens = 4096\nmax_inflight_requests = {CAP}\nshutdown_grace_s = {grace}", 1)
    t = re.sub(r"(\[knowledge\][^\n]*\n)enabled = true", r"\1enabled = false", t)
    for key, name in (("sqlite_path", "db.sqlite"), ("trace_path", "trace.jsonl"), ("calibration_file", "cal.json"), ("params_file", "params.json")):
        t = re.sub(rf'^{key} = "[^"]*"', f'{key} = "{tmp}/{name}"', t, flags=re.M)
    t = re.sub(r"(\[backend_retry\][^\[]*?max_attempts = )\d+", r"\g<1>1", t, flags=re.S)
    p = os.path.join(tmp, f"gateway-{grace}.toml"); open(p, "w").write(t); return p

def start(grace, tokens=""):
    port = free_port()
    env = {**os.environ, "NAFS_BIND": f"127.0.0.1:{port}", "NAFS_AUTH_TOKENS": tokens, "NAFS_ARC_DIR": os.path.join(tmp, "arc")}
    env.pop("NAFS_AUTH_TOKENS_FILE", None)
    log = open(os.path.join(tmp, f"gateway-{port}.log"), "w")
    p = subprocess.Popen([BIN, "--config", config(grace)], cwd=tmp, env=env, stdout=log, stderr=subprocess.STDOUT)
    for _ in range(200):
        try:
            if call(port, "GET", "/livez")[0] == 200: return p, port
        except OSError: pass
        if p.poll() is not None: break
        time.sleep(0.1)
    print(open(log.name).read()[-2000:]); raise SystemExit("the test gateway did not start")

def call(port, method, path, body=None, headers=None, timeout=60):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)
    h = {"Content-Type": "application/json", **(headers or {})}
    t0 = time.time()
    c.request(method, path, json.dumps(body) if body is not None else None, h)
    r = c.getresponse(); data = r.read().decode(errors="replace"); c.close()
    return r.status, data, {k.lower(): v for k, v in r.getheaders()}, time.time() - t0

CHAT = {"messages": [{"role": "user", "content": "What is 2 + 2?"}], "force_mode": "fast"}
def inflight(port):
    return json.loads(call(port, "GET", "/readyz")[1]).get("inflight", -1)
def wait_for(f, seconds=10):
    end = time.time() + seconds
    while time.time() < end:
        if f(): return True
        time.sleep(0.05)
    return False

try:
    gw, port = start(30)
    # L1: a burst
    Mock.hold = 1.5
    t0 = time.time()
    with concurrent.futures.ThreadPoolExecutor(BURST) as ex:
        out = list(ex.map(lambda i: call(port, "POST", "/v1/chat" if i % 2 else "/v1/chat/stream", CHAT), range(BURST)))
    refused = [o for o in out if o[0] == 503 and "E_OVERLOADED" in o[1]]
    slow_refusals = max((o[3] for o in refused), default=0.0)
    check("L1", f"burst of {BURST} against a cap of {CAP}", len(refused) >= BURST - 4 * CAP and all("retry-after" in o[2] for o in refused) and slow_refusals < 5.0,
          f"{len(refused)} refused with 503 (slowest refusal {slow_refusals * 1e3:.0f} ms), {BURST - len(refused)} admitted, peak calls at the model server {Mock.peak}, {time.time() - t0:.1f} s")
    # L2: nothing leaks
    ok = wait_for(lambda: inflight(port) == 0)
    st = call(port, "POST", "/v1/chat", CHAT)
    check("L2", "no slot is held after the burst, and the next request is admitted", ok and "E_OVERLOADED" not in st[1], f"inflight={inflight(port)}, next request HTTP {st[0]}")
    # L3: disconnects
    Mock.hold = 120.0
    socks = []
    for i in range(CAP):
        s = socket.create_connection(("127.0.0.1", port)); body = json.dumps(CHAT)
        path = "/v1/chat" if i % 2 else "/v1/chat/stream"
        s.sendall(f"POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {len(body)}\r\n\r\n{body}".encode()); socks.append(s)
    # The model server sees as many calls at once as the backend's own slots allow (one in the shipped configuration).
    held = wait_for(lambda: inflight(port) == CAP and Mock.active >= 1)
    full = call(port, "POST", "/v1/chat", CHAT)[0]
    # L5: model-free routes while every slot is busy
    lat = sorted(call(port, "GET", p)[3] for _ in range(50) for p in ("/livez", "/v1/bench/prompt-sets", "/v1/conversations"))
    for s in socks: s.close()
    freed = wait_for(lambda: inflight(port) == 0 and Mock.active == 0)
    check("L3", "clients that disconnect free their slots and the model calls are dropped", held and full == 503 and freed, f"held={held}, a further request got HTTP {full}, after disconnect inflight={inflight(port)} model calls={Mock.active}")
    check("L5", "model-free routes answer while every chat slot is busy", lat[int(len(lat) * 0.95)] < 2.0, f"p50 {lat[len(lat) // 2] * 1e3:.0f} ms, p95 {lat[int(len(lat) * 0.95)] * 1e3:.0f} ms over {len(lat)} requests")
    # L6: drain
    Mock.hold = 2.0
    idle = socket.create_connection(("127.0.0.1", port)); idle.sendall(f"GET /livez HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n".encode()); idle.recv(4096)
    with concurrent.futures.ThreadPoolExecutor(1) as ex:
        fut = ex.submit(call, port, "POST", "/v1/chat", CHAT)
        wait_for(lambda: inflight(port) == 1)
        t0 = time.time(); gw.send_signal(signal.SIGTERM)
        try: answered = fut.result(timeout=30)[0] > 0
        except Exception as e: answered = False; print("   in-flight request:", e)
    try: code = gw.wait(timeout=30)
    except subprocess.TimeoutExpired: code = None; gw.kill()
    check("L6", "SIGTERM drains: the request in flight is answered, then the process exits", answered and code == 0 and time.time() - t0 < 25, f"answered={answered}, exit code {code} after {time.time() - t0:.1f} s (grace 30 s)")
    idle.close()
    # L4 and L7 on a second gateway: tokens, and a grace of 2 s
    gw, port = start(2, TOKEN)
    auth = {"Authorization": f"Bearer {TOKEN}"}
    codes = [call(port, "GET", "/v1/bench/prompt-sets", headers=auth) for _ in range(140)]
    limited = [c for c in codes if c[0] == 429]
    check("L4", "a token is held to its rate (120 a minute by default) and told how long to wait", call(port, "GET", "/v1/bench/prompt-sets")[0] == 401 and 10 <= len(limited) <= 25 and all(int(c[2].get("retry-after", "0")) >= 1 for c in limited),
          f"{len(codes) - len(limited)} served, {len(limited)} limited (429)")
    time.sleep(1.2)  # a token or two refill, enough to start one request
    Mock.hold = 120.0
    s = socket.create_connection(("127.0.0.1", port)); body = json.dumps(CHAT)
    s.sendall(f"POST /v1/chat/stream HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {len(body)}\r\n\r\n{body}".encode())
    started = wait_for(lambda: Mock.active >= 1)
    t0 = time.time(); gw.send_signal(signal.SIGTERM)
    try: code = gw.wait(timeout=30)
    except subprocess.TimeoutExpired: code = None; gw.kill()
    took = time.time() - t0
    check("L7", "SIGTERM with a two-minute request in flight: exit at the grace (2 s), not later", started and code == 0 and 1.5 <= took < 10, f"started={started}, exit code {code} after {took:.1f} s")
    s.close()
finally:
    for p in ("gw",):
        g = globals().get(p)
        if g is not None and g.poll() is None: g.kill()
    mock.shutdown()
    if all(results) and "--keep" not in sys.argv: shutil.rmtree(tmp, ignore_errors=True)
    else: print("logs kept in", tmp)
print(f"\n{sum(results)}/{len(results)} load checks passed")
sys.exit(0 if results and all(results) else 1)
