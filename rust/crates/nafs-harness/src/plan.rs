//! FR-472: a short plan the model keeps, carried in the transcript as one line.
//!
//! The states are Codex's `update_plan` (`codex-rs/core/src/tools/handlers/plan.rs`, revision f8cc658,
//! Apache-2.0): pending, in progress, completed. Codex states "at most one step in progress" in the tool's
//! description and does not check it; here it is enforced, because a small model will mark three. What the
//! model is shown after an update is OpenCode's one-line result (`packages/core/src/tool/plugin/todo.ts`,
//! revision 3ddd198, MIT), not the list again: at 10 tokens/s the list is paid for once, when it is written.
//!
//! Neither reference carries the plan across a compaction (Codex drops tool calls, OpenCode keeps no todo
//! state in the session). Here the compacted task message includes it, so a compaction does not lose the plan.
//!
//! The model writes the plan as a fenced block beside its action, not as a tool call:
//!
//! ~~~text
//! ```plan
//! [x] read the failing test
//! [>] fix the off-by-one in parse()
//! [ ] run the file
//! ```
//! ~~~
use serde::{Deserialize, Serialize};

pub const MAX_STEPS: usize = 8;
pub const MAX_STEP_CHARS: usize = 80;

/// Added to the task message when plans are on (the system prompt never changes, so it stays cached).
pub const PLAN_HINT: &str = "For a task of several parts you may put a short plan before your action, in a ```plan block: one line per part, starting with [ ] (to do), [>] (doing now, one line only) or [x] (done).";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanStep {
    pub text: String,
    pub status: StepStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Plan {
    pub steps: Vec<PlanStep>,
}

impl Plan {
    /// Build a plan from steps: empty texts dropped, texts cut to [`MAX_STEP_CHARS`], at most [`MAX_STEPS`]
    /// steps, and only the first step marked in progress stays so (later ones become pending).
    pub fn new(steps: impl IntoIterator<Item = PlanStep>) -> Self {
        let mut doing = false;
        let steps = steps
            .into_iter()
            .filter_map(|mut s| {
                let text: String = s.text.trim().chars().take(MAX_STEP_CHARS).collect();
                if text.is_empty() {
                    return None;
                }
                s.text = text;
                if s.status == StepStatus::InProgress {
                    if doing {
                        s.status = StepStatus::Pending;
                    }
                    doing = true;
                }
                Some(s)
            })
            .take(MAX_STEPS)
            .collect();
        Plan { steps }
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    fn count(&self, status: StepStatus) -> usize {
        self.steps.iter().filter(|s| s.status == status).count()
    }

    /// What the model is shown after it wrote a plan: counts and the step in progress.
    pub fn summary_line(&self) -> String {
        let mut s = format!(
            "Plan: {}/{} done",
            self.count(StepStatus::Completed),
            self.steps.len()
        );
        if let Some(d) = self
            .steps
            .iter()
            .find(|s| s.status == StepStatus::InProgress)
        {
            s.push_str(&format!(", now: {}", d.text));
        } else if let Some(n) = self.steps.iter().find(|s| s.status == StepStatus::Pending) {
            s.push_str(&format!(", next: {}", n.text));
        }
        s.push('.');
        s
    }

    /// The plan in the form the model writes it, for the message a compaction rebuilds.
    pub fn render(&self) -> String {
        self.steps
            .iter()
            .map(|s| {
                let mark = match s.status {
                    StepStatus::Pending => "[ ]",
                    StepStatus::InProgress => "[>]",
                    StepStatus::Completed => "[x]",
                };
                format!("{mark} {}\n", s.text)
            })
            .collect()
    }
}

/// The plan of a reply: the last ```plan block that holds at least one step line. Lines may carry a list
/// marker ("- [ ] x", "1. [x] x"); anything else in the block is ignored.
pub fn parse_plan(reply: &str) -> Option<Plan> {
    let mut found = None;
    let mut block: Option<Vec<PlanStep>> = None;
    for line in reply.lines() {
        let t = line.trim();
        match &mut block {
            None => {
                if t.strip_prefix("```")
                    .is_some_and(|info| info.trim().eq_ignore_ascii_case("plan"))
                {
                    block = Some(vec![]);
                }
            }
            Some(steps) => {
                if t.starts_with("```") {
                    let plan = Plan::new(block.take().unwrap_or_default());
                    if !plan.is_empty() {
                        found = Some(plan);
                    }
                } else if let Some(step) = parse_step(t) {
                    steps.push(step);
                }
            }
        }
    }
    // A block the reply never closed (the stream was cut) still counts.
    if let Some(steps) = block {
        let plan = Plan::new(steps);
        if !plan.is_empty() {
            found = Some(plan);
        }
    }
    found
}

fn parse_step(line: &str) -> Option<PlanStep> {
    let at = line.find('[')?;
    // Only a list marker may come before the box.
    if !line[..at]
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '-' | '*' | '.' | ')' | ' '))
    {
        return None;
    }
    let rest = &line[at + 1..];
    let close = rest.find(']')?;
    let status = match rest[..close].trim() {
        "" => StepStatus::Pending,
        ">" | "~" | "-" => StepStatus::InProgress,
        "x" | "X" => StepStatus::Completed,
        _ => return None,
    };
    Some(PlanStep {
        text: rest[close + 1..].trim().to_string(),
        status,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_block_is_read_beside_an_action() {
        let reply = "```plan\n[x] read the test\n- [>] fix parse()\n2. [ ] run it\nnot a step\n```\n```python\ndef f():\n    return 1\n```";
        let p = parse_plan(reply).unwrap();
        assert_eq!(p.steps.len(), 3);
        assert_eq!(p.steps[1].status, StepStatus::InProgress);
        assert_eq!(p.summary_line(), "Plan: 1/3 done, now: fix parse().");
        assert_eq!(
            p.render(),
            "[x] read the test\n[>] fix parse()\n[ ] run it\n"
        );
        assert_eq!(parse_plan(&format!("```plan\n{}```", p.render())), Some(p));
    }

    #[test]
    fn only_one_step_is_in_progress_and_the_plan_is_bounded() {
        let many: String = (0..12).map(|i| format!("[>] step {i}\n")).collect();
        let p = parse_plan(&format!("```plan\n{many}```")).unwrap();
        assert_eq!(p.steps.len(), MAX_STEPS);
        assert_eq!(p.count(StepStatus::InProgress), 1);
        assert_eq!(p.steps[0].status, StepStatus::InProgress);
        let long = format!("```plan\n[ ] {}\n```", "é".repeat(200));
        assert_eq!(
            parse_plan(&long).unwrap().steps[0].text.chars().count(),
            MAX_STEP_CHARS
        );
    }

    #[test]
    fn code_and_prose_are_not_plans() {
        assert!(parse_plan("```python\nx = [1]\n```").is_none());
        assert!(parse_plan("[ ] a line outside a block").is_none());
        assert!(parse_plan("```plan\nx = a[0] + 1\n```").is_none());
        assert!(parse_plan("```plan\n```").is_none());
    }

    #[test]
    fn an_unclosed_block_still_counts_and_the_summary_names_the_next_step() {
        let p = parse_plan("```plan\n[x] one\n[ ] two").unwrap();
        assert_eq!(p.summary_line(), "Plan: 1/2 done, next: two.");
        let done = parse_plan("```plan\n[x] one\n```").unwrap();
        assert_eq!(done.summary_line(), "Plan: 1/1 done.");
    }
}
