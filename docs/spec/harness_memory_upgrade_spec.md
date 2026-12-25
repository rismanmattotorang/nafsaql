# Harness and memory upgrade after the current Codex CLI and OpenCode (Phase 47)

Status: implemented 2026-12-25. Assessment and gap table: `docs/research/opencode_codex_assessment.md`.

Sources: Codex CLI `f8cc658` (Apache-2.0, paths under `codex-rs/`), OpenCode `3ddd198` (MIT, paths under
`packages/core/src/`). Ideas were taken; **no source file of either project was copied or translated line by
line in this phase**. Each requirement names the file the idea came from.

## 1. Rules the phase follows

1. **No extra model calls.** At about 10 tokens/s a summary, a title or a consolidation pass costs minutes.
   Everything here is computed by the harness.
2. **The system prompt and the task prefix do not change**, so the server's prompt cache keeps working.
   Anything new the model must be told goes after the task text.
3. **Budgets are sized for a 4,096-token slot**, not copied from projects that assume 200,000 tokens.
4. **A switch per feature, in `[harness.ext]`** (`nafs_harness::ext::ExtConfig`). A feature is on by default
   only if it cannot change what a model is shown on a run that worked before. A feature that changes the
   prompt of ordinary runs is off until a live A/B on this machine says it helps: **nothing in this phase
   was run against a model** (the machine was under load from other jobs). All tests use scripted replies.

## 2. Requirements

### FR-471 Project instruction files — adopted, on

Source: Codex `core/src/agents_md.rs` (discovery, precedence, byte budget); OpenCode
`instruction-discovery.ts` (`CLAUDE.md` where a directory has no `AGENTS.md`).

- FR-471.1 Walk up from the working directory to the nearest `.git`; read from that root down to the working
  directory. With no marker, read the working directory only.
- FR-471.2 At most one file per directory: the first non-empty of `AGENTS.override.md`, `AGENTS.md`,
  `CLAUDE.md`.
- FR-471.3 A byte budget (`project_doc_max_bytes`, default 1,500; Codex: 32 KiB). **Differs from Codex:** the
  budget is spent from the working directory up, so the nearest file survives; Codex spends it from the root
  down and loses the nearest. A file that does not fit is cut at a line end; 0 loads nothing.
- FR-471.4 In the code agent, an instruction file in the workspace becomes the caller's guidance (after the
  request's own `guidance`) and is not shown again among the workspace files. With `project_doc = false` the
  file is an ordinary file, as before.

Code: `nafs-harness/src/instructions.rs`; `agent.rs` (`with_project_doc`, `task_message_plan`).
Tests: `instructions::tests::*` (6), `agent::tests::a_workspace_instruction_file_becomes_guidance`,
`an_instruction_file_is_cut_to_its_budget`.

Why on: it acts only when the caller put such a file in the workspace, and does what `guidance` already does.

### FR-472 A plan the transcript carries — adopted, off

Source: Codex `core/src/tools/handlers/plan.rs` (states pending / in progress / completed); OpenCode
`tool/plugin/todo.ts` (the model is shown a one-line result, not the list).

- FR-472.1 The model may write a ```plan block beside its action: `[ ]`, `[>]`, `[x]` and a text per line. At
  most 8 steps of 80 characters.
- FR-472.2 Only one step is in progress: the first marked stays, later ones become pending. (Codex states
  this rule and does not check it.)
- FR-472.3 After a plan changes the observation carries one line: `Plan: 1/3 done, now: fix the sign.`
- FR-472.4 A compaction keeps the plan ("Your plan so far:") in the rebuilt task message. Neither reference
  does this.
- FR-472.5 The system prompt is unchanged; the one-sentence instruction is in the task message.

Code: `nafs-harness/src/plan.rs`; `agent.rs`. Tests: `plan::tests::*` (4),
`agent::tests::a_plan_is_reported_in_one_line_and_survives_compaction`.

Why off: it adds a sentence to every prompt and invites extra output tokens. The agent's tasks today are
single functions, where a plan may only cost time. Not sampled under the action grammar (the grammar has no
plan block), so it needs `constrain = false` or a host without grammars (Smiley Core).

### FR-473 Shortening ladder before compaction — adopted, off

Source: OpenCode `session/compaction.ts`, `flattenAndDropOldest` (the order of the levels). OpenCode's
separate prune pass no longer exists at this revision.

- FR-473.1 When the transcript is over its budget, shorten oldest first, one level at a time, stopping as
  soon as it fits: (1) clip older outputs to head and tail (the existing FR-H2); (2) replace older outputs by
  their first line and a note; (3) clip older replies to 240 bytes.
- FR-473.2 The task message and the newest exchange are never touched.
- FR-473.3 If it is still over the budget, compact as before.

Code: `context.rs` (`Transcript::shrink_ladder`). Tests:
`context::tests::the_ladder_shortens_oldest_first_and_only_as_far_as_needed`,
`agent::tests::the_ladder_runs_before_a_compaction`.

Why off: it delays compaction, which changes what the model sees and what the prompt cache can reuse. FR-H2
was measured as neutral (Phase 23); this needs the same measurement.

### FR-474 Checkpoints and undo — adopted, on

Source: OpenCode `snapshot.ts`, `session/revert.ts` (capture at each step, restore the files of any step).
Codex removed its equivalent.

- FR-474.1 Each step that changes the files records the changed files only (new text, or removed).
- FR-474.2 The files after step N are the starting files with records 1..N applied
  (`snapshot::workspace_after`). A rollback inside the run is part of the record.
- FR-474.3 A byte budget (`checkpoint_max_bytes`, 256 KiB). When a change does not fit, recording stops and
  the outcome says the record is incomplete (later records build on earlier ones, so the oldest cannot be
  dropped).
- FR-474.4 `GET /v1/harness/runs/{id}/undo` returns the starting files, the names changed and the reverse
  diff. The gateway restores nothing: it holds no files of the caller's.

Code: `nafs-harness/src/snapshot.rs`; `AgentOutcome.checkpoints`; `nafs-gateway/src/harness_ext.rs`.
Tests: `snapshot::tests::*` (2), `agent::tests::checkpoints_rebuild_the_files_after_each_step`,
`a_rolled_back_step_leaves_the_files_as_they_were`.

Limit: per-step checkpoints are in the library's `AgentOutcome`. The HTTP reply (`CodeAgentReply`,
`nafs-types`) does not carry them yet, so over HTTP only whole-run undo is available.

### FR-475 Permission rules — adopted, on with no rules

Source: OpenCode `permission.ts`, `util/wildcard.ts` (rule shape, wildcard, last match wins); Codex
`execpolicy-rules/src/decision.rs` (strictest part wins), `core/src/exec_policy.rs`
(`BANNED_PREFIX_SUGGESTIONS`), `shell-command/src/command_safety/is_dangerous_command.rs` (forced `rm`).

- FR-475.1 A rule is `{action, pattern, effect}` with effect allow, ask or deny. `*` matches any run of
  characters, `?` one; a pattern ending in ` *` also matches the command without arguments.
- FR-475.2 The last matching rule wins. With no matching rule the code agent allows (its only boundary
  before this phase was the sandbox, and that must not change by default); the check route reports "ask" for
  commands, as OpenCode does.
- FR-475.3 In a run, `edit` rules are checked against every path an edit changes and `run` rules against the
  file to run. A refused edit is taken back whole. "ask" refuses: nobody can be asked inside a run.
- FR-475.4 A command line is split at `&&`, `||`, `;`, `|` and line breaks outside quotes; the strictest
  part decides. A line with a substitution, a redirect, a subshell, a background job or an unclosed quote is
  not split: it is denied if any deny rule exists for the action, and is otherwise never better than "ask".
- FR-475.5 `rm` with `-f` or `--force` is never better than "ask".
- FR-475.6 `always_pattern` offers a rule for "always allow" (`cargo test *`), and none for shells,
  interpreters, `git`, `rm`, `sudo`.

Code: `nafs-harness/src/permission.rs`; `agent.rs` (`refused`); `POST /v1/harness/permissions/check`.
Tests: `permission::tests::*` (7), `agent::tests::a_denied_edit_changes_nothing_and_says_so`.

Not reused: Codex's Starlark rule files and tree-sitter-bash, OpenCode's 2,585-line shell scanner. The
splitter here is about 60 lines and refuses what it cannot read.

### FR-476 Run record and resume — adopted, on

Source: Codex `rollout/src/recorder.rs` (JSONL, appended as it happens),
`core/src/session/rollout_reconstruction.rs` (resume from the record).

- FR-476.1 A run's record is JSON lines: `meta` (task, starting files), `step` (number, kind, result, verdict,
  changed files), `end` (status). `AgentEnv::record` receives each as it happens.
- FR-476.2 A reader tolerates a torn last line and reports it.
- FR-476.3 **Differs from Codex:** a continued run does not replay the conversation. It starts as a run
  starts after a compaction: the task, the files the earlier run left, and the list of what it tried
  (`run_agent_with`). A replayed 2,000-token transcript would be a minute of prefill; the server's cache
  does not survive a restart.
- FR-476.4 The gateway writes the record to SQLite (`agent_session`) as steps arrive, keeps the records of the
  last 100 runs, and offers `GET /v1/harness/runs/{id}/rollout` and `POST /v1/harness/runs/{id}/resume`.
  Resume starts a new run with the earlier attempts in its guidance (at most 1,200 bytes, newest kept).

Code: `nafs-harness/src/session.rs`; `nafs-memory/src/sessions.rs`; `agent_runs.rs` (three calls);
`harness_ext.rs`. Tests: `session::tests::*` (4), `sessions::tests::*` (2),
`agent::tests::a_run_is_continued_from_its_record`.

Limit: the gateway sees each step's report, not its files, so its record has no per-step file changes. An
interrupted run is continued from its starting files plus the list of attempts; a run that ended is continued
from its best files.

### FR-477 Cycle guard — adopted (own design), off

Source: none. OpenCode's doom-loop detector and any Codex equivalent are absent at these revisions.

- FR-477.1 Each reply is hashed with whitespace collapsed. A block of two or three different actions that
  repeats back to back is a cycle.
- FR-477.2 From the end of the second round the observation says so; at `cycle_stop_after` rounds (3) the run
  ends as `stuck`.
- FR-477.3 Plain repeats (A, A, A) are left to the existing stall guard and repeat notice.

Code: `nafs-harness/src/loopguard.rs`; `agent.rs`. Tests: `loopguard::tests::*` (3),
`agent::tests::an_alternation_is_named_and_then_stops_the_run`.

Why off: it can end a run early. Whether small models alternate often enough to matter is not known; the
Phase 16 guards measured neutral.

### FR-478 Hint for a patch that missed — adopted, off

Source: OpenCode `tool/plugin/edit.ts`, `missHint` (both rules; limits of 12 lines and 200 characters).

- FR-478.1 If the lines a chunk adds are already in the file (20 characters or more), say the edit seems
  applied already.
- FR-478.2 Otherwise each distinctive old line votes for where the chunk was meant to start; if at least half
  agree, show the file's lines there with line numbers.
- FR-478.3 Nothing is applied. No looser match is attempted (see rejected, R-5).

Code: `nafs-harness/src/hint.rs`; `agent.rs` (`apply_action`). Tests: `hint::tests::*` (3),
`agent::tests::a_missed_patch_shows_the_closest_lines_when_the_hint_is_on`.

Why off: it changes the text of a failed step, which is the most likely of the off items to help, and the
first to A/B.

### FR-479 Memory: secrets and unused episodes — adopted, redaction on, expiry off

Source: Codex `memories/write/src/phase1.rs` and `secrets/src/sanitizer.rs` (redaction before storing);
`config/src/types.rs` (`DEFAULT_MEMORIES_MAX_UNUSED_DAYS = 30`).

- FR-479.1 Before a turn is stored in the recall memory, mask: `sk-…` and GitHub tokens, AWS access key ids,
  `Bearer` tokens, and values assigned to `api_key`, `token`, `secret`, `password`. The four patterns are
  Codex's, matched by hand without a regex engine. **Differs:** a name may be the tail of a longer one
  (`MY_API_KEY=`), and an assigned value must contain something other than letters, so prose is left alone.
- FR-479.2 Notes a person asked to be remembered are not masked.
- FR-479.3 `memory_max_unused_days` (0 = never): "tidy memory" also removes episodes, never notes, that were
  not recalled within that many days.

Code: `nafs-memory/src/redact.rs`, `recall.rs` (`remember_turn`, `expire_unused_episodes`); gateway
`main.rs` (one line), `api.rs` `tidy_memory`. Tests: `redact::tests::*` (3),
`recall::tests::a_remembered_turn_does_not_keep_a_pasted_key`, `unused_episodes_expire_and_notes_do_not`.

Why redaction is on: it changes stored text only where a secret pattern matches. Why expiry is off: it
deletes data.

## 3. Rejected

- R-1 **Model-written memory pipeline** (Codex `memories/write/`: a model call per session, then a
  consolidating sub-agent). Minutes of compute per session on this machine. Nafs-Aql's consolidation and
  session commit are model-free (Phases 26 and 29) and stay.
- R-2 **Model-written compaction summary** (Codex `core/src/compact.rs`, OpenCode `session/compaction.ts`).
  Decided against in Phase 11 for the same reason; the attempts list carries what the verifier said.
- R-3 **Sub-agents, review mode, background precompute, cache warming.** More model calls on a machine that
  serves one run at a time.
- R-4 **Unified exec, hooks, tool-argument repair, output spill to a file.** The agent runs one sandboxed
  Python file per action, uses fenced text instead of JSON tool calls, and has no read tool.
- R-5 **Indentation-tolerant edit matching.** Not in either reference at these revisions, and wrong for
  Python, where a patch applied at the wrong indentation changes meaning (seen live in Phase 11).
- R-6 **Read-before-edit and file freshness.** Not in either reference at these revisions. The workspace is
  in memory, is shown after every change, and a whole-file reply written from a shortened view is already
  refused (Phase 35).
- R-7 **A full shell parser** for permission checks. See FR-475.

## 4. Verification

```
cd rust
cargo test -p nafs-harness -p nafs-memory -p nafs-context
cargo check -p nafs-gateway
cargo clippy -p nafs-harness -p nafs-memory --all-targets -- -D warnings
```

Not verified: any effect on a model. To measure the four off items, run the code-agent task set with each
switch on and off, interleaved (the Phase 16 A/B method), in this order: `miss_hint`, `prune_ladder`,
`cycle_guard`, `plan`.
