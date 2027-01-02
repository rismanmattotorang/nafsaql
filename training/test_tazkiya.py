"""Unit tests for the Tazkiya pipeline: python3 -m unittest training/test_tazkiya.py"""
import contextlib, io, json, os, shutil, subprocess, sys, tempfile, unittest
from unittest import mock
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import tazkiya as T

class Redaction(unittest.TestCase):
    def test_personal_data_is_replaced(self):
        s = T.redact("Mail me at ali.r@example.org or +62 812-3456-7890, card 4111 1111 1111 1111, key sk-abcdefghijklmnop1234, my name is Siti Aminah.")
        for tag in ("[EMAIL]", "[PHONE]", "[CARD]", "[SECRET]", "[NAME]"):
            self.assertIn(tag, s)
        for leak in ("ali.r@", "4111", "sk-abc", "Siti"):
            self.assertNotIn(leak, s)
    def test_maths_survives(self):
        s = T.redact("365 - 220 = 145 minutes; 1234567890123 is not a valid card; 3.14159")
        self.assertIn("145", s); self.assertIn("1234567890123", s); self.assertIn("3.14159", s)

class Rationale(unittest.TestCase):
    def test_bounded_and_no_fragment(self):
        r = T.rationale(" ".join(f"Step {i} adds {i} to the total." for i in range(200)) + " Let me check again. From 3:")
        self.assertLessEqual(T.approx_tokens(r), 150)
        self.assertTrue(r.endswith("."))

class Cap(unittest.TestCase):
    def test_no_domain_above_cap(self):
        items = [{"domain": "math"}] * 70 + [{"domain": "code"}] * 20 + [{"domain": "open"}] * 15 + [{"domain": "structured"}] * 15
        out, info = T.cap_domains(items, 0.30, 1)
        self.assertTrue(info["feasible"], info)
        self.assertTrue(all(v <= 0.30 + 1e-9 for v in info["shares"].values()))
    def test_infeasible_reported(self):
        _, info = T.cap_domains([{"domain": "math"}] * 5, 0.30, 1)
        self.assertFalse(info["feasible"])

class Gate(unittest.TestCase):
    def items(self, correct):
        return [{"task_id": f"t{i}", "system": "fast_only", "domain": "math" if i % 2 else "code", "correct": c} for i, c in enumerate(correct)]
    def test_clear_gain_passes(self):
        base = self.items([i % 2 == 0 for i in range(400)])
        cand = self.items([i % 2 == 0 or i % 3 == 0 for i in range(400)])
        d = T.gate_decision(base, cand, "fast_only")
        self.assertTrue(d["pass"], d["reasons"]); self.assertGreater(d["ci95"][0], 0)
    def test_regression_in_a_domain_blocks(self):
        base = self.items([True] * 400)
        cand = self.items([i % 2 == 0 for i in range(400)])  # loses every "math" item
        d = T.gate_decision(base, cand, "fast_only")
        self.assertFalse(d["pass"])
    def test_no_gain_blocks(self):
        same = self.items([i % 2 == 0 for i in range(400)])
        self.assertFalse(T.gate_decision(same, same, "fast_only")["pass"])

class Registry(unittest.TestCase):
    def test_promote_and_rollback_round_trip(self):
        import tempfile, json
        d = tempfile.mkdtemp(); T.REGISTRY = os.path.join(d, "reg.json")
        reg = T.load_registry(); first = reg["active"]["system1"]["gguf"]
        reg["history"].append({"at": "now", "role": "system1", "action": "promote", "from": reg["active"]["system1"], "to": {"gguf": "new.gguf"}, "gguf": "new.gguf"})
        reg["active"]["system1"] = {"gguf": "new.gguf"}; T.save_registry(reg)
        class A: role = "system1"; sign_off = "tester"
        self.assertEqual(T.rollback(A()), 0)
        self.assertEqual(json.load(open(T.REGISTRY))["active"]["system1"]["gguf"], first)
        self.assertEqual(T.rollback(A()), 1, "a second rollback has nothing to undo")

class Serving(unittest.TestCase):
    """What the start scripts serve (scripts/active_model.sh) follows promote and rollback (OR-005)."""
    def setUp(self):
        src = os.path.join(T.ROOT, "scripts", "active_model.sh")
        self.root = tempfile.mkdtemp(); self.addCleanup(shutil.rmtree, self.root)
        for d in ("scripts", "config", "models"):
            os.mkdir(os.path.join(self.root, d))
        shutil.copy(src, os.path.join(self.root, "scripts"))
        for f in ("new.gguf", "mine.gguf", "later.gguf"):
            open(os.path.join(self.root, "models", f), "w").close()
        runs = {"base": [i % 2 == 0 for i in range(400)], "cand": [True] * 400}
        def get_json(url, token=None):
            if url.endswith("/v1/gate"):
                return {}
            items = [{"task_id": f"t{i}", "system": "fast_only", "domain": "math", "correct": c} for i, c in enumerate(runs[url.rsplit("/", 1)[1]])]
            return {"request": {"benchmark": "regression_500"}, "items": items}
        for name, v in (("ROOT", self.root), ("REGISTRY", os.path.join(self.root, "config", "models.registry.json")), ("get_json", get_json)):
            p = mock.patch.object(T, name, v); p.start(); self.addCleanup(p.stop)
        p = mock.patch.dict(os.environ); p.start(); self.addCleanup(p.stop)
        for v in ("S1_MODEL", "S2_MODEL", "NAFS_MODELS_DIR"):
            os.environ.pop(v, None)
    def run_tool(self, *args):
        with contextlib.redirect_stdout(io.StringIO()):
            return T.main(list(args))
    def promote(self, gguf="models/new.gguf"):
        return self.run_tool("promote", "--baseline-run", "base", "--candidate-run", "cand", "--gguf", gguf, "--adapter-hash", "abc", "--sign-off", "tester")
    def served(self, role="system1", **env):
        p = subprocess.run([os.path.join(self.root, "scripts", "active_model.sh"), role], capture_output=True, text=True, env={**os.environ, **env})
        return p.stdout.strip() if p.returncode == 0 else None
    def choose(self, **sel):
        with open(os.path.join(self.root, "models", "selection.json"), "w") as f:
            json.dump(sel, f, indent=2)
    def test_promote_and_rollback_change_what_is_served(self):
        default = self.served()
        self.assertEqual(default, "models/Qwen3-1.7B-Q4_K_M.gguf")
        self.assertEqual(self.promote(), 0)
        self.assertEqual(self.served(), "models/new.gguf")
        self.assertEqual(self.served("system2"), "models/Qwen3-4B-Thinking-2507-Q4_K_M.gguf")
        self.assertEqual(self.served(S1_MODEL="models/candidate.gguf"), "models/candidate.gguf")
        self.assertEqual(self.run_tool("rollback"), 0)
        self.assertEqual(self.served(), default)
    def test_the_last_decision_wins_over_settings(self):
        self.choose(system1="mine.gguf", system2="later.gguf")
        self.assertEqual(self.served(), "models/mine.gguf")
        self.assertEqual(self.promote(), 0)
        self.assertEqual(self.served(), "models/new.gguf")
        self.assertEqual(self.served("system2"), "models/later.gguf", "the other role's choice stays")
        self.choose(system1="later.gguf")
        self.assertEqual(self.served(), "models/later.gguf")
        self.assertEqual(self.run_tool("rollback"), 0)
        self.assertEqual(self.served(), "models/mine.gguf", "a rollback restores what the promotion replaced")
    def test_a_missing_file_is_not_promoted(self):
        self.assertEqual(self.promote("models/absent.gguf"), 2)
        self.assertFalse(os.path.exists(T.REGISTRY))
    def test_an_unreadable_registry_is_an_error(self):
        with open(T.REGISTRY, "w") as f:
            f.write("{")
        self.assertIsNone(self.served())

class Pilot(unittest.TestCase):
    """Decision 034: the default rules are unchanged; --pilot waives three of them and says so."""
    def build(self, pilot, n=1100):
        import contextlib, io, json, sqlite3, tempfile
        d = tempfile.mkdtemp(); db = os.path.join(d, "l.sqlite"); c = sqlite3.connect(db)
        c.executescript("CREATE TABLE replies(id,domain,assurance,mode,json,ephemeral);CREATE TABLE messages(id,conversation_id,role,content,reply_id);"
                        "CREATE TABLE conversations(id,training_opt_out);CREATE TABLE reviews(reply_id,decision);"
                        "INSERT INTO conversations VALUES('c',0);INSERT INTO messages VALUES(1,'c','user','two plus two',NULL);"
                        "INSERT INTO messages VALUES(2,'c','assistant','4','r');")
        c.execute("INSERT INTO replies VALUES('r','math','verified','slow',?,0)", (json.dumps({"message": {"content": "4"}}),)); c.commit(); c.close()
        syn, rep = os.path.join(d, "s.jsonl"), os.path.join(d, "r.jsonl")
        with open(syn, "w") as f:
            for i in range(n):
                f.write(json.dumps({"id": f"s{i}", "domain": "math" if i % 4 else "code", "prompt": [{"role": "user", "content": f"task {i}"}],
                                    "answer": "x", "assurance": "verified", "synthetic": True}) + "\n")
        with open(rep, "w") as f:
            for i in range(400):
                f.write(json.dumps({"instruction": f"do {i}", "output": "ok"}) + "\n")
        argv = ["build", "--db", db, "--out", os.path.join(d, "o"), "--synthetic", syn, "--replay", rep] + (["--pilot"] if pilot else [])
        with contextlib.redirect_stdout(io.StringIO()):
            T.main(argv)
        return json.load(open(os.path.join(d, "o", "manifest.json")))
    def test_default_rules_still_discard_synthetic_sets(self):
        m = self.build(False)
        self.assertFalse(m["ready"]); self.assertFalse(m["pilot"]); self.assertEqual(m["waived"], [])
        self.assertLessEqual(m["counts"]["verified_or_reviewed"], 2)
    def test_pilot_keeps_them_and_lists_every_waiver(self):
        m = self.build(True)
        self.assertTrue(m["ready"], m["problems"]); self.assertEqual(m["counts"]["verified_or_reviewed"], 1101)
        text = " ".join(m["waived"])
        for rule in ("FR-070", "50%", "5,000", "abstention"):
            self.assertIn(rule, text)
    def test_pilot_still_needs_enough_examples(self):
        self.assertFalse(self.build(True, n=500)["ready"])
    def test_pilot_prompts_avoid_every_other_set(self):
        import json, re
        ids = [json.loads(l)["id"] for l in open(os.path.join(T.BENCH, "mbpp_plus.jsonl"))]
        taken = next(int(re.search(r"(\d+)$", i).group(1)) for i in ids)
        calls, real = [], T.hf_rows
        def fake(ds, config, split, n, offset=0):
            calls.append((ds, offset))
            if "gsm8k" in ds: return [{"question": "q", "answer": "a #### 1,000"}]
            return [{"task_id": t, "text": "t", "test_list": ["assert f(1) == 1"]} for t in (taken, 999999)]
        T.hf_rows = fake
        try: tasks = T.pilot_tasks()
        finally: T.hf_rows = real
        self.assertEqual([t[0] for t in tasks], ["math", "code"])
        self.assertEqual(calls[0][1], T.PILOT_GSM8K_START)
        self.assertEqual(tasks[0][2]["reference_answer"], "1000")

class CpuTraining(unittest.TestCase):
    """The parts of train_cpu.py and synthesize that need neither torch nor a model (decision 035)."""
    def test_training_prompts_are_the_ones_the_gateway_sends(self):
        import train_cpu as C
        system, ins = C.serving_prompts()
        self.assertIn("Nafs-Aql", system)
        self.assertIn("Answer: <number>", ins["math"]); self.assertIn("```python", ins["code"]); self.assertEqual(ins["default"], "Answer helpfully and concisely.")
        m = C.with_system({"domain": "replay", "messages": [{"role": "user", "content": "hi"}]}, system, ins)
        self.assertEqual([x["role"] for x in m], ["system", "user"]); self.assertTrue(m[0]["content"].endswith(ins["default"]))
    def test_plan_uses_every_example_once_an_epoch_and_is_repeatable(self):
        import train_cpu as C
        lengths = [(7 * i) % 50 for i in range(70)]
        p = C.plan(70, lengths, 2, 16, 4, 1)
        self.assertEqual(p, C.plan(70, lengths, 2, 16, 4, 1)); self.assertEqual(len(p), 10)
        self.assertEqual(sorted(i for s in p[:5] for mb in s for i in mb), list(range(70)))
        self.assertTrue(all(len(mb) <= 4 for s in p for mb in s))
    def test_learning_rate_warms_up_and_falls_to_near_zero(self):
        import train_cpu as C
        r = [C.lr_at(s, 200, 2e-4) for s in range(200)]
        self.assertAlmostEqual(max(r), 2e-4); self.assertLess(r[0], 1e-4); self.assertLess(r[-1], 3e-6); self.assertTrue(all(x > 0 for x in r))
    def test_code_questions_show_a_test_and_skip_hidden_classes(self):
        row = {"text": "Add.", "test_list": ["assert add(1, 2) == 3", "assert add(0, 0) == 0"], "test_setup_code": ""}
        tasks = T.code_tasks([dict(row, task_id=999998), dict(row, task_id=999999, test_setup_code="class Pair: pass")])
        self.assertEqual(len(tasks), 1); self.assertIn("assert add(1, 2) == 3", tasks[0][1]); self.assertNotIn("add(0, 0)", tasks[0][1])
    def test_synthesize_goes_on_where_it_stopped(self):
        import contextlib, io, json, tempfile, types
        d = tempfile.mkdtemp(); out = os.path.join(d, "s.jsonl"); asked = []
        class Reply:
            def __init__(self, ok): self.b = json.dumps({"assurance": "verified" if ok else "unverified", "reply_id": f"r{len(asked)}", "message": {"content": "Answer: 1"}}).encode()
            def read(self, *_): return self.b
        def fake(req, timeout=0):
            q = json.loads(req.data)["messages"][0]["content"]; asked.append(q)
            if q.startswith("breaks") and len(asked) < 4: raise OSError("down")
            return Reply(not q.startswith("wrong"))
        tasks = [("math", p, {"reference_answer": "1"}) for p in ("good", "wrong", "breaks")]
        args = types.SimpleNamespace(out=out, gateway="http://x", token=None, workers=1); real = T.urllib.request.urlopen
        T.urllib.request.urlopen = fake
        try:
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                T.synthesize_tasks(args, tasks); T.synthesize_tasks(args, tasks)
        finally: T.urllib.request.urlopen = real
        self.assertEqual(len(asked), 4, "only the prompt that failed is asked again"); self.assertTrue(asked[0].endswith(T.SHOW_STEPS))
        rows = [json.loads(l) for l in open(out)]
        self.assertEqual([r["prompt"][0]["content"] for r in rows], ["good", "breaks"])

if __name__ == "__main__":
    unittest.main()
