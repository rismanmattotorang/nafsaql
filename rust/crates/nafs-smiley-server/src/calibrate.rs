//! Timing this computer with its own model (Phase 49): how many threads write, how many read, and whether drafts pay.
//!
//! Each candidate takes turns with the best setting so far, five rounds with the order swapped every round, so that
//! whatever else the machine does falls on both. It replaces the setting only when the median of the rounds is more than
//! 3 % faster and four of the five agree. Trials run on the engine's own thread while nobody is being answered, one at a
//! time: a question waits for one trial at most, and the run goes on after it.

use crate::speed::{cores, cpu_name};
use serde_json::{json, Value};
use smiley_core::model::Model;
use smiley_core::prefix::Owner;
use smiley_core::serve::{Engine, SlotCfg};
use smiley_core::template::Template;
use std::path::PathBuf;
use std::sync::Arc;

const ROUNDS: usize = 5;
/// How much faster a candidate must be, and how much slower other text may become when drafts are on.
const GAIN: f64 = 1.03;
const LOSS: f64 = 1.02;
const WRITE_TOKENS: usize = 16;
const READ_TOKENS: usize = 192;
const DRAFT_TOKENS: usize = 64;
/// The caches of trials are dropped by this name, and never written to disk.
const TAG: u64 = u64::MAX;

const COPY_TEXT: &str = "Repeat this list exactly, line by line, without any other words.\n\nparis = 48.8566, 2.3522\n\
london = 51.5072, -0.1276\njakarta = -6.2088, 106.8456\ntokyo = 35.6762, 139.6503\ncairo = 30.0444, 31.2357\n\
lima = -12.0464, -77.0428\noslo = 59.9139, 10.7522\nquito = -0.1807, -78.4678\n";
const OPEN_TEXT: &str =
    "Write a short story about a lighthouse keeper who finds a letter in a bottle.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub threads: usize,
    pub prefill_threads: usize,
    pub speculate: bool,
}

impl Settings {
    fn json(&self) -> Value {
        json!({"threads": self.threads, "prefill_threads": self.prefill_threads, "speculate": self.speculate})
    }

    fn read(v: &Value) -> Option<Settings> {
        let n = |k: &str| {
            v[k].as_u64()
                .filter(|n| (1..=1024).contains(n))
                .map(|n| n as usize)
        };
        Some(Settings {
            threads: n("threads")?,
            prefill_threads: n("prefill_threads")?,
            speculate: v["speculate"].as_bool()?,
        })
    }

    fn apply(&self, e: &mut Engine) {
        e.set_threads(self.threads, self.prefill_threads);
        e.speculate = self.speculate;
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    Writing,
    Reading,
    /// Drafts, on text that repeats and on text that does not.
    Copying,
    Composing,
}

impl What {
    fn name(self) -> &'static str {
        match self {
            What::Writing => "threads that write",
            What::Reading => "threads that read",
            What::Copying => "drafts on copied text",
            What::Composing => "drafts on new text",
        }
    }
}

struct Comparison {
    what: What,
    candidate: Settings,
    /// Seconds per token of the best setting and of the candidate, one pair a round.
    pairs: Vec<(f64, f64)>,
    first: Option<f64>,
}

struct Run {
    best: Settings,
    before: Settings,
    queue: Vec<(What, usize)>,
    now: Option<Comparison>,
    done: usize,
    of: usize,
    results: Vec<Value>,
    /// Drafts were faster on copied text; they still have to cost nothing on new text.
    copy_gain: bool,
}

pub struct Calibrator {
    model: Arc<Model>,
    template: Template,
    file: Option<PathBuf>,
    /// The settings of the command line, which a calibration replaces.
    pub defaults: Settings,
    run: Option<Run>,
    /// The result in use, or why the last run gave none.
    last: Option<Value>,
    error: Option<String>,
    salt: u32,
}

/// What a result is valid for (FR-E51): this CPU with these cores and kernels, this model file, this engine version.
fn key(model: &Model) -> Value {
    let raw = model.gguf().raw();
    let head = smiley_core::lbq::crc32c(&raw[..raw.len().min(1 << 20)]);
    json!({"cpu": cpu_name(), "cores": cores(), "kernels": smiley_core::simd_name(),
        "model_bytes": raw.len(), "model_header": head, "engine": env!("CARGO_PKG_VERSION")})
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// The median speed-up of the second of each pair over the first, and whether most rounds agree that there is one.
fn speedup(pairs: &[(f64, f64)]) -> (f64, bool) {
    let r: Vec<f64> = pairs.iter().map(|(a, b)| a / b).collect();
    let agree = r.iter().filter(|&&x| x > 1.0).count();
    (median(r), agree + 1 >= pairs.len())
}

impl Calibrator {
    pub fn new(model: Arc<Model>, template: Template, file: Option<PathBuf>) -> Calibrator {
        let last = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .filter(|v| v["key"] == key(&model) && Settings::read(&v["settings"]).is_some());
        Calibrator {
            model,
            template,
            file,
            defaults: Settings {
                threads: 1,
                prefill_threads: 1,
                speculate: false,
            },
            run: None,
            last,
            error: None,
            salt: 0,
        }
    }

    /// The settings of a result that holds for this computer.
    pub fn settings(&self) -> Option<Settings> {
        Settings::read(&self.last.as_ref()?["settings"])
    }

    pub fn in_use(&self) -> bool {
        self.last.is_some()
    }

    pub fn running(&self) -> bool {
        self.run.is_some()
    }

    pub fn start(&mut self, e: &Engine) -> Result<(), String> {
        if self.run.is_some() {
            return Err("a calibration is already running".into());
        }
        let (threads, prefill_threads) = e.threads();
        let before = Settings {
            threads,
            prefill_threads,
            speculate: e.speculate,
        };
        let n = cores();
        let mut queue = Vec::new();
        for (what, now) in [(What::Writing, threads), (What::Reading, prefill_threads)] {
            let mut c = vec![n, n.saturating_sub(1).max(1), n.div_ceil(2)];
            c.sort_unstable();
            c.dedup();
            queue.extend(c.into_iter().filter(|&c| c != now).map(|c| (what, c)));
        }
        queue.extend([(What::Copying, 0), (What::Composing, 0)]);
        queue.reverse();
        self.error = None;
        self.run = Some(Run {
            best: before,
            before,
            of: queue.len() * ROUNDS * 2,
            queue,
            now: None,
            done: 0,
            results: Vec::new(),
            copy_gain: false,
        });
        Ok(())
    }

    /// End a run without a result; the engine goes back to what it had.
    pub fn stop(&mut self, e: &mut Engine) {
        if let Some(r) = self.run.take() {
            r.before.apply(e);
            e.reset_speculation();
            self.error = Some("stopped".into());
        }
    }

    pub fn status(&self) -> Value {
        match &self.run {
            Some(r) => json!({"state": "running", "done": r.done, "of": r.of,
                "timing": r.now.as_ref().map(|c| c.what.name()), "result": self.last}),
            None => {
                json!({"state": if self.error.is_some() { "stopped" } else if self.last.is_some() { "done" } else { "never" },
                "error": self.error, "result": self.last})
            }
        }
    }

    /// Run one trial. The engine must have nothing to do.
    pub fn advance(&mut self, e: &mut Engine) {
        let Some(mut r) = self.run.take() else { return };
        if r.now.is_none() {
            let Some((what, n)) = r.queue.pop() else {
                self.finish(e, r);
                return;
            };
            let mut candidate = r.best;
            match what {
                What::Writing => candidate.threads = n,
                What::Reading => candidate.prefill_threads = n,
                What::Copying | What::Composing => {
                    r.best.speculate = false;
                    candidate.speculate = true;
                }
            }
            r.now = Some(Comparison {
                what,
                candidate,
                pairs: Vec::new(),
                first: None,
            });
        }
        let Some(mut c) = r.now.take() else { return };
        // Best then candidate, then candidate then best, and so on.
        let swapped = c.pairs.len() % 2 == 1;
        let best_now = c.first.is_none() != swapped;
        let s = if best_now { r.best } else { c.candidate };
        s.apply(e);
        let t = match self.trial(e, c.what) {
            Ok(t) => t,
            Err(why) => {
                r.before.apply(e);
                self.error = Some(why);
                return;
            }
        };
        r.done += 1;
        match c.first.take() {
            None => c.first = Some(t),
            Some(first) => c.pairs.push(if swapped { (t, first) } else { (first, t) }),
        }
        if c.pairs.len() < ROUNDS {
            r.now = Some(c);
        } else {
            let (gain, agree) = speedup(&c.pairs);
            let faster = gain > GAIN && agree;
            let kept = match c.what {
                What::Copying => {
                    r.copy_gain = faster;
                    false
                }
                What::Composing => r.copy_gain && 1.0 / gain <= LOSS,
                _ => faster,
            };
            let col = |f: fn(&(f64, f64)) -> f64| median(c.pairs.iter().map(f).collect());
            r.results.push(
                json!({"what": c.what.name(), "from": r.best.json(), "to": c.candidate.json(),
                "ms_per_token_before": col(|p| p.0) * 1e3, "ms_per_token_after": col(|p| p.1) * 1e3,
                "speedup": gain, "faster": faster, "kept": kept}),
            );
            if kept {
                r.best = c.candidate;
            }
        }
        self.run = Some(r);
    }

    fn finish(&mut self, e: &mut Engine, r: Run) {
        r.best.apply(e);
        e.reset_speculation();
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let v = json!({"key": key(&self.model), "settings": r.best.json(), "before": r.before.json(),
            "defaults": self.defaults.json(), "measured": r.results, "at": at});
        if let Some(f) = &self.file {
            let tmp = f.with_extension("tmp");
            let write = || -> std::io::Result<()> {
                if let Some(d) = f.parent() {
                    std::fs::create_dir_all(d)?;
                }
                std::fs::write(&tmp, format!("{v:#}\n"))?;
                std::fs::rename(&tmp, f)
            };
            if let Err(why) = write() {
                tracing::warn!("the calibration was not saved: {}: {why}", f.display());
            }
        }
        self.last = Some(v);
    }

    /// Seconds per token of one short request.
    fn trial(&mut self, e: &mut Engine, what: What) -> Result<f64, String> {
        self.salt += 1;
        let tk = &self.model.tk;
        let (prompt, tokens) = match what {
            What::Writing => (tk.encode(OPEN_TEXT), WRITE_TOKENS + 1),
            // Different every time from its first tokens on, so that nothing kept is reused.
            What::Reading => {
                let mut p = tk.encode(&format!("{} {}", self.salt, self.salt * 7919));
                let text = tk.encode(COPY_TEXT);
                p.extend(text.iter().cycle().take(READ_TOKENS));
                (p, 1)
            }
            What::Copying | What::Composing => {
                let text = if what == What::Copying {
                    COPY_TEXT
                } else {
                    OPEN_TEXT
                };
                let p =
                    smiley_core::serve::chat_prompt(self.template, None, &[], text, false, None);
                (tk.encode(&p), DRAFT_TOKENS)
            }
        };
        e.reset_speculation();
        let cfg = SlotCfg {
            max_tokens: tokens,
            owner: Owner {
                tag: TAG,
                store: false,
            },
            ..SlotCfg::default()
        };
        e.admit(prompt, cfg).map_err(|(_, why)| why)?;
        // The first token comes with the prompt; what follows it is timed.
        let (mut first, mut count, mut read) = (None, 0usize, 0.0);
        while e.active() > 0 {
            for em in e.step() {
                count += 1;
                if let Some(smiley_core::serve::Finish::Error(why)) = em.finish {
                    return Err(why);
                }
                if let Some(c) = &em.cost {
                    read = c.prefill_s / c.prefilled.max(1) as f64;
                }
                first.get_or_insert_with(std::time::Instant::now);
            }
        }
        let wrote = first.map_or(0.0, |t| t.elapsed().as_secs_f64());
        e.forget_memory(TAG);
        Ok(match what {
            What::Reading => read,
            _ => wrote / count.saturating_sub(1).max(1) as f64,
        }
        .max(1e-9))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smiley_core::kv::KvPrec;

    #[test]
    fn a_candidate_needs_the_median_and_most_rounds() {
        let (g, agree) = speedup(&[(1.1, 1.0); 5]);
        assert!(g > GAIN && agree);
        let (_, agree) = speedup(&[(1.5, 1.0), (1.5, 1.0), (1.5, 1.0), (0.9, 1.0), (0.9, 1.0)]);
        assert!(!agree, "two of five rounds disagree");
        let (g, _) = speedup(&[(1.02, 1.0); 5]);
        assert!(g < GAIN);
    }

    fn rig(file: Option<PathBuf>) -> (Calibrator, Engine) {
        let m = smiley_core::tiny::model(1);
        let e = Engine::new(m.clone(), 1, 1024, 2, KvPrec::F16, 1 << 24);
        (Calibrator::new(m, Template::Qwen3, file), e)
    }

    #[test]
    fn a_run_ends_with_a_result_that_holds_until_something_changes() {
        let f = std::env::temp_dir().join(format!("nafs-cal-{}/c.json", std::process::id()));
        let (mut c, mut e) = rig(Some(f.clone()));
        assert_eq!(c.status()["state"], "never");
        c.start(&e).unwrap();
        assert!(c.start(&e).is_err(), "one at a time");
        let mut n = 0;
        while c.running() {
            c.advance(&mut e);
            n += 1;
            assert!(n < 1000);
        }
        let s = c.status();
        assert_eq!(s["state"], "done", "{s}");
        assert_eq!(e.prefix_stats().0, 0, "trials leave nothing in memory");
        let chosen = c.settings().unwrap();
        assert_eq!(e.threads(), (chosen.threads, chosen.prefill_threads));
        // The next start reads it; another engine version, model or computer does not.
        let again = Calibrator::new(c.model.clone(), Template::Qwen3, Some(f.clone()));
        assert_eq!(again.settings(), Some(chosen));
        let other = smiley_core::tiny::model(2);
        // (the tiny models differ only in their weights, so change what the file says instead)
        let text = std::fs::read_to_string(&f).unwrap();
        for (a, b) in [
            (env!("CARGO_PKG_VERSION"), "0.0.1"),
            ("\"model_bytes\": ", "\"model_bytes\": 1"),
            ("\"cores\": ", "\"cores\": 9"),
        ] {
            assert!(text.contains(a));
            std::fs::write(&f, text.replace(a, b)).unwrap();
            assert!(!Calibrator::new(c.model.clone(), Template::Qwen3, Some(f.clone())).in_use());
        }
        std::fs::write(&f, "{ not json").unwrap();
        assert!(!Calibrator::new(other, Template::Qwen3, Some(f.clone())).in_use());
        std::fs::remove_dir_all(f.parent().unwrap()).unwrap();
    }

    #[test]
    fn stopping_puts_the_engine_back() {
        let (mut c, mut e) = rig(None);
        let before = (e.threads(), e.speculate);
        c.start(&e).unwrap();
        for _ in 0..7 {
            c.advance(&mut e);
        }
        c.stop(&mut e);
        assert!(!c.running() && !c.in_use());
        assert_eq!((e.threads(), e.speculate), before);
        assert_eq!(c.status()["state"], "stopped");
    }
}
