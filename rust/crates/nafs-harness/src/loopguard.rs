//! FR-477: a guard against a model that alternates between the same few actions.
//!
//! Neither reference has a loop detector at the revisions read: OpenCode 3ddd198 keeps `doom_loop` only as a
//! legacy permission key (the detector of its earlier versions is gone), and Codex f8cc658 has none. This is
//! Nafs-Aql's own, written for the gap its two existing guards leave. The stall guard (Phase 16) ends a run
//! when consecutive steps fail the same way, and the repeat notice names an action sent three or five times.
//! Both look at one step at a time, so neither sees A, B, A, B: every step differs from the one before it, and
//! no failure repeats consecutively.
//!
//! The guard hashes each reply (whitespace collapsed) and looks at the end of the list for a block of two or
//! three actions that repeats back to back.
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cycle {
    /// Actions in the repeating block (2 or 3).
    pub period: usize,
    /// Times the block has now been sent back to back (at least 2).
    pub rounds: u32,
}

#[derive(Debug, Clone, Default)]
pub struct CycleGuard {
    history: Vec<u64>,
}

impl CycleGuard {
    /// Record a reply. Returns the cycle the history now ends in, if any (from the end of the second round on,
    /// at every step while it lasts).
    pub fn note(&mut self, action: &str) -> Option<Cycle> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for word in action.split_whitespace() {
            word.hash(&mut h);
        }
        self.history.push(h.finish());
        (2..=3).find_map(|period| {
            let rounds = self.rounds(period);
            (rounds >= 2).then_some(Cycle { period, rounds })
        })
    }

    /// How many times the last `period` actions repeat back to back at the end of the history. A block whose
    /// actions are all the same is not a cycle of this period (that is a plain repeat, the stall guard's).
    fn rounds(&self, period: usize) -> u32 {
        let n = self.history.len();
        if n < period * 2 {
            return 0;
        }
        let block = &self.history[n - period..];
        if block.iter().all(|x| *x == block[0]) {
            return 0;
        }
        let mut rounds = 1;
        let mut end = n - period;
        while end >= period && self.history[end - period..end] == *block {
            rounds += 1;
            end -= period;
        }
        rounds
    }
}

/// What the model is told when a cycle is seen.
pub fn cycle_notice(c: Cycle) -> String {
    format!(
        "\nYou are going round in a circle: the same {} actions, {} times over. Neither fixes the task. Do something you have not tried.",
        c.period, c.rounds
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(g: &mut CycleGuard, actions: &[&str]) -> Vec<Option<Cycle>> {
        actions.iter().map(|a| g.note(a)).collect()
    }

    #[test]
    fn an_alternation_is_seen_when_the_second_round_ends() {
        let mut g = CycleGuard::default();
        let seen = feed(&mut g, &["A", "B", "A", "B", "A", "B"]);
        assert_eq!(seen[..3], [None, None, None]);
        assert_eq!(
            seen[3],
            Some(Cycle {
                period: 2,
                rounds: 2
            })
        );
        assert_eq!(
            seen[5],
            Some(Cycle {
                period: 2,
                rounds: 3
            })
        );
    }

    #[test]
    fn a_cycle_of_three_is_seen_and_whitespace_does_not_hide_it() {
        let mut g = CycleGuard::default();
        let seen = feed(&mut g, &["A", "B", "C", "A ", " B", "C\n"]);
        assert_eq!(
            seen[5],
            Some(Cycle {
                period: 3,
                rounds: 2
            })
        );
    }

    #[test]
    fn progress_and_plain_repeats_are_not_cycles() {
        let mut g = CycleGuard::default();
        assert!(
            feed(&mut g, &["A", "B", "C", "D", "A", "E"])
                .iter()
                .all(Option::is_none)
        );
        let mut g = CycleGuard::default();
        assert!(
            feed(&mut g, &["A", "A", "A", "A", "A", "A"])
                .iter()
                .all(Option::is_none)
        );
        let mut g = CycleGuard::default();
        // A cycle that is broken starts over.
        let seen = feed(&mut g, &["A", "B", "A", "B", "X", "A", "B"]);
        assert!(seen[3].is_some() && seen[4].is_none() && seen[6].is_none());
    }
}
