# Plan: the long evaluation runs on GitHub machines

Written 2 January 2027. **Status: a proposal. No gate run has started.** The gates and their thresholds are unchanged; this
replaces only *where* [the long runs](closing_the_gates.md) happen.

## Summary

| Run | Work | iMac, one machine | 12 GitHub machines |
|---|---|---|---|
| G2, calibrated gate | 1,273 questions, 3 systems | 113 h | about 7 h (64 machine-hours) |
| G0, baseline | about 3,300 questions, 2 systems | about 134 h (3,200, all maths) | about 9 to 14 h (100 to 150 machine-hours) |
| P0-T05, thinking-budget curve | 750 questions, 5 budgets | not estimated | about 12 h (135 machine-hours, a rough guess) |

Standard runners are free for public repositories. G6 needs no run beyond G2: the owner accepted G2's 3-point result with
the limitation documented (2 January 2027).

## What the timing test showed

Runs 53157435799 and 53224834984, on the 0.4.0 engine; 44 questions in the second. Neither is gate evidence.

- **The first test was invalid for code.** All its code answers were marked wrong, because the runners have no NumPy and the
  EvalPlus tests import it. In the second test, known-correct answers scored 0 of 12 without NumPy and 54 of 54 with it, on
  each of the six machines. Every real run therefore starts with `scripts/eval_preflight.py` and stops if one answer fails.
- **Speed**, mean seconds a question:

  | | Quick | Careful | Gated | All three |
  |---|---|---|---|---|
  | Maths (32) | 7.5 | 102 | 57 | 167 |
  | Code (11 to 12) | 8.9 | 153 | 61 | 222 |

  The iMac plan used 320 s for all three. One machine reached the test's time limit during a code question, so code is slightly underestimated.
- **Uncertainty.** Resampling these questions gives 47 to 79 machine-hours for G2. For 3,200 maths questions it gives 74 to
  126. The plan allows for the upper end.
- **The time limit is safe.** A reply is cut at 900 s, and the slowest took 430 s.

## How a run is split

1. **Freeze** one commit, both model files (by SHA-256), the configuration and the question files. Every slice records them.
2. **Slices** are fixed in advance by `offset` and `max_items`: 60 questions for G2 (about 3 h, 22 slices), 100 for G0. No
   question is in two slices. Jobs may last 6 h; a slice stops itself at 5 h and saves what it has.
3. **12 at a time.** The free plan allows 20 jobs at once, so 8 stay free for pull requests.
4. **All systems answer a question on the same machine, in the same run.** `gates.rs` pairs answers only inside a run, so
   different processors do not disturb the comparison.
5. **No early look.** The total is fixed first, and the gate is computed once, when every slice is in. A slice is resumed only
   after a machine failure, never because of its score, and each restart is listed in the evidence.
6. Background labelling is off. The early exit for code stays off too: it is not needed for speed now, and switching it on
   would change the system under test.

G2 uses `core_set` from offset 100. Its first 100 questions are already stored.

## Getting the results into the evaluation store

The store exists only on the iMac and nothing can import into it today. A new script, `scripts/import_eval_runs.py`, will:

- make a dated copy of the store first, and only ever add runs, never change or delete one;
- refuse a file whose commit, models, configuration or question file differs from the frozen ones, whose known-answer check
  failed, whose run is already stored, or whose questions overlap another slice;
- print what it would do by default, and write only with `--apply`, in one transaction.

`GET /v1/gates` then computes the gates on the iMac as usual. This takes minutes there. The result files are also kept in
the repository's run artifacts (90 days) and a summary is committed.

## The calibration file stays private

It is not needed on GitHub. In G2's comparison an exact check decides whether the quick answer is kept, and `gate.rs` returns
before it uses the calibration. Slices will record that they ran without it. Only the optional refresh of routing accuracy
(100 questions with `nafs_blind`, about 2 h) needs the file, so that stays on the iMac; the criterion is already met.

For the record, the file holds fitted weights and counts, with no questions, answers or personal data.

## G0: five subject areas

ER-001 asks for at least 4,600 tasks across at least five domains. The planned questions are maths and code only. The dashboard
checks the count but not the domains, so **it would show a pass that the requirement does not support.** Proposed extra questions:

| Area | New questions | Source | Check |
|---|---|---|---|
| Maths | 1,000 | `baseline_set` (GSM8K, MIT) | number |
| Code | none | 354 in `core_set` | tests |
| Structured data | 700 | generated from seeded templates; 12 exist today | JSON Schema |
| Science | 800 | MMLU-Pro (MIT) | number of the option |
| General knowledge | 800 | MMLU-Pro, non-science subjects | number of the option |

With G2's results this gives about 5,220 quick and 4,730 careful answers.

Work needed, after PR 24 is in `main` because it edits the same script:

- the question builder, with a check that no question is in another set;
- a small harness change: today any question with a reference answer is recorded as maths;
- **one attempt only for multiple choice.** The careful mode retries after a failed check, so it could otherwise find the
  option by elimination and its accuracy would be inflated;
- a 50-question timing test, since the two new areas have not been timed.

"Domains" is read here as subject areas. That reading goes in a decision record.

## P0-T05: the thinking-budget curve

Accuracy at budgets of 128, 256, 512, 1,024 and 2,048 tokens, in each of the five areas (hypothesis H4). The specification sets no
sample size; 150 questions an area is proposed. It chooses a setting, so it uses training questions or ones held out of G0,
never `core_set`. It reuses G0's question builder and runs last.

## Order

1. Now: build the slice workflow and the import script, and test them with a two-slice rehearsal that is not stored as evidence.
2. After PR 24: the G0 questions and the harness change.
3. After PR 22: freeze the commit, then G2, G0 and the curve. PR 22 replaces the engine, so results taken earlier would describe
   an engine that is no longer shipped.
4. Import on the iMac, read the gates, and commit the evidence. A gate that fails is reported as failed.

## Limits

- The stored 133 pairs came from the earlier engine. The gate pools them with the new ones; the report will also show the
  new ones alone.
- These runs say nothing about speed on the reference machine. G1 and NFR-E01 to E03 still need the iMac.
- Runner speeds vary, and GitHub can queue jobs, so the hours are estimates.
