#!/usr/bin/env python3
"""Phase 40: answer-level and constructor measurements of the personal harness through a running gateway.

  answer     System 1 answers each multiple-choice request of the first N users of a cohort, once with the shared
             workflow's context and once with the program's (arms interleaved, order alternating); restraint
             requests are asked as they are and their prompt tokens and time are recorded. Writes <out>/answers_<split>.json.
  construct  System 2 writes the program for the first N users (the model constructor, with the host check and
             bounded repair); the accepted program's context score is compared with the rules program's on the same
             requests. Writes <out>/construct_<split>.json.
  report     prints the tables from the stored files.

Results are kept per item and the run resumes where it stopped. Use a gateway with its own storage and the idle jobs
off (a scratch config): every call here is evaluation traffic and is not stored, but the label stream and the audit
worker would compete for the cores between calls.

Usage: python3 -I scripts/persona_bench.py answer|construct|report [--split test] [--users 12] [--url ...]
"""
import argparse
import json
import re
import statistics
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

OUT = Path("benchmarks/persona_phase40")


def post(base, path, body, timeout=1800):
    req = urllib.request.Request(base + path, data=json.dumps(body).encode(), method="POST",
                                 headers={"content-type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode(errors="replace")


def load(path):
    try:
        return json.loads(Path(path).read_text())
    except (FileNotFoundError, ValueError):
        return {}


def save(path, value):
    tmp = Path(str(path) + ".tmp")
    tmp.write_text(json.dumps(value, indent=1) + "\n")
    tmp.replace(path)


def letter(answer):
    """The option letter an answer gives: a lone A, B or C, or one followed by ")" or ".", outside any think span."""
    a = re.sub(r"<think>.*?(</think>|$)", "", answer or "", flags=re.S).strip()
    m = re.search(r"\b([ABC])\b(?=[).:\s]|$)", a)
    return m.group(1) if m else None


def context_right(req, ctx):
    if req.get("empty"):
        return not ctx["records"] and not ctx["guidance"]["text"]
    text = (" ".join(r["text"] for r in ctx["records"]) + " " + ctx["guidance"]["text"]).lower()
    return all(n.lower() in text for n in req.get("need", [])) and not any(f.lower() in text for f in req.get("forbid", []))


def cmd_answer(a):
    cohort = load(OUT / f"cohort_{a.split}.json")["users"][: a.users]
    path = OUT / f"answers_{a.split}.json"
    done = load(path) or {"split": a.split, "rows": {}}
    n = 0
    for u in cohort:
        for r in u["requests"]:
            if not r.get("options") and r["kind"] != "restraint":
                continue
            arms = ["shared", "rules"] if n % 2 == 0 else ["rules", "shared"]
            n += 1
            for arm in arms:
                key = f"{r['id']}|{arm}"
                if key in done["rows"]:
                    continue
                body = {"history": u["history"], "request": r["text"], "arm": arm,
                        "question": r.get("question") or r["text"], "max_tokens": 48 if r.get("options") else 160}
                t0 = time.time()
                st, out = post(a.url, "/v1/persona/bench/answer", body)
                if st != 200:
                    print(f"{key}: HTTP {st} {str(out)[:200]}")
                    continue
                got = letter(out["answer"]) if r.get("options") else None
                done["rows"][key] = {"user": u["id"], "request": r["id"], "kind": r["kind"], "arm": arm,
                                     "expected": r.get("answer"), "got": got,
                                     "right": (got == r.get("answer")) if r.get("options") else None,
                                     "answer": out["answer"][:300], "context_chars": out["context_chars"],
                                     "history": out["history"], "prompt_tokens": out["prompt_tokens"],
                                     "completion_tokens": out["completion_tokens"], "ttft_ms": out["ttft_ms"],
                                     "wall_ms": out["wall_ms"], "client_s": round(time.time() - t0, 2)}
                save(path, done)
                row = done["rows"][key]
                print(f"{key:28} right={row['right']} ctx={row['context_chars']:5} pt={row['prompt_tokens']:5} {row['wall_ms']:6} ms")
    report_answers(done)


def report_answers(done):
    rows = list(done.get("rows", {}).values())
    if not rows:
        print("no answers yet")
        return
    print(f"\nanswer level, split {done.get('split')}:")
    for arm in ("shared", "rules"):
        mc = [r for r in rows if r["arm"] == arm and r["right"] is not None]
        res = [r for r in rows if r["arm"] == arm and r["kind"] == "restraint"]
        by = {}
        for r in mc:
            by.setdefault(r["kind"], []).append(r["right"])
        line = ", ".join(f"{k} {sum(v)}/{len(v)}" for k, v in sorted(by.items()))
        right = sum(r["right"] for r in mc)
        pt = statistics.median([r["prompt_tokens"] for r in rows if r["arm"] == arm]) if rows else 0
        ttft = [r["ttft_ms"] for r in res if r["ttft_ms"]]
        print(f"  {arm:7} right {right}/{len(mc)} ({line}); median prompt tokens {pt}; "
              f"restraint median prompt tokens {statistics.median([r['prompt_tokens'] for r in res]) if res else '-'}, "
              f"median ttft {statistics.median(ttft) if ttft else '-'} ms")
    # Paired by request.
    pairs = {}
    for r in rows:
        if r["right"] is not None:
            pairs.setdefault(r["request"], {})[r["arm"]] = r["right"]
    both = [p for p in pairs.values() if len(p) == 2]
    gained = sum(1 for p in both if p["rules"] and not p["shared"])
    lost = sum(1 for p in both if p["shared"] and not p["rules"])
    print(f"  paired: {len(both)} requests, program right where shared was wrong {gained}, the reverse {lost}")


def cmd_construct(a):
    cohort = load(OUT / f"cohort_{a.split}.json")["users"][: a.users]
    path = OUT / f"construct_{a.split}.json"
    done = load(path) or {"split": a.split, "users": {}}
    for u in cohort:
        if u["id"] in done["users"]:
            continue
        t0 = time.time()
        try:
            # A build reads a long prompt and may reason for many minutes on a busy host.
            st, out = post(a.url, "/v1/persona/bench/construct", {"history": u["history"], "constructor": "model"}, timeout=5400)
        except OSError as e:
            print(f"{u['id']}: no reply ({e}); skipped")
            continue
        if st != 200:
            print(f"{u['id']}: HTTP {st} {str(out)[:300]}")
            continue
        model = out.get("model") or {}
        row = {"seconds": round(time.time() - t0, 1), "rules_ms": out["rules"]["ms"], "build": model.get("build"),
               "accepted": model.get("program") is not None, "scores": {}}
        programs = {"rules": out["rules"]["program"]}
        if model.get("program"):
            programs["model"] = model["program"]
        for name, prog in programs.items():
            right = 0
            chars = 0
            for r in u["requests"]:
                st, ctx = post(a.url, "/v1/persona/bench/context",
                               {"history": u["history"], "request": r["text"], "arm": "program", "program": prog})
                if st == 200:
                    right += context_right(r, ctx)
                    chars += ctx["chars"]
            row["scores"][name] = {"right": right, "of": len(u["requests"]), "chars": chars}
        row["program"] = model.get("program")
        done["users"][u["id"]] = row
        save(path, done)
        b = row["build"] or {}
        print(f"{u['id']}: accepted={row['accepted']} rounds={b.get('rounds')} {row['seconds']} s scores={row['scores']} reasons={b.get('reasons')}")
    report_construct(done)


def report_construct(done):
    users = list(done.get("users", {}).values())
    if not users:
        print("no constructions yet")
        return
    acc = [u for u in users if u["accepted"]]
    print(f"\nmodel constructor, split {done.get('split')}: {len(acc)}/{len(users)} accepted; "
          f"median {statistics.median([u['seconds'] for u in users]):.0f} s per user; "
          f"rounds {[ (u['build'] or {}).get('rounds') for u in users]}")
    r = sum(u["scores"]["rules"]["right"] for u in users)
    of = sum(u["scores"]["rules"]["of"] for u in users)
    print(f"  rules programs: {r}/{of} right at context level")
    if acc:
        m = sum(u["scores"]["model"]["right"] for u in acc)
        r2 = sum(u["scores"]["rules"]["right"] for u in acc)
        of2 = sum(u["scores"]["model"]["of"] for u in acc)
        print(f"  accepted model programs: {m}/{of2} against the rules programs' {r2}/{of2} on the same users")


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("cmd", choices=["answer", "construct", "report"])
    ap.add_argument("--split", default="test")
    ap.add_argument("--users", type=int, default=12)
    ap.add_argument("--url", default="http://127.0.0.1:8080")
    a = ap.parse_args()
    a.url = a.url.rstrip("/")
    if a.cmd == "answer":
        cmd_answer(a)
    elif a.cmd == "construct":
        cmd_construct(a)
    else:
        for p in sorted(OUT.glob("answers_*.json")):
            report_answers(load(p))
        for p in sorted(OUT.glob("construct_*.json")):
            report_construct(load(p))


if __name__ == "__main__":
    sys.exit(main())
