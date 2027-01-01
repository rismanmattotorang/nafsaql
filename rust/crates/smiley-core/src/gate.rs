// nafs-aql: Phase 49, after LiteRT-LM's `mtp_gating_policy` (Apache-2.0): the idea, not the code.
//! Whether guessing ahead is paying for itself, from what this machine measures while it serves.
//!
//! `session::choose_k` prices one draft before it is verified. This looks at what came out: seconds per token of the
//! rounds that carried a draft against seconds per token of the plain steps between them. When drafts cost more,
//! they stop, and a short trial now and then finds out whether that has changed.

/// Weight of a new sample in the running averages.
const ALPHA: f64 = 0.1;
/// How much worse (or, to resume, better) drafting must be before the gate acts: the noise of a shared machine.
const BAND: f64 = 0.05;
const MIN_SAMPLES: u32 = 16;
/// Rounds in a trial, and the plain steps between trials: the first wait, the usual limit, and the limit after the
/// gate opened and had to close again at once.
const TRIAL: u32 = 4;
const WAIT: u32 = 64;
const WAIT_MAX: u32 = 128;
const WAIT_FLAP: u32 = 512;

#[derive(Debug, Clone, Copy, Default)]
struct Mean {
    v: f64,
    n: u32,
}

impl Mean {
    fn add(&mut self, x: f64) {
        self.v = if self.n == 0 {
            x
        } else {
            self.v + ALPHA * (x - self.v)
        };
        self.n += 1;
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Open,
    Shut { steps: u32 },
    Trial { rounds: u32, secs: f64, tokens: f64 },
}

#[derive(Debug, Clone)]
pub struct SpecGate {
    phase: Phase,
    plain: Mean,
    secs: Mean,
    tokens: Mean,
    wait: u32,
    /// Rounds since the gate last opened, to tell a relapse from a change in the text.
    since_open: u32,
    pub closed: u64,
    pub opened: u64,
}

impl Default for SpecGate {
    fn default() -> Self {
        SpecGate {
            phase: Phase::Open,
            plain: Mean::default(),
            secs: Mean::default(),
            tokens: Mean::default(),
            wait: WAIT,
            since_open: u32::MAX,
            closed: 0,
            opened: 0,
        }
    }
}

impl SpecGate {
    /// Whether the next step may carry a draft.
    pub fn allow(&self) -> bool {
        !matches!(self.phase, Phase::Shut { .. })
    }

    /// Seconds per token of plain steps, and of rounds with a draft (`None` until there are some).
    pub fn costs(&self) -> (Option<f64>, Option<f64>) {
        (
            (self.plain.n > 0).then_some(self.plain.v),
            (self.secs.n > 0).then_some(self.secs.v / self.tokens.v),
        )
    }

    /// A plain step: one token.
    pub fn plain(&mut self, secs: f64) {
        self.plain.add(secs);
        if let Phase::Shut { steps } = &mut self.phase {
            *steps += 1;
            if *steps >= self.wait {
                self.phase = Phase::Trial {
                    rounds: 0,
                    secs: 0.0,
                    tokens: 0.0,
                };
            }
        }
    }

    /// A round that carried a draft and gave `tokens` tokens.
    pub fn round(&mut self, secs: f64, tokens: usize) {
        match &mut self.phase {
            Phase::Open => {
                self.secs.add(secs);
                self.tokens.add(tokens as f64);
                self.since_open = self.since_open.saturating_add(1);
                let ready = self.secs.n >= MIN_SAMPLES && self.plain.n >= MIN_SAMPLES;
                if ready && self.secs.v / self.tokens.v > self.plain.v * (1.0 + BAND) {
                    self.wait = if self.since_open <= 2 * MIN_SAMPLES {
                        (self.wait * 2).min(WAIT_FLAP)
                    } else {
                        WAIT
                    };
                    self.phase = Phase::Shut { steps: 0 };
                    self.closed += 1;
                }
            }
            Phase::Trial {
                rounds,
                secs: s,
                tokens: t,
            } => {
                *rounds += 1;
                *s += secs;
                *t += tokens as f64;
                if *rounds >= TRIAL {
                    if *s / *t < self.plain.v * (1.0 - BAND) {
                        // A fresh start: the averages that shut the gate belong to other text.
                        let (s, t) = (*s / TRIAL as f64, *t / TRIAL as f64);
                        self.secs = Mean { v: s, n: TRIAL };
                        self.tokens = Mean { v: t, n: TRIAL };
                        self.phase = Phase::Open;
                        self.since_open = 0;
                        self.opened += 1;
                    } else {
                        self.wait = (self.wait * 2).min(WAIT_MAX.max(self.wait));
                        self.phase = Phase::Shut { steps: 0 };
                    }
                }
            }
            Phase::Shut { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` steps of a text on which a round of a draft costs `r` plain steps and gives `t` tokens.
    fn run(g: &mut SpecGate, n: usize, r: f64, t: usize) -> usize {
        let mut drafted = 0;
        for i in 0..n {
            if g.allow() && i % 2 == 0 {
                g.round(0.1 * r, t);
                drafted += 1;
            } else {
                g.plain(0.1);
            }
        }
        drafted
    }

    #[test]
    fn it_stays_open_while_drafts_pay_and_inside_the_band() {
        let mut g = SpecGate::default();
        assert_eq!(run(&mut g, 400, 1.6, 4), 200);
        assert_eq!(run(&mut g, 400, 1.03, 1), 200, "3 % is noise");
        assert!(g.allow());
    }

    #[test]
    fn it_shuts_when_drafts_cost_and_tries_ever_less_often() {
        let mut g = SpecGate::default();
        run(&mut g, 64, 1.5, 1);
        assert!(!g.allow());
        let drafted = run(&mut g, 2000, 1.5, 1);
        assert!(
            (16..=80).contains(&drafted),
            "{drafted} trial rounds in 2000 steps"
        );
        assert_eq!(g.opened, 0);
        // The text changes: the next trial opens it, and it stays open.
        run(&mut g, 400, 1.5, 4);
        assert!(g.allow() && g.opened == 1);
    }

    #[test]
    fn a_relapse_waits_longer() {
        let mut g = SpecGate::default();
        run(&mut g, 64, 1.5, 1);
        run(&mut g, 300, 1.5, 4);
        assert!(g.allow());
        g.since_open = 0;
        run(&mut g, 80, 3.0, 1);
        assert!(!g.allow());
        assert!(g.wait > WAIT, "{}", g.wait);
    }
}
