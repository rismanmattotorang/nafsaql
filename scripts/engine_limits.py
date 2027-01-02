#!/usr/bin/env python3
"""The engine's measured limits (FR-E43, NFR-E01, NFR-E02) on real models, through its server, in turns.

restart     Is a saved conversation faster to read back than to read again? For each length, a named conversation is
            read, the engine is stopped and started, and its next turn is timed, with and without the saved file. The
            wall time of a one-token reply is used, because it includes reading the file.
constraint  What does holding a reply to a form add to a step? The same greedy reply is written free and held to a
            pattern that allows any text, so both arms write the same tokens; the order swaps every round.
before      Is any workload slower than with an older build? Two servers, the older binary (`--old`) and this one, take
            turns at reading 512 and 2,048 tokens, and at writing alone and as four at once.

    python3 scripts/engine_limits.py restart|constraint --model models/Qwen3-1.7B-Q4_K_M.gguf [--out FILE]
    python3 scripts/engine_limits.py before --model MODEL --old PATH/nafs-smiley-server [--out FILE]

Nothing else may use the machine; the load average is stored with the result.
"""
import argparse, json, os, signal, socket, statistics, subprocess, sys, tempfile, time, urllib.request
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
WORDS = "the harbour keeps its lamps lit while boats return with nets of silver fish and quiet songs about rain".split()


class Server:
    def __init__(self, a, binary, *extra):
        self.cmd = [binary, "-m", a.model, "--alias", "x", "-t", str(a.threads), "--prefill-threads", str(a.prefill), "-c", "8192", *extra]
        self.start()

    def start(self):
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            self.port = s.getsockname()[1]
        self.proc = subprocess.Popen([*self.cmd, "--port", str(self.port)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(600):
            if self.proc.poll() is not None:
                sys.exit("the server ended: " + " ".join(self.cmd))
            try:
                urllib.request.urlopen(f"http://127.0.0.1:{self.port}/health", timeout=2).read()
                return
            except OSError:
                time.sleep(0.2)
        sys.exit("the server did not start")

    def stop(self):
        if self.proc.poll() is None:
            self.proc.send_signal(signal.SIGTERM)
            self.proc.wait(120)

    def chat(self, messages, n, **extra):
        body = {"messages": messages, "max_tokens": n, "temperature": 0, "chat_template_kwargs": {"enable_thinking": False}, **extra}
        req = urllib.request.Request(f"http://127.0.0.1:{self.port}/v1/chat/completions", data=json.dumps(body).encode(), headers={"content-type": "application/json"})
        t0 = time.time()
        with urllib.request.urlopen(req, timeout=3600) as r:
            return json.load(r), time.time() - t0


def text(words, salt):
    """Words in an order of their own for each salt, so no prompt shares a beginning with another."""
    return f"{salt}. " + " ".join(WORDS[(i * 7 + salt * 3 + i // 5) % len(WORDS)] for i in range(words))


def user(s):
    return [{"role": "user", "content": s}]


def paired(a, b):
    """Times of both arms, one pair a round: the median of b over a, and its range."""
    r = [y / x for x, y in zip(a, b)]
    return {"ratio_median": round(statistics.median(r), 4), "ratios": [round(x, 4) for x in r]}


def restart(a):
    rows = []
    with tempfile.TemporaryDirectory(prefix="nafs-kv-") as d:
        for words in a.lengths:
            for rnd in range(a.rounds):
                took = {}
                for arm in (("saved", "again") if rnd % 2 == 0 else ("again", "saved")):
                    s = Server(a, a.bin, *(["--kv-dir", os.path.join(d, f"{words}-{rnd}")] if arm == "saved" else []))
                    try:
                        first = user(text(words, rnd + 1))
                        r, _ = s.chat(first, 8, conversation="c")
                        s.stop(), s.start()
                        turn = [*first, {"role": "assistant", "content": r["choices"][0]["message"]["content"]}, *user("Go on.")]
                        r, wall = s.chat(turn, 1, conversation="c")
                    finally:
                        s.stop()
                    t = r["timings"]
                    took[arm] = {"wall_s": round(wall, 3), "read": t["prompt_n"], "from_cache": t["cache_n"]}
                rows.append({"words": words, "round": rnd, **took})
                print(rows[-1], flush=True)
    by = {}
    for words in a.lengths:
        rs = [r for r in rows if r["words"] == words]
        by[words] = {"tokens": rs[0]["again"]["read"] + rs[0]["again"]["from_cache"], "restored": all(r["saved"]["from_cache"] > 0 for r in rs),
                     **paired([r["again"]["wall_s"] for r in rs], [r["saved"]["wall_s"] for r in rs])}
    return rows, {"saved over again": by, "holds": all(v["restored"] and v["ratio_median"] < 1 for v in by.values() if v["tokens"] >= 256)}


def constraint(a):
    asks = ["Write a short story about a lighthouse keeper.", "Explain why the sky is blue.", "Describe a market in the morning.", "Give advice on learning to cook."]
    s, rows = Server(a, a.bin, "--speculate=false"), []
    try:
        for ask in asks:  # read once, so that both arms find the prompt in the cache
            s.chat(user(ask), 1)
        for rnd in range(a.rounds):
            for i, ask in enumerate(asks):
                got = {}
                for arm in (("free", "held") if (rnd + i) % 2 == 0 else ("held", "free")):
                    r, _ = s.chat(user(ask), 128, **({"guided_regex": "(.|\\n)*"} if arm == "held" else {}))
                    t = r["timings"]
                    got[arm] = (t["predicted_ms"] / max(t["predicted_n"], 1), r["choices"][0]["message"]["content"])
                rows.append({"round": rnd, "ask": i, "free_ms": round(got["free"][0], 3), "held_ms": round(got["held"][0], 3), "same": got["free"][1] == got["held"][1]})
                print(rows[-1], flush=True)
    finally:
        s.stop()
    p = paired([r["free_ms"] for r in rows], [r["held_ms"] for r in rows])
    return rows, {"held over free, time for a token": p, "same_replies": all(r["same"] for r in rows), "holds": p["ratio_median"] < 1.05}


def before(a):
    if not a.old:
        sys.exit("before needs --old, the older nafs-smiley-server")
    arms = {"old": Server(a, os.path.abspath(a.old)), "new": None}
    rows = []
    try:
        arms["new"] = Server(a, a.bin, "--speculate=false")  # the older build does not guess ahead

        def read(s, words, salt):
            r, _ = s.chat(user(text(words, salt)), 1)
            return r["timings"]["prompt_ms"] / max(r["timings"]["prompt_n"], 1)

        def write(s, salt):
            r, _ = s.chat(user(f"Write a long story about harbour number {salt}."), 96)
            return r["timings"]["predicted_ms"] / max(r["timings"]["predicted_n"], 1)

        def four(s, salt):
            with ThreadPoolExecutor(4) as pool:
                t0 = time.time()
                n = sum(r["timings"]["predicted_n"] for r, _ in pool.map(lambda i: s.chat(user(f"Write a long story about ship number {salt * 4 + i}."), 64), range(4)))
                return 1000 * (time.time() - t0) / n

        work = {"read 400 words": lambda s, k: read(s, 400, k), "read 1600 words": lambda s, k: read(s, 1600, k), "write alone": write, "write four at once": four}
        work = {n: f for n, f in work.items() if a.only in n}
        for rnd in range(a.rounds):
            for i, (name, f) in enumerate(work.items()):
                got = {arm: f(arms[arm], rnd + 1) for arm in (("old", "new") if (rnd + i) % 2 == 0 else ("new", "old"))}
                rows.append({"round": rnd, "work": name, **{k: round(v, 3) for k, v in got.items()}})
                print(rows[-1], flush=True)
    finally:
        for s in arms.values():
            if s:
                s.stop()
    by = {n: paired([r["old"] for r in rows if r["work"] == n], [r["new"] for r in rows if r["work"] == n]) for n in work}
    return rows, {"new over old, time for a token": by, "holds": all(v["ratio_median"] <= 1.02 for v in by.values())}


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("what", choices=["restart", "constraint", "before"])
    p.add_argument("--model", required=True)
    p.add_argument("--bin", default=os.path.join(ROOT, "rust/target/release/nafs-smiley-server"))
    p.add_argument("--old")
    p.add_argument("--only", default="", help="before: workloads whose name holds this text")
    p.add_argument("--rounds", type=int, default=5)
    p.add_argument("--threads", type=int, default=3)
    p.add_argument("--prefill", type=int, default=4)
    p.add_argument("--lengths", type=lambda s: [int(x) for x in s.split(",")], default=[250, 800, 2400], help="words of the saved conversation")
    p.add_argument("--out")
    a = p.parse_args()
    a.bin = os.path.abspath(a.bin)
    load = [round(os.getloadavg()[0], 1)]
    rows, summary = {"restart": restart, "constraint": constraint, "before": before}[a.what](a)
    load.append(round(os.getloadavg()[0], 1))
    out = {"what": a.what, "model": os.path.basename(a.model), "date": time.strftime("%Y-%m-%d"), "threads": a.threads, "prefill_threads": a.prefill,
           "load_1m_before_and_after": load, "summary": summary, "rows": rows}
    print(json.dumps(summary, indent=1))
    if a.out:
        os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
        open(a.out, "w").write(json.dumps(out, indent=1) + "\n")


if __name__ == "__main__":
    main()
