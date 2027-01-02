# Decision 034: Data rules for the first Tazkiya adapter (gate G3)

Date 2027-01-01. Status: **accepted by the owner on 2 January 2027**, with training on a CPU ([decision 035](035-training-without-a-gpu.md)). The code is in `training/tazkiya.py` behind `--pilot`, which
is off by default. Gate criteria (`gates.rs`, TR-007, OR-005) are not changed.

## The problem

G3 needs an adapter that passes the promotion gate. The documented route to its training data cannot produce it:

- `build` keeps at most as many synthetic examples as live ones (specification Section 6). The ledger holds 12 usable
  live examples: 9 verified careful answers and 3 approved by a person.
- `build` caps any domain at 30 % (FR-070). `synthesize` makes only maths and code, and two domains cannot each be
  within 30 %.
- The roadmap's entry condition is 5,000 verified examples.

On a copy of the ledger with 5,374 invented verified examples (5,000 maths, 374 code), `build` kept 2 of them.

## The proposal: one pilot set, for the first adapter only

`tazkiya.py synthesize --pilot` and `tazkiya.py build --pilot`:

| Rule | Default | With `--pilot` |
|---|---|---|
| Synthetic share (specification Section 6) | at most 50 % | no limit |
| Domain cap (FR-070) | 30 % | no limit |
| Verified examples (roadmap) | 5,000 | 1,000 |
| Abstention examples, 5 % (FR-070, TR-008) | required | added as far as they exist; a shortfall is recorded |
| Verified or human-approved only (TR-002), redaction (SR-004), deduplication, 20 % replay (TR-008) | required | required |

The manifest gets `"pilot": true` and a `waived` list naming each rule set aside, with the real figures, and
`train_unsloth.py` copies that manifest into the adapter's own (TR-006).

**What it yields.** The prompts are GSM8K training rows 6,400 to 7,472 (1,073) and the 254 MBPP training rows that no
other set holds. At the careful model's recorded accuracy (66 of 68 maths, 23 of 32 code) that is about 1,220 verified
examples. At its recorded time (137 s maths, 360 s code; run `553a4eff`, previous engine, shared machine) it is about
66 hours.

**What it risks.** A small set of maths and code may not raise accuracy by the 2 points TR-007 asks for, and may make
the quick model worse elsewhere. The promotion gate decides, and it is unchanged. `regression_500` holds 300 maths,
188 code and 12 structured tasks and no open questions, so a loss on open questions would not show there; look at a
sample of open answers before signing off.

## A defect corrected with it, whatever is decided

`synthesize` took its code tasks from MBPP's training split on the assumption that no test set holds them. MBPP+ draws
on every split: 108 of its tasks are training rows, and 32 of those are in `regression_500`, the suite that decides a
promotion. An adapter trained on them would have been judged partly on its own training data, against TR-003.
`synthesize` now skips every MBPP problem that an evaluation or calibration set holds, with and without `--pilot`.

## If the answer is no

Keep the default rules. G3 then waits for about 2,500 live verified careful answers spread over at least four domains.
The ledger has gathered 9 since October.
