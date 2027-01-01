# Phases 42-45: GPUI desktop client, Learn module, engine and RAG upgrade, release 0.3.0

Revised from the owner's request of 2026-12-20. The original asked for several things in one
paragraph. This version splits them into phases, adds a "done when" check to each, and sets the
rules that every earlier phase followed (measure, record, do not claim what was not tested).

## Ground rules (apply to every phase)

1. **Local only.** Every feature works with the local Semantic Duo: System 1 (fast) and System 2
   (deliberate) served by Smiley Core / Peregrine through `nafs-gateway`. Do not add a cloud LLM
   path, an API-key field for a cloud provider, or a telemetry call.
2. **One product, two front ends.** The Web UI (`rust/crates/nafs-web`) and the new Desktop UI
   both talk to the same gateway API. A feature added to one is added to the other in the same
   phase. A parity matrix (`docs/spec/ui_parity.md`) lists every feature and its state in both.
3. **Read before porting.** Clone the reference repositories into `third_party/` (git-ignored),
   record the commit and licence, and cite file paths for every idea taken. Port ideas and small
   pieces of code only where the licence allows it (record it in `NOTICE`).
4. **Measure, then claim.** Every performance or accuracy change is an A/B against the current
   default on the reference Mac (Intel i3-8100, 4 cores, no discrete GPU, shared machine: record
   the load). Keep a change only if it wins; write negatives down too.
5. **Honest limits.** What cannot be built or tested on this Mac (for example a Windows build) is
   built in CI and the README says so.

## Phase 42: Desktop UI on GPUI, with OpenBot-level chat UX

Research (outputs in `docs/research/`):
- `gpui_assessment.md`: review `zed-industries/gpui` (crate layout, platform back ends, renderer,
  text input, lists, scrolling, async/executor model, build needs on an Intel Mac without Xcode).
- `openbot_assessment.md`: review `CopilotKit/OpenBot` desktop and web chat client. Score each
  feature (keep / port / adapt / skip) for a local-only Semantic Duo app; skip cloud-key features.
- `docs/spec/desktop_gpui_spec.md`: the technical specification for the Desktop client
  (architecture, crate, pages, gateway client, streaming, state, theming, keyboard map, tests,
  packaging) and `docs/spec/ui_parity.md`.

Build:
- New crate `rust/crates/nafs-desktop` (binary `nafs-aql-desktop`) on GPUI. It connects to a
  running gateway, or starts one it ships with. Pages at least: Chat (streaming, System 1/2 badge,
  stop, regenerate, copy, conversation list with search/rename/delete, attachments), Knowledge,
  Files, Rooms, Code, Learn, Status, Settings; command palette, keyboard shortcuts, light/dark.
- Every OpenBot feature scored "port" or "adapt" also lands in the Web UI.

Done when: the desktop app builds and runs on the reference Mac, unit tests pass, an end-to-end
run against a live gateway streams an answer, screenshots are taken, and the parity matrix shows
no feature missing from one front end without a written reason.

## Phase 43: Learn module from Smiley, plus Semantic Duo lessons

- Review the Learn/Tutor modules of the owner's Smiley app (`gitlab.com/risman.adnan/smiley`):
  lesson format, animation style, quizzes, glossary.
- Port the LLM course into Nafs-Aql as data (one lesson format read by both front ends), and write
  new lessons on the Semantic Duo (System 1/System 2, the calibrated gate, escalation, the
  knowledge graph + vector RAG, the reasoning cache, the harness) with animations of the same
  style and quality.
- Learn page in Web and Desktop: lesson list, progress, animation player, quiz.

Done when: every lesson renders in both front ends, quizzes score, progress persists, and a
lint check validates every lesson file.

## Phase 44: engine, Graph+Vector RAG and harness improvements

- Survey state-of-the-art methods for CPU inference (speculative/lookahead decoding, KV-cache
  reuse and compression, prompt caching, sampling fast paths) and for Graph+Vector RAG (hybrid
  fusion, reranking, query rewriting, graph expansion) that fit 4 CPU cores.
- Pick the few with the best expected gain, implement them in Smiley Core server / nafs-kb /
  harness, and A/B each against the current default with the existing benchmarks.
- Adopt winners by default; record all results in a decision record and `benchmarks/`.

Done when: each change has a measured A/B; adopted changes pass the workspace tests.

## Phase 45: installers, version, documentation, release

- Version 0.3.0 across the workspace, the About box and the API.
- macOS installer (`.dmg` with an `.app` bundle) built and opened on the reference Mac; Windows
  installer (`.msi` or NSIS `.exe`) built by a GitHub Actions job on `windows-latest`.
- New screenshots of the new features; update README, technical paper (`docs/report`), website
  (`site/`), STATUS and release notes; commit and push to `main` of the GitHub repository.

Done when: CI is green on the pushed commit and the release notes list every measured number.
