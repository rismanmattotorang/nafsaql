# Learn content schema `nafs-learn/1`

The Learn module (Phase 43) is data: one directory, `learn/`, read by the gateway and drawn by two front ends (the
Web page `rust/crates/nafs-web/assets/learn.js` and the GPUI desktop app). This document is the contract both
renderers implement. `scripts/learn_check.py` enforces every rule marked **(checked)**. Where the two front ends could
disagree (option order, tween timing, answer parsing), the rule here is normative and the Web page is the reference
implementation.

```
learn/
  course.json              tracks in order, each with its lesson ids
  glossary.json            terms, keyed
  lessons/<id>.json        one lesson per file
  figures/<anim-id>/<n>.webp   captured frames of ported Smiley figures (n = 0, 1, ...; variants v<k>-<n>.webp)
```

Gateway routes (served from `NAFS_LEARN_DIR`, default `./learn`):

| route | returns |
|---|---|
| `GET /v1/learn/course` | `course.json` |
| `GET /v1/learn/lessons/{id}` | `lessons/{id}.json` |
| `GET /v1/learn/glossary` | `glossary.json` |
| `GET /learn/figures/{anim}/{file}` | the WebP (`image/webp`) |
| `GET /v1/learn/progress` | `{ "<lesson id>": Progress, ... }` |
| `PUT /v1/learn/progress/{id}` | body `Progress`, answers 204 |

All JSON is UTF-8. Unknown fields must be ignored by renderers (forward compatibility); `schema` is always
`"nafs-learn/1"` **(checked)**.

## 1. `course.json`

```json
{
  "schema": "nafs-learn/1",
  "title": "How a language model works",
  "blurb": "…",
  "tracks": [
    { "id": "a", "title": "Foundations", "sub": "What a neural network is, and how it learns",
      "blurb": "…", "tone": "blue", "lessons": ["a1", "a2", "a4"] }
  ],
  "paths": [ { "id": "builder", "title": "Build one", "who": "…", "tracks": ["a", "b", "c"] } ],
  "source": { "from": "smiley@<commit>", "note": "…" }
}
```

| field | type | rule |
|---|---|---|
| `tracks[]` | array | reading order of the course; lesson order = track order, then the order in `lessons` |
| `tracks[].id` | string | one lower-case letter; equals each listed lesson's `track` **(checked)** |
| `tracks[].tone` | palette name | the track's hue (rail dot, card hairline, figure hairline) **(checked)** |
| `tracks[].lessons` | string[] | each id has a file in `lessons/` **(checked)**; every lesson file is listed exactly once **(checked)** |
| `paths[]` | optional | suggested subsets; `tracks` must name existing tracks **(checked)** |

"Previous" and "next" in the reader follow the flattened order across tracks.

`GET /v1/learn/course` also returns `index`: `{ "<lesson id>": {title, mins, blurb, track, keywords, terms, prereq} }`,
added by the gateway from the lesson files (it is not stored in `course.json`). Front ends draw the course map and
the lesson search from this one response and fetch a lesson file only when it is opened.

## 2. Lesson file

```json
{
  "schema": "nafs-learn/1",
  "id": "e4", "track": "e", "title": "Speculative decoding", "mins": 7,
  "blurb": "…", "keywords": ["…"], "terms": ["kv_cache"], "prereq": ["e2"],
  "concordance": [ { "course": "CS336", "lec": "Inference" } ],
  "goals": ["…"],
  "body": [ … blocks … ],
  "anims": [ … figures … ],
  "takeaways": ["…"],
  "exercises": [ … ],
  "quiz": [ … ],
  "readings": [ … ],
  "source": { "from": "smiley@60cb890e…", "files": ["ui/js/tutorlessons3.js"], "edited": "…" }
}
```

| field | type | rule |
|---|---|---|
| `id` | string | `<track><n>`, equals the file name **(checked)** |
| `mins` | integer | reading time, 3-20 |
| `terms` | string[] | keys of `glossary.json` **(checked)**; shown as chips in the header |
| `prereq` | string[] | lesson ids **(checked)**; shown as "builds on" links |
| `concordance` | optional | `{course, lec}` rows, shown as plain text only |
| `goals`, `takeaways` | string[] | inline markdown; at least 2 goals and 3 takeaways **(checked)** |
| `body` | Block[] | see §3; at least one `anim` block **(checked)** |
| `anims` | Figure[] | every `anim` block refers to one of these by id, and every figure is referenced **(checked)** |
| `exercises` | Exercise[] | §6 |
| `quiz` | Question[] | §6; at least one **(checked)** |
| `readings` | Reading[] | `{title, who, year, url?, why}`; `url` is http(s) when present **(checked)** |
| `source` | object | ported lessons: `from` = `"smiley@<full commit>"`, `files` = Smiley source files, `edited` = what was changed (absent when verbatim). New lessons: `{"from": "nafs-aql", "grounding": ["docs/decisions/…"]}` |

## 3. Body blocks and markdown

| block | meaning |
|---|---|
| `{"md": "…"}` | a markdown paragraph group |
| `{"h": "…"}` | a sub-heading (plain text) |
| `{"callout": "note" \| "warn" \| "aside", "md": "…", "label"?: "…"}` | a boxed aside |
| `{"code": "…", "lang": "rust"}` | a code block, verbatim |
| `{"anim": "<figure id>"}` | place a figure here |

Markdown subset (both front ends): paragraphs, `**bold**`, `*italic*`, `` `code` ``, `-`/`1.` lists, pipe tables,
`$inline$` and `$$display$$` TeX, links `[text](https://…)`, and two course notations:

- `[[term_key|words]]`: `words` linked to the glossary entry `term_key` (a popover) **(checked: key exists)**.
- `[[lesson:id|words]]`: a link to another lesson **(checked: lesson exists)**.

Goals, takeaways, quiz labels and `why`, hints and solutions are inline markdown (no block structure). Display
maths: the Web page uses `render.js` (MathML). GPUI has no TeX engine: pre-render maths spans at build time keyed by
hash, or show the TeX source in monospace; do not write a second TeX renderer.

## 4. Figures (`anims[]`)

Every figure has `id` (unique in the course, `<lesson>-<name>`) **(checked)**, `kind`, `title` (shown upper-case,
small, muted) and `caption` (inline markdown, under the transport). Two kinds:

### 4.1 `"kind": "frames"`: captured frame sequences

Used for the ported Smiley figures. The pictures are Smiley's own canvas code, rendered by
`tools/learn/capture_figures.py` in headless Chrome (light theme, 2x density, 720 CSS px wide) and saved as WebP.

```json
{
  "id": "a4-backprop", "kind": "frames", "title": "Backpropagation, with numbers", "caption": "…",
  "size": [720, 300], "mode": "steps", "loop": false, "ms": 1800,
  "frames": [ { "src": "a4-backprop/0.webp", "label": "forward", "caption": "…" } ],
  "variants": { "label": "learning rate", "default": "0.35", "options": [
      { "key": "lr=0.3", "label": "learning rate 0.3", "frames": [ { "src": "a4-descent/v1-0.webp", "label": "…" } ] } ] }
}
```

| field | rule |
|---|---|
| `note` | optional inline markdown shown in a small box under the caption (both kinds of figure) |
| `size` | `[w, h]` CSS px of every frame (the image is 2x that); the player reserves this aspect ratio |
| `mode` | `"steps"` (Smiley stepper: each frame is a named step), `"time"` (keyframes of a timeline) or `"still"` (one frame, possibly with variants) |
| `frames[].src` | path under `learn/figures/`; the file exists **(checked)** |
| `frames[].label` | short chip text; `caption` optional, shown under the transport when that frame is current |
| `frames[].ms` | optional dwell for this frame; default the figure's `ms` (default 1600) |
| `loop` | when true, playback wraps from the last frame to the first |
| `variants` | optional. The default view is `frames`; `options[]` are alternative control settings, each with its own `frames`. A segmented control labelled `variants.label` lists `variants.default` (the label of the default setting, "as shown" when absent) followed by each option's `label` |

**Frame player semantics.** State = (variant, frame index `i`, playing). Transport: play/pause, back (`i-1`),
forward (`i+1`), a scrub range over `[0, n-1]` with integer stops and a tick per frame, reset (`i = 0`), and frame
chips (numbered pills; the current one is filled with the accent). Playing advances `i` after the current frame's
dwell; at the end it stops unless `loop`. Changing frame cross-fades the two images over **300 ms** (the outgoing
image's opacity 1 → 0 while the incoming 0 → 1, both eased with §5's `ease`). Changing variant cross-fades to that
variant's frame `min(i, n'-1)`. A figure with one frame shows no transport, only the variant control (if any).
**Reduced motion** (OS setting): no autoplay, no cross-fade, open on the last frame. Autoplay is on for `mode:"time"`
figures when at least 15 % of the figure is on screen; `steps` figures open on frame 0 and wait for the reader.
Dark theme: the frames were captured on a white panel, so the player shows them on a light panel with rounded
corners (no colour inversion).

### 4.2 `"kind": "scene"`: declarative scenes

Used for new lessons (Track N) and any figure written by hand. Drawn in SVG (Web) or the GPUI canvas.

```json
{
  "id": "n4-handoff", "kind": "scene", "title": "…", "caption": "…",
  "view": [760, 260], "loop": false, "autoplay": true, "hold": 900,
  "elements": [ { "id": "q", "token": { "x": 20, "y": 40, "text": "question" } } ],
  "steps": [ { "label": "draft", "ms": 700, "caption": "…", "set": { "q": { "tone": "accent" } } } ],
  "controls": [ { "key": "p", "type": "seg", "label": "escalation share", "options": ["0.1", "0.3"], "value": "0.1" } ],
  "variants": { "p=0.1": { "set": { … } }, "p=0.3": { "set": { … } } }
}
```

**Coordinates.** `view: [w, h]` are virtual units. The scene is scaled uniformly to the available width (max
1 unit = 1 CSS px at 760 wide, never upscaled beyond 1.25) and letterboxed; all sizes (font sizes included) are in
virtual units. Origin top-left, y down.

**Elements.** `{"id": "<unique in the figure>", "<primitive>": {props}}` **(checked: unique ids, one primitive)**.
Common props: `opacity` (0-1, default 1), `tone` (palette name, default per primitive). Draw order = array order.

| primitive | props (defaults) | drawing |
|---|---|---|
| `box` | `x, y, w, h`, `text` (""), `sub` (""), `tone` ("muted"), `fill` ("soft": tone at 14 % alpha; "solid": tone, text in panel colour; "none"), `r` (6), `size` (13) | rounded rect, 1 px stroke in tone (1.8 px when tone is `accent`); `text` centred (weight 600, colour `text`, or the panel colour when solid); `sub` under it at 0.82×size in `muted` |
| `token` | `x, y`, `text`, `tone` ("text"), `w` (auto), `h` (26), `size` (13) | a mono chip: width = `w` or `text.length × 0.62 × size + 16`; panel2 fill at 100 %, 1 px stroke in tone, text in tone; when tone ≠ text the fill is tone at 14 % |
| `arrow` | `from`, `to` (element id or `[x, y]`), or `points` (`[[x,y],…]`); `tone` ("muted"), `dashed` (false), `progress` (1), `label` (""), `width` (1.5), `head` (true) | from/to ids resolve to the element's rectangle; the segment runs centre to centre, clipped to each rectangle's edge plus 4 units; drawn up to `progress` of its length, arrowhead (7 units) at the drawn end when `progress` > 0; `label` at the midpoint, 11 units, muted, offset 8 up |
| `bars` | `x, y, w, h`, `values` (number[]), `labels` ([]), `max` (max of values, min 1e-9), `tone` ("blue"), `tones` (per-bar override, null = tone), `orient` ("v"), `format` (decimals, 2), `showValues` (true), `ref` (null: `{value, label, tone}` draws a dashed reference line) | equal slots with 22 % gap; a bar is a rect of `value/max` of the extent, radius 3, tone at 85 %; value printed above (v) or right (h) in mono 11; labels under (v) or left (h) in muted 11 |
| `label` | `x, y`, `text`, `size` (12), `weight` (400), `mono` (false), `align` ("left": left/center/right), `tone` ("text") | one line of text, baseline at `y` + 0.35×size (so `y` is the visual middle) |
| `highlight` | `target` (element id) or `rect` (`[x,y,w,h]`), `tone` ("accent"), `pad` (6) | rounded rect (r 8) around the target's rectangle grown by `pad`; 1.8 px stroke in tone, fill tone at 12 % |

Element rectangles (for arrows and highlights): box = its rect; token = its chip; label = text extent estimated as
`text.length × 0.55 × size` wide, `size` tall, positioned by `align`; bars = its rect; highlight = its rect.

**Palette.** `tone` is one of `text muted accent blue green red purple c6 c7 c8` **(checked)**, never a colour value.
Values follow Smiley's tokens so captured frames and scenes match:

| tone | light | dark |
|---|---|---|
| text | `#1c202b` | `#e9ebf2` |
| muted | `#5d6577` | `#9aa2b8` |
| accent | `#eaa800` | `#ffc838` |
| blue | `#2a65de` | `#6ea8fe` |
| green | `#0f6e2e` | `#4ade80` |
| red | `#b8302f` | `#f87171` |
| purple | `#8b3fd6` | `#c084fc` |
| c6 | `#0d9478` | `#34d399` |
| c7 | `#d97116` | `#fb923c` |
| c8 | `#6f9a12` | `#a3e635` |

Panel `#ffffff` / `#1b1f2a`, panel2 `#f1f3f7` / `#222736`, border `#d9dde6` / `#2b3140`. Semantics: accent = the
focus or the result; green accepted, red rejected; blue positive, c7 negative; purple attention/heat.

**Steps and state.** `steps[k] = {label, caption?, ms?, hold?, set}`; `set` maps element id → props to override
**(checked: ids exist, props valid for the primitive)**. The scene state is

- `S(-1)` = the base props of every element;
- `S(k)` = `S(k-1)` with `steps[k].set` applied (a shallow merge per element).

**Timeline.** Step k occupies `ms_k + hold_k` milliseconds (`ms` default 700, `hold` default the figure's `hold`,
default 900). During its first `ms_k` the picture tweens from `S(k-1)` to `S(k)`; during the hold it shows `S(k)`.
The scrub covers `[0, Σ(ms+hold)]`; a step chip seeks to the end of that step's tween; ‹ › go to the previous/next
step's end (‹ from the first step goes to 0); the caption shown is that of the last step whose tween has ended (none
before the first). A chip or ‹ › moves the timeline position itself with Smiley's `goStep` tween: over
`340 + 220·|Δt|/T` ms, eased with `ease` (a jump under reduced motion); the scrub jumps. Total time starts at 0 = `S(-1)`.

**Tweens.** With `u` = elapsed / `ms_k` clamped to [0,1] and `e = ease(u)`, where

    ease(u) = u < 0.5 ? 2u² : 1 − (−2u + 2)² / 2        (Smiley's ease-in-out quad)

numeric props (`x y w h r size opacity progress max pad width value` and each entry of `values` when both arrays
have equal length; `rect` entry-wise) are `a + (b − a)·e`. Everything else (`text`, `tone`, `tones`, `fill`, `from`,
`to`, `labels`, `dashed`, `points`, `target`, arrays of unequal length) switches at `u = 0.5`. Arrows attached to
elements follow those elements' tweened rectangles every frame. A step that does not mention an element leaves it
unchanged.

**Transport** (same as the frame player): play/pause (round, 27 px), ‹ ›, scrub, reset, step chips, step caption.
`autoplay` (default true) starts playback the first time 15 % of the figure is visible; `loop` (default false)
restarts from 0 after the last hold. Playback pauses when the figure leaves the screen. **Reduced motion**: no
autoplay, step changes jump (no tween), and the figure opens on the **last** step.

**Controls and variants.** Optional. `controls[]` = `{key, type: "seg" | "select", label, options: string[], value}`.
The current variant key is the controls joined in declaration order: `"k1=v1"` or `"k1=v1&k2=v2"`. `variants[key].set`
is overlaid on top of the timeline state (after all step sets) **(checked: every combination has a variant, ids
exist)**. Changing a control tweens from the old overlay to the new over 500 ms with `ease`, whatever the timeline
position.

## 5. Common timing constants

| constant | value |
|---|---|
| ease | ease-in-out quad (above) |
| scene step tween | `ms`, default 700 |
| scene hold | `hold`, default 900 |
| variant change | 500 ms |
| frame dwell | `ms`, default 1600 |
| frame cross-fade | 300 ms |
| autoplay visibility threshold | 15 % |

## 6. Assessment

**Exercise**: `{q, answer, unit?, hint?, solution}` where `answer` is `{"num": x, "tol"?: rel, "abs"?: a}` or
`{"text": ["accepted", "answers"]}` **(checked: exactly one form, num finite, text non-empty)**.

- Numbers: the reader's input is trimmed, commas and spaces removed, then matched as
  `^[-+]?\d*\.?\d+(e[-+]?\d+)?([kmgtb%]?)$` (case-insensitive); suffix multipliers k 1e3, m 1e6, g/b 1e9, t 1e12, %
  1. Correct when `|x − num| ≤ max(|num|·tol, abs)`, `tol` default 0.02, `abs` default 1e-9.
- Text: case-folded, whitespace-collapsed exact match against any entry.

**Question**: `{q, options: [{label, right?: true, why}]}` with exactly one `right` **(checked)** and a `why` on
every option **(checked)**. Options are written right-first; they are shown in a seeded order, reproduced
bit-for-bit from Smiley (`tutor.js` `order`):

```
order(seed = "<lesson id>#<question index>", n):
  h = 2166136261 (u32)
  for each UTF-16 code unit c of seed: h ^= c; h = h * 16777619 (mod 2^32)
  ix = [0, 1, …, n-1]
  for i = n-1 down to 1:
    h ^= h << 13; h ^= h >>> 17; h ^= h << 5      (32-bit, >>> logical)
    j = h mod (i + 1)                              (h as unsigned)
    swap ix[i], ix[j]
  return ix                                         (ix[p] = option shown at position p)
```

Picking an option reveals its `why` ("Yes." / "Not quite."), marks the pick, and marks the right option.

## 7. Progress

```json
{ "seen": true, "done": false, "quiz": { "0": 2 }, "ex": { "1": true }, "updated_at": "2026-12-20T10:00:00Z" }
```

`quiz` maps question index (string) → picked option index (index into `options` as written, not as shown);
`ex` maps exercise index → solved. Opening a lesson sets `seen`. `done` becomes true when the first question is
answered right, when every question is answered right, when the reader reaches the end of the lesson, or by the
"Mark as read" button (which toggles it). Each change is written with one `PUT /v1/learn/progress/{id}` carrying the
whole object; the client sets `updated_at`. Nothing is gated.

## 8. Glossary

```json
{ "schema": "nafs-learn/1",
  "terms": { "kv_cache": { "term": "KV cache", "short": "…", "body": "…", "see": ["prefill"], "tab": "course", "lesson": "e2" } } }
```

`see` names other keys **(checked)**; `lesson` (optional) is the lesson that teaches the term **(checked)**. The
popover shows `term`, `short`, `body` (inline markdown), the `see` chips and an "Open lesson" link.
