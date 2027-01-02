#!/usr/bin/env python3
"""Tazkiya training on a CPU: BF16 LoRA with PyTorch, resumable (TR-004, TR-005, TR-006, decision 035).

    python3 training/train_cpu.py --data data/tazkiya/train.jsonl --val data/tazkiya/val.jsonl --out runs/tazkiya-1
    python3 training/train_cpu.py ... --max-minutes 300     # stop cleanly; the same command goes on from there
    python3 training/train_cpu.py ... --dry-run             # validate the data and print the configuration
    python3 training/train_cpu.py ... --bench               # time a few steps and estimate the whole run

LoRA rank 16, alpha 16, dropout 0, learning rate 2e-4, 1 to 3 epochs, effective batch 16, all attention and MLP
projections (TR-004). The base weights stay in BF16 instead of 4-bit: the 4-bit kernels QLoRA uses need an accelerator.
Needs torch, transformers and about 10 GB of memory for Qwen3-1.7B; a processor with AMX or AVX512-BF16 is many
times faster than one with AVX2. Training sees the prompt the quick model is served with (system prompt and domain instruction),
and only the answer counts towards the loss. Every checkpoint holds the adapter, the optimiser and the position.
"""
import argparse, json, math, os, platform, random, re, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from train_unsloth import TARGETS, load_examples, sha256_path  # noqa: E402  (shared checks: TR-001, TR-002)

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
IGNORE = -100

def serving_prompts(root=ROOT):
    """The system prompt and the domain instructions the gateway sends, read from their sources so they cannot drift."""
    with open(os.path.join(root, "config", "nafs-aql.toml")) as f:
        system = json.loads(re.search(r'^system_prompt = (".*")\s*$', f.read(), re.M).group(1))
    with open(os.path.join(root, "rust", "crates", "nafs-core", "src", "orchestrator.rs")) as f:
        body = re.search(r"fn domain_instruction\(.*?\n\}", f.read(), re.S).group(0)
    ins = {m.group(1).lower(): json.loads(f'"{m.group(2)}"') for m in re.finditer(r'Domain::(\w+) => "((?:[^"\\]|\\.)*)"', body)}
    ins["default"] = json.loads('"' + re.search(r'_ => "((?:[^"\\]|\\.)*)"', body).group(1) + '"')
    return system, ins

def with_system(row, system, ins):
    return [{"role": "system", "content": f"{system}\n\n{ins.get(row['domain'], ins['default'])}"}] + row["messages"]

def encode(tok, messages, max_seq):
    """Token ids and labels; only the assistant's answer and its end token are learned."""
    prompt = tok.apply_chat_template(messages[:-1], tokenize=False, add_generation_prompt=True, enable_thinking=False)
    a = tok(prompt, add_special_tokens=False)["input_ids"]
    b = tok(messages[-1]["content"].strip() + "<|im_end|>", add_special_tokens=False)["input_ids"]
    if len(a) + len(b) > max_seq:
        return None  # a cut answer would teach the model to stop early
    return a + b, [IGNORE] * len(a) + b

def plan(n, lengths, epochs, batch, micro, seed):
    """Every optimiser step as a list of micro-batches. Depends only on its arguments, so a resumed run sees the same order."""
    rng = random.Random(seed); steps = []
    for _ in range(epochs):
        idx = list(range(n)); rng.shuffle(idx)
        for i in range(0, n, batch):
            g = sorted(idx[i:i + batch], key=lambda k: (lengths[k], k))
            steps.append([g[j:j + micro] for j in range(0, len(g), micro)])
    return steps

def lr_at(step, total, base, warmup=0.03):
    w = max(1, math.ceil(total * warmup))
    return base * (step + 1) / w if step < w else base * max(0.0, (total - step) / max(1, total - w))

def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--data", required=True); ap.add_argument("--val")
    ap.add_argument("--base", default=os.path.join(ROOT, "models", "hf", "Qwen3-1.7B"), help="folder with the Hugging Face weights")
    ap.add_argument("--out", default="runs/tazkiya"); ap.add_argument("--epochs", type=int, default=2, choices=[1, 2, 3])
    ap.add_argument("--max-seq", type=int, default=1536); ap.add_argument("--seed", type=int, default=3407)
    ap.add_argument("--micro", type=int, default=4); ap.add_argument("--threads", type=int, default=0)
    ap.add_argument("--with-rationale", action="store_true"); ap.add_argument("--save-steps", type=int, default=10)
    ap.add_argument("--max-minutes", type=float, default=0, help="stop after this time, with a checkpoint (0 = no limit)")
    ap.add_argument("--dry-run", action="store_true"); ap.add_argument("--bench", action="store_true")
    a = ap.parse_args(argv)
    t0 = time.time()
    system, ins = serving_prompts()
    rows = load_examples(a.data, a.with_rationale)
    val = load_examples(a.val, a.with_rationale) if a.val else []
    cfg = {"base": os.path.basename(a.base.rstrip("/")), "method": "BF16 LoRA on a CPU", "r": 16, "lora_alpha": 16, "lora_dropout": 0.0,
           "target_modules": TARGETS, "learning_rate": 2e-4, "epochs": a.epochs, "effective_batch": 16, "max_seq_length": a.max_seq,
           "seed": a.seed, "with_rationale": a.with_rationale, "train_sha256": sha256_path(a.data)}
    print(json.dumps({"config": cfg, "examples": len(rows)}, indent=2), flush=True)
    if a.dry_run:
        print("dry run: data and configuration are valid; no training performed"); return 0

    import torch, transformers
    from torch import nn
    from transformers import AutoModelForCausalLM, AutoTokenizer
    if a.threads:
        torch.set_num_threads(a.threads)
    torch.manual_seed(a.seed)
    tok = AutoTokenizer.from_pretrained(a.base)
    enc = [e for e in (encode(tok, with_system(r, system, ins), a.max_seq) for r in rows) if e]
    venc = [e for e in (encode(tok, with_system(r, system, ins), a.max_seq) for r in val) if e]
    print(f"{len(enc)} examples, {sum(len(e[0]) for e in enc)} tokens; {len(rows) - len(enc)} longer than {a.max_seq} left out", flush=True)
    model = AutoModelForCausalLM.from_pretrained(a.base, dtype=torch.bfloat16)
    model.config.use_cache = False
    for p in model.parameters():
        p.requires_grad_(False)

    class Lora(nn.Module):
        """y = W x + (alpha / r) B A x, with W frozen in BF16 and A, B trained in FP32."""
        def __init__(self, base):
            super().__init__()
            self.base = base
            self.A = nn.Parameter(torch.empty(16, base.in_features)); self.B = nn.Parameter(torch.zeros(base.out_features, 16))
            nn.init.kaiming_uniform_(self.A, a=math.sqrt(5))
        def forward(self, x):
            return self.base(x) + (x @ self.A.to(x.dtype).T) @ self.B.to(x.dtype).T

    params = {}
    for name, mod in list(model.named_modules()):
        for child, lin in list(mod.named_children()):
            if child in TARGETS and isinstance(lin, nn.Linear):
                lo = Lora(lin); setattr(mod, child, lo)
                params[f"{name}.{child}.A"] = lo.A; params[f"{name}.{child}.B"] = lo.B
    print(f"{len(params) // 2} adapted projections, {sum(p.numel() for p in params.values()) / 1e6:.1f} M trained values", flush=True)
    opt = torch.optim.AdamW(params.values(), lr=2e-4, betas=(0.9, 0.999), weight_decay=0.01)

    def loss_sum(batch):
        """Summed loss over the learned tokens of a right-padded batch, and how many there are. Only their logits are made."""
        n = max(len(e[0]) for e in batch)
        ids = torch.full((len(batch), n), tok.pad_token_id); lab = torch.full((len(batch), n), IGNORE); att = torch.zeros((len(batch), n), dtype=torch.long)
        for i, (x, y) in enumerate(batch):
            ids[i, :len(x)] = torch.tensor(x); lab[i, :len(y)] = torch.tensor(y); att[i, :len(x)] = 1
        h = model.model(input_ids=ids, attention_mask=att).last_hidden_state[:, :-1]
        keep = lab[:, 1:] != IGNORE
        logits = model.lm_head(h[keep]).float()
        return nn.functional.cross_entropy(logits, lab[:, 1:][keep], reduction="sum"), int(keep.sum())

    def evaluate():
        if not venc:
            return None
        s = n = 0
        model.eval()
        with torch.no_grad():
            order = sorted(range(len(venc)), key=lambda k: len(venc[k][0]))
            for i in range(0, len(order), 8):
                l, k = loss_sum([venc[j] for j in order[i:i + 8]]); s += l.item(); n += k
        model.train()
        return s / n

    steps = plan(len(enc), [len(e[0]) for e in enc], a.epochs, 16, a.micro, a.seed)
    os.makedirs(a.out, exist_ok=True)
    ck, start, log, spent = os.path.join(a.out, "checkpoint.pt"), 0, [], 0.0
    if os.path.exists(ck) and not a.bench:
        st = torch.load(ck, weights_only=True)
        if st["config"] != json.dumps(cfg, sort_keys=True):
            raise SystemExit(f"{ck} belongs to a run with other settings or data; choose another --out")
        with torch.no_grad():
            for k, p in params.items():
                p.copy_(st["params"][k])
        opt.load_state_dict(st["opt"]); start, log, spent = st["step"], json.loads(st["log"]), st["seconds"]
        print(f"resumed at step {start} of {len(steps)}", flush=True)
    elif not a.bench:
        log.append({"step": 0, "val_loss": evaluate()}); print(log[-1], flush=True)

    def save(step):
        torch.save({"config": json.dumps(cfg, sort_keys=True), "step": step, "params": {k: p.detach() for k, p in params.items()},
                    "opt": opt.state_dict(), "log": json.dumps(log), "seconds": spent + time.time() - t0}, ck + ".tmp")
        os.replace(ck + ".tmp", ck)

    model.train()
    bench_tokens, bench_t = 0, time.time()
    for s in range(start, len(steps)):
        t = time.time(); tot = cnt = 0
        n_learn = sum(sum(y != IGNORE for y in enc[i][1]) for mb in steps[s] for i in mb)
        for mb in steps[s]:
            l, k = loss_sum([enc[i] for i in mb]); (l / n_learn).backward(); tot += l.item(); cnt += k
        lr = lr_at(s, len(steps), 2e-4)
        for g in opt.param_groups:
            g["lr"] = lr
        gn = float(nn.utils.clip_grad_norm_(params.values(), 1.0))
        opt.step(); opt.zero_grad(set_to_none=True)
        toks = sum(len(enc[i][0]) for mb in steps[s] for i in mb); bench_tokens += toks
        log.append({"step": s + 1, "loss": round(tot / cnt, 4), "grad_norm": round(gn, 3), "lr": lr, "tokens": toks, "seconds": round(time.time() - t, 1)})
        print(f"step {s + 1}/{len(steps)} loss {tot / cnt:.4f} grad {gn:.2f} {toks} tokens {time.time() - t:.0f} s", flush=True)
        if a.bench and s - start >= 2:
            rate = bench_tokens / (time.time() - bench_t)
            total = sum(len(e[0]) for e in enc) * a.epochs
            print(f"bench: {rate:.0f} tokens/s; {total} tokens in the whole run, about {total / rate / 3600:.1f} h"); return 0
        if (s + 1) % a.save_steps == 0 or s + 1 == len(steps):
            save(s + 1)
        if a.max_minutes and time.time() - t0 > a.max_minutes * 60 and s + 1 < len(steps):
            save(s + 1); print(f"stopped at step {s + 1} of {len(steps)}; run the same command to go on"); return 3

    log.append({"step": len(steps), "val_loss": evaluate()}); print(log[-1], flush=True)
    from safetensors.torch import save_file
    adapter, merged = os.path.join(a.out, "adapter"), os.path.join(a.out, "merged")
    os.makedirs(adapter, exist_ok=True)
    peft = {f"base_model.model.{k[:-2]}.lora_{k[-1]}.weight": p.detach().contiguous() for k, p in params.items()}
    save_file(peft, os.path.join(adapter, "adapter_model.safetensors"))
    with open(os.path.join(adapter, "adapter_config.json"), "w") as f:
        json.dump({"peft_type": "LORA", "task_type": "CAUSAL_LM", "base_model_name_or_path": "Qwen/Qwen3-1.7B" if "1.7B" in cfg["base"] else cfg["base"],
                   "r": 16, "lora_alpha": 16, "lora_dropout": 0.0, "bias": "none", "target_modules": TARGETS}, f, indent=2)
    for name, mod in list(model.named_modules()):
        for child, lo in list(mod.named_children()):
            if isinstance(lo, Lora):
                with torch.no_grad():
                    lo.base.weight.copy_(lo.base.weight.float() + lo.B @ lo.A)
                setattr(mod, child, lo.base)
    model.save_pretrained(merged); tok.save_pretrained(merged)
    dm = os.path.join(os.path.dirname(os.path.abspath(a.data)), "manifest.json")
    manifest = {"created_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "config": cfg, "examples": len(enc),
                "data": {"train_sha256": cfg["train_sha256"], "data_manifest": json.load(open(dm)) if os.path.exists(dm) else None},
                "adapter_hash": sha256_path(adapter), "merged_sha256": sha256_path(merged), "log": log, "train_seconds": round(spent + time.time() - t0),
                "versions": {"torch": torch.__version__, "transformers": transformers.__version__, "python": platform.python_version()},
                "host": {"machine": platform.machine(), "threads": torch.get_num_threads()},
                "next": "python3 training/export_gguf.py --run " + a.out}
    with open(os.path.join(a.out, "manifest.json"), "w") as f:
        json.dump(manifest, f, indent=2)
    print(f"adapter {manifest['adapter_hash'][:16]}, merged model in {merged}")
    return 0

if __name__ == "__main__":
    sys.exit(main())
