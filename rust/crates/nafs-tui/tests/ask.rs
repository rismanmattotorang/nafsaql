//! `nafs ask` and `nafs status` against a mock gateway that streams a scripted reply.

use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::StreamExt;
use serde_json::{json, Value};
use std::process::Output;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
struct Mock {
    /// Bodies of the chat requests received.
    seen: Arc<Mutex<Vec<Value>>>,
    /// A token every request must carry, when set.
    token: Option<&'static str>,
}

fn event(name: &str, data: Value) -> String {
    format!(
        "event: {name}\ndata: {}\n\n",
        json!({"event": name, "data": data})
    )
}

fn done(text: &str, mode: &str, assurance: &str) -> String {
    event(
        "done",
        json!({"reply_id": "p1", "conversation_id": null, "reasoning_mode": mode, "assurance": assurance, "trace_state": "T",
            "message": {"role": "assistant", "content": text}, "usage": {"prompt_tokens": 9, "completion_tokens": 4, "reasoning_tokens": 0, "wall_ms": 1200, "ttft_ms": 200}}),
    )
}

/// The reply depends on the question, so one server serves every test.
fn script(question: &str) -> Vec<String> {
    let token = |t: &str, mode: &str, reasoning: bool| {
        event(
            "token",
            json!({"text": t, "mode": mode, "reasoning": reasoning, "round": 0}),
        )
    };
    let start = event(
        "start",
        json!({"request_id": "r1", "conversation_id": null, "domain": "math", "backend": "mock"}),
    );
    match question {
        "escalate" => vec![
            start,
            token("a quick ", "fast", false),
            token("draft", "fast", false),
            event(
                "decision",
                json!({"escalate": true, "rule": "fixed", "explanation": "low agreement"}),
            ),
            ": keep-alive\n\n".to_string(),
            token("hmm, thinking", "slow", true),
            token("The checked ", "slow", false),
            token("answer 日本 👍", "slow", false),
            event(
                "verification",
                json!({"round": 1, "result": {"verifier": "exact_match", "passed": true, "exact": true}}),
            ),
            done("The checked answer 日本 👍", "slow", "verified"),
        ],
        "fail" => vec![
            start,
            token("par", "fast", false),
            event(
                "error",
                json!({"code": "E_BACKEND_UNAVAILABLE", "message": "system2 is not reachable"}),
            ),
        ],
        "cut" => vec![start, token("par", "fast", false)],
        _ => vec![
            start,
            token("Four", "fast", false),
            token(".", "fast", false),
            done("Four.", "fast", "unverified"),
        ],
    }
}

fn authorized(m: &Mock, headers: &HeaderMap) -> bool {
    match m.token {
        None => true,
        Some(t) => {
            headers
                .get(header::AUTHORIZATION)
                .and_then(|h| h.to_str().ok())
                == Some(&format!("Bearer {t}"))
        }
    }
}

async fn chat_stream(
    State(m): State<Mock>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if !authorized(&m, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"code": "E_UNAUTHORIZED", "message": "unauthorized"})),
        )
            .into_response();
    }
    let question = body["messages"][0]["content"]
        .as_str()
        .unwrap_or("")
        .to_string();
    m.seen.lock().unwrap().push(body);
    if question == "refuse" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"code": "E_BAD_REQUEST", "message": "the prompt is too long"})),
        )
            .into_response();
    }
    // Sent in small pieces with pauses, so that events are split across reads like on a real connection.
    let wire: Vec<u8> = script(&question).concat().into_bytes();
    let chunks: Vec<Vec<u8>> = wire.chunks(23).map(<[u8]>::to_vec).collect();
    let stream = futures::stream::iter(chunks).then(|c| async move {
        tokio::time::sleep(Duration::from_millis(2)).await;
        Ok::<_, std::convert::Infallible>(c)
    });
    (
        [(header::CONTENT_TYPE, "text/event-stream")],
        Body::from_stream(stream),
    )
        .into_response()
}

async fn system(State(m): State<Mock>, headers: HeaderMap) -> Response {
    if !authorized(&m, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(json!({
        "version": "0.3.0", "active_backend": "mock", "active_engines": {"system1": "mock", "system2": "mock"}, "inflight": 0,
        "backends": [{"name": "mock", "label": "Mock", "kind": "mock", "active": true, "serves_system1": true, "serves_system2": true,
            "system1": {"ok": true, "hf_id": "org/quick"}, "system2": {"ok": true, "hf_id": "org/thorough"}}]
    }))
    .into_response()
}

async fn bases() -> Json<Value> {
    Json(json!({"bases": [{"id": "kb_papers", "name": "Papers", "documents": 3, "chunks": 40}]}))
}

async fn serve(mock: Mock) -> String {
    let app = Router::new()
        .route("/v1/chat/stream", post(chat_stream))
        .route("/v1/system", get(system))
        .route("/v1/kb", get(bases))
        .with_state(mock);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn nafs(url: &str, args: &[&str], token: Option<&str>) -> Output {
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_nafs"));
    cmd.args(args)
        .env("NAFS_GATEWAY_URL", url)
        .env_remove("NAFS_TOKEN")
        .env_remove("NO_COLOR")
        .stdin(std::process::Stdio::null());
    if let Some(t) = token {
        cmd.env("NAFS_TOKEN", t);
    }
    tokio::time::timeout(Duration::from_secs(60), cmd.output())
        .await
        .expect("nafs finished in time")
        .expect("nafs ran")
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn ask_prints_the_answer_and_notes_who_answered() {
    let mock = Mock::default();
    let url = serve(mock.clone()).await;
    let o = nafs(&url, &["ask", "What is 2 + 2?"], None).await;
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(out(&o), "Four.\n");
    assert_eq!(err(&o), "System 1 · not checked · 1.2 s\n");
    let seen = mock.seen.lock().unwrap();
    assert_eq!(
        seen[0]["messages"],
        json!([{"role": "user", "content": "What is 2 + 2?"}])
    );
    // A one-off question is not kept as a chat unless asked.
    assert_eq!(seen[0]["ephemeral"], true);
    assert!(seen[0].get("force_mode").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pipe_gets_only_the_final_answer_when_system_2_takes_over() {
    let url = serve(Mock::default()).await;
    let o = nafs(&url, &["ask", "escalate"], None).await;
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(out(&o), "The checked answer 日本 👍\n");
    let e = err(&o);
    assert!(e.contains("System 2 is taking a closer look"), "{e}");
    assert!(e.contains("System 2 · checked · 1.2 s"), "{e}");
    // --quiet: the answer and nothing else.
    let o = nafs(&url, &["ask", "--quiet", "escalate"], None).await;
    assert_eq!(
        (out(&o).as_str(), err(&o).as_str()),
        ("The checked answer 日本 👍\n", "")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stream_writes_words_as_they_come() {
    let url = serve(Mock::default()).await;
    let o = nafs(&url, &["ask", "--stream", "escalate"], None).await;
    assert!(o.status.success(), "{}", err(&o));
    // The draft, a blank line, then System 2's answer; thinking is never printed.
    assert_eq!(out(&o), "a quick draft\n\nThe checked answer 日本 👍\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn json_prints_one_event_per_line() {
    let url = serve(Mock::default()).await;
    let o = nafs(&url, &["ask", "--json", "escalate"], None).await;
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(err(&o), "");
    let lines: Vec<Value> = out(&o)
        .lines()
        .map(|l| serde_json::from_str(l).expect("a JSON line"))
        .collect();
    let names: Vec<&str> = lines.iter().map(|l| l["event"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        vec![
            "start",
            "token",
            "token",
            "decision",
            "token",
            "token",
            "token",
            "verification",
            "done"
        ]
    );
    let last = lines.last().unwrap();
    assert_eq!(
        last["data"]["message"]["content"],
        "The checked answer 日本 👍"
    );
    assert_eq!(last["data"]["assurance"], "verified");
}

#[tokio::test(flavor = "multi_thread")]
async fn options_reach_the_gateway() {
    let mock = Mock::default();
    let url = serve(mock.clone()).await;
    let o = nafs(
        &url,
        &["ask", "--mode", "thorough", "--kb", "papers", "--save", "q"],
        None,
    )
    .await;
    assert!(o.status.success(), "{}", err(&o));
    {
        let seen = mock.seen.lock().unwrap();
        assert_eq!(seen[0]["force_mode"], "slow");
        // The name was turned into the base's id.
        assert_eq!(seen[0]["knowledge"]["kb"], "kb_papers");
        assert!(seen[0].get("ephemeral").is_none());
    }
    let o = nafs(&url, &["ask", "--kb", "nope", "q"], None).await;
    assert_eq!(o.status.code(), Some(1));
    assert!(
        err(&o).contains("no knowledge base named \"nope\". Known: Papers."),
        "{}",
        err(&o)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn failures_have_a_sentence_and_an_exit_code() {
    let url = serve(Mock::default()).await;
    let o = nafs(&url, &["ask", "fail"], None).await;
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(out(&o), "");
    assert!(
        err(&o).contains("nafs: The model server is not running"),
        "{}",
        err(&o)
    );

    let o = nafs(&url, &["ask", "cut"], None).await;
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("stopped early"), "{}", err(&o));

    let o = nafs(&url, &["ask", "refuse"], None).await;
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(err(&o), "nafs: the prompt is too long\n");

    // Nothing listens here.
    let o = nafs("http://127.0.0.1:9", &["ask", "q"], None).await;
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("Cannot reach the gateway"), "{}", err(&o));

    let o = nafs(&url, &["ask", ""], None).await;
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("empty"), "{}", err(&o));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_token_is_sent_and_its_absence_explained() {
    let url = serve(Mock {
        token: Some("a-long-enough-token"),
        ..Default::default()
    })
    .await;
    let o = nafs(&url, &["ask", "q"], None).await;
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("NAFS_TOKEN"), "{}", err(&o));
    let o = nafs(&url, &["ask", "q"], Some("a-long-enough-token")).await;
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(out(&o), "Four.\n");
    let o = nafs(&url, &["--token", "a-long-enough-token", "status"], None).await;
    assert!(o.status.success(), "{}", err(&o));
}

#[tokio::test(flavor = "multi_thread")]
async fn status_reports_the_models() {
    let url = serve(Mock::default()).await;
    let o = nafs(&url, &["status"], None).await;
    assert!(o.status.success(), "{}", err(&o));
    let s = out(&o);
    assert!(
        s.contains("Engine    mock")
            && s.contains("System 1  running · org/quick")
            && s.contains("System 2  running · org/thorough"),
        "{s}"
    );
    let o = nafs(&url, &["status", "--json"], None).await;
    let v: Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!(
        v["system2"],
        json!({"running": true, "model": "org/thorough"})
    );
    let o = nafs("http://127.0.0.1:9", &["status"], None).await;
    assert_eq!(o.status.code(), Some(2));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_full_screen_needs_a_terminal() {
    let o = nafs("http://127.0.0.1:9", &[], None).await;
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("needs a terminal"), "{}", err(&o));
    assert!(err(&o).contains("nafs ask"), "{}", err(&o));
}
