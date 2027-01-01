//! Phase 40, the personal harness (after HyperHarness, arXiv 2611.29062) in the orchestrator: which generator is in
//! force, what a request's program adds to the prompt, and the two ways a program is built (by rule, and by
//! System 2 while the machine is idle). The program form, the interpreter and the check are `nafs_persona`'s; the
//! storage and the ranking are `nafs_memory`'s.

use crate::backend::{CancelFlag, GenRequest};
use crate::config::Config;
use crate::orchestrator::{delimit, Orchestrator};
use nafs_memory::persona::{blocks, Assembled, StoredPersona};
use nafs_memory::recall::RecallOpts;
use nafs_persona::construct::{parse_reply, prompt, repair_message, rules, CONSTRUCTOR_SYSTEM};
use nafs_persona::{check, digest, GeneratorSpec, Limits, Program};
use nafs_types::{now_utc, Message, NafsError, Result, Rfc3339Ext};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

/// The generator in force: the file `[persona] generator` names when it is there and valid, else the built-in one.
/// A file that is there but not valid is reported and not used.
pub fn load_generator(cfg: &Config) -> GeneratorSpec {
    let path = cfg.persona.generator.trim();
    if path.is_empty() {
        return GeneratorSpec::selected();
    }
    match std::fs::read_to_string(path) {
        Err(_) => GeneratorSpec::selected(),
        Ok(text) => {
            // The file holds the generator under "generator", beside the record of its selection.
            let parsed = serde_json::from_str::<Value>(&text)
                .map_err(|e| e.to_string())
                .and_then(|v| {
                    let g = v.get("generator").cloned().unwrap_or(v);
                    GeneratorSpec::from_json(&g.to_string())
                });
            match parsed {
                Ok(g) => g,
                Err(e) => {
                    tracing::warn!(path, error = %e, "the personal-harness generator file is not valid; the built-in generator is used");
                    GeneratorSpec::selected()
                }
            }
        }
    }
}

/// The recall options a request runs with, from `[recall]`.
pub fn recall_opts(cfg: &Config) -> RecallOpts {
    RecallOpts {
        limit: cfg.recall.limit,
        min_score: cfg.recall.min_score,
        half_life_days: cfg.recall.half_life_days,
        budget_chars: cfg.recall.budget_chars,
        ..Default::default()
    }
}

/// What a program added to one prompt: the text to append, and the row for the reply's sources.
pub struct PersonalContext {
    /// Delimited blocks, each preceded by a blank line; empty when the program added nothing.
    pub text: String,
    pub source: Value,
    pub records: usize,
}

/// The prompt text and the source row of what a program assembled.
pub fn personal_context(a: &Assembled, budget_chars: usize, ms: u64) -> PersonalContext {
    let (records, guide) = blocks(a);
    let mut text = String::new();
    if let Some(b) = records {
        text.push_str("\n\n");
        text.push_str(&delimit("recalled", &b, budget_chars + 400));
    }
    if let Some(b) = guide {
        text.push_str("\n\n");
        text.push_str(&delimit("guidance", &b, 1200));
    }
    PersonalContext {
        text,
        records: a.items.len(),
        source: json!({"persona": {
            "rule": a.plan.name,
            "history": a.plan.history,
            "queries": a.plan.queries.iter().map(|q| q.chars().take(160).collect::<String>()).collect::<Vec<_>>(),
            "top_k": a.plan.top_k,
            "records": a.items.len(),
            "dropped": a.dropped,
            "guidance": a.guidance.text,
            "chars": a.chars(),
            "ms": ms,
        }}),
    }
}

/// What a build did.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PersonaBuild {
    /// A program was stored.
    pub stored: bool,
    pub constructor: String,
    pub items: usize,
    /// Why nothing was stored, or what the model's rounds were refused for.
    pub reasons: Vec<String>,
    pub rounds: u32,
    pub builder_tokens: u32,
    pub ms: u64,
    pub personal: bool,
}

impl Orchestrator {
    /// The program a personal request runs with: `None` when the feature is off, nothing is stored, or what is
    /// stored does not pass the host's limits (then the shared workflow answers, unchanged).
    pub fn persona_program(&self) -> Option<StoredPersona> {
        if !self.cfg.persona.enabled {
            return None;
        }
        let sp = self.store.persona_get().ok().flatten()?;
        if !sp.program.validate(&self.persona_limits).is_empty() {
            tracing::warn!(
                "the stored personal harness is outside the host's limits and is not used"
            );
            return None;
        }
        Some(sp)
    }

    /// Whether a build is due: nothing stored and enough history; the history grew by `rebuild_after`; or the
    /// generator changed since the build.
    pub fn persona_due(&self) -> bool {
        let cfg = &self.cfg.persona;
        if !cfg.enabled || !cfg.build {
            return false;
        }
        let Ok(held) = self.store.episode_count() else {
            return false;
        };
        match self.store.persona_get().ok().flatten() {
            None => held >= cfg.min_episodes.max(1),
            Some(sp) => {
                held >= sp.items + cfg.rebuild_after.max(1)
                    || sp.generator != self.persona_generator.hash()
            }
        }
    }

    /// Build the program by rule from the stored history and store it. No model. A program that fails the check is
    /// not stored: the neutral program is, with the reasons, so the same history is not tried again and again.
    pub fn persona_build_rules(&self) -> Result<PersonaBuild> {
        let t0 = Instant::now();
        let now = now_utc();
        let history = self.store.persona_history(now)?;
        let (g, lim) = (&self.persona_generator, &self.persona_limits);
        let d = digest(&history);
        let mut program = rules(&d, g, lim);
        let mut rep = check(&program, &history, &d, g, lim, self.cfg.recall.budget_chars);
        let mut reasons = Vec::new();
        if !rep.ok {
            reasons = rep.errors.clone();
            program = Program::neutral();
            rep = check(&program, &history, &d, g, lim, self.cfg.recall.budget_chars);
        }
        let personal = !program.is_neutral();
        self.store.persona_put(&StoredPersona {
            program,
            built_at: now.to_rfc3339(),
            items: history.len(),
            constructor: "rules".into(),
            generator: g.hash(),
            report: json!({"check": rep, "digest": d.summary(), "refused": reasons, "ms": t0.elapsed().as_millis() as u64}),
        })?;
        metrics::counter!("nafs_persona_builds_total", "constructor" => "rules").increment(1);
        Ok(PersonaBuild {
            stored: true,
            constructor: "rules".into(),
            items: history.len(),
            reasons,
            rounds: 0,
            builder_tokens: 0,
            ms: t0.elapsed().as_millis() as u64,
            personal,
        })
    }

    /// Let System 2 write the program (spec FR-PH-22): it reads the digest and the rules program, and what it
    /// returns is stored only after the host check; a refused reply goes back with the reason for at most
    /// `[persona] repairs` further rounds. With `force` false any arriving request cancels the build. The rules
    /// program stays when no round passes.
    pub async fn persona_build_model(&self, force: bool) -> Result<PersonaBuild> {
        let now = now_utc();
        let history = self.store.persona_history(now)?;
        self.persona_construct_model(&history, force)
            .await
            .map(|(build, program, report)| {
                if let Some(program) = program {
                    let stored = self.store.persona_put(&StoredPersona {
                        program,
                        built_at: now.to_rfc3339(),
                        items: history.len(),
                        constructor: "model".into(),
                        generator: self.persona_generator.hash(),
                        report,
                    });
                    if let Err(e) = stored {
                        tracing::warn!(error = %e, "the personal harness could not be stored");
                    }
                }
                build
            })
    }

    /// The model constructor on a supplied history: the build record, the accepted program if a round passed, and
    /// the report to store with it. Stores nothing.
    pub async fn persona_construct_model(
        &self,
        history: &[nafs_persona::HistoryItem],
        force: bool,
    ) -> Result<(PersonaBuild, Option<Program>, Value)> {
        let t0 = Instant::now();
        let cfg = &self.cfg.persona;
        let (g, lim) = (&self.persona_generator, &self.persona_limits);
        let d = digest(history);
        let start = rules(&d, g, lim);
        let mut build = PersonaBuild {
            constructor: "model".into(),
            items: history.len(),
            ..Default::default()
        };
        let inflight = self.inflight.clone();
        let cancel =
            (!force).then(|| CancelFlag(Arc::new(move || inflight.load(Ordering::SeqCst) > 0)));
        let pair = self.active();
        let mut messages = vec![
            Message {
                role: "system".into(),
                content: CONSTRUCTOR_SYSTEM.to_string(),
            },
            Message {
                role: "user".into(),
                content: prompt(&d, &start, lim, cfg.digest_chars),
            },
        ];
        let mut accepted: Option<(Program, nafs_persona::CheckReport)> = None;
        for round in 1..=cfg.repairs + 1 {
            build.rounds = round;
            let req = GenRequest {
                messages: messages.clone(),
                max_tokens: cfg.build_max_tokens,
                temperature: 0.4,
                top_p: 0.95,
                thinking: Some(true),
                thinking_budget: Some(cfg.build_thinking_budget),
                cancel: cancel.clone(),
                idle_timeout_ms: Some(cfg.build_idle_timeout_s.max(1) * 1000),
                ..Default::default()
            };
            // Streamed, like the reasoning cache's builder: a build can take minutes on this machine.
            let mut sink = |_: &str, _: bool| {};
            let out = match pair.s2.stream(&req, &mut sink).await {
                Ok(o) => o,
                Err(e) => {
                    build
                        .reasons
                        .push(format!("round {round}: System 2 failed: {e}"));
                    break;
                }
            };
            build.builder_tokens += out.completion_tokens;
            if cancel.as_ref().is_some_and(CancelFlag::is_set) {
                build
                    .reasons
                    .push(format!("round {round}: cancelled by a request"));
                break;
            }
            let errors = match parse_reply(&out.content) {
                Err(e) => vec![e],
                Ok(p) => {
                    let rep = check(&p, history, &d, g, lim, self.cfg.recall.budget_chars);
                    if rep.ok && rep.personal {
                        accepted = Some((p, rep));
                        break;
                    }
                    if rep.ok {
                        vec!["the program has no rule at all; write route, keep and guidance rules for this person".to_string()]
                    } else {
                        rep.errors
                    }
                }
            };
            build
                .reasons
                .push(format!("round {round}: {}", errors.join("; ")));
            messages.push(Message {
                role: "assistant".into(),
                content: out.content.chars().take(6000).collect(),
            });
            messages.push(Message {
                role: "user".into(),
                content: repair_message(&errors),
            });
        }
        build.ms = t0.elapsed().as_millis() as u64;
        metrics::counter!("nafs_persona_builds_total", "constructor" => "model").increment(1);
        match accepted {
            Some((program, rep)) => {
                build.stored = true;
                build.personal = true;
                let report = json!({"check": rep, "digest": d.summary(), "rounds": build.rounds,
                    "refused": build.reasons, "builder_tokens": build.builder_tokens, "ms": build.ms});
                Ok((build, Some(program), report))
            }
            None => Ok((build, None, Value::Null)),
        }
    }

    /// One look by the idle worker: when a build is due the rules program is written (milliseconds), and with
    /// `[persona] constructor = "model"` System 2 then improves it, unless a request arrives. `None` when nothing
    /// was due.
    pub async fn run_one_persona_build(&self) -> Option<PersonaBuild> {
        if !self.persona_due() {
            // A rules program waiting for its model pass (an earlier pass was cancelled).
            let waiting = self.cfg.persona.enabled
                && self.cfg.persona.build
                && self.cfg.persona.constructor == "model"
                && self.store.persona_get().ok().flatten().is_some_and(|sp| {
                    sp.constructor == "rules" && sp.report["model_tried"].is_null()
                });
            if !waiting {
                return None;
            }
        } else {
            match self.persona_build_rules() {
                Ok(b) => {
                    tracing::info!(
                        items = b.items,
                        personal = b.personal,
                        ms = b.ms,
                        "personal harness built by rule"
                    );
                    if self.cfg.persona.constructor != "model" {
                        return Some(b);
                    }
                }
                Err(e) => {
                    tracing::warn!(error = %e, "the personal harness could not be built");
                    return None;
                }
            }
        }
        if self.inflight.load(Ordering::SeqCst) > 0 {
            return None;
        }
        match self.persona_build_model(false).await {
            Ok(b) => {
                // A request that arrived, or System 2 failing (a timeout on a busy host), is no verdict on this
                // history: the build is tried again at the next idle moment.
                let transient = b
                    .reasons
                    .iter()
                    .any(|r| r.contains("cancelled") || r.contains("System 2 failed"));
                if !b.stored && !transient {
                    // Tried and refused: remember that, so the same history is not sent to the model again.
                    if let Ok(Some(mut sp)) = self.store.persona_get() {
                        sp.report["model_tried"] =
                            json!({"rounds": b.rounds, "refused": b.reasons});
                        let _ = self.store.persona_put(&sp);
                    }
                }
                tracing::info!(stored = b.stored, rounds = b.rounds, ms = b.ms, reasons = ?b.reasons, "personal harness model build");
                Some(b)
            }
            Err(e) => {
                tracing::warn!(error = %e, "the personal harness model build failed");
                None
            }
        }
    }

    /// The limits in force (for the API).
    pub fn persona_limits(&self) -> &Limits {
        &self.persona_limits
    }
}

/// An error for a caller that asked for the harness while it is off.
pub fn off() -> NafsError {
    NafsError::BadRequest("the personal harness is off ([persona] enabled = false)".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_generator_is_used_when_no_file_is_there_or_it_is_not_valid() {
        let dir = std::env::temp_dir().join(format!("nafs-persona-gen-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut cfg: Config =
            toml::from_str(include_str!("../../../../config/nafs-aql.sample.toml")).unwrap();
        cfg.persona.generator = dir.join("absent.json").to_string_lossy().into_owned();
        assert_eq!(load_generator(&cfg), GeneratorSpec::selected());
        // A file with the generator under "generator".
        let mut other = GeneratorSpec::initial();
        other.restrain = true;
        let path = dir.join("g.json");
        std::fs::write(
            &path,
            json!({"generator": other, "selected_round": 1}).to_string(),
        )
        .unwrap();
        cfg.persona.generator = path.to_string_lossy().into_owned();
        assert_eq!(load_generator(&cfg), other);
        // The generator alone.
        std::fs::write(&path, other.to_json()).unwrap();
        assert_eq!(load_generator(&cfg), other);
        // A value that is not registered.
        std::fs::write(&path, r#"{"generator": {"top_k": 99}}"#).unwrap();
        assert_eq!(load_generator(&cfg), GeneratorSpec::selected());
        cfg.persona.generator = String::new();
        assert_eq!(load_generator(&cfg), GeneratorSpec::selected());
        std::fs::remove_dir_all(dir).ok();
    }
}
