#!/usr/bin/env python3
"""Does ordering found passages by a yes/no decision put the right one first more often? (FR-E35, FR-E61)

Takes the stored searches of benchmarks/phase44/knowledge_prompts.json: questions with accepted phrases, and the passages
the knowledge base found for them, best first. A passage is right when it holds an accepted phrase. Only questions with at
least two passages and a right one among them can change, so only those are asked. The same words are used as in
`nafs-gateway/src/knowledge.rs: judge_passages`, and ties keep the search order.

Reported by question set: right passage first, and mean reciprocal rank, in search order and reordered; how many questions
gained and lost; seconds per question.

    python3 scripts/rerank_study.py --url http://127.0.0.1:8201 [--limit N] [--out benchmarks/decide/rerank.json]
"""
import argparse, json, os, re, statistics, time, urllib.request

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))


def call(url, body=None):
    req = urllib.request.Request(url, data=json.dumps(body).encode() if body is not None else None, headers={"content-type": "application/json"})
    with urllib.request.urlopen(req, timeout=300) as r:
        return json.load(r)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--url", default="http://127.0.0.1:8201")
    p.add_argument("--set", default=os.path.join(ROOT, "benchmarks/phase44/knowledge_prompts.json"))
    p.add_argument("--limit", type=int, default=0)
    p.add_argument("--out")
    a = p.parse_args()
    asked, rows, skipped = [], [], {"one passage": 0, "right one not found": 0}
    for x in json.load(open(a.set)):

        passages = [t.strip() for t in re.findall(r"<source>\n\[\d+\] (.*?)\n?</source>", x["block"], flags=re.S)]
        right = [any(s.lower() in t.lower() for s in x["answer"]) for t in passages]
        if len(passages) < 2:
            skipped["one passage"] += 1
        elif not any(right):
            skipped["right one not found"] += 1
        else:
            asked.append((x, passages, right))
    for x, passages, right in asked[: a.limit or None]:
        t0, yes = time.time(), []
        for t in passages:
            q = f"Does the text answer this question, or hold the fact it asks for? {x['question'][:2000]}"
            r = call(a.url + "/v1/decide", {"input": t, "questions": [{"question": q, "type": "yes_no"}]})
            yes.append(r["results"][0]["options"][0]["probability"])
        order = sorted(range(len(passages)), key=lambda i: -yes[i])
        rows.append({"set": x["set"], "question": x["question"], "passages": len(passages), "before": right.index(True) + 1,
                     "after": [right[i] for i in order].index(True) + 1, "yes": [round(v, 4) for v in yes], "seconds": round(time.time() - t0, 2)})
    speed = call(a.url + "/v1/speed")
    out = {"model": speed.get("weights"), "machine": {k: speed.get(k) for k in ("cpu", "cores", "kernels")}, "skipped": skipped, "summary": {}, "rows": rows}
    for s in sorted({r["set"] for r in rows}) + ["all"]:
        rs = [r for r in rows if s in (r["set"], "all")]
        m = {"questions": len(rs), "gained": sum(r["after"] < r["before"] for r in rs), "lost": sum(r["after"] > r["before"] for r in rs),
             "seconds_median": statistics.median(r["seconds"] for r in rs)}
        for k in ("before", "after"):
            m[k] = {"right_first": round(sum(r[k] == 1 for r in rs) / len(rs), 4), "mrr": round(sum(1 / r[k] for r in rs) / len(rs), 4)}
        out["summary"][s] = m
    print(json.dumps({k: v for k, v in out.items() if k != "rows"}, indent=1))
    if a.out:
        open(a.out, "w").write(json.dumps(out, indent=1, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()
