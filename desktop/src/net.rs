//! The connection to the local gateway. GPUI's executors are not tokio, so every HTTP future runs
//! on a small tokio runtime held in the `Net` global; results come back over futures channels,
//! which any executor can await. Dropping the receiver of a stream ends its HTTP request.

use anyhow::{Result, anyhow};
use futures::StreamExt;
use futures::channel::{mpsc, oneshot};
use gpui::{App, Global};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// Where the gateway is and how to sign in to it. Saved in the app's settings file.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Conn {
    pub base: String,
    #[serde(default)]
    pub token: String,
}

impl Default for Conn {
    fn default() -> Self {
        Conn {
            base: std::env::var("NAFS_GATEWAY").unwrap_or_else(|_| "http://127.0.0.1:8080".into()),
            token: std::env::var("NAFS_TOKEN").unwrap_or_default(),
        }
    }
}

pub struct Net {
    rt: tokio::runtime::Runtime,
    client: reqwest::Client,
    conn: Arc<RwLock<Conn>>,
}
impl Global for Net {}

/// One server-sent event: its name and the parsed `data` (the gateway sends `{"type", "data"}`).
#[derive(Clone, Debug)]
pub struct Sse {
    pub event: String,
    pub data: Value,
}

/// A gateway error, worded for people (the gateway's `message`, or what went wrong on the way).
#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub message: String,
}
impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ApiError {}

pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl Net {
    pub fn new(conn: Conn) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("nafs-net")
            .enable_all()
            .build()
            .expect("tokio runtime");
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .expect("http client");
        Net {
            rt,
            client,
            conn: Arc::new(RwLock::new(conn)),
        }
    }
    pub fn conn(&self) -> Conn {
        // A poisoned lock still holds a whole `Conn`: read it rather than take the app down.
        self.conn.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn set_conn(&self, c: Conn) {
        *self.conn.write().unwrap_or_else(|e| e.into_inner()) = c;
    }
    /// Run a future on the network runtime and hand its result back.
    pub fn run<T: Send + 'static, F: Future<Output = T> + Send + 'static>(
        &self,
        f: F,
    ) -> impl Future<Output = Result<T>> + 'static + use<T, F> {
        let (tx, rx) = oneshot::channel();
        self.rt.spawn(async move {
            let _ = tx.send(f.await);
        });
        async move { rx.await.map_err(|_| anyhow!("the request was cancelled")) }
    }
    fn builder(&self, m: Method, path: &str) -> reqwest::RequestBuilder {
        let c = self.conn();
        let url = format!("{}{}", c.base.trim_end_matches('/'), path);
        let b = match m {
            Method::Get => self.client.get(url),
            Method::Post => self.client.post(url),
            Method::Put => self.client.put(url),
            Method::Patch => self.client.patch(url),
            Method::Delete => self.client.delete(url),
        };
        if c.token.is_empty() {
            b
        } else {
            b.bearer_auth(c.token)
        }
    }
}

async fn read_reply(r: reqwest::Response) -> Result<Value> {
    let status = r.status().as_u16();
    let bytes = r.bytes().await.map_err(|e| anyhow!(plain_net_error(&e)))?;
    if (200..300).contains(&status) {
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        return serde_json::from_slice(&bytes)
            .map_err(|e| anyhow!("the reply could not be read: {e}"));
    }
    let message = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| match status {
            401 => "The gateway needs a sign-in token (Settings → Connection).".into(),
            404 => "Not found.".into(),
            429 => "The gateway is busy. Try again in a moment.".into(),
            _ => format!("The gateway answered with an error ({status})."),
        });
    Err(ApiError { status, message }.into())
}

fn plain_net_error(e: &reqwest::Error) -> String {
    if e.is_connect() {
        "Nafs-Aql is not running on this computer, or the address in Settings is wrong.".into()
    } else if e.is_timeout() {
        "Nafs-Aql took too long to answer. It may be busy with another request: try again in a moment.".into()
    } else {
        format!("The connection failed: {e}")
    }
}

/// How long a request may take before the app stops waiting and says so. Reading is quick; a request that makes
/// the models work (a search, a parse, a run) gets longer. Answer streams and uploads have no limit: they are
/// stopped by the person.
pub fn time_limit(m: &Method) -> Duration {
    match m {
        Method::Get => Duration::from_secs(60),
        _ => Duration::from_secs(300),
    }
}

/// Is the gateway there? A short wait, so a gateway that hangs reads as "not running" within seconds.
pub fn ping(cx: &App) -> impl Future<Output = bool> + 'static + use<> {
    let net = cx.global::<Net>();
    let b = net
        .builder(Method::Get, "/healthz")
        .timeout(Duration::from_secs(4));
    let f = net.run(async move { b.send().await.is_ok_and(|r| r.status().is_success()) });
    async move { f.await.unwrap_or(false) }
}

/// A JSON request to the gateway. `body` is sent as JSON when given.
pub fn call(
    cx: &App,
    m: Method,
    path: &str,
    body: Option<Value>,
) -> impl Future<Output = Result<Value>> + 'static + use<> {
    let net = cx.global::<Net>();
    let limit = time_limit(&m);
    let mut b = net.builder(m, path).timeout(limit);
    if let Some(v) = body {
        b = b.json(&v);
    }
    let f = net.run(async move {
        match b.send().await {
            Ok(r) => read_reply(r).await,
            Err(e) => Err(anyhow!(plain_net_error(&e))),
        }
    });
    async move { f.await? }
}

pub fn get(cx: &App, path: &str) -> impl Future<Output = Result<Value>> + 'static + use<> {
    call(cx, Method::Get, path, None)
}
pub fn post(
    cx: &App,
    path: &str,
    body: Value,
) -> impl Future<Output = Result<Value>> + 'static + use<> {
    call(cx, Method::Post, path, Some(body))
}

/// Raw bytes (Learn figures).
pub fn get_bytes(cx: &App, path: &str) -> impl Future<Output = Result<Vec<u8>>> + 'static + use<> {
    let b = cx
        .global::<Net>()
        .builder(Method::Get, path)
        .timeout(time_limit(&Method::Get));
    let f = cx.global::<Net>().run(async move {
        let r = b.send().await.map_err(|e| anyhow!(plain_net_error(&e)))?;
        if !r.status().is_success() {
            return Err(anyhow!("not found"));
        }
        Ok(r.bytes()
            .await
            .map_err(|e| anyhow!(plain_net_error(&e)))?
            .to_vec())
    });
    async move { f.await? }
}

/// Upload files to a knowledge base (multipart, field name `file`).
pub fn upload(
    cx: &App,
    path: &str,
    files: Vec<PathBuf>,
) -> impl Future<Output = Result<Value>> + 'static + use<> {
    let b = cx.global::<Net>().builder(Method::Post, path);
    let f = cx.global::<Net>().run(async move {
        let mut form = reqwest::multipart::Form::new();
        for p in files {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "file".into());
            let bytes = tokio::fs::read(&p).await?;
            form = form.part(
                "file",
                reqwest::multipart::Part::bytes(bytes).file_name(name),
            );
        }
        match b.multipart(form).send().await {
            Ok(r) => read_reply(r).await,
            Err(e) => Err(anyhow!(plain_net_error(&e))),
        }
    });
    async move { f.await? }
}

/// POST a JSON body and read the reply as server-sent events. The stream ends after `done` or
/// `error`, or when the receiver is dropped (which also cancels the request on the gateway side).
pub fn stream(cx: &App, path: &str, body: Value) -> mpsc::UnboundedReceiver<Result<Sse, String>> {
    use eventsource_stream::Eventsource;
    let (tx, rx) = mpsc::unbounded();
    let net = cx.global::<Net>();
    let b = net.builder(Method::Post, path).json(&body);
    net.rt.spawn(async move {
        let r = match b.send().await {
            Ok(r) => r,
            Err(e) => {
                let _ = tx.unbounded_send(Err(plain_net_error(&e)));
                return;
            }
        };
        if !r.status().is_success() {
            let msg = match read_reply(r).await {
                Err(e) => e.to_string(),
                Ok(_) => "The answer could not be started.".into(),
            };
            let _ = tx.unbounded_send(Err(msg));
            return;
        }
        let mut events = r.bytes_stream().eventsource();
        loop {
            tokio::select! {
                _ = tx_closed(&tx) => return,
                ev = events.next() => match ev {
                    None => return,
                    Some(Err(e)) => { let _ = tx.unbounded_send(Err(format!("The answer stream broke: {e}"))); return; }
                    Some(Ok(ev)) => {
                        let parsed = parse_event(&ev.event, &ev.data);
                        let last = matches!(parsed.event.as_str(), "done" | "error");
                        if tx.unbounded_send(Ok(parsed)).is_err() || last { return; }
                    }
                }
            }
        }
    });
    rx
}

async fn tx_closed<T>(tx: &mpsc::UnboundedSender<T>) {
    while !tx.is_closed() {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// The gateway sends `event: <name>` and `data: {"type": ..., "data": {...}}`; older events may be bare.
pub fn parse_event(event: &str, data: &str) -> Sse {
    let v: Value = serde_json::from_str(data).unwrap_or(Value::Null);
    let inner = v.get("data").cloned().unwrap_or_else(|| v.clone());
    let name = if event.is_empty() || event == "message" {
        v.get("type")
            .and_then(Value::as_str)
            .unwrap_or("message")
            .to_string()
    } else {
        event.to_string()
    };
    Sse {
        event: name,
        data: inner,
    }
}

/// Percent-encode a query value.
pub fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                o.push(b as char)
            }
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

/// A room's live connection: frames to send, frames received. Dropping both ends closes it.
pub struct Ws {
    pub tx: mpsc::UnboundedSender<String>,
    pub rx: mpsc::UnboundedReceiver<Result<String, String>>,
}

/// Open `ws://<gateway><path>` with the sign-in token as a header (a header, not the URL).
pub fn ws(cx: &App, path: &str) -> Ws {
    use futures::SinkExt;
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
    let net = cx.global::<Net>();
    let c = net.conn();
    let url = format!(
        "{}{}",
        c.base.trim_end_matches('/').replacen("http", "ws", 1),
        path
    );
    let (tx_out, mut rx_out) = mpsc::unbounded::<String>();
    let (tx_in, rx_in) = mpsc::unbounded::<Result<String, String>>();
    net.rt.spawn(async move {
        let mut req = match url.into_client_request() {
            Ok(r) => r,
            Err(e) => {
                let _ = tx_in.unbounded_send(Err(e.to_string()));
                return;
            }
        };
        if !c.token.is_empty()
            && let Ok(v) = format!("Bearer {}", c.token).parse() {
                req.headers_mut().insert("authorization", v);
            }
        let (mut sock, _) = match tokio_tungstenite::connect_async(req).await {
            Ok(s) => s,
            Err(e) => {
                let _ = tx_in.unbounded_send(Err(format!("The room could not be joined: {e}")));
                return;
            }
        };
        loop {
            tokio::select! {
                out = rx_out.next() => match out {
                    Some(s) => { if sock.send(Message::Text(s.into())).await.is_err() { break } }
                    None => { let _ = sock.close(None).await; break }
                },
                inc = sock.next() => match inc {
                    Some(Ok(Message::Text(t))) => { if tx_in.unbounded_send(Ok(t.to_string())).is_err() { break } }
                    Some(Ok(Message::Close(_))) | None => { let _ = tx_in.unbounded_send(Err("The room closed.".into())); break }
                    Some(Err(e)) => { let _ = tx_in.unbounded_send(Err(e.to_string())); break }
                    _ => {}
                }
            }
        }
    });
    Ws {
        tx: tx_out,
        rx: rx_in,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_unwrap_the_gateway_envelope() {
        let e = parse_event(
            "token",
            r#"{"type":"token","data":{"text":"Hi","mode":"fast"}}"#,
        );
        assert_eq!(e.event, "token");
        assert_eq!(e.data["text"], "Hi");
        let e = parse_event("", r#"{"type":"done","data":{"reply_id":"x"}}"#);
        assert_eq!(
            (e.event.as_str(), e.data["reply_id"].as_str()),
            ("done", Some("x"))
        );
    }

    #[test]
    fn requests_have_a_time_limit() {
        assert!(time_limit(&Method::Get) < time_limit(&Method::Post));
        assert!(time_limit(&Method::Delete) >= Duration::from_secs(60));
    }

    #[test]
    fn query_values_are_encoded() {
        assert_eq!(enc("a b/ç"), "a%20b%2F%C3%A7");
    }
}
