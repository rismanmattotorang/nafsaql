//! The gateway as this server sees it: an HTTP API on a base URL, with an optional bearer token.
//!
//! The token comes from this server's own configuration (`NAFS_TOKEN`). A token an MCP client presents to the
//! Streamable HTTP endpoint is checked there and never forwarded here (no token passthrough).

use crate::protocol::pct;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum GwError {
    /// Nothing answered at the base URL.
    Unreachable(String),
    /// The gateway answered with an error status and (usually) `{code, message}`.
    Api {
        status: u16,
        code: String,
        message: String,
    },
    /// The answer could not be read.
    Protocol(String),
}

impl GwError {
    pub fn is_not_found(&self) -> bool {
        matches!(self, GwError::Api { status: 404, .. })
    }
}

impl std::fmt::Display for GwError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GwError::Unreachable(m) => write!(
                f,
                "The Nafs-Aql gateway did not answer ({m}). Start it, or point NAFS_GATEWAY_URL at it."
            ),
            GwError::Api { status: 401, .. } => write!(
                f,
                "The gateway refused the token (401). Set NAFS_TOKEN to one of the gateway's NAFS_AUTH_TOKENS."
            ),
            GwError::Api {
                status,
                code,
                message,
            } => write!(f, "{code} ({status}): {message}"),
            GwError::Protocol(m) => write!(f, "The gateway's answer could not be read: {m}"),
        }
    }
}

#[derive(Clone)]
pub struct Gateway {
    base: String,
    token: Option<String>,
    http: reqwest::Client,
    timeout: Duration,
    long_timeout: Duration,
}

impl Gateway {
    /// `timeout` bounds ordinary calls; `long_timeout` bounds a chat turn or a code-agent run.
    pub fn new(
        base: &str,
        token: Option<String>,
        timeout: Duration,
        long_timeout: Duration,
    ) -> Result<Self, String> {
        let base = base.trim().trim_end_matches('/').to_string();
        if !(base.starts_with("http://") || base.starts_with("https://")) {
            return Err(format!(
                "the gateway URL must start with http:// or https:// (got \"{base}\")"
            ));
        }
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            // A redirect could carry the bearer token to another host.
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("nafs-mcp/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Gateway {
            base,
            token: token.filter(|t| !t.is_empty()),
            http,
            timeout,
            long_timeout,
        })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// Remove the gateway token from text that leaves this process.
    pub fn redact(&self, text: &str) -> String {
        match &self.token {
            Some(t) => text.replace(t.as_str(), "[REDACTED]"),
            None => text.to_string(),
        }
    }

    fn url(&self, path: &str, query: &[(&str, String)]) -> String {
        let mut u = format!("{}{}", self.base, path);
        for (i, (k, v)) in query.iter().enumerate() {
            u.push(if i == 0 { '?' } else { '&' });
            u.push_str(&pct(k));
            u.push('=');
            u.push_str(&pct(v));
        }
        u
    }

    fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        query: &[(&str, String)],
    ) -> reqwest::RequestBuilder {
        let mut r = self.http.request(method, self.url(path, query));
        if let Some(t) = &self.token {
            r = r.bearer_auth(t);
        }
        r
    }

    fn unreachable(&self, e: reqwest::Error) -> GwError {
        let why = if e.is_timeout() {
            "timed out".to_string()
        } else if e.is_connect() {
            "connection refused".to_string()
        } else {
            self.redact(&e.without_url().to_string())
        };
        GwError::Unreachable(format!("{}: {why}", self.base))
    }

    async fn api_error(&self, resp: reqwest::Response) -> GwError {
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let code = v["code"].as_str().unwrap_or("E_HTTP").to_string();
        let message = match v["message"].as_str().or(v["error"].as_str()) {
            Some(m) => m.to_string(),
            None => text.chars().take(300).collect(),
        };
        GwError::Api {
            status,
            code,
            message: self.redact(&message),
        }
    }

    async fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<Value, GwError> {
        let mut r = self.request(method, path, query).timeout(timeout);
        if let Some(b) = body {
            r = r.json(b);
        }
        let resp = r.send().await.map_err(|e| self.unreachable(e))?;
        if !resp.status().is_success() {
            return Err(self.api_error(resp).await);
        }
        let bytes = resp.bytes().await.map_err(|e| self.unreachable(e))?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|e| GwError::Protocol(e.to_string()))
    }

    pub async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value, GwError> {
        self.send(reqwest::Method::GET, path, query, None, self.timeout)
            .await
    }

    pub async fn post(&self, path: &str, body: &Value) -> Result<Value, GwError> {
        self.send(reqwest::Method::POST, path, &[], Some(body), self.timeout)
            .await
    }

    /// A POST that may run for minutes (a verifier run on a slow machine).
    pub async fn post_long(&self, path: &str, body: &Value) -> Result<Value, GwError> {
        self.send(
            reqwest::Method::POST,
            path,
            &[],
            Some(body),
            self.long_timeout,
        )
        .await
    }

    pub async fn put(
        &self,
        path: &str,
        query: &[(&str, String)],
        body: &Value,
    ) -> Result<Value, GwError> {
        self.send(reqwest::Method::PUT, path, query, Some(body), self.timeout)
            .await
    }

    pub async fn delete(&self, path: &str) -> Result<Value, GwError> {
        self.send(reqwest::Method::DELETE, path, &[], None, self.timeout)
            .await
    }

    pub fn long_timeout(&self) -> Duration {
        self.long_timeout
    }

    /// One chat turn over `/v1/chat/stream`. `on_event` sees every event before the last; the `done` event's reply
    /// is returned. Dropping this future closes the connection, which the gateway takes as a cancellation.
    pub async fn chat_stream(
        &self,
        body: &Value,
        mut on_event: impl FnMut(&str, &Value) + Send,
    ) -> Result<Value, GwError> {
        let resp = self
            .request(reqwest::Method::POST, "/v1/chat/stream", &[])
            .timeout(self.long_timeout)
            .header("accept", "text/event-stream")
            .json(body)
            .send()
            .await
            .map_err(|e| self.unreachable(e))?;
        if !resp.status().is_success() {
            return Err(self.api_error(resp).await);
        }
        let mut events = nafs_types::sse::without_bom(resp.bytes_stream()).eventsource();
        while let Some(ev) = events.next().await {
            let ev = match ev {
                Ok(ev) => ev,
                Err(e) => return Err(GwError::Protocol(self.redact(&e.to_string()))),
            };
            let v: Value = match serde_json::from_str(&ev.data) {
                Ok(v) => v,
                Err(_) => continue,
            };
            // The frame is `{"event": name, "data": payload}`; older builds sent the payload alone.
            let data = v.get("data").unwrap_or(&v);
            match ev.event.as_str() {
                "done" => return Ok(data.clone()),
                "error" => {
                    return Err(GwError::Api {
                        status: 502,
                        code: data["code"].as_str().unwrap_or("E_INTERNAL").to_string(),
                        message: self.redact(data["message"].as_str().unwrap_or("the turn failed")),
                    })
                }
                name => on_event(name, data),
            }
        }
        Err(GwError::Protocol(
            "the stream ended before the reply was complete".into(),
        ))
    }
}
