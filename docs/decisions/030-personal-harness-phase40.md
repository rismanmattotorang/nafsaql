# Decision 030: A personal harness, after HyperHarness (Phase 40)

Date 2026-11-29. Status: **adopted, on by default** (`[persona] enabled = true`, rules constructor). Assessment
[`hyperharness_assessment.md`](../research/hyperharness_assessment.md); specification
[`personal_harness_spec.md`](../spec/personal_harness_spec.md); measurements
[`benchmarks/persona_phase40/`](../../benchmarks/persona_phase40/).

## Context

HyperHarness (Tan et al., Notre Dame, UCSB and Microsoft, arXiv 2611.29062) learns one shared generator that writes
each user's retrieval and answer-guidance code from that user's history, selected across training users by
downstream score and frozen for deployment. It reports its largest gains for the smallest answering model and with
less context. Nafs-Aql's memory of earlier conversations (Phase 26) was exactly the shared workflow the paper
improves on: one gate, one query, one depth, no guidance. Three failures followed from its code: a request with no
"I" or "my" read nothing although the person had stated something that bears on it; a plain task with "my" in it read
notes it did not need; a reversed or forgotten statement was read like any other.

## Decisions

1. **Three layers with fixed edit rights**, as in the paper: a fixed host (interpreter, limits, check), a generator of
   registered parameters selected once and frozen (`config/persona_generator.json`), and one program per person.
2. **The program is a JSON rule program, not Python** (A-208): `model` (the person's own phrases), `route`, `keep`,
   `guidance`, interpreted in Rust under a 20,000-step budget. No model call, no I/O, no loop.
3. **Two constructors.** By rule (default; milliseconds, no model; the initial generator writes the neutral program,
   which is the shared workflow), and by System 2 (`constructor = "model"`; the rules program as a start, the host's
   reasons fed back for up to two rounds, idle time only).
4. **The host check gives no quality score** (as in the paper) and adds three checks the paper does not need with a
   frontier constructor: grounding (60 % of each text's content words in the person's history), every name copied
   exactly (added after System 2 wrote "India" for the band "Hindia" in a line that passed the 60 % share), and a
   refusal of text that addresses the assistant's rules.
5. **`keep` filters the pool before ranking**, so a reversed statement can neither crowd out the newer one nor move
   the elbow. Found on a TRAIN user (the newer city record was cut by the elbow before the stale one was removed).
6. **Selection by the paper's rule** (strictly higher equal-user mean; a tie keeps the incumbent), proposed by
   evaluating every single-parameter change and, when none is adopted, every pair (A-209). The group and task gates
   are implemented and reported.
7. **Deletion deletes the program** in the same transaction (A-212). Rooms, private requests and the Lab neither build
   nor use one.

## Measured

Generated cohort, 40 users per split, TEST and the hard split disjoint from TRAIN in values and wording
(`benchmarks/persona_phase40/README.md`). Context right = the assembled records and guidance hold what the request
needs and nothing it must not hold.

| | Shared workflow | Own program |
|---|---|---|
| Selection on TRAIN | 41.25 | 100.0 in five rounds (571 evaluations, 1,315 s on the loaded host, no model); group and task gates chose the same |
| TEST, context right | 41.5 | **100** (+58.5, SE 0.57; 40 of 40 users better) |
| Hard split, context right | 13.5 | **40.0** (+26.5, SE 0.84; 40 of 40 better); a request that shares no word with the history is missed by both |
| Plain tasks left without memory (TEST) | 57.5 | 100 |
| Reversed statement kept out (TEST) | 50 | 100 |
| Forgotten subject kept out (TEST) | 0 | 100 |
| Personal context per request (TEST / hard) | 65 / 34 chars | 95 / 19 chars |
| Writing a program by rule | - | 26 ms median (p95 101 ms) |
| Assembling a request's context | 0.11 ms | 0.28 ms |
| Answers, System 1, 12 TEST users, 60 multiple-choice requests | 44 right | **53 right** (12 gained, 3 lost; exact McNemar p = 0.035); 7 shared answers gave no letter, 0 with the program |
| Plain tasks: prompts given notes · median first token | 11 of 24 · 1.52 s | 0 of 24 · 0.42 s |
| Model constructor, 3 TEST users | | 3 of 3 accepted (rounds 2, 2, 1; refusals: ungrounded guidance, too many queries); context 29/30 against the rules programs' 30/30; 3 to 21 min per user |
| Live sweep (`scripts/persona_sweep.py --chat`) | | 33 of 33 |

Ablations on TEST, one mechanism set back at a time: guidance -30 points, stale filter -10, forget filter -10,
restraint -8.5, routing suggestions to history 0 (redundant once guidance is on).

Found while measuring, by diagnosing one TRAIN user after a first run (whose printed TEST mean was 60.0, before
these fixes), and fixed before the run reported here; the hard split was written after these fixes and nothing was
changed after its scores were read: `keep` applied after ranking let the elbow
cut the newer record before the stale one was removed (now the pool is filtered first); model values used folded
subject words ("egg") instead of the person's phrase ("eggs"); one query listing every subject scored too low to pass
the recall floor (a query may now list ` | `-separated alternatives); and some mechanisms help only in pairs (the
search now tries pairs when no single change is adopted). A second correction came from reading TEST answers at the
answer level: a time expression stayed inside the person's phrase ("I quit black tea last month" gave "black tea last
month"). The digest now drops trailing time expressions, and the selection, the context evaluation and the answer-level
test were all run again after it; the partial answer run from before is kept in
`benchmarks/persona_phase40/superseded/`.

**A limit of the frozen generator.** Routing by subject tied with the incumbent in every round, so the tie rule left
it out (scored afterwards: no split changes). The memory is opened for requests that ask for a suggestion or say "my",
not for any mention of a subject; "What would be a nice dinner tonight?" reads nothing.

## Not adopted

- Free Python programs, an LLM optimiser that edits the generator, per-user scored search, programs for rooms.
- The model constructor as the default: on three users it matched the rules programs (29 of 30 against 30 of 30) in
  minutes instead of milliseconds. Three changes came from its first attempts: a build waits up to
  `build_idle_timeout_s` (900 s) for System 2's first token, its starting program is sent as compact JSON, and its
  output budget is 3,072 tokens with a repair message that says when a reply was cut off.
