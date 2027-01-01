# OpenCode and Codex CLI against the Nafs-Aql harness (Phase 47)

Read on 2026-12-25. Sources, read only, nothing built or run:

- **Codex CLI**, `github.com/openai/codex`, revision `f8cc658`, Apache-2.0. Paths below are under `codex-rs/`.
- **OpenCode**, `github.com/anomalyco/opencode`, revision `3ddd198` (a shallow clone, one commit), MIT,
  "Copyright (c) 2025 opencode". Paths below are under `packages/core/src/` unless they start with `packages/`.

Nafs-Aql's harness was ported from Codex `970111f6` in Phases 10 to 16 (`docs/research/harness_integration.md`,
`harness_gaps.md`). This note compares it with both projects as they are now.

## What had changed in the references

Several things the brief expected are no longer in these revisions. They are listed first because the spec
must not cite code that is not there.

| Expected | Found at the revision read |
|---|---|
| OpenCode `packages/opencode/src` | Gone. The harness was rewritten in `packages/core/src`. |
| OpenCode prune (`PRUNE_MINIMUM`, `PRUNE_PROTECT`) | Removed; `config/normalize.ts` reports `compaction.prune` as unsupported. The nearest thing is the oldest-first shortening inside compaction (`session/compaction.ts`, `flattenAndDropOldest`). |
| OpenCode edit replacer chain (indentation-flexible, anchors, similarity thresholds) | Removed. `tool/plugin/edit.ts` has three tiers: exact, Unicode-folded, trailing-whitespace. It gained a miss hint (`missHint`). |
| OpenCode doom-loop detector (`DOOM_LOOP_THRESHOLD`) | Removed; `doom_loop` survives only as a legacy permission key. |
| OpenCode read-before-edit (`FileTime`) | Removed; `file-mutation.ts` takes a per-file lock only. |
| OpenCode LSP diagnostics after an edit | Not present; `edit.ts` and `write.ts` carry TODOs for it. |
| Codex known-safe command list | Removed (`is_safe_command.rs` is gone). Only the dangerous-command heuristic remains. |
| Codex undo / ghost commits | Removed (`features/src/lib.rs`: `Feature::GhostCommit`, stage `Removed`). |
| Codex repeated-tool-call guard | Never existed in the revisions read. |
| Codex "one step in progress" plan rule | Stated in the tool description, not checked in `core/src/tools/handlers/plan.rs`. |

So four of the ten candidate items (prune, fuzzy edit fallbacks, doom loop, freshness) could not be taken
from a reference at these revisions. Where Nafs-Aql still wanted the behaviour it was designed here and is
marked "own" below.

## Gap table

Value is for this system: models of 1.7B and 4B parameters, about 10 tokens/s decode and 30 tokens/s prefill
on four cores, slots of about 4,096 tokens. Cost is implementation and risk. Ranked by value over cost.

| # | Feature | Reference | Nafs-Aql before Phase 47 | Value here | Cost | Decision |
|---|---|---|---|---|---|---|
| 1 | Project instruction files | Codex `core/src/agents_md.rs` (root marker, one file per directory, `AGENTS.override.md` first, 32 KiB shared budget). OpenCode `instruction-discovery.ts` (`AGENTS.md`, else `CLAUDE.md`). | `AgentConfig.guidance`, set by the request only | High: conventions reach the model without the caller copying them; a small budget keeps them from filling the slot | Low | Adopted, on (FR-471) |
| 2 | Hint for an edit that missed | OpenCode `tool/plugin/edit.ts` `missHint` (closest lines by vote; "already applied") | Codex's "Failed to find expected lines" only | High: a missed patch costs a whole step, minutes on System 2 | Low | Adopted, off until measured (FR-478) |
| 3 | Run record and resume | Codex `rollout/src/recorder.rs`, `core/src/session/rollout_reconstruction.rs` (JSONL, replay from the newest compaction) | Steps stored per run; a run cut off by a restart is marked "interrupted" and lost | High: a System 2 run is up to 15 minutes of work | Medium | Adopted, on (FR-476); resume is a fresh task message, not a replay |
| 4 | Checkpoints / undo | OpenCode `snapshot.ts`, `session/revert.ts` (second git directory, capture per step) | Rollback to the best version inside a run; nothing after it | Medium: a person can take a run back, or pick the files of an earlier step | Low | Adopted, on (FR-474); in memory, no git |
| 5 | Permission rules | OpenCode `permission.ts`, `util/wildcard.ts` (action, pattern, effect; last match wins). Codex `execpolicy-rules/`, `core/src/exec_policy.rs` (strictest part wins; forced `rm`; banned "always" prefixes) | None: the sandbox is the only boundary | Medium: keeps a small model from rewriting the tests it is failing; needed by any host that lets a model run commands | Medium | Adopted, on with no rules (FR-475) |
| 6 | Shortening ladder before compaction | OpenCode `session/compaction.ts` `flattenAndDropOldest` (whole, outputs clipped, outputs removed, user text only, omitted). Codex `core/src/compact_remote_history.rs` (stub for outputs over the window) | One level: older outputs clipped (FR-H2), then compaction | Medium: keeps recent history where compaction would replace it with a list | Low | Adopted, off until measured (FR-473) |
| 7 | Plan / todo state | Codex `core/src/tools/handlers/plan.rs` (`update_plan`). OpenCode `tool/plugin/todo.ts` (flag-gated, off; one-line result) | None | Unknown: the agent's tasks are one function; a plan costs output tokens at 10 tokens/s | Low | Adopted, off until measured (FR-472) |
| 8 | Cycle guard | None at these revisions | Same-result stall guard; same-action notice | Medium: A, B, A, B passes both existing guards | Low | Adopted (own), off until measured (FR-477) |
| 9 | Secret redaction in memory | Codex `memories/write/src/phase1.rs` via `secrets/src/sanitizer.rs` | None | Medium: a pasted key is otherwise recalled into later prompts | Low | Adopted, on (FR-479) |
| 10 | Expiry of unused memories | Codex `config/src/types.rs` `DEFAULT_MEMORIES_MAX_UNUSED_DAYS = 30` | A size cap that removes the least recalled first | Low | Low | Adopted, off (FR-479) |
| 11 | Model-written memory consolidation | Codex `memories/write/` (phase 1 per session, phase 2 a sub-agent) | Model-free consolidation and session commit (Phases 26, 29) | Negative: every phase is a model call of minutes | High | Rejected |
| 12 | Model-written compaction summary | Codex `core/src/compact.rs`; OpenCode `session/compaction.ts` (7-heading template) | Harness-written summary: the list of attempts | Negative: one summary is 1 to 3 minutes of decode | Medium | Rejected (decided in Phase 11, still right) |
| 13 | Tool-argument repair | OpenCode `plugin/tool-input-repair.ts` | Not applicable: actions are fenced text, not JSON tool calls | None | n/a | Rejected |
| 14 | Unified exec (PTY sessions, yield and poll) | Codex `core/src/unified_exec/` | One sandboxed Python run per action | Low: the agent does not run long commands | High | Rejected |
| 15 | Sub-agents, review mode | OpenCode `tool/plugin/subagent.ts`; Codex `core/src/tasks/review.rs` | None | Negative on four cores: each is more model calls on a machine that serves one run at a time | High | Rejected |
| 16 | Hooks | Codex `hooks/src/` (14 events) | `AgentEnv::step_done`, `AgentEnv::record` | Low | Medium | Rejected (the trait is the hook) |
| 17 | Skill catalogue budget | Codex `ext/skills/src/render.rs` (2% of the window) | `nafs-context` skills, matched per question | Low | Low | Rejected (other subsystem; not the agent) |
| 18 | Spill long output to a file | OpenCode `tool-output.ts`; Codex `hooks/src/output_spill.rs` | Middle truncation | None: the agent has no read tool to open the file with | Low | Rejected |
| 19 | Read-before-edit, freshness | None at these revisions | The workspace is in memory and shown after every change; a whole-file reply written from a shortened view is refused (Phase 35) | None | n/a | Rejected (already covered) |
| 20 | Indentation-tolerant matching | None at these revisions | Four-pass matcher from Codex | Negative on Python: a patch that ignores indentation changes meaning | Low | Rejected |
| 21 | Shell parser for permission checks | Codex: tree-sitter-bash. OpenCode: `shell/scan.ts`, 2,585 lines | None | Low: the agent runs no shell | High | Rejected; a small quote-aware splitter that gives up early is used instead |
| 22 | Truncation at record time, budget reminders, retry with backoff, last-step notice, length-cut handling | Codex `utils/output-truncation`, OpenCode `session/runner/llm.ts` | Present since Phases 11 to 17 | n/a | n/a | Already have |

## Notes on scale

Both projects size their limits for windows of 200,000 tokens: Codex keeps 20,000 tokens of user messages
after compaction and truncates tool output at 10,000 tokens; OpenCode keeps 15,000 tokens verbatim and caps
tool output at 50 KB. None of these numbers were copied. The budgets in Phase 47 are 1,500 bytes of
instructions, 1,200 bytes of earlier attempts on resume, and a ladder that works inside the existing
2,600-token transcript budget.
