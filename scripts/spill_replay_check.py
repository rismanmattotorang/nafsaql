"""Live check of FR-H6 (exact replay) and A/B of FR-H5 (long outputs saved whole) on a real model.

It starts two gateways that differ only in `[harness.ext] spill`, both in front of one running System 1 server. Between
each gateway and the server a small proxy writes down the SHA-256 of every request body it receives, so the hashes do
not come from the code under test. Each task has a file whose output is too long to show and holds the needed values
in its middle. After each run `nafs-harness replay` rebuilds every request, and its hash is compared with the proxy's.

    rust/target/release/nafs-smiley-server -m models/Qwen3-1.7B-Q4_K_M.gguf --alias system1 --port 8201 &
    python3 -I scripts/spill_replay_check.py --out benchmarks/spill_ab.json
"""
import argparse, hashlib, http.client, json, os, platform, re, subprocess, tempfile, threading, time, urllib.request, zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
BIN = os.path.join(ROOT, "rust/target/release")
ARMS = {"cut": False, "spill": True}


def word(seed, i):
    h, out = zlib.crc32(f"{seed}:{i}".encode()), ""
    for _ in range(3):
        out += "bdfgklmnprst"[h % 12] + "aeiou"[h // 12 % 5]
        h //= 60
    return out


def table_task(name, seed, rows, lo, hi):
    """`python check.py` prints `rows` lines `code = name`; lookup(code) must know lines lo..hi."""
    table = ("import zlib\n\ndef word(i):\n    h, out = zlib.crc32(f'%s:{i}'.encode()), ''\n    for _ in range(3):\n"
             "        out += 'bdfgklmnprst'[h %% 12] + 'aeiou'[h // 12 %% 5]\n        h //= 60\n    return out\n\n"
             "for i in range(1, %d):\n    print(f'{i} = {word(i)}')\n" % (seed, rows + 1))
    return {"name": name,
            "task": f"`python check.py` prints the code table, one line per code. Write lookup(code) in solution.py: it returns the "
                    f"name printed for each code from {lo} to {hi}, and None for any other code. Hidden tests have no check.py, "
                    f"so put those names into solution.py as a dict.",
            "files": {"check.py": table},
            # The evidence of a failed test shows its text, so the tests hold a checksum and not the name.
            "tests": [f"import zlib\nassert zlib.crc32(str(lookup({i})).encode()) == {zlib.crc32(word(seed, i).encode())}"
                      for i in range(lo, hi + 1)] + ["assert lookup(0) is None"]}


# One set of tasks per run of the model: the agent seeds its requests with their number, so a repeated task gives the same
# run again. The file is called check.py because that is the name the system prompt's example runs.
TASKS = [table_task(f"codes_{n}", n, rows, lo, lo + 2) for n, rows, lo in [
    ("a", 400, 200), ("b", 300, 150), ("c", 500, 318), ("d", 250, 120), ("e", 600, 411), ("f", 350, 177), ("g", 450, 96),
    ("h", 280, 140), ("i", 800, 505), ("j", 320, 222)]] + [
         # The output fits: both arms must behave the same.
         table_task("short_k", "k", 60, 30, 32),
         # Nothing long is printed unless the model chooses to.
         {"name": "fix_second_largest",
          "task": "second_largest(xs) returns the second largest distinct value of the list, or None when there is none. Fix solution.py.",
          "files": {"solution.py": "def second_largest(xs):\n    xs = sorted(xs)\n    return xs[-2]\n"},
          "tests": ["assert second_largest([3, 1, 2]) == 2", "assert second_largest([5, 5, 4]) == 4",
                    "assert second_largest([7]) is None", "assert second_largest([2, 2]) is None"]}]


def proxy(port, upstream, log):
    class H(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def go(self):
            body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
            # Only the agent's requests: the gateway also warms the server's prompt cache when it starts.
            if b"Task:\\n" in body:
                log.append(hashlib.sha256(body).hexdigest())
            c = http.client.HTTPConnection("127.0.0.1", upstream, timeout=900)
            try:
                c.request(self.command, self.path, body, {"Content-Type": "application/json"})
                r = c.getresponse()
                self.send_response(r.status)
                self.send_header("Content-Type", r.getheader("Content-Type") or "application/json")
                self.send_header("Connection", "close")
                self.end_headers()
                while chunk := r.read1(65536):
                    self.wfile.write(chunk)
                    self.wfile.flush()
            except OSError:
                pass  # the gateway ends a stream at the end of the action
            finally:
                c.close()
                self.close_connection = True
        do_GET = do_POST = go
    s = ThreadingHTTPServer(("127.0.0.1", port), H)
    threading.Thread(target=s.serve_forever, daemon=True).start()


def gateway(arm, tmp, port, backend_port):
    text = open(os.path.join(ROOT, "config/nafs-aql.sample.toml")).read()
    text = re.sub(r"(?m)^spill = .*", f"spill = {str(ARMS[arm]).lower()}", text)
    text = re.sub(r"(?m)^sqlite_path = .*", f'sqlite_path = "{tmp}/{arm}.sqlite"', text)
    text = re.sub(r"(?m)^trace_path = .*", f'trace_path = "{tmp}/{arm}.jsonl"', text)
    text = text
    text = text.replace("127.0.0.1:8201", f"127.0.0.1:{backend_port}").replace("127.0.0.1:8202", f"127.0.0.1:{backend_port}")
    text = re.sub(r"(?m)^cascade = .*", "cascade = false", text)
    conf = f"{tmp}/{arm}.toml"
    open(conf, "w").write(text)
    env = {**os.environ, "NAFS_CONFIG": conf, "NAFS_BIND": f"127.0.0.1:{port}", "NAFS_BACKEND": "smiley"}
    return subprocess.Popen([f"{BIN}/nafs-gateway"], cwd=ROOT, env=env, stdout=open(f"{tmp}/{arm}.log", "w"), stderr=subprocess.STDOUT)


def call(port, path, body=None):
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", json.dumps(body).encode() if body else None,
                                 {"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--tasks", default="all")
    ap.add_argument("--model", default="system1", choices=["system1", "system2"], help="the role the server on --server-port plays")
    ap.add_argument("--max-steps", type=int, default=6)
    ap.add_argument("--server-port", type=int, default=8201)
    ap.add_argument("--compact-at", type=int, default=1400, help="estimated tokens at which the transcript is shortened")
    ap.add_argument("--out", default=os.path.join(ROOT, "benchmarks/spill_ab.json"))
    a = ap.parse_args()
    tasks = [t for t in TASKS if a.tasks == "all" or t["name"] in a.tasks.split(",")]
    tmp = tempfile.mkdtemp(prefix="nafs-spill-")
    logs, ports, procs, runs = {}, {}, [], []
    try:
        for i, arm in enumerate(ARMS):
            logs[arm], ports[arm] = [], 8180 + i
            proxy(8280 + i, a.server_port, logs[arm])
            procs.append(gateway(arm, tmp, ports[arm], 8280 + i))
        for arm in ARMS:
            for _ in range(100):
                try:
                    call(ports[arm], "/v1/harness/ext")
                    break
                except OSError:
                    time.sleep(0.2)
        for i, t in enumerate(tasks):
            for arm in list(ARMS)[:: 1 if i % 2 == 0 else -1]:
                start = len(logs[arm])
                rid = call(ports[arm], "/v1/harness/runs", {
                    "task": t["task"], "files": t["files"], "verification": {"tests": t["tests"]}, "model": a.model,
                    "max_steps": a.max_steps, "compact_at_tokens": a.compact_at})["run_id"]
                while (r := call(ports[arm], f"/v1/harness/runs/{rid}"))["status"] == "running":
                    time.sleep(1)
                received = logs[arm][start:]
                db = ["--db", f"{tmp}/{arm}.sqlite"]
                rebuilt = []
                for n in range(1, len(received) + 1):
                    p = subprocess.run([f"{BIN}/nafs-harness", "replay", rid, "--call", str(n), *db], capture_output=True)
                    rebuilt.append(hashlib.sha256(p.stdout).hexdigest() if p.returncode == 0 else None)
                listed = subprocess.run([f"{BIN}/nafs-harness", "replay", rid, *db], capture_output=True, text=True)
                res = r.get("result") or {}
                rec = {"task": t["name"], "arm": arm, "status": r["status"], "passed": res.get("passed"),
                       "score": res.get("score"), "actions": [s["action"] for s in r["steps"]],
                       "pruned": sum(s["pruned"] for s in r["steps"]), "compactions": res.get("compactions"),
                       "prefill_tokens": res.get("prefill_tokens"), "decoded_tokens": res.get("decoded_tokens"),
                       "wall_s": round(res.get("wall_ms", 0) / 1000, 1), "requests": len(received),
                       "requests_rebuilt": sum(x == y for x, y in zip(rebuilt, received)),
                       "replay_exact": listed.returncode == 0 and len(listed.stdout.splitlines()) == len(received) + 1,
                       "observations": [s["observation"][:700] for s in r["steps"]]}
                runs.append(rec)
                print({k: v for k, v in rec.items() if k != "observations"}, flush=True)
                json.dump({"machine": f"{platform.machine()} {os.cpu_count()} cores (cloud)", "settings": vars(a) | {"out": None}, "runs": runs},
                          open(a.out, "w"), indent=1)
    finally:
        for p in procs:
            p.terminate()
    exact = [r for r in runs if r["replay_exact"] and r["requests"] == r["requests_rebuilt"] > 0]
    print(f"replay: {len(exact)} of {len(runs)} runs exact, {sum(r['requests_rebuilt'] for r in runs)} of {sum(r['requests'] for r in runs)} requests")
    for arm in ARMS:
        rs = [r for r in runs if r["arm"] == arm]
        print(f"{arm}: passed {sum(bool(r['passed']) for r in rs)} of {len(rs)}, reads {sum(r['actions'].count('read') for r in rs)}, "
              f"wall {sum(r['wall_s'] for r in rs):.0f} s, decoded {sum(r['decoded_tokens'] or 0 for r in rs)}")


if __name__ == "__main__":
    main()
