#!/usr/bin/env python3
"""Suffix speculation in Smiley Core's serving engine (Phase 44): decode speed with and without, same answers.

Starts two engine servers on spare ports that differ only by `--speculate` (arm A without, arm B with), sends both
the same requests, alternating which arm goes first, in rounds (A B, B A, ...), and records per request the decode
speed the server measured (`timings.predicted_per_second`), the drafted and accepted tokens (the server's
`timings.smiley.speculation` counters, as differences) and the SHA-256 of the whole reply (reasoning and answer). The
answers must be identical in every pair: the drafts are verified against the slot's own position-keyed draw.

Prompt kinds: knowledge (the production prompt block of real questions, dumped by
`cargo run --release -p nafs-kb --example rag_budget -- ... --dump <file>`), code (edits that copy a function),
extraction (JSON that copies names from a text) and open (free writing, where drafts should be refused).

    python3 -I scripts/spec_ab_phase44.py --model models/Qwen3-1.7B-Q4_K_M.gguf --label s1 \\
        --knowledge benchmarks/phase44/knowledge_prompts.json [--rounds 2] [--think 0] [--temperature 0]

The host load average is recorded before every pair; results on a loaded host are labelled "shared machine".
"""
import argparse, hashlib, json, math, os, statistics, subprocess, sys, time, urllib.request

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
SYSTEM = ("You are Nafs-Aql, a careful assistant that pairs a fast first answer with deliberate reasoning when a question "
          "needs it. If asked who or what you are, say you are Nafs-Aql, built on open Qwen models, and describe that "
          "fast-and-careful design. Be accurate and concise. If you are unsure, say so.")

BUGGY = '''def merge_intervals(intervals):
    """Merge overlapping intervals; each interval is a (start, end) tuple. Return a sorted list of merged tuples."""
    if not intervals:
        return []
    intervals = sorted(intervals)
    merged = [intervals[0]]
    for start, end in intervals[1:]:
        last_start, last_end = merged[-1]
        if start < last_end:
            merged[-1] = (last_start, end)
        else:
            merged.append((start, end))
    return merged
'''
PARSER = '''def parse_config(lines):
    """Parse `key = value` lines into a dict; blank lines and lines starting with # are skipped."""
    config = {}
    for number, line in enumerate(lines, start=1):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        if "=" not in line:
            raise ValueError(f"line {number}: expected key = value")
        key, value = line.split("=", 1)
        key = key.strip()
        value = value.strip()
        if value.isdigit():
            value = int(value)
        elif value.lower() in ("true", "false"):
            value = value.lower() == "true"
        config[key] = value
    return config
'''
STAFF = ("The Jakarta office is led by Siti Rahmawati, who joined in 2019; Budi Santoso runs the Surabaya warehouse and "
         "reports to her. In Bandung, Dewi Lestari manages the design studio with Andi Pratama as her deputy. The "
         "Medan branch opened in March under Rudi Hartono, and Maya Sari handles customer support from Yogyakarta. "
         "Agus Setiawan, the finance lead, works from Semarang.")

CODE = {
    "code_repair": "This function fails `assert merge_intervals([(1, 5), (2, 3)]) == [(1, 5)]`. Fix it and return the "
                   "complete corrected function in one ```python block.\n```python\n" + BUGGY + "```",
    "code_rename": "Rename the variable `config` to `settings` and `number` to `line_no` in this function. Return the "
                   "complete function in one ```python block, otherwise unchanged.\n```python\n" + PARSER + "```",
    "code_hints": "Add type hints to this function (it returns dict[str, object]) and keep everything else the same. "
                  "Return the complete function in one ```python block.\n```python\n" + PARSER + "```",
}
EXTRACT = {
    "extract_json": "From the text below, return a JSON array with one object per person, with keys name, city and "
                    "role, in the order they appear. JSON only, in a ```json block.\n\n" + STAFF,
}
OPEN = {
    "open_story": "Write a short story of about 150 words about a lighthouse keeper who finds a message in a bottle.",
    "open_explain": "Explain in one paragraph why the sky is blue during the day and red at sunset.",
    "open_math": "A shop sells pens at 3 dollars each and notebooks at 5 dollars each. Maria buys 4 pens and 3 "
                 "notebooks and pays with a 50 dollar bill. How much change does she get? Think step by step, then "
                 "give 'Answer: <number>'.",
    "open_lru": "Write a Python class LRUCache with get and put, using an OrderedDict, with a docstring and type hints. "
                "Return one ```python block.",
}


def call(port, body, timeout=3600):
    req = urllib.request.Request(f"http://127.0.0.1:{port}/v1/chat/completions", data=json.dumps(body).encode(),
                                 headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.load(r)


def wait(port, proc):
    for _ in range(300):
        if proc.poll() is not None:
            raise SystemExit(f"server on :{port} exited")
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{port}/health", timeout=2).read()
            return
        except Exception:  # noqa: BLE001
            time.sleep(1)
    raise SystemExit(f"server on :{port} did not start")


def gmean(xs):
    xs = [x for x in xs if x and x > 0]
    return round(math.exp(sum(math.log(x) for x in xs) / len(xs)), 3) if xs else None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", default="models/Qwen3-1.7B-Q4_K_M.gguf")
    ap.add_argument("--label", default="s1")
    ap.add_argument("--knowledge", default="benchmarks/phase44/knowledge_prompts.json")
    ap.add_argument("--knowledge-set", default="paper50", help="which set of the dump to take questions from")
    ap.add_argument("--n-knowledge", type=int, default=6)
    ap.add_argument("--kinds", default="knowledge,code,extract,open")
    ap.add_argument("--only", default="", help="comma-separated prompt names to keep (after building the list)")
    ap.add_argument("--rounds", type=int, default=2)
    ap.add_argument("--threads", type=int, default=3)
    ap.add_argument("--prefill", type=int, default=4)
    ap.add_argument("--max-tokens", type=int, default=320)
    ap.add_argument("--think", type=int, default=0)
    ap.add_argument("--budget", type=int, default=0, help="thinking budget in tokens (0 = none)")
    ap.add_argument("--temperature", type=float, default=0.0)
    ap.add_argument("--seed", type=int, default=42)
    ap.add_argument("--ports", default="8311,8312")
    ap.add_argument("--out", default="")
    a = ap.parse_args()
    out_path = a.out or f"benchmarks/phase44/spec_ab_{a.label}.json"

    prompts = []  # (name, kind, system, user)
    kinds = a.kinds.split(",")
    if "knowledge" in kinds:
        items = [x for x in json.load(open(os.path.join(ROOT, a.knowledge))) if x.get("set", a.knowledge_set) == a.knowledge_set]
        for i, item in enumerate(items[: a.n_knowledge]):
            prompts.append((f"knowledge_{i}", "knowledge", SYSTEM, item["block"].strip() + "\n\nQuestion: " + item["question"]))
    for kind, table in (("code", CODE), ("extract", EXTRACT), ("open", OPEN)):
        if kind in kinds:
            prompts += [(name, kind, SYSTEM, text) for name, text in table.items()]
    if a.only:
        keep = set(a.only.split(","))
        prompts = [p for p in prompts if p[0] in keep]

    binary = os.path.join(ROOT, "rust/target/release/nafs-smiley-server")
    pa, pb = (int(x) for x in a.ports.split(","))
    arms = {"A": (pa, ["--speculate=false"]), "B": (pb, ["--speculate=true"])}
    procs, logs = [], []
    started = time.strftime("%Y-%m-%d %H:%M")
    try:
        for name, (port, extra) in arms.items():
            log = open(os.path.join(ROOT, f"logs/spec_ab_{a.label}_{name}.log"), "w")
            logs.append(log)
            procs.append(subprocess.Popen([binary, "-m", os.path.join(ROOT, a.model), "--alias", name, "-t", str(a.threads),
                                           "--prefill-threads", str(a.prefill), "--port", str(port), "--slots", "1", *extra],
                                          stdout=log, stderr=subprocess.STDOUT))
        for (port, _), p in zip(arms.values(), procs):
            wait(port, p)
        last_spec = {"A": (0, 0, 0), "B": (0, 0, 0)}
        rows = []
        for rnd in range(a.rounds):
            for i, (name, kind, system, user) in enumerate(prompts):
                body = {"model": "x", "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
                        "max_tokens": a.max_tokens, "temperature": a.temperature, "seed": a.seed,
                        "chat_template_kwargs": {"enable_thinking": bool(a.think)}}
                if a.think and a.budget:
                    body["thinking_budget_tokens"] = a.budget
                order = ("A", "B") if (rnd + i) % 2 == 0 else ("B", "A")
                row = {"round": rnd, "prompt": name, "kind": kind, "order": "".join(order),
                       "load_1m": round(os.getloadavg()[0], 1)}
                for arm in order:
                    d = call(arms[arm][0], body)
                    t = d["timings"]
                    msg = d["choices"][0]["message"]
                    reply = (msg.get("reasoning_content") or "") + "\x00" + (msg.get("content") or "")
                    sp = t["smiley"].get("speculation", {"rounds": 0, "drafted": 0, "accepted": 0})
                    now = (sp["rounds"], sp["drafted"], sp["accepted"])
                    delta = [x - y for x, y in zip(now, last_spec[arm])]
                    last_spec[arm] = now
                    row[arm] = {"decode_tok_s": round(t["predicted_per_second"], 3), "predicted_n": t["predicted_n"],
                                "predicted_ms": round(t["predicted_ms"], 1), "prompt_n": t["prompt_n"], "cache_n": t["cache_n"],
                                "prompt_ms": round(t["prompt_ms"], 1), "spec_rounds": delta[0], "drafted": delta[1],
                                "accepted": delta[2], "sha256": hashlib.sha256(reply.encode()).hexdigest()}
                row["same"] = row["A"]["sha256"] == row["B"]["sha256"]
                row["ratio"] = round(row["B"]["decode_tok_s"] / row["A"]["decode_tok_s"], 3) if row["A"]["decode_tok_s"] else None
                rows.append(row)
                print(f"r{rnd} {name:13s} load {row['load_1m']:5.1f}  A {row['A']['decode_tok_s']:6.2f} tok/s ({row['A']['predicted_n']:3d})"
                      f"  B {row['B']['decode_tok_s']:6.2f} tok/s  x{row['ratio']}  drafted {row['B']['drafted']:4d} accepted "
                      f"{row['B']['accepted']:4d}  same={row['same']}", flush=True)
    finally:
        for p in procs:
            p.terminate()
        for p in procs:
            try:
                p.wait(timeout=30)
            except Exception:  # noqa: BLE001
                p.kill()
        for log in logs:
            log.close()

    summary = {}
    for kind in sorted({r["kind"] for r in rows}) + ["all"]:
        rs = [r for r in rows if kind == "all" or r["kind"] == kind]
        tok = lambda arm: sum(r[arm]["predicted_n"] for r in rs)  # noqa: E731
        ms = lambda arm: sum(r[arm]["predicted_ms"] for r in rs)  # noqa: E731
        pooled = (tok("B") / ms("B")) / (tok("A") / ms("A")) if ms("A") and ms("B") else None
        drafted = sum(r["B"]["drafted"] for r in rs)
        summary[kind] = {"pairs": len(rs), "identical": sum(r["same"] for r in rs),
                         "ratio_geomean": gmean([r["ratio"] for r in rs]),
                         "ratio_median": round(statistics.median(r["ratio"] for r in rs), 3),
                         "ratio_pooled_tokens_per_s": round(pooled, 3) if pooled else None,
                         "A_tok_s_median": round(statistics.median(r["A"]["decode_tok_s"] for r in rs), 2),
                         "B_tok_s_median": round(statistics.median(r["B"]["decode_tok_s"] for r in rs), 2),
                         "drafted": drafted, "accepted": sum(r["B"]["accepted"] for r in rs),
                         "acceptance": round(sum(r["B"]["accepted"] for r in rs) / drafted, 3) if drafted else None}
    loads = [r["load_1m"] for r in rows]
    out = {"what": "Smiley Core serving engine with and without suffix speculation (Phase 44); arm B = --speculate",
           "started": started, "finished": time.strftime("%Y-%m-%d %H:%M"), "model": a.model, "threads": a.threads,
           "prefill_threads": a.prefill, "temperature": a.temperature, "seed": a.seed, "think": a.think, "budget": a.budget,
           "max_tokens": a.max_tokens, "rounds": a.rounds,
           "host_load_1m": {"min": min(loads), "median": statistics.median(loads), "max": max(loads)},
           "note": "SHARED MACHINE (other projects' builds and servers running; arms interleaved)" if max(loads) > 4 else "quiet host",
           "summary": summary, "rows": rows}
    print(json.dumps(summary, indent=1))
    os.makedirs(os.path.dirname(os.path.join(ROOT, out_path)), exist_ok=True)
    json.dump(out, open(os.path.join(ROOT, out_path), "w"), indent=1)
    print("wrote", out_path)


if __name__ == "__main__":
    sys.exit(main())
