# Strata and LiteRT-LM: what a CPU engine for two models can learn from them

Read on 2027-01-01 from source. Strata `0ad1f3d` (v0.2.48, MIT), LiteRT-LM `fe60688` (v0.21.0, Apache-2.0), Nafs-Aql
`3f67afd` (0.4.0). Nothing in this document is a speed measurement of ours yet. Numbers quoted for the two projects are
the ones they publish, on their hardware.

## 1. What each project is

**Strata** runs large mixture-of-experts models on a PC with a graphics card. The card holds the dense part and the
most-used experts, and the CPU computes the rest at the same time. It is written for a card: the README's smallest
supported set-up is a 4 to 12 GiB card or an Apple Silicon Mac. Its CPU code is serious all the same: kernels for AVX,
AVX2, AVX-VNNI, AVX-512 VNNI and ARM, each with a stated arithmetic contract.

**LiteRT-LM** is Google's runtime for small models on phones, browsers and PCs. On a CPU the arithmetic is done by
XNNPACK (or the newer YNNPACK), outside this repository. What the repository adds is everything around it: sessions,
prefix cache, checkpoints, constrained decoding, speculation control, a decision API.

**Nafs-Aql** is neither. It runs two small models together, checks answers, and retrieves from an ontology-governed
graph, on a plain CPU. So Strata's expert cache and LiteRT's NPU paths do not apply, and their CPU and control ideas do.

## 2. Gaps found in Nafs-Aql

| # | Gap | Evidence | Effect |
|---|---|---|---|
| G1 | No ARM kernels | every vector path in `smiley-core` is under `cfg(target_arch = "x86_64")`; `simd_name()` still answers "neon" | Apple Silicon and ARM Linux run scalar code, and telemetry says otherwise |
| G2 | No AVX-512 or VNNI | `simd.rs` has AVX2 only | newer x86 chips use half their vector width or less |
| G3 | No constrained decoding in the default engine | the server answers 400 to `grammar`; the graph extractor's `response_format` is not enforced | JSON may be malformed; each failure costs a retry or a lost passage |
| G4 | Speculation is off | `--speculate` defaults to false; one shared-machine round gave x1.29 | copy-heavy work (code edits, quoted sources) is slower than it could be |
| G5 | No scored decisions | routing, rubric and support checks generate text and parse it | slower, and the probability is lost |
| G6 | Prefixes die with the process | `CacheStore` is memory only | after a restart or an update, every chat is read again |
| G7 | Fixed tuning | `THREADS=3` in `serve_smiley.sh` comes from one 4-core Mac | wrong for other machines |

## 3. Strata, mechanism by mechanism

| Mechanism | Source | Decision |
|---|---|---|
| Kernel registry: best instruction set within one arithmetic contract, so a faster tier gives the same bits | `engine/src/quant/dispatch.cpp`, `isa.cpp` | **Adopt** (G1, G2) |
| Self-check of every kernel against a reference at start, with exact test data | `engine/src/quant/selfcheck.cpp` | **Adopt**: a wrong kernel on hardware we do not own falls back instead of writing nonsense |
| Cap on the instruction set by environment variable | `isa.cpp`, `STRATA_FORCE_ISA` | **Adopt**, for tests and support |
| One weight row against several activations | `dot_x4_kernel`, `dot_mt_kernel` | **Have** (`tile_*`, `wide_*`) |
| Draft policy: window chosen from measured round cost and measured acceptance | `engine/src/spec/draft_policy.cpp` | **Have in part** (`choose_k`, `VerifyCost`); add the switch-off below |
| Conversation files on disk, used after a restart, with a size cap | `docs/DETAILS.md`, `--conversation-cache-dir` | **Adopt** (G6) |
| Calibration: measure settings on this PC, keep one only if it is more than 3 % faster, remember it per PC and model | `terminal/tools/calibrate.py` | **Adopt** (G7) |
| Checkpoint at the previous turn's boundary | `docs/MESSAGE_BOUNDARY_CACHE.md` | **Have**: our cache holds every position, so any shared beginning is reused |
| Pinned document prefix for many questions | `strata_prefix` in `docs/DETAILS.md` | **Have** through the prefix store; persistence (G6) extends it |
| Mask from llguidance after `</think>` | `terminal/serve/constrain.py` | **Adopt the rule** (G3): the reasoning is free, the answer is constrained |
| Worker placement on CPUs with fast and slow cores; container CPU quota | `engine/src/kernels/cpu/pool_affinity_*.hpp`, `pool.cpp` | **Adapt**: thread count from calibration, quota respected |
| Expert cache, PCIe split, KV streaming, MTP and DFlash drafters, tensor parallelism | `engine/src/core` | **Skip**: needs a graphics card, a mixture-of-experts model, or a drafter that does not exist for our models |

## 4. LiteRT-LM, mechanism by mechanism

| Mechanism | Source | Decision |
|---|---|---|
| Speculation gate: compares measured time per token with and without, switches off beyond a dead band, probes again later, damps flapping | `runtime/executor/mtp_gating_policy.{h,cc}` | **Adopt** (G4) for our model-free drafter |
| Decision API: yes/no, choice and score questions answered from the next-token probabilities of letters, over a shared, once-read input | `runtime/engine/decision_engine.h`, `runtime/core/llm_decision_engine.cc` | **Adopt** (G5). Ours can read all questions' endings in one batch, and serves any model whose cache is positional |
| Temperature calibrated per model | same file | **Adapt**: fit on our own question sets and report the calibration error |
| Checkpoint file: manifest, checksum per record, model identity, verified on first use | `runtime/components/checkpoint/` | **Adopt the format rules** (G6) |
| Constrained decoding with llguidance; budget for thinking as a wrapper | `runtime/components/constrained_decoding/` | **Adopt** llguidance (Rust, MIT) directly (G3). The budget exists already |
| Packed-weight cache file | `litert_compiled_model_executor_utils.cc` | **Skip**: GGUF is memory-mapped and read in place; a second copy of the weights costs disk and memory. Reconsider with a packed layout |
| Prefix cache of one sequence | `runtime/core/prefix_cache.h` | **Have**, and further: many sequences, shared across users |
| Core affinity for one phone family | `runtime/engine/cpu_affinity_utils.h` | **Skip** |
| Section-level model updates | `sync/` | **Skip**: no such source for our models |

## 5. Where Nafs-Aql stays behind after this work

- No graphics card or NPU path, so a machine that has one is used at a fraction of its speed.
- Fewer model families: llama, qwen2 and qwen3, against dozens in LiteRT-LM and the large mixtures in Strata.
- No vision or audio input.
- No trained drafter for our two models, so speculation helps only where text repeats.

## 6. How the comparison is made

LiteRT-LM runs here on `Qwen3-1.7B` in 4-bit blocks of 32, the closest match to our `Q4_K_M` file, in a Linux container
because it has no Intel Mac build. Our engine runs in the same container. Strata is not run: no supported model of it
fits this machine without a graphics card. The two quantisations differ, so accuracy is compared on answers, not tokens.
