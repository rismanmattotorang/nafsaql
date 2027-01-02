#!/usr/bin/env python3
"""Add finished evaluation slices to this machine's evaluation store (docs/release/gate_run_plan.md).

It only ever adds runs: it never changes or deletes one. Without --apply it prints what it would do and writes nothing.
Stop the gateway first (scripts/gateway.sh stop).

  python3 scripts/import_eval_runs.py --manifest MANIFEST --commit SHA [--store data/runtime/nafs.sqlite] [--apply] SLICE.json ...

--check-only needs no store: it reports whether the slices are complete and consistent, and for a rehearsal also that an
import would refuse them. The gate-slices workflow runs it on GitHub after the slices.
"""
import argparse, collections, datetime, json, os, re, sqlite3, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gate_slices as gs  # noqa: E402


def check(manifest, manifest_sha, commit, files, allow_rehearsal=False):
    """Every problem with a set of (name, slice document) pairs; an empty list means the run is complete and consistent."""
    bad, seen, asked, tasks, configs = [], set(), {}, {}, set()
    if manifest["purpose"] != "gate" and not allow_rehearsal:
        bad.append("the manifest is a rehearsal, which is never evidence")
    n_slices, systems = len(gs.slices(manifest)), manifest["systems"]
    for name, d in files:
        p, r = d["provenance"], d["run"]
        say = lambda t: bad.append(f"{name}: {t}")
        if p["manifest_sha256"] != manifest_sha or p["manifest"] != manifest:
            say("made from another manifest"); continue
        if p["commit"] != commit:
            say(f"made from commit {p['commit'][:10]}")
        if p["preflight"] != "pass":
            say("the known-answer check did not pass")
        configs.add(p["config_sha256"])
        i = p["slice"]
        if not 0 <= i < n_slices:
            say(f"no slice {i}"); continue
        if i in asked:
            say(f"slice {i} is also in {asked[i]}"); continue
        asked[i] = name
        want = gs.request(manifest, i)
        got = {k: r["request"].get(k) for k in want}
        if got != want or any(v is not None for k, v in r["request"].items() if k not in want):
            say("the run asked for something else than its slice")
        if r["status"] != "done" or r["kind"] != "eval":
            say(f"the run is {r['status']}")
        if not re.fullmatch(r"[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}", r["run_id"]) or r["run_id"] in seen:
            say("bad or repeated run id")
        seen.add(r["run_id"])
        if (cal := manifest["calibration"]) and r.get("calibration_in_use") != cal["version"]:
            say(f"the gate used calibration {r.get('calibration_in_use')}")
        if n := sum(1 for x in r["items"] if x["error"]):
            say(f"{n} answers ended in an error")
        per = collections.Counter((x["task_id"], x["system"]) for x in r["items"])
        ids = {t for t, _ in per}
        if len(ids) != want["max_items"] or set(per) != {(t, s) for t in ids for s in systems} or max(per.values(), default=0) != 1:
            say("not exactly one answer for each question and system")
        for t in ids:
            if t in tasks:
                say(f"question {t} is also in {tasks[t]}"); break
            tasks[t] = name
    if missing := sorted(set(range(n_slices)) - set(asked)):
        bad.append(f"missing slices: {missing}")
    if len(configs) > 1:
        bad.append("the slices used different configurations")
    return bad


def dataset_problems(manifest, files, path):
    """The questions of each slice must be the ones at its place in the question file."""
    if not os.path.exists(path) or gs.sha256(path) != manifest["dataset_sha256"]:
        return [f"{path} is missing or is not the manifest's question file; run scripts/build_item_set.py --no-fetch"]
    with open(path) as f:
        ids = [json.loads(l)["id"] for l in f if l.strip()]
    bad = []
    for name, d in files:
        o, n = gs.slices(manifest)[d["provenance"]["slice"]]
        if {x["task_id"] for x in d["run"]["items"]} != set(ids[o:o + n]):
            bad.append(f"{name}: its questions are not number {o} to {o + n - 1} of the file")
    return bad


def stored(con):
    """(run ids, scored (question, system) pairs) already in the store."""
    ids, pairs = {r[0] for r in con.execute("SELECT id FROM runs")}, set()
    for (j,) in con.execute("SELECT json FROM runs WHERE kind='eval'"):
        for x in json.loads(j).get("items") or []:
            if x.get("correct") is not None:
                pairs.add((x["task_id"], x["system"]))
    return ids, pairs


def main(argv=None):
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--manifest", required=True)
    a.add_argument("--commit", required=True, help="the frozen commit, all 40 digits")
    a.add_argument("--store", default=os.path.join(gs.ROOT, "data", "runtime", "nafs.sqlite"))
    a.add_argument("--dataset", help="the question file (default: data/bench/<benchmark>.jsonl)")
    a.add_argument("--apply", action="store_true")
    a.add_argument("--check-only", action="store_true")
    a.add_argument("files", nargs="+")
    a = a.parse_args(argv)
    m, files = gs.load(a.manifest), []
    for p in a.files:
        with open(p) as f:
            files.append((os.path.basename(p), json.load(f)))
    if a.check_only:
        bad = check(m, gs.sha256(a.manifest), a.commit, files, allow_rehearsal=True)
        if m["purpose"] != "gate" and not check(m, gs.sha256(a.manifest), a.commit, files):
            bad.append("an import would accept this rehearsal")
        print("\n".join(["Problems:"] + bad) if bad else f"{len(files)} slices, complete and consistent"
              + ("" if m["purpose"] == "gate" else "; an import refuses them, because this is a rehearsal"))
        return 1 if bad else 0
    bad = check(m, gs.sha256(a.manifest), a.commit, files)
    bad = bad or dataset_problems(m, files, a.dataset or os.path.join(gs.ROOT, "data", "bench", m["benchmark"] + ".jsonl"))
    if not os.path.isfile(a.store):
        bad.append(f"no evaluation store at {a.store}")
    if bad:
        print("\n".join(["Refused:"] + bad))
        return 1
    con = sqlite3.connect(f"file:{os.path.abspath(a.store)}?mode={'rw' if a.apply else 'ro'}", uri=True, isolation_level=None)
    try:
        if a.apply:
            stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
            copy = f"{a.store}.before-import-{stamp}"
            if os.path.exists(copy):
                raise SystemExit(f"{copy} exists")
            dst = sqlite3.connect(copy)
            con.backup(dst)
            ok = dst.execute("PRAGMA integrity_check").fetchone()[0]
            dst.close()
            if ok != "ok":
                raise SystemExit("the copy of the store is damaged; nothing was imported")
            print("copied the store to", copy)
            con.execute("BEGIN IMMEDIATE")
        ids, pairs = stored(con)
        if dup := sorted(d["run"]["run_id"] for _, d in files if d["run"]["run_id"] in ids):
            print("Refused: already in the store:", ", ".join(dup))
            return 1
        new = {(x["task_id"], x["system"]) for _, d in files for x in d["run"]["items"]}
        print(f"{len(files)} runs, {len(new)} answers. {len(new & pairs)} of them repeat a question the store already has for "
              "that system; the gates count both, so report the distinct number too.")
        if not a.apply:
            print("Nothing written. Add --apply to import.")
            return 0
        for _, d in files:
            r = dict(d["run"], provenance=d["provenance"])
            con.execute("INSERT INTO runs (id, kind, created_at, status, json) VALUES (?, 'eval', ?, 'done', ?)",
                        (r["run_id"], r.get("finished_at") or datetime.datetime.now(datetime.timezone.utc).isoformat(), json.dumps(r)))
        con.execute("COMMIT")
        print("imported", len(files), "runs")
        return 0
    finally:
        if con.in_transaction:
            con.execute("ROLLBACK")
        con.close()


if __name__ == "__main__":
    sys.exit(main())
