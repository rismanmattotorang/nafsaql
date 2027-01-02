#!/usr/bin/env python3
"""Run a long evaluation in fixed slices on several machines (docs/release/gate_run_plan.md).

A manifest (benchmarks/gate_runs/<name>.json) fixes everything before the first slice starts: the questions, the systems,
the slice size, the models and the changes to the configuration. Nothing here reads a score.

  python3 scripts/gate_slices.py list  MANIFEST                 the slice numbers, as JSON for a job matrix
  python3 scripts/gate_slices.py fetch MANIFEST                 download the two models and check their SHA-256
  python3 scripts/gate_slices.py run   MANIFEST INDEX OUT.json  run one slice on this machine (binaries already built)
"""
import hashlib, json, os, platform, re, subprocess, sys, time, tomllib, urllib.request
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
API = "http://127.0.0.1:8080"
KEYS = {"name", "purpose", "benchmark", "dataset_sha256", "systems", "offset", "count", "slice_size", "seed", "models",
        "config", "calibration", "max_hours"}


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while b := f.read(1 << 20):
            h.update(b)
    return h.hexdigest()


def json_sha256(text):
    """The digest of a JSON value, whatever its spacing: a pasted secret can gain or lose a line end."""
    return hashlib.sha256(json.dumps(json.loads(text), sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def load(path):
    with open(path) as f:
        m = json.load(f)
    if set(m) != KEYS:
        raise SystemExit(f"{path}: keys must be exactly {sorted(KEYS)}")
    if m["purpose"] not in ("gate", "rehearsal"):
        raise SystemExit(f"{path}: purpose must be 'gate' or 'rehearsal'")
    if m["slice_size"] < 1 or m["count"] < 1 or m["offset"] < 0:
        raise SystemExit(f"{path}: bad offset, count or slice_size")
    return m


def slices(m):
    """(offset, items) of every slice: consecutive, disjoint, covering exactly `count` questions."""
    end = m["offset"] + m["count"]
    return [(o, min(m["slice_size"], end - o)) for o in range(m["offset"], end, m["slice_size"])]


def request(m, index):
    o, n = slices(m)[index]
    return {"benchmark": m["benchmark"], "systems": m["systems"], "max_items": n, "offset": o, "shuffle": False, "seed": m["seed"]}


def make_config(text, changes):
    """The shipped configuration with each `section.key` replaced in place; fails if a key is missing."""
    lines, section, left = text.splitlines(), "", dict(changes)
    for i, line in enumerate(lines):
        if s := re.match(r"\[([^\]]+)\]", line):
            section = s.group(1)
        elif k := re.match(r"(\w+)\s*=", line):
            name = f"{section}.{k.group(1)}"
            if name in left:
                lines[i] = f"{k.group(1)} = {json.dumps(left.pop(name))}"
    if left:
        raise SystemExit(f"configuration has no {sorted(left)}")
    out = "\n".join(lines) + "\n"
    tomllib.loads(out)
    return out


def call(path, body=None, method=None, timeout=60):
    data = None if body is None else json.dumps(body).encode()
    r = urllib.request.Request(API + path, data, {"Content-Type": "application/json"}, method=method)
    with urllib.request.urlopen(r, timeout=timeout) as f:
        return json.load(f)


def cpu():
    try:
        with open("/proc/cpuinfo") as f:
            return next(l.split(":", 1)[1].strip() for l in f if l.startswith("model name"))
    except (OSError, StopIteration):
        return platform.processor() or "unknown"


def fetch(m):
    for name, d in m["models"].items():
        path = os.path.join(ROOT, "models", d["file"])
        if not os.path.exists(path):
            url = f"https://huggingface.co/{d['repo']}/resolve/main/{d['file']}"
            subprocess.run(["curl", "-sSfL", "--retry", "5", "--retry-all-errors", "-o", path, url], check=True)
        if sha256(path) != d["sha256"]:
            raise SystemExit(f"{name}: {d['file']} is not the file the manifest names")
        print("ok", d["file"], flush=True)


def run(manifest, index, out):
    m = load(manifest)
    req = request(m, index)
    fetch(m)
    sh = lambda *a, **k: subprocess.run(a, cwd=ROOT, check=True, **k)
    sh(sys.executable, "-I", "scripts/build_item_set.py", "--no-fetch")
    if m["benchmark"] in ("g0_set", "curve_set"):
        sh(sys.executable, "-I", "scripts/build_g0_sets.py")
    dataset = os.path.join(ROOT, "data", "bench", m["benchmark"] + ".jsonl")
    if sha256(dataset) != m["dataset_sha256"]:
        raise SystemExit(f"{m['benchmark']} is not the question file the manifest names")
    with open(os.path.join(ROOT, "config", "nafs-aql.toml")) as f:
        cfg = make_config(f.read(), m["config"])
    os.makedirs(os.path.join(ROOT, "run"), exist_ok=True)
    cfg_path = os.path.join(ROOT, "run", "gate-slice.toml")
    with open(cfg_path, "w") as f:
        f.write(cfg)
    if os.path.exists(os.path.join(ROOT, "data", "runtime", "nafs.sqlite")):
        raise SystemExit("this checkout already has an evaluation store; run slices in a fresh checkout")
    cal = m["calibration"]
    if cal:
        # Private to the reference machine: it arrives in an encrypted secret and is never printed or saved with the results.
        text = os.environ.pop("NAFS_GATE_CALIBRATION", "")
        if not text:
            raise SystemExit("this manifest needs the gate calibration in NAFS_GATE_CALIBRATION")
        if json_sha256(text) != cal["json_sha256"]:
            raise SystemExit("the gate calibration is not the one the manifest names")
        os.makedirs(os.path.join(ROOT, "data", "runtime"), exist_ok=True)
        with open(os.path.join(ROOT, "data", "runtime", "gate_calibration.json"), "w") as f:
            f.write(text)
    env = dict(os.environ, NAFS_CONFIG=cfg_path, THREADS=os.environ.get("THREADS", "4"))
    sh("scripts/serve_smiley.sh", "start", env=env)
    sh("scripts/gateway.sh", "start", env=env)
    try:
        # Every known-correct answer must pass before a model is scored: a machine without NumPy fails all code.
        sh(sys.executable, "scripts/eval_preflight.py", ROOT, "25")
        if call("/v1/gate")["promoted"] != bool(cal):
            raise SystemExit("the gate does not use the calibration the manifest asks for")
        start = time.time()
        rid = call("/v1/eval/runs", req)["run_id"]
        print("run", rid, json.dumps(req), flush=True)
        stop, asked = start + m["max_hours"] * 3600, False
        while True:
            time.sleep(15)
            v = call(f"/v1/eval/runs/{rid}")
            if v["status"] != "running":
                break
            if time.time() > stop and not asked:
                asked = True
                call(f"/v1/eval/runs/{rid}/cancel", {}, "POST")
            if time.time() > stop + 1200:
                break
        prov = {"manifest": m, "manifest_sha256": sha256(manifest), "slice": index, "slices": len(slices(m)),
                "commit": subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, check=True, capture_output=True, text=True).stdout.strip(),
                "config_sha256": hashlib.sha256(cfg.encode()).hexdigest(), "preflight": "pass", "cpu": cpu(),
                "github_run": os.environ.get("GITHUB_RUN_ID"), "attempt": int(os.environ.get("GITHUB_RUN_ATTEMPT", "1")),
                "wall_s": round(time.time() - start)}
        with open(out, "w") as f:
            json.dump({"provenance": prov, "run": v}, f)
        want = req["max_items"] * len(m["systems"])
        got, err = len(v["items"]), sum(1 for i in v["items"] if i["error"])
        # Counts only: no score is printed, so nobody can stop a run at a lucky moment.
        print(f"slice {index}: {v['status']}, {got} of {want} answers, {err} errors, {prov['wall_s']} s, {prov['cpu']}", flush=True)
        if v["status"] != "done" or got != want or err:
            raise SystemExit("the slice is not complete; run it again")
    finally:
        sh("scripts/gateway.sh", "stop")
        sh("scripts/serve_smiley.sh", "stop")


if __name__ == "__main__":
    a = sys.argv[1:]
    if len(a) == 2 and a[0] == "list":
        print(json.dumps(list(range(len(slices(load(a[1])))))))
    elif len(a) == 2 and a[0] == "fetch":
        fetch(load(a[1]))
    elif len(a) == 4 and a[0] == "run":
        run(a[1], int(a[2]), a[3])
    else:
        raise SystemExit(__doc__)
