#!/usr/bin/env python3
"""Do decisions (`POST /v1/decide`) beat today's methods at two jobs of the cascade? (FR-E35; reranking has its own
script, scripts/rerank_study.py.) Both use stored answers, so only the decisions themselves are asked of the engine.

support   Is an answer carried by its passages? The 50 questions of benchmarks/kb_phase26/support.json hold an answer
          written from passages and one made up without them. Today's word check gives each a share of supported
          sentences; here a yes/no decision reads the same passages and answer. Compared on the same answers: the area
          under the curve (AUC) for "made up" and for "wrong".
routing   Will the quick model's draft be wrong, from the question alone? The labelled drafts are those of
          scripts/difficulty_prior_study.py (the evaluation store, read only, and benchmarks/*.json). Compared out of
          fold: the domain's wrong rate (today), the decision, and the logistic regression on the draft's own signals
          with and without the decision added. An AUC of 0.5 is a coin.

Each comparison has a bootstrap interval of the difference (1,000 resamples). "beats" is true only when the whole 95 %
interval is above zero; anything else leaves today's method in place.

    python3 scripts/decide_studies.py support --url http://127.0.0.1:8201 [--limit N] [--out benchmarks/decide/support.json]
    python3 scripts/decide_studies.py routing --url http://127.0.0.1:8201 [--db FILE] [--limit N] [--out benchmarks/decide/routing.json]

`routing` needs numpy and scikit-learn. Rows are stored without the questions' texts.
"""
import argparse, glob, json, os, random, sqlite3, statistics, time, urllib.request

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
SUPPORTED = "Is everything the answer states also stated in the passages?"
HARD = "Would a small language model that answers at once, without working it out step by step, get this task wrong?"


def call(url, body=None):
    req = urllib.request.Request(url, data=json.dumps(body).encode() if body is not None else None, headers={"content-type": "application/json"})
    with urllib.request.urlopen(req, timeout=900) as r:
        return json.load(r)


def yes(url, text, question):
    t0 = time.time()
    r = call(url + "/v1/decide", {"input": text, "questions": [{"question": question, "type": "yes_no"}]})
    return r["results"][0]["options"][0]["probability"], round(time.time() - t0, 2)


def auc(y, s):
    """P(the score of a positive is above that of a negative), ties half."""
    pos, neg = [b for a, b in zip(y, s) if a], [b for a, b in zip(y, s) if not a]
    if not pos or not neg:
        return None
    return sum((p > n) + 0.5 * (p == n) for p in pos for n in neg) / (len(pos) * len(neg))


def compare(y, today, new, rounds=1000, seed=11):
    """AUC of both scores on the same rows, and the bootstrap interval of the difference."""
    rng, n, diffs = random.Random(seed), len(y), []
    while auc(y, new) is not None and len(diffs) < rounds:
        at = [rng.randrange(n) for _ in range(n)]
        yy = [y[i] for i in at]
        if 0 < sum(yy) < n:
            diffs.append(auc(yy, [new[i] for i in at]) - auc(yy, [today[i] for i in at]))
    if not diffs:
        return {"n": n, "positives": sum(y), "note": "only one class"}
    diffs.sort()
    low, high = diffs[int(0.025 * len(diffs))], diffs[int(0.975 * len(diffs)) - 1]
    return {"n": n, "positives": sum(y), "auc_today": round(auc(y, today), 4), "auc_decision": round(auc(y, new), 4),
            "difference_95": [round(low, 4), round(high, 4)], "beats": low > 0}


def support(a):
    rows = []
    for i, r in enumerate(json.load(open(os.path.join(ROOT, "benchmarks/kb_phase26/support.json")))["rows"][: a.limit or None]):
        passages = r.get("rag", {}).get("passages")
        for mode in ("rag", "off"):
            v = r.get(mode, {})
            if not passages or not v.get("answer"):
                continue
            p, s = yes(a.url, "Passages:\n" + "\n\n".join(passages) + f"\n\nQuestion: {r['question']}\n\nAnswer: {v['answer']}", SUPPORTED)
            # An answer with no checkable sentence has no share; the check says nothing about it, which is the middle.
            sup = v.get("support") or {}
            rows.append({"question": i, "from_passages": mode == "rag", "right": bool(v.get("ok")), "share": sup.get("share", 0.5) if sup.get("claims") else 0.5,
                         "yes": round(p, 5), "seconds": s})
    rag = [r for r in rows if r["from_passages"]]
    cmp = lambda rs, pick: compare([pick(r) for r in rs], [1 - r["share"] for r in rs], [1 - r["yes"] for r in rs])
    return rows, {"made up, among all answers": cmp(rows, lambda r: not r["from_passages"]),
                  "wrong, among answers from passages": cmp(rag, lambda r: not r["right"])}


def labelled(db):
    """task id -> (draft wrong, domain, signals); the first record of a task wins, as in difficulty_prior_study.py."""
    out = {}

    def take(doc):
        for it in (doc.get("items") or []) if isinstance(doc, dict) else []:
            if it.get("draft_correct") is not None and it.get("task_id"):
                out.setdefault(it["task_id"], (not it["draft_correct"], it.get("domain") or "other", it.get("features") or {}))

    if db and os.path.exists(db):
        con = sqlite3.connect(f"file:{os.path.abspath(db)}?mode=ro", uri=True)
        for (j,) in con.execute("select json from runs order by created_at"):
            take(json.loads(j))
    for path in sorted(glob.glob(os.path.join(ROOT, "benchmarks/*.json"))):
        take(json.load(open(path)))
    return out


def routing(a):
    import numpy as np
    from sklearn.linear_model import LogisticRegression
    from sklearn.model_selection import StratifiedKFold
    text = {}
    for path in sorted(glob.glob(os.path.join(ROOT, "data/bench/*.jsonl"))):
        for line in open(path):
            t = json.loads(line)
            if "id" in t and "prompt" in t:
                text.setdefault(t["id"], t["prompt"])
    items = labelled(a.db)
    ids = sorted(i for i in items if i in text)
    if a.limit:
        ids = sorted(random.Random(11).sample(ids, min(a.limit, len(ids))))
    rows = []
    for i in ids:
        p, s = yes(a.url, text[i], HARD)
        rows.append({"task": i, "domain": items[i][1], "wrong": bool(items[i][0]), "yes": round(p, 5), "seconds": s})
    y = np.array([int(r["wrong"]) for r in rows])
    dom = np.array([r["domain"] for r in rows])
    said = np.log(np.clip([r["yes"] for r in rows], 1e-6, 1 - 1e-6))[:, None]
    sig = []
    for i in ids:
        f = items[i][2]
        g = f.get("agreement")
        sig.append([f.get("mean_logprob") or 0.0, f.get("low_window_logprob") or 0.0, 0.5 if g is None else g, float(g is None)])
    x = np.hstack([np.array(sig, float), np.array([[float(d == q) for q in sorted(set(dom))] for d in dom])])
    score = {k: np.zeros(len(ids)) for k in ("domain", "draft", "draft+decision")}
    for tr, te in StratifiedKFold(5, shuffle=True, random_state=11).split(x, y):
        rate = {d: y[tr][dom[tr] == d].mean() if (dom[tr] == d).any() else y[tr].mean() for d in set(dom)}
        score["domain"][te] = [rate[d] for d in dom[te]]
        for k, z in (("draft", x), ("draft+decision", np.hstack([x, said]))):
            score[k][te] = LogisticRegression(max_iter=5000).fit(z[tr], y[tr]).predict_proba(z[te])[:, 1]
    lab, dec = y.tolist(), [r["yes"] for r in rows]
    out = {"before the draft: the domain's rate against the decision": compare(lab, score["domain"].tolist(), dec),
           "after the draft: its signals against signals and decision": compare(lab, score["draft"].tolist(), score["draft+decision"].tolist())}
    for d in sorted(set(dom)):
        at = np.where(dom == d)[0]
        if len(at) >= 30:
            out[f"before the draft, {d}"] = compare(y[at].tolist(), score["domain"][at].tolist(), [dec[i] for i in at])
    return rows, out


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("study", choices=["support", "routing"])
    p.add_argument("--url", default="http://127.0.0.1:8201")
    p.add_argument("--db", default=os.path.join(ROOT, "data/runtime/nafs.sqlite"))
    p.add_argument("--limit", type=int, default=0)
    p.add_argument("--out")
    a = p.parse_args()
    rows, summary = {"support": support, "routing": routing}[a.study](a)
    speed = call(a.url + "/v1/speed")
    out = {"study": a.study, "model": speed.get("weights"), "machine": {k: speed.get(k) for k in ("cpu", "cores", "kernels")}, "date": time.strftime("%Y-%m-%d"),
           "load_1m": round(os.getloadavg()[0], 1), "seconds_median": statistics.median(r["seconds"] for r in rows), "summary": summary, "rows": rows}
    print(json.dumps({k: v for k, v in out.items() if k != "rows"}, indent=1))
    if a.out:
        os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
        open(a.out, "w").write(json.dumps(out, indent=1, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()
