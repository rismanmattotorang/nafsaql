//! Phase 49: what runs on this computer and how fast, for the Speed page of both apps: the engines' own reports, the
//! speculation switch, the calibration of both models one after the other, and clearing the saved conversations.
//!
//! Only Smiley Core has these; another engine is listed with `supported: false`. Two models timed at once would time each
//! other, so the gateway runs them in turn and a second start is refused while one is running.

use axum::extract::State;
use axum::http::Method;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use nafs_core::backend::Backend;
use nafs_types::NafsError;

use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::api::{ApiResult, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/system/speed", get(report).post(set))
        .route(
            "/v1/system/speed/calibrate",
            get(calibration).post(calibrate),
        )
        .route("/v1/system/speed/calibrate/stop", post(stop))
        .route("/v1/cache/disk", delete(clear_saved))
        .route("/v1/decide", post(decide))
}

/// The calibration the gateway is running, if any, and how the last one ended.
#[derive(Default)]
pub struct Calibration(Mutex<Progress>);

#[derive(Default)]
struct Progress {
    /// The role being timed.
    running: Option<&'static str>,
    stop: bool,
    error: Option<String>,
}

impl Calibration {
    fn lock(&self) -> MutexGuard<'_, Progress> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// How often a running calibration is asked how far it is.
const POLL: Duration = Duration::from_millis(500);

/// The engines of both roles. One server that serves both is listed once, as the quick model's.
fn engines(s: &AppState) -> Vec<(&'static str, Arc<Backend>)> {
    let pair = s.orch.active();
    let mut v = vec![("system1", pair.s1.clone())];
    if pair.s2.cfg.url != pair.s1.cfg.url {
        v.push(("system2", pair.s2.clone()));
    }
    v
}

fn can(b: &Backend) -> bool {
    b.kind == "smiley"
}

async fn reports(s: &AppState) -> Vec<Value> {
    let one = |(role, b): (&'static str, Arc<Backend>)| async move {
        let mut v =
            json!({"role": role, "engine": b.kind, "model": b.cfg.hf_id, "supported": can(&b)});
        if can(&b) {
            match b.engine(Method::GET, "/v1/speed", None).await {
                Ok(Value::Object(r)) => {
                    v["ok"] = json!(true);
                    v.as_object_mut().into_iter().for_each(|o| {
                        for (k, x) in &r {
                            o.insert(k.clone(), x.clone());
                        }
                    });
                }
                Ok(_) => {
                    v["ok"] = json!(false);
                    v["error"] = json!("the engine gave no report");
                }
                Err(e) => {
                    v["ok"] = json!(false);
                    v["error"] = json!(e.to_string());
                }
            }
        }
        v
    };
    futures::future::join_all(engines(s).into_iter().map(one)).await
}

async fn view(s: &AppState) -> Json<Value> {
    Json(json!({"models": reports(s).await, "calibration": status(s)}))
}

async fn report(State(s): State<AppState>) -> Json<Value> {
    view(&s).await
}

fn status(s: &AppState) -> Value {
    let c = s.calibration.lock();
    json!({"running": c.running.is_some(), "role": c.running, "error": c.error})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    speculate: bool,
    /// Only this model; both when absent.
    #[serde(default)]
    role: Option<String>,
}

async fn set(State(s): State<AppState>, Json(b): Json<Set>) -> ApiResult<Json<Value>> {
    if let Some(r) = b
        .role
        .as_deref()
        .filter(|r| !matches!(*r, "system1" | "system2"))
    {
        return Err(NafsError::BadRequest(format!("unknown role '{r}'")).into());
    }
    let mut done = 0;
    for (role, e) in engines(&s) {
        if can(&e) && b.role.as_deref().is_none_or(|r| r == role) {
            let body = json!({"speculate": b.speculate});
            e.engine(Method::POST, "/v1/speed", Some(body)).await?;
            done += 1;
        }
    }
    if done == 0 {
        return Err(unsupported().into());
    }
    Ok(view(&s).await)
}

fn unsupported() -> NafsError {
    NafsError::BadRequest("the engine in use has no such setting; Smiley Core does".into())
}

async fn calibration(State(s): State<AppState>) -> Json<Value> {
    view(&s).await
}

async fn calibrate(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    let todo: Vec<_> = engines(&s).into_iter().filter(|(_, e)| can(e)).collect();
    let Some((first, _)) = todo.first() else {
        return Err(unsupported().into());
    };
    if s.orch.inflight.load(Ordering::Relaxed) > 0 {
        return Err(NafsError::Conflict(
            "answers are being written; try again when they are finished".into(),
        )
        .into());
    }
    {
        let mut c = s.calibration.lock();
        if c.running.is_some() {
            return Err(NafsError::Conflict("a calibration is already running".into()).into());
        }
        *c = Progress {
            running: Some(first),
            ..Progress::default()
        };
    }
    let state = s.clone();
    tokio::spawn(async move {
        // Also when this task panics, the next start is not refused for ever.
        let _ended = Ended(state.clone());
        for (role, e) in todo {
            if state.calibration.lock().stop {
                break;
            }
            state.calibration.lock().running = Some(role);
            if let Err(why) = time_one(&state, &e).await {
                state.calibration.lock().error = Some(why.to_string());
                break;
            }
        }
    });
    Ok(view(&s).await)
}

struct Ended(AppState);
impl Drop for Ended {
    fn drop(&mut self) {
        self.0.calibration.lock().running = None;
    }
}

/// Calibrate one engine and wait for it. A stop ends it where it is.
async fn time_one(s: &AppState, e: &Backend) -> Result<(), NafsError> {
    const PATH: &str = "/v1/speed/calibrate";
    e.engine(Method::POST, PATH, None).await?;
    let mut misses = 0;
    loop {
        tokio::time::sleep(POLL).await;
        if s.calibration.lock().stop {
            e.engine(Method::POST, "/v1/speed/calibrate/stop", None)
                .await?;
            return Ok(());
        }
        match e.engine(Method::GET, PATH, None).await {
            Ok(v) if v["state"] == "running" => misses = 0,
            Ok(v) => {
                return match v["error"].as_str() {
                    Some(why) => Err(NafsError::BackendUnavailable(why.into())),
                    None => Ok(()),
                }
            }
            // One slow answer is not the end of a run of minutes.
            Err(why) if misses >= 3 => return Err(why),
            Err(_) => misses += 1,
        }
    }
}

async fn stop(State(s): State<AppState>) -> Json<Value> {
    {
        let mut c = s.calibration.lock();
        c.stop = c.running.is_some();
    }
    // The engine stops at its next trial; wait a little so that the answer shows it.
    for _ in 0..20 {
        if s.calibration.lock().running.is_none() {
            break;
        }
        tokio::time::sleep(POLL / 2).await;
    }
    view(&s).await
}

/// `POST /v1/decide`: questions about one text, answered with probabilities. The engine does the work and checks the
/// request (`nafs-smiley-server/src/decide.rs`); here `model` picks the role. What is asked is never written to disk.
async fn decide(State(s): State<AppState>, Json(mut b): Json<Value>) -> ApiResult<Json<Value>> {
    let pair = s.orch.active();
    let (role, e) = match b["model"].as_str() {
        None if b["model"].is_null() => ("system1", &pair.s1),
        Some("system1") => ("system1", &pair.s1),
        Some("system2") => ("system2", &pair.s2),
        _ => return Err(NafsError::BadRequest("model must be system1 or system2".into()).into()),
    };
    if !can(e) {
        return Err(NafsError::BadRequest(
            "the engine in use cannot decide; Smiley Core does".into(),
        )
        .into());
    }
    if let Some(o) = b.as_object_mut() {
        for k in ["model", "conversation", "store"] {
            o.remove(k);
        }
    }
    let mut v = e.decide(b).await?;
    v["model"] = json!(role);
    Ok(Json(v))
}

/// `DELETE /v1/cache/disk`: delete every conversation the engines saved for a faster start. The chats themselves stay.
async fn clear_saved(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    let mut deleted = 0;
    for (_, e) in engines(&s).into_iter().filter(|(_, e)| can(e)) {
        let v = e.engine(Method::DELETE, "/v1/cache/disk", None).await?;
        deleted += v["deleted"].as_u64().unwrap_or(0);
    }
    Ok(Json(json!({ "deleted": deleted })))
}
