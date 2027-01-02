#!/usr/bin/env python3
"""Turn a finished CPU training run into the GGUF files the engines load (TR-006).

    python3 training/export_gguf.py --run runs/tazkiya-1 [--llama-cpp third_party/llama.cpp]

Converts RUN/merged with llama.cpp's converter, quantises it to q4_k_m and q8_0, and adds the hashes to RUN/manifest.json.
Needs a llama.cpp checkout whose llama-quantize is built (third_party/README.md), and the packages torch, transformers and gguf.
"""
import argparse, json, os, subprocess, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from tazkiya import ROOT, sha256_file  # noqa: E402

def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--run", required=True); ap.add_argument("--llama-cpp", default=os.path.join(ROOT, "third_party", "llama.cpp"))
    ap.add_argument("--name", default="candidate-system1"); ap.add_argument("--keep-bf16", action="store_true")
    a = ap.parse_args(argv)
    quantize = os.path.join(a.llama_cpp, "build", "bin", "llama-quantize"); convert = os.path.join(a.llama_cpp, "convert_hf_to_gguf.py")
    for p in (quantize, convert, os.path.join(a.run, "merged", "config.json"), os.path.join(a.run, "manifest.json")):
        if not os.path.exists(p):
            raise SystemExit(f"missing {p}")
    full = os.path.join(a.run, f"{a.name}-bf16.gguf")
    subprocess.run([sys.executable, convert, os.path.join(a.run, "merged"), "--outtype", "bf16", "--outfile", full], check=True)
    out = {}
    for q in ("q4_k_m", "q8_0"):
        path = os.path.join(a.run, f"{a.name}-{q}.gguf")
        subprocess.run([quantize, full, path, q.upper()], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        out[q] = {"file": os.path.basename(path), "sha256": sha256_file(path), "bytes": os.path.getsize(path)}
    if not a.keep_bf16:
        os.remove(full)
    mp = os.path.join(a.run, "manifest.json")
    with open(mp) as f:
        m = json.load(f)
    m["gguf"] = out
    m["next"] = "copy the q4_k_m file to models/, run regression_500 on both models, then: python3 training/tazkiya.py promote ... --adapter-hash " + m["adapter_hash"][:16]
    with open(mp, "w") as f:
        json.dump(m, f, indent=2)
    print(json.dumps(out, indent=2))
    return 0

if __name__ == "__main__":
    sys.exit(main())
