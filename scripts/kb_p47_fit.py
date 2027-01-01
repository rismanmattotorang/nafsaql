#!/usr/bin/env python3
"""Phase 47: fit the search steps on some question sets and score them on others.

Reads the output of `cargo run --release -p nafs-kb --example kb_p47 -- ... --out FILE` (the rank of the answering
passage for every question under every variant) and answers two questions:

1. Leave one set out. For each question set S, the variant with the best pooled MRR on the *other* sets is chosen
   and scored on S against the baseline. A step is worth adopting only if it holds on the sets it was not chosen on.
2. Transfer (`--transfer OTHER.json`). The variant chosen on every set of FILE is scored on another base's file,
   whose sets and passages took no part in the choice.

    python3 scripts/kb_p47_fit.py benchmarks/phase47_rag/eval_zvazrb.json \
        [--transfer benchmarks/phase47_rag/eval_pir9.json] [--family dedup] [--out benchmarks/phase47_rag/fit.json]

`--family` restricts the candidates to variants whose name starts with the given text (the baseline is always a
candidate), so each step can be judged on its own.
"""
import argparse
import json
from math import comb

BASELINE = "baseline (rrf 0.1)"


def rr(ranks):
    """Reciprocal rank of one question (mean over the passages it needs)."""
    return sum(1.0 / r for r in ranks if r) / max(len(ranks), 1)


def within(ranks, k):
    return sum(1.0 for r in ranks if r and r <= k) / max(len(ranks), 1)


def metrics(qs):
    n = max(len(qs), 1)
    return {
        "n": len(qs),
        "MRR": round(sum(rr(q) for q in qs) / n, 4),
        "R@1": round(sum(within(q, 1) for q in qs) / n, 4),
        "R@4": round(sum(within(q, 4) for q in qs) / n, 4),
        "R@8": round(sum(within(q, 8) for q in qs) / n, 4),
        "R@20": round(sum(within(q, 20) for q in qs) / n, 4),
    }


def sign_test(wins, losses):
    """Two-sided exact sign test on the questions whose reciprocal rank changed."""
    n = wins + losses
    if n == 0:
        return 1.0
    k = min(wins, losses)
    return min(1.0, 2 * sum(comb(n, i) for i in range(k + 1)) / 2 ** n)


def compare(base_qs, new_qs, k=4):
    wins = sum(1 for a, b in zip(base_qs, new_qs) if rr(b) > rr(a) + 1e-12)
    losses = sum(1 for a, b in zip(base_qs, new_qs) if rr(b) < rr(a) - 1e-12)
    in_k = sum(within(b, k) - within(a, k) for a, b in zip(base_qs, new_qs))
    return {"better": wins, "worse": losses, "sign_p": round(sign_test(wins, losses), 4),
            f"net_questions_within_{k}": round(in_k, 2)}


def load(path):
    d = json.load(open(path))
    table = {v["variant"]: {s: x["ranks"] for s, x in v["sets"].items()} for v in d["variants"]}
    return d, table


def pooled_mrr(table, variant, sets):
    qs = [q for s in sets for q in table[variant][s]]
    return sum(rr(q) for q in qs) / max(len(qs), 1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("file")
    ap.add_argument("--transfer")
    ap.add_argument("--family", action="append", default=[])
    ap.add_argument("--exclude", action="append", default=["words only", "vector only", "words +", "vector +"])
    ap.add_argument("--out")
    a = ap.parse_args()
    d, table = load(a.file)
    sets = list(next(iter(table.values())).keys())

    def candidate(v):
        if v == BASELINE:
            return True
        if any(v.startswith(x) for x in a.exclude):
            return False
        return not a.family or any(v.startswith(f) for f in a.family)

    cands = [v for v in table if candidate(v)]
    report = {"file": a.file, "kb": d.get("kb"), "sets": sets, "candidates": len(cands), "family": a.family}

    print(f"{a.file}: {len(cands)} candidate variants, sets {sets}")
    print("\nAll sets, every candidate (pooled MRR, then per set MRR / R@4):")
    rows = []
    for v in cands:
        per = {s: metrics(table[v][s]) for s in sets}
        rows.append((pooled_mrr(table, v, sets), v, per))
    rows.sort(key=lambda x: -x[0])
    base_pooled = pooled_mrr(table, BASELINE, sets)
    for pooled, v, per in rows[:12] + [r for r in rows[12:] if r[1] == BASELINE]:
        cells = "  ".join(f"{s} {per[s]['MRR']:.3f}/{per[s]['R@4']:.3f}" for s in sets)
        print(f"  {pooled:.4f} ({pooled - base_pooled:+.4f})  {v:<56} {cells}")
    report["all_sets"] = [{"variant": v, "pooled_MRR": round(p, 4), "per_set": per} for p, v, per in rows]

    print("\nLeave one set out (chosen on the other sets, scored on the set held out):")
    held = []
    for s in sets:
        others = [x for x in sets if x != s]
        if not others:
            continue
        best = max(cands, key=lambda v: (pooled_mrr(table, v, others), v == BASELINE))
        m_new, m_base = metrics(table[best][s]), metrics(table[BASELINE][s])
        c = compare(table[BASELINE][s], table[best][s])
        held.append({"held_out": s, "chosen": best, "baseline": m_base, "chosen_on_held_out": m_new, "questions": c})
        print(f"  {s:<12} chosen: {best:<52} MRR {m_base['MRR']:.3f} -> {m_new['MRR']:.3f}  "
              f"R@4 {m_base['R@4']:.3f} -> {m_new['R@4']:.3f}  better {c['better']} worse {c['worse']} (p {c['sign_p']})")
    report["leave_one_set_out"] = held
    if held:
        n = sum(h["baseline"]["n"] for h in held)
        b = sum(h["baseline"]["MRR"] * h["baseline"]["n"] for h in held) / n
        c = sum(h["chosen_on_held_out"]["MRR"] * h["baseline"]["n"] for h in held) / n
        print(f"  pooled held-out MRR {b:.4f} -> {c:.4f} over {n} questions")
        report["leave_one_set_out_pooled"] = {"n": n, "baseline_MRR": round(b, 4), "chosen_MRR": round(c, 4)}

    if a.transfer:
        d2, t2 = load(a.transfer)
        best = max(cands, key=lambda v: (pooled_mrr(table, v, sets), v == BASELINE))
        print(f"\nTransfer to {a.transfer} (kb {d2.get('kb')}); chosen on every set of the first file: {best}")
        tr = []
        if best in t2:
            for s in next(iter(t2.values())).keys():
                m_new, m_base = metrics(t2[best][s]), metrics(t2[BASELINE][s])
                c = compare(t2[BASELINE][s], t2[best][s])
                tr.append({"set": s, "baseline": m_base, "chosen": m_new, "questions": c})
                print(f"  {s:<12} MRR {m_base['MRR']:.3f} -> {m_new['MRR']:.3f}  R@4 {m_base['R@4']:.3f} -> "
                      f"{m_new['R@4']:.3f}  R@8 {m_base['R@8']:.3f} -> {m_new['R@8']:.3f}  "
                      f"better {c['better']} worse {c['worse']} (p {c['sign_p']})")
        report["transfer"] = {"file": a.transfer, "kb": d2.get("kb"), "chosen": best, "sets": tr}

    if a.out:
        json.dump(report, open(a.out, "w"), indent=1)
        print(f"\nwrote {a.out}")


if __name__ == "__main__":
    main()
