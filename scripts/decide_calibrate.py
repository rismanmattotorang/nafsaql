#!/usr/bin/env python3
"""How right and how sure are decisions (`POST /v1/decide`), and which temperature makes the sureness honest? (FR-E34)

Asks a running engine every question of a labelled set, and splits the texts into folds. For each fold the temperature is
fitted on the other folds (least log loss) and judged on this one, so no question is judged by a temperature it helped to
fit. Reported, held out: accuracy, log loss and expected calibration error (10 bins) before (T = 1) and after. The
temperature written for the engine is fitted on all questions.

    python3 scripts/decide_calibrate.py --url http://127.0.0.1:8201 [--set benchmarks/decide/questions.json]
        [--out benchmarks/decide/<name>.json] [--write config/decide_calibration.json]

`--write` adds the model to the file that `nafs-smiley-server --decide-calibration` reads; scripts/serve_smiley.sh and the
desktop app pass it when it exists. The set: [{"text", "questions": [{"question", "type", "options"|"levels"?, "answer"}]}].
"""
import argparse, json, math, os, time, urllib.request

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))


def call(url, body=None):
    req = urllib.request.Request(url, data=json.dumps(body).encode() if body is not None else None, headers={"content-type": "application/json"})
    with urllib.request.urlopen(req, timeout=900) as r:
        return json.load(r)


def softmax(l, t):
    m = max(l)
    e = [math.exp((x - m) / t) for x in l]
    z = sum(e)
    return [x / z for x in e]


def loss(rows, t):
    return sum(-math.log(max(softmax(r["logits"], t)[r["gold"]], 1e-12)) for r in rows) / len(rows)


def fit(rows):
    """Golden-section search for the temperature of least log loss, on a log scale from 0.05 to 20."""
    a, b, g = math.log(0.05), math.log(20), (math.sqrt(5) - 1) / 2
    for _ in range(60):
        c, d = b - g * (b - a), a + g * (b - a)
        if loss(rows, math.exp(c)) < loss(rows, math.exp(d)):
            b = d
        else:
            a = c
    return math.exp((a + b) / 2)


def summary(judged):
    """`judged`: (probabilities, index of the right option)."""
    n, bins = len(judged), [[] for _ in range(10)]
    for p, gold in judged:
        top = max(p)
        bins[min(9, int(top * 10))].append((top, p.index(top) == gold))
    ece = sum(abs(sum(c for c, _ in b) - sum(ok for _, ok in b)) for b in bins if b) / n
    return {"n": n, "accuracy": round(sum(p.index(max(p)) == g for p, g in judged) / n, 4),
            "log_loss": round(sum(-math.log(max(p[g], 1e-12)) for p, g in judged) / n, 4), "calibration_error": round(ece, 4)}


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--url", default="http://127.0.0.1:8201")
    p.add_argument("--set", default=os.path.join(ROOT, "benchmarks/decide/questions.json"))
    p.add_argument("--folds", type=int, default=5)
    p.add_argument("--out"), p.add_argument("--write")
    a = p.parse_args()
    items = json.load(open(a.set))
    rows, t0, read = [], time.time(), 0
    for i, it in enumerate(items):
        r = call(a.url + "/v1/decide", {"input": it["text"], "questions": [{k: v for k, v in q.items() if k != "answer"} for q in it["questions"]]})
        read += r["usage"]["prompt_tokens"]
        for q, x in zip(it["questions"], r["results"]):
            names = [o["option"] for o in x["options"]]
            # The reply's probabilities at temperature T are the logits over T, up to a constant that softmax ignores.
            rows.append({"text": i, "question": q["question"], "type": q["type"], "gold": names.index(str(q["answer"])), "options": names,
                         "logits": [r["temperature"] * math.log(max(o["probability"], 1e-30)) for o in x["options"]]})
    took = time.time() - t0
    before, after, used = [], [], []
    for f in range(a.folds):
        t = fit([r for r in rows if r["text"] % a.folds != f])
        used.append(round(t, 3))
        for r in rows:
            if r["text"] % a.folds == f:
                before.append((softmax(r["logits"], 1.0), r["gold"]))
                after.append((softmax(r["logits"], t), r["gold"]))
    speed = call(a.url + "/v1/speed")
    name = speed.get("weights")
    t = round(fit(rows), 4)
    kinds = {k: summary([(softmax(r["logits"], 1.0), r["gold"]) for r in rows if r["type"] == k]) for k in sorted({r["type"] for r in rows})}
    out = {"model": name, "machine": {k: speed.get(k) for k in ("cpu", "cores", "kernels")}, "set": os.path.relpath(a.set, ROOT), "questions": len(rows), "texts": len(items), "seconds": round(took, 1), "tokens_read": read,
           "temperature": t, "held_out": {"folds": a.folds, "temperatures": used, "before": summary(before), "after": summary(after)}, "by_type_before": kinds,
           "wrong": [{"text": r["text"], "question": r["question"], "right": r["options"][r["gold"]], "said": r["options"][r["logits"].index(max(r["logits"]))]}
                     for r in rows if r["logits"].index(max(r["logits"])) != r["gold"]]}
    print(json.dumps(out, indent=1, ensure_ascii=False))
    if a.out:
        os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
        open(a.out, "w").write(json.dumps(out, indent=1, ensure_ascii=False) + "\n")
    if a.write:
        if not name:
            raise SystemExit("the engine did not say which model it runs, so nothing was written")
        c = json.load(open(a.write)) if os.path.exists(a.write) else {"models": {}}
        h = out["held_out"]
        c["models"][name] = {"temperature": t, "questions": len(rows), "calibration_error_before": h["before"]["calibration_error"], "calibration_error_after": h["after"]["calibration_error"]}
        open(a.write, "w").write(json.dumps(c, indent=2, sort_keys=True) + "\n")


if __name__ == "__main__":
    main()
