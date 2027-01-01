//! The gateway's HTTP API, as much of it as the terminal uses.
//!
//! Replies are read leniently from JSON values: a field the gateway adds, renames or leaves out never stops the
//! terminal from starting. Authentication is a bearer token (`Authorization: Bearer <token>`), needed only when
//! the gateway was started with `NAFS_AUTH_TOKENS`.

use crate::sse::Reply;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// No answer at all: the gateway is not running, or the address is wrong.
    Unreachable(String),
    /// HTTP 401: a token is needed, or the one given is not accepted.
    Unauthorized,
    /// Any other refusal, with the gateway's own code and words when it sent them.
    Http {
        status: u16,
        code: String,
        message: String,
    },
    /// An answer that is not what the API describes.
    Protocol(String),
}

impl ApiError {
    /// A sentence for the person at the keyboard.
    pub fn user_message(&self) -> String {
        match self {
            ApiError::Unreachable(_) => "Cannot reach the gateway. It may be starting or stopped.".into(),
            ApiError::Unauthorized => {
                "The gateway needs an access token. Set NAFS_TOKEN or pass --token, then start again.".into()
            }
            ApiError::Http { status, message, .. } => match *status {
                403 => "You are not allowed to do that here.".into(),
                404 if message.is_empty() => "That could not be found. It may have been deleted.".into(),
                413 => "That is too large for the gateway to accept.".into(),
                429 => "Too many requests at once. Wait a moment, then try again.".into(),
                _ if !message.is_empty() => crate::text::one_line(message),
                502..=504 => "The gateway is busy or still starting. Try again in a moment.".into(),
                s => format!("The gateway answered with an error (HTTP {s})."),
            },
            ApiError::Protocol(m) => format!("The gateway sent an answer this version cannot read ({m})."),
        }
    }

    pub fn is_unreachable(&self) -> bool {
        matches!(self, ApiError::Unreachable(_))
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.user_message())
    }
}
impl std::error::Error for ApiError {}

fn s(v: &Value, key: &str) -> String {
    match &v[key] {
        Value::String(x) => x.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}
fn opt_s(v: &Value, key: &str) -> Option<String> {
    v[key].as_str().filter(|x| !x.is_empty()).map(String::from)
}
fn b(v: &Value, key: &str) -> bool {
    v[key].as_bool().unwrap_or(false)
}
fn n(v: &Value, key: &str) -> u64 {
    v[key].as_u64().unwrap_or(0)
}
fn list<T>(v: &Value, f: impl Fn(&Value) -> T) -> Vec<T> {
    v.as_array()
        .map(|a| a.iter().map(f).collect())
        .unwrap_or_default()
}

/// One model server as the gateway sees it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleHealth {
    pub ok: bool,
    pub model: String,
    pub url: String,
    pub latency_ms: Option<u64>,
    pub error: Option<String>,
    pub in_flight: u64,
    pub max_in_flight: u64,
}

impl RoleHealth {
    fn from_value(v: &Value) -> RoleHealth {
        let model = opt_s(v, "hf_id")
            .or_else(|| opt_s(v, "model"))
            .unwrap_or_default();
        RoleHealth {
            ok: b(v, "ok"),
            model,
            url: s(v, "url"),
            latency_ms: v["latency_ms"].as_u64(),
            error: opt_s(v, "error"),
            in_flight: n(v, "in_flight"),
            max_in_flight: n(v, "max_in_flight"),
        }
    }
}

/// An inference engine (a pair of model servers, one per system).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Engine {
    pub name: String,
    pub label: String,
    pub kind: String,
    pub active: bool,
    pub serves_system1: bool,
    pub serves_system2: bool,
    pub system1: RoleHealth,
    pub system2: RoleHealth,
}

/// `GET /v1/system`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemInfo {
    pub version: String,
    pub active_backend: String,
    pub engine_system1: String,
    pub engine_system2: String,
    pub auth_enabled: bool,
    pub uptime_s: u64,
    pub inflight: u64,
    pub cpus: u64,
    pub os: String,
    pub arch: String,
    pub knowledge_enabled: bool,
    pub warnings: Vec<String>,
    pub engines: Vec<Engine>,
}

impl SystemInfo {
    pub fn from_value(v: &Value) -> SystemInfo {
        SystemInfo {
            version: s(v, "version"),
            active_backend: s(v, "active_backend"),
            engine_system1: s(&v["active_engines"], "system1"),
            engine_system2: s(&v["active_engines"], "system2"),
            auth_enabled: b(v, "auth_enabled"),
            uptime_s: n(v, "uptime_s"),
            inflight: n(v, "inflight"),
            cpus: n(&v["host"], "cpus"),
            os: s(&v["host"], "os"),
            arch: s(&v["host"], "arch"),
            knowledge_enabled: b(&v["knowledge"], "enabled"),
            warnings: list(&v["config_warnings"], |w| {
                w.as_str()
                    .map(String::from)
                    .unwrap_or_else(|| w.to_string())
            }),
            engines: list(&v["backends"], |e| Engine {
                name: s(e, "name"),
                label: s(e, "label"),
                kind: s(e, "kind"),
                active: b(e, "active"),
                serves_system1: b(e, "serves_system1"),
                serves_system2: b(e, "serves_system2"),
                system1: RoleHealth::from_value(&e["system1"]),
                system2: RoleHealth::from_value(&e["system2"]),
            }),
        }
    }

    fn role(&self, system2: bool) -> Option<&RoleHealth> {
        let want = if system2 {
            &self.engine_system2
        } else {
            &self.engine_system1
        };
        self.engines
            .iter()
            .find(|e| {
                if system2 {
                    e.serves_system2
                } else {
                    e.serves_system1
                }
            })
            .or_else(|| self.engines.iter().find(|e| &e.name == want))
            .or_else(|| self.engines.iter().find(|e| e.active))
            .map(|e| if system2 { &e.system2 } else { &e.system1 })
    }
    /// The model server that answers as System 1 now.
    pub fn system1(&self) -> Option<&RoleHealth> {
        self.role(false)
    }
    /// The model server that answers as System 2 now.
    pub fn system2(&self) -> Option<&RoleHealth> {
        self.role(true)
    }
    /// The engine in use, as one name or `quick/thorough` when the two systems use different engines.
    pub fn engine_label(&self) -> String {
        if self.engine_system1.is_empty() || self.engine_system1 == self.engine_system2 {
            if self.active_backend.is_empty() {
                "unknown".into()
            } else {
                self.active_backend.clone()
            }
        } else {
            format!("{}/{}", self.engine_system1, self.engine_system2)
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    pub updated_at: String,
    pub messages: u64,
    pub pinned: bool,
    pub snippet: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoredMessage {
    pub role: String,
    pub content: String,
    pub reply: Option<Reply>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub messages: Vec<StoredMessage>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnowledgeBase {
    pub id: String,
    pub name: String,
    pub description: String,
    pub documents: u64,
    pub passages: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hit {
    pub title: String,
    pub heading: String,
    pub page: Option<u64>,
    pub text: String,
    pub score: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryItem {
    pub id: String,
    pub kind: String,
    pub created_at: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryList {
    pub enabled: bool,
    pub count: u64,
    pub max: u64,
    pub items: Vec<MemoryItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FsItem {
    pub uri: String,
    pub name: String,
    pub dir: bool,
    /// One-line summary, when the gateway has one.
    pub about: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FsListing {
    pub uri: String,
    pub parent: Option<String>,
    pub items: Vec<FsItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FsFile {
    pub uri: String,
    pub kind: String,
    pub content: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelFile {
    pub file: String,
    pub bytes: u64,
    pub system1: bool,
    pub system2: bool,
}

/// What to send to `POST /v1/chat/stream`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatRequest {
    pub conversation_id: Option<String>,
    pub text: String,
    /// `None` lets the gateway route; `Some(false)` asks System 1 only, `Some(true)` System 2 only.
    pub force_slow: Option<bool>,
    /// Knowledge base id to answer from.
    pub kb: Option<String>,
    /// Go back to this many stored messages first (asking again replaces what followed).
    pub rewind_to: Option<usize>,
    /// Do not keep the conversation (`nafs ask --no-save`).
    pub ephemeral: bool,
}

impl ChatRequest {
    pub fn body(&self) -> Value {
        let mut v = json!({
            "messages": [{"role": "user", "content": self.text}],
            "show_reasoning": true,
        });
        if let Some(c) = &self.conversation_id {
            v["conversation_id"] = json!(c);
        }
        if let Some(slow) = self.force_slow {
            v["force_mode"] = json!(if slow { "slow" } else { "fast" });
        }
        if let Some(kb) = &self.kb {
            v["knowledge"] = json!({"kb": kb, "mode": "auto"});
        }
        if let (Some(_), Some(n)) = (&self.conversation_id, self.rewind_to) {
            v["rewind_to"] = json!(n);
        }
        if self.ephemeral {
            v["ephemeral"] = json!(true);
        }
        v
    }
}

/// Percent-encoding for a query value or a path segment.
pub fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for byte in s.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The address as typed, without a trailing slash and with `http://` when no scheme was given.
pub fn normalize_url(url: &str) -> String {
    let u = url.trim().trim_end_matches('/');
    if u.contains("://") {
        u.to_string()
    } else {
        format!("http://{u}")
    }
}

#[derive(Debug, Clone)]
pub struct Client {
    base: String,
    token: Option<String>,
    http: reqwest::Client,
}

impl Client {
    pub fn new(url: &str, token: Option<String>) -> Client {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .user_agent(concat!("nafs-tui/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Client {
            base: normalize_url(url),
            token: token
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty()),
            http,
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let r = self.http.request(method, format!("{}{}", self.base, path));
        match &self.token {
            Some(t) => r.bearer_auth(t),
            None => r,
        }
    }

    async fn check(
        r: Result<reqwest::Response, reqwest::Error>,
    ) -> Result<reqwest::Response, ApiError> {
        let r = r.map_err(|e| ApiError::Unreachable(e.to_string()))?;
        let status = r.status();
        if status.is_success() {
            return Ok(r);
        }
        if status.as_u16() == 401 {
            return Err(ApiError::Unauthorized);
        }
        let text = r.text().await.unwrap_or_default();
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        Err(ApiError::Http {
            status: status.as_u16(),
            code: s(&v, "code"),
            message: s(&v, "message"),
        })
    }

    async fn json(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, ApiError> {
        let mut r = self.request(method, path).timeout(Duration::from_secs(30));
        if let Some(body) = body {
            r = r.json(&body);
        }
        let r = Self::check(r.send().await).await?;
        let text = r
            .text()
            .await
            .map_err(|e| ApiError::Unreachable(e.to_string()))?;
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text).map_err(|e| ApiError::Protocol(e.to_string()))
    }

    async fn get(&self, path: &str) -> Result<Value, ApiError> {
        self.json(reqwest::Method::GET, path, None).await
    }

    pub async fn system(&self) -> Result<SystemInfo, ApiError> {
        Ok(SystemInfo::from_value(&self.get("/v1/system").await?))
    }

    pub async fn chats(&self, query: Option<&str>) -> Result<Vec<ChatSummary>, ApiError> {
        let path = match query.map(str::trim).filter(|q| !q.is_empty()) {
            Some(q) => format!("/v1/conversations?limit=200&q={}", enc(q)),
            None => "/v1/conversations?limit=200".to_string(),
        };
        let v = self.get(&path).await?;
        Ok(list(&v, |c| ChatSummary {
            id: s(c, "conversation_id"),
            title: s(c, "title"),
            updated_at: s(c, "updated_at"),
            messages: n(c, "messages"),
            pinned: b(c, "pinned"),
            snippet: opt_s(c, "snippet"),
        }))
    }

    pub async fn chat(&self, id: &str) -> Result<Chat, ApiError> {
        let v = self.get(&format!("/v1/conversations/{}", enc(id))).await?;
        Ok(Chat {
            id: opt_s(&v, "conversation_id").unwrap_or_else(|| id.to_string()),
            title: s(&v, "title"),
            messages: list(&v["messages"], |m| StoredMessage {
                role: s(m, "role"),
                content: s(m, "content"),
                reply: m["reply"]
                    .is_object()
                    .then(|| Reply::from_value(&m["reply"])),
            }),
        })
    }

    pub async fn rename_chat(&self, id: &str, title: &str) -> Result<(), ApiError> {
        self.json(
            reqwest::Method::PATCH,
            &format!("/v1/conversations/{}", enc(id)),
            Some(json!({"title": title})),
        )
        .await
        .map(|_| ())
    }

    pub async fn pin_chat(&self, id: &str, pinned: bool) -> Result<(), ApiError> {
        self.json(
            reqwest::Method::PATCH,
            &format!("/v1/conversations/{}", enc(id)),
            Some(json!({"pinned": pinned})),
        )
        .await
        .map(|_| ())
    }

    pub async fn delete_chat(&self, id: &str) -> Result<(), ApiError> {
        self.json(
            reqwest::Method::DELETE,
            &format!("/v1/conversations/{}", enc(id)),
            None,
        )
        .await
        .map(|_| ())
    }

    pub async fn knowledge_bases(&self) -> Result<Vec<KnowledgeBase>, ApiError> {
        let v = self.get("/v1/kb").await?;
        Ok(list(&v["bases"], |k| KnowledgeBase {
            id: s(k, "id"),
            name: s(k, "name"),
            description: s(k, "description"),
            documents: n(k, "documents"),
            passages: n(k, "chunks"),
        }))
    }

    pub async fn search_knowledge(&self, kb: &str, query: &str) -> Result<Vec<Hit>, ApiError> {
        let v = self
            .json(
                reqwest::Method::POST,
                &format!("/v1/kb/{}/search", enc(kb)),
                Some(json!({"query": query, "k": 10})),
            )
            .await?;
        Ok(list(&v["results"], |h| Hit {
            title: s(h, "doc_title"),
            heading: s(h, "heading"),
            page: h["page"].as_u64(),
            text: s(h, "text"),
            score: h["score"].as_f64().unwrap_or(0.0),
        }))
    }

    pub async fn memory(&self) -> Result<MemoryList, ApiError> {
        let v = self.get("/v1/memory?limit=100").await?;
        Ok(MemoryList {
            enabled: b(&v, "enabled"),
            count: n(&v, "count"),
            max: n(&v, "max"),
            items: list(&v["items"], |m| MemoryItem {
                id: s(m, "id"),
                kind: s(m, "kind"),
                created_at: s(m, "created_at"),
                text: s(m, "text"),
            }),
        })
    }

    pub async fn add_memory(&self, text: &str) -> Result<(), ApiError> {
        self.json(
            reqwest::Method::POST,
            "/v1/memory",
            Some(json!({"text": text})),
        )
        .await
        .map(|_| ())
    }

    pub async fn forget_memory(&self, id: &str) -> Result<(), ApiError> {
        self.json(
            reqwest::Method::DELETE,
            &format!("/v1/memory/{}", enc(id)),
            None,
        )
        .await
        .map(|_| ())
    }

    pub async fn fs_list(&self, uri: &str) -> Result<FsListing, ApiError> {
        let v = self.get(&format!("/v1/fs/ls?uri={}", enc(uri))).await?;
        Ok(FsListing {
            uri: opt_s(&v, "uri").unwrap_or_else(|| uri.to_string()),
            parent: opt_s(&v, "parent"),
            items: list(&v["items"], |i| FsItem {
                uri: s(i, "uri"),
                name: s(i, "name"),
                dir: b(i, "dir"),
                about: opt_s(i, "title").or_else(|| opt_s(i, "l0")),
            }),
        })
    }

    pub async fn fs_read(&self, uri: &str) -> Result<FsFile, ApiError> {
        let v = self.get(&format!("/v1/fs/read?uri={}", enc(uri))).await?;
        Ok(FsFile {
            uri: opt_s(&v, "uri").unwrap_or_else(|| uri.to_string()),
            kind: s(&v, "kind"),
            content: s(&v, "content"),
        })
    }

    pub async fn model_files(&self) -> Result<Vec<ModelFile>, ApiError> {
        let v = self.get("/v1/models/installed").await?;
        Ok(list(&v["files"], |f| ModelFile {
            file: s(f, "file"),
            bytes: n(f, "bytes"),
            system1: b(f, "system1"),
            system2: b(f, "system2"),
        }))
    }

    pub async fn set_engine(&self, name: &str) -> Result<(), ApiError> {
        self.json(
            reqwest::Method::POST,
            "/v1/system/backend",
            Some(json!({"name": name})),
        )
        .await
        .map(|_| ())
    }

    /// Starts an answer. The body of the response is the event stream; dropping it stops the answer.
    pub async fn chat_stream(&self, req: &ChatRequest) -> Result<reqwest::Response, ApiError> {
        let r = self
            .request(reqwest::Method::POST, "/v1/chat/stream")
            .header("accept", "text/event-stream")
            .json(&req.body())
            .send()
            .await;
        Self::check(r).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_normalized_and_values_encoded() {
        assert_eq!(normalize_url("127.0.0.1:8080/"), "http://127.0.0.1:8080");
        assert_eq!(normalize_url(" http://host:1/ "), "http://host:1");
        assert_eq!(enc("nafs://kb/a b"), "nafs%3A%2F%2Fkb%2Fa%20b");
        assert_eq!(enc("日"), "%E6%97%A5");
    }

    #[test]
    fn chat_body_carries_only_what_was_chosen() {
        let plain = ChatRequest {
            text: "hi".into(),
            ..Default::default()
        }
        .body();
        assert_eq!(plain["messages"][0]["content"], "hi");
        assert!(plain.get("force_mode").is_none());
        assert!(plain.get("knowledge").is_none());
        assert!(plain.get("conversation_id").is_none());
        let full = ChatRequest {
            conversation_id: Some("c1".into()),
            text: "hi".into(),
            force_slow: Some(true),
            kb: Some("papers".into()),
            rewind_to: Some(2),
            ephemeral: false,
        }
        .body();
        assert_eq!(full["force_mode"], "slow");
        assert_eq!(full["knowledge"]["kb"], "papers");
        assert_eq!(full["rewind_to"], 2);
        // Going back means nothing without a stored conversation.
        let fresh = ChatRequest {
            text: "hi".into(),
            rewind_to: Some(2),
            ..Default::default()
        }
        .body();
        assert!(fresh.get("rewind_to").is_none());
    }

    #[test]
    fn system_info_reads_the_gateway_shape() {
        let v = json!({
            "version": "0.3.0", "active_backend": "peregrine/smiley", "active_engines": {"system1": "peregrine", "system2": "smiley"},
            "auth_enabled": false, "uptime_s": 90, "inflight": 1, "host": {"os": "macos", "arch": "x86_64", "cpus": 4},
            "config_warnings": ["one"], "knowledge": {"enabled": true},
            "backends": [
                {"name": "smiley", "label": "Smiley Core", "kind": "smiley", "active": false, "serves_system1": false, "serves_system2": true,
                 "system1": {"ok": true, "model": "s1", "hf_id": "org/s1"}, "system2": {"ok": false, "hf_id": "org/s2", "error": "connection refused"}},
                {"name": "peregrine", "label": "Peregrine", "kind": "peregrine", "active": false, "serves_system1": true, "serves_system2": false,
                 "system1": {"ok": true, "hf_id": "org/p1", "latency_ms": 3, "in_flight": 1, "max_in_flight": 4}, "system2": {"ok": true}}
            ]
        });
        let sys = SystemInfo::from_value(&v);
        assert_eq!(sys.engine_label(), "peregrine/smiley");
        assert_eq!(sys.system1().map(|r| r.model.as_str()), Some("org/p1"));
        assert_eq!(sys.system2().map(|r| r.ok), Some(false));
        assert_eq!(sys.cpus, 4);
        assert_eq!(sys.warnings, vec!["one".to_string()]);
        // An empty answer still gives a value.
        assert_eq!(SystemInfo::from_value(&json!({})).engine_label(), "unknown");
    }

    #[test]
    fn errors_read_as_sentences() {
        assert!(ApiError::Unreachable("x".into())
            .user_message()
            .starts_with("Cannot reach"));
        assert!(ApiError::Unauthorized.user_message().contains("NAFS_TOKEN"));
        let e = ApiError::Http {
            status: 503,
            code: "E_BACKEND_UNAVAILABLE".into(),
            message: "System 2 at :8102\nis not reachable".into(),
        };
        assert_eq!(e.user_message(), "System 2 at :8102 is not reachable");
        let e = ApiError::Http {
            status: 503,
            code: String::new(),
            message: String::new(),
        };
        assert!(e.user_message().contains("busy"));
    }
}
