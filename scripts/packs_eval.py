#!/usr/bin/env python3
"""Measure a knowledge pack made from real web pages (Phase 48): is the passage with the answer found, and is the
answer right?

Usage: python3 scripts/packs_eval.py build|retrieval|answers|page-text|delete [--base URL] [--out DIR]
  build      makes the pack "Phase48 evaluation" from four sources (Wikipedia twice, a web book, a paper) and waits
  retrieval  for each question with a known answer: is a passage of the right page that states it in the first 1, 4, 8
  answers    asks the quick model each question, with the pack; questions the pack cannot answer must be declined
  page-text  compares the stored text of each Wikipedia page with the plain text the encyclopedia's own API gives
  delete     removes the pack
The questions are in benchmarks/packs_phase48/questions.json. An answer is judged by a pattern, written before the run.
"""
import glob, json, os, re, sys, time, urllib.error, urllib.parse, urllib.request

args = sys.argv[1:]
BASE = args[args.index("--base") + 1] if "--base" in args else "http://127.0.0.1:8080"
OUT = args[args.index("--out") + 1] if "--out" in args else "benchmarks/packs_phase48"
NAME = "Phase48 evaluation"
SOURCES = [
    dict(url="https://en.wikipedia.org/wiki/Barn_owl", scope="linked", max_pages=6, max_depth=1),
    dict(url="https://en.wikipedia.org/wiki/Alan_Turing", scope="linked", max_pages=6, max_depth=1),
    dict(url="https://doc.rust-lang.org/book/ch04-00-understanding-ownership.html", scope="section", max_pages=8, max_depth=3),
    dict(url="https://doc.rust-lang.org/book/ch03-02-data-types.html", scope="page", max_pages=1),
    dict(url="https://arxiv.org/pdf/1706.03762", scope="page", max_pages=1),
]


def call(method, path, body=None, secs=300):
    r = urllib.request.Request(BASE + path, method=method, headers={"content-type": "application/json"},
                               data=None if body is None else json.dumps(body).encode())
    with urllib.request.urlopen(r, timeout=secs) as x:
        return json.loads(x.read() or "null")


def pack():
    return next((b["id"] for b in call("GET", "/v1/kb")["bases"] if b["name"] == NAME), None)


def save(name, v):
    os.makedirs(OUT, exist_ok=True)
    json.dump(v, open(os.path.join(OUT, name), "w"), indent=1, ensure_ascii=False)


def build():
    kb = pack() or call("POST", "/v1/kb", {"name": NAME, "description": "Made by scripts/packs_eval.py"})["id"]
    have = {u["url"] for u in call("GET", f"/v1/kb/{kb}/units")["units"]}
    for s in SOURCES:
        if s["url"] not in have:
            call("POST", f"/v1/kb/{kb}/units", s)
    t = time.time()
    while True:
        us = call("GET", f"/v1/kb/{kb}/units")["units"]
        if all(u["status"] not in ("queued", "crawling") and not u["reading"] and u["embedded"] >= u["passages"] for u in us):
            break
        time.sleep(5)
    save("build.json", {"seconds_waited": round(time.time() - t), "units": [{k: u.get(k) for k in ("title", "url", "status", "pages", "passages", "chars", "outcome")} for u in us]})
    for u in us:
        print(u["status"], u["title"], u["pages"], "pages", u["passages"], "passages")


def questions():
    return json.load(open("benchmarks/packs_phase48/questions.json"))


def retrieval():
    kb, qs = pack(), [q for q in questions() if q["answer"]]
    out = {}
    for mode in ("lexical", "vector", "hybrid"):
        rows, took = [], []
        for q in qs:
            r = call("POST", f"/v1/kb/{kb}/search", {"query": q["q"], "k": 8, "mode": mode})
            took.append(r["took_ms"])
            ok = [i for i, h in enumerate(r["results"]) if h["doc_title"].startswith(q["page"]) and re.search(q["answer"], h["text"], re.I)]
            rows.append({"q": q["q"], "first": ok[0] + 1 if ok else None, "fallback": r.get("fallback")})
        at = lambda k: sum(1 for x in rows if x["first"] and x["first"] <= k)
        out[mode] = {"questions": len(qs), "at_1": at(1), "at_4": at(4), "at_8": at(8), "median_ms": sorted(took)[len(took) // 2], "rows": rows}
        print(mode, {k: v for k, v in out[mode].items() if k != "rows"}, "missed:", [x["q"] for x in rows if not x["first"]])
    save("retrieval.json", out)


NO = re.compile(r"(do(es)? ?n.t|do(es)? not|not|no) (\w+ ){0,4}(contain|mention|provide|information|answer|say|state|specif|found|cover|include|know|have)|cannot|can.t|unable|not (in|covered|found|given|available)", re.I)


def answers():
    kb, rows = pack(), []
    for q in questions():
        t = time.time()
        r = call("POST", "/v1/chat", {"messages": [{"role": "user", "content": q["q"]}], "force_mode": "fast", "stream": False, "ephemeral": True,
                                      "knowledge": {"kb": kb, "mode": "rag"}})
        text = r.get("content") or (r.get("message") or {}).get("content") or ""
        ok = bool(re.search(q["answer"], text, re.I)) if q["answer"] else bool(NO.search(text))
        rows.append({"q": q["q"], "ok": ok, "known": bool(q["answer"]), "secs": round(time.time() - t, 1), "answer": text[:600],
                     "sources": [s.get("doc_title") for s in r.get("sources") or [] if s.get("chunk_id")]})
        print("ok " if ok else "BAD", q["q"], "|", " ".join(text.split())[:140], flush=True)
        save("answers.json", {"right": sum(x["ok"] for x in rows if x["known"]), "of": sum(x["known"] for x in rows),
                              "declined": sum(x["ok"] for x in rows if not x["known"]), "of_unknown": sum(not x["known"] for x in rows),
                              "median_s": sorted(x["secs"] for x in rows)[len(rows) // 2], "rows": rows})


def page_text():
    """Word recall and precision of the stored page against `prop=extracts` (plain text, without tables and infobox)."""
    from collections import Counter
    kb, rows = pack(), []
    cut = re.compile(r"\n=+ (References|See also|External links|Further reading|Notes|Bibliography|Sources|Citations|Notes and references|Explanatory notes) =+\n.*", re.S)
    for d in call("GET", f"/v1/kb/{kb}/documents")["documents"]:
        if "wikipedia.org/wiki/" not in (d.get("url") or ""):
            continue
        name = urllib.parse.unquote(d["url"].rsplit("/wiki/", 1)[1])
        api = "https://en.wikipedia.org/w/api.php?" + urllib.parse.urlencode({"action": "query", "prop": "extracts", "explaintext": 1, "format": "json", "titles": name, "redirects": 1})
        req = urllib.request.Request(api, headers={"user-agent": "KnowledgePackReader/1.0"})
        ref = None
        for wait in (6, 30, 60):
            time.sleep(wait)
            try:
                ref = next(iter(json.load(urllib.request.urlopen(req, timeout=30))["query"]["pages"].values())).get("extract", "")
                break
            except urllib.error.HTTPError as e:
                if e.code != 429:
                    raise
        if ref is None:
            rows.append({"page": d["title"], "not_compared": "the encyclopedia's API answered 429 three times"})
            print(rows[-1])
            continue
        mine = open(glob.glob(f"data/runtime/kb/{kb}/{d['sha256'][:32]}.md")[0]).read()
        bag = lambda s: Counter(re.findall(r"\w+", s.lower()))
        a, b = bag(cut.sub("", ref)), bag(mine)
        prose = bag("\n".join(l for l in mine.split("\n") if not l.startswith("|")))
        rows.append({"page": d["title"], "words": sum(a.values()), "recall": round(sum((a & b).values()) / max(1, sum(a.values())), 4),
                     "precision": round(sum((a & prose).values()) / max(1, sum(prose.values())), 4)})
        print(rows[-1])
    save("page_text.json", rows)


def delete():
    print(call("DELETE", f"/v1/kb/{pack()}"))


what = {"build": build, "retrieval": retrieval, "answers": answers, "page-text": page_text, "delete": delete}.get(args[0] if args else "")
if not what:
    sys.exit(__doc__)
what()
