//! Phase 47 settings: what the harness took from the current Codex CLI and OpenCode, each behind its own switch.
//!
//! See `docs/spec/harness_memory_upgrade_spec.md`. A switch is on by default only when it cannot change what a
//! model is shown on a run that worked before (an instruction file the caller put in the workspace, rules the
//! caller wrote, a record kept beside the run). Everything that changes the model's prompt on ordinary runs is
//! off until a live A/B says otherwise: none of it was measured on a model.
use crate::permission::Rule;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtConfig {
    /// FR-471: an `AGENTS.override.md`, `AGENTS.md` or `CLAUDE.md` in the workspace is read as the caller's
    /// guidance (after the request's own) and left out of the files shown to the model.
    pub project_doc: bool,
    /// FR-471: bytes of instruction files a run may carry (Codex's `project_doc_max_bytes` is 32 KiB; a
    /// 4,096-token slot cannot afford that).
    pub project_doc_max_bytes: usize,
    /// FR-472: a reply may carry a ```plan block beside its action; the plan's one-line state is reported back
    /// and survives compaction. Not sampled under a grammar.
    pub plan: bool,
    /// FR-473: before compacting, shorten the transcript oldest first in three levels (clip old outputs, replace
    /// them by a stub, clip old replies) instead of the single clip of FR-H2.
    pub prune_ladder: bool,
    /// FR-474: keep each step's file changes so the files after any step can be rebuilt.
    pub checkpoints: bool,
    /// FR-474: bytes of file content the checkpoints may hold; recording stops when a change does not fit.
    pub checkpoint_max_bytes: usize,
    /// FR-475: rules on what the agent may edit (`action = "edit"`, the pattern is a path) and run
    /// (`action = "run"`). The last matching rule wins; with no matching rule the action is allowed. A rule
    /// that says "ask" refuses inside a run, where nobody can be asked.
    pub permissions: Vec<Rule>,
    /// FR-476: the gateway keeps each run's record (one line per event) so a run can be continued.
    pub session_log: bool,
    /// FR-477: notice a model that alternates between the same two or three actions, tell it, and stop the run
    /// after `cycle_stop_after` rounds.
    pub cycle_guard: bool,
    /// FR-477: rounds of the same cycle that end the run as stuck (the second round carries the notice).
    pub cycle_stop_after: u32,
    /// FR-478: when a patch's old lines are not found, show the closest lines of the file with their numbers,
    /// or say that the edit seems to be applied already.
    pub miss_hint: bool,
    /// FR-H5: an output too long to show is kept whole beside the run; the model sees its head, its tail and its
    /// name, and may read a range of its lines with a ```read block ([`crate::spill`]).
    pub spill: bool,
    /// FR-H5: bytes of such outputs one run may keep, and the most one of its own Python runs may print into one.
    pub spill_max_bytes: usize,
    /// FR-479: mask keys, tokens and passwords in a turn before the recall memory stores it.
    pub memory_redact_secrets: bool,
    /// FR-479: remove recall episodes (never notes) not recalled for this many days when the memory is
    /// consolidated; 0 = never.
    pub memory_max_unused_days: u32,
}

impl Default for ExtConfig {
    fn default() -> Self {
        ExtConfig {
            project_doc: true,
            project_doc_max_bytes: crate::instructions::DEFAULT_MAX_BYTES,
            plan: false,
            prune_ladder: false,
            checkpoints: true,
            checkpoint_max_bytes: 256 * 1024,
            permissions: vec![],
            session_log: true,
            cycle_guard: false,
            cycle_stop_after: 3,
            miss_hint: false,
            spill: false,
            spill_max_bytes: 256 * 1024,
            memory_redact_secrets: true,
            memory_max_unused_days: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_that_changes_an_ordinary_prompt_is_on_by_default() {
        let c = ExtConfig::default();
        assert!(!c.plan && !c.prune_ladder && !c.cycle_guard && !c.miss_hint && !c.spill);
        assert!(c.permissions.is_empty() && c.memory_max_unused_days == 0);
        assert!(c.project_doc && c.checkpoints && c.session_log && c.memory_redact_secrets);
    }
}
