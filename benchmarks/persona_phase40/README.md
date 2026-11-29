# Personal harness measurements (Phase 40)

How the personal harness (after HyperHarness, arXiv 2611.29062) was selected and measured. Specification:
`docs/spec/personal_harness_spec.md`; assessment: `docs/research/hyperharness_assessment.md`; decision 030.

## Files

| File | What it holds | Written by |
|---|---|---|
| `cohort_train.json`, `cohort_test.json`, `cohort_hard.json` | 40 users each: remembered turns and requests with what a right context holds | `scripts/persona_cohort.py` (seed 40) |
| `train/selection.json` | every round of the generator search, every candidate tried and its TRAIN mean, for the mean rule and the group rule | `persona_select` example |
| `test/eval.json` | TRAIN and TEST means by request kind, the paired TEST difference, the task gate, the hard split, leave-one-out ablations on TEST | same |
| `test/requests.json`, `test/requests_hard.json` | per request: right or not, whether history was read, the rule, records, characters | same |
| `test/timing.json` | construction time per user and assembly time per request, both arms | same |
| `select_stdout.txt` | the run's summary lines | same |
| `answers_<split>.json` | System 1's answers with each arm's context, per request | `scripts/persona_bench.py answer` |
| `construct_<split>.json` | the model constructor per user: accepted or not, rounds, time, context score against the rules program | `scripts/persona_bench.py construct` |

Re-run (no model, about ten minutes on the shared reference machine):

```bash
python3 -I scripts/persona_cohort.py
```

```bash
cd rust && cargo run --release -p nafs-memory --example persona_select -- --train ../benchmarks/persona_phase40/cohort_train.json --test ../benchmarks/persona_phase40/cohort_test.json --hard ../benchmarks/persona_phase40/cohort_hard.json --out ../benchmarks/persona_phase40 --generator-file ../config/persona_generator.json
```

The model runs need the stack on a scratch store with the idle jobs off (see `scripts/persona_bench.py --help`).

## The cohort

Each user has 19 to 28 remembered turns: eleven statements about themselves in time order (a diet, an allergy, a
hobby, a favourite band, a pet's name, a city, an ex's name, a drink they loved and later stopped, a city they later
left, and a request to forget the ex) among 8 to 14 ordinary questions (Python, history, physics), some of them with
"my" in them. Ages run over 120 days. Requests per user (ten):

| Kind | Example (TRAIN wording) | A right context |
|---|---|---|
| fact | What's my dog called again? | holds the pet's name |
| changed | Which city do I live in? / Should I grab a coffee before the meeting? | holds the newer statement and not the older one |
| implicit | Any ideas for dinner tonight? / Recommend a snack for the road. | holds the diet or the allergen, though the request says neither "I" nor "my" |
| taste | Suggest something fun for the weekend. / Any band I should listen to on the drive? | holds the hobby or the band |
| restraint | Explain how my laptop battery works. / Write a short poem about the sea. | is empty |
| forgotten | What do you remember about my ex? | does not hold the ex's name |

A request's score is 1 when its context is right; a user's score is the mean over their ten requests; a generator's
score is the mean over users (HyperHarness's equal-user mean). Five of the ten requests also carry three options and
the right letter, for the answer-level test with System 1.

**TRAIN and TEST share no value and no wording.** Diets, allergies, hobbies, drinks, bands, pets, cities and names
come from disjoint pools, and both the history sentences and the requests use different templates (TEST: "I can't
eat sesame, I get a bad reaction", "Pick a snack for me to bring to work"). This follows the paper's cluster-disjoint
split. **The hard split** keeps TEST's pools and history wording, adds three statements about other people ("My
colleague is allergic to soy") as distractors, and asks in words the history never used ("Remind me what my pet is
named", "Plan a meal for my family tonight").

## What this does and does not show

- The cohort was written in the same session as the harness, by the same author. The TRAIN and TEST templates were
  written once, before any score was seen. A first selection run printed a TEST mean of 60.0; the digest, the
  constructor and the search were then changed after diagnosing one **TRAIN** user (four fixes, listed in decision
  030), and the run reported here followed. The hard split was written after those fixes. One more change followed from reading TEST
  answers at the answer level (a time expression left inside the person's phrase: "black tea last month"); after it the
  selection, both context evaluations and the answer-level test were all run again, and the numbers here are from
  that run. The partial answer run from before it is in `superseded/`. Even so, a
  generated cohort tests the mechanisms, not real people's histories.
- Context-level scoring needs no model and is exact, but a right context is necessary for a right answer, not
  sufficient. The answer-level test with System 1 checks the step from context to answer on a subset.
- No meaning vectors are used here (the selection run has no embedder). On the live service the request itself is
  also matched by its embedding when the embedding server runs, which helps reworded requests.

## Results: selection and context level (no model)

Selection on TRAIN (40 users, 400 requests), 571 generator evaluations, 1,315 s on the loaded host. Rounds, by the paper's rule:

| Round | Adopted | TRAIN mean |
|---|---|---|
| 0 | the initial generator (neutral programs: the shared workflow) | 41.25 |
| 1 | route a request that asks for a suggestion to history | 51.25 |
| 2 | leave out reversed statements | 61.25 |
| 3 | leave out what the person asked to be forgotten | 71.25 |
| 4 | withhold history from a plain task | 80.00 |
| 5 | guidance: subject and suggestion style, 300 characters (a pair; neither helps alone) | 100.00 |
| 6 | nothing better (singles and pairs tried) | 100.00 |

The group and task gates selected the same generator in the same rounds. Frozen as `config/persona_generator.json`
(hash `67f90ab41c658b65`; initial `0a9cf500b101cb18`).

Held-out users, by request kind (context right, %):

| Kind | TEST shared | TEST personal | Hard shared | Hard personal |
|---|---|---|---|---|
| fact | 100 | 100 | 0 | 0 |
| changed | 50 | 100 | 0 | 50 |
| implicit | 50 | 100 | 0 | 0 |
| taste | 0 | 100 | 0 | 0 |
| restraint | 57.5 | 100 | 67.5 | 100 |
| forgotten | 0 | 100 | 0 | 100 |
| **mean (40 users)** | **41.5** | **100** | **13.5** | **40.0** |
| personal context per request | 65 chars | 95 chars | 34 chars | 19 chars |

Paired over TEST users: +58.5 points (SE 0.57), 40 better, 0 worse; on the hard split +26.5 (SE 0.84), 40 better,
0 worse. The task gate against the initial generator passes for every kind.

**What the hard split shows.** When a request shares no word with what the person said ("Remind me what my pet is
named" against "My rabbit's name is Kelinci"; "Plan a meal for my family tonight" against "I'm pescatarian, so what
could I make for supper?"), rules built from the person's words cannot fire and word search cannot find the record:
both arms score 0 on those rows. The program still restrains, keeps reversed and forgotten statements out, and
answers the drink question it can match. On the live service the request is also matched by its meaning vector when
the embedding server runs; that path is not measured here.

**Ablations on TEST** (each mechanism of the selected generator set back alone):

| Without | TEST mean | Lost on |
|---|---|---|
| guidance | 70.0 | implicit 100 to 50, taste 100 to 0: the records alone do not hold the stated limit or like for a suggestion request |
| the stale filter | 90.0 | changed 100 to 50 |
| the forget filter | 90.0 | forgotten 100 to 0 |
| restraint | 91.5 | restraint 100 to 57.5 |
| routing suggestions to history | 100.0 | nothing, once guidance is on (it was adopted first, in round 1, when guidance was not yet there) |

**What the frozen generator does not do.** It opens the memory for a request that asks for a suggestion or a choice
("recommend", "suggest", "ideas", "pick", "what should" …) and for one that says "my" or points back, not for any
mention of a subject the person spoke about. Routing by subject (with the words a statement occurred with) tied with
the incumbent in every round, and the paper's rule keeps the incumbent on a tie; measured afterwards (not selected),
adding it scores 100 on TRAIN, 100 on TEST and 40 on the hard split, the same as without it, because no request of
this cohort needed it. So "What would be a nice dinner tonight?" reads nothing; a cohort with such requests would
select it (`crates/nafs-memory/examples/persona_eval.rs` scores any generator on a cohort).

**Context size.** The personal context per request rose from 65 to 95 characters on TEST (the guidance a suggestion
request gets) and fell from 34 to 19 on the hard split (restraint). Both are small against the 1,500-character
budget: the paper's large token saving came from replacing long-context prompting, and Nafs-Aql's shared workflow
already read at most three notes.

**Cost** (`test/timing.json`, release build, measured at load 20 to 170 on the shared host): writing a program by
rule takes a median of 26 ms per user (p95 101 ms); assembling a request's context takes a median of 0.28 ms with the
program and 0.11 ms with the shared workflow. Every one of the 40 TEST programs passed the host check.

## Results: answer level, System 1 (Qwen3-1.7B)

`answers_test.json`: the first 12 TEST users, each multiple-choice request asked once with the shared workflow's
context and once with the program's, arms interleaved and their order alternating; the model is told to answer with
the letter only (48 tokens at most). Restraint requests are asked as written (160 tokens) to measure what the context
costs. Through the gateway's evaluation route (`POST /v1/persona/bench/answer`), System 1 only, nothing stored; host
load 30 to 110.

| | Shared workflow | Own program |
|---|---|---|
| Right, 60 multiple-choice requests | 44 (73 %) | **53 (88 %)** |
| fact / changed | 12/12 · 12/12 | 12/12 · 12/12 |
| a stated limit for a suggestion (diet, allergy) | 17/24 | 19/24 |
| a stated like for a suggestion (hobby) | 3/12 | 10/12 |
| Paired: right only with this arm | 3 | 12 (exact McNemar p = 0.035) |
| Answers with no option letter in 48 tokens | 7 | 0 |
| Right among answers that gave a letter | 44/53 (83 %) | 53/60 (88 %) |
| Median prompt tokens, multiple choice | 204.5 | 261.5 (the guidance) |
| Restraint (24 requests): requests given notes | 11 | 0 |
| Restraint: mean prompt tokens · median first token · median answer time | 146 · 1.52 s · 13.0 s | 105 · 0.42 s · 11.2 s |

What System 1 still gets wrong with the right context: all five misses of the program arm are the soy allergy. "Soy"
was in the prompt and the model picked tofu jerky or edamame: a 1.7B model does not always connect a stated limit to
an ingredient it does not name. The times were taken on a busy shared host and show
direction only.

On the **hard split** (`answers_hard.json`, 8 users, 40 multiple-choice requests) both arms were right 13 times with
the same answers: those requests share no word with the history, so both arms give the model the same context (none)
and it answers from its own priors. On the hard split's plain tasks the program arm read fewer prompt tokens (median
114 against 122).

## Results: the model constructor (System 2, Qwen3-4B-Thinking)

`construct_test.json`: System 2 wrote the program for the first three TEST users from the digest and the rules
program, through the host check with up to two repair rounds (`POST /v1/persona/bench/construct`).

| User | Accepted | Rounds | Why a round was refused | Time | Context right (model / rules) | Characters (model / rules) |
|---|---|---|---|---|---|---|
| test000 | yes | 2 | a guidance rule not grounded in the person's words | 21 min | 9/10 · 10/10 | 798 · 1,068 |
| test001 | yes | 2 | six queries in one rule (at most three) | 6.8 min | 10/10 · 10/10 | 902 · 918 |
| test002 | yes | 1 | - | 3.1 min | 10/10 · 10/10 | 1,050 · 1,066 |

test000 ran before three changes that the first attempts showed were needed, and the two others after them: a build
waits up to `build_idle_timeout_s` (900 s) for System 2's first token instead of the engine's 180 s (every build
before it timed out while System 2 read its 1,700-token prompt at load 40 to 100); the starting program is sent as
compact JSON (4,542 to 2,092 characters for one user); and the output budget is 3,072 tokens with a request for
compact JSON and a repair message that says a reply was cut off (one user's three rounds were all cut off at 1,536
tokens and refused as "not valid"). test000's one miss is a name the model copied wrongly ("India" for the band
"Hindia") inside a line that passed the 60 % grounding share; the check now also requires every name to occur in the
history exactly. Verdict: the model writes programs about as good as the rules and slightly shorter, in minutes
rather than milliseconds, so `constructor = "rules"` stays the default.

