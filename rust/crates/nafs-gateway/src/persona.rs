//! `/v1/persona*`: the personal harness (Phase 40). Read, build and delete the person's program; try a question
//! against it without the model; read the frozen generator. The `bench` routes take a supplied history and read no
//! stored data: they are how the harness is measured (`scripts/persona_bench.py`).

use crate::api::{ApiResult, AppState};
use axum::extract::State;
use axum::Json;
use nafs_memory::persona::{assemble, episodes_of, Assembled};
use nafs_memory::recall::should_recall;
use nafs_persona::construct::rules;
use nafs_persona::{check, digest, GeneratorSpec, HistoryItem, Program};
use nafs_types::{now_utc, ChatRequest, Message, NafsError, ReasoningMode};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::Instant;

/// Most records a supplied history may hold, and most characters of each.
const BENCH_ITEMS: usize = 2000;
const BENCH_TEXT_CHARS: usize = 8000;

fn assembled_json(a: &Assembled) -> Value {
    json!({
        "plan": a.plan,
        "records": a.items.iter().map(|i| json!({"id": i.id, "kind": i.kind, "score": i.score, "text": i.text})).collect::<Vec<_>>(),
        "dropped": a.dropped,
        "guidance": a.guidance,
        "chars": a.chars(),
    })
}

pub async fn get(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    let cfg = &s.cfg.persona;
    let stored = s.store.persona_get()?;
    let held = s.store.episode_count()?;
    let digest_summary = if stored.is_some() || held > 0 {
        let h = s.store.persona_history(now_utc())?;
        Some(digest(&h).summary())
    } else {
        None
    };
    Ok(Json(json!({
        "enabled": cfg.enabled,
        "build": cfg.build,
        "constructor": cfg.constructor,
        "generator": s.orch.persona_generator.hash(),
        "remembered": held,
        "min_episodes": cfg.min_episodes,
        "due": s.orch.persona_due(),
        "stored": stored,
        "digest": digest_summary,
    })))
}

#[derive(Deserialize, Default)]
pub struct BuildBody {
    #[serde(default)]
    constructor: Option<String>,
}

pub async fn build(
    State(s): State<AppState>,
    body: Option<Json<BuildBody>>,
) -> ApiResult<Json<Value>> {
    if !s.cfg.persona.enabled {
        return Err(nafs_core::persona::off().into());
    }
    let constructor = body
        .and_then(|b| b.0.constructor)
        .unwrap_or_else(|| s.cfg.persona.constructor.clone());
    let rep = match constructor.as_str() {
        "rules" => s.orch.persona_build_rules()?,
        "model" => {
            // The rules program first, so a refused model build still leaves a program.
            s.orch.persona_build_rules()?;
            let _busy = Busy::new(&s);
            s.orch.persona_build_model(true).await?
        }
        other => {
            return Err(NafsError::BadRequest(format!(
                "constructor is \"rules\" or \"model\", not \"{other}\""
            ))
            .into())
        }
    };
    Ok(Json(
        json!({"build": rep, "stored": s.store.persona_get()?}),
    ))
}

pub async fn delete(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"deleted": s.store.persona_delete()?})))
}

pub async fn generator(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    let g = &s.orch.persona_generator;
    Ok(Json(json!({
        "generator": g,
        "hash": g.hash(),
        "initial_hash": GeneratorSpec::initial().hash(),
        "limits": s.orch.persona_limits(),
        "file": s.cfg.persona.generator,
    })))
}

#[derive(Deserialize)]
pub struct TryBody {
    question: String,
}

/// What the stored program would give a question, beside the shared workflow. No model, nothing stored, no access
/// count raised.
pub async fn try_question(
    State(s): State<AppState>,
    Json(b): Json<TryBody>,
) -> ApiResult<Json<Value>> {
    let q = b.question.trim();
    if q.is_empty() || q.chars().count() > 4000 {
        return Err(NafsError::BadRequest("a question of 1 to 4,000 characters".into()).into());
    }
    let t0 = Instant::now();
    let now = now_utc();
    let eps = s.store.episodes_except(None)?;
    let opts = nafs_core::persona::recall_opts(&s.cfg);
    let gate = should_recall(q, false);
    let lim = s.orch.persona_limits();
    let shared = assemble(
        &eps,
        &Program::neutral(),
        &GeneratorSpec::initial(),
        lim,
        q,
        gate,
        None,
        &opts,
        now,
    );
    let stored = s.store.persona_get()?;
    let personal = stored.as_ref().map(|sp| {
        assembled_json(&assemble(
            &eps,
            &sp.program,
            &s.orch.persona_generator,
            lim,
            q,
            gate,
            None,
            &opts,
            now,
        ))
    });
    Ok(Json(json!({
        "gate": gate,
        "shared": assembled_json(&shared),
        "personal": personal,
        "ms": t0.elapsed().as_millis() as u64,
    })))
}

/// Counts as a request in flight while it lives, so the idle jobs keep off the models.
struct Busy(std::sync::Arc<std::sync::atomic::AtomicUsize>);
impl Busy {
    fn new(s: &AppState) -> Self {
        s.orch.inflight.fetch_add(1, Ordering::SeqCst);
        Busy(s.orch.inflight.clone())
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn checked_history(h: Vec<HistoryItem>) -> Result<Vec<HistoryItem>, NafsError> {
    if h.len() > BENCH_ITEMS {
        return Err(NafsError::BadRequest(format!(
            "a history holds at most {BENCH_ITEMS} records"
        )));
    }
    for i in &h {
        if i.text.chars().count() > BENCH_TEXT_CHARS
            || !["turn", "window", "note"].contains(&i.kind.as_str())
            || !i.age_days.is_finite()
            || i.age_days < 0.0
        {
            return Err(NafsError::BadRequest(format!(
                "record {}: kind turn, window or note, text at most {BENCH_TEXT_CHARS} characters, age_days 0 or more",
                i.id
            )));
        }
    }
    Ok(h)
}

#[derive(Deserialize)]
pub struct ConstructBody {
    history: Vec<HistoryItem>,
    #[serde(default)]
    constructor: Option<String>,
    /// A generator to construct with instead of the one in force.
    #[serde(default)]
    generator: Option<GeneratorSpec>,
}

/// Digest, program and check report for a supplied history.
pub async fn bench_construct(
    State(s): State<AppState>,
    Json(b): Json<ConstructBody>,
) -> ApiResult<Json<Value>> {
    let history = checked_history(b.history)?;
    let g = match b.generator {
        Some(g) => {
            g.validate().map_err(NafsError::BadRequest)?;
            g
        }
        None => s.orch.persona_generator.clone(),
    };
    let lim = s.orch.persona_limits();
    let t0 = Instant::now();
    let d = digest(&history);
    let program = rules(&d, &g, lim);
    let rep = check(&program, &history, &d, &g, lim, s.cfg.recall.budget_chars);
    let rules_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let mut out = json!({
        "digest": d.summary(),
        "digest_text": d.render(s.cfg.persona.digest_chars),
        "rules": {"program": program, "check": rep, "ms": rules_ms},
    });
    if b.constructor.as_deref() == Some("model") {
        let _busy = Busy::new(&s);
        let (build, program, report) = s.orch.persona_construct_model(&history, true).await?;
        out["model"] = json!({"build": build, "program": program, "report": report});
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct ContextBody {
    history: Vec<HistoryItem>,
    request: String,
    /// "shared" (the shared workflow), "rules" (the program the rules constructor writes) or "program" (the one
    /// given).
    arm: String,
    #[serde(default)]
    program: Option<Program>,
    #[serde(default)]
    generator: Option<GeneratorSpec>,
}

fn arm_context(s: &AppState, b: &ContextBody) -> Result<Assembled, NafsError> {
    let lim = s.orch.persona_limits();
    let g = match &b.generator {
        Some(g) => {
            g.validate().map_err(NafsError::BadRequest)?;
            g.clone()
        }
        None => s.orch.persona_generator.clone(),
    };
    let (program, g) = match b.arm.as_str() {
        "shared" => (Program::neutral(), GeneratorSpec::initial()),
        "rules" => {
            let d = digest(&b.history);
            let p = rules(&d, &g, lim);
            let ok = check(&p, &b.history, &d, &g, lim, s.cfg.recall.budget_chars).ok;
            (if ok { p } else { Program::neutral() }, g)
        }
        "program" => {
            let p = b
                .program
                .clone()
                .ok_or_else(|| NafsError::BadRequest("arm \"program\" needs a program".into()))?;
            let errs = p.validate(lim);
            if !errs.is_empty() {
                return Err(NafsError::BadRequest(errs.join("; ")));
            }
            (p, g)
        }
        other => {
            return Err(NafsError::BadRequest(format!(
                "arm is \"shared\", \"rules\" or \"program\", not \"{other}\""
            )))
        }
    };
    let now = now_utc();
    let eps = episodes_of(&b.history, now);
    let opts = nafs_core::persona::recall_opts(&s.cfg);
    let gate = should_recall(&b.request, false);
    Ok(assemble(
        &eps, &program, &g, lim, &b.request, gate, None, &opts, now,
    ))
}

/// The context an arm assembles for one request over a supplied history.
pub async fn bench_context(
    State(s): State<AppState>,
    Json(b): Json<ContextBody>,
) -> ApiResult<Json<Value>> {
    let b = ContextBody {
        history: checked_history(b.history)?,
        ..b
    };
    let t0 = Instant::now();
    let a = arm_context(&s, &b)?;
    let mut v = assembled_json(&a);
    v["ms"] = json!(t0.elapsed().as_secs_f64() * 1000.0);
    v["prompt"] =
        json!(nafs_core::persona::personal_context(&a, s.cfg.recall.budget_chars, 0).text);
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct AnswerBody {
    #[serde(flatten)]
    context: ContextBody,
    /// The question the model is asked (default: the request).
    #[serde(default)]
    question: Option<String>,
    #[serde(default)]
    max_tokens: Option<u32>,
}

/// One answer from System 1 with the arm's personal context where the memory goes: evaluation traffic, not stored.
pub async fn bench_answer(
    State(s): State<AppState>,
    Json(b): Json<AnswerBody>,
) -> ApiResult<Json<Value>> {
    let ctx = ContextBody {
        history: checked_history(b.context.history)?,
        ..b.context
    };
    let a = arm_context(&s, &ctx)?;
    let pc = nafs_core::persona::personal_context(&a, s.cfg.recall.budget_chars, 0);
    let question = b.question.unwrap_or_else(|| ctx.request.clone());
    let req = ChatRequest {
        messages: vec![Message {
            role: "user".into(),
            content: question,
        }],
        force_mode: Some(ReasoningMode::Fast),
        ephemeral: Some(true),
        lab: true,
        retrieve: Some(false),
        show_reasoning: Some(false),
        audit: Some(false),
        arc: Some(false),
        max_tokens: b.max_tokens.or(Some(256)),
        stable_prefix: Some(true),
        shadow: Some("off".into()),
        personal_context: Some(pc.text.clone()),
        ..Default::default()
    };
    let t0 = Instant::now();
    let reply = s
        .orch
        .handle_with_cancel(req, nafs_core::orchestrator::Emitter(None), None)
        .await?;
    Ok(Json(json!({
        "answer": reply.message.content,
        "context_chars": a.chars(),
        "records": a.items.len(),
        "history": a.plan.history,
        "rule": a.plan.name,
        "guidance": a.guidance.text,
        "prompt_tokens": reply.usage.prompt_tokens,
        "completion_tokens": reply.usage.completion_tokens,
        "ttft_ms": reply.usage.ttft_ms,
        "wall_ms": t0.elapsed().as_millis() as u64,
    })))
}
