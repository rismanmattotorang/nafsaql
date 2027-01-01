# Smiley Learn: assessment for the Nafs-Aql Learn module (Phase 43)

Read on 2026-12-20 from `third_party/smiley-learn` (gitlab.com/risman.adnan/smiley, commit
`60cb890`, 2026-12-18). Read only: nothing was built or run. Paths below are relative to
`third_party/smiley-learn/smiley/` unless they start with `docs/research` or `rust/`.

## 0. Summary

- **87 lessons in 12 tracks, 107 lesson figures (plus one decorative hero), about 175
  multiple-choice questions and about 272 checked numeric/text problems** (README badge says
  85 lessons; the registered count is 87 after A9 and M6 were added in 1.7).
- Size: lesson files 1.76 MB of JS (~23,900 lines, `ui/js/tutorlessons*.js`); shell 755 lines
  (`tutor.js`), drawing kit 1,094 (`tutorviz.js`), arithmetic 1,831 (`tutorlab.js`), glossary
  298 (`glossary.js`, 81 terms + ~90 course terms added by lesson files); assets
  `ui/assets/tutor-micro.json` (132 KB, pre-trained micro-transformer), `tutor-models.json`
  (26 KB), `assets/learn/smiley_learn.wasm` (282 KB).
- **The figures are not declarative.** Every figure is imperative Canvas 2D code: a
  `build(api)` closure returning `draw(t, state, api)`. Numbers are computed live in the page
  (a real 120 k-parameter transformer trained in the window, Q-learning, MCTS, quantisers).
  Only 31 of 107 figures have a timeline (transport); 7 are step-by-step "steppers"; 77 are
  control-driven (166 sliders, 59 segmented buttons, 22 selects, 24 checkboxes, 49 buttons).
- Consequence for the port: lesson **text, quizzes, problems, readings, glossary port to JSON
  losslessly**. Animations need three tiers (§4): declarative keyframed scenes (fits the 31
  timeline figures and all new Semantic Duo lessons), precomputed variants for slider figures,
  and a small set of named native widgets for the irreducible live simulations.

## 1. Architecture

### 1.1 Lesson definition (data structure)

A lesson is a JS object passed to `Tutor.register(lesson)` (`ui/js/tutor.js:110-119`). Authoring
brief: `docs/LEARN-AUTHORING.md`; course spec: `docs/LEARN-SPEC.md` §3.2. Fields:

| field | meaning |
|---|---|
| `id`, `track`, `title`, `mins`, `blurb`, `keywords` | identity; `id` is `<track><n>` (e.g. `e4`) |
| `terms[]` | glossary keys shown in the header |
| `prereq[]` | lesson ids, rendered as "builds on" links |
| `stanford[]` | `{course, lec}` concordance rows (CS231n/224N/224G/234/336) |
| `goals[]`, `takeaways[]` | 2-4 objectives, 3-5 things to keep (inline markdown) |
| `body[]` | blocks: markdown string; `{h}` sub-heading; `{note}`/`{warn}`/`{aside}` callout; `{fig}` figure spec; `{html}` raw |
| `exercises[]` | `{q, answer: number|string[], tol?, abs?, unit?, hint, solution}` |
| `quiz`, `checks[]` | `{q, options:[{label, right?, why}]}`, exactly one right option |
| `readings[]` | `{title, who, year, url, why}` |
| `unlocks` | `{text, view?, label?}` link to an app view |

Lessons can be split across files: `Tutor.augment(id, fields)` (`tutor.js:91-103`) merges goals,
takeaways, exercises, checks, readings, stanford and prereq written later in
`tutorlessons-meta1.js` (A-C), `-meta2.js` (D-F, E), `-meta3.js` (G). `Tutor.terms({...})`
(`tutor.js:105-108`) adds course-only glossary entries under a "course" tab. Prose is the app's
markdown renderer (`markdown.js`, KaTeX for `$…$`/`$$…$$`, mermaid available) plus two course
notations: `[[term|words]]` (glossary popover) and `[[lesson:d4|words]]` (`tutor.js:169-178`).

### 1.2 Rendering and navigation

- Shell: `index.html:689-703` (`#view-learn`: search box `tuFind`, motion toggle `tuMotion`, rail
  `tuRail`, stage `tuStage`); scripts loaded in order at `index.html:1467-1486`.
- Syllabus: `TRACKS` (`tutor.js:27-52`), one colour per track `TRACK_TONE` (`:57-58`), three
  reading paths `PATHS` (Build one / Use one well / Look inside one, `:72-79`), Stanford table
  (`:62-68`). Order = track order then registration order (`register`, `:110-119`).
- Course home `renderHome` (`:207-302`): hero figure, stats, paths with progress, track cards,
  concordance table, credits. Rail `renderRail` (`:181-204`) with search and per-track counts.
- Lesson page `open` (`:310-375`): breadcrumb, kicker ("E4 lesson 4 of 7 · 7 min"), meta grid
  (terms, builds on, at Stanford), goals box, collapsible "In this lesson" TOC built from
  headings and figures (`renderToc`, `:523-544`), body (`renderBlock`, `:379-402`), What to keep,
  Problem set, Check yourself, Go deeper, prev / Mark as read / next.
- Routing `#learn/<lesson>/<figure>` (`route`, `:661-665`); ← / → between lessons when focus is
  not in a field or figure (`:697-706`); reading-progress hairline (`:708-716`).

### 1.3 Progress storage

`localStorage["smiley.tutor.v1"] = {seen, done, quiz, ex, last, opened}` (`tutor.js:126-131`).
A lesson is "done" when its first question is answered right (or all of them, for later
questions), or when the reader scrolls to the end (`markReadOnScroll`, `:562-573`), or by the
manual button. Solved problems are `ex["e4#0"]`. Motion preference:
`localStorage["smiley.tutor.motion"]` plus `prefers-reduced-motion` (`:546-550`, `:717-736`).
Nothing is gated; progress is advisory.

### 1.4 Quizzes and problem sets

- `renderQuiz` (`:408-440`): quiz + checks shown together; each answer reveals its `why`
  ("Yes." / "Not quite."), the right option is marked. Option order is a seeded permutation per
  question, FNV-1a hash of `"<id>#<k>"` then xorshift Fisher-Yates (`order`, `:445-455`), so
  the right answer is not always first and the order is stable across visits. **Reproduce this
  function bit-for-bit in Rust** so both Nafs-Aql front ends show the same order.
- `renderExercises` (`:478-520`): text input, Check, Hint, Worked solution. `parseNum`/`judge`
  (`:461-477`): numbers accept `1.5e9`, `1.5b`, `2k`, `%`; checked to relative `tol` (default
  0.02) or `abs`; text answers are case/space-normalised exact matches against a list.

### 1.5 Labs, wasm and the live bridge

- `tutorlab.js` is a DOM-free arithmetic library (also a Node module): seeded xorshift128 RNG
  (`:31-50`), MLP with backprop (`Net`, `:212`), BPE (`:534`), skip-gram (`:627`), n-gram
  (`:765`), the **micro-transformer** `Micro` (`:805`, d=48, 3 layers, 4 heads, RoPE, SwiGLU,
  RMSNorm, forward and backward, AdamW `Trainer` `:1264`), sampling (`:1150`), logit lens,
  steering, low-rank, calibration (`:1514`), the alignment `Policy` bench (`:1546`),
  `speculate` (`:1778`), MoE `route` (`:1794`). Figures call it as `L.*`.
- `learnwasm.js` wraps `src-tauri/crates/smiley-learn` (std-only Rust, Apache-2.0, 2,307 lines:
  `digits.rs`, `gan.rs`, `rng.rs`, `wasm.rs`) compiled to wasm32 with a C ABI (`sl_digits_*`,
  `sl_gan_*`, `sl_rasterize`). Used only by A9 (digit MLP) and M6 (GAN Lab port). Because the
  crate is plain Rust, the GPUI app can link it natively and skip wasm.
- Real-model bridge (`tutor.js:576-658`): a figure with `live: {op, args, apply}` grows a
  "Your own model" button that calls Smiley's Explore `lab` ops (`attention`, `head_classes`,
  `lens`, `qerror`, `card`; 9 figures). Nafs-Aql has no `lab` op: drop or re-target.
- `explore.js` is not part of the course; it only links into it (`explore.js:131-136`).
- `ui-src/tutorkit` bundles d3 scales/shape/sankey/force/contour into `ui/vendor/tutorkit.js`
  (layout maths only; nothing draws). `ui-src/labviz` is React for Explore, not the course.

### 1.6 Glossary

`glossary.js`: `T = {key: {term, tab, short, body, see[]}}`, tabs from Explore (structure,
metadata, map, lens, quality, quantise, weights, slim, versions) plus "course". `LESSON` map
(`glossary.js:248`) says which lesson teaches a term; otherwise the first lesson listing it in
`terms`. API: `Glossary.q(key)` (a "?" button), `open`, `openTab`, `list`.

### 1.7 Quality gates (worth porting as the lesson linter)

From `LEARN-AUTHORING.md` and `LEARN-SPEC.md` §8: at least one figure, > 220 words of body,
exactly one right option per question, every exercise has a solution and accepts its own
answer while rejecting a wrong one, goals/takeaways/readings present, every term resolves, no
text overflow or collision in figures at 5 widths (`tests/tutor-audit.mjs`), every scrub
changes the picture, right answers not first in more than half the questions.

## 2. Course inventory (87 lessons, 107 figures)

Figure ids are `<lesson>-<name>`. "T" = timeline/transport, "S" = stepper, "C" = control-driven,
"W" = wasm, "L" = has live-model button.

| id | lesson | figures (what they show) |
|---|---|---|
| **A** | **Foundations** (9) | |
| a1 | Numbers in, numbers out | dot product term by term (T, loop); matrix as stacked dot products (T); a matrix acting on 2-D space (T) |
| a2 | The neuron, and the bend | one neuron's decision line (C); activation squash (T, loop); four neurons' combined region (C) |
| a3 | The playground | Deeper-Playground rebuild: train a small net live, per-neuron surfaces (T+C) |
| a4 | Gradients and backpropagation | descent on a curve, step too big (T, loop); backprop with numbers (S: forward, loss slope, activation, weights, one layer further) |
| a5 | Probability, likelihood and the loss | softmax to cross-entropy (S: scores, exp, normalise, loss, gradient); log-probability as surprise (C) |
| a6 | Optimisers and schedules | SGD/momentum/RMSProp/Adam on one surface (C); LR schedule (C) |
| a7 | Generalisation, and the gap | fitting vs over-fitting, train/test (C) |
| a8 | Keeping a run healthy | activation statistics through 20 layers by init/norm (C); reading loss curves (C) |
| a9 | A digit classifier from scratch | live Adam training (W); draw a digit (W); 45-epoch weight replay (T, W) |
| **B** | **Language into numbers** (5) | |
| b1 | Tokens | three ways to split (DOM); BPE learning merges (T, loop); encoding with merges (C) |
| b2 | Embeddings | skip-gram trained live (C); word arithmetic (DOM) |
| b3 | Predicting the next token | n-gram counting and where it fails (C) |
| b4 | The window | context window and its cost (C) |
| b5 | Recurrence and the vanishing gradient | gradient reaching k steps back, RNN vs LSTM (C) |
| **C** | **Attention and the transformer** (12) | |
| c1 | Why attention | fixed-state bottleneck vs attention (T, loop) |
| c2 | Queries, keys and values | one position reading earlier ones (S: projections, score, scale, softmax, weighted sum; L) |
| c3 | Attention matrix and causal mask | full pattern (S: raw, mask, softmax; L); same head as a graph (C) |
| c4 | Many heads, different jobs | Dodrio-style head-job grid (T+C; L) |
| c5 | Where position comes from | RoPE as rotation (T) |
| c6 | Residual stream and neurons | contributions per block (S: embedding, attention writes, MLP writes, again); SwiGLU neurons firing (T) |
| c7 | Normalisation, the block assembled | RMSNorm before each half (C) |
| c8 | The model, end to end | Transformer-Explainer Sankey over the live model (S: tokens, QKV, attention, stream, neurons, next block, output) |
| c9 | Temperature, top-k, top-p | scores to a word (C); generation one word at a time (T, loop) |
| c10 | The two circuits | QK "where to look" vs OV "what to move" (C) |
| c11 | The shape of a real model | where parameters sit (C) |
| c12 | A transformer from scratch, in code | parameter count by line of code (C) |
| **R** | **Reinforcement learning** (6) | |
| r1 | MDPs and the Bellman equation | gridworld value iteration (C) |
| r2 | TD and Q-learning | Q-learning on the same grid (C) |
| r3 | Policy gradients | 200 REINFORCE estimates with/without baseline (C) |
| r4 | Exploration and bandits | ε-greedy vs UCB vs Thompson regret race (C) |
| r5 | Imitation, offline RL, RLHF | BC drift vs DAgger (C); Bradley-Terry reward from pairs (C) |
| r6 | MCTS and test-time compute | MCTS (S: selection, expansion, rollout, backup) |
| **D** | **Training and alignment** (9) | |
| d1 | Pretraining | the micro-model trained live (C) |
| d2 | Scale and compute budget | model vs data at fixed compute (C) |
| d3 | Fine-tuning, LoRA | low-rank update to a real matrix (C) |
| d4 | Instruction tuning, chat template | conversation to template text (DOM; L) |
| d5 | Reward models and PPO | reward model and KL leash (T, loop) |
| d6 | DPO, GRPO, TRPO | five objectives on one policy (C) |
| d7 | Reasoning with checkable rewards | RLVR vs learned reward (C) |
| d8 | Distillation | hard labels vs teacher distribution (C) |
| d9 | Measuring a model | run-to-run variance, one run is not a number (C) |
| **S** | **Systems, compute and data** (6) | |
| s1 | Resource accounting | training cost calculator, 6ND, bytes/param (C) |
| s2 | GPU, kernels, fusion | fused vs unfused bytes on a roofline (T) |
| s3 | Number formats | one value in five formats (C) |
| s4 | Parallelism | DP/FSDP/TP/PP planner with bubble (T+C) |
| s5 | Data: crawl to corpus | filter stages and MinHash dedup (C) |
| s6 | Fitting a scaling law | pick runs, fit, extrapolate (C) |
| **E** | **Making it fit, making it fast** (7) | |
| e1 | Quantisation | a real weight row in 4 bits (C; L) |
| e2 | KV cache and the cost of context | cache bytes vs chat length (C) |
| e3 | Mixture of experts | router, 8 experts, byte budget with eviction (T, loop) |
| e4 | Speculative decoding | drafter guesses, target checks; greedy vs ratio test (C) |
| e5 | Serving several people | 8 users, one weight pass (T, loop) |
| e6 | The roofline | where decode sits (C) |
| e7 | Attention at scale | tiled online softmax, matrix never stored (C) |
| **M** | **Vision and multimodality** (6) | |
| m1 | Convolution | 3×3 kernel over 784 pixels (T); receptive field (T) |
| m2 | Vision transformers | patches to tokens (T) |
| m3 | CLIP / InfoNCE | contrastive batch similarity matrix (C) |
| m4 | Vision-language models | image-token cost in the LM context (C) |
| m5 | Diffusion | two moons noised and denoised (T) |
| m6 | GANs | optimal discriminator in 1-D (C); GAN Lab live (W) |
| **P** | **Building with language models** (6) | |
| p1 | Prompting and ICL | label probabilities under example orderings (C) |
| p2 | Reasoning at test time | self-consistency vote vs verify (C) |
| p3 | Retrieval-augmented generation | 20 sentences ranked by BM25 / dense / hybrid (C) |
| p4 | Agents and tool loops | an agent loop message by message, context growth (T) |
| p5 | Evaluating an application | LLM-judge position and length bias (C) |
| p6 | Safety in deployment | one poisoned page, five defences (C) |
| **G** | **Models you can run** (11) | |
| g1 | Reading a model card | Smiley's catalogue on two axes (C); g11 reuses it |
| g2 | The shared recipe | two models side by side (C); what all share (T, loop) |
| g3 | MoE as built | every way to be sparse (C); three routing functions (C) |
| g4 | Four ways to shrink the cache | conversation cost by model (C) |
| g5 | Hybrid stacks | attention/SSM/linear layer stacks (T, loop) |
| g6 | Depth without parameters | looped stack (T, loop) |
| g7 | Ternary weights | rounded vs trained ternary (C) |
| g8 | Thinking, tools, templates | thinking modes and switches (C) |
| g9 | Drafting, multi-token prediction | EAGLE-style drafter (T, loop) |
| g10 | Adapting to a language | SEA-LION family, measured (C) |
| g11 | Reading the licence | (g1 catalogue coloured by licence) |
| **F** | **Opening a real model** (4) | |
| f1 | Inside the file | GGUF anatomy (T, loop; L) |
| f2 | Reading a model you did not train | logit lens layer by layer (C; L) |
| f3 | Changing without a gradient | steering vector (C) |
| f4 | What a model does not know | reliability diagram, calibration (C) |
| **W** | **Capstone: GNE and WSP** (6) | |
| w1-w6 | neuron map; superposition (T); activation patching; editing on a quant grid; the edit gate (paired z-test); agents in weight space | all (C) except w2 |

## 3. Animation technique

- **Surface:** Canvas 2D for 104 of 107 figures (3 are DOM, none use the SVG path the kit
  supports). DPR capped at 2 (`tutorviz.js:323-357`). CSS keyframes only for the figure "flash"
  when deep-linked (`app.css` `@keyframes tuflash`).
- **Contract** (`tutorviz.js:1-25`, `stage` `:202-484`): `draw(t, state, api)` is a pure function
  of normalised time `t ∈ [0,1]` and state, so scrub, screenshot and reduced motion all work.
  `tick(dt)` drives simulations (9 figures). `measure(w)` lets a figure state its own height.
- **Timing:** one pass = `duration` s (default 6; figures use 5-16), `loop` on 16 figures; autoplay
  only while ≥15 % visible (IntersectionObserver, `:444`), frame `dt` capped at 0.1 s (`:367`).
  Segments: `seg(t,a,b)` renormalises a window (`:38`); `timeline([[name, span]...])` names them
  (`:1039-1055`). Easing `ease` = ease-in-out quad (`:33-35`). Steppers: `steps:[{label, t,
  caption}]`; going to a step tweens `t` over `340 + 220·|Δt|` ms eased (`goStep`, `:418-433`);
  ‹ › without steps nudge t by 0.08. Reduced motion: final frame; steppers open on the **last**
  step.
- **Transport** (`:234-264`): round 27 px play/pause, ‹ › step, scrub range with a tick per step,
  ↺ reset; step chips (numbered pills, active = accent fill) and a per-step caption line below.
  Controls bar under it (`controls`, `:148-200`): range (with mono value readout), seg, select,
  check, text, button.
- **Palette** (`colors()`, `:44-60`; tokens in `ui/css/app.css:3-121`, dark default):
  bg `#101218`, panel `#1b1f2a`, text `#e9ebf2`, muted `#9aa2b8`, accent amber `#ffc838`, blue
  `#6ea8fe`, green `#4ade80`, red `#f87171`, purple `#c084fc`, c6 `#34d399`, c7 orange `#fb923c`,
  c8 `#a3e635`; light and "paragon" themes redefine the same names. Semantics: accent = focus /
  the result; blue positive and orange negative (`signColor`); purple heat ramp with gamma 0.72
  (`heatColor`); green accept / red reject as 1 px stroke over a 20 %-alpha fill; track hue on
  the figure hairline.
- **Typography:** canvas labels 11.5 px system-ui; every number in monospace (`--mono`: SF Mono,
  ui-monospace, Menlo); headline result 17 px bold in accent; figure title 12 px bold uppercase,
  letter-spacing .05em, muted; caption 12.8 px muted; step caption 12.5 px. Shapes: rounded
  rectangles radius 5-6, 1 px borders, current item stroked 1.8 px accent.
- **Standards** (`LEARN-AUTHORING.md`): computed not drawn; reader drives it; motion has meaning
  (scrub must change the picture); fits at 800 px; theme colours only; seeded RNG.

Representative code, `a1-dot` (`tutorlessons.js:129-196`), the term-by-term reveal:

```js
const upto = Math.floor(t * (N + 1)), frac = t * (N + 1) - upto;
for (let i = 0; i < N; i++) {
  const live = i < upto, now = i === upto;
  c.strokeStyle = now ? C.accent : C.border; c.lineWidth = now ? 1.8 : 1;
  roundRect(c, cx, yx - 14, cw - 6, 28, 5); c.fill(); c.stroke();
  if (live || now) {
    c.globalAlpha = now ? frac : 1;            // the product fades in as t crosses its slot
    label(c, n(x[i] * w[i], 2), cx + (cw - 6) / 2, yp, { align: "center", mono: true, color: prod >= 0 ? C.blue : C.c7 });
  }
}
label(c, n(shown, 2), cx0 + 50, ys, { size: 17, weight: 700, mono: true, color: C.accent });
```

## 4. Proposed declarative lesson schema (`nafs-learn/1`)

One JSON file per lesson (`learn/lessons/<id>.json`), plus `learn/course.json` (tracks, paths,
order) and `learn/glossary.json` (`{key: {term, short, body, see[], tab}}`). Both front ends read
the same files from the gateway (`GET /v1/learn/...`); progress is stored by the gateway (one
store, so Web and Desktop agree) with the same keys as Smiley (`seen`, `done`, `quiz`, `ex`).

- **Text:** `body[]` blocks `{"md"}` | `{"h"}` | `{"callout": "note|warn|aside", "md"}` |
  `{"code", "lang"}` | `{"anim": "<id>"}`. Markdown subset: emphasis, code, lists, tables, `$…$` maths, `[[term|w]]`,
  `[[lesson:id|w]]`. GPUI has no KaTeX: pre-render each maths span at build time (to SVG/PNG
  keyed by hash) or keep a Unicode fallback; do not hand-write two maths renderers.
- **Animation:** a scene in virtual units (`view: [w, h]`, scaled to fit, letterboxed), a list of
  `elements` (primitives with an `id` and base props), and `steps[]`. Each step's `set` overrides
  props; the state at step k is base + sets 0..k. Between steps numeric props (x, y, w, h,
  opacity, value, progress) tween with `ease` over `ms`; text and tone switch at the midpoint.
  Timeline: steps play in sequence (`ms` each), `loop` optional; transport = play/pause, ‹ ›,
  scrub, reset, step chips with caption. Reduced motion = last step, as Smiley does.
- **Primitives (6):** `box{x,y,w,h,text,tone,fill}`, `token{x,y,text,tone}` (mono chip, width from
  text), `arrow{from,to|points,tone,dashed,progress}` (from/to are element ids or `[x,y]`),
  `bars{x,y,w,h,values,labels,max,tone}`, `label{x,y,text,size,weight,mono,align,tone}`,
  `highlight{target|rect,tone}` (accent ring with soft fill). Common: `opacity`, `tone` is a
  palette name (`text muted accent blue green red purple c6 c7 c8`), never a hex value.
- **Interaction:** `controls[]` (seg/select/range with discrete `options`) choose a key in
  `variants{"k=v": {set: {...}}}` that is overlaid on the scene. Variants are written by a
  generator script from the real arithmetic (port `tutorlab.js` functions to Python or Rust), so
  "computed, not drawn" still holds. Figures that cannot be precomputed (A3 playground, D1/C8
  live micro-model, A9/M6 wasm, R1/R2 grids) use `{"widget": "<name>", "params": {...}}`, a named
  native component implemented in both front ends (GPUI links `smiley-learn` directly).
- **Assessment:** `quiz[]` (first question marks the lesson done), `exercises[]` with
  `answer: {num, tol?, abs?} | {text: [...]}`. Option order uses Smiley's seeded permutation.

Example: Smiley lesson E4 (`tutorlessons3.js:1436-1460` + `tutorlessons-meta2.js:602-650`), body
text verbatim; the stepper scene is a new illustrative figure (Smiley's `e4-spec` runs the live
micro-model) and the bar values are computed from (1 − α^(k+1))/(1 − α).

```json
{
  "schema": "nafs-learn/1",
  "id": "e4", "track": "e", "title": "Speculative decoding", "mins": 7,
  "blurb": "A small model guesses ahead; the big one checks the guesses in a single pass. Faster, with output that is identical.",
  "keywords": ["speculative decoding", "draft model", "acceptance rate", "lossless"],
  "terms": ["speculative_decoding", "kv_cache"],
  "prereq": ["e2", "e6"],
  "goals": [
    "Compute the expected tokens per target pass as (1 − α^(k+1))/(1 − α).",
    "Work out the net speed-up once the drafter's cost is counted, and find when it loses.",
    "Explain why verification makes the method lossless, and how to check that claim."
  ],
  "body": [
    {"md": "Decoding is slow because each token needs its own full pass over the weights. But a pass can score *several* positions for barely more than one — that is what prefill does. Speculative decoding exploits the asymmetry: let something cheap propose the next few tokens, then have the real model check them all at once."},
    {"anim": "e4-cycle"},
    {"md": "The drafter gets the easy continuations right and is wrong exactly where the real model has something to say. The target keeps the matching prefix and corrects the first mistake, so **the output is exactly what plain decoding would have produced**."},
    {"h": "The arithmetic of the win"},
    {"md": "If the drafter proposes $k$ tokens and the first $a$ match, the target commits $a+1$ tokens for one pass. The speed-up is the average of $a+1$, less whatever the drafter cost. Two things follow:\n- A drafter that is right 80 % of the time at $k=4$ roughly doubles throughput.\n- A drafter that costs a tenth of the target has to be right most of the time to be worth running at all."},
    {"anim": "e4-yield"},
    {"callout": "warn", "md": "Beware a benchmark that reports a speculative speed-up without showing that the outputs match. If the acceptance test is loosened even slightly, the technique stops being lossless and starts being a different, worse model that happens to be quick."}
  ],
  "anims": [
    {
      "id": "e4-cycle", "title": "A cheap model guesses; the real one checks", "view": [760, 250],
      "caption": "One draft-and-verify cycle (illustrative tokens). Four guesses cost one pass of the target; two are kept, the third is corrected, so three tokens are committed.",
      "elements": [
        {"id": "lp", "label": {"x": 20, "y": 28, "text": "prompt", "tone": "muted"}},
        {"id": "p1", "token": {"x": 20, "y": 56, "text": "ana"}},
        {"id": "p2", "token": {"x": 76, "y": 56, "text": "reads"}},
        {"id": "p3", "token": {"x": 146, "y": 56, "text": "the"}},
        {"id": "d1", "token": {"x": 214, "y": 56, "text": "book", "tone": "c6", "opacity": 0}},
        {"id": "d2", "token": {"x": 284, "y": 56, "text": ".", "tone": "c6", "opacity": 0}},
        {"id": "d3", "token": {"x": 318, "y": 56, "text": "bo", "tone": "c6", "opacity": 0}},
        {"id": "d4", "token": {"x": 366, "y": 56, "text": "keeps", "tone": "c6", "opacity": 0}},
        {"id": "fix", "token": {"x": 318, "y": 100, "text": "cy", "tone": "accent", "opacity": 0}},
        {"id": "drafter", "box": {"x": 470, "y": 30, "w": 260, "h": 46, "text": "drafter: cheap, k = 4 guesses", "tone": "c6"}},
        {"id": "target", "box": {"x": 470, "y": 150, "w": 260, "h": 46, "text": "target: one pass scores all 4", "tone": "purple"}},
        {"id": "a1", "arrow": {"from": "drafter", "to": "d4", "tone": "c6", "progress": 0}},
        {"id": "a2", "arrow": {"from": "d4", "to": "target", "tone": "purple", "progress": 0}},
        {"id": "hk", "highlight": {"rect": [208, 40, 104, 32], "tone": "green", "opacity": 0}},
        {"id": "out", "label": {"x": 20, "y": 210, "text": "3 tokens committed for 1 target pass (no drafter: 1)", "size": 15, "weight": 700, "mono": true, "tone": "accent", "opacity": 0}}
      ],
      "steps": [
        {"label": "the drafter guesses", "ms": 900, "caption": "A cheap model proposes the next four tokens, one after another.", "set": {"d1": {"opacity": 1}, "d2": {"opacity": 1}, "d3": {"opacity": 1}, "d4": {"opacity": 1}, "a1": {"progress": 1}}},
        {"label": "one target pass", "ms": 800, "caption": "The target scores all four positions in a single pass, about the cost of one decode step.", "set": {"a2": {"progress": 1}, "target": {"tone": "accent"}}},
        {"label": "keep the matching prefix", "ms": 800, "caption": "The first two guesses agree with the target; the third does not, so everything from it on is dropped.", "set": {"d1": {"tone": "green"}, "d2": {"tone": "green"}, "d3": {"tone": "red"}, "d4": {"opacity": 0.25}, "hk": {"opacity": 1}}},
        {"label": "correct the first mistake", "ms": 800, "caption": "The target's own token replaces the first rejected guess, free, from the same pass.", "set": {"fix": {"opacity": 1}, "d4": {"opacity": 0}}},
        {"label": "commit a + 1", "ms": 700, "caption": "Two accepted plus one correction: three tokens for one pass.", "set": {"out": {"opacity": 1}}}
      ]
    },
    {
      "id": "e4-yield", "title": "Tokens committed per target pass", "view": [760, 230],
      "caption": "Expected tokens per pass, (1 − α^(k+1))/(1 − α), for k = 1…8 drafted tokens. Ideal is k + 1.",
      "generator": "tools/learn/gen_e4.py",
      "controls": [{"key": "alpha", "type": "seg", "label": "acceptance α", "options": ["0.5", "0.8"], "value": "0.8"}],
      "elements": [
        {"id": "yield", "bars": {"x": 60, "y": 20, "w": 660, "h": 160, "max": 9, "tone": "blue", "labels": ["k=1", "k=2", "k=3", "k=4", "k=5", "k=6", "k=7", "k=8"], "values": [0, 0, 0, 0, 0, 0, 0, 0]}},
        {"id": "note", "label": {"x": 60, "y": 212, "text": "", "mono": true, "tone": "text"}}
      ],
      "variants": {
        "alpha=0.5": {"set": {"yield": {"values": [1.5, 1.75, 1.875, 1.9375, 1.96875, 1.984375, 1.9921875, 1.99609375]}, "note": {"text": "α = 0.5: never reaches 2 tokens per pass"}}},
        "alpha=0.8": {"set": {"yield": {"values": [1.8, 2.44, 2.952, 3.3616, 3.68928, 3.951424, 4.1611392, 4.32891136]}, "note": {"text": "α = 0.8: 3.36 tokens per pass at k = 4"}}}
      },
      "steps": [{"label": "fill", "ms": 900, "set": {}}]
    }
  ],
  "takeaways": [
    "A target pass can check several positions for little more than the cost of one, because decode is memory-bound.",
    "With acceptance rate α and k drafted tokens, a pass commits (1 − α^(k+1))/(1 − α) tokens on average.",
    "The drafter's cost comes off the top; a cheap drafter that is often wrong can make decoding slower.",
    "The output is identical to plain decoding — and a speed-up claim is only valid once that is shown."
  ],
  "exercises": [
    {"q": "Each drafted token is accepted independently with probability $\\alpha = 0.8$, and the drafter proposes $k = 4$. How many tokens does one target pass commit, on average? Use $(1-\\alpha^{k+1})/(1-\\alpha)$.", "answer": {"num": 3.3616, "tol": 0.01}, "unit": "tokens", "hint": "0.8⁵ = 0.32768.", "solution": "$(1 - 0.32768)/0.2 = 0.67232/0.2 = 3.36$ tokens per pass."},
    {"q": "Each drafted token costs 0.1 of a target pass. What is the net speed-up over plain decoding?", "answer": {"num": 2.401, "tol": 0.01}, "unit": "×", "hint": "Time per step = 1 target pass + 4 drafts × 0.1.", "solution": "Cost per step $= 1 + 4 \\times 0.1 = 1.4$ target-pass units. Speed-up $= 3.3616/1.4 \\approx 2.40\\times$."},
    {"q": "Now a worse drafter: $\\alpha = 0.5$, $k = 4$, and each draft costs 0.25 of a target pass. What is the net speed-up?", "answer": {"num": 0.96875, "tol": 0.01}, "unit": "×", "hint": "Expected tokens (1 − 0.5⁵)/0.5; cost 1 + 4 × 0.25.", "solution": "Tokens per pass $= (1 - 0.03125)/0.5 = 1.9375$. Cost $= 2$. Speed-up $= 0.969$ — slower than not speculating at all."}
  ],
  "quiz": [
    {"q": "Why is speculative decoding described as lossless?", "options": [
      {"label": "The target model verifies every drafted token and corrects the first mismatch, so the result is what it would have produced anyway", "right": true, "why": "The drafter only ever saves work; it never decides anything. That is what must be demonstrated by comparing outputs token for token before any speed claim is made."},
      {"label": "Because the drafter is trained on the target's outputs", "why": "It may be, and that would raise the acceptance rate — but it is not what makes the method lossless."},
      {"label": "Because both models have the same vocabulary", "why": "A shared vocabulary is a practical requirement, not the reason the output is unchanged."}]},
    {"q": "With sampling at temperature above zero, how can speculative decoding still produce exactly the target's distribution?", "options": [
      {"label": "Accept each draft with probability min(1, p/q) and, on rejection, resample from the normalised leftover max(0, p − q)", "right": true, "why": "This rejection scheme makes every committed token distributed exactly as the target would sample it, whatever the drafter proposes."},
      {"label": "Run the drafter at temperature zero", "why": "The drafter's temperature affects acceptance, not correctness; correctness comes from the accept/resample rule."},
      {"label": "It cannot; speculative decoding is only lossless for greedy decoding", "why": "Leviathan et al. and Chen et al. both give the exact sampling version."}]}
  ],
  "readings": [
    {"title": "Fast Inference from Transformers via Speculative Decoding", "who": "Leviathan, Kalman and Matias", "year": 2023, "url": "https://arxiv.org/abs/2211.17192", "why": "The method, the (1 − α^(k+1))/(1 − α) analysis and the exact sampling rule."},
    {"title": "Accelerating Large Language Model Decoding with Speculative Sampling", "who": "Chen et al.", "year": 2023, "url": "https://arxiv.org/abs/2302.01318", "why": "The same idea found independently, measured on a 70B model."},
    {"title": "EAGLE: Speculative Sampling Requires Rethinking Feature Uncertainty", "who": "Li et al.", "year": 2024, "url": "https://arxiv.org/abs/2401.15077", "why": "Drafting from the target's own features: higher acceptance at lower cost."}
  ],
  "source": {"from": "smiley@60cb890", "files": ["ui/js/tutorlessons3.js", "ui/js/tutorlessons-meta2.js"]}
}
```

Changes from Smiley: the "Smiley does this with DSpark…" note is dropped (replace with a
Nafs-Aql note citing our own measurement, see `docs/research/deepinfer_assessment.md` and the
EAGLE-3 result); `stanford` is kept optional (`concordance`); `terms` and `prereq` are additions.

## 5. What to port

**Port verbatim (text, quizzes, problems; figure via tier noted in §4) — 52 lessons:**
a1, a2, a4, a5, a6, a7, a8, b1, b2, b3, b4, b5, c1-c12, r1-r6, d1-d9, s1-s6, e1, e2, e3, e4, e6,
e7, f4. Steppers a4, a5, c2, c3, c6, r6 and the looped timelines (a1, a2-act, c1, c9-gen, d5, e3)
become tier 1 scenes; c8 and d1 need the micro-model widget, r1/r2 a grid widget; the rest are
tier 2 variants.

**Port with edits (Smiley notes rewritten for Nafs-Aql) — 11:** e5 (serving: Nafs-Aql also runs
Smiley Core, keep the mechanism, re-measure), p1-p6 (application track; P3 and P4 lead into the
new Duo lessons), f1 (GGUF anatomy; drop Explore), g4, g8, g9 (cache shrinking, thinking
modes, drafters: generic, but retarget the catalogue to our Qwen models).

**Optional / later — 10:** a3 (playground widget), a9 and m6 (link `smiley-learn` natively),
m1-m5 (vision; Nafs-Aql ships no VLM today), f2, f3 (need a live model op).

**Skip or replace — 14:** g1, g2, g3, g5, g6, g7, g10, g11 (Smiley's model catalogue,
`tutor-models.json`), w1-w6 (GNE and Weight Space Programming are Smiley instruments; W5's
paired-gate statistics can be reused inside the new measurement lesson). Every `live:` button
(9 figures) is dropped unless the gateway grows an equivalent op.

**New track "N": the Semantic Duo (12 lessons).** Each has a tier-1 scene using the six
primitives; numbers come from our own measurements or a generator, never typed in.

| id | lesson | outline | animation idea |
|---|---|---|---|
| n1 | Two systems: fast and deliberate | S1 small/fast, S2 large/slow; latency, tokens/s and accuracy trade-off; why not always S2 | two lanes, one question enters both; token chips stream at measured rates; accuracy bars appear at the end |
| n2 | Confidence you can trust: calibration | reliability diagram, ECE, why raw logprob confidence is over-confident (builds on f4) | answers drop into 10 bins as tokens; bars grow to accuracy; gap to the diagonal highlighted |
| n3 | The calibrated gate and its certificate | threshold on a calibrated score; risk-coverage; a certificate = an upper bound on error among accepted answers at a stated confidence | sorted score bars; a threshold line slides; accepted set turns green; bound label updates per variant |
| n4 | Escalation and hand-off | what S1 passes to S2 (question, draft, retrieved context, reason); E[T] = T1 + T_gate + p_esc·T2 | a packet box travels S1 → gate → S2; a latency timeline fills; variants for p_esc |
| n5 | Speculative decoding in the Duo | draft/verify, acceptance, when drafting loses on 4 CPU cores (our EAGLE-3/DSpark results) | e4-cycle scene with the Duo models; bars of measured vs predicted speed-up |
| n6 | KV cache, prefix cache and shadow prefill | cache per token, prefix reuse across turns, ShadowPrefill between turns (switch 36.6 s → 2.0 s, Phase 30) | KV blocks fill per token; a shared prefix block is reused; a shadow slot pre-fills while the user types |
| n7 | Graph + vector retrieval | chunking, BM25 vs dense, fusion (RRF), graph expansion, what retrieval cannot fix (builds on p3) | query token on a 2-D map; top-k chunks highlighted; arrows expand to graph neighbours; fused ranked bars |
| n8 | An ontology that governs the graph | typed entities and relations, domain/range checks, why it raised F1 0.18 → 0.68 (Phase 41) | extracted triples as box-arrow-box; invalid ones turn red and fade; graph settles |
| n9 | The reasoning cache | key by question meaning, similarity threshold, verified-only writes, staleness | new question token near cached boxes; hit path short-circuits S2; miss path goes to S2 and writes back |
| n10 | The harness and the verifier | generate → run tests in a sandbox → patch → retry guard; verifier exit for code (P7-T11) | a loop of four boxes; a red test bar turns green after one patch; retry counter label |
| n11 | Memory | recall memory, memory files with undo, support check before use | conversation tokens; a fact box is written to memory; later recalled with a support highlight |
| n12 | Measuring the Duo honestly | interleaved A/B, paired differences, noise on a shared 4-core machine (reuses w5/d9 ideas) | paired dots per item; difference bars; confidence interval crosses or clears zero per variant |

## 6. Licence and ownership

- The Smiley repository has **no LICENSE file** (none at the root or in `smiley/`); the README
  states "Apache-2.0" (`README.md:1174-1181`) and "A ParagonCorp · ParaTech R&D project". The
  `smiley-learn` crate declares `license = "Apache-2.0"` in `Cargo.toml` and has its own
  `NOTICE`. Author of every commit read is the same owner as Nafs-Aql (Risman Adnan). Nafs-Aql
  is Apache-2.0 (Dirac R&D Team); its `NOTICE` already credits Smiley Core (ParagonCorp).
- Action: ask the owner to add a LICENSE file to Smiley (or confirm Apache-2.0 in writing), then
  record "Smiley Learn course content and smiley-learn crate (ParagonCorp), Apache-2.0" in
  `NOTICE` and keep `source` in each ported lesson file.
- Third-party debts inside the course: GAN Lab (Apache-2.0, M6 port), UCI digits (CC BY 4.0,
  A9), KaTeX (MIT, vendored), d3 modules in `tutorkit.js` (ISC/BSD-3). Ideas only, no code, from
  Deeper Playground (Apache-2.0), Dodrio and Transformer Explainer (MIT), D2L syllabus (CC BY-SA
  4.0). Stanford courses are named only as a concordance; nothing of theirs is reproduced, and
  the port must keep it that way.
