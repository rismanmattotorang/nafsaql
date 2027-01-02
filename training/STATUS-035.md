# G3 on a CPU: where the work stands (paused 2 January 2027)

Delete this file when the adapter is trained. Branch `claude/project-thread-un4iac`, built on PR 24's branch; no pull request yet.

- **Trainer:** `train_cpu.py` has run three steps (197 tokens/s, four-thread Xeon with AMX). Resuming, merging and the final export
  have not been run. It names `training/export_gguf.py` as the next step: **not written yet**. Plan: the converter and quantiser in the
  `llama-cpp-python` source package on PyPI, for q4_k_m and q8_0 (TR-006).
- **Answers:** `synth_batch.py` ran for a few minutes with 28 slots and was stopped. What it kept is in `data/tazkiya/synthetic.jsonl`. With 24
  slots a step took 0.35 s, about 69 tokens/s; the whole set is estimated at 5 hours. Smiley Core gave about 20 tokens/s with four at once.
- **Quick model on the pilot prompts (small samples):** 21 of 32 maths; 3 of 20 code, before the code questions showed their first test.
- **Wording:** TR-004, TR-005, the roadmap, the specification and decision 035 are changed here; the PDFs are not rebuilt. Still to change:
  `docs/release/closing_the_gates.md`, `docs/status/HUMAN-NEEDED.md` section 3 and A-003.
- **Not run:** the Rust build after the one-line text change in `api.rs`; new unit tests for `train_cpu.py` and `synth_batch.py`.

To go on: fetch the Hugging Face weights of both models, start a gateway with label collection off, then
`python3 training/synth_batch.py --pilot --slots 28`, `tazkiya.py build --pilot`, `train_cpu.py`, export, and `regression_500` on both models.
A cloud machine stops background work soon after a turn ends, so keep long runs in the foreground or push their output often.
With `HF_HUB_DISABLE_XET=1` the model downloads work through the allowed hosts.
