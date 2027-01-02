# Decision 035: Training the first adapter without a GPU (gate G3)

Date 2027-01-02. Status: **the owner chose to train without a GPU on 2 January 2027** ("for G3 execute without GPU as Nafs-Aql
is designed for CPU serving only"). The same answer accepts the pilot set of [decision 034](034-first-adapter-pilot-data.md).
The wording below is proposed in the pull request that adds this file. The promotion gate (TR-007) and `gates.rs` do not change.

## What had to change

TR-005, a "Must", said that training runs on a GPU host and never on the CPU machine, TR-004 named Unsloth, which refuses to
run without a GPU, and the roadmap's exit criterion for Phase 3 said "trained on a GPU".

| | Before | Now |
|---|---|---|
| TR-004 | Unsloth; QLoRA for Qwen3, BF16 LoRA for Qwen3.5 | the same LoRA settings; on a CPU, PyTorch with BF16 LoRA for both |
| TR-005 | a GPU host with 16 GB; never the CPU machine | a GPU host, or a CPU host with BF16 instructions and 16 GB of memory; never the machine that is serving at that time |
| Roadmap, Phase 3 exit | one adapter trained on a GPU | one adapter trained |

What TR-005 protected stays: training does not take the processor from a running installation. Rank, alpha, learning rate,
epochs, effective batch and target projections are unchanged. Keeping the base weights in BF16 instead of 4-bit is
closer to the original model than QLoRA is, not further from it.

## What it takes

Measured on a cloud machine with four virtual processors (Intel Xeon with AMX) and 16 GB of memory, not on the reference machine:

- **Training** (`training/train_cpu.py`): 197 tokens a second in a three-step test, so about 2 hours for about 1,600 examples and two
  epochs.
- **The reference machine is not suited to it.** It has AVX2 only, without the BF16 instructions this speed comes from. Training
  there was not timed.

## Two changes to the pilot data

- **The code questions now show their first test**, worded as in MBPP+. Without it a question does not say what the arguments
  are: the current quick model passed 3 of 20 of the old questions. Questions whose tests use a class the question never
  mentions are left out. 253 code questions remain.
- **System 2 is asked to show its steps on maths.** Its usual final answer is two sentences, which gives the quick model the result
  but little of the method. The instruction is not stored with the example.

`training/synth_batch.py` writes the answers in batches on the same kind of machine, with System 2's BF16 weights, and the gateway's own
verifier checks each one. `tazkiya.py synthesize` still does the same through the gateway.

## What stays true

The adapter counts only if it passes TR-007 on `regression_500`, and a person signs it off. The adapter must not be chosen by its
score there: settings are compared on training-split questions only.
