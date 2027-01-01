# Decision 032: Per-question fusion weight, repeat filter in the packer, suffix speculation in the serving engine (Phase 44)

Date 2026-12-20. Status: **partly measured, nothing on by default**. The run was stopped early (usage limit) before the
packer's answer-level check and before any engine measurement. Research brief
[`sota_phase44.md`](../research/sota_phase44.md), shortlist items 1, 3 and 2. Measurements
[`benchmarks/phase44/`](../../benchmarks/phase44/). Shared machine: load average 10 to 40 during the runs (another
session building the workspace, other projects' builds); the retrieval and packing numbers do not depend on load.

## 1. Per-question fusion weight (`Fusion::Adaptive`): built, not the default

**What.** `nafs-kb/src/index.rs`: `Fusion::Adaptive { low, high, cover }` and `Fusion::resolve`; `Base::term_cover`
(share of the question's IDF-weighted terms the passage holds) and `Base::lexical_cover` (that share for the best
passage by words). In `search_in` the cover of the best passage by words picks the RRF weight of the vector arm:
`low` at or above `cover`, else `high`. Config: `[knowledge] fusion = "adaptive"` with `fusion_cover`, `fusion_low`,
`fusion_high` (`nafs-core/src/config.rs`, `nafs-gateway/src/kb.rs`, the three TOML files, `Config.schema.json`).
`kb_eval` gained an exact offline sweep (`--fit`): every question is searched once per fixed weight
(0, 0.05, 0.1, 0.2, 0.3, 0.5, 1, 2) and a rule "signal >= t -> weight a, else b" is scored by lookup; signals: term
cover, lexical/vector top-5 overlap, first/second lexical score ratio.

**Measured** (`benchmarks/phase44/kb_eval_adaptive.json`, base zvazrb4a326upn05d2ke, 847 passages; sets quoted 60,
para (reworded) 146, multihop 50, paper_para 20 never used for fitting). Default = RRF w 0.1.

| MRR | quoted | para | multihop | paper_para (unseen) |
|---|---|---|---|---|
| default w = 0.1 | 0.882 | 0.160 | 0.460 | 0.440 |
| best fixed weight per set | 0.926 (w 0) | 0.172 (w 0.3) | 0.497 (w 0) | 0.468 (w 0.2) |
| every question at its own best weight (ceiling) | 0.951 | 0.225 | 0.569 | 0.523 |
| rule fitted on all three: cover >= 0.5 -> 0, else 0.3 | 0.926 | 0.172 | 0.511 | 0.458 |
| **leave one set out** (fit on the other two, this set held out) | **0.926** | **0.138** | **0.483** | (0.458 / 0.416 / 0.442) |

- Fitted on all three sets the rule improves every set (pooled over 276 questions 0.392 -> 0.418; net R@1 +4, 0,
  +3.5, 0 questions; R@8 0, +6, 0, +2) and the library run of the same rule matches the lookup.
- Held out, it does not hold: fitted on quoted + multihop the rule chooses `high` = 0.05 and the held-out reworded set
  falls 0.160 -> 0.138 (R@1 net -4 questions, R@8 -3). Pooled held-out MRR over the three fitted sets is 0.390
  against 0.388: equal. The "high" weight is only identifiable from reworded questions.
- Other signals are worse: lexical/vector overlap never beats the default pooled (0.392); the score ratio reaches 0.408
  fitted, and also loses para when para is held out.

**Decision.** Not the default (the rule of this phase: fit on two, report the third; one held-out set loses more than
one question). Kept as an option (`fusion = "adaptive"`, defaults 0.5 / 0 / 0.3, the all-sets fit) because the
all-sets fit and the unseen paper set both gain. Not run: the System 1 answer check (`scripts/rag_budget_ab.py`), which
would be required before switching it on.

## 2. Repeat filter in the sentence packer: counted, built, off; answer check not done

**Counted first** (`benchmarks/phase44/rag_budget_duplicates.json`, production k 4 / 4,800 characters; a repeat =
a packed sentence of three or more words equal after normalising, or word Jaccard >= 0.8, to an earlier packed one):

| set | prompts with a repeat | repeated sentences | repeated characters |
|---|---|---|---|
| quoted (60) | 9 | 30 of 734 | 3.9 % |
| para (146) | 20 | 59 of 1,672 | 4.0 % |
| paper50 (50) | **33** | 129 of 625 | **19.1 %** |

Not "almost none": the paper base holds the same text as PDF and TeX, so whole passages repeat with curly/straight
quotes and `\,` spaces; the 150-character chunk overlap adds the rest.

**Built** (`nafs-core/src/knowledge.rs`): `pack_units_opts(.., dedup)`, `prompt_block_opts`, `DEDUP_SENTENCES`
(false), `DUP_JACCARD` 0.8, at least 4 content words to count; a sentence unit that repeats a taken sentence is
skipped, a whole passage is charged and rendered without its repeats. Unit test
`a_sentence_already_packed_is_not_packed_again_with_the_repeat_filter`. `rag_budget` gained `--dedup on|off` and
`--dump` (prompt blocks for engine benchmarks).

**Measured** (`rag_budget_dedup_off.json` / `_on.json`): answer phrase in the prompt unchanged everywhere (k 4 /
4,800: quoted 58 -> 58, para 27 -> 27, paper50 48 -> 48); characters read fall only a little (paper50 3,701 -> 3,587
per prompt, -3.1 %; quoted -0.8 %; para -0.6 %), and 82 of the 129 paper50 repeats remain. Cause found but not fixed:
`split_sentences` cuts the two copies differently (`**Heading.** Text` is not split after the bold heading; a period
after a one-letter unit such as `0.2 s.` is taken for an abbreviation), so the pieces compared are not the same
sentences. **Off by default** until the segmentation is aligned (or pieces are compared by containment) and the
System 1 answer check (`rag_budget_ab.py`, exact McNemar) is run.

## 3. Suffix speculation in Smiley Core's serving engine: built, tested, measured once (shared machine), off

**Built.** `smiley-core/src/serve.rs`: `Engine::speculate` (default false), `Engine::verify_step` for a user served
alone: the session's suffix index drafts from the slot's own context (prompt + tokens fed back), `choose_k` with the
measured `VerifyCost` (now `pub(crate)` in `session.rs`) sets the width, a probe every 16 steps, one pass over the
anchor and the drafts, rows emitted by `emit` (position-keyed draw, so plain decoding's tokens) while each sample equals
the next draft, the cache truncated to the emitted rows, the stop token never fed (as Peregrine's `commit_cut`).
Logit rows of the engine's state raised to 13. Counters `spec_rounds/drafted/accepted`. `nafs-smiley-server`:
`--speculate` now sets `engine.speculate` and the counters are reported in `timings.smiley.speculation`. Test
`speculation_for_a_user_served_alone_changes_no_token` (greedy and temperature 0.8, real System 1 model).
Benchmark script `scripts/spec_ab_phase44.py` (two servers on :8311/:8312, interleaved A B / B A rounds, SHA-256 per
reply, knowledge prompts from `benchmarks/phase44/knowledge_prompts.json`).

**Not done:** the release build of the server with these changes, the engine test run and the A/B. A known risk to
check first: verification widths above 4 use the wide Q4_K/Q6_K kernels and a different attention split, so a
verified row may differ in the last bits from a one-row step; the SHA-256 check in the script is what decides. Off by
default until measured (rule: >= 1.10x decode on knowledge and code prompts, >= 0.98x on open prompts, identical
answers).

**Update 2026-12-20.** Release build of the server done; the engine test passes (`speculation_for_a_user_served_alone_changes_no_token`: the same
tokens with and without speculation at temperature 0 and 0.8; its drafter ran 1 round, 0 accepted on the 12-word copy task, so the
test requires the drafter to run, not to be accepted). One A/B round (`scripts/spec_ab_phase44.py --rounds 1`, Qwen3-1.7B Q4_K_M, 14 prompts,
arm A first every time, load average 27 to 37, **shared machine**): 14 of 14 replies identical (SHA-256); decode speed ratio B/A geometric mean
1.29 overall: code 1.56 (3), knowledge 1.16 (6, median 1.10), extraction 1.26 (1), open 1.31 (4); 1,317 drafted, 788 accepted (60 %).
Not enough to switch on: one order only (a warm second server can flatter arm B), a loaded host, one prompt per kind for two kinds. Next:
`--rounds 2` (A B / B A) on a quiet machine; switch on for knowledge and code prompts if the rule above holds. Result file
`benchmarks/phase44/spec_ab_s1.json`.
