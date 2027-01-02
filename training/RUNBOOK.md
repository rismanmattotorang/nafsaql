# Tazkiya runbook (Phase 3)

Distillation turns verified System 2 answers into training data for System 1. Training runs on a GPU host or on a CPU host with BF16 instructions, never on a machine that is serving at that time (TR-005, [decision 035](../docs/decisions/035-training-without-a-gpu.md)). The first adapter is trained on a CPU.

## 1. Build the data on the CPU host

```bash
python3 training/tazkiya.py build --out data/tazkiya/ --replay data/tazkiya/replay.jsonl
```

The manifest (`data/tazkiya/manifest.json`) lists counts, domain shares, exclusions, file hashes and any problems. `ready` is true only when all of these hold:

- at least 5,000 verified examples (`--min-examples`);
- no domain above 30%;
- 5% abstention examples;
- 20% replay examples.

Replay data is general instruction data that you supply as JSONL with `instruction` and `output` fields. Check its licence before training.

To add synthetic examples (TR-003), run System 2 on GSM8K and MBPP *training* splits and keep only the answers an exact verifier passes:

```bash
python3 training/tazkiya.py synthesize --n 200
```

Code tasks that an evaluation or calibration set also holds are skipped.

**These rules cannot be met from synthetic data alone.** Synthetic examples are limited to the number of live ones, and maths and code cannot both stay within 30%. [Decision 034](../docs/decisions/034-first-adapter-pilot-data.md) is a pilot set for the first adapter only, accepted by the owner on 2 January 2027:

```bash
python3 training/tazkiya.py synthesize --pilot            # 1,327 prompts no other set holds; about 66 hours on the reference machine
python3 training/tazkiya.py fetch-replay --n 2000
python3 training/tazkiya.py build --pilot --out data/tazkiya/
```

Each kept example is written as it is made, and the same command goes on after an interruption.

On a processor with AMX or AVX512-BF16, `python3 training/synth_batch.py --pilot` writes the same answers in batches, which is faster. It needs the Hugging Face weights (`scripts/fetch_models.sh vllm`) and a running gateway for the verifier.

 The manifest's `waived` list names every rule the pilot set aside.

## 2. Train

On a CPU host with AMX or AVX512-BF16 and 16 GB of memory:

```bash
pip install torch transformers safetensors
python3 training/train_cpu.py --data data/tazkiya/train.jsonl --val data/tazkiya/val.jsonl --out runs/tazkiya-1 --bench   # estimate the time
python3 training/train_cpu.py --data data/tazkiya/train.jsonl --val data/tazkiya/val.jsonl --out runs/tazkiya-1
```

It saves a checkpoint every 10 steps; the same command goes on from there.

On a GPU host:

```bash
pip install "unsloth==2026.10.*" "transformers>=5" trl datasets
python3 training/train_unsloth.py --data data/tazkiya/train.jsonl --base Qwen/Qwen3-1.7B --epochs 2
```

The configuration is fixed by TR-004:

- LoRA r 16, alpha 16, dropout 0, on all attention and MLP projections;
- learning rate 2e-4 and effective batch 16;
- on a GPU, QLoRA for Qwen3 and BF16 LoRA for Qwen3.5; on a CPU, BF16 LoRA for both.

The run directory contains:

- the adapter;
- `gguf-q4_k_m/` and `gguf-q8_0/`;
- `manifest.json` with every hash and library version (TR-006).

## 3. Gate the candidate on the CPU host

1. Copy the q4_k_m GGUF to `models/`.
2. Build the fixed regression suite (once): `python3 training/tazkiya.py regression-suite`.
3. Run `regression_500` with the `fast_only` system twice, once on the current System 1 and once on the candidate, both on the same engine. Start the candidate on the default engine with `scripts/serve_smiley.sh stop && S1_MODEL=models/candidate.gguf scripts/serve_smiley.sh start`.
4. Promote:

```bash
python3 training/tazkiya.py promote --baseline-run <RUN> --candidate-run <RUN> \
    --gguf models/candidate.gguf --adapter-hash <from manifest> --sign-off "Your Name"
```

TR-007 promotes only when all of the following hold:

- the lower 95% bound of the paired gain is above 0, with a point estimate of at least 2 points;
- no domain's lower bound is below −1 point;
- the coupling test does not fail on the candidate;
- a person has signed off.

On success, `config/models.registry.json` changes; this is a configuration change, not a code change. Restart the model to load it:

```bash
scripts/serve_smiley.sh stop-one system1 && scripts/serve_smiley.sh start
```

Every engine's start script reads the registry. For Smiley Core and Peregrine, `scripts/active_model.sh system1` prints the file the next start loads: `S1_MODEL` if it is set, else the file chosen in Settings, else the promoted one, else the default. A promotion sets an earlier choice in Settings aside, and a choice made later takes over again. The installed desktop app keeps its own models folder and does not read this registry: choose the file there in Settings.

## 4. Roll back in one command (OR-005)

```bash
python3 training/tazkiya.py rollback && scripts/serve_smiley.sh stop-one system1 && scripts/serve_smiley.sh start
```

This also restores the choice in Settings that the promotion set aside. Do not set `S1_MODEL` when you restart: it comes before the registry. The previous artefact is never deleted, and the Models page refuses to remove a file the registry names. `python3 training/tazkiya.py status` prints the registry.
