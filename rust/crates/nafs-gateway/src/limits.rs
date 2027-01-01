//! Phase 47 (docs/spec/nonfunctional_spec.md): what keeps a busy, attacked or stopping gateway bounded.
//!
//! - admission control: a cap on chat requests in flight, answered with 503 and `Retry-After` when full, so a burst
//!   does not pile up behind the model slots for the length of the queue timeout (NFR-471);
//! - a token bucket per bearer token in place of the fixed one-minute window, with an exact `Retry-After` (NFR-472);
//! - shutdown: new work is refused, sockets are told to close, and requests in flight get a bounded time (NFR-473);
//! - `/livez` and `/readyz`, with the backend probe cached so an unauthenticated caller cannot make the gateway
//!   hammer the model servers (NFR-474);
//! - a request id on every response and in every log line of the request, counters by status (NFR-475);
//! - a cap on open connections (NFR-476).
use crate::api::AppState;
use axum::extract::{Request, State};
use axum::http::{header, HeaderName, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use nafs_core::Config;
use nafs_types::LockExt;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{watch, OwnedSemaphorePermit, Semaphore};
use tracing::Instrument;

/// How long one backend probe answers `/healthz` and `/readyz`.
const HEALTH_TTL: Duration = Duration::from_secs(1);
/// What a refused client is told to wait when the gateway is full.
const OVERLOAD_RETRY_S: u64 = 2;
pub const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// A JSON error in the API's envelope with `Retry-After`.
fn busy(status: StatusCode, code: &str, message: &str, retry_s: u64) -> Response {
    let mut r = (status, Json(json!({"code": code, "message": message}))).into_response();
    if let Ok(v) = HeaderValue::from_str(&retry_s.max(1).to_string()) {
        r.headers_mut().insert(header::RETRY_AFTER, v);
    }
    r
}

/// A token bucket: `capacity` requests at once, refilled at `per_s`.
#[derive(Clone, Copy)]
struct Bucket {
    tokens: f64,
    last: Instant,
}
impl Bucket {
    /// Takes one token, or says how many seconds until there is one.
    fn take(&mut self, now: Instant, capacity: f64, per_s: f64) -> Result<(), u64> {
        let dt = now.saturating_duration_since(self.last).as_secs_f64();
        self.tokens = (self.tokens + dt * per_s).min(capacity);
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            Ok(())
        } else {
            Err(((1.0 - self.tokens) / per_s).ceil().max(1.0) as u64)
        }
    }
}

/// The backends as last probed.
#[derive(Clone)]
pub struct Probe {
    pub name: String,
    pub s1: bool,
    pub s2: bool,
    /// Why each model server is not ready, as the probe reported it.
    pub why: [Option<String>; 2],
}
impl Probe {
    /// One model's state for `/healthz`: ready, loading (the server answers 503 while it reads the weights),
    /// unreachable (nothing listens: not started, or stopped) or failed (anything else).
    pub fn model_json(&self, system1: bool) -> Value {
        let (ok, why) = if system1 {
            (self.s1, &self.why[0])
        } else {
            (self.s2, &self.why[1])
        };
        let state = match (ok, why.as_deref()) {
            (true, _) => "ready",
            (false, Some("not reachable")) => "unreachable",
            (false, Some(e)) if e.contains("503") => "loading",
            _ => "failed",
        };
        match why {
            Some(e) if !ok => json!({"state": state, "error": e}),
            _ => json!({"state": state}),
        }
    }
}

/// The bearer token carried in a WebSocket handshake's `Sec-WebSocket-Protocol` as `nafs.token.<base64url>`
/// (no padding), so it need not be in the URL, where proxies log it and browsers remember it.
pub fn token_from_protocols(offered: &str) -> Option<String> {
    let enc = offered
        .split(',')
        .find_map(|p| p.trim().strip_prefix("nafs.token."))?;
    let (mut out, mut acc, mut bits) = (Vec::with_capacity(enc.len()), 0u32, 0u32);
    for c in enc.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    String::from_utf8(out).ok().filter(|t| !t.is_empty())
}

pub struct Limits {
    max_inflight: usize,
    inflight: Arc<AtomicUsize>,
    /// One bucket per configured token (the key is the token's position, never the secret).
    buckets: Mutex<HashMap<usize, Bucket>>,
    shutdown: watch::Sender<bool>,
    health: tokio::sync::Mutex<Option<(Instant, Probe)>>,
    http_inflight: Arc<AtomicUsize>,
}

/// One admitted chat request; the slot is free again when this is dropped, however the request ended.
pub struct Permit(Arc<AtomicUsize>);
impl Drop for Permit {
    fn drop(&mut self) {
        let n = self.0.fetch_sub(1, Ordering::SeqCst) - 1;
        metrics::gauge!("nafs_chat_inflight").set(n as f64);
    }
}

struct Counted(Arc<AtomicUsize>);
impl Drop for Counted {
    fn drop(&mut self) {
        let n = self.0.fetch_sub(1, Ordering::SeqCst) - 1;
        metrics::gauge!("nafs_http_inflight").set(n as f64);
    }
}

impl Limits {
    pub fn new(cfg: &Config) -> Self {
        Self {
            max_inflight: cfg.server.max_inflight_requests,
            inflight: Arc::new(AtomicUsize::new(0)),
            buckets: Mutex::new(HashMap::new()),
            shutdown: watch::channel(false).0,
            health: tokio::sync::Mutex::new(None),
            http_inflight: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Chat requests admitted and not yet finished.
    pub fn inflight(&self) -> usize {
        self.inflight.load(Ordering::SeqCst)
    }

    /// Admit one chat request, or answer 503 with `Retry-After`: the gateway is stopping or is full. A request
    /// refused here has cost nothing; one accepted past the cap would wait for a model slot for minutes.
    #[allow(clippy::result_large_err)]
    pub fn admit(&self) -> Result<Permit, Response> {
        if self.shutting_down() {
            metrics::counter!("nafs_admission_rejected_total", "reason" => "shutdown").increment(1);
            return Err(busy(
                StatusCode::SERVICE_UNAVAILABLE,
                "E_SHUTTING_DOWN",
                "the server is shutting down; retry in a moment",
                OVERLOAD_RETRY_S,
            ));
        }
        let mut n = self.inflight.load(Ordering::SeqCst);
        loop {
            if self.max_inflight > 0 && n >= self.max_inflight {
                metrics::counter!("nafs_admission_rejected_total", "reason" => "full").increment(1);
                return Err(busy(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "E_OVERLOADED",
                    &format!(
                        "the server is at its limit of {} requests in flight; retry in a moment",
                        self.max_inflight
                    ),
                    OVERLOAD_RETRY_S,
                ));
            }
            match self
                .inflight
                .compare_exchange_weak(n, n + 1, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => break,
                Err(now) => n = now,
            }
        }
        metrics::gauge!("nafs_chat_inflight").set((n + 1) as f64);
        Ok(Permit(self.inflight.clone()))
    }

    /// One request against token number `key`: `rpm` a minute, `burst` at once (0 = `rpm`). `rpm` 0 = no limit.
    #[allow(clippy::result_large_err)]
    pub fn rate(&self, key: usize, rpm: u32, burst: u32) -> Result<(), Response> {
        if rpm == 0 {
            return Ok(());
        }
        let capacity = if burst == 0 { rpm } else { burst } as f64;
        let now = Instant::now();
        let r = self
            .buckets
            .locked()
            .entry(key)
            .or_insert(Bucket {
                tokens: capacity,
                last: now,
            })
            .take(now, capacity, rpm as f64 / 60.0);
        r.map_err(|wait| {
            metrics::counter!("nafs_rate_limited_total").increment(1);
            busy(
                StatusCode::TOO_MANY_REQUESTS,
                "E_RATE_LIMITED",
                "rate limited",
                wait,
            )
        })
    }

    pub fn shutting_down(&self) -> bool {
        *self.shutdown.borrow()
    }
    /// From now on new chat requests are refused, `/readyz` says 503 and room sockets close.
    pub fn begin_shutdown(&self) {
        self.shutdown.send_replace(true);
    }
    /// Completes when shutdown has begun.
    pub fn stopped(&self) -> impl std::future::Future<Output = ()> + Send + 'static {
        let mut rx = self.shutdown.subscribe();
        async move {
            let _began = rx.wait_for(|d| *d).await.is_ok();
        }
    }

    /// Whether the two model servers answer, asked at most once a second however many callers ask.
    pub async fn probe(&self, orch: &nafs_core::orchestrator::Orchestrator) -> Probe {
        let mut g = self.health.lock().await;
        let pair = orch.active();
        if let Some((t, p)) = &*g {
            if t.elapsed() < HEALTH_TTL && p.name == pair.name {
                return p.clone();
            }
        }
        let (a, b) = tokio::join!(pair.s1.health(), pair.s2.health());
        let p = Probe {
            name: pair.name.clone(),
            s1: a.ok,
            s2: b.ok,
            why: [a.error, b.error],
        };
        *g = Some((Instant::now(), p.clone()));
        p
    }
}

/// Liveness: the process is up and its runtime answers. No backend is asked, so a supervisor never restarts the
/// gateway because a model server is slow.
pub async fn livez(State(s): State<AppState>) -> Json<Value> {
    Json(json!({"status": "ok", "uptime_s": s.started.elapsed().as_secs()}))
}

/// Readiness: 200 only when both model servers answer and the gateway is not stopping; 503 otherwise, so a load
/// balancer stops sending work here without killing the process.
pub async fn readyz(State(s): State<AppState>) -> Response {
    let stopping = s.limits.shutting_down();
    let p = s.limits.probe(&s.orch).await;
    let ready = p.s1 && p.s2 && !stopping;
    let body = Json(json!({
        "status": if ready { "ready" } else if stopping { "shutting_down" } else { "not_ready" },
        "backend": p.name,
        "backends": {"system1": if p.s1 { "ready" } else { "unavailable" }, "system2": if p.s2 { "ready" } else { "unavailable" }},
        "inflight": s.limits.inflight(),
    }));
    if ready {
        body.into_response()
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, body).into_response()
    }
}

/// A caller's request id if it is short and plain (it goes into logs), otherwise a new one.
pub fn request_id(given: Option<&str>) -> String {
    match given {
        Some(g)
            if !g.is_empty()
                && g.len() <= 64
                && g.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) =>
        {
            g.to_string()
        }
        _ => uuid::Uuid::new_v4().simple().to_string(),
    }
}

/// Outermost layer: a request id (echoed, and on every log line of the request), `nosniff` on every response,
/// `no-store` on API answers, a bound on a stalled request body, and counters by method and status. The path is logged without its query, which may
/// carry a WebSocket token.
pub async fn observe(State(s): State<AppState>, req: Request, next: Next) -> Response {
    let id = request_id(req.headers().get(&REQUEST_ID).and_then(|v| v.to_str().ok()));
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let t0 = Instant::now();
    let n = s.limits.http_inflight.fetch_add(1, Ordering::SeqCst) + 1;
    metrics::gauge!("nafs_http_inflight").set(n as f64);
    let counted = Counted(s.limits.http_inflight.clone());
    // A request that stops sending its body does not hold its connection and handler for ever (NFR-476): the
    // longest pause between two pieces of a body is bounded.
    let pause = s.cfg.server.request_body_timeout_s;
    let req = if pause > 0 {
        req.map(|b| {
            axum::body::Body::new(tower_http::timeout::TimeoutBody::new(
                Duration::from_secs(pause),
                b,
            ))
        })
    } else {
        req
    };
    let span = tracing::info_span!("http", request_id = %id);
    let mut resp = next.run(req).instrument(span).await;
    drop(counted);
    let status = resp.status();
    let h = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&id) {
        h.insert(REQUEST_ID, v);
    }
    h.entry(header::X_CONTENT_TYPE_OPTIONS)
        .or_insert(HeaderValue::from_static("nosniff"));
    if path.starts_with("/v1/") {
        h.entry(header::CACHE_CONTROL)
            .or_insert(HeaderValue::from_static("no-store"));
    }
    metrics::counter!("nafs_http_requests_total", "method" => method.as_str().to_string(), "status" => status.as_u16().to_string())
        .increment(1);
    tracing::debug!(request_id = %id, %method, path, status = status.as_u16(), ms = t0.elapsed().as_millis() as u64, "http");
    resp
}

/// A TCP listener that holds at most `max` connections open; further ones wait in the kernel's accept queue
/// instead of each taking a task, buffers and a file descriptor here.
pub struct CappedListener {
    inner: tokio::net::TcpListener,
    sem: Option<Arc<Semaphore>>,
}
impl CappedListener {
    pub fn new(inner: tokio::net::TcpListener, max: usize) -> Self {
        Self {
            inner,
            sem: (max > 0).then(|| Arc::new(Semaphore::new(max))),
        }
    }
}
pub struct CappedIo {
    io: tokio::net::TcpStream,
    _permit: Option<OwnedSemaphorePermit>,
}
impl axum::serve::Listener for CappedListener {
    type Io = CappedIo;
    type Addr = std::net::SocketAddr;
    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let permit = match &self.sem {
            // The semaphore is never closed.
            Some(s) => s.clone().acquire_owned().await.ok(),
            None => None,
        };
        let (io, addr) = axum::serve::Listener::accept(&mut self.inner).await;
        (
            CappedIo {
                io,
                _permit: permit,
            },
            addr,
        )
    }
    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.inner.local_addr()
    }
}
/// Serve until `signal` completes, then drain: new chat requests are refused, room sockets close, idle
/// connections end, and requests in flight get `server.shutdown_grace_s` to finish. Returns whether everything
/// finished inside that time (`false`: the caller exits with requests still in flight, which are then cut off).
pub async fn serve_until(
    listener: CappedListener,
    app: axum::Router,
    state: AppState,
    signal: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<bool> {
    let grace = Duration::from_secs(state.cfg.server.shutdown_grace_s);
    let (began_tx, began_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = axum::serve(listener, app.into_make_service()).with_graceful_shutdown(async move {
        signal.await;
        state.limits.begin_shutdown();
        tracing::info!(
            inflight = state.limits.inflight(),
            "shutting down: draining requests in flight for up to {} s",
            grace.as_secs()
        );
        let _ = began_tx.send(());
    });
    tokio::select! {
        r = std::future::IntoFuture::into_future(serve) => r.map(|_| true),
        _ = async {
            // Only a shutdown that has begun starts the clock.
            if began_rx.await.is_ok() {
                tokio::time::sleep(grace).await;
            } else {
                std::future::pending::<()>().await;
            }
        } => {
            tracing::warn!("requests were still in flight after {} s; exiting", grace.as_secs());
            Ok(false)
        }
    }
}

impl AsyncRead for CappedIo {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.io).poll_read(cx, buf)
    }
}
impl AsyncWrite for CappedIo {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.io).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[std::io::IoSlice<'_>],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.io).poll_write_vectored(cx, bufs)
    }
    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn a_bucket_allows_its_burst_then_its_rate() {
        let t0 = Instant::now();
        let mut b = Bucket {
            tokens: 3.0,
            last: t0,
        };
        // 3 at once, 60 a minute.
        for _ in 0..3 {
            assert!(b.take(t0, 3.0, 1.0).is_ok());
        }
        assert_eq!(b.take(t0, 3.0, 1.0), Err(1));
        // Half a second later there is still no whole token; after a second there is exactly one.
        assert_eq!(b.take(t0 + Duration::from_millis(500), 3.0, 1.0), Err(1));
        assert!(b.take(t0 + Duration::from_millis(1000), 3.0, 1.0).is_ok());
        assert!(b.take(t0 + Duration::from_millis(1000), 3.0, 1.0).is_err());
        // A long pause refills to the burst and no further.
        let later = t0 + Duration::from_secs(3600);
        for _ in 0..3 {
            assert!(b.take(later, 3.0, 1.0).is_ok());
        }
        assert!(b.take(later, 3.0, 1.0).is_err());
        // A slow rate says how long to wait: 6 a minute is one every ten seconds.
        let mut slow = Bucket {
            tokens: 0.0,
            last: t0,
        };
        assert_eq!(slow.take(t0, 1.0, 0.1), Err(10));
    }

    #[test]
    fn a_websocket_token_is_read_from_the_offered_protocols() {
        // base64url("test-token-0123456789"), no padding.
        let enc = "dGVzdC10b2tlbi0wMTIzNDU2Nzg5";
        assert_eq!(
            token_from_protocols(&format!("nafs.v1, nafs.token.{enc}")).as_deref(),
            Some("test-token-0123456789")
        );
        // Characters a header token cannot carry survive the encoding: "a+b/c=d?" -> "YStiL2M9ZD8".
        assert_eq!(
            token_from_protocols("nafs.token.YStiL2M9ZD8").as_deref(),
            Some("a+b/c=d?")
        );
        for bad in ["nafs.v1", "", "nafs.token.", "nafs.token.a+b", "token.abc"] {
            assert_eq!(token_from_protocols(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_model_state_says_why_it_is_not_ready() {
        let p = Probe {
            name: "x".into(),
            s1: true,
            s2: false,
            why: [None, Some("not reachable".into())],
        };
        assert_eq!(p.model_json(true), json!({"state": "ready"}));
        assert_eq!(p.model_json(false)["state"], "unreachable");
        let p = Probe {
            why: [
                Some("HTTP 503 Service Unavailable".into()),
                Some("HTTP 500".into()),
            ],
            s1: false,
            ..p
        };
        assert_eq!(p.model_json(true)["state"], "loading");
        assert_eq!(p.model_json(false)["state"], "failed");
    }

    #[test]
    fn request_ids_from_callers_are_kept_only_when_plain() {
        assert_eq!(request_id(Some("abc-123_X.9")), "abc-123_X.9");
        for bad in ["", "a b", "x\"y", "new\nline", &"a".repeat(65)] {
            let id = request_id(Some(bad));
            assert_ne!(id, bad);
            assert_eq!(id.len(), 32);
        }
        assert_eq!(request_id(None).len(), 32);
    }

    #[tokio::test]
    async fn the_listener_holds_no_more_connections_than_its_cap() {
        use axum::serve::Listener;
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let mut capped = CappedListener::new(l, 1);
        let mut c1 = tokio::net::TcpStream::connect(addr).await.unwrap();
        let mut c2 = tokio::net::TcpStream::connect(addr).await.unwrap();
        let (mut s1, _) = capped.accept().await;
        // The second connection is in the kernel's queue; the listener does not take it while the first is open.
        assert!(
            tokio::time::timeout(Duration::from_millis(300), capped.accept())
                .await
                .is_err()
        );
        c1.write_all(b"hi").await.unwrap();
        let mut buf = [0u8; 2];
        s1.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"hi");
        drop(s1);
        let (mut s2, _) = tokio::time::timeout(Duration::from_secs(5), capped.accept())
            .await
            .expect("the slot is free once the first connection closes");
        s2.write_all(b"ok").await.unwrap();
        c2.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"ok");
    }

    // ---- The whole gateway against a model server that only waits: no model is needed (NFR-47x).

    #[derive(Clone, Default)]
    struct Mock {
        hold_ms: Arc<AtomicUsize>,
        hits: Arc<AtomicUsize>,
        active: Arc<AtomicUsize>,
    }
    struct Active(Arc<AtomicUsize>);
    impl Drop for Active {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    /// Every call waits `hold_ms`, then fails: a model server that is busy and then of no use.
    async fn mock_call(State(m): State<Mock>) -> Response {
        m.hits.fetch_add(1, Ordering::SeqCst);
        m.active.fetch_add(1, Ordering::SeqCst);
        let _active = Active(m.active.clone());
        tokio::time::sleep(Duration::from_millis(
            m.hold_ms.load(Ordering::SeqCst) as u64
        ))
        .await;
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": {"message": "mock"}})),
        )
            .into_response()
    }

    struct Gateway {
        state: AppState,
        addr: std::net::SocketAddr,
        mock: Mock,
        stop: Option<tokio::sync::oneshot::Sender<()>>,
        served: tokio::task::JoinHandle<std::io::Result<bool>>,
        dir: std::path::PathBuf,
    }
    impl Drop for Gateway {
        fn drop(&mut self) {
            self.served.abort();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    async fn gateway(hold_ms: usize, tokens: &[&str], tweak: impl FnOnce(&mut Config)) -> Gateway {
        let mock = Mock::default();
        mock.hold_ms.store(hold_ms, Ordering::SeqCst);
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let backend = axum::Router::new()
            .fallback(mock_call)
            .with_state(mock.clone());
        tokio::spawn(async move { axum::serve(l, backend).await.unwrap() });
        let mut cfg = Config::load(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../config/nafs-aql.toml"
        ))
        .unwrap();
        for set in cfg.backends.values_mut() {
            set.system1.url = format!("http://127.0.0.1:{port}/v1");
            set.system2.url = format!("http://127.0.0.1:{port}/v1");
        }
        cfg.backend_retry.max_attempts = 1;
        cfg.knowledge.enabled = false;
        let dir = std::env::temp_dir().join(format!("nafs-p47-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = |n: &str| dir.join(n).display().to_string();
        cfg.storage.sqlite_path = at("db.sqlite");
        cfg.storage.trace_path = at("trace.jsonl");
        cfg.gate.calibration_file = at("cal.json");
        cfg.gate.params_file = at("params.json");
        cfg.arc.dir = at("arc");
        tweak(&mut cfg);
        let cfg = Arc::new(cfg);
        let store = Arc::new(
            nafs_memory::Store::open(
                std::path::Path::new(&cfg.storage.sqlite_path),
                std::path::Path::new(&cfg.storage.trace_path),
            )
            .unwrap(),
        );
        let orch = Arc::new(nafs_core::Orchestrator::new(cfg.clone(), store.clone()));
        let prom = metrics_exporter_prometheus::PrometheusBuilder::new()
            .build_recorder()
            .handle();
        let state = crate::api::new_state(
            cfg.clone(),
            orch,
            store,
            prom,
            tokens.iter().map(|t| t.to_string()).collect(),
            None,
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let served = tokio::spawn(serve_until(
            CappedListener::new(l, cfg.server.max_connections),
            crate::api::router(state.clone()),
            state.clone(),
            async move {
                // A dropped sender is not a stop signal.
                if stopped.await.is_err() {
                    std::future::pending::<()>().await;
                }
            },
        ));
        Gateway {
            state,
            addr,
            mock,
            stop: Some(stop),
            served,
            dir,
        }
    }

    const CHAT: &str =
        r#"{"messages":[{"role":"user","content":"What is 2 + 2?"}],"force_mode":"fast"}"#;

    fn request(
        addr: std::net::SocketAddr,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> String {
        let mut r = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
        for (k, v) in headers {
            r.push_str(&format!("{k}: {v}\r\n"));
        }
        if !body.is_empty() {
            r.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            ));
        }
        r + "\r\n" + body
    }

    /// One request on its own connection: (status, the header block in lower case, body).
    async fn http(
        addr: std::net::SocketAddr,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (u16, String, String) {
        let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
        c.write_all(request(addr, method, path, headers, body).as_bytes())
            .await
            .unwrap();
        let mut raw = Vec::new();
        tokio::time::timeout(Duration::from_secs(60), c.read_to_end(&mut raw))
            .await
            .expect("the gateway answers")
            .unwrap();
        let text = String::from_utf8_lossy(&raw).to_string();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        (status, head.to_lowercase(), body.to_string())
    }

    async fn until(what: &str, f: impl Fn() -> bool) {
        for _ in 0..400 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("timed out waiting until {what}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn liveness_readiness_and_the_headers_on_every_response() {
        let g = gateway(0, &[], |_| {}).await;
        let (st, head, body) =
            http(g.addr, "GET", "/livez", &[("X-Request-Id", "abc-1")], "").await;
        assert_eq!(st, 200, "{body}");
        assert!(head.contains("x-request-id: abc-1"), "{head}");
        assert!(head.contains("x-content-type-options: nosniff"), "{head}");
        // A request id that could not be logged safely is replaced.
        let (_, head, _) = http(g.addr, "GET", "/livez", &[("X-Request-Id", "a b;c")], "").await;
        assert!(
            head.contains("x-request-id: ") && !head.contains("a b;c"),
            "{head}"
        );
        // The model servers do not answer: alive, but not ready; `/healthz` keeps its 200 and its shape.
        let (st, _, body) = http(g.addr, "GET", "/readyz", &[], "").await;
        assert_eq!(st, 503, "{body}");
        assert!(body.contains("not_ready"), "{body}");
        let (st, _, body) = http(g.addr, "GET", "/healthz", &[], "").await;
        assert_eq!(st, 200);
        assert!(body.contains("degraded"), "{body}");
        assert!(
            body.contains("\"name\":\"Nafs-Aql\"") && body.contains("\"version\""),
            "{body}"
        );
        assert!(
            body.contains("\"state\":\"failed\""),
            "the mock answers 500: {body}"
        );
        // An API answer is not to be cached; a refusal carries the id and the envelope too.
        let (st, head, body) = http(
            g.addr,
            "GET",
            "/v1/harness",
            &[("Origin", "http://evil.example")],
            "",
        )
        .await;
        assert_eq!(st, 403, "{body}");
        assert!(head.contains("x-request-id: "), "{head}");
        let (st, head, _) = http(g.addr, "GET", "/v1/bench/prompt-sets", &[], "").await;
        assert_eq!(st, 200);
        assert!(head.contains("cache-control: no-store"), "{head}");
        // The probe is cached: many health calls make few calls to the model servers.
        let before = g.mock.hits.load(Ordering::SeqCst);
        for _ in 0..20 {
            http(g.addr, "GET", "/healthz", &[], "").await;
        }
        let probes = g.mock.hits.load(Ordering::SeqCst) - before;
        assert!(probes <= 8, "20 health calls made {probes} backend calls");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_full_gateway_answers_503_and_a_finished_request_frees_its_slot() {
        let g = gateway(300, &[], |c| c.server.max_inflight_requests = 2).await;
        let held = (
            g.state.limits.admit().unwrap(),
            g.state.limits.admit().unwrap(),
        );
        for path in ["/v1/chat", "/v1/chat/stream"] {
            let (st, head, body) = http(g.addr, "POST", path, &[], CHAT).await;
            assert_eq!(st, 503, "{path}: {body}");
            assert!(body.contains("E_OVERLOADED"), "{body}");
            assert!(head.contains("retry-after: 2"), "{head}");
        }
        assert_eq!(
            g.mock.hits.load(Ordering::SeqCst),
            0,
            "a refused request costs the model nothing"
        );
        // A request that is not valid is still told so, not that the server is busy.
        let (st, _, _) = http(g.addr, "POST", "/v1/chat/stream", &[], r#"{"messages":[]}"#).await;
        assert_eq!(st, 400);
        drop(held.0);
        let (st, _, body) = http(g.addr, "POST", "/v1/chat", &[], CHAT).await;
        assert!(!body.contains("E_OVERLOADED"), "{st} {body}");
        assert!(
            g.mock.hits.load(Ordering::SeqCst) > 0,
            "the admitted request reached the model server"
        );
        // Its slot is free again, whatever its outcome; only the permit still held here counts.
        assert_eq!(g.state.limits.inflight(), 1);
        drop(held.1);
        // A burst: every request is answered, none above the cap runs, and no slot leaks.
        let mut tasks = vec![];
        for i in 0..24 {
            let addr = g.addr;
            let path = if i % 2 == 0 {
                "/v1/chat"
            } else {
                "/v1/chat/stream"
            };
            tasks.push(tokio::spawn(async move {
                http(addr, "POST", path, &[], CHAT).await
            }));
        }
        let (mut refused, mut admitted) = (0, 0);
        for t in tasks {
            let (st, _, body) = t.await.unwrap();
            if st == 503 && body.contains("E_OVERLOADED") {
                refused += 1;
            } else {
                admitted += 1;
            }
        }
        assert_eq!(refused + admitted, 24);
        assert!(admitted >= 2, "admitted {admitted}");
        assert!(
            refused >= 12,
            "a burst of 24 against a cap of 2 refused only {refused}"
        );
        let limits = &g.state.limits;
        until("no slot is held", || limits.inflight() == 0).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_client_that_disconnects_frees_its_slot_and_stops_the_model_call() {
        let g = gateway(120_000, &[], |_| {}).await;
        let (limits, mock) = (&g.state.limits, &g.mock);
        for path in ["/v1/chat", "/v1/chat/stream"] {
            let mut c = tokio::net::TcpStream::connect(g.addr).await.unwrap();
            c.write_all(request(g.addr, "POST", path, &[], CHAT).as_bytes())
                .await
                .unwrap();
            until("the request is in flight at the model server", || {
                limits.inflight() == 1 && mock.active.load(Ordering::SeqCst) >= 1
            })
            .await;
            drop(c);
            // The model server would have held the call for two minutes.
            until("the slot is free", || limits.inflight() == 0).await;
            until("the model call is dropped", || {
                mock.active.load(Ordering::SeqCst) == 0
            })
            .await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_token_is_held_to_its_burst_and_told_how_long_to_wait() {
        let tok = "test-token-0123456789";
        let g = gateway(0, &[tok], |c| {
            c.server.rate_limit_per_token_rpm = 60;
            // Three at once: the socket handshake below, then two requests.
            c.server.rate_limit_burst = 3;
            c.server.metrics_require_auth = true;
        })
        .await;
        let auth = [("Authorization", "Bearer test-token-0123456789")];
        let (st, _, _) = http(g.addr, "GET", "/v1/bench/prompt-sets", &[], "").await;
        assert_eq!(st, 401);
        let (st, _, _) = http(
            g.addr,
            "GET",
            "/v1/bench/prompt-sets",
            &[("Authorization", "Bearer test-token-012345678X")],
            "",
        )
        .await;
        assert_eq!(st, 401);
        // A room socket's handshake may carry the token as a subprotocol instead of in the URL: it passes auth
        // (and is then refused for other reasons: no such room), where one without a token is refused with 401.
        let ws = "/ws/rooms/00000000-0000-0000-0000-000000000000";
        let offer = [(
            "Sec-WebSocket-Protocol",
            "nafs.v1, nafs.token.dGVzdC10b2tlbi0wMTIzNDU2Nzg5",
        )];
        let wrong = [("Sec-WebSocket-Protocol", "nafs.v1, nafs.token.d3Jvbmc")];
        assert_eq!(http(g.addr, "GET", ws, &[], "").await.0, 401);
        assert_eq!(http(g.addr, "GET", ws, &wrong, "").await.0, 401);
        let st = http(g.addr, "GET", ws, &offer, "").await.0;
        assert!(st != 401 && (400..500).contains(&st), "HTTP {st}");
        // The header is read on the socket route only.
        assert_eq!(
            http(g.addr, "GET", "/v1/bench/prompt-sets", &offer, "")
                .await
                .0,
            401
        );
        // Liveness needs no token; the metrics do when asked to.
        assert_eq!(http(g.addr, "GET", "/livez", &[], "").await.0, 200);
        assert_eq!(http(g.addr, "GET", "/metrics", &[], "").await.0, 401);
        for _ in 0..2 {
            let (st, _, body) = http(g.addr, "GET", "/v1/bench/prompt-sets", &auth, "").await;
            assert_eq!(st, 200, "{body}");
        }
        let (st, head, body) = http(g.addr, "GET", "/v1/bench/prompt-sets", &auth, "").await;
        assert_eq!(st, 429, "{body}");
        assert!(body.contains("E_RATE_LIMITED"), "{body}");
        assert!(head.contains("retry-after: 1"), "{head}");
        // One a second: after the wait it was told, the token is served again.
        tokio::time::sleep(Duration::from_millis(1100)).await;
        assert_eq!(http(g.addr, "GET", "/metrics", &auth, "").await.0, 200);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_body_that_stops_arriving_is_given_up_on() {
        let g = gateway(0, &[], |c| c.server.request_body_timeout_s = 1).await;
        let mut c = tokio::net::TcpStream::connect(g.addr).await.unwrap();
        let head = format!(
            "POST /v1/verify HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: 400\r\n\r\n{{\"answer\":",
            g.addr
        );
        c.write_all(head.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        let t0 = Instant::now();
        tokio::time::timeout(Duration::from_secs(20), c.read_to_end(&mut raw))
            .await
            .expect("the gateway gives up on the body instead of waiting for ever")
            .unwrap();
        let text = String::from_utf8_lossy(&raw);
        assert!(text.starts_with("HTTP/1.1 4"), "{text}");
        assert!(
            t0.elapsed() >= Duration::from_millis(900),
            "not before the pause allowed"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_lets_a_request_in_flight_finish() {
        let mut g = gateway(1500, &[], |c| c.server.shutdown_grace_s = 30).await;
        let addr = g.addr;
        let running = tokio::spawn(async move { http(addr, "POST", "/v1/chat", &[], CHAT).await });
        let limits = &g.state.limits;
        until("the request is in flight", || limits.inflight() == 1).await;
        // An idle keep-alive connection must not hold the server open.
        let mut idle = tokio::net::TcpStream::connect(g.addr).await.unwrap();
        idle.write_all(format!("GET /livez HTTP/1.1\r\nHost: {}\r\n\r\n", g.addr).as_bytes())
            .await
            .unwrap();
        let mut first = [0u8; 12];
        idle.read_exact(&mut first).await.unwrap();
        g.stop.take().unwrap().send(()).unwrap();
        until("shutdown has begun", || limits.shutting_down()).await;
        // New work is refused while the old work drains.
        let refused = limits
            .admit()
            .err()
            .expect("no new chat request while stopping");
        assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(refused.headers().contains_key(header::RETRY_AFTER));
        let (st, _, body) = running.await.unwrap();
        assert!(
            st > 0 && !body.is_empty(),
            "the request in flight got its answer: {st} {body}"
        );
        let drained = tokio::time::timeout(Duration::from_secs(20), &mut g.served)
            .await
            .expect("the server stops once the request has finished")
            .unwrap()
            .unwrap();
        assert!(drained);
        assert_eq!(limits.inflight(), 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_does_not_wait_past_its_grace() {
        let mut g = gateway(120_000, &[], |c| c.server.shutdown_grace_s = 1).await;
        let mut c = tokio::net::TcpStream::connect(g.addr).await.unwrap();
        c.write_all(request(g.addr, "POST", "/v1/chat/stream", &[], CHAT).as_bytes())
            .await
            .unwrap();
        let limits = &g.state.limits;
        until("the stream is in flight", || limits.inflight() == 1).await;
        let t0 = Instant::now();
        g.stop.take().unwrap().send(()).unwrap();
        let drained = tokio::time::timeout(Duration::from_secs(20), &mut g.served)
            .await
            .expect("a request that takes two minutes does not keep the server for two minutes")
            .unwrap()
            .unwrap();
        assert!(!drained, "the request was still in flight");
        assert!(t0.elapsed() >= Duration::from_millis(900));
    }
}
