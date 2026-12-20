# Nafs-Aql 0.3.0

Released 2026-12-20 from `main`. A research preview, as 0.2.0 was. This release adds a native desktop app with the
same features as the Web app, a course on how the Semantic Duo works (Learn) in both, and installers for macOS and
Windows. Phases 42 to 45; the brief is `docs/prompts/DESKTOP_LEARN_ENGINE_RELEASE_PROMPT.md`.

## What is new

**A desktop app, drawn by GPUI.** `desktop/` is a native client written with GPUI, the GPU-drawn Rust UI framework
from the Zed editor (Metal on macOS, Direct3D 11 on Windows), pinned at `b3503fc`. It is not a webview: Tauri, the
shell OpenBot uses, embeds the system's browser engine, and this app draws every pixel itself. It talks only to a
Nafs-Aql gateway on the same machine (or one named in Settings), and an installed app starts its own gateway and
models when none is running. No cloud model, no provider key, no telemetry. Why GPUI and what it lacks:
`docs/research/gpui_assessment.md`; the specification: `docs/spec/desktop_gpui_spec.md`.

**What OpenBot's chat taught us, on the local Semantic Duo.** OpenBot (CopilotKit) was read for its chat and desktop
ideas (`docs/research/openbot_assessment.md`). The ones that fit a local, two-model assistant are in both apps: a
message queue that sends one question at a time while an answer streams, a stop button, slash commands (`/quick`,
`/thorough`, `/auto`, `/compare`, `/kb`, `/remember`, `/new`, `/help`) and `@` for a knowledge base, files attached to
one question, an answer check you can set (a reference value, tests, or a format), pinned chats and a search across
every chat, a command palette (Ctrl/Cmd + K), and labels on every answer (*Checked*, *Cross-checked*, *Not sure*).
Its cloud bots, provider keys and remote tools were left out: nothing leaves the machine.

**The same features on the Web and the desktop, tested.** `docs/spec/ui_parity.md` lists every feature against both
apps. Two tours drive the real apps through the same named steps against a live gateway (the desktop through its own
test hooks and an offscreen render of the window, the Web through headless Chrome), and `scripts/ui_parity_check.py`
puts them side by side: 37 of 37 steps pass on both (`docs/research/ui_parity_run.md`). The tours found
and fixed, among others: `/quick <question>` on the desktop dropped the question; the desktop's Files search could not
stay inside a folder; a desktop crash at start on a key binding GPUI could not parse.

**Learn: how the Semantic Duo works, in 75 lessons.** A course in eleven tracks, from a dot product to the gate that
decides when the careful model is worth the wait, ported in structure from Smiley Learn and rewritten around Nafs-Aql
(`docs/research/smiley_learn_assessment.md`, schema `docs/spec/learn_schema.md`). It has 101 figures: 78 sequences of
captured frames and 23 declarative scenes that are drawn and tweened live (boxes, tokens, arrows, bars, labels and
highlights, eased between steps, with settings you can change), 157 glossary terms, exercises checked by number and
tolerance, a quiz per lesson, and progress kept by the gateway, so a lesson started on the Web continues on the
desktop. `scripts/learn_check.py` checks every lesson, link and figure.

**Every animation checked on both apps.** `scripts/learn_anim_check.mjs` evaluates each scene in the Web player and in
the desktop player at the same 2,013 instants (every step's start and end, inside every tween on both sides of its
halfway switch, inside every hold, past the end) and every setting: **23 of 23 scenes agree to 10⁻⁶**. It found two
faults, both fixed: the Web switched a property a step adds (a colour) at the start of its tween instead of halfway,
as the specification says; the desktop rebuilt every earlier step on every frame, 264 µs a frame, now 38.5 µs
(the Web: 52.5 µs including its SVG). The desktop also now decodes captured frames ahead of time (they drew blank mid
animation), resumes a figure scrolled back into view, never jumps more than 100 ms on a late frame, and does not redraw
while a captured frame is simply on screen; the Web no longer rebuilds a scene's SVG while it holds. Frame data: 311
frames, 9.4 MB, none over 69 KB. Drawing the whole lesson while a scene moves: a median of 5.3 ms, 95th percentile 6.2 ms on the desktop (release build), inside a 16.7 ms frame.

**Models from Hugging Face (Settings, Web and desktop).** Suggested files for the quick model (System 1) and the
reasoning model (System 2) from a generated catalogue (`config/models.catalog.json`, 14 files, sizes and SHA-256 from the
Hugging Face API), a search of Hugging Face for models a processor can carry, and downloads that resume, run one at a
time and are checked against the published SHA-256 and the file's own GGUF header before they are kept. Each file shows
which engine can run it: Smiley Core (architectures llama, qwen2, qwen3; F32, F16, Q5_0, Q8_0, Q4_K, Q6_K) or Peregrine
(more architectures and formats). Before a download the answer comes from the repository's architecture and the file
name; after it, from the header, and is exact. Choosing a file writes `models/selection.json`, which
`scripts/serve_smiley.sh`, `scripts/serve_peregrine.sh` and the desktop launcher read at the next start. Both tours
download a real 640 MB model, check it and remove it.

**Installers.** `scripts/package_desktop_macos.sh` builds `Nafs-Aql.app` (the app, the gateway, the engine server and
the course) and a `.dmg`; the `desktop` CI workflow builds it on macOS and an NSIS installer on Windows, and attaches
both to a release. The app has a new icon from the logo, the two rings linked, set in the bundle, embedded in the
Windows executable, and set at run time so the Dock shows it even when the app runs outside its bundle.

**Gateway.** Chats can be pinned and searched (`GET /v1/conversations?q=`), Learn has five routes (`/v1/learn/*`), and
Models from Hugging Face have nine routes (`/v1/models/*`), and the API contract is 1.11.0.

## Measured, and not on by default (Phase 44, decision 032)

- **A per-question fusion weight** for search by words and by meaning: better when fitted on all three question sets,
  no better on a set held out (reworded questions, MRR 0.160 → 0.138). Built (`fusion = "adaptive"`), off.
- **A filter for repeated sentences** in the knowledge prompt: it misses most repeats, because the two copies are cut
  into sentences differently. Off.
- **Suffix speculation in Smiley Core's serving engine**: built, tested and still off. The engine test shows a user served alone gets exactly the same tokens with it, greedy and sampled. One A/B round on Qwen3-1.7B (14 prompts, one order only, **shared machine**, load average 27 to 37): all 14 answers identical, decode speed ×1.56 on code (3 prompts), ×1.16 on knowledge prompts (6), ×1.26 on extraction (1) and ×1.31 on open writing (4); drafted tokens accepted 60 % overall. The rule for switching it on needs interleaved rounds (A B, then B A) on a quiet machine and no loss on open prompts, so it stays off until that run (`scripts/spec_ab_phase44.py`, `benchmarks/phase44/spec_ab_s1.json`).

## Upgrading

Nothing to migrate. The memory store adds a `pinned` column and a `learn_progress` table on first start. The course
ships in `learn/`; an installed app finds it beside its binaries.

## Known limits

- The Windows installer is built and tested by CI only; the reference machine is a Mac.
- GPUI renders on the GPU; on a machine with no working GPU driver the desktop app does not start (the Web app does).
- Everything in "Status" in the README still holds: questions worded differently from the document are found in the
  first eight passages a quarter of the time.
