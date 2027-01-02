# Handoff: where development stands and how to continue

For a session, or a person, that has only this repository. Snapshot of 2 January 2027, 01:36 UTC. Pull requests move faster
than this file: **read their current state on GitHub first, and where the two differ, GitHub wins.**

## The goal

The owner asked for every specification and the roadmap to be finished and for all of it to land on `main`.

These still need the owner's explicit yes:

- publishing a release, or pushing a `v*` tag
- merging or closing PR 3
- paying for a GPU
- signing off the promotion of an adapter
- recording a scholar's decision
- deleting branches or data, or cleaning up the owner's local folder

## Stopped on 2 January 2027, to continue in another account

The owner stopped development at 01:34 UTC. Nothing is scheduled to merge. **Resume in this order**, one at a time, each only
when its checks pass on its latest commit:

1. [PR 29](https://github.com/rismanmattotorang/nafsaql/pull/29), the memory undo fix. The bug is real and is in `main`. At the stop only its Mac check was left, still
   waiting for a free machine.
2. [PR 30](https://github.com/rismanmattotorang/nafsaql/pull/30), the 0.4.0 release notes with that fix. Same state. **Its merge is the proposed 0.4.0 commit**, so nothing
   else merges before it, this file included.
3. This file, from `claude/project-thread-0skgol`, which has no pull request now. The copy on `main` is out of date and names the
   wrong commit to tag.
4. [PR 24](https://github.com/rismanmattotorang/nafsaql/pull/24), release gates.
5. The model promotion fix on `claude/project-thread-vzeddo` (`e5a790f`): open its pull request once PR 24 is on `main`.
6. [PR 25](https://github.com/rismanmattotorang/nafsaql/pull/25), knowledge packs.
7. [PR 26](https://github.com/rismanmattotorang/nafsaql/pull/26) into PR 22's branch, then [PR 22](https://github.com/rismanmattotorang/nafsaql/pull/22).
8. [PR 31](https://github.com/rismanmattotorang/nafsaql/pull/31), the gate run tools, then the runs themselves. The owner approved the plan. No gate run has started.
9. The paused work below, then the rest of "Work that no pull request covers".

The descriptions of PR 25, 26 and 31 hold their latest results and next steps, and are newer than this file.

**A Mac check that reads "cancelled" did not fail.** GitHub sometimes has no Apple silicon Mac free for an hour and gives up. Run
that job again.

### Paused until PR 22 is in

The owner chose this on 2 January, to keep effort on the merges. None has a pull request.

| Work | Branch | State | Next |
|---|---|---|---|
| A-030: equivalent-mutant filter | `claude/project-thread-5wcrwp` | written and measured: false accepts fall from 10.9 % to 0.9 %, or about 1.2 % after a check by hand, so the 1 % target is **not** shown | documents, full tests, pull request |
| Agent features that 0.4.0 left off | `claude/project-thread-xoydu4` | 6 of 40 tasks run; no recommendation yet | the other 34 tasks |
| G3: first adapter, trained on a CPU | `claude/project-thread-un4iac` | trainer written; training estimated at about 2 hours; decision 035 drafted there | faster generation of answers, then the change to TR-005, TR-004 and the roadmap, **which the owner should see first** |
| FR-H6 and FR-H5: exact replay, long observations in a file | `claude/project-thread-brfhbq` | work in progress; check the last commits | finish, full tests, pull request |

## Where to work

**In a cloud session first**, as the owner asked on 1 January 2027: development, builds, tests and work with real models.
Use the reference machine only for what cannot be done in the cloud:

- work that reads or adds to its evaluation store, label ledger or calibration, which exist only there: G1, and importing the results of G2 and G0
- timings that must be comparable with the recorded ones (NFR-E01 to E03)
- anything that needs a real Mac or Windows screen and is not covered by the CI runners

A figure measured in the cloud names the machine it came from and is never mixed with the reference machine's.

Real models in the cloud need the four download hosts under "What a new environment needs". The owner allowed them in the
current environment on 1 January 2027; a new account has to allow them again.

## Merge order

One at a time. After each merge, bring the next branch up to date with `main` and wait for its checks.

| # | Pull request | Branch | State | Left before merging |
|---|---|---|---|---|
| 1 | [23](https://github.com/rismanmattotorang/nafsaql/pull/23) release 0.4.0 | `claude/project-thread-369d30` | **merged**, commit `01f5096` | nothing; the release is not published |
| 2 | [29](https://github.com/rismanmattotorang/nafsaql/pull/29) memory undo fix | `claude/project-thread-xgsdsk` | written | its Mac check |
| 3 | [30](https://github.com/rismanmattotorang/nafsaql/pull/30) release notes for 0.4.0 | `claude/project-thread-c3atuk` | written | PR 29, then its checks |
| 4 | [24](https://github.com/rismanmattotorang/nafsaql/pull/24) release gates | `claude/project-thread-znlhtj` | written, has `30b3d65` merged in | the undo fix on `main`, then its Mac check, which has not run on the current code |
| 6 | [25](https://github.com/rismanmattotorang/nafsaql/pull/25) knowledge packs, 0.5.0 | `claude/project-thread-6xea4s` | draft, unfinished; all checks pass except one Mac installer job that never ran | the list below |
| 7 | [26](https://github.com/rismanmattotorang/nafsaql/pull/26) engine features, **into PR 22's branch** | `claude/project-thread-r3bozu` | written; all checks pass except one Mac kernel job that never ran | studies on real models, in the cloud |
| 8 | [22](https://github.com/rismanmattotorang/nafsaql/pull/22) CPU engine | `claude/project-thread-gqtbyc` | checks pass; waits for 24, 25 and 26 | catching up with `main` |
| 9 | [31](https://github.com/rismanmattotorang/nafsaql/pull/31) gate run tools | `claude/project-thread-di6ae6` | tools being built | PR 22 |
| done | [8](https://github.com/rismanmattotorang/nafsaql/pull/8) Rooms test | `fix/rooms-join-count-deterministic` (branch kept) | **merged**, commit `30b3d65` | nothing |
| 5 | no pull request yet: promoted models take effect | `claude/project-thread-vzeddo` (`e5a790f`), built on PR 24 | written | open the pull request once PR 24 is on `main`, then its checks |
| done | [28](https://github.com/rismanmattotorang/nafsaql/pull/28) this handoff, with PR 27 | `claude/project-thread-0skgol` | **merged**, commit `64461a1` | later edits come from the same branch |
| not merged | [3](https://github.com/rismanmattotorang/nafsaql/pull/3) live latency cost | `claude/live-delta-c` | conflicts with `main` | stays open until it is tested; see below |

**The merge of PR 30 is the proposed commit to tag as 0.4.0**, with the owner's yes and after the checks pass on it. Do not tag
`01f5096`: it has the memory undo bug.

PR 23 is merged into the branches of 24, 25 and 26. In trial merges on 1 January, before that, PR 26 conflicts with PR 25 in 10 files, among them the API description, `desktop/src/app.rs`, `desktop/src/local.rs`,
`orchestrator.rs` and the lock files. Keep both sides' features, and regenerate lock files and generated documents
instead of editing them by hand.

## What each one needs

"Real models" means the files `make models` downloads. "Reference machine" means the owner's four-core Intel iMac, where
all recorded figures were measured.

### PR 23: release 0.4.0

- **Done:** Intel and Apple silicon Mac installers, Windows fixes, CI that installs and starts each installer, release
  notes, and the fix for RUSTSEC-2026-0733.
- **Checked:** the files at `01f5096` are identical to the last commit of PR 23, on which every check passed, Mac and
  Windows installers included.
- **Left:** PR 29 and PR 30, the checks on PR 30's merge, then the owner's yes to the release. A pushed `v0.4.0` tag builds the installers into
  a **draft** release, and a person publishes it.
- **Test:** the `desktop` workflow.
- **Not tested, needs a real computer:** the first-start warnings, Windows 10 and 11, older macOS versions, and a real
  model answering through an installed app.

### PR 24: release gates

- **Done:** the extra baseline questions for G0, the optional pilot data rules for G3, the training and evaluation
  overlap fixed, and the scholar's packet refreshed. Merging it does not accept decision 034.
- **Test:** `python3 -m unittest discover -s training -p "test_*.py"`.
- **Needs the reference machine:** the gate runs, in [closing_the_gates.md](release/closing_the_gates.md). They follow the
  merge and do not block it.

### PR 25: knowledge packs (0.5.0)

- **Specification:** `SPECS.md` on its branch. Its section 13 is the roadmap; R1 to R6 are written.
- **Done on 1 January:** the full Rust run passed in a cloud session, without the tests that need models. The Web
  accessibility check passed 81 of 81. The code review is partly done, with three small fixes; one new test has not been run.
- **Left:** the rest of the review; the Web tour (an earlier run passed 41 of 45 and failed `knowledge`, `packs-look`,
  `packs-rules` and `packs-ask`, cause not found) and the desktop tour, neither run on the current code; accuracy on real
  pages, which has no result yet; the full sweep; screenshots, README, website, user guide and paper; Mac and Linux
  installers; merging `main` in after PR 24. The pull request's description has these steps and the cloud setup.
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
- **Needs real models, on any machine:** the fitted decision temperature for the careful model (`scripts/decide_calibrate.py`;
  Qwen3-1.7B is done: 4.69, calibration error 0.084 to 0.044, in `benchmarks/decide/qwen3_1p7b.json`), whether guessing
  ahead is on by default (FR-E23), the routing, reranking and support studies (FR-E35), graph F1 with the format enforced
  (FR-E60), and saved conversations against reading again (FR-E43). The tools for
  these studies are written and have run on a tiny model only, so there are no real-model results yet except the temperature
  above. After the studies, set the defaults, then resolve the conflicts once PR 25 is in.
- **Needs the reference machine, and does not block the merge:** NFR-E01 to E03 (no workload over 2 % slower, the cost of a
  constraint, retrieval at scale).
- **Last steps:** merge 26 into 22, bring 22 up to date after PR 25, join its specification with `SPECS.md`, then do steps
  E10 and E11 of its roadmap.
- **Watch for:** event streams must go through the `nafs-sse` crate, because `cargo-deny` refuses a direct
  `eventsource-stream` dependency. Builds with the engine server keep JSON keys in insertion order, so do not rely on
  sorted keys.

### PR 8: unreliable Rooms test

- **Merged** as `30b3d65`. The fix had 200 of 200 repeated runs passing after the conflicts were resolved.
- **Test:** `cargo test -p nafs-gateway --release rooms` in `rust/`.

### Promoted models take effect (no pull request yet)

- **Done:** the start scripts of Smiley Core and Peregrine, and Smiley Core's systemd and launchd files, ask
  `scripts/active_model.sh` which model to load: `S1_MODEL` or `S2_MODEL` first, then the choice in Settings, the registry, and
  the default. `tazkiya.py promote` sets an earlier Settings choice aside and `rollback` restores it, each when the model next
  restarts. Promote refuses a file that is not on the computer, and the Models page does not delete files a rollback needs.
  CI runs the training tool's tests.
- **Not covered:** the installed desktop app, which uses only its own Settings, and the llama-server service files, which still
  name their model.
- **Not checked:** builds of the combined branches; the trial merges compared text only.
- G3 is still pending. This is not evidence for it.

### PR 3: live latency cost

**Recommendation: keep it open and unmerged until it has been tested on more questions.** A calibration is in force, so
turning its switch on would change which questions go to System 2. Its only replay had 23 items (70 % right with it off,
65 % on), too few to decide.

- **Before the test, after PR 22:** resolve its conflicts with `main`, teach `scripts/live_delta_c_replay.py` the `max_risk` rule, and
  measure the reference speed again on the new engine.
- **Test:** replay G2's first 100 questions, which PR 31 prepares to run with the three systems it needs. Ask the owner first
  about the calibration file. 100 items may still be too few, and the switch matters mostly under load.
- **Then:** the adoption rule is in `docs/status/PROGRESS.md` on its branch. If it does not show fewer needless escalations
  without losing accuracy, recommend closing it.

The full reasons are in the comment on the pull request.

## Work that no pull request covers

| Item | Where it is described | Needs |
|---|---|---|
| Gate run G1 | [closing_the_gates.md](release/closing_the_gates.md) | the reference machine, quiet, for one short run |
| Gate runs G2 and G0 | the gate run plan, below | PR 22, then GitHub-hosted machines; the import needs the reference machine |
| G3: the default engine, Smiley Core, does not read `config/models.registry.json`, so a promotion or rollback does not change the model it serves | same file, "Risks" | fixed on `claude/project-thread-vzeddo`, see "Promoted models" |
| G3: pilot data, training, promotion and rollback | same file | paused: training on a CPU, see "Decided by the owner" |
| G6: the scholar's decision | `docs/release/scholar_review_packet.md` | a person |
| The rest of P7-T06, the efficiency frontier | `docs/roadmap/STATUS.md` | the reference machine |
| Agent harness features of 0.4.0 that are off by default, never measured on a model | [RELEASE-0.4.0.md](release/RELEASE-0.4.0.md) | real models |
| Memorilla pre-training and GPU scale-out (P5-T03) | [machine_bound_plan.md](roadmap/machine_bound_plan.md) | a GPU; neither is needed for a gate, see "Decided by the owner" |

**G0 has a gap in its questions.** ER-001 asks for at least 4,600 tasks across at least five domains. The planned questions
cover only maths and code, so the planned run cannot meet it, even though the dashboard does not check the domains.

**The long gate runs go to GitHub-hosted machines, after PR 22.** The owner approved
[the plan](https://github.com/rismanmattotorang/nafsaql/blob/claude/project-thread-di6ae6/docs/release/gate_run_plan.md) (on `claude/project-thread-di6ae6`) on 2 January
2027: G2, G0 and the budget curve P0-T05 run on 12 machines once PR 22 is merged, on one frozen commit. **No gate run has
started.** Until then:

- now: the workflow that splits a run, the script that imports results into the evaluation store on the reference machine, and a
  rehearsal that does not count as evidence
- after PR 24: the G0 questions for five areas and a small harness change

Three things to keep in mind:

- The runners need NumPy, or correct code answers are marked wrong. Each run starts with a check on known answers.
- The calibration file stays on the reference machine; the plan explains why G2 does not need it.
- G2's first 100 questions also answer PR 3's test, for about 2 more machine-hours. That step needs the calibration file as an
  encrypted GitHub secret. **Ask the owner before doing that**; the rest of the plan keeps the file private.

**Order for this work**, as of 2 January 2027:

| When | Work |
|---|---|
| paused | FR-H6 and FR-H5 together, because they change the same files |
| paused | A-030, the equivalent-mutant filter |
| paused | measuring the agent harness features that 0.4.0 left off, on real models in the cloud |
| PR 31 | the tools for the split gate runs |
| after PR 22 | G2, then G0, then the budget curve P0-T05 |
| after the memory undo fix | R-1, same crate |
| after PR 24 | the G0 question set for five domains, same script; settle it before the G0 run |
| after PR 25 | R-10 |
| after PR 25 and 26 | R-3 |
| after PR 26 | R-8 |
| after PR 26 and the G2 run | FR-R5, because it voids the stored calibration |
| after PR 22 and G2's first 100 questions | the replay test for PR 3 |
| paused | G3's first adapter, trained without a GPU |
| waiting for the owner | the scholar's review; whether Memorilla pre-training and GPU scale-out are dropped |

Smaller deferred items, for after the open pull requests. "Conflicts" are the pull requests that change the same files,
judged from the file lists on 1 January, not from a trial merge.

| Item | Specified in | Main files | Conflicts |
|---|---|---|---|
| R-1: SQLite calls off the async threads | [nonfunctional_spec.md](spec/nonfunctional_spec.md), section 6 | `nafs-memory/src/lib.rs`, its callers in `api.rs` and `orchestrator.rs` | 3, 25 and 26 in `orchestrator.rs`; 25 and 26 lightly in `api.rs`; none in `nafs-memory` |
| R-3: time limit on request headers | same | the gateway's accept loop, `rust/Cargo.toml` | 25 and 26, in the manifest and lock files |
| R-8: fair scheduling between users | same | `smiley-core/src/serve.rs` | 26, heavily; also needs a quiet machine |
| R-10: paged lists | same | `api.rs`, `kb.rs`, `fs.rs`, `nafs-memory`, `nafs-kb/src/store.rs`, the API description | 25, heavily; 26 in the API description |
| FR-H6: exact replay of agent runs | [headtohead_spec.md](spec/headtohead_spec.md), section 3 | `nafs-harness/src/agent.rs`, `context.rs` | none found |
| FR-H5: long observations kept in a file | [router_harness_upgrade_spec.md](spec/router_harness_upgrade_spec.md), section 3 | `nafs-harness/src/agent.rs` | none found; needs a measurement on a model |
| FR-R5: difficulty prior for routing | same, section 2 | `orchestrator.rs`, `config.rs`, the gate | 3, 25 and 26; needs labelled examples, and voids the stored calibration |
| A-030: equivalent-mutant filter | `docs/roadmap/STATUS.md`, "Known issues" | `nafs-verify/src/mutation.rs` | none found |

Each specification also lists ideas it rejects or defers with a reason. Those are not open work unless the owner reopens them.

## Decided by the owner on 2 January 2027

- **G6, accuracy: yes** to releasing on G2's 3-point result with the limitation documented. This is not evidence: the result
  needs the G2 run, which has not been done, and G6 stays pending until then.
- **G3: go ahead, without a GPU**, because Nafs-Aql is designed for CPU serving only. This answers the question about
  decision 034, the pilot on generated maths and code. What follows:
  - **TR-005 says the opposite**: "Training MUST run on a GPU host (minimum 16 GB VRAM); the CPU machine MUST NOT be used
    for training." It has to be changed in `data/requirements.csv` and the specification, with this decision recorded, before
    an adapter trained on a CPU can count. The roadmap's exit criterion for Phase 3 says "trained on a GPU" as well.
  - The training script uses Unsloth, which refuses to run without a GPU, so another trainer is needed.
  - The promotion gate (TR-007) is unchanged: a gain of at least 2 points with a lower bound above 0, and a person's sign-off.
- **The gate run plan: approved**, to run after the engine upgrade (PR 22).
- **The other GPU items.** GPU scale-out (P5-T03) is a "Could", and the roadmap says it may be dropped without affecting the
  release. Memorilla pre-training is specified only as a recipe (FR-K43), which is delivered; running it on a CPU would take
  months or more, and the `memory` and `hybrid` modes that need it are off by default. Neither blocks a gate.

## Decisions waiting for the owner

1. **Memorilla pre-training and GPU scale-out:** mark both as out of scope, since the product serves on a CPU? Recommended.
2. **G6, the name:** who reviews the text about the name? The packet is `docs/release/scholar_review_packet.md` in PR 24.
   Also decide whether the longer analogy in the slides, the specification and the lab results is trimmed or reviewed too.
3. **PR 3:** merge or close it, once the test above is done. Nothing to decide before that.
4. **Releases:** publish 0.4.0, once PR 30 is merged and its checks pass on `main`, and later 0.5.0?
5. **iMac time:** when may the reference machine stay quiet for G1, one short run?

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
- **Build files:** the Rust build files there were being cleared on 1 January, so the first build will be a full one.
- **Also there:** a checkout whose `main` holds uncommitted knowledge packs work, and worktrees under
  `.claude/worktrees/`. The uncommitted work was backed up on 1 January in the branches above. Work in a fresh worktree
  from the pull request's branch, and do not reset or clean that checkout.

## What a new environment needs

- Write access to this repository for the session.
- For real models in a cloud session (the default, see "Where to work"), network access to `huggingface.co`, `cas-bridge.xethub.hf.co`, `us.aws.cdn.hf.co` and
  `datasets-server.huggingface.co`.
- The checkout on the reference machine, only for work marked as needing it.
- Only one session on each branch. Stop sessions from the earlier account first.

Next free decision number: 036. 033 is reserved for knowledge packs, 034 is in PR 24 and 035 is on `claude/project-thread-un4iac`.

## Prompt to resume

Paste this into a new project that has this repository:

```text
Continue development of https://github.com/rismanmattotorang/nafsaql. I moved here from another Claude account, so earlier chats are not available. Read
docs/HANDOFF.md on the branch claude/project-thread-0skgol first, then the current state of the open pull requests and their
checks. GitHub is the source of truth where the file is out of date.

Goal: finish all specifications and the roadmap, and land everything on main. Follow the order in "Stopped on 2 January 2027",
merging each only when its checks pass. Tell me in a few lines what is done, what is left and what you need from me, then keep
working without waiting.

Use one thread for each pull request, continue on its existing branch, and push often. Let one thread own docs/HANDOFF.md and
keep it up to date. Work in the cloud first; the cloud needs the download hosts the file lists, so ask me to allow them once. Use my
iMac only for what the cloud cannot do, in a separate worktree, and do not delete uncommitted files there. Ask me before
publishing a release or pushing a version tag, merging or closing PR 3, putting the calibration file on GitHub, paying for
anything, or deleting anything. Do not mark a release gate as passed without its real evidence. The repository is public: never
commit secrets or personal details.
```
