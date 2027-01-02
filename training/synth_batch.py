#!/usr/bin/env python3
"""System 2 answers for training, many at once, on a processor with AMX or AVX512-BF16 (TR-003, decision 035).

    python3 training/synth_batch.py --pilot                       # the prompts of `tazkiya.py synthesize --pilot`
    python3 training/synth_batch.py --pilot --bench 60            # time it for a minute and write nothing

The same work as `tazkiya.py synthesize`, without the gateway's one-question-at-a-time path: the same model
(Qwen3-4B-Thinking-2507, its BF16 weights instead of the 4-bit file), system prompt, temperature and limits, and the same
exact verifier, asked over POST /v1/verify, so a gateway must be running (it needs no model server). A failed answer gets
fresh attempts, without the feedback the gateway would give. Only verified answers are written. The same command goes on
after an interruption (OUT.done lists the finished prompts). Needs torch and transformers, and about 14 GB of memory.
"""
import argparse, ctypes, json, os, random, sys, time, urllib.request, uuid

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import tazkiya as T  # noqa: E402
from train_cpu import serving_prompts  # noqa: E402

THINK_END, IM_END = 151668, 151645  # </think>, <|im_end|>

def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--pilot", action="store_true", required=True)
    ap.add_argument("--model", default=os.path.join(T.ROOT, "models", "hf", "Qwen3-4B-Thinking-2507"))
    ap.add_argument("--out", default=os.path.join(T.ROOT, "data", "tazkiya", "synthetic.jsonl"))
    ap.add_argument("--gateway", default="http://127.0.0.1:8080"); ap.add_argument("--slots", type=int, default=28)
    ap.add_argument("--budget", type=int, default=1024); ap.add_argument("--answer-max", type=int, default=768)
    ap.add_argument("--attempts", type=int, default=2); ap.add_argument("--max-minutes", type=float, default=0)
    ap.add_argument("--bench", type=float, default=0, help="seconds"); ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args(argv)
    import torch
    import torch.nn.functional as F
    from safetensors import safe_open
    from transformers import AutoTokenizer
    torch.manual_seed(a.seed or int(time.time()))
    system, ins = serving_prompts(); tok = AutoTokenizer.from_pretrained(a.model)
    done_path = a.out + ".done"; os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
    done = {l.split()[0] for l in open(done_path) if l.strip()} if os.path.exists(done_path) else set()
    cache = a.out + ".prompts.json"  # the prompts are fetched once, so a resumed run does not need the network
    if not os.path.exists(cache):
        with open(cache + ".tmp", "w") as f:
            json.dump(T.pilot_tasks(), f)
        os.replace(cache + ".tmp", cache)
    with open(cache) as f:
        tasks = json.load(f)
    random.Random(17).shuffle(tasks)  # an unfinished set is then a fair sample of both domains
    queue = [(t, 1) for t in tasks if T.task_key(t[1]) not in done]
    print(f"{len(tasks)} prompts, {len(tasks) - len(queue)} already done", flush=True)

    with open(os.path.join(a.model, "config.json")) as f:
        c = json.load(f)
    L, H, KV, D = c["num_hidden_layers"], c["num_attention_heads"], c["num_key_value_heads"], c["head_dim"]
    G = H // KV; S = a.slots; TM = 512 + a.budget + a.answer_max + 16
    with open(os.path.join(a.model, "model.safetensors.index.json")) as f:
        where = json.load(f)["weight_map"]
    files = {n: safe_open(os.path.join(a.model, n), "pt") for n in set(where.values())}
    get = lambda n: files[where[n]].get_tensor(n)
    def pack(w):
        return torch.ops.mkldnn._reorder_linear_weight(w.contiguous(), S)
    def lin(x, w):
        return torch.ops.mkldnn._linear_pointwise(x, w, None, "none", [], "")
    def norm(x, w):
        y = x.float(); return (y * torch.rsqrt(y.pow(2).mean(-1, keepdim=True) + c["rms_norm_eps"]) * w).to(torch.bfloat16)
    t0 = time.time(); layers = []
    for i in range(L):
        p = f"model.layers.{i}."
        layers.append(({k: pack(get(f"{p}{m}.{k}_proj.weight")) for m, ks in (("self_attn", "qkvo"),) for k in ks}
                       | {k: pack(get(f"{p}mlp.{k}_proj.weight")) for k in ("gate", "up", "down")}
                       | {k: get(p + n + ".weight").float() for k, n in (("n1", "input_layernorm"), ("n2", "post_attention_layernorm"),
                                                                         ("qn", "self_attn.q_norm"), ("kn", "self_attn.k_norm"))}))
    emb = get("model.embed_tokens.weight"); fin = get("model.norm.weight").float()
    head = pack(emb if c["tie_word_embeddings"] else get("lm_head.weight"))
    print(f"model ready in {time.time() - t0:.0f} s, {S} slots", flush=True)
    K, V = ([torch.empty(S, KV, TM, D, dtype=torch.bfloat16) for _ in range(L)] for _ in range(2))
    libc = ctypes.CDLL(None)
    def release(i):
        """Gives a finished slot's memory back, so the cache costs what the answers in progress need and not the longest ones."""
        for t in K + V:
            a0 = t[i].data_ptr(); lo = (a0 + 4095) // 4096 * 4096; hi = (a0 + t[i].nbytes) // 4096 * 4096
            libc.madvise(ctypes.c_void_p(lo), ctypes.c_size_t(hi - lo), 4)  # MADV_DONTNEED
    inv = 1.0 / (c["rope_theta"] ** (torch.arange(0, D, 2).float() / D))
    ang = torch.arange(TM).float()[:, None] * inv; COS, SIN = torch.cat([ang, ang], -1).cos(), torch.cat([ang, ang], -1).sin()

    def rope(x, pos):  # x: B, heads, n, D; pos: B, n
        co, si = COS[pos][:, None], SIN[pos][:, None]
        y = x.float(); h = torch.cat([-y[..., D // 2:], y[..., :D // 2]], -1)
        return (y * co + h * si).to(torch.bfloat16)

    def forward(ids, pos, slots, end):
        """ids, pos: B x n. `slots`: the cache rows of the batch (a slice); `end`: how far the cache is read."""
        B, n = ids.shape; x = emb[ids]; rows = torch.arange(slots.start, slots.stop)
        # Every query head of a group reads the same keys: the group is laid out as extra query positions.
        if n == 1:
            own = [p + 1 for p in pos[:, 0].tolist()]
        else:
            mask = (torch.arange(end)[None, None] <= pos[:, :, None])[:, None].repeat(1, 1, G, 1)  # B, 1, G * n, end
        for i, w in enumerate(layers):
            h = norm(x, w["n1"])
            q = norm(lin(h, w["q"]).view(B, n, H, D), w["qn"]).transpose(1, 2)
            k = norm(lin(h, w["k"]).view(B, n, KV, D), w["kn"]).transpose(1, 2); v = lin(h, w["v"]).view(B, n, KV, D).transpose(1, 2)
            q, k = rope(q, pos), rope(k, pos)
            if n == 1:
                K[i][rows, :, pos[:, 0]] = k[:, :, 0]; V[i][rows, :, pos[:, 0]] = v[:, :, 0]
            else:
                K[i][slots, :, :n] = k; V[i][slots, :, :n] = v
            if n == 1:  # each slot reads only its own length: reading the longest for all costs more than the calls do
                q = q.reshape(B, KV, G, D)
                o = torch.cat([F.scaled_dot_product_attention(q[j:j + 1], K[i][j:j + 1, :, :m], V[i][j:j + 1, :, :m]) for j, m in enumerate(own)])
            else:
                o = F.scaled_dot_product_attention(q.reshape(B, KV, G * n, D), K[i][slots, :, :end], V[i][slots, :, :end], attn_mask=mask)
            x = x + lin(o.reshape(B, H, n, D).transpose(1, 2).reshape(B, n, H * D), w["o"])
            h = norm(x, w["n2"])
            x = x + lin(F.silu(lin(h, w["gate"])) * lin(h, w["up"]), w["down"])
        return lin(norm(x[:, -1], fin), head).float()

    def sample(logits):
        v, ix = (logits / 0.6).topk(20); p = v.softmax(-1)
        p = p * ((p.cumsum(-1) - p) < 0.95)
        return ix.gather(1, torch.multinomial(p, 1))[:, 0].tolist()

    def verify(text, ver, dom):
        body = json.dumps({"answer": text, "verification": ver, "domain": dom}).encode()
        return json.load(urllib.request.urlopen(urllib.request.Request(a.gateway + "/v1/verify", body, {"Content-Type": "application/json"}), timeout=120))

    close = tok("\n</think>\n\n", add_special_tokens=False)["input_ids"]
    slot, made, kept, finished, t0 = [None] * S, 0, 0, 0, time.time()

    def finish(s):
        nonlocal kept, finished
        cut = s["out"].index(THINK_END) if THINK_END in s["out"] else len(s["out"])
        text = tok.decode(s["out"][cut + 1:], skip_special_tokens=True).strip(); think = tok.decode(s["out"][:cut], skip_special_tokens=True).strip()
        (dom, prompt, ver), attempt = s["task"]
        r = verify(text, ver, dom) if text and s["ended"] else {"passed": False}
        if a.bench:
            print(f"{dom} passed={r['passed']} tokens={len(s['out'])}\n{text}\n---", flush=True); return
        if r["passed"]:
            e = {"reply_id": f"batch-{uuid.uuid4()}", "domain": dom, "kind": "verified", "question": prompt, "answer": text, "reasoning": think, "verifier": r}
            with open(a.out, "a") as f:
                f.write(json.dumps(T.to_example(e, synthetic=True), ensure_ascii=False) + "\n")
            kept += 1
        elif attempt < a.attempts:
            queue.append((s["task"][0], attempt + 1)); return
        finished += 1
        with open(done_path, "a") as f:
            f.write(f"{T.task_key(prompt)} {dom} {'kept' if r['passed'] else 'dropped'} {attempt} {len(s['out'])}\n")
        if finished % 10 == 0:
            el = time.time() - t0
            print(f"{finished} done, {kept} kept, {len(queue)} waiting, {made / el:.0f} tokens/s, {el / 60:.0f} min", flush=True)

    with torch.inference_mode():
        while queue or any(slot):
            limit = (a.bench and time.time() - t0 > a.bench) or (a.max_minutes and time.time() - t0 > a.max_minutes * 60)
            if limit:
                print(f"stopped: {made / (time.time() - t0):.0f} tokens/s; run the same command to go on"); return 3
            for i in range(S):
                if slot[i] is None and queue:
                    task = queue.pop(0); dom, prompt, _ = task[0]
                    msgs = [{"role": "system", "content": f"{system}\n\n{ins.get(dom, ins['default'])}"}, {"role": "user", "content": prompt + (T.SHOW_STEPS if dom == "math" else "")}]
                    ids = tok(tok.apply_chat_template(msgs, tokenize=False, add_generation_prompt=True), add_special_tokens=False)["input_ids"]
                    if len(ids) > 512:
                        continue
                    lg = forward(torch.tensor([ids]), torch.arange(len(ids))[None], slice(i, i + 1), len(ids))
                    slot[i] = {"task": task, "n": len(ids), "out": sample(lg), "force": [], "answer": None, "ended": False}; made += 1
            last = torch.tensor([[s["out"][-1]] if s else [0] for s in slot]); pos = torch.tensor([[s["n"] + len(s["out"]) - 1] if s else [0] for s in slot])
            nxt = sample(forward(last, pos, slice(0, S), int(pos.max()) + 1))
            for i, s in enumerate(slot):
                if not s:
                    continue
                if s["answer"] is None and len(s["out"]) == a.budget and not s["force"]:
                    s["force"] = list(close)
                x = s["force"].pop(0) if s["force"] else nxt[i]
                made += 1
                if x == IM_END:
                    s["ended"] = True
                else:
                    s["out"].append(x)
                if x == THINK_END and s["answer"] is None:
                    s["answer"] = len(s["out"])
                if s["ended"] or (s["answer"] is not None and len(s["out"]) - s["answer"] >= a.answer_max):
                    finish(s); slot[i] = None; release(i)
    print(f"finished: {kept} kept of {finished} -> {a.out}")
    return 0

if __name__ == "__main__":
    sys.exit(main())
