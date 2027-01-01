# Handoff: where development stands and how to continue

For a session, or a person, that has only this repository. Snapshot of 1 January 2027, 11:25 UTC. Pull requests move faster
than this file: **read their current state on GitHub first, and where the two differ, GitHub wins.**

## The goal

The owner asked for every specification and the roadmap to be finished and for all of it to land on `main`.

These still need the owner's explicit yes:

- publishing a release, or pushing a `v*` tag
- merging or closing PR 3
- paying for a GPU
- accepting decision 034
- recording a scholar's decision
- deleting branches or data, or cleaning up the owner's local folder

## Merge order

One at a time. After each merge, bring the next branch up to date with `main` and wait for its checks.

| # | Pull request | Branch | State | Left before merging |
|---|---|---|---|---|
| 1 | [23](https://github.com/rismanmattotorang/nafsaql/pull/23) release 0.4.0 | `claude/project-thread-369d30` | written | the Mac jobs, which were waiting for a runner |
| 2 | [24](https://github.com/rismanmattotorang/nafsaql/pull/24) release gates | `claude/project-thread-znlhtj` | written | `supply-chain` fails until PR 23's advisory fix is on `main` |
| 3 | [25](https://github.com/rismanmattotorang/nafsaql/pull/25) knowledge packs, 0.5.0 | `claude/project-thread-6xea4s` | draft, unfinished | the list below |
| 4 | [26](https://github.com/rismanmattotorang/nafsaql/pull/26) engine features, **into PR 22's branch** | `claude/project-thread-r3bozu` | written | its checks, and measurements on real models |
| 5 | [22](https://github.com/rismanmattotorang/nafsaql/pull/22) CPU engine | `claude/project-thread-gqtbyc` | waits for 26 and for 23, 24, 25 | catching up with `main` |
| any time after 23 | [8](https://github.com/rismanmattotorang/nafsaql/pull/8) Rooms test | `fix/rooms-join-count-deterministic` | conflicts resolved | its checks; the security check needs PR 23 |
| not merged | [3](https://github.com/rismanmattotorang/nafsaql/pull/3) live latency cost | `claude/live-delta-c` | conflicts with `main` | stays open until it is tested; see below |

The order keeps 0.4.0 free of later work: **the merge commit of PR 23 is the one to tag as 0.4.0.** Nothing else merges
before it, this file included.

Trial merges on 1 January: PR 24 and PR 8 merge cleanly with PR 23. PR 25 conflicts with PR 23 in packaging, versions and
lock files. PR 26 conflicts with PR 25 in the API description, `desktop/src/app.rs`, `desktop/src/local.rs`,
`orchestrator.rs` and the lock files. Keep both sides' features, and regenerate lock files and generated documents
instead of editing them by hand.

## What each one needs

"Real models" means the files `make models` downloads. "Reference machine" means the owner's four-core Intel iMac, where
all recorded figures were measured.

### PR 23: release 0.4.0

- **Done:** Intel and Apple silicon Mac installers, Windows fixes, CI that installs and starts each installer, release
  notes, and the fix for RUSTSEC-2026-0733.
- **Left:** Mac checks, then merge. Then ask the owner about the release. A pushed `v0.4.0` tag builds the installers into
  a **draft** release, and a person publishes it.
- **Test:** the `desktop` workflow.
- **Needs a real computer:** the first-start warnings, and a real model answering through an installed app. Neither
  blocks the merge.

### PR 24: release gates

- **Done:** the extra baseline questions for G0, the optional pilot data rules for G3, the training and evaluation
  overlap fixed, and the scholar's packet refreshed. Merging it does not accept decision 034.
- **Test:** `python3 -m unittest discover -s training -p "test_*.py"`.
- **Needs the reference machine:** the gate runs, in [closing_the_gates.md](release/closing_the_gates.md). They follow the
  merge and do not block it.

### PR 25: knowledge packs (0.5.0)

- **Specification:** `SPECS.md` on its branch. Its section 13 is the roadmap; R1 to R6 are written.
- **Left:** a run through every screen of both apps; accuracy on real pages; the full sweep and code review; screenshots,
  README, website, user guide and paper; Mac and Linux installers; catching up with PR 23 and PR 24.
- **Test without models:** `make test`. The store's integration tests need SurrealDB (`scripts/serve_surreal.sh`).
- **Test with real models, stack running (`make up`):** `scripts/packs_eval.py build`, then `retrieval`, `answers` and
  `page-text`; results go to `benchmarks/packs_phase48/`. Then `scripts/live_sweep.sh`.
- **Screens:** `python3 scripts/web_tour.py --out DIR`, `scripts/web_a11y_check.py`, and the desktop tour described in
  [ui_parity.md](spec/ui_parity.md).

### PR 26 and PR 22: the CPU engine

- **Specification:** `docs/spec/cpu_engine.md` on PR 26's branch. Section 7 gives the state of each requirement.
- **Done:** faster ARM and AVX-512 code, replies held to a format, decisions with probabilities, conversations kept on
  disk, calibration, and the Speed and Decide pages in both apps.
- **Test without models:** `make test`, `cargo build --release -p nafs-gateway -p nafs-smiley-server` and
  `cargo build --release -p smiley-core --example tiny_write` in `rust/`, then
  `python3 scripts/engine_live_check.py` (26 checks).
- **Needs real models, on any machine:** the fitted decision temperature (`scripts/decide_calibrate.py`), whether guessing
  ahead is on by default (FR-E23), the routing, reranking and support studies (FR-E35), graph F1 with the format enforced
  (FR-E60), and saved conversations against reading again (FR-E43). These were under way when this was written; look in
  `benchmarks/decide/` and the pull request for stored results before repeating one.
- **Needs the reference machine:** NFR-E01 to E03 (no workload over 2 % slower, the cost of a constraint, retrieval at
  scale).
- **Last steps:** merge 26 into 22, bring 22 up to date after PR 25, join its specification with `SPECS.md`, then do steps
  E10 and E11 of its roadmap.
- **Watch for:** event streams must go through the `nafs-sse` crate, because `cargo-deny` refuses a direct
  `eventsource-stream` dependency. Builds with the engine server keep JSON keys in insertion order, so do not rely on
  sorted keys.

### PR 8: unreliable Rooms test

- **Done:** the fix, with 200 of 200 repeated runs passing after the conflicts were resolved.
- **Test:** `cargo test -p nafs-gateway --release rooms` in `rust/`.

### PR 3: live latency cost

**Recommendation: keep it open and unmerged until it has been tested on more questions.** A calibration is in force, so
turning its switch on would change which questions go to System 2. Its only replay had 23 items (70 % right with it off,
65 % on), too few to decide.

- **Before the test, after PR 22:** resolve its conflicts with `main`, teach `scripts/live_delta_c_replay.py` the `max_risk` rule, and
  measure the reference speed again on the new engine.
- **Test:** replay the first 100 items of the G2 run, which include the three systems it needs. That costs no extra model
  time. 100 items may still be too few, and the G2 run quiets the machine, while the switch matters mostly under load.
- **Then:** the adoption rule is in `docs/status/PROGRESS.md` on its branch. If it does not show fewer needless escalations
  without losing accuracy, recommend closing it.

The full reasons are in the comment on the pull request.

## Decisions waiting for the owner

1. **G6, accuracy:** release on G2's 3-point result with the limitation documented? Recommended. That result does not
   exist yet: it needs the G2 run. The alternative is roughly 270 more machine-hours.
2. **G3, first adapter:** accept [decision 034](https://github.com/rismanmattotorang/nafsaql/blob/claude/project-thread-znlhtj/docs/decisions/034-first-adapter-pilot-data.md),
   a pilot on generated maths and code only? About 66 machine-hours, then a paid GPU run whose cost is not yet known.
3. **G6, the name:** who reviews the text about the name? The packet is `docs/release/scholar_review_packet.md` in PR 24.
   Also decide whether the longer analogy in the slides, the specification and the lab results is trimmed or reviewed too.
4. **PR 3:** merge or close it, once the test above is done. Nothing to decide before that.
5. **Releases:** publish 0.4.0 once PR 23 is merged, and later 0.5.0?

Evidence, commands and machine time for every gate: [closing_the_gates.md](release/closing_the_gates.md).

## Backup branches

Snapshots of work that had existed only on the owner's computer. Do not merge or delete them.

| Branch | Holds | Continued in |
|---|---|---|
| `backup/knowledge-packs-0.5.0` | knowledge packs, `SPECS.md`, `CONTRIBUTING.md` | PR 25, which is built on it |
| `backup/cpu-engine-unsaved` | a second version of the engine features, on commit `b475850`, not tested as a whole | PR 26, which took its compile limits, older field names and saving rule |

## What is not on GitHub

- **On the reference machine only:** the evaluation store and label ledger (`data/runtime/nafs.sqlite`) and the calibration
  in force (`data/runtime/gate_calibration.json`). The gate runs add to these, so they must run there. Never delete or
  reset them.
- **Also there:** a checkout whose `main` holds uncommitted knowledge packs work, and worktrees under
  `.claude/worktrees/`. The uncommitted work was backed up on 1 January in the branches above. Work in a fresh worktree
  from the pull request's branch, and do not reset or clean that checkout.

## What a new environment needs

- Write access to this repository for the session.
- For real models in a cloud session, network access to `huggingface.co`, `cas-bridge.xethub.hf.co`, `us.aws.cdn.hf.co` and
  `datasets-server.huggingface.co`.
- The checkout on the reference machine, only for work marked as needing it.
- Only one session on each branch. Stop sessions from the earlier account first.

Next free decision number: 035. 033 is reserved for knowledge packs and 034 is in PR 24.

## Prompt to resume

Paste this into a new project that has this repository:

```text
Continue development of https://github.com/rismanmattotorang/nafsaql. Read docs/HANDOFF.md first (if it is not on main,
it is on the branch claude/project-thread-p4v0bl), then the current state of the open pull requests and their checks.
GitHub is the source of truth where the file is out of date.

Finish all specifications and the roadmap, and land everything on main in this order: PR 23, PR 24, PR 25, then PR 26 into
PR 22, and PR 22. PR 8 and the handoff go in after PR 23. Use one thread for each pull request, continue on its existing
branch, push often, and merge it when its work is complete and its checks pass. Ask me before publishing a release or
pushing a version tag, merging or closing PR 3, spending money, or deleting anything, and bring me the decisions the file lists as mine. Tell me when a step needs my iMac. Don't put personal details or secrets in the repository; it
is public. Update docs/HANDOFF.md whenever a pull request lands or its remaining work changes.
```
