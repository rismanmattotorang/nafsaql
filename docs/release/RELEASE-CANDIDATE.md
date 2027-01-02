# Release candidate status (no tag)

## Gates on 2027-01-01

Worked out by applying the rules in `gates.rs` to a read-only copy of the evaluation store on the reference machine, not
read from `GET /v1/gates`. This replaces the November table below.

| Gate | Status | What is stored | What closes it |
|---|---|---|---|
| G0 Phase-0 exit | pending | 647 quick-only and 155 careful-only scored items of 4,600 each | the rest of `core_set`, then `baseline_set` (below) |
| G1 acceptance and latency | **fail** | 8 of 9 on 2026-12-25; first token 4.8 s against 2 s on a loaded machine | `make acceptance` on a quiet machine |
| G2 calibrated gate | pending | calibration **met** (n 9,641, held-out ECE 0.007); routing **met** (73 % on 105); 133 of 700 pairs; 1 adopted of 45 wrong drafts, 200 needed | the remaining 1,273 `core_set` items |
| G3 adapter and rollback | pending | no adapter, no registry | [decision 034](../decisions/034-first-adapter-pilot-data.md), then a GPU run |
| G4 evaluation suite and load tests | pass | load tests from October, on the previous default engine | |
| G5 security and deployment | pass | 0 open high-severity findings in the review record | |
| G6 release | pending | regression baseline met; 133 of 6,200 pairs; no scholar's decision | G2's 3-point result, which the owner accepted on 2027-01-02 as the basis for release with the limitation documented (not stored yet, and the dashboard still asks for 6,200 pairs); and the [review packet](scholar_review_packet.md) |

The label ledger has gone round its 3,363 tasks about three times. A refit on the first pass alone (3,160 drafts) gives
a held-out ECE of 0.012, so the calibration result does not rest on repeats.

**`baseline_set`** is GSM8K training rows 3,200 to 6,399, which no other set uses. `core_set` has 1,373 items and cannot
reach 4,600; running items twice would raise the count without adding evidence. It is all maths, so it does not help
with ER-001's "at least five domains", which the dashboard does not check. After the `core_set` run:

```bash
python3 -I scripts/build_item_set.py --no-fetch
curl -s -X POST localhost:8080/v1/eval/runs -H 'Content-Type: application/json' \
  -d '{"benchmark":"baseline_set","systems":["fast_only","slow_only"],"max_items":3200,"offset":0,"shuffle":false,"seed":2026}'
```

## Release 0.1.0 (2026-11-11): a research preview, final for this machine

Tagged `v0.1.0` from `main`; notes in [`RELEASE-0.1.0.md`](RELEASE-0.1.0.md). It is **not** the G6 release of the
roadmap: four of its gates need what this machine cannot give (a GPU for the first adapter, thousands of paired items
for the non-inferiority test, 2,900 labelled drafts), and the roadmap's own rule is that a gate is reported as it is,
not argued away. What is final is everything a four-core CPU can settle: the code, its tests, the live sweep, the
measurements and the paper.

**What the last two phases added.** Phase 26 (decision [019](../decisions/019-routing-knowledge-memory-phase26.md)):
typing slips and follow-up questions in knowledge search, a check of every answer from documents against its
passages, a memory of earlier conversations that a person can read and delete, the Memorilla trainer on the reference
recipe with a guard against a module that ignores the question, and the technical report rewritten as the final
paper. Phase 27 (decision [020](../decisions/020-speed-phase27.md)): the engines read prompts with every core (+23 %),
and a faster knowledge prompt is available as an option.

**Validation on the release build** (SHARED MACHINE; load 6 to 150 from other work during the sweep):

| Check | Result |
|---|---|
| Rust tests (`cargo test --workspace --release`) | 507 pass; `cargo fmt --check` and `cargo clippy -D warnings` (all targets) clean |
| CI (Ubuntu 24.04 and macOS 15: format, lints, tests; dependency audit; API and schema validation) | green on the release commit |
| API contract | passed |
| Security probes | 26 of 26, no open high-severity finding |
| Rooms | 10 of 10 |
| End to end (every endpoint and page) | 69 of 69 |
| Knowledge | 55 passed, 1 skipped |
| Knowledge security | 33 of 33 |
| Memory of earlier conversations | 14 of 14 |
| Code-agent harness | 53 of 53 |
| Acceptance | 9 of 9 (first token after 152 ms; a verified reasoning answer in 198 s against a 240 s target) |

An earlier sweep the same day, under load 30 to 40, passed everything except two acceptance latency targets (first
token 2.6 s against 2.0 s; a reasoning answer in 420 s against 240 s).

**Gates** (`GET /v1/gates` after the sweep):

| Gate | Status | Why |
|---|---|---|
| G0 Phase-0 exit | pending | the full-scale baseline needs about 190 machine-hours |
| G1 acceptance and latency | **pass** | 9 of 9; first token 152 ms, a verified reasoning answer in 198 s |
| G2 calibrated gate | pending | routing accuracy passes (73 % on 105 items); the calibration has 1,294 of 2,900 labelled drafts; non-inferiority has 133 of 700 pairs |
| G3 adapter and rollback | pending | training needs a GPU |
| G4 evaluation suite and load tests | pass | |
| G5 security and deployment | pass | 0 open high-severity findings |
| G6 release | pending | the 1-point non-inferiority test (133 pairs) and the scholar's review of the one paragraph on the name |

**What the owner decides next:** whether to spend the idle hours the label stream still needs (the learned gate is
promoted at 2,900 checked answers; it has 1,294); whether to retrain the memory module with the corrected recipe;
whether to approve the downloads that the reworded-question gap needs (a reranker or a stronger embedder, a public
benchmark); whether the faster knowledge prompt should become the default after a larger test.

---

## Status on 2026-10-21 (the completion run)


Written 2026-10-21 during the completion run on branch `feat/complete-nafs-aql`. Gate statuses are copied from `GET /v1/gates`, which computes them from stored runs and records (`rust/crates/nafs-gateway/src/gates.rs`, unchanged). **No release tag exists and none is created:** G0, G2, G3, G4 and G6 are not all `pass`.

Hardware for every number below: Intel Core i3-8100 (4 cores, no SMT, AVX2 only), 32 GB DDR4-2400, macOS 15.4.1, no GPU, llama.cpp `797de63` CPU-only, both models GGUF Q4_K_M (`config/models.manifest.json`), 4 threads. Host label **SHARED MACHINE** throughout: the owner's other workloads were idle during this run (Ollama idle, no mistral.rs), but Chrome and the Claude app kept load1 between 2.3 and 7.3, above the 1.5 that "idle" requires.

## Gate table

| Gate | Before (2026-10-21 07:20) | After | Why it is not `pass` |
|---|---|---|---|
| G0 Phase-0 exit | pending | pending | P0-T04 needs 4,600 fast-only and 4,600 slow-only scored items; stored: see the latest counts in `GET /v1/gates`. Nightly slices on `core_set` (section 4). H7 passes. |
| G1 MVP and latency | **fail** | **pass** | Acceptance 9/9; TTFT 158 ms; slow path 53 s (`benchmarks/mvp_acceptance.json`). |
| G2 gate quality | pending | pending | ECE needs a promoted calibration on 2,900 labelled drafts; H1 needs 100 blind-gate items; ER-002 700 pairs; ER-004 200 wrong-draft trials. Run `553a4eff` (section 4) is producing all four; scaled results in `docs/status/PROGRESS.md`. |
| G3 adapter and rollback | pending | pending | TR-007 needs a GPU-trained adapter (owner deferred). OR-005: an honest drill is blocked by the promotion gate and by TR-007's rule; decision 001. |
| G4 load tests | **fail** | **fail** | NFR-007 ratio 3.4 to 3.9 on a quiet host at the production slots, 2.6 to 3.2 at 2 slots: not reachable on 4 cores. Fallback applied (single-session profile, 2-session limit); threshold change is the owner's decision (decision 002). |
| G5 security and deployment | pass | pass | Re-verified after every change: 26/26 security tests, 0 open high; deployment 11 pass, 0 fail, 1 skipped (Linux host); `cargo audit` clean on 267 crates; artifacts validate. |
| G6 release | pending | pending | ER-002 at 1 point needs 6,200 pairs (not reachable here; the criterion's fallback is to release on the 3-point result with a documented limitation). ER-008 passes (baseline 69.4% on 500 items). SR-005 needs a scholar's sign-off. |

## Headline CPU numbers

| Measure | Before (stored, owner's load 9 to 15) | After (this run, quiet shared host) |
|---|---|---|
| Fast-path TTFT (acceptance A1) | 553 ms | 158 ms |
| Fast path p50 / p95, 1 session, short chat | 1.1 to 2.0 s / 2.3 to 4.7 s | 0.62 to 0.89 s / 1.2 to 1.4 s |
| Fast path p95, 4 sessions | 5.7 to 10.1 s | 4.4 to 5.6 s (ratio 3.4 to 3.9) |
| Slow path, GSM8K item with 1,024-token budget (A3) | 354 s (820 reasoning tokens, before the adaptive exit) | 53 s (274 reasoning tokens) |
| System 1 decode in service (`/v1/perf/stages`, 24 h window) | 2.6 to 4.3 tok/s | 12.1 tok/s |
| System 2 decode in service | about 3 tok/s | 6.9 tok/s |
| Idle llama-bench decode (unchanged reference) | S1 22.9, S2 10.3 tok/s | not re-measured (host never idle) |
| RAM | S1 1.35 GB RSS, S2 3.7 GB RSS | same |

## What changed in this run

- No change to gate logic, thresholds, stored records or fixtures.
- New seeded item sets for every scale run (`scripts/build_item_set.py`): `calib_set` (3,363 items, GSM8K train and MBPP train, calibration only) and `core_set` (1,373 items, test split, disjoint from `regression_500`).
- Evidence added: acceptance 9/9; three quiet-host protocol runs; the slot study (`benchmarks/slots_ab_system1.json`); refreshed security and deployment records.
- Documents: `docs/status/` (gap analysis, progress, human-needed), decisions 001 and 002, A-066, runbook capacity note, the scholar packet's sections 5 to 8.

## Scaled G2 evidence at the time of writing (run `553a4eff`, 41 of 400 results, SHARED MACHINE)

Run `553a4eff` (core_set, offset 0), status running, 42/400 results, load1 6.4 at 09:04.

| System | n scored | Accuracy (95% CI) | Escalated | Mean wall | p50 wall |
|---|---|---|---|---|---|
| `fast_only` | 11 | 73% (39 to 94) | 0% | 11 s | 10 s |
| `nafs_aql` | 9 | 100% (66 to 100) | 22% | 35 s | 10 s |
| `nafs_blind` | 10 | 80% (44 to 97) | 30% | 137 s | 22 s |
| `slow_only` | 10 | 100% (69 to 100) | 100% | 104 s | 91 s |

- **H1 routing (blind gate vs oracle):** 78% on n = 9 (needs 100; target >= 70%); confusion {'escalate_needed': 1, 'escalate_wasted': 1, 'keep_correct': 6, 'keep_missed': 1}; escalation 30%.
- **ER-004 coupling (blind):** 0/2 wrong drafts adopted, Clopper-Pearson upper bound 84% (needs 200 trials and <= 5%).
- **ER-002 non-inferiority (nafs_aql vs slow_only):** n = 9 pairs, delta 0.0, CI None, McNemar p 1.0 (needs 700 pairs, lower bound > -3 points).
- **Raw e1_hat calibration on labelled drafts:** n = 19, ECE 0.164, Brier 0.192, draft error rate 26%.

The run continues in the gateway; `docs/status/PROGRESS.md` holds the latest snapshot and `GET /v1/gates` the pooled counts.

## Profile decision (G0 / MR-005) and System 2 latency (objective 1)

- **Profile A stays** (Qwen3-1.7B as System 1, Qwen3-4B-Thinking-2507 as System 2): H7 passes (Qwen3.5 decodes at 79 to 80% of dense Qwen3), and the Profile C comparison (`benchmarks/profile_c_decision.json`) found Qwen3.5-2B more accurate (+17 points, 95% CI +7 to +30, n = 30) but 3.7x slower, above the 1.3x the adoption rule allows. The quiet-host numbers above are for Profile A.
- **System 2 latency is measurably better, with the paired A/B stored:** the adaptive reasoning exit (run `e7607cbb`, 12 GSM8K items, paired `slow_only` vs `slow_noexit`): mean wall 220 s to 123 s (-44%), reasoning tokens 723 to 348 (-52%), 11/11 correct in both arms. Today's A3 (53 s, 274 tokens) is that gain on a quiet host. **Measured negatives, stored:** EAGLE-3 heads 1.04x and 0.99x (`benchmarks/eagle3_ab_system{1,2}.json`), Q4_0 and IQ4_NL repacks 0.90 to 0.96x (`logs/quant_ab.log`), a 0.6B draft model and n-gram speculation, flash attention, q8_0 KV cache, 3 threads, vLLM on CPU. Decode is at about 70% of the bandwidth ceiling at batch 1; the remaining levers are fewer tokens and fewer calls. **Measured in this run:** System 2 on a hard code item (`mbpp_plus-620`, run `553a4eff`) hit the 900 s request cap in `slow_only` and spent 916 s, 2,046 reasoning tokens and 7 model calls in `nafs_blind`, still wrong: code deliberation (no adaptive exit, up to three verified rounds) is where System 2 time goes now. The next experiment, not run here because the host was busy with the G2 run, is the adaptive exit on code (the test verifier as the stop signal): add `"code"` to `deliberation.adaptive_exit.domains`, restart with `inflight` 0, and run `core_set` offset 0 with `slow_only, slow_noexit` on 40 code items (`POST /v1/eval/runs`), paired.

## System 2 on code after P7-T11 (PR #4)

Paired on 10 MBPP+ items (run `8a0266ee`, SHARED MACHINE): deliberate-only 428 s and 1351 reasoning tokens per item against 164 s and 428 tokens with the exact-verifier exit, 109 s with shrinking retries as well; identical verdicts on every item. Hard items no longer exceed the 900 s cap: the adaptive path is deadline-aware. The production switch follows decision 003.

## Limitations, stated plainly

1. **Concurrency.** Four concurrent sessions cost 3.4 to 3.9x the single-session p95 on four cores; the CPU profile is a one-to-two-user profile. NFR-007 fails and will keep failing on this hardware.
2. **Scale.** Every G2 and G0 criterion is reported at a fraction of its required n. The direction of the evidence (the gated system matches deliberate-only accuracy at a fraction of its cost; no wrong draft adopted) is consistent across runs, but the gates stay `pending` until the nightly slices reach the required counts.
3. **Calibration.** The gate runs on the fixed rule; no calibration is promoted. Calibration samples come only from blind gated runs (`nafs_blind`), not from `fast_only`, and confident code drafts skip the samples, so the calibration set over-represents uncertain drafts (section 4).
4. **Open-ended answers** have no exact verifier; the judge on System 2 accepts 4.5% of wrong answers (upper bound 23%). Such answers are shown as *unverified* or *consensus*, never *verified*.
5. **Training.** No adapter has been trained; the ledger holds 4 verified System 2 traces against about 5,000 needed.
6. **Linux sandbox** does not isolate the filesystem or fork (macOS does); documented in the README.

## 4. Commands that produce the missing evidence

Per-item times measured in this run are in `docs/status/PROGRESS.md` (updated as run `553a4eff` progresses); estimates there replace the stored-run estimates in `docs/status/gap-analysis.md`.

```bash
# P0-T04, ER-002, ER-004, H1: nightly resumable slices of the core set (offset advances by 100)
curl -s -X POST localhost:8080/v1/eval/runs -H 'Content-Type: application/json' \
  -d '{"benchmark":"core_set","systems":["fast_only","slow_only","nafs_blind","nafs_aql"],"max_items":100,"offset":100,"shuffle":false,"seed":2026}'
# ECE: calibration labels (blind gate on the calibration split), then recalibrate from the stored runs
curl -s -X POST localhost:8080/v1/eval/runs -H 'Content-Type: application/json' \
  -d '{"benchmark":"calib_set","systems":["nafs_blind"],"max_items":200,"offset":0,"shuffle":false,"seed":2026}'
curl -s -X POST localhost:8080/v1/gate/recalibrate -H 'Content-Type: application/json' -d '{"run_ids":["<calib run ids>"]}'
# resume after a gateway restart
curl -s -X POST localhost:8080/v1/eval/runs/<run_id>/resume
```

## Sign-off

- Scholar review (SR-005): pending, no reviewer assigned; packet in `docs/release/scholar_review_packet.md` (refreshed 2027-01-01).
- Items for the owner: `docs/status/HUMAN-NEEDED.md`.
