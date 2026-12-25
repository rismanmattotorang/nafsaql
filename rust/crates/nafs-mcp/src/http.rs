//! The Streamable HTTP transport (spec §4.2): one endpoint, `POST /mcp`, answering each request with one JSON
//! object, or with an SSE stream when the request asked for progress. No sessions, no GET stream.

use crate::protocol::*;
use crate::server::{Connection, McpServer};
use crate::{host_only, is_loopback_host};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::future::AbortHandle;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
pub struct HttpOptions {
    /// Bearer tokens a client may present. Empty means no authentication (loopback only; see `main`).
    pub tokens: Vec<String>,
    /// Origins accepted besides loopback ones, written as the browser sends them (`https://app.example`).
    pub allowed_origins: Vec<String>,
    /// Host names accepted besides loopback ones when no token is configured.
    pub allowed_hosts: Vec<String>,
    /// Largest request body, in bytes.
    pub max_body_bytes: usize,
}

impl Default for HttpOptions {
    fn default() -> Self {
        HttpOptions {
            tokens: Vec::new(),
            allowed_origins: Vec::new(),
            allowed_hosts: Vec::new(),
            max_body_bytes: 4 * 1024 * 1024,
        }
    }
}

#[derive(Clone)]
struct HttpState {
    server: Arc<McpServer>,
    opts: Arc<HttpOptions>,
}

pub fn router(server: Arc<McpServer>, opts: HttpOptions) -> Router {
    let limit = opts.max_body_bytes;
    Router::new()
        // GET and DELETE on /mcp answer 405 with `Allow: POST`: there is no standalone stream and no session.
        .route("/mcp", post(post_mcp))
        .route("/healthz", get(|| async { Json(json!({"status": "ok"})) }))
        .layer(DefaultBodyLimit::max(limit))
        .with_state(HttpState {
            server,
            opts: Arc::new(opts),
        })
}

fn reply(status: u16, body: Value) -> Response {
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::OK),
        Json(body),
    )
        .into_response()
}

fn refuse(status: u16, e: RpcError, id: Option<&Value>) -> Response {
    reply(status, e.to_response(id))
}

fn header_str<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name).and_then(|v| v.to_str().ok())
}

/// Compare a presented token with every configured one without stopping at the first difference.
fn token_known(tokens: &[String], presented: &str) -> bool {
    let eq = |a: &[u8], b: &[u8]| {
        a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
    };
    tokens.iter().fold(false, |found, t| {
        found | eq(t.as_bytes(), presented.as_bytes())
    })
}

/// DNS-rebinding guard: a present `Origin` must be a loopback origin or one the operator listed, and without
/// tokens the `Host` must name this machine.
fn guard(h: &HeaderMap, opts: &HttpOptions) -> Result<(), Box<Response>> {
    let forbidden = |why: &str| {
        Err(Box::new(refuse(
            403,
            RpcError::invalid_request(why.to_string()),
            None,
        )))
    };
    if let Some(origin) = h.get(header::ORIGIN) {
        let Ok(origin) = origin.to_str() else {
            return forbidden("the Origin header is not readable");
        };
        let listed = opts.allowed_origins.iter().any(|o| {
            o.trim_end_matches('/')
                .eq_ignore_ascii_case(origin.trim_end_matches('/'))
        });
        let local = origin.split_once("://").is_some_and(|(scheme, rest)| {
            (scheme == "http" || scheme == "https")
                && !rest.contains('/')
                && !rest.contains('@')
                && is_loopback_host(rest)
        });
        if !(listed || local) {
            return forbidden("this origin is not allowed (see --allow-origin)");
        }
    }
    if opts.tokens.is_empty() {
        let host = header_str(h, "host").unwrap_or("");
        let named = opts
            .allowed_hosts
            .iter()
            .any(|a| a.eq_ignore_ascii_case(&host_only(host)));
        if !(is_loopback_host(host) || named) {
            return forbidden(
                "this host name is not allowed (see --allowed-host, or set access tokens)",
            );
        }
    }
    Ok(())
}

fn authorize(h: &HeaderMap, opts: &HttpOptions) -> Result<(), Box<Response>> {
    if opts.tokens.is_empty() {
        return Ok(());
    }
    let presented = header_str(h, "authorization").and_then(|v| {
        v.strip_prefix("Bearer ")
            .or_else(|| v.strip_prefix("bearer "))
    });
    if presented.is_some_and(|t| token_known(&opts.tokens, t.trim())) {
        return Ok(());
    }
    tracing::warn!("refused a request with a missing or unknown access token");
    let mut r = refuse(
        401,
        RpcError::invalid_request("a valid bearer token is required"),
        None,
    );
    r.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static("Bearer realm=\"nafs-mcp\""),
    );
    Err(Box::new(r))
}

/// `Mcp-Name` may be carried as `=?base64?...?=` when the name is not plain ASCII.
fn decode_header_value(v: &str) -> Option<String> {
    use base64::Engine;
    match v
        .strip_prefix("=?base64?")
        .and_then(|r| r.strip_suffix("?="))
    {
        Some(b64) => {
            String::from_utf8(base64::engine::general_purpose::STANDARD.decode(b64).ok()?).ok()
        }
        None => Some(v.to_string()),
    }
}

/// 2026-07-28 mirrors the version, the method and the tool, prompt or resource name into headers, and the
/// server refuses a request whose headers and body disagree (`HeaderMismatch`, -32020).
fn check_modern_headers(
    h: &HeaderMap,
    method: &str,
    params: &Value,
    body_pv: &Value,
) -> Result<(), RpcError> {
    let mismatch = |m: String| {
        Err(RpcError::new(HEADER_MISMATCH, format!("Header mismatch: {m}")).status(400))
    };
    match header_str(h, "mcp-protocol-version") {
        None => return mismatch("the MCP-Protocol-Version header is missing".into()),
        Some(v) if Some(v.trim()) != body_pv.as_str() => {
            return mismatch(format!(
                "MCP-Protocol-Version header value '{v}' does not match the body value {body_pv}"
            ))
        }
        Some(_) => {}
    }
    match header_str(h, "mcp-method") {
        None => return mismatch("the Mcp-Method header is missing".into()),
        Some(v) if v.trim() != method => {
            return mismatch(format!(
                "Mcp-Method header value '{v}' does not match the body value '{method}'"
            ))
        }
        Some(_) => {}
    }
    let named = match method {
        "tools/call" | "prompts/get" => params["name"].as_str(),
        "resources/read" => params["uri"].as_str(),
        _ => None,
    };
    if let Some(body_name) = named {
        match header_str(h, "mcp-name")
            .map(str::trim)
            .map(decode_header_value)
        {
            None => return mismatch("the Mcp-Name header is missing".into()),
            Some(None) => return mismatch("the Mcp-Name header is not valid Base64".into()),
            Some(Some(v)) if v != body_name => {
                return mismatch(format!(
                    "Mcp-Name header value '{v}' does not match the body value '{body_name}'"
                ))
            }
            Some(Some(_)) => {}
        }
    }
    Ok(())
}

/// The handshake revision a request without modern metadata is served under.
fn legacy_version(h: &HeaderMap) -> Result<String, RpcError> {
    match header_str(h, "mcp-protocol-version").map(str::trim) {
        // Clients older than 2025-06-18 send no header.
        None => Ok("2025-03-26".to_string()),
        Some(v) if LEGACY_VERSIONS.contains(&v) => Ok(v.to_string()),
        Some(MODERN_VERSION) => Err(RpcError::invalid_params(format!(
            "Missing required _meta field: {META_PROTOCOL_VERSION}"
        ))
        .status(400)),
        Some(v) => Err(RpcError::unsupported_version(&json!(v))),
    }
}

/// Stops the request's task when the response stream is dropped, which is how an HTTP client cancels.
struct AbortOnDrop(AbortHandle);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn post_mcp(State(st): State<HttpState>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(r) = guard(&headers, &st.opts) {
        return *r;
    }
    if let Err(r) = authorize(&headers, &st.opts) {
        return *r;
    }
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return refuse(
                400,
                RpcError::new(PARSE_ERROR, format!("Parse error: {e}")),
                None,
            )
        }
    };
    let (id, method, params) = match classify(msg) {
        Err((id, e)) => return refuse(400, e, id.as_ref()),
        // Nothing a client can usefully notify over HTTP: cancellation is closing the response stream.
        Ok(Incoming::Response) | Ok(Incoming::Notification { .. }) => {
            return StatusCode::ACCEPTED.into_response()
        }
        Ok(Incoming::Request { id, method, params }) => (id, method, params),
    };
    let conn = match params["_meta"].get(META_PROTOCOL_VERSION) {
        Some(body_pv) => {
            if let Err(e) = check_modern_headers(&headers, &method, &params, body_pv) {
                return refuse(e.http_status, e, Some(&id));
            }
            Connection::http(LEGACY_VERSIONS[0])
        }
        None => match legacy_version(&headers) {
            Ok(v) => Connection::http(&v),
            Err(e) => return refuse(e.http_status, e, Some(&id)),
        },
    };
    let wants_stream = method == "tools/call"
        && !params["_meta"]["progressToken"].is_null()
        && headers
            .get_all(header::ACCEPT)
            .iter()
            .any(|a| a.to_str().is_ok_and(|a| a.contains("text/event-stream")));
    if !wants_stream {
        // Run inside the handler: when the client goes away the future is dropped and the work stops with it.
        let out = st
            .server
            .handle_request(&conn, &id, &method, params, None)
            .await;
        return reply(out.http_status, out.response);
    }
    if let Err(e) = st.server.check(&conn, &method, &params) {
        return refuse(e.http_status, e, Some(&id));
    }
    let (tx, rx) = mpsc::unbounded_channel::<Value>();
    let server = st.server.clone();
    let (work, handle) = futures::future::abortable(async move {
        let out = server
            .handle_request(&conn, &id, &method, params, Some(tx.clone()))
            .await;
        let _ = tx.send(out.response);
    });
    tokio::spawn(work);
    let stream = futures::stream::unfold((rx, AbortOnDrop(handle)), |(mut rx, guard)| async move {
        let msg = rx.recv().await?;
        let ev = Event::default().event("message").data(msg.to_string());
        Some((Ok::<_, std::convert::Infallible>(ev), (rx, guard)))
    });
    let mut r = Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response();
    // Tell a reverse proxy not to hold the events back.
    r.headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    r
}
