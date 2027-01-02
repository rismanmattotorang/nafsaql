"""python3 -m unittest discover -s scripts -p "test_gate*.py" : slices cover a run once, and only complete, matching ones import."""
import contextlib, copy, glob, io, json, os, sqlite3, sys, tempfile, unittest, uuid
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gate_slices as gs, import_eval_runs as imp  # noqa: E402

COMMIT = "a" * 40


class Slices(unittest.TestCase):
    def test_shipped_manifests_cover_every_question_once(self):
        for p in glob.glob(os.path.join(gs.ROOT, "benchmarks", "gate_runs", "*.json")):
            m = gs.load(p)
            got = [q for o, n in gs.slices(m) for q in range(o, o + n)]
            self.assertEqual(got, list(range(m["offset"], m["offset"] + m["count"])), p)
            self.assertLessEqual(len(gs.slices(m)), 256, "a job matrix holds 256 jobs")
            with open(os.path.join(gs.ROOT, "config", "nafs-aql.toml")) as f:
                gs.make_config(f.read(), m["config"])

    def test_the_calibration_digest_ignores_spacing(self):
        self.assertEqual(gs.json_sha256('{"b": 1, "a": [0.5]}\n'), gs.json_sha256('{"a":[0.5],"b":1}'))

    def test_config_changes_only_the_named_keys(self):
        text = "[a]\nenabled = true  # x\n[b]\nenabled = true\n"
        self.assertEqual(gs.make_config(text, {"b.enabled": False}), "[a]\nenabled = true  # x\n[b]\nenabled = false\n")
        with self.assertRaises(SystemExit):
            gs.make_config(text, {"b.missing": 1})


class Import(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        at = lambda n: os.path.join(self.dir.name, n)
        self.store, self.manifest, self.data = at("nafs.sqlite"), at("m.json"), at("set.jsonl")
        with open(self.data, "w") as f:
            f.writelines(json.dumps({"id": f"q{i}"}) + "\n" for i in range(10))
        self.m = {"name": "t", "purpose": "gate", "benchmark": "core_set", "dataset_sha256": gs.sha256(self.data),
                  "systems": ["fast_only", "slow_only"], "offset": 2, "count": 5, "slice_size": 3, "seed": 1, "models": {},
                  "config": {}, "calibration": None, "max_hours": 1}
        self.write_manifest()
        con = sqlite3.connect(self.store)
        con.execute("CREATE TABLE runs (id TEXT PRIMARY KEY, kind TEXT NOT NULL, created_at TEXT NOT NULL, status TEXT NOT NULL, json TEXT NOT NULL)")
        con.execute("INSERT INTO runs VALUES ('old','eval','2026','done',?)", (json.dumps({"items": [{"task_id": "q2", "system": "fast_only", "correct": True}]}),))
        con.commit(); con.close()
        self.docs = [self.slice(0), self.slice(1)]

    def write_manifest(self):
        with open(self.manifest, "w") as f:
            json.dump(self.m, f)

    def slice(self, i):
        req = gs.request(self.m, i)
        items = [{"task_id": f"q{q}", "system": s, "correct": True, "error": None}
                 for q in range(req["offset"], req["offset"] + req["max_items"]) for s in self.m["systems"]]
        return {"provenance": {"manifest": self.m, "manifest_sha256": gs.sha256(self.manifest), "slice": i, "commit": COMMIT,
                               "config_sha256": "c", "preflight": "pass"},
                "run": {"run_id": str(uuid.uuid4()), "kind": "eval", "status": "done", "request": dict(req, **{"lambda": None}), "items": items}}

    def go(self, *extra, docs=None):
        paths = []
        for n, d in enumerate(self.docs if docs is None else docs):
            paths.append(os.path.join(self.dir.name, f"s{n}.json"))
            with open(paths[-1], "w") as f:
                json.dump(d, f)
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = imp.main(["--manifest", self.manifest, "--commit", COMMIT, "--store", self.store, "--dataset", self.data, *extra, *paths])
        return code, out.getvalue()

    def rows(self):
        con = sqlite3.connect(self.store)
        try:
            return con.execute("SELECT id, json FROM runs ORDER BY id").fetchall()
        finally:
            con.close()

    def test_a_dry_run_writes_nothing(self):
        before = self.rows()
        code, out = self.go()
        self.assertEqual(code, 0, out)
        self.assertIn("1 of them repeat", out)
        self.assertEqual(self.rows(), before)
        self.assertEqual(glob.glob(self.store + ".before-*"), [])

    def test_apply_adds_runs_keeps_old_ones_and_a_copy(self):
        old = self.rows()
        code, out = self.go("--apply")
        self.assertEqual(code, 0, out)
        self.assertEqual(len(self.rows()), 3)
        self.assertIn(old[0], self.rows())
        self.assertEqual(len(glob.glob(self.store + ".before-import-*")), 1)
        code, out = self.go()
        self.assertEqual(code, 1)
        self.assertIn("already in the store", out)

    def refused(self, why, change):
        docs = copy.deepcopy(self.docs)
        changed = change(docs)
        docs = changed if isinstance(changed, list) else docs
        before = self.rows()
        code, out = self.go("--apply", docs=docs)
        self.assertEqual(code, 1, why)
        self.assertIn(why, out)
        self.assertEqual(self.rows(), before)

    def test_refusals(self):
        item = lambda d: d[0]["run"]["items"]

        def rename(d):
            for x in item(d):
                if x["task_id"] == "q2":
                    x["task_id"] = "q9"

        self.refused("missing slices", lambda d: d[:1])
        self.refused("is also in", lambda d: d + [d[0]])
        self.refused("made from commit", lambda d: d[0]["provenance"].update(commit="b" * 40))
        self.refused("another manifest", lambda d: d[0]["provenance"].update(manifest_sha256="x"))
        self.refused("known-answer", lambda d: d[0]["provenance"].update(preflight="fail"))
        self.refused("different configurations", lambda d: d[0]["provenance"].update(config_sha256="x"))
        self.refused("something else", lambda d: d[0]["run"]["request"].update(thinking_budget=64))
        self.refused("the run is cancelled", lambda d: d[0]["run"].update(status="cancelled"))
        self.refused("ended in an error", lambda d: item(d)[0].update(error="x"))
        self.refused("exactly one answer", lambda d: item(d).pop())
        self.refused("are not number", rename)

    def test_a_run_with_another_calibration_is_refused(self):
        self.m["calibration"] = {"version": "fit-1", "json_sha256": "x"}
        self.write_manifest()
        docs = [self.slice(0), self.slice(1)]
        for d in docs:
            d["run"]["calibration_in_use"] = "fit-1"
        self.assertEqual(self.go(docs=docs)[0], 0)
        docs[1]["run"]["calibration_in_use"] = "fit-2"
        code, out = self.go(docs=docs)
        self.assertEqual(code, 1)
        self.assertIn("used calibration fit-2", out)

    def test_a_rehearsal_is_never_imported(self):
        self.m["purpose"] = "rehearsal"
        self.write_manifest()
        code, out = self.go("--apply", docs=[self.slice(0), self.slice(1)])
        self.assertEqual(code, 1)
        self.assertIn("never evidence", out)
        docs = [self.slice(0), self.slice(1)]
        code, out = self.go("--check-only", docs=docs)
        self.assertEqual(code, 0, out)
        self.assertIn("an import refuses them", out)
        self.assertEqual(self.go("--check-only", docs=docs[:1])[0], 1)


if __name__ == "__main__":
    unittest.main()
