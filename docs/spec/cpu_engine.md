# Nafs-Aql CPU engine: technical specification and roadmap

Phase 49, the release after 0.5.0. It follows the knowledge-pack specification in [SPECS.md](../../SPECS.md). Research:
[assessment of Strata and LiteRT-LM](../research/strata_litert_lm_assessment.md). Where each requirement stands:
[section 7](#7-status).

## 1. Requirements

**Kernels**

- **FR-E01** aarch64 runs NEON kernels for Q4_K, Q6_K, Q5_0, Q8_0, activation quantising, the F16 cache, attention and the
  exponential; FEAT_DotProd is used when the CPU has it.
- **FR-E02** x86 CPUs with AVX-512 (F, BW, VL, VNNI) run 512-bit Q4_K and Q6_K kernels where several rows read packed
  activations (prompts), and VNNI for Q8_0. A single row, which is how tokens are written, keeps the AVX2 kernels: the
  wider ones were measured three times as slow there.
- **FR-E03** The tier is chosen once at start. `NAFS_ISA=scalar|avx2|avx512|neon|neon-dotprod` can lower it, never raise it.
- **FR-E04** At start each kernel of the tier is checked against the scalar code on fixed data. A mismatch lowers the tier
  and is reported in the log, `/health` and the Speed page.
- **FR-E05** The reported tier is the one that runs.

**Constrained decoding**

- **FR-E10** `response_format` `json_object` and `json_schema`, and `guided_choice` and `guided_regex`, are enforced token
  by token. A schema that cannot be compiled is refused with 400 and the reason.
- **FR-E11** With reasoning on, the constraint begins after `</think>`.
- **FR-E12** A constrained request may share a step with unconstrained ones, and their tokens do not change.
- **FR-E13** When the grammar allows only one continuation, those tokens are fed without sampling.
- **FR-E14** A reply cut off by its token limit is reported as `length`; it is never passed off as complete JSON.

**Speculation**

- **FR-E20** A gate compares measured seconds per token with and without drafts, and stops drafting beyond a 5 % dead band.
- **FR-E21** While stopped it probes for 4 steps every 64, backing off to 128, or 512 when it has just flapped.
- **FR-E22** The tokens are those of plain decoding for the same seed, drafts on or off.
- **FR-E23** On by default only if the interleaved comparison shows a gain on copy-heavy text and no loss beyond 2 % elsewhere.

**Decisions**

- **FR-E30** `POST /v1/decide` on the engine and the gateway: one input, 1 to 64 questions, each yes/no, choice (2 to 26) or
  score (2 to 26 levels). The reply has a probability for each option.
- **FR-E31** The input is read once. Each question's ending is read after it on the same cache, which is then cut back to
  the input. (Planned as rows of shared steps; that needs a copy of the cache for each question, which for a long input is
  more memory to write than the endings are work to read.)
- **FR-E32** No text is generated. Each label must be one token of the model's vocabulary, checked at load.
- **FR-E33** The input is delimited as data. This lowers the risk of injected instructions and does not remove it.
- **FR-E34** One temperature per model is fitted on held-out questions; the calibration error before and after is reported.
- **FR-E35** Routing, passage reranking and support checks use decisions only where they beat today's method on its own set.

**Conversations on disk**

- **FR-E40** A named conversation's cache that memory has no room for, and every one at a clean stop, is written to `data/runtime/kv/` up to a limit
  (default 2 GB, oldest removed first). A prompt that continues one reads it back.
- **FR-E41** A file has a version, the model's identity (size, header hash, sampled tensor hash), cache precision, the
  tokens, and a checksum for each layer. Anything that does not match is ignored and deleted, never used.
- **FR-E42** Written to a temporary name and renamed. Mode 0600. Deleting a chat, or "clear saved conversations", removes
  its files. Rooms, private chats, the Lab, requests marked `store: false` and requests that name no conversation are never
  written: nobody could find them to delete them.
- **FR-E43** Reading back must be faster than reading the prompt again; below 256 tokens nothing is written.

**Calibration**

- **FR-E50** `calibrate` times this computer with the installed models: decode threads, prompt threads, speculation. A
  setting replaces the default only if it is more than 3 % faster in interleaved rounds.
- **FR-E51** The result is stored per CPU, model file and engine version, and is void when any of them changes.
- **FR-E52** It runs only when asked, shows progress, can be stopped, and refuses while answers are being written.
- **FR-E53** A container's CPU quota limits the threads considered.

**Retrieval**

- **FR-E60** Graph extraction uses the constrained ontology schema on the default engine.
- **FR-E61** An optional reranking step orders the first 8 to 16 passages by a yes/no decision, within a time budget.

**Interfaces**

- **FR-E70** A Speed section in Web and Desktop: detected CPU and tier, calibration with before and after, speculation and
  whether the gate has it on, saved conversations with size and a clear button.
- **FR-E71** A decision tool in both: text, questions, and probabilities as bars.

**Quality**

- **NFR-E01** On the reference Mac no workload becomes more than 2 % slower.
- **NFR-E02** Sampling with a constraint adds less than 5 % to a decode step.
- **NFR-E03** Retrieval time and memory are recorded at 1, 10 and 100 thousand passages.

## 2. Arithmetic contract

The scalar code is the specification. Integer sums are exact in every tier. NEON and the scalar code also share the float
expression of each 256-weight block, so a row gives the same bits. The AVX2 path folds in eight float lanes and differs from
scalar in rounding, as it does today; AVX-512 keeps the AVX2 folding, so those two agree with each other.

## 3. Algorithms

Speculation gate, per step:

```
observe(speculated, tokens, seconds)            skip the first step of a turn
cost_spec = ema(seconds per round) / ema(tokens per round);  cost_plain = ema(seconds per plain step)
drafting: stop if both have 16 samples and cost_spec > cost_plain * 1.05
stopped:  after `interval` steps probe 4; resume if the probe's own cost < cost_plain * 0.95
          otherwise interval = min(2 * interval, 128); after a quick relapse min(2 * previous, 512)
```

Our drafter already declines a step with no match. Those steps are the plain samples, so no forced warm-up is needed.

Decision:

```
shared = chat prompt up to the end of the input;  read once, kept in the prefix store
for each question: ending = question + labelled options + "reply with one letter" + assistant opening (no reasoning)
                                                                + "The best option is ("
    read the ending; take the logits after it; cut the cache back to shared;  p = softmax(logit[labels] / T)
```

## 4. API additions

| Method and path | Purpose |
|---|---|
| `POST /v1/decide` | decisions (engine and gateway) |
| `GET /v1/system/speed` | CPU, tier, self-check, threads, speculation gate, saved conversations |
| `POST /v1/system/speed` | guessing ahead on or off |
| `POST /v1/system/speed/calibrate`, `/stop`; `GET` the same path | run, stop, and read a calibration |
| `DELETE /v1/cache/disk` | clear saved conversations |
| `POST /v1/chat/completions` on the engine | `response_format`, `guided_choice`, `guided_regex` |

## 5. Test plan

| Level | What |
|---|---|
| Unit | every kernel against scalar on random and extreme data; gate traces; label tokens; checkpoint corruption, truncation, wrong model |
| Engine | same tokens with and without drafts, with a constrained neighbour, and after a restart |
| CI | `macos-15` (Apple Silicon) and `ubuntu-24.04-arm` run the kernels for real; x86 runners report the tier they had |
| Measured | interleaved before and after, load recorded; LiteRT-LM and our engine in one container; decision accuracy and calibration; valid JSON and graph F1 with and without constraint |
| Interface | the scripted tour of both apps with the new steps |
| Security | oversized and hostile schemas, prompt injection in decision input, file permissions, deletion |

## 6. Roadmap

| Step | Content | Exit check |
|---|---|---|
| E1 | Assessment, this document | each adopted idea has a source file and a requirement |
| E2 | Baseline, and LiteRT-LM on this machine | numbers stored with the load at the time |
| E3 | NEON, AVX-512, dispatch, self-check | tests pass on ARM and x86 CI |
| E4 | Constrained decoding, used by graph extraction | every reply parses; graph F1 compared |
| E5 | Speculation gate | FR-E22 holds; FR-E23 decides the default |
| E6 | Decisions; routing, reranking and support studies | accuracy and calibration stored |
| E7 | Conversations on disk | same tokens after a restart |
| E8 | Calibration | kept settings proven by interleaved rounds |
| E9 | Web and Desktop | tour passes on both |
| E10 | Merge 0.5.0, sweep, review, refactor, scale test | all suites pass |
| E11 | Paper, README, site, installers, release | CI green; installers installed and opened |

## 7. Status

Built, with tests that run without a downloaded model (a small random one, `smiley-core/src/tiny.rs`):
`smiley-core/tests/phase49.rs` for the engine, the server's unit tests, and `scripts/engine_live_check.py` for the two
engines and the gateway as real processes.

| Requirement | State |
|---|---|
| FR-E01 to E05 kernels | built |
| FR-E10 to E14 replies held to a form | built: `nafs-smiley-server/src/constrain.rs`. Spaces between values are fixed, so a reply cannot pad |
| FR-E20 to E22 gate | built: `smiley-core/src/gate.rs`, `serve.rs` |
| FR-E23 default of speculation | on since the comparison of both models on a cloud machine: quick model 1.78 on code edits, 1.26 extraction, 1.15 answers from passages, 1.05 new text; careful model 1.04, 1.19, 1.15, 1.01; every reply the same (`benchmarks/engine_phase49`) |
| FR-E30 to E33 decisions | built: `nafs-smiley-server/src/decide.rs`, gateway route, both apps |
| FR-E34 fitted temperature | fitted on both models and shipped (`config/decide_calibration.json`), 128 questions in five held-out parts. Quick model: temperature 4.34, 92.2 % right, calibration error 0.071 before and 0.050 after. Careful model: 0.98, 98.4 % right, 0.014 before and after (`benchmarks/decide`) |
| FR-E35 routing, reranking, support | studied on the quick model; none is used. Support: AUC 0.881 against 0.902 today for made-up answers. Routing: 0.639 against 0.517 before the draft and 0.824 against 0.809 after it, neither certain with 204 drafts (the mathematics part alone, 0.620 against 0.450, is; it was one look among several). Reranking: see FR-E61 |
| FR-E40 to E42 conversations on disk | built: `smiley-core/src/store.rs`, `prefix.rs`; a chat's deletion is retried for a day if the engine is down |
| FR-E43 faster than reading again | holds: 0.14, 0.05 and 0.02 of the time at 285, 835 and 2,435 tokens (cloud machine) |
| FR-E50 to E53 calibration | built: `calibrate.rs`, `nafs-gateway/src/speed.rs` |
| FR-E60 graph extraction | the schema is enforced on the default engine and stays on. On 24 documents the mean F1 is 0.550 with and without it: entities 0.687 against 0.713, relations 0.413 against 0.386, with 31 % more tokens (`benchmarks/ontology_phase49`) |
| FR-E61 optional reranking | built, off by default. On 131 stored searches whose right passage was found, it puts that passage first in 89.3 % against 78.6 % (95 % interval of the difference 2.3 to 19.1 points) and raises MRR from 0.872 to 0.942. It takes a median of 7.4 s a question, above its budget of 3 s, so it stays off; `[knowledge] rerank_n` turns it on |
| FR-E70, E71 Speed and Decide | built in Web and Desktop; both tours have the steps |
| NFR-E01 to E03 | open on the reference machine. On a cloud machine with AVX-512: reading takes about 20 % less time than the engine of 0.4.0, writing the same (1.00 alone and with four users), and a constraint adds nothing measurable |

On Windows an engine is ended rather than asked to stop when the desktop app quits, so its conversations are saved only
when memory has no room for them.
