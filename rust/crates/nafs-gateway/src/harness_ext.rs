//! Phase 47: routes for what the harness took from the current Codex CLI and OpenCode
//! (`docs/spec/harness_memory_upgrade_spec.md`).
//!
//! - `GET /v1/harness/ext` → the `[harness.ext]` settings in force.
//! - `GET /v1/harness/runs/{id}/rollout` → the run's record, one item per event (FR-476).
//! - `POST /v1/harness/runs/{id}/resume` → start a new run that continues this one: the files it left, and what
//!   it already tried listed in the guidance (FR-476). `202 {run_id, resumed_from}`.
//! - `GET /v1/harness/runs/{id}/undo` → the files as they were before the run, and the diff that takes its result
//!   back to them (FR-474). The gateway holds no files of the caller's, so it returns them; it restores nothing.
//! - `POST /v1/harness/permissions/check` → what the rules say about an action or a command line (FR-475).

use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use nafs_harness::context::Attempt;
use nafs_harness::patch::Workspace;
use nafs_harness::permission::{self, Effect, Rule};
use nafs_harness::session::{self, SessionItem};
use nafs_types::{CodeAgentRequest, CodeAgentStep, NafsError};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::api::{ApiResult, AppState};

/// Bytes of the earlier attempts a continued run carries in its guidance (about 400 tokens).
const RESUME_GUIDANCE_BYTES: usize = 1_200;
/// The longest guidance a request may carry (`nafs_core::harness`, characters).
const GUIDANCE_MAX: usize = 2_000;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/harness/ext", get(ext))
        .route("/v1/harness/runs/{id}/rollout", get(rollout))
        .route("/v1/harness/runs/{id}/resume", post(resume))
        .route("/v1/harness/runs/{id}/undo", get(undo))
        .route("/v1/harness/permissions/check", post(check))
}

async fn ext(State(s): State<AppState>) -> Json<Value> {
    Json(json!({ "ext": s.cfg.harness.ext }))
}

// ---- the run's record (called from agent_runs.rs as a run goes) ----

fn append(s: &AppState, id: Uuid, item: &SessionItem) {
    if !s.cfg.harness.ext.session_log {
        return;
    }
    if let Err(e) = s
        .store
        .append_session_line(&id.to_string(), &item.to_line())
    {
        tracing::warn!(error = %e, run = %id, "the run's record could not be written");
    }
}

/// The first line of a run's record. Older records beyond `keep` runs are removed.
pub fn record_start(s: &AppState, id: Uuid, task: &str, files: &Workspace, keep: usize) {
    if s.cfg.harness.ext.session_log {
        if let Err(e) = s.store.prune_sessions(keep.saturating_sub(1)) {
            tracing::warn!(error = %e, "old run records could not be removed");
        }
    }
    append(
        s,
        id,
        &SessionItem::Meta {
            version: session::FORMAT_VERSION,
            task: task.to_string(),
            files: files.clone(),
        },
    );
}

pub fn record_step(s: &AppState, id: Uuid, step: &CodeAgentStep) {
    append(
        s,
        id,
        &SessionItem::Step {
            step: step.step,
            kind: step.action.clone(),
            result: nafs_harness::context::one_line(&step.observation, 300),
            passed: step.passed,
            score: step.score,
            // The gateway sees a step's report, not its files; the result's files close the record instead.
            changed: Default::default(),
        },
    );
}

/// A line the run wrote itself: a model request (FR-H6) or an output kept whole (FR-H5).
pub fn record_item(s: &AppState, id: Uuid, item: &SessionItem) {
    append(s, id, item);
}

pub fn record_end(s: &AppState, id: Uuid, status: &str) {
    append(
        s,
        id,
        &SessionItem::End {
            status: status.to_string(),
        },
    );
}

// ---- routes ----

fn agent_run(s: &AppState, id: Uuid) -> Result<Value, NafsError> {
    let r = s.store.get_run(id)?;
    if r["kind"] != "agent" {
        return Err(NafsError::NotFound(format!("run {id}")));
    }
    Ok(r)
}

fn files_of(v: &Value) -> Workspace {
    v.as_object()
        .map(|o| {
            o.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

async fn rollout(State(s): State<AppState>, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    agent_run(&s, id)?;
    let items: Vec<Value> = s
        .store
        .session_lines(&id.to_string())?
        .iter()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    Ok(Json(json!({ "run_id": id, "items": items })))
}

/// What the earlier run tried: from its record when it has one, else from the steps stored with the run.
fn attempts_of(s: &AppState, id: Uuid, run: &Value) -> Vec<Attempt> {
    let lines = s.store.session_lines(&id.to_string()).unwrap_or_default();
    if let Ok(r) = session::reconstruct(lines.iter().map(String::as_str)) {
        if !r.attempts.is_empty() {
            return r.attempts;
        }
    }
    run["steps"]
        .as_array()
        .map(|steps| {
            steps
                .iter()
                .map(|st| Attempt {
                    step: st["step"].as_u64().unwrap_or(0) as u32,
                    kind: st["action"].as_str().unwrap_or("").to_string(),
                    result: st["observation"].as_str().unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What the caller asked for, then what the earlier run tried in the room that is left (the caller's words come
/// first: a request with more than `GUIDANCE_MAX` characters is refused). When the earlier run was itself a
/// continuation, its own list of attempts is replaced, so the guidance does not grow with every resume.
fn continued_guidance(asked: &str, attempts: &[Attempt]) -> String {
    let asked = asked
        .split(session::RESUME_HEAD)
        .next()
        .unwrap_or("")
        .trim_end();
    let room = GUIDANCE_MAX.saturating_sub(asked.chars().count() + 2);
    let tried = session::resume_guidance(attempts, room.min(RESUME_GUIDANCE_BYTES));
    match (asked.is_empty(), tried.is_empty()) {
        (true, _) => tried,
        (false, true) => asked.to_string(),
        (false, false) => format!("{asked}\n\n{tried}"),
    }
}

async fn resume(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let run = agent_run(&s, id)?;
    if run["result"]["passed"] == true {
        return Err(NafsError::BadRequest(
            "the run passed its tests: there is nothing to continue".into(),
        )
        .into());
    }
    let request = &run["request"];
    if !request["task"].is_string() {
        return Err(NafsError::BadRequest("the run was stored without its request".into()).into());
    }
    // The best files the run reached, or its starting files when it was cut off before it ended.
    let left = files_of(&run["result"]["files"]);
    let files = if left.is_empty() {
        files_of(&request["files"])
    } else {
        left
    };
    let guidance = continued_guidance(
        request["guidance"].as_str().unwrap_or(""),
        &attempts_of(&s, id, &run),
    );
    let req: CodeAgentRequest = serde_json::from_value(json!({
        "task": request["task"],
        "files": files,
        "verification": request["verification"],
        "max_steps": run["max_steps"],
        "model": run["model"],
        "guidance": if guidance.is_empty() { Value::Null } else { json!(guidance) },
    }))
    .map_err(|e| NafsError::BadRequest(format!("the stored request cannot be read: {e}")))?;
    let (code, Json(mut body)) = crate::agent_runs::start(State(s), Json(req)).await?;
    body["resumed_from"] = json!(id);
    Ok((code, Json(body)))
}

async fn undo(State(s): State<AppState>, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let run = agent_run(&s, id)?;
    let before = files_of(&run["request"]["files"]);
    let after = files_of(&run["result"]["files"]);
    if run["result"].is_null() {
        return Err(
            NafsError::BadRequest("the run has no result yet: nothing to undo".into()).into(),
        );
    }
    Ok(Json(json!({
        "run_id": id,
        "files": before,
        "changed": nafs_harness::snapshot::delta(&after, &before).into_keys().collect::<Vec<_>>(),
        "diff": nafs_harness::diff::unified_diff(&after, &before),
    })))
}

#[derive(Deserialize)]
struct CheckReq {
    /// "edit", "run" or "shell".
    action: String,
    /// A path or a file, for one thing.
    #[serde(default)]
    resource: Option<String>,
    /// A command line, judged part by part.
    #[serde(default)]
    command: Option<String>,
    /// Rules to judge by; the configured ones (`[harness.ext] permissions`) when absent.
    #[serde(default)]
    rules: Option<Vec<Rule>>,
}

async fn check(State(s): State<AppState>, Json(b): Json<CheckReq>) -> ApiResult<Json<Value>> {
    let rules = b.rules.as_deref().unwrap_or(&s.cfg.harness.ext.permissions);
    if rules.len() > 500 || b.action.len() > 64 {
        return Err(NafsError::BadRequest(
            "at most 500 rules, and an action of 64 characters".into(),
        )
        .into());
    }
    match (&b.resource, &b.command) {
        (Some(r), None) if r.len() <= 4_096 => {
            let matched = permission::evaluate(rules, &b.action, r);
            Ok(Json(json!({
                // No matching rule allows, as inside a run.
                "effect": matched.unwrap_or(Effect::Allow),
                "matched": matched.is_some(),
            })))
        }
        (None, Some(c)) if c.len() <= 16_384 => {
            let d = permission::evaluate_command(rules, &b.action, c, Effect::Ask);
            let always: Vec<Option<String>> = d
                .parts
                .iter()
                .map(|(p, _)| (!d.opaque).then(|| permission::always_pattern(p)).flatten())
                .collect();
            Ok(Json(json!({
                "effect": d.effect,
                "parts": d.parts.iter().zip(&always).map(|((p, e), a)| json!({"command": p, "effect": e, "always": a})).collect::<Vec<_>>(),
                "opaque": d.opaque,
                "dangerous": d.dangerous,
            })))
        }
        _ => Err(NafsError::BadRequest(
            "give either `resource` (at most 4,096 characters) or `command` (at most 16,384)"
                .into(),
        )
        .into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_continued_run_keeps_what_the_caller_asked_for() {
        let attempt = |r: &str| {
            [Attempt {
                step: 1,
                kind: "patch".into(),
                result: r.into(),
            }]
        };
        let once = continued_guidance("Use only the standard library.", &attempt("first"));
        assert!(once.starts_with("Use only the standard library.") && once.contains("first"));
        // Continued again: the caller's words stay, the old list is replaced.
        let twice = continued_guidance(&once, &attempt("second"));
        assert!(twice.starts_with("Use only the standard library.") && twice.contains("second"));
        assert!(!twice.contains("first"), "{twice}");
        assert_eq!(continued_guidance("Keep it.", &[]), "Keep it.");
        assert_eq!(continued_guidance("", &[]), "");
        // Guidance at the limit still makes a request that is accepted.
        let long = "x".repeat(GUIDANCE_MAX - 10);
        assert_eq!(continued_guidance(&long, &attempt("third")), long);
    }

    #[test]
    fn stored_files_are_read_back_as_a_workspace() {
        let v = json!({"solution.py": "x = 1\n", "n": 3});
        let ws = files_of(&v);
        assert_eq!(ws.len(), 1);
        assert_eq!(ws["solution.py"], "x = 1\n");
        assert!(files_of(&Value::Null).is_empty());
    }
}
