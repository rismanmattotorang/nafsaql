#!/usr/bin/env python3
"""Nafs-Aql's engine beside LiteRT-LM 0.21.0 on one machine: prompt tokens read and tokens written per second.

Both run Qwen3-1.7B with 4-bit weights in 32-weight blocks (ours: GGUF Q4_K_M; theirs: wi4b32 with float activations, from
litert-community), the same number of threads, prompt and reply length. The engines take turns, so a change in the
machine's load reaches both. Their figures come from their own `Benchmark` class. First-run compilation of their weight
cache is excluded by one run that is not counted.

    python benchmarks/engines/compare.py --speed <speed example> --gguf <file> --litert <file> --out result.json
"""
import argparse, json, os, platform, statistics, subprocess, sys


def litert_child(model, threads, prompt, written, cache):
    import litert_lm as lm

    bench = lm.Benchmark(model, backend=lm.Backend.CPU(thread_count=threads), prefill_tokens=prompt,
                         decode_tokens=written, cache_dir=cache)
    r = bench.run()
    print("RESULT " + json.dumps({"read_tps": r.last_prefill_tokens_per_second, "read_n": r.last_prefill_token_count,
                                  "write_tps": r.last_decode_tokens_per_second, "write_n": r.last_decode_token_count,
                                  "init_s": r.init_time_in_second}))


def cpu_name():
    try:
        for line in open("/proc/cpuinfo"):
            if line.lower().startswith(("model name", "cpu part")):
                return line.split(":", 1)[1].strip()
    except OSError:
        pass
    return platform.processor() or platform.machine()


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--speed"), p.add_argument("--gguf"), p.add_argument("--litert"), p.add_argument("--out")
    p.add_argument("--threads", type=int, default=os.cpu_count())
    p.add_argument("--rounds", type=int, default=4)
    p.add_argument("--shapes", default="128x64,512x64,1024x64")
    p.add_argument("--cache", default="/tmp/litert-cache")
    p.add_argument("--child", nargs=5)
    a = p.parse_args()
    if a.child:
        m, t, n, w, c = a.child
        return litert_child(m, int(t), int(n), int(w), c)
    os.makedirs(a.cache, exist_ok=True)

    def theirs(n, w):
        r = subprocess.run([sys.executable, __file__, "--child", a.litert, str(a.threads), str(n), str(w), a.cache],
                           capture_output=True, text=True)
        line = [x for x in r.stdout.splitlines() if x.startswith("RESULT ")]
        if not line:
            sys.exit("LiteRT-LM gave no result:\n" + (r.stdout + r.stderr)[-3000:])
        return json.loads(line[0][7:])

    def ours(n, w):
        r = subprocess.run([a.speed, a.gguf, str(a.threads), str(n), str(w), "1"], capture_output=True, text=True, check=True)
        return json.loads(r.stdout.strip().splitlines()[-1])

    out = {"cpu": cpu_name(), "machine": platform.machine(), "cores": os.cpu_count(), "threads": a.threads,
           "litert_lm": "0.21.0", "model": "Qwen3-1.7B", "shapes": []}
    theirs(128, 8)
    for shape in a.shapes.split(","):
        n, w = map(int, shape.split("x"))
        rows = {"nafs_aql": {"read": [], "write": []}, "litert_lm": {"read": [], "write": []}}
        for i in range(a.rounds):
            for who in (("nafs_aql", "litert_lm") if i % 2 == 0 else ("litert_lm", "nafs_aql")):
                if who == "nafs_aql":
                    r = ours(n, w)
                    out["kernels"] = r["kernels"]
                    print("phases", n, r.get("read_ms"), flush=True)
                    rows[who]["read"].append(r["read_tps"][0]), rows[who]["write"].append(r["write_tps"][0])
                else:
                    r = theirs(n, w)
                    rows[who]["read"].append(r["read_tps"]), rows[who]["write"].append(r["write_tps"])
        med = {k: {m: round(statistics.median(v), 2) for m, v in d.items()} for k, d in rows.items()}
        ratio = {m: round(med["nafs_aql"][m] / med["litert_lm"][m], 3) for m in ("read", "write")}
        out["shapes"].append({"prompt": n, "written": w, "median_tps": med, "ours_over_theirs": ratio, "rounds": rows})
        print(json.dumps({"prompt": n, "written": w, **med, "ours_over_theirs": ratio}), flush=True)
    if a.out:
        json.dump(out, open(a.out, "w"), indent=1)
    print("FULL " + json.dumps(out))


if __name__ == "__main__":
    main()
