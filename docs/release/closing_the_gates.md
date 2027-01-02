# Closing the remaining release gates

Written 1 January 2027. Statuses come from applying the rules in `rust/crates/nafs-gateway/src/gates.rs` to a copy of the
evaluation store on the reference machine, not from the live `GET /v1/gates`; confirm them there. No gate criterion is
changed here. Commands run from the repository root on the reference machine, with the stack up (`make up`).

| Gate | Status | Met | Missing | Machine time |
|---|---|---|---|---|
| G0 baseline | pending | profile decision | 4,600 scored items for each model; stored: 647 quick, 155 careful | about 134 h after G2's run |
| G1 acceptance | **failing** | 8 of 9 tests | first token within 2 s; the last run took 4.8 s on a loaded machine | one short run on a quiet machine |
| G2 calibrated gate | pending | calibration, routing accuracy | 700 pairs (133 stored), 200 wrong drafts (45 stored) | 53 h minimum, 113 h recommended |
| G3 adapter and rollback | pending | scripts and tests | an adapter that passes promotion, then a rollback | about 66 h of data for a pilot, about 7 h of regression runs, and a GPU |
| G4 load tests | pass | all | nothing; measured in October, before Smiley Core was the default engine | none |
| G5 security and deployment | pass | all | nothing | none |
| G6 release | pending | regression baseline (69.4 %) | 6,200 pairs or the fallback, and a scholar's sign-off | none with the fallback |

**Suggested order:** send the scholar's packet, rerun acceptance, run G2, run G0, then generate G3's data once its rule is
decided. They share one machine, so the long runs go one after another.

## G1: acceptance on a quiet machine

Needs all nine tests, with a first token within 2,000 ms and a careful answer within 240 s. The 25 December run took
4,816 ms and 231 s; quieter runs reached a first token in 152 and 158 ms.

```bash
uptime            # the load should be low
make acceptance   # restarts the careful model once
```

If the first token is still late on a quiet machine, it is a defect to fix, not a load problem.

## G2: one long evaluation run

| Criterion | Required | Stored |
|---|---|---|
| Calibration error | at most 0.05 on 2,900 or more drafts | **met:** 0.007 on 9,641 |
| Routing accuracy | at least 70 % on 100 or more items | **met:** 73 % on 105 |
| Non-inferiority | 700 pairs, lower bound above −3 points | 133 pairs; 2 differ, both in the gated system's favour |
| Wrong drafts adopted | 200 wrong drafts, upper bound at most 5 % | 1 adopted of 45 |

The label stream has gone round its 3,363 tasks about three times. A refit on the first pass alone (3,160 drafts) gives an
error of 0.012, so the calibration does not rest on repeats.

**Run all 1,273 remaining `core_set` items**, not only enough for 700 pairs. At 200 wrong drafts only 3 adoptions are
allowed. If the true rate is 1 in 45, the chance of passing is about 33 % at 200 and about 89 % at 478, where the full set
should land. Fix the size before starting, so that the run is not stopped at a lucky moment.

1. In `config/nafs-aql.toml`, set `enabled = false` under `[labels]`. The label stream competes for the processor.
2. Decide on the early exit for code, which decision 003 allows because both its conditions are met: `domains = ["math",
   "factual", "code", "structured"]` under `[deliberation.adaptive_exit]`, and `retry_budget_decay = 0.5`.
3. `scripts/gateway.sh restart`
4. Run the first 100 items. `nafs_blind` is included because the stored routing result predates the calibrated rule.

   ```bash
   curl -s -X POST localhost:8080/v1/eval/runs -H 'Content-Type: application/json' \
     -d '{"benchmark":"core_set","systems":["fast_only","slow_only","nafs_blind","nafs_aql"],"max_items":100,"offset":100,"shuffle":false,"seed":2026}'
   ```

5. When it finishes, run the other 1,173.

   ```bash
   curl -s -X POST localhost:8080/v1/eval/runs -H 'Content-Type: application/json' \
     -d '{"benchmark":"core_set","systems":["fast_only","slow_only","nafs_aql"],"max_items":1173,"offset":200,"shuffle":false,"seed":2026}'
   ```

To pause, post to `/v1/eval/runs/<run_id>/cancel`, and to continue, to `/v1/eval/runs/<run_id>/resume`. Finished items are
kept.

**Time:** about 320 s an item for three systems: 53 h for 600 items (733 pairs), 113 h for all 1,273 (1,406 pairs). Routing
adds about 2 h. The early exit for code could save about 20 h, projected from a 10-item study.

## G0: extend the baseline

G2's full run raises the stored items to about 1,920 quick and 1,428 careful. `core_set` is then used up, and repeating
items adds no evidence. PR 24 adds `baseline_set`, 3,200 unused GSM8K training rows:

```bash
python3 -I scripts/build_item_set.py --no-fetch
curl -s -X POST localhost:8080/v1/eval/runs -H 'Content-Type: application/json' \
  -d '{"benchmark":"baseline_set","systems":["fast_only","slow_only"],"max_items":3200,"offset":0,"shuffle":false,"seed":2026}'
```

**Time:** about 134 h, at 152 s an item for both models. The set is all maths, so it does not help with ER-001's "at least
five domains", which the dashboard does not check.

## G3: first adapter and rollback

Needs a promotion and a rollback recorded in `config/models.registry.json`, which does not exist yet.

**The blocker:** the default data rules limit generated examples to the number of live ones (12) and any domain to 30 %, and
generation covers only maths and code. Of 5,374 invented verified examples, `build` kept 2. Decision 034 in PR 24 proposes
a pilot for the first adapter only: about 1,220 examples from 1,327 prompts that no evaluation set holds. It changes the
data rules, not the gate. **Do not start until the owner accepts it.** Then:

```bash
python3 training/tazkiya.py synthesize --pilot
python3 training/tazkiya.py fetch-replay --n 2000
python3 training/tazkiya.py build --pilot --out data/tazkiya/
```

On a rented CUDA GPU with at least 16 GB:

```bash
pip install "unsloth==2026.10.*" "transformers>=5" trl datasets
python3 training/train_unsloth.py --data data/tazkiya/train.jsonl --base Qwen/Qwen3-1.7B --epochs 2
```

Copy the `q4_k_m` file to `models/candidate.gguf`. Run the regression suite on the current model, let it finish, then
switch and run it again on the candidate:

```bash
curl -s -X POST localhost:8080/v1/eval/runs -H 'Content-Type: application/json' \
  -d '{"benchmark":"regression_500","systems":["fast_only"],"max_items":500,"shuffle":false}'
scripts/serve_smiley.sh stop && S1_MODEL=models/candidate.gguf scripts/serve_smiley.sh start
```

The owner signs the promotion by name. The rollback records the drill:

```bash
python3 training/tazkiya.py promote --baseline-run <id> --candidate-run <id> \
  --gguf models/candidate.gguf --adapter-hash <from manifest> --sign-off "<owner's name>"
python3 training/tazkiya.py rollback
```

**Risks**

- Promotion needs a gain of at least 2 points with a lower bound above 0. An adapter can miss that; the roadmap's answer is
  one more cycle with more data.
- Only `scripts/serve_llama.sh` reads the registry. The default engine, Smiley Core, does not, so a promotion or a rollback
  will not change the model it serves until that is fixed.
- No GPU run has been recorded, so its time and cost are unknown.

## G6: release

- **Pairs.** The criterion is 1 point on 6,200 pairs. The roadmap's fallback is to release on G2's 3-point result with the
  limitation documented. It is recommended, and it is the owner's choice: 6,200 pairs would take roughly 270 h more after
  G2, and the unused local items run out just short of it. Record the choice in `docs/decisions/`. The dashboard has no rule
  for the fallback, so G6 will still read pending.
- **Scholar.** Send `docs/release/scholar_review_packet.md` (refreshed in PR 24) to a scholar of the tradition. Store the
  reviewer's own decision as `docs/release/scholar_review.json`; nobody signs for them:

  ```json
  {"reviewer": "Name, affiliation", "date": "YYYY-MM-DD", "decision": "approved", "scope": "...", "notes": "..."}
  ```

  `changes_requested` makes the gate read as failing until the text is revised and approved.

## Where the times come from

Item times come from run `553a4eff` (100 `core_set` items, 21 to 22 October, shared machine), weighted by the remaining mix
of maths and code. The regression time comes from run `880cdb33` (24.5 s an item over 500 items). Both ran before Smiley Core
became the default engine and before the calibrated rule took effect, so expect different figures. The first 100 items of
G2's run will give a current one.
