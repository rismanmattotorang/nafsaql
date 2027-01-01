//! FR-474: checkpoints of the agent's edits, so the files after any step can be rebuilt and a run undone.
//!
//! OpenCode snapshots the project at the start and the end of every model step and can restore the files of
//! any message (`packages/core/src/snapshot.ts`, `packages/core/src/session/revert.ts`, revision 3ddd198, MIT).
//! It does so with a second git directory. The code agent's workspace is a map in memory, so the same idea
//! needs no git: each step records only the files it changed (the new text, or that the file was removed), and
//! the workspace after step N is the starting files with the first N records applied. Codex had this as "ghost
//! commits" and removed it (`codex-rs/features/src/lib.rs`, `Feature::GhostCommit`, stage `Removed`).
//!
//! The agent's own rollback (Phase 16) restores the best-scoring files inside a run. This is the other half:
//! a record a person can use after the run.
use crate::patch::Workspace;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The files a step changed: the text each was left with, or None for a file it removed.
pub type Delta = BTreeMap<String, Option<String>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub step: u32,
    pub changed: Delta,
}

/// What turns `before` into `after`.
pub fn delta(before: &Workspace, after: &Workspace) -> Delta {
    let mut d = Delta::new();
    for (path, text) in after {
        if before.get(path) != Some(text) {
            d.insert(path.clone(), Some(text.clone()));
        }
    }
    for path in before.keys() {
        if !after.contains_key(path) {
            d.insert(path.clone(), None);
        }
    }
    d
}

pub fn apply(ws: &mut Workspace, d: &Delta) {
    for (path, text) in d {
        match text {
            Some(t) => {
                ws.insert(path.clone(), t.clone());
            }
            None => {
                ws.remove(path);
            }
        }
    }
}

fn size(d: &Delta) -> usize {
    d.iter()
        .map(|(p, t)| p.len() + t.as_ref().map_or(0, String::len))
        .sum()
}

/// The checkpoints of one run, within a byte budget.
#[derive(Debug, Clone, Default)]
pub struct Checkpoints {
    items: Vec<Checkpoint>,
    bytes: usize,
    max_bytes: usize,
    /// The record is no longer complete: a step's change was too large to keep.
    pub incomplete: bool,
}

impl Checkpoints {
    pub fn new(max_bytes: usize) -> Self {
        Checkpoints {
            max_bytes,
            ..Default::default()
        }
    }

    /// Record what `step` did. A step that changed nothing leaves no record. Once the budget is spent nothing
    /// more is recorded and the record is marked incomplete (dropping the oldest instead would make every
    /// later state unbuildable, since each record builds on the ones before it).
    pub fn record(&mut self, step: u32, before: &Workspace, after: &Workspace) {
        let changed = delta(before, after);
        if changed.is_empty() || self.incomplete {
            return;
        }
        let n = size(&changed);
        if self.bytes + n > self.max_bytes {
            self.incomplete = true;
            return;
        }
        self.bytes += n;
        self.items.push(Checkpoint { step, changed });
    }

    pub fn items(&self) -> &[Checkpoint] {
        &self.items
    }

    pub fn into_items(self) -> Vec<Checkpoint> {
        self.items
    }
}

/// The files as they were after `step` (0 = the starting files), from the starting files and a run's
/// checkpoints.
pub fn workspace_after(start: &Workspace, checkpoints: &[Checkpoint], step: u32) -> Workspace {
    let mut ws = start.clone();
    for c in checkpoints.iter().filter(|c| c.step <= step) {
        apply(&mut ws, &c.changed);
    }
    ws
}

/// The files each step touched, for a list a person picks from.
pub fn changed_files(checkpoints: &[Checkpoint]) -> Vec<(u32, Vec<String>)> {
    checkpoints
        .iter()
        .map(|c| (c.step, c.changed.keys().cloned().collect()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(files: &[(&str, &str)]) -> Workspace {
        files
            .iter()
            .map(|(p, c)| (p.to_string(), c.to_string()))
            .collect()
    }

    #[test]
    fn any_step_can_be_rebuilt_from_the_start() {
        let s0 = ws(&[("a.py", "1\n"), ("b.py", "keep\n")]);
        let s1 = ws(&[("a.py", "2\n"), ("b.py", "keep\n")]);
        let s2 = ws(&[("a.py", "2\n"), ("b.py", "keep\n"), ("c.py", "new\n")]);
        let s3 = ws(&[("b.py", "keep\n"), ("c.py", "new\n")]);
        let mut cp = Checkpoints::new(10_000);
        cp.record(1, &s0, &s1);
        cp.record(2, &s1, &s2);
        cp.record(3, &s2, &s2); // nothing changed: no record
        cp.record(4, &s2, &s3);
        let items = cp.items();
        assert_eq!(items.len(), 3);
        assert_eq!(workspace_after(&s0, items, 0), s0);
        assert_eq!(workspace_after(&s0, items, 1), s1);
        assert_eq!(workspace_after(&s0, items, 3), s2);
        assert_eq!(workspace_after(&s0, items, 9), s3);
        assert_eq!(changed_files(items)[2], (4, vec!["a.py".to_string()]));
        // Only the changed file is stored, not the workspace.
        assert!(!items[0].changed.contains_key("b.py"));
    }

    #[test]
    fn a_change_over_the_budget_marks_the_record_incomplete() {
        let s0 = ws(&[("a.py", "1\n")]);
        let s1 = ws(&[("a.py", "22\n")]);
        let big = ws(&[("a.py", &"x".repeat(100))]);
        let mut cp = Checkpoints::new(20);
        cp.record(1, &s0, &s1);
        cp.record(2, &s1, &big);
        cp.record(3, &big, &s0);
        assert!(cp.incomplete);
        assert_eq!(cp.items().len(), 1);
    }
}
