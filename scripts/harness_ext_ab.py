"""Live A/B of the four agent harness features 0.4.0 shipped off: miss_hint, prune_ladder, cycle_guard, plan.

Each arm is the production configuration with one switch of `[harness.ext]` turned on. The switches are not request
fields, so each arm gets a throw-away gateway (own port, own database under --work) made from config/nafs-aql.toml.

Seeds. The gateway seeds a run's calls 1, 2, 3 ..., so asking twice gives the same run twice and a repetition adds
nothing. A small proxy in front of the engines adds an offset per repetition to the seed, which makes repetitions real
samples and keeps the arms of one repetition on the same seeds. It also keeps the replies, which the API does not return.

What is skipped. With equal seeds an arm can differ from `base` only after its feature acts, so a feature's arm is run
only where the base run holds the situation it acts on (a patch that did not apply; a shortened or compacted transcript;
two or three replies sent twice over). Elsewhere the pair is equal by construction and is counted as a tie.
`--check` runs base twice to test that equal seeds do give equal runs. `plan` changes every prompt, so it always runs.

    scripts/serve_smiley.sh start
    python3 -I scripts/harness_ext_ab.py run --model system1 --suite modules --reps 2
    python3 -I scripts/harness_ext_ab.py run --model system2 --suite modules --limit 16
    python3 -I scripts/harness_ext_ab.py report

Runs are appended to --out and finished ones are skipped. Several runs share the machine, so wall times are not speed
claims; model calls and written tokens are. Prompt tokens are not reported: the gateway cuts the stream at the end of the
action, before the engine sends them.
"""
import argparse, collections, concurrent.futures, http.client, http.server, json, math, os, re, subprocess, sys, threading, time
import urllib.error, urllib.request

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
sys.path.insert(0, os.path.join(ROOT, "scripts"))
from harness_ab import LONG_TASKS, TASKS  # noqa: E402
from harness_ext_tasks import MODULES  # noqa: E402

FEATURES = ["miss_hint", "prune_ladder", "cycle_guard", "plan"]
SUITES = {"modules": MODULES, "short": TASKS + LONG_TASKS}
ENGINES = {"s1": 8201, "s2": 8202}
offsets, replies, lock = {}, collections.defaultdict(list), threading.Lock()


class Proxy(http.server.BaseHTTPRequestHandler):
    """/<gateway>/<s1|s2>/... is passed to that engine, with the gateway's seed offset added."""

    def log_message(self, *a):
        pass

    def do_GET(self):
        self.forward(None)

    def do_POST(self):
        self.forward(self.rfile.read(int(self.headers.get("Content-Length", 0))))

    def forward(self, body):
        _, key, engine, path = self.path.split("/", 3)
        if body and path.endswith("chat/completions"):
            b = json.loads(body)
            b["seed"] = int(b.get("seed") or 42) + offsets.get(key, 0)
            body = json.dumps(b).encode()
        up = http.client.HTTPConnection("127.0.0.1", ENGINES[engine], timeout=1800)
        seen = b""
        try:
            up.request(self.command, "/" + path, body, {"Content-Type": "application/json"})
            r = up.getresponse()
            self.send_response(r.status)
            self.send_header("Content-Type", r.getheader("Content-Type", "application/json"))
            self.send_header("Connection", "close")
            self.end_headers()
            while chunk := r.read1(65536):
                seen += chunk
                self.wfile.write(chunk)
                self.wfile.flush()
        except OSError:
            pass  # the gateway cut the stream after the action; closing the connection stops the engine
        finally:
            up.close()
            self.close_connection = True
        if body and path.endswith("chat/completions"):
            text = ""
            for line in seen.decode("utf-8", "replace").splitlines():
                if line.startswith("data: {"):
                    try:
                        d = json.loads(line[6:])
                        text += (d.get("choices") or [{}])[0].get("delta", {}).get("content") or ""
                    except ValueError:
                        pass
            with lock:
                replies[key].append(text)


class Gateways:
    """One gateway per (worker, arm), started when first used."""

    def __init__(self, work, proxy_port):
        self.work, self.proxy, self.procs, self.ports = work, proxy_port, {}, {}

    def get(self, worker, arm):
        key = f"w{worker}-{arm}"
        with lock:
            port = self.ports.setdefault(key, 8400 + len(self.ports))
        if key in self.procs:
            return key, port
        d = os.path.join(self.work, key)
        os.makedirs(d, exist_ok=True)
        out, section = [], ""
        for line in open(os.path.join(ROOT, "config/nafs-aql.toml")):
            if line.startswith("["):
                section = line.split("]")[0].strip("[")
            name = line.split("=")[0].strip()
            if section == "server" and name == "bind":
                line = f'bind = "127.0.0.1:{port}"\n'
            elif section == "server" and name == "rate_limit_per_token_rpm":
                line = "rate_limit_per_token_rpm = 100000\n"
            elif section in ("audit", "labels", "knowledge", "arc", "persona", "recall") and name == "enabled":
                line = "enabled = false\n"  # nothing but the runs may use the engines
            elif section == "shadow" and name == "between_turns":
                line = "between_turns = false\n"
            elif section == "harness.ext" and name in FEATURES:
                line = f"{name} = {'true' if name == arm else 'false'}\n"
            elif section == "backends.smiley":
                line = line.replace("127.0.0.1:8201", f"127.0.0.1:{self.proxy}/{key}/s1").replace("127.0.0.1:8202", f"127.0.0.1:{self.proxy}/{key}/s2")
            elif section == "storage" and name in ("sqlite_path", "trace_path"):
                line = f'{name} = "{d}/{name}"\n'
            out.append(line)
        cfg = os.path.join(d, "config.toml")
        open(cfg, "w").writelines(out)
        self.procs[key] = subprocess.Popen([os.path.join(ROOT, "rust/target/release/nafs-gateway"), "--config", cfg], cwd=ROOT,
                                           stdout=open(os.path.join(d, "log"), "w"), stderr=subprocess.STDOUT)
        for _ in range(120):
            try:
                ext = json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/v1/harness/ext", timeout=2))["ext"]
                assert {f for f in FEATURES if ext[f]} == ({arm} & set(FEATURES)), ext
                return key, port
            except (urllib.error.URLError, OSError):
                time.sleep(0.25)
        raise RuntimeError(f"gateway {key} did not start, see {d}/log")

    def stop(self):
        for p in self.procs.values():
            p.terminate()


def cycles(texts):
    """Whether the replies hold a block of two or three different actions sent twice back to back (as loopguard.rs)."""
    # The stream is cut after the action, and the proxy may have seen a few characters more than the gateway.
    k = [" ".join(re.split(r"(?<=\*\*\* End Patch)", t)[0].split()) for t in texts]
    return any(len(set(k[i:i + p])) > 1 and k[i:i + p] == k[i + p:i + 2 * p] for p in (2, 3) for i in range(len(k) - 2 * p + 1))


def may_act(run, feature):
    """Whether the base run holds the situation the feature acts on (a superset of when it acts)."""
    s, r = run["steps"], run["replies"]
    if feature == "miss_hint":
        return any("The patch was not applied: Failed to find" in x["observation"] for x in s)
    if feature == "prune_ladder":
        # A compaction right after a repeated edit is the `unstick` rule's, whatever the size of the transcript.
        return any(x["pruned"] or (x["compacted"] and i and "These files are identical to" not in s[i - 1]["observation"]) for i, x in enumerate(s))
    if feature == "cycle_guard":
        return cycles(r)
    return True


def acted(run):
    """Whether the feature did something in its own run, as far as the observations show."""
    o = [x["observation"] for x in run["steps"]]
    return {"miss_hint": any("The closest lines in" in x or "are already in" in x for x in o),
            "cycle_guard": any("going round in a circle" in x for x in o),
            "plan": any("```plan" in x for x in run["replies"]),
            "prune_ladder": any(x["pruned"] for x in run["steps"])}.get(run["arm"], False)


def shape(run):
    return [(x["action"], x["score"], (x["usage"] or {}).get("completion_tokens"), x["observation"]) for x in run["steps"]]


def load(path):
    return [json.loads(x) for x in open(path)] if os.path.exists(path) else []


def run(a):
    os.makedirs(a.work, exist_ok=True)
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Proxy)
    srv.daemon_threads = True
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    gws = Gateways(a.work, srv.server_address[1])
    runs = {(r["model"], r["suite"], r["task"], r["rep"], r["arm"]): r for r in load(a.out)}
    free = list(range(a.workers))
    stop_at = time.time() + a.minutes * 60

    def one(worker, t, rep, arm):
        k = (a.model, a.suite, t["name"], rep, arm)
        if k in runs:
            return runs[k]
        if time.time() > stop_at:
            return None
        key, port = gws.get(worker, "base" if arm == "base2" else arm)
        with lock:
            offsets[key] = 1000 * rep
            replies[key] = []
        body = {"task": t["task"], "files": t["files"], "verification": {"tests": t["tests"]}, "model": a.model, "max_steps": a.max_steps}
        req = urllib.request.Request(f"http://127.0.0.1:{port}/v1/harness/code", json.dumps(body).encode(), {"Content-Type": "application/json"})
        r = json.load(urllib.request.urlopen(req, timeout=1800))
        time.sleep(0.3)  # the proxy notes the last reply after the gateway has answered
        out = {"model": a.model, "suite": a.suite, "task": t["name"], "rep": rep, "arm": arm, "max_steps": a.max_steps,
               **{f: r[f] for f in ("status", "passed", "score", "model_calls", "verifier_calls", "compactions", "decoded_tokens", "lint_rejections", "rollbacks", "wall_ms")},
               "steps": [{f: s.get(f) for f in ("step", "action", "score", "model", "compacted", "pruned", "rolled_back", "usage")} | {"observation": s["observation"]} for s in r["steps"]],
               "replies": list(replies[key]), "finished": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())}
        with lock:
            runs[k] = out
            with open(a.out, "a") as f:
                f.write(json.dumps(out) + "\n")
        print(f"{a.model} {t['name']} r{rep} {arm}: {out['status']} score={out['score']:.2f} calls={out['model_calls']} decoded={out['decoded_tokens']} {out['wall_ms']/1000:.0f}s", flush=True)
        return out

    def job(t, rep):
        with lock:
            worker = free.pop()
        try:
            base = one(worker, t, rep, "base")
            if base is None:
                return
            if a.check:
                one(worker, t, rep, "base2")
            for f in a.features.split(",") if a.features else []:
                if may_act(base, f):
                    one(worker, t, rep, f)
        except Exception as e:  # one failed run must not hide the others; it is retried on the next start
            print(f"FAILED {t['name']} r{rep}: {type(e).__name__} {e}", flush=True)
        finally:
            with lock:
                free.append(worker)

    tasks = SUITES[a.suite][:a.limit or None]
    try:
        with concurrent.futures.ThreadPoolExecutor(a.workers) as ex:
            list(ex.map(lambda x: job(*x), [(t, rep) for rep in range(a.first_rep, a.first_rep + a.reps) for t in tasks]))
    finally:
        gws.stop()


def sign_test(wins, losses):
    n = wins + losses
    return min(1.0, 2 * sum(math.comb(n, i) for i in range(min(wins, losses) + 1)) / 2 ** n) if n else 1.0


def report(a):
    groups = collections.defaultdict(dict)
    for r in load(a.out):
        groups[(r["model"], r["suite"])][(r["task"], r["rep"], r["arm"])] = r
    doc = {}
    for (model, suite), runs in sorted(groups.items()):
        base = {k[:2]: r for k, r in runs.items() if k[2] == "base"}
        # Runs that must equal base: base again, and a feature where its situation did not arise.
        twice = [(base[k[:2]], r) for k, r in runs.items() if k[2] == "base2" or (k[2] in FEATURES and not may_act(base[k[:2]], k[2]))]
        g = doc[f"{model}/{suite}"] = {"base_runs": len(base), "base_solved": sum(r["passed"] for r in base.values()),
                                       "equal_seed_reruns": len(twice), "equal_seed_reruns_identical": sum(shape(x) == shape(y) for x, y in twice), "features": {}}
        for f in FEATURES:
            could = {k for k, r in base.items() if may_act(r, f)}
            pairs = [(base[k], runs[(*k, f)]) for k in sorted(could) if (*k, f) in runs]
            if not pairs and could:
                continue
            won = sum(y["passed"] and not x["passed"] for x, y in pairs)
            lost = sum(x["passed"] and not y["passed"] for x, y in pairs)
            up = sum(y["score"] > x["score"] for x, y in pairs)
            down = sum(y["score"] < x["score"] for x, y in pairs)
            tot = lambda i, m: sum(p[i][m] for p in pairs)  # noqa: E731
            g["features"][f] = {
                "situation_arose": len(could), "pairs_run": len(pairs), "acted": sum(acted(y) for _, y in pairs),
                "different_runs": sum(shape(x) != shape(y) for x, y in pairs),
                "solved_base": sum(x["passed"] for x, _ in pairs), "solved_on": sum(y["passed"] for _, y in pairs),
                "only_on_solved": won, "only_base_solved": lost, "p_solved": round(sign_test(won, lost), 3),
                "score_up": up, "score_down": down, "p_score": round(sign_test(up, down), 3),
                **{m: [tot(0, m), tot(1, m)] for m in ("model_calls", "decoded_tokens", "compactions")}}
    print(json.dumps(doc, indent=1))
    if a.summary:
        json.dump(doc, open(a.summary, "w"), indent=1)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("what", choices=["run", "report"])
    ap.add_argument("--model", default="system1", choices=["system1", "system2"])
    ap.add_argument("--suite", default="modules", choices=list(SUITES))
    ap.add_argument("--features", default=",".join(FEATURES))
    ap.add_argument("--reps", type=int, default=1)
    ap.add_argument("--first-rep", type=int, default=0)
    ap.add_argument("--limit", type=int, default=0, help="only the first N tasks")
    ap.add_argument("--max-steps", type=int, default=6)
    ap.add_argument("--workers", type=int, default=3, help="runs at once; at most the engines' slots (4)")
    ap.add_argument("--minutes", type=float, default=1e6, help="start no new run after this long")
    ap.add_argument("--check", action="store_true", help="also run base a second time with the same seeds")
    ap.add_argument("--work", default="/tmp/harness_ext")
    ap.add_argument("--out", default=os.path.join(ROOT, "benchmarks/harness_ext/runs.jsonl"))
    ap.add_argument("--summary", default="")
    args = ap.parse_args()
    (run if args.what == "run" else report)(args)
