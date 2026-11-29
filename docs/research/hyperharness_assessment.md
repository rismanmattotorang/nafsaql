# Personal harness: HyperHarness on a CPU-only Semantic Duo (Phase 40)

Assessment written on 2026-11-29 for the owner's request to study HyperHarness (the paper and
`third_party/hyperharness-code`), and to build the parts that improve the memory, speed and accuracy of Nafs-Aql.
Measured results are in section 8 and `benchmarks/persona_phase40/`. The specification is
`docs/spec/personal_harness_spec.md`; the decision is `docs/decisions/030-personal-harness-phase40.md`.

## 1. What HyperHarness is

Tan, Zhao, Yang, Liu, Wang, Zhou, Wan and Jiang, *HyperHarness: Learning to Generate Personalized Agent Harnesses from
User Histories*, University of Notre Dame, UC Santa Barbara and Microsoft, arXiv 2611.29062 (21 Nov 2026). Code:
`github.com/TamSiuhin/hyperharness-code` (read at `4b0e3bf`).

A personalised assistant needs a *harness*: the code that decides which of a person's records are read for a request
and how they are used. Two families existed. A *shared workflow* (long context, top-k retrieval, a rolling summary)
serves every user at once but treats all histories alike. *Per-user optimisation* (GEPA, Meta-Harness) fits a harness
to each user but pays a task-scored search for every new user, and one user's log is thin, noisy supervision.
HyperHarness learns one **history-to-harness generator** across training users, freezes it, and at deployment writes
each new user's harness in one pass from that user's history, with no scored search.

**Three layers, with fixed edit rights** (section 2.2 of the paper).

| Layer | Who may change it | What it holds |
|---|---|---|
| Host | nobody | data boundaries, scoring, budgets, a restricted-Python sandbox (plain functions; no imports, classes, `while`, comprehensions, I/O or model calls), the only two entry points `recall` and `apply` |
| Shared generator *G_S* | the cross-user optimiser | history digest code, the construction prompt and its call budgets, a runtime *backbone* (retrieval, packing, dispatch) with one slot for the personal section |
| Personal harness *h_u* | the construction model, once per user | a `USER_MODEL` dictionary and the hooks `user_route` (retrieve or not, which queries, how deep), `user_keep` (record filter), `user_guidance` (answer guidance), and optional overrides behind dispatch flags |

**Run time** (equation 3): `c = recall(q, z)`, `a = apply(q, c)`, then the frozen answering model sees `q`, `c`, `a`.
In the released backbone `recall` asks `user_route` for a plan, runs up to three BM25 searches one after the other
with a personal `top_k` (1 to 64), passes each row through `user_keep`, and packs text up to 11,000 characters;
`{'history': False}` skips retrieval. `apply` returns a guidance prefix of at most 800 characters. No model is called
between the request and the answer.

**Construction.** A deterministic digest of the history (in the released PersonaMemv3 generator: explicit and lighter
positive signals, explicit and weak negatives, self-authored topics, requests to forget, and tags *rising* or *fading*
between the first three quarters and the last quarter) goes to the construction model with the backbone and the hook
signatures. The host checks the returned section (syntax, the editing boundary, a run on synthetic requests over the
permitted history) and feeds an error back for at most six repairs. The check gives no quality score.

**Training** (equations 4 and 5). The objective is the equal-user mean of the downstream task score over training
users. An optimiser model reads the generator, the programs it produced, their scores and cases that got better or
worse, and proposes a new generator. A candidate builds fresh harnesses for the panel and **replaces the incumbent
only when its panel mean is higher; a tie keeps the incumbent**. For one configuration the authors add a stability
gate: a gain in at least three of five fixed user groups, and no task falling more than one paired standard error
below the initial generator.

**Reported results.** Construction and optimisation by gpt-6-sol; answering by Qwen3.5-9B, Qwen3.8-27B and
GPT-5.6-Luna, thinking off. PersonaMemv3 (25 train, 75 test users), Mem-PAL (50, 50), MemoryCD (100, 223). Best
aggregate score in 7 of 9 settings, second in 2. With the smallest model: 54.51 against 48.56 for the best baseline
on PersonaMemv3 and 32.77 against 29.38 on Mem-PAL. Deployment tokens per query on PersonaMemv3 with that model:
2.07 thousand against 38.23 for long context and 4.42 for BM25. Matched answer-time tokens on MemoryCD: 3,147 against
32,512 (-90.32 %). Shared training crosses below per-user search after roughly 9 to 35 users.

## 2. What the analyses say that matters for a small local model

1. **Less context, better answers.** In 7 of 9 runs optimisation shortened the model input while the score rose; with
   Qwen3.5-9B on PersonaMemv3, +7.96 points with 28.8 % less packed history (Table 3). Filtering beat adding.
2. **The gain is largest for the smallest answering model**, and comes from two places: applying a preference
   (51.40 against 49.87) and *withholding* personal context when the request does not call for it (restraint 77.74
   against 66.88).
3. **Harnesses are model-dependent.** The same history led to short static guidance for one model and long
   evidence-conditioned guidance for another. A generator must be selected with the model that will answer.
4. **Distraction costs more than omission.** Replacing half the history text with irrelevant text cost Mem-PAL 9.16
   points more than deleting the same records.
5. **A named limit:** searches run in sequence under one packing budget, so the first can fill it and the second is
   never issued; two case-study slates scored zero for that reason.
6. **Stated limitations:** three benchmarks under a bounded interface; one optimisation trajectory per setting; no
   ablation of single code rules; generated programs need access control, validation and privacy safeguards.

## 3. Is it relevant to Nafs-Aql?

Yes. Before this phase the memory of earlier conversations was exactly the paper's *shared workflow*:

- one gate for everyone (`recall::should_recall`: first-person words or a back reference);
- one query, the question itself; a fixed number of notes (`[recall] limit = 3`) and a fixed budget;
- no guidance: recalled notes were quoted and the model was left to decide what they meant.

Three consequences were visible in the code before anything was measured. A request with no first-person word
("Suggest a dinner for tonight") read nothing, although the person had said they are vegetarian. A request with a
first-person word that needs no history ("explain how my CPU cache works") searched and could quote an unrelated
note. And tastes stated in passing live only in conversation episodes: the memory-file extractor keeps *how to answer*
preferences ("I prefer short answers") and deliberately not "I love hiking", so nothing carried them to a later chat
unless the question shared their words.

On this machine the cost side is sharper than in the paper: every thousand characters of prompt is seconds of reading
on four cores, so restraint is a speed feature as well as an accuracy one.

## 4. What transfers to four CPU cores, and what does not

| HyperHarness | Nafs-Aql | Why |
|---|---|---|
| Host with `recall` and `apply` as the only entry points, fixed budgets, checks that carry no quality score | Kept as is: crate `nafs-persona` (no I/O), called from one place in the orchestrator | The separation is what makes a generated program safe to run |
| Personal harness as restricted Python | **A rule program in JSON**, interpreted in Rust under a step budget: the same four parts (model, route, keep, guidance) | A Python process per request costs tens of milliseconds and a second sandbox; Qwen3-4B writes a closed JSON form more reliably than free code, and Smiley Core has no grammar-constrained decoding; every example program in the paper's Appendix E is request-term branches, fixed queries, a depth, a filter and guidance text, which the rule form covers. Arithmetic over the history (their rating prior) moves into the digest |
| Construction by gpt-6-sol | **Two constructors**: rules alone (no model, milliseconds), and System 2 writing the personal section while the machine is idle, with the host check and bounded repair | No hosted model here; the paper's own initial generator is a deterministic digest with a template |
| Digest: explicit and weak signals, negatives, forget requests, rising and fading | Kept, read from the person's own sentences in stored turns and notes | Model-free, and it is where the paper's selected generator changed most |
| Cross-user optimisation by an LLM that edits code | **Derivative-free search over the generator's registered parameters** with the paper's rule (higher panel mean adopts, a tie keeps) and its group and task gates | No model here can edit a generator; the rule and the gates are the transferable part |
| Sequential searches under one budget | Sequential or **interleaved** packing, chosen on the training panel, and a per-record cap | Their named limit (section 2, item 5) |
| Benchmarks with hosted judges | A generated cohort with exact scoring: context-level for training, answer-level with System 1 for the held-out users | No judge model; the public benchmarks are not on this machine |

## 5. Gaps HyperHarness leaves open that matter here

- **A harness outlives the records it was built from.** The paper builds once and holds the program fixed. A person
  who deletes a note must not find its content in a program. Here every deletion in the memory drops the program, and
  it is rebuilt from what remains.
- **Grounding.** A small construction model can write a preference nobody stated. The host check here refuses guidance
  whose content words are not in the person's history, and any name that the history does not hold exactly: on one
  TEST user System 2 wrote "India" for the band "Hindia" inside a line that otherwise passed.
- **Text in the history is not an instruction.** Guidance reaches the prompt inside a data block with the same notice
  as the memory files, and the check refuses guidance that addresses the model's rules.
- **No shared gate to fall back on.** The paper's neutral program always retrieves. Here the neutral program is the
  existing gate, so a missing or refused program changes nothing.

## 6. Related work (as cited by the paper; not re-verified here)

GEPA (Agrawal et al., 2026), reflective prompt optimisation per user. Meta-Harness (Lee et al., 2026), trace-guided
optimisation of executable harnesses. Mem0 (Chhikara et al., 2025) and rolling summaries as persistent memory.
Hypernetworks (Ha et al., 2017), the source of the name: a shared generator conditioned on the user emits the
adaptation, here code and not weights. In this repository: the reasoning cache (decision 028) has the same shape of an
idle-time builder whose output is checked by the host before it may answer.

## 7. Not built, and why

- **Free Python harnesses.** See section 4. The rule program has no loops and no arithmetic; a need for either is
  met in the digest or the backbone, both of which are host code.
- **An LLM optimiser that edits the generator.** No model on this machine does that reliably; the search is over
  registered parameters only.
- **Per-user scored search at deployment.** It is the thing the paper removes.
- **Harnesses for rooms, private requests and the Lab.** They neither write to nor read the personal memory, so there
  is no history to build from, and a room's history belongs to several people.
- **The public benchmarks.** Not downloaded; the measurements below are on a generated cohort and say so.

## 8. Measured on the reference machine

On a generated cohort (40 TRAIN users for selection, 40 held-out TEST users with disjoint values and wording, and 40
users of a harder split), context-level, no model:

- **Selection** adopted, in five rounds, routing a request for a suggestion to history, the stale filter, the forget
  filter, restraint for plain tasks, and guidance (a pair: style and budget). TRAIN 41.25 to 100.
- **TEST** 41.5 to 100 (every user better). Plain tasks left without memory 57.5 to 100 %; a reversed statement kept
  out 50 to 100 %; a forgotten subject kept out 0 to 100 %; a stated limit or like given for a suggestion 25 to 100 %.
- **Hard split** 13.5 to 40: restraint, reversals and forgetting still work, but a request that shares no word with
  what the person said is missed by both arms (the live service adds the meaning vector, not measured here).
- **Cost**: 26 ms to write a program by rule, 0.28 ms to assemble a request (0.11 ms shared); context per request
  65 to 95 characters on TEST, 34 to 19 on the hard split. The paper's large token saving does not appear, because
  the shared workflow here already read at most three notes.

- **Answers** (System 1, 12 TEST users, 60 multiple-choice requests): 44 to 53 right (12 gained, 3 lost, exact
  McNemar p = 0.035); on plain tasks no notes in the prompt and the first token after 0.42 s instead of 1.52 s.
- **Model constructor** (System 2, 3 TEST users): 3 of 3 programs accepted after at most one refusal, 29 of 30 right
  at context level against 30 of 30 for the rules programs, in minutes; the rules constructor stays the default.

The full tables, ablations and the answer-level test with System 1 are in `benchmarks/persona_phase40/README.md` and
the decision record.
