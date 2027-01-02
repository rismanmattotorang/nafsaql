//! Knowledge packs (Phase 48, SPECS.md section 8): criteria, units read from web addresses, updates, study, and where
//! the sources of a pack disagree. The work is in `nafs-kb`; these are its routes.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use nafs_kb::units::{NewUnit, UnitPatch};
use nafs_kb::{Criteria, KbError};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::AppState;
use crate::kb::{ready, KbResult};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/kb/{kb}/criteria", get(get_criteria).put(put_criteria))
        .route("/v1/kb/{kb}/units", get(list).post(add))
        .route("/v1/kb/{kb}/units/preview", post(preview))
        .route(
            "/v1/kb/{kb}/units/{unit}",
            get(one).patch(change).delete(remove),
        )
        .route("/v1/kb/{kb}/units/{unit}/refresh", post(refresh))
        .route("/v1/kb/{kb}/units/{unit}/stop", post(stop))
        .route("/v1/kb/{kb}/units/{unit}/study", get(study))
        .route("/v1/kb/{kb}/units/{unit}/questions", post(questions))
        .route("/v1/kb/{kb}/graph/conflicts", get(conflicts))
}

async fn get_criteria(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> KbResult<Json<Criteria>> {
    Ok(Json(ready(&s).await?.criteria(&id).await?))
}

async fn put_criteria(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(c): Json<Criteria>,
) -> KbResult<Json<Criteria>> {
    Ok(Json(ready(&s).await?.set_criteria(&id, c).await?))
}

#[derive(Deserialize)]
struct PreviewReq {
    url: String,
    /// Let the quick model read the page and improve the plan (a few seconds on a CPU).
    #[serde(default = "yes")]
    ai: bool,
}
fn yes() -> bool {
    true
}

async fn preview(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<PreviewReq>,
) -> KbResult<Json<Value>> {
    Ok(Json(json!(
        ready(&s).await?.preview(&id, &b.url, b.ai).await?
    )))
}

async fn list(State(s): State<AppState>, Path(id): Path<String>) -> KbResult<Json<Value>> {
    Ok(Json(
        json!({ "units": ready(&s).await?.list_units(&id).await? }),
    ))
}

async fn add(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<NewUnit>,
) -> KbResult<(StatusCode, Json<Value>)> {
    let u = ready(&s).await?.add_unit(&id, b).await?;
    Ok((StatusCode::ACCEPTED, Json(json!(u))))
}

async fn one(
    State(s): State<AppState>,
    Path((id, unit)): Path<(String, String)>,
) -> KbResult<Json<Value>> {
    let kb = ready(&s).await?;
    let mut v = json!(kb.get_unit(&id, &unit).await?);
    v["documents"] = json!(kb.unit_documents(&id, &unit).await?);
    Ok(Json(v))
}

async fn change(
    State(s): State<AppState>,
    Path((id, unit)): Path<(String, String)>,
    Json(b): Json<UnitPatch>,
) -> KbResult<Json<Value>> {
    Ok(Json(json!(
        ready(&s).await?.update_unit(&id, &unit, b).await?
    )))
}

async fn remove(
    State(s): State<AppState>,
    Path((id, unit)): Path<(String, String)>,
) -> KbResult<Json<Value>> {
    let kb = ready(&s).await?;
    let docs: Vec<String> = kb
        .unit_documents(&id, &unit)
        .await?
        .into_iter()
        .map(|d| d.id)
        .collect();
    let (documents, chunks) = kb.delete_unit(&id, &unit).await?;
    s.orch.forget_knowledge(&id);
    // The ledger kept the passages each reply was answered from: they go with their source.
    let store = s.store.clone();
    let replies = tokio::task::spawn_blocking(move || {
        docs.iter()
            .filter_map(|d| store.scrub_kb_sources(&id, Some(d)).ok())
            .sum::<usize>()
    })
    .await
    .unwrap_or(0);
    Ok(Json(json!({ "deleted": true, "documents": documents,
        "chunks": chunks, "replies_scrubbed": replies })))
}

async fn refresh(
    State(s): State<AppState>,
    Path((id, unit)): Path<(String, String)>,
) -> KbResult<(StatusCode, Json<Value>)> {
    let u = ready(&s).await?.refresh_unit(&id, &unit).await?;
    Ok((StatusCode::ACCEPTED, Json(json!(u))))
}

async fn stop(
    State(s): State<AppState>,
    Path((id, unit)): Path<(String, String)>,
) -> KbResult<Json<Value>> {
    Ok(Json(json!(ready(&s).await?.stop_unit(&id, &unit).await?)))
}

async fn study(
    State(s): State<AppState>,
    Path((id, unit)): Path<(String, String)>,
) -> KbResult<Json<Value>> {
    Ok(Json(json!(ready(&s).await?.study(&id, &unit).await?)))
}

#[derive(Deserialize)]
struct QuestionsReq {
    #[serde(default = "three")]
    n: usize,
    /// `next` of the reply before, to go on.
    #[serde(default)]
    start: usize,
}
fn three() -> usize {
    3
}

async fn questions(
    State(s): State<AppState>,
    Path((id, unit)): Path<(String, String)>,
    Json(b): Json<QuestionsReq>,
) -> KbResult<Json<Value>> {
    if b.n == 0 || b.n > 10 {
        return Err(KbError::BadInput("ask for 1 to 10 questions".into()).into());
    }
    let q = ready(&s).await?;
    Ok(Json(json!(
        q.study_questions(&id, &unit, b.start, b.n).await?
    )))
}

#[derive(Deserialize)]
struct ConflictsQuery {
    #[serde(default = "hundred")]
    limit: usize,
}
fn hundred() -> usize {
    100
}

async fn conflicts(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ConflictsQuery>,
) -> KbResult<Json<Value>> {
    let mut c = ready(&s).await?.graph_conflicts(&id).await?;
    c.truncate(q.limit);
    Ok(Json(json!({ "conflicts": c })))
}
