//! The agent's transcript, kept the way Codex keeps its history so the server's prompt cache stays warm.
//!
//! Codex's context manager (`codex-rs/core/src/context_manager/history.rs`) only ever *appends*: a change of
//! state is recorded as a new item, never by rewriting an earlier one, because the provider's prompt cache
//! (and Codex's incremental `previous_response_id` requests, `core/src/client.rs`) match the request byte for
//! byte from the start. llama-server's slot cache is the same kind of prefix match. On the reference machine
//! System 2 prefills about 31 tokens/s: a cold 1,969-token prompt took 64 s, the same prompt with one more
//! exchange appended took 3 s (2026-10-25). The loop of Phase 10 rebuilt the first user message (task plus
//! the current files) at every step, which invalidated almost the whole prefix after every edit.
//!
//! When the transcript outgrows its budget it is *compacted* (Codex `core/src/compact.rs`: at 90% of the
//! window, history is rebuilt from the user's messages plus a model-written handoff summary). Nafs-Aql's
//! summary is written by the harness, not the model: at 6-8 tokens/s a model-written summary would cost
//! minutes, and the facts it needs (what was tried and what the verifier said) are already structured. The
//! rebuilt transcript keeps the task message's prefix, so the system prompt and the task stay cached.
use crate::patch::Workspace;
use crate::truncate::truncate_middle;

/// Bytes per token for the size estimate. Codex uses 4 (`APPROX_BYTES_PER_TOKEN`); Qwen3's tokenizer packs
/// Python into fewer bytes per token, so 3 errs on the side of compacting early.
pub const BYTES_PER_TOKEN: usize = 3;

/// One attempt, as the compacted summary remembers it.
#[derive(Debug, Clone, PartialEq)]
pub struct Attempt {
    pub step: u32,
    pub kind: String,
    pub result: String,
}

#[derive(Debug, Clone)]
pub struct Transcript {
    system: String,
    messages: Vec<(String, String)>,
    pub compactions: u32,
    /// The server's own count of the prompt tokens of the last call, and how many messages the transcript held
    /// then (after DeepSeek Harness's token meter): the size estimate is that count plus a byte estimate of what
    /// was appended since, instead of a byte estimate of everything. On a CPU, where prefill is the cost,
    /// compacting one step early or late is the difference between a 3 s call and a 60 s one.
    anchor: Option<(usize, usize)>,
    /// Older observations cut short to stay under the budget before any compaction (model-free), with the
    /// bytes it saved.
    pub pruned_bytes: usize,
}

/// An observation longer than this is cut to `PRUNE_HEAD` + `PRUNE_TAIL` bytes when the transcript is over its
/// budget and that observation is not the newest (DeepSeek Harness prunes at 8,192 / 4,096 / 1,024 characters;
/// these are bytes, on a 2,600-token budget).
pub const PRUNE_OVER: usize = 1_200;

/// FR-473: what marks a message the ladder has already shortened, and the bytes of an older reply it keeps.
pub const LADDER_MARK: &str = "…removed…";
pub const LADDER_REPLY_HEAD: usize = 240;

impl Transcript {
    pub fn new(system: &str, first_user: String) -> Self {
        Transcript {
            system: system.to_string(),
            messages: vec![("user".into(), first_user)],
            compactions: 0,
            anchor: None,
            pruned_bytes: 0,
        }
    }

    /// The server reported `prompt_tokens` for a call made with the transcript as it is now: anchor the
    /// estimate on it. Called after a reply and before its exchange is appended.
    pub fn anchor(&mut self, prompt_tokens: usize) {
        self.anchor = Some((self.messages.len(), prompt_tokens));
    }

    /// Older observations (every user message but the task and the newest exchange) longer than `PRUNE_OVER`
    /// bytes are cut to their head and tail. Returns the bytes saved. The prefix cache is lost from the first
    /// cut message on, as it would be by a compaction, but the model keeps its recent history instead of a
    /// summary of it; the full text was already seen when it was fresh.
    pub fn prune_older(&mut self) -> usize {
        self.prune_older_over(PRUNE_OVER)
    }

    /// `prune_older` with the threshold given: an observation over `over` bytes keeps its first `over / 2` and last
    /// `over / 6` (600 and 200 at the default 1,200). The shipped 1,200 never engaged on the failures the agent is
    /// shown (the verifier's evidence reaches the model at about 930 bytes at most), which is why the threshold is
    /// a request setting.
    pub fn prune_older_over(&mut self, over: usize) -> usize {
        let (head, tail) = (over / 2, over / 6);
        let n = self.messages.len();
        if n < 4 {
            return 0;
        }
        let mut saved = 0;
        // Indices 1..n-2: after the task message, before the newest (assistant, user) exchange.
        for (role, content) in &mut self.messages[1..n.saturating_sub(2)] {
            if role != "user" || content.len() <= over || content.contains("…pruned…") {
                continue;
            }
            let head_end = crate::truncate::floor_boundary(content, head);
            let tail_start = crate::truncate::ceil_boundary(content, content.len() - tail);
            let removed = tail_start.saturating_sub(head_end);
            let cut = format!(
                "{}\n…pruned… ({removed} bytes of this older output left out)\n{}",
                &content[..head_end],
                &content[tail_start..]
            );
            saved += content.len().saturating_sub(cut.len());
            *content = cut;
        }
        if saved > 0 {
            self.pruned_bytes += saved;
            // The cut messages sit before the anchor, so the anchored count no longer describes them.
            self.anchor = None;
        }
        saved
    }

    /// FR-473: shorten the transcript oldest first until it is within `budget_tokens`, one level at a time, so
    /// that every older exchange is shortened a little before any is shortened a lot. The order of the levels is
    /// OpenCode's (`packages/core/src/session/compaction.ts`, `flattenAndDropOldest`, revision 3ddd198, MIT; no
    /// code copied): (1) older outputs are clipped to a head and a tail ([`Transcript::prune_older_over`]);
    /// (2) older outputs are replaced, oldest first, by their first line and a note; (3) older replies are
    /// clipped to their first [`LADDER_REPLY_HEAD`] bytes. The task message and the newest exchange are never
    /// touched. Returns the highest level used (0 = the transcript was left alone); a caller compacts when the
    /// transcript is still over its budget afterwards.
    pub fn shrink_ladder(&mut self, budget_tokens: usize, over: usize) -> u8 {
        if self.estimated_tokens() <= budget_tokens {
            return 0;
        }
        let mut level = 0;
        if self.prune_older_over(over) > 0 {
            level = 1;
        }
        let n = self.messages.len();
        if n < 4 {
            return level;
        }
        for (role, stage) in [("user", 2u8), ("assistant", 3u8)] {
            for i in 1..n - 2 {
                if self.estimated_tokens() <= budget_tokens {
                    return level;
                }
                let (r, content) = &mut self.messages[i];
                if r != role || content.contains(LADDER_MARK) {
                    continue;
                }
                let cut = if stage == 2 {
                    let first: String = content
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("")
                        .chars()
                        .take(120)
                        .collect();
                    format!(
                        "{first}\n{LADDER_MARK} ({} bytes of this older output left out)",
                        content.len()
                    )
                } else {
                    let head = crate::truncate::floor_boundary(content, LADDER_REPLY_HEAD);
                    format!(
                        "{}\n{LADDER_MARK} ({} bytes of this older reply left out)",
                        &content[..head],
                        content.len() - head
                    )
                };
                if cut.len() < content.len() {
                    self.pruned_bytes += content.len() - cut.len();
                    *content = cut;
                    self.anchor = None;
                    level = stage;
                }
            }
        }
        level
    }

    /// The request's messages: the system prompt, then the transcript in order.
    pub fn messages(&self) -> Vec<(String, String)> {
        let mut m = vec![("system".to_string(), self.system.clone())];
        m.extend(self.messages.iter().cloned());
        m
    }

    pub fn push(&mut self, role: &str, content: String) {
        self.messages.push((role.to_string(), content));
    }

    pub fn estimated_tokens(&self) -> usize {
        let bytes = |from: usize| {
            self.messages[from..]
                .iter()
                .map(|(_, c)| c.len() + 8)
                .sum::<usize>()
                / BYTES_PER_TOKEN
        };
        match self.anchor {
            Some((at, tokens)) if at <= self.messages.len() => tokens + bytes(at),
            _ => self.system.len() / BYTES_PER_TOKEN + bytes(0),
        }
    }

    /// Replace everything after the system prompt by one user message (the compacted state).
    pub fn compact(&mut self, first_user: String) {
        self.messages = vec![("user".into(), first_user)];
        self.compactions += 1;
        self.anchor = None;
    }
}

/// The task message: the same layout at the start and after a compaction, so the shared prefix (system
/// prompt, `Task:` and the task text) is reused by the cache in both cases.
pub fn task_message(
    task: &str,
    ws: &Workspace,
    max_file_bytes: usize,
    verdict: Option<(bool, Option<&str>)>,
    attempts: &[Attempt],
    max_evidence_bytes: usize,
) -> String {
    let mut s = format!(
        "Task:\n{task}\n\nWorkspace files:\n{}",
        workspace_view(ws, max_file_bytes)
    );
    if let Some((passed, evidence)) = verdict {
        s.push_str(&format!(
            "\nHidden tests on the current files: {}.",
            if passed { "passed" } else { "failed" }
        ));
        if let Some(e) = evidence {
            s.push_str(&format!(
                "\n<verifier_evidence>\n{}\n</verifier_evidence>",
                truncate_middle(e, max_evidence_bytes)
            ));
        }
    }
    if !attempts.is_empty() {
        // Open Math Harness's "already tried" list, in place of Codex's model-written summary.
        s.push_str("\n\nEarlier attempts (already tried; do something different):\n");
        for a in attempts {
            s.push_str(&format!(
                "{}. {}: {}\n",
                a.step,
                a.kind,
                one_line(&a.result, 200)
            ));
        }
    }
    s.push_str("\n\nReply with one action.");
    s
}

pub fn workspace_view(ws: &Workspace, max: usize) -> String {
    let mut s = String::new();
    for (p, c) in ws {
        s.push_str(&format!("--- {p}\n{}\n", truncate_middle(c, max)));
    }
    if s.is_empty() {
        s.push_str("(empty: solution.py does not exist yet)\n");
    }
    s
}

/// The first line that says something, cut to `max` bytes on a character boundary.
pub fn one_line(s: &str, max: usize) -> String {
    let joined: Vec<&str> = s
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(3)
        .collect();
    let line = joined.join(" | ");
    if line.len() <= max {
        return line;
    }
    let mut end = max;
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &line[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The estimate follows the server's count once a call reported one, and only the appended part is estimated.
    #[test]
    fn the_meter_anchors_on_the_reported_count() {
        let mut t = Transcript::new("sys", "task ".repeat(100));
        let before = t.estimated_tokens();
        assert!(before > 100);
        t.anchor(40);
        assert_eq!(t.estimated_tokens(), 40, "nothing appended since the count");
        t.push("assistant", "a".repeat(300));
        assert_eq!(t.estimated_tokens(), 40 + (300 + 8) / BYTES_PER_TOKEN);
        t.compact("task".into());
        assert!(t.estimated_tokens() < 40, "a compaction forgets the anchor");
    }

    /// Older long outputs are cut before any compaction; the task and the newest exchange stay whole.
    #[test]
    fn pruning_cuts_older_outputs_and_keeps_the_newest_exchange() {
        let mut t = Transcript::new("sys", "task".into());
        let long = "x".repeat(3_000);
        t.push("assistant", "a1".into());
        t.push("user", long.clone());
        t.push("assistant", "a2".into());
        t.push("user", long.clone());
        let saved = t.prune_older();
        assert!(saved > 2_000, "{saved}");
        let m = t.messages();
        assert_eq!(m[1].1, "task");
        assert!(
            m[3].1.contains("…pruned…") && m[3].1.len() < 1_000,
            "the older output is cut"
        );
        assert_eq!(m[5].1, long, "the newest output is whole");
        assert_eq!(
            t.prune_older(),
            0,
            "a second pass finds nothing left to cut"
        );
        assert_eq!(Transcript::new("s", "t".into()).prune_older(), 0);
    }

    fn ws() -> Workspace {
        [("solution.py".to_string(), "x = 1\n".to_string())].into()
    }

    #[test]
    fn appends_keep_the_prefix_and_compaction_keeps_the_task_prefix() {
        let first = task_message("Fix it.", &ws(), 100, Some((false, Some("boom"))), &[], 100);
        let mut t = Transcript::new("sys", first.clone());
        let before = t.messages();
        t.push("assistant", "a".into());
        t.push("user", "b".into());
        let after = t.messages();
        assert_eq!(
            after[..2],
            before[..],
            "earlier messages are never rewritten"
        );
        let attempts = vec![Attempt {
            step: 1,
            kind: "patch".into(),
            result: "The patch was not applied:\nFailed to find expected lines".into(),
        }];
        let changed: Workspace = [("solution.py".to_string(), "x = 2\n".to_string())].into();
        t.compact(task_message(
            "Fix it.",
            &changed,
            100,
            Some((false, None)),
            &attempts,
            100,
        ));
        let c = t.messages();
        assert_eq!(c.len(), 2);
        assert_eq!(t.compactions, 1);
        let shared = "Task:\nFix it.\n\nWorkspace files:\n--- solution.py\nx = ";
        assert!(c[1].1.starts_with(shared) && first.starts_with(shared));
        assert!(
            c[1].1
                .contains("1. patch: The patch was not applied: | Failed to find expected lines\n")
        );
    }

    /// FR-473: the ladder stops at the first level that fits, shortens the oldest first, and never touches the
    /// task or the newest exchange.
    #[test]
    fn the_ladder_shortens_oldest_first_and_only_as_far_as_needed() {
        let build = || {
            let mut t = Transcript::new("sys", "Task:\nFix it.".into());
            for i in 0..4 {
                t.push("assistant", format!("reply {i}\n{}", "r".repeat(600)));
                t.push("user", format!("output {i}\n{}", "o".repeat(900)));
            }
            t
        };
        let whole = build().estimated_tokens();
        // Within the budget: nothing happens.
        let mut t = build();
        assert_eq!(t.shrink_ladder(whole, 400), 0);
        assert_eq!(t.messages(), build().messages());
        // Level 1 is enough: outputs are clipped, none is removed.
        let mut t = build();
        assert_eq!(t.shrink_ladder(whole - 300, 400), 1);
        assert!(t.messages().iter().all(|(_, c)| !c.contains(LADDER_MARK)));
        // A tighter budget removes the oldest output first and leaves later ones clipped only.
        let mut t = build();
        let after_clip = {
            let mut c = build();
            c.prune_older_over(400);
            c.estimated_tokens()
        };
        assert_eq!(t.shrink_ladder(after_clip - 20, 400), 2);
        let m = t.messages();
        assert!(m[3].1.starts_with("output 0\n…removed…"), "{}", m[3].1);
        assert!(m[5].1.contains("…pruned…") && !m[5].1.contains(LADDER_MARK));
        // The tightest budget also clips older replies; the task and the newest exchange are whole.
        let mut t = build();
        assert_eq!(t.shrink_ladder(1, 400), 3);
        let m = t.messages();
        assert_eq!(m[1].1, "Task:\nFix it.");
        assert!(m[2].1.starts_with("reply 0\n") && m[2].1.contains(LADDER_MARK));
        let n = m.len();
        assert_eq!(m[n - 2].1.len(), "reply 3\n".len() + 600);
        assert_eq!(m[n - 1].1.len(), "output 3\n".len() + 900);
        assert!(t.estimated_tokens() < whole / 2);
        // Running it again changes nothing more.
        let again = t.messages();
        t.shrink_ladder(1, 400);
        assert_eq!(t.messages(), again);
    }

    #[test]
    fn an_empty_workspace_says_what_to_create_and_lines_are_cut_on_boundaries() {
        assert!(
            task_message("t", &Workspace::new(), 10, None, &[], 10)
                .contains("solution.py does not exist yet")
        );
        assert_eq!(one_line("ééé", 3), "é…");
        assert_eq!(one_line("\n a \n\n b \n", 50), "a | b");
    }
}
