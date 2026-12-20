#!/usr/bin/env python3
"""Builds config/models.catalog.json: the models Settings offers to download from Hugging Face (Phase 46).

Every entry is checked against the live Hugging Face API: the repository and file must exist, and the size and
SHA-256 are copied from it (the file list's LFS object id), so the gateway can verify a download. The architecture
comes from the repository's GGUF metadata. Nothing here says a model "works": the gateway reads each downloaded
file's header and says which of the two engines (Smiley Core, Peregrine) can run it.

    python3 -I scripts/build_model_catalog.py            # rewrite config/models.catalog.json
    python3 -I scripts/build_model_catalog.py --check    # exit 1 if the file is out of date or an entry is gone

Roles: system1 = the quick model (small, no thinking), system2 = the reasoning model (thinks before it answers).
"""
import json, os, sys, urllib.request

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
OUT = os.path.join(ROOT, "config", "models.catalog.json")

# (id, role, repo, file, name, note, default, thinking)
ENTRIES = [
    ("s1-qwen3-1.7b-q4km", "system1", "unsloth/Qwen3-1.7B-GGUF", "Qwen3-1.7B-Q4_K_M.gguf",
     "Qwen3 1.7B", "The default quick model. Fast on four cores and good for most questions.", True, False),
    ("s1-qwen3-1.7b-q8", "system1", "Qwen/Qwen3-1.7B-GGUF", "Qwen3-1.7B-Q8_0.gguf",
     "Qwen3 1.7B, higher precision", "The same model with less rounding: a little more accurate, two thirds larger and slower.", False, False),
    ("s1-qwen3-0.6b-q8", "system1", "Qwen/Qwen3-0.6B-GGUF", "Qwen3-0.6B-Q8_0.gguf",
     "Qwen3 0.6B", "The fastest and smallest. Use it on a slow or small machine; expect weaker answers.", False, False),
    ("s1-qwen25-1.5b-q4km", "system1", "Qwen/Qwen2.5-1.5B-Instruct-GGUF", "qwen2.5-1.5b-instruct-q4_k_m.gguf",
     "Qwen2.5 1.5B Instruct", "An earlier Qwen family with a long track record.", False, False),
    ("s1-llama32-1b-q4km", "system1", "unsloth/Llama-3.2-1B-Instruct-GGUF", "Llama-3.2-1B-Instruct-Q4_K_M.gguf",
     "Llama 3.2 1B Instruct", "Meta's small model. Smaller than the default; the Llama licence applies.", False, False),
    ("s1-llama32-3b-q4km", "system1", "unsloth/Llama-3.2-3B-Instruct-GGUF", "Llama-3.2-3B-Instruct-Q4_K_M.gguf",
     "Llama 3.2 3B Instruct", "Meta's 3B model: better answers, about twice the default's size. The Llama licence applies.", False, False),
    ("s1-gemma3-1b-q4km", "system1", "unsloth/gemma-3-1b-it-GGUF", "gemma-3-1b-it-Q4_K_M.gguf",
     "Gemma 3 1B", "Google's small model. Runs on Peregrine only. The Gemma terms apply.", False, False),
    ("s2-qwen3-4b-think-q4km", "system2", "unsloth/Qwen3-4B-Thinking-2507-GGUF", "Qwen3-4B-Thinking-2507-Q4_K_M.gguf",
     "Qwen3 4B Thinking", "The default reasoning model. It thinks before it answers.", True, True),
    ("s2-qwen3-4b-think-q8", "system2", "unsloth/Qwen3-4B-Thinking-2507-GGUF", "Qwen3-4B-Thinking-2507-Q8_0.gguf",
     "Qwen3 4B Thinking, higher precision", "The same model with less rounding: about 70 % larger and slower.", False, True),
    ("s2-qwen3-4b-q4km", "system2", "Qwen/Qwen3-4B-GGUF", "Qwen3-4B-Q4_K_M.gguf",
     "Qwen3 4B (thinks when asked)", "The original Qwen3 4B, which can think or answer directly.", False, True),
    ("s2-qwen3-8b-q4km", "system2", "Qwen/Qwen3-8B-GGUF", "Qwen3-8B-Q4_K_M.gguf",
     "Qwen3 8B", "A stronger reasoner, twice the size: slow on four cores, and needs about 8 GB of memory.", False, True),
    ("s2-r1-distill-1.5b-q4km", "system2", "unsloth/DeepSeek-R1-Distill-Qwen-1.5B-GGUF", "DeepSeek-R1-Distill-Qwen-1.5B-Q4_K_M.gguf",
     "DeepSeek R1 Distill 1.5B", "A small model taught to reason by DeepSeek R1: quick, but it reasons less well than the 4B.", False, True),
    ("s2-r1-distill-7b-q4km", "system2", "unsloth/DeepSeek-R1-Distill-Qwen-7B-GGUF", "DeepSeek-R1-Distill-Qwen-7B-Q4_K_M.gguf",
     "DeepSeek R1 Distill 7B", "A larger reasoner from the same family: slow on four cores, about 7 GB of memory.", False, True),
    ("s2-phi4-mini-reasoning-q4km", "system2", "unsloth/Phi-4-mini-reasoning-GGUF", "Phi-4-mini-reasoning-Q4_K_M.gguf",
     "Phi-4 mini reasoning", "Microsoft's maths-focused reasoner. Runs on Peregrine only.", False, True),
]


def get(url):
    req = urllib.request.Request(url, headers={"User-Agent": "nafs-aql-catalog"})
    return json.load(urllib.request.urlopen(req, timeout=60))


def quant_of(name):
    n = name.upper().replace(".GGUF", "")
    for q in ("UD-Q4_K_XL", "Q4_K_M", "Q4_K_S", "Q5_K_M", "Q5_K_S", "Q6_K", "Q8_0", "Q5_0", "Q4_0", "F16", "BF16"):
        if n.endswith(q) or ("-" + q) in n or ("." + q) in n:
            return q
    return "?"


def build():
    out, errs = [], []
    info_cache, tree_cache = {}, {}
    for id_, role, repo, file, name, note, default, thinking in ENTRIES:
        try:
            if repo not in info_cache:
                info_cache[repo] = get(f"https://huggingface.co/api/models/{repo}?expand[]=gguf&expand[]=gated&expand[]=cardData")
                tree_cache[repo] = {t["path"]: t for t in get(f"https://huggingface.co/api/models/{repo}/tree/main")}
            info, tree = info_cache[repo], tree_cache[repo]
            t = tree[file]
            sha = (t.get("lfs") or {}).get("oid", "")
            if len(sha) != 64:
                raise KeyError("no SHA-256 for " + file)
            out.append({
                "id": id_, "role": role, "name": name, "repo": repo, "file": file, "bytes": t["size"], "sha256": sha,
                "arch": (info.get("gguf") or {}).get("architecture", ""),
                "quant": quant_of(file), "license": (info.get("cardData") or {}).get("license", ""),
                "gated": bool(info.get("gated")), "thinking": thinking, "default": default, "note": note,
            })
        except Exception as e:  # noqa: BLE001
            errs.append(f"{id_}: {repo}/{file}: {e!r}")
    return out, errs


def main():
    check = "--check" in sys.argv
    entries, errs = build()
    for e in errs:
        print("MISSING", e, file=sys.stderr)
    doc = {"schema": "nafs-models/1", "source": "huggingface.co", "entries": entries}
    text = json.dumps(doc, indent=1, ensure_ascii=False) + "\n"
    if check:
        cur = open(OUT).read() if os.path.exists(OUT) else ""
        old = {e["id"]: e for e in json.loads(cur or '{"entries":[]}')["entries"]}
        stale = [e["id"] for e in entries if old.get(e["id"], {}).get("sha256") != e["sha256"]]
        print(f"{len(entries)} entries checked; {len(errs)} gone; {len(stale)} changed: {stale}")
        sys.exit(1 if errs or stale else 0)
    if errs:
        sys.exit(1)
    open(OUT, "w").write(text)
    print(f"wrote {OUT}: {len(entries)} entries ({sum(e['bytes'] for e in entries) / 1e9:.1f} GB in all)")


if __name__ == "__main__":
    main()
