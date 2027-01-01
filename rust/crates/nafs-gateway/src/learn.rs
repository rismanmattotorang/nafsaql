//! Phase 43: the Learn module's routes. Lessons are data (`learn/`, schema `nafs-learn/1`,
//! `docs/spec/learn_schema.md`) read from disk, so the Web and Desktop apps show the same course;
//! progress is kept by the gateway so both apps agree on it.
//!
//! The directory is `NAFS_LEARN_DIR` when set, else `learn/` beside the working directory, else
//! `../share/nafs-aql/learn` and `../Resources/learn` beside the executable (release archive, macOS app).

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use nafs_types::NafsError;
use serde_json::Value;
use std::path::PathBuf;

use crate::api::{ApiResult, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/learn/course", get(course))
        .route("/v1/learn/glossary", get(glossary))
        .route("/v1/learn/lessons/{id}", get(lesson))
        .route("/v1/learn/progress", get(progress))
        .route("/v1/learn/progress/{id}", put(set_progress))
}

/// The course directory, if one exists.
pub fn learn_dir() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = vec![];
    if let Ok(d) = std::env::var("NAFS_LEARN_DIR") {
        c.push(PathBuf::from(d));
    }
    c.push(PathBuf::from("learn"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(bin) = exe.parent() {
            c.push(bin.join("../share/nafs-aql/learn"));
            c.push(bin.join("../Resources/learn"));
            c.push(bin.join("learn"));
        }
    }
    c.into_iter().find(|d| d.join("course.json").is_file())
}

/// A lesson id or figure name: letters, digits, `-`, `_` and one `.` (no path separators, no `..`).
fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && !s.starts_with('.')
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn read_json(rel: &str) -> ApiResult<Json<Value>> {
    let dir = learn_dir()
        .ok_or_else(|| NafsError::NotFound("the Learn course is not installed".into()))?;
    let text = std::fs::read_to_string(dir.join(rel))
        .map_err(|_| NafsError::NotFound(format!("learn/{rel}")))?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| NafsError::Internal(format!("learn/{rel}: {e}")))?;
    Ok(Json(v))
}

/// `course.json` plus `index`: each lesson's title, minutes, blurb, track and keywords, so a course
/// map (and lesson search) needs one request instead of one per lesson.
async fn course() -> ApiResult<Json<Value>> {
    let Json(mut c) = read_json("course.json")?;
    let ids: Vec<String> = c["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|t| t["lessons"].as_array().cloned().unwrap_or_default())
        .filter_map(|v| v.as_str().map(String::from))
        .filter(|id| safe_name(id) && !id.contains('.'))
        .collect();
    let mut index = serde_json::Map::new();
    for id in ids {
        if let Ok(Json(l)) = read_json(&format!("lessons/{id}.json")) {
            let mut e = serde_json::Map::new();
            for k in [
                "title", "mins", "blurb", "track", "keywords", "terms", "prereq",
            ] {
                if let Some(v) = l.get(k) {
                    e.insert(k.into(), v.clone());
                }
            }
            index.insert(id, Value::Object(e));
        }
    }
    if let Some(o) = c.as_object_mut() {
        o.insert("index".into(), Value::Object(index));
    }
    Ok(Json(c))
}
async fn glossary() -> ApiResult<Json<Value>> {
    read_json("glossary.json")
}
async fn lesson(Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !safe_name(&id) || id.contains('.') {
        return Err(NafsError::BadRequest("bad lesson id".into()).into());
    }
    read_json(&format!("lessons/{id}.json"))
}
async fn progress(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(Value::Object(s.store.learn_progress()?)))
}
async fn set_progress(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<StatusCode> {
    if !safe_name(&id) || id.contains('.') {
        return Err(NafsError::BadRequest("bad lesson id".into()).into());
    }
    s.store.set_learn_progress(&id, &b)?;
    Ok(StatusCode::NO_CONTENT)
}

/// A captured figure frame (`learn/figures/<anim>/<file>`), served like the UI's own assets.
pub async fn figure(Path((anim, file)): Path<(String, String)>) -> Response {
    if !safe_name(&anim) || !safe_name(&file) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let mime = match file.rsplit('.').next() {
        Some("webp") => "image/webp",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let Some(dir) = learn_dir() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match std::fs::read(dir.join("figures").join(&anim).join(&file)) {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "max-age=3600"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::safe_name;

    #[test]
    fn names_cannot_leave_the_course() {
        assert!(safe_name("n1") && safe_name("e4-cycle") && safe_name("0.webp"));
        for bad in ["", "..", "../x", "a/b", ".hidden", "a\\b", "x..webp"] {
            assert!(!safe_name(bad), "{bad}");
        }
    }
}
