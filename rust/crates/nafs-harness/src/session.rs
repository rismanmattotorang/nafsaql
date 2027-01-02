//! FR-476: a run's record as JSON lines, and what is needed to continue a run from it.
//!
//! Codex writes every session to a JSONL "rollout" and resumes by replaying it
//! (`codex-rs/rollout/src/recorder.rs`, `codex-rs/core/src/session/rollout_reconstruction.rs`, revision
//! f8cc658, Apache-2.0; the format here is Nafs-Aql's own, no code is copied). Two of its rules are kept: one
//! JSON object per line, appended as things happen, so a run that dies leaves a readable record; and a reader
//! that tolerates a torn last line.
//!
//! What is not kept is resuming by replay. Codex rebuilds the whole conversation, which a hosted model re-reads from
//! its prompt cache. On this machine a cold 2,000-token transcript is about a minute of prefill, and the
//! server's cache does not survive a restart. A continued run therefore starts the way a run continues after
//! a compaction (`context`): the task, the current files, and the list of what was already tried. The record
//! only has to hold what that message needs. Since format 2 it also holds every model request, so that what the
//! model saw can be looked at afterwards (`replay`).
use crate::context::{Attempt, one_line};
use crate::patch::Workspace;
use crate::replay::Request;
use crate::snapshot::{self, Delta};
use serde::{Deserialize, Serialize};

/// The format of the record, named by its first line. 1 (no number written): meta, step, end. 2 (FR-H6, FR-H5):
/// also every model request and every long output kept whole. A reader of format 1 skips the new lines.
pub const FORMAT_VERSION: u32 = 2;

fn first_format() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SessionItem {
    /// First line: what the run was asked to do and the files it started from.
    Meta {
        #[serde(default = "first_format")]
        version: u32,
        task: String,
        #[serde(default)]
        files: Workspace,
    },
    /// FR-H6: one model request, written before it is sent; [`crate::replay`] rebuilds its body from these.
    Request(Box<Request>),
    /// FR-H5: a long output kept whole in the run's scratch files, under the name the model was given.
    Output {
        step: u32,
        file: String,
        text: String,
    },
    /// One step, when it ended.
    Step {
        step: u32,
        /// "patch", "write", "run", "none", "rejected", "model_error".
        kind: String,
        /// What came of it, as the list of earlier attempts words it.
        result: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        passed: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        score: Option<f64>,
        /// The files the step changed (empty when the recorder did not see them).
        #[serde(default, skip_serializing_if = "Delta::is_empty")]
        changed: Delta,
    },
    /// Last line of a run that ended by itself.
    End { status: String },
}

impl SessionItem {
    /// The item as one line (no line break inside: JSON escapes them).
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

/// What a continued run starts from.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Resume {
    pub task: String,
    /// The files after the last recorded step (the starting files when the record holds no changes).
    pub workspace: Workspace,
    pub attempts: Vec<Attempt>,
    pub steps_done: u32,
    /// The status of a run that ended by itself; None for one that was cut off.
    pub ended: Option<String>,
    /// Lines that were not valid records (a torn last line is expected after a crash).
    pub bad_lines: u32,
}

/// Rebuild the state of a run from its record. Fails only when no line says what the task was.
pub fn reconstruct<'a>(lines: impl IntoIterator<Item = &'a str>) -> Result<Resume, String> {
    let mut r = Resume::default();
    let mut have_meta = false;
    for line in lines {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match serde_json::from_str::<SessionItem>(line) {
            Ok(SessionItem::Meta { task, files, .. }) => {
                r.task = task;
                r.workspace = files;
                have_meta = true;
            }
            Ok(SessionItem::Step {
                step,
                kind,
                result,
                changed,
                ..
            }) => {
                snapshot::apply(&mut r.workspace, &changed);
                r.steps_done = r.steps_done.max(step);
                r.attempts.push(Attempt { step, kind, result });
            }
            // What the model was sent and the outputs it could read back are not needed to continue.
            Ok(SessionItem::Request(_) | SessionItem::Output { .. }) => {}
            Ok(SessionItem::End { status }) => r.ended = Some(status),
            Err(_) => r.bad_lines += 1,
        }
    }
    if !have_meta {
        return Err("the record has no first line that names the task".into());
    }
    Ok(r)
}

/// The line that opens the list of earlier attempts in a continued run's guidance.
pub const RESUME_HEAD: &str = "This run continues an earlier one that was stopped. Already tried there (do something different):\n";

/// The earlier attempts as guidance for a new run, newest kept when they do not fit `max_bytes`. Used by a
/// host that can only start a run through its request (the gateway): the list rides in the caller's guidance.
pub fn resume_guidance(attempts: &[Attempt], max_bytes: usize) -> String {
    let mut lines: Vec<String> = vec![];
    let mut used = RESUME_HEAD.len();
    for a in attempts.iter().rev() {
        let line = format!("{}. {}: {}\n", a.step, a.kind, one_line(&a.result, 160));
        if used + line.len() > max_bytes {
            break;
        }
        used += line.len();
        lines.push(line);
    }
    if lines.is_empty() {
        return String::new();
    }
    lines.reverse();
    format!("{RESUME_HEAD}{}", lines.concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> Vec<String> {
        let mut files = Workspace::new();
        files.insert(
            "solution.py".into(),
            "def add(a, b):\n    return a - b\n".into(),
        );
        let mut changed = Delta::new();
        changed.insert(
            "solution.py".into(),
            Some("def add(a, b):\n    return a\n".into()),
        );
        changed.insert("old.py".into(), None);
        vec![
            SessionItem::Meta {
                version: FORMAT_VERSION,
                task: "Fix add.".into(),
                files,
            }
            .to_line(),
            SessionItem::Step {
                step: 1,
                kind: "write".into(),
                result: "hidden tests failed (score 0.50): assert add(1, 2) == 3".into(),
                passed: Some(false),
                score: Some(0.5),
                changed,
            }
            .to_line(),
            SessionItem::Step {
                step: 2,
                kind: "run".into(),
                result: "No such file\nin the workspace".into(),
                passed: None,
                score: None,
                changed: Delta::new(),
            }
            .to_line(),
        ]
    }

    #[test]
    fn every_item_is_one_line() {
        for l in record() {
            assert!(!l.contains('\n'), "{l}");
        }
    }

    #[test]
    fn a_cut_off_run_is_rebuilt_with_its_files_and_attempts() {
        let mut lines = record();
        lines.push("{\"type\":\"step\",\"step\":3,\"ki".into()); // torn by a crash
        let r = reconstruct(lines.iter().map(String::as_str)).unwrap();
        assert_eq!(r.task, "Fix add.");
        assert_eq!(r.workspace["solution.py"], "def add(a, b):\n    return a\n");
        assert_eq!((r.steps_done, r.attempts.len(), r.bad_lines), (2, 2, 1));
        assert_eq!(r.ended, None);
    }

    #[test]
    fn an_ended_run_says_so_and_a_record_without_a_task_is_refused() {
        let mut lines = record();
        lines.push(
            SessionItem::End {
                status: "exhausted".into(),
            }
            .to_line(),
        );
        let r = reconstruct(lines.iter().map(String::as_str)).unwrap();
        assert_eq!(r.ended.as_deref(), Some("exhausted"));
        assert!(reconstruct(lines[1..].iter().map(String::as_str)).is_err());
    }

    #[test]
    fn guidance_keeps_the_newest_attempts_within_the_budget() {
        let r = reconstruct(record().iter().map(String::as_str)).unwrap();
        let all = resume_guidance(&r.attempts, 1000);
        assert!(
            all.contains("1. write:") && all.contains("2. run: No such file | in the workspace")
        );
        let tight = resume_guidance(&r.attempts, 150);
        assert!(
            tight.contains("2. run:") && !tight.contains("1. write:"),
            "{tight}"
        );
        assert_eq!(resume_guidance(&r.attempts, 10), "");
        assert_eq!(resume_guidance(&[], 1000), "");
    }
}
