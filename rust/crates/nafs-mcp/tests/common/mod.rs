//! A stand-in for the gateway: the routes the MCP server calls, with fixed answers, on 127.0.0.1:0. No model is
//! needed. It records what it was sent so tests can check tokens, bodies and cancellations.
#![allow(dead_code)]

use axum::extract::{Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const RUN_ID: &str = "11111111-2222-3333-4444-555555555555";
pub const CONV_ID: &str = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
pub const NOTE_ID: &str = "99999999-8888-7777-6666-555555555555";

#[derive(Default)]
pub struct Mock {
    pub token: Option<String>,
    /// The Authorization header of every request, as received.
    pub seen_auth: Mutex<Vec<Option<String>>>,
    pub chat_bodies: Mutex<Vec<Value>>,
    pub chat_started: AtomicBool,
    /// Set when a chat stream was dropped before it finished: the caller went away.
    pub chat_dropped: AtomicBool,
    pub writes: Mutex<Vec<(String, String)>>,
    pub notes: Mutex<Vec<String>>,
    pub forgotten: Mutex<Vec<String>>,
    pub run_bodies: Mutex<Vec<Value>>,
    pub polls: AtomicUsize,
    pub stops: AtomicUsize,
    /// Keep the code-agent run going for ever (to test stopping it).
    pub run_never_ends: AtomicBool,
}

type S = State<Arc<Mock>>;

fn err(status: u16, code: &str, message: &str) -> Response {
    (
        StatusCode::from_u16(status).unwrap(),
        Json(json!({"code": code, "message": message})),
    )
        .into_response()
}

async fn auth(State(m): S, req: Request, next: Next) -> Response {
    let h = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    m.seen_auth.lock().unwrap().push(h.clone());
    if let Some(t) = &m.token {
        if h.as_deref() != Some(&format!("Bearer {t}")) {
            return err(401, "E_UNAUTHORIZED", "missing or unknown token");
        }
    }
    next.run(req).await
}

fn entry(uri: &str, dir: bool, l0: &str) -> Value {
    json!({"uri": uri, "name": uri.trim_end_matches('/').rsplit('/').next().unwrap_or(""), "dir": dir, "l0": l0})
}

async fn ls(Query(q): Query<HashMap<String, String>>) -> Response {
    let uri = q.get("uri").cloned().unwrap_or_else(|| "nafs://".into());
    let items = match uri.as_str() {
        "nafs://" => vec![
            entry("nafs://kb", true, "Knowledge bases"),
            entry("nafs://memory", true, "Memory files"),
            entry("nafs://skills", true, "Skills"),
            entry("nafs://sessions", true, "Committed sessions"),
        ],
        "nafs://kb" => vec![
            entry("nafs://kb/papers", true, "Research papers"),
            entry("nafs://kb/notes", true, "Notes"),
        ],
        "nafs://memory" => vec![entry(
            "nafs://memory/profile/name",
            false,
            "The user's name",
        )],
        _ => return err(404, "E_NOT_FOUND", "no such folder"),
    };
    Json(json!({"uri": uri, "parent": null, "items": items})).into_response()
}

async fn read(Query(q): Query<HashMap<String, String>>) -> Response {
    let uri = q.get("uri").cloned().unwrap_or_default();
    let level: u64 = q.get("level").and_then(|l| l.parse().ok()).unwrap_or(2);
    let content = match uri.as_str() {
        "nafs://memory/profile/name" => "The user is called Ada.".to_string(),
        "nafs://memory/profile/long" => "abcdefghij".repeat(5000),
        "nafs://memory/profile/wide" => "é".repeat(3000),
        "nafs://memory" | "nafs://kb" | "nafs://" => {
            return err(400, "E_BAD_REQUEST", "a folder has no text")
        }
        _ => return err(404, "E_NOT_FOUND", "nothing at this address"),
    };
    Json(json!({"uri": uri, "kind": "memory", "level": level, "content": content, "meta": {}}))
        .into_response()
}

async fn chat_stream(State(m): S, Json(body): Json<Value>) -> Response {
    m.chat_bodies.lock().unwrap().push(body.clone());
    let q = body["messages"]
        .as_array()
        .and_then(|a| a.last())
        .and_then(|x| x["content"].as_str())
        .unwrap_or("")
        .to_string();
    if q.contains("refuse") {
        return err(400, "E_BAD_REQUEST", "the question was refused");
    }
    struct Guard(Arc<Mock>, bool);
    impl Drop for Guard {
        fn drop(&mut self) {
            if !self.1 {
                self.0.chat_dropped.store(true, Ordering::SeqCst);
            }
        }
    }
    let ev = |name: &str, data: Value| {
        Ok::<_, std::convert::Infallible>(
            Event::default()
                .event(name)
                .data(json!({"event": name, "data": data}).to_string()),
        )
    };
    let slow = q.contains("slow");
    let mode = if body["force_mode"] == "slow" {
        "slow"
    } else {
        "fast"
    };
    let verified = body.get("verification").is_some();
    let stream = futures::stream::unfold((0u32, Guard(m.clone(), false)), move |(i, mut g)| {
        let (q, m) = (q.clone(), g.0.clone());
        let conv = body["conversation_id"].clone();
        async move {
            let item = match i {
                0 => {
                    m.chat_started.store(true, Ordering::SeqCst);
                    ev(
                        "start",
                        json!({"request_id": "r1", "conversation_id": null, "domain": "math", "backend": "mock"}),
                    )
                }
                1 => {
                    if slow {
                        tokio::time::sleep(Duration::from_secs(60)).await;
                    }
                    ev(
                        "phase",
                        json!({"state": "drafting", "label": "Drafting with System 1"}),
                    )
                }
                2 => ev(
                    "token",
                    json!({"text": "4", "mode": mode, "reasoning": false, "round": 0}),
                ),
                3 => ev(
                    "verification",
                    json!({"round": 1, "result": {"passed": true, "verifier": "math_exact"}}),
                ),
                4 if q.contains("boom") => {
                    g.1 = true;
                    ev(
                        "error",
                        json!({"code": "E_BACKEND_TIMEOUT", "message": "System 2 did not answer"}),
                    )
                }
                4 => {
                    g.1 = true;
                    ev(
                        "done",
                        json!({
                            "reply_id": "00000000-0000-0000-0000-000000000001",
                            "conversation_id": conv,
                            "decision_id": "00000000-0000-0000-0000-000000000002",
                            "reasoning_mode": mode,
                            "assurance": if verified { "verified" } else { "unverified" },
                            "trace_state": "done", "states": ["drafting", "done"],
                            "message": {"role": "assistant", "content": "4"},
                            "uncertainty_notice": null,
                            "verifier": if verified { json!({"passed": true, "verifier": "math_exact"}) } else { Value::Null },
                            "usage": {"prompt_tokens": 12, "completion_tokens": 1, "reasoning_tokens": 0, "wall_ms": 5, "model_calls": 1, "verifier_calls": 1, "stages": []},
                            "degraded": false, "domain": "math", "decision": {"big": "record"}, "rounds": [], "sources": [],
                        }),
                    )
                }
                _ => return None,
            };
            Some((item, (i + 1, g)))
        }
    });
    Sse::new(stream).into_response()
}

async fn get_run(State(m): S, Path(id): Path<String>) -> Response {
    if id != RUN_ID {
        return err(404, "E_NOT_FOUND", "no such run");
    }
    let n = m.polls.fetch_add(1, Ordering::SeqCst) + 1;
    if n < 3 || m.run_never_ends.load(Ordering::SeqCst) {
        let steps: Vec<Value> = (0..n.min(2)).map(|i| json!({"step": i + 1})).collect();
        return Json(json!({"id": id, "status": "running", "steps": steps})).into_response();
    }
    Json(json!({"id": id, "status": "verified", "steps": [{"step": 1}, {"step": 2}, {"step": 3}],
        "result": {"passed": true, "files": {"solution.py": "def add(a, b):\n    return a + b\n"}}}))
    .into_response()
}

pub fn router(m: Arc<Mock>) -> Router {
    Router::new()
        .route("/healthz", get(|| async {
            Json(json!({"status": "ok", "backend": "mock", "backends": {"system1": "ready", "system2": "ready"}}))
        }))
        .route("/v1/system", get(|| async {
            Json(json!({"version": "0.3.0", "profile": "A", "active_backend": "mock", "uptime_s": 5, "inflight": 0,
                "auth_enabled": false, "knowledge": {"enabled": true, "url": "http://127.0.0.1:8300"},
                "security": {"sandbox_isolation": true}, "judge": {"private": "configuration"}}))
        }))
        .route("/v1/kb", get(|| async {
            Json(json!({"bases": [{"id": "papers", "name": "Papers", "documents": 2}, {"id": "notes", "name": "Notes", "documents": 1}]}))
        }))
        .route("/v1/kb/{kb}", get(|Path(kb): Path<String>| async move {
            if kb == "papers" { Json(json!({"id": "papers", "name": "Papers", "documents": 2})).into_response() }
            else { err(404, "E_KB_NOT_FOUND", "no such knowledge base") }
        }))
        .route("/v1/kb/{kb}/units", get(|| async {
            Json(json!({"units": [{"id": "u1", "kind": "web", "title": "Dual process theory", "status": "ready", "pages": 1}]}))
        }))
        .route("/v1/kb/{kb}/search", post(|Path(kb): Path<String>, Json(b): Json<Value>| async move {
            if kb != "papers" { return err(404, "E_KB_NOT_FOUND", "no such knowledge base"); }
            let k = b["k"].as_u64().unwrap_or(2) as usize;
            let hits: Vec<Value> = (0..k).map(|i| json!({"rank": i + 1, "score": 1.0 / (i + 1) as f64,
                "document": "dual-process.pdf", "text": format!("Passage {} about {}", i + 1, b["query"].as_str().unwrap_or(""))})).collect();
            Json(json!({"query": b["query"], "mode": b["mode"], "hits": hits, "ms": 1})).into_response()
        }))
        .route("/v1/fs/ls", get(ls))
        .route("/v1/fs/read", get(read))
        .route("/v1/fs/tree", get(|Query(q): Query<HashMap<String, String>>| async move {
            Json(json!({"uri": q.get("uri"), "depth": q.get("depth"), "items": [entry("nafs://kb", true, "Knowledge bases")], "nodes": 1}))
        }))
        .route("/v1/fs/stat", get(|Query(q): Query<HashMap<String, String>>| async move {
            Json(json!({"uri": q.get("uri"), "kind": "memory", "l0": "The user's name", "sizes": {"l0": 15, "l1": 15, "l2": 23}, "meta": {}, "parent": "nafs://memory/profile"}))
        }))
        .route("/v1/fs/glob", get(|Query(q): Query<HashMap<String, String>>| async move {
            Json(json!({"pattern": q.get("pattern"), "uris": ["nafs://memory/profile/name"]}))
        }))
        .route("/v1/fs/grep", post(|Json(b): Json<Value>| async move {
            Json(json!({"pattern": b["pattern"], "matches": [{"uri": "nafs://memory/profile/name", "line": 1, "text": "The user is called Ada."}]}))
        }))
        .route("/v1/fs/find", post(|Json(b): Json<Value>| async move {
            Json(json!({"query": b["query"], "scope": b["scope"], "hits": [{"uri": "nafs://memory/profile/name", "score": 0.9}], "ms": 1}))
        }))
        .route("/v1/fs/search", post(|Json(b): Json<Value>| async move {
            Json(json!({"query": b["query"], "plan": [{"scope": "nafs://memory", "why": "personal"}], "hits": [{"uri": "nafs://memory/profile/name", "score": 0.9}]}))
        }))
        .route("/v1/fs/write", put(|State(m): S, Query(q): Query<HashMap<String, String>>, Json(b): Json<Value>| async move {
            let uri = q.get("uri").cloned().unwrap_or_default();
            m.writes.lock().unwrap().push((uri.clone(), b["content"].as_str().unwrap_or("").to_string()));
            Json(json!({"written": uri}))
        }))
        .route("/v1/memory", get(|Query(q): Query<HashMap<String, String>>| async move {
            Json(json!({"enabled": true, "count": 1, "limit": q.get("limit"), "offset": q.get("offset"),
                "items": [{"id": NOTE_ID, "kind": "note", "text": "Prefers metric units"}]}))
        }).post(|State(m): S, Json(b): Json<Value>| async move {
            m.notes.lock().unwrap().push(b["text"].as_str().unwrap_or("").to_string());
            (StatusCode::CREATED, Json(json!({"id": NOTE_ID})))
        }))
        .route("/v1/memory/{id}", delete(|State(m): S, Path(id): Path<String>| async move {
            if id != NOTE_ID { return err(404, "E_NOT_FOUND", "no such note"); }
            m.forgotten.lock().unwrap().push(id);
            StatusCode::NO_CONTENT.into_response()
        }))
        .route("/v1/conversations", get(|Query(q): Query<HashMap<String, String>>| async move {
            Json(json!([{"id": CONV_ID, "title": format!("Chat ({})", q.get("q").cloned().unwrap_or_default())}]))
        }))
        .route("/v1/conversations/{id}", get(|Path(id): Path<String>| async move {
            if id != CONV_ID { return err(404, "E_NOT_FOUND", "no such conversation"); }
            Json(json!({"id": id, "title": "Chat", "messages": [{"role": "user", "content": "hello"}]})).into_response()
        }))
        .route("/v1/verify", post(|Json(b): Json<Value>| async move {
            if b["verification"].as_object().is_none_or(|o| o.is_empty()) {
                return err(400, "E_BAD_REQUEST", "no verifier inputs");
            }
            Json(json!({"verifier": "python_tests", "passed": b["answer"].as_str().unwrap_or("").contains("return a + b"), "evidence": "1 of 1 tests"})).into_response()
        }))
        .route("/v1/chat/stream", post(chat_stream))
        .route("/v1/harness/runs", post(|State(m): S, Json(b): Json<Value>| async move {
            m.run_bodies.lock().unwrap().push(b);
            (StatusCode::ACCEPTED, Json(json!({"run_id": RUN_ID})))
        }))
        .route("/v1/harness/runs/{id}", get(get_run))
        .route("/v1/harness/runs/{id}/stop", post(|State(m): S, Path(_id): Path<String>| async move {
            m.stops.fetch_add(1, Ordering::SeqCst);
            Json(json!({"stopping": true}))
        }))
        .route("/v1/models/installed", get(|| async {
            Json(json!({"files": [{"file": "qwen3-4b-q4.gguf", "bytes": 2500000000u64}], "selection": {"system1": "qwen3-4b-q4.gguf"}}))
        }))
        .layer(middleware::from_fn_with_state(m.clone(), auth))
        .with_state(m)
}

/// Start the stand-in gateway; returns its base URL.
pub async fn start(m: Arc<Mock>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(m)).await.unwrap();
    });
    format!("http://{addr}")
}

/// A base URL nothing listens on.
pub async fn dead_url() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}
