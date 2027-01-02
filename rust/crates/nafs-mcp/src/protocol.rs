//! JSON-RPC 2.0 framing and the MCP constants this server uses (docs/spec/mcp_server_spec.md §3).
//!
//! Two eras are served. A *modern* request (revision 2026-07-28) carries its protocol version and the client's
//! capabilities in `params._meta`; a *legacy* request (2025-11-25 and earlier) follows an `initialize` handshake.

use serde_json::{json, Map, Value};

/// The stateless revision: no handshake, `server/discover`, `resultType` on every result.
pub const MODERN_VERSION: &str = "2026-07-28";
/// Handshake revisions, newest first. The first one is offered when a client asks for a version not listed.
pub const LEGACY_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

pub const META_PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
pub const META_CLIENT_INFO: &str = "io.modelcontextprotocol/clientInfo";
pub const META_CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
pub const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
/// Resource not found in the handshake revisions; 2026-07-28 uses `INVALID_PARAMS` instead (SEP-2164).
pub const LEGACY_RESOURCE_NOT_FOUND: i64 = -32002;
pub const HEADER_MISMATCH: i64 = -32020;
pub const UNSUPPORTED_PROTOCOL_VERSION: i64 = -32022;

/// Every version this server answers, newest first.
pub fn supported_versions() -> Vec<&'static str> {
    let mut v = vec![MODERN_VERSION];
    v.extend(LEGACY_VERSIONS);
    v
}

/// Which rules a request is answered under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Era {
    Modern,
    Legacy(String),
}

impl Era {
    pub fn is_modern(&self) -> bool {
        matches!(self, Era::Modern)
    }
}

/// A JSON-RPC error with the HTTP status the Streamable HTTP transport answers it with.
#[derive(Debug, Clone)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    /// Boxed to keep the error small: a `Value` is 72 bytes once a dependency turns on serde_json's `preserve_order`.
    pub data: Option<Box<Value>>,
    pub http_status: u16,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        RpcError {
            code,
            message: message.into(),
            data: None,
            http_status: 200,
        }
    }
    pub fn status(mut self, status: u16) -> Self {
        self.http_status = status;
        self
    }
    pub fn data(mut self, data: Value) -> Self {
        self.data = Some(Box::new(data));
        self
    }
    pub fn invalid_params(message: impl Into<String>) -> Self {
        RpcError::new(INVALID_PARAMS, message)
    }
    pub fn invalid_request(message: impl Into<String>) -> Self {
        RpcError::new(INVALID_REQUEST, message).status(400)
    }
    pub fn method_not_found(method: &str) -> Self {
        RpcError::new(METHOD_NOT_FOUND, format!("Method not found: {method}"))
    }
    pub fn internal(message: impl Into<String>) -> Self {
        RpcError::new(INTERNAL_ERROR, message)
    }
    pub fn unsupported_version(requested: &Value) -> Self {
        RpcError::new(UNSUPPORTED_PROTOCOL_VERSION, "Unsupported protocol version")
            .data(json!({"supported": supported_versions(), "requested": requested}))
            .status(400)
    }

    /// The response message. `id` is left out when the request's id could not be read.
    pub fn to_response(&self, id: Option<&Value>) -> Value {
        let mut err = Map::new();
        err.insert("code".into(), json!(self.code));
        err.insert("message".into(), json!(self.message));
        if let Some(d) = &self.data {
            err.insert("data".into(), (**d).clone());
        }
        let mut m = Map::new();
        m.insert("jsonrpc".into(), json!("2.0"));
        if let Some(id) = id {
            m.insert("id".into(), id.clone());
        }
        m.insert("error".into(), Value::Object(err));
        Value::Object(m)
    }
}

pub fn result_response(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

pub fn notification(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}

/// What one incoming message is.
#[derive(Debug)]
pub enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    /// A response (this server sends no requests, so it is dropped).
    Response,
}

/// Classify a parsed message. Batches were removed from MCP in 2025-06-18 and are refused for every revision.
pub fn classify(msg: Value) -> Result<Incoming, (Option<Value>, RpcError)> {
    let Value::Object(mut m) = msg else {
        let what = if msg.is_array() {
            "JSON-RPC batches are not supported; send one message at a time"
        } else {
            "a message is a JSON object"
        };
        return Err((None, RpcError::invalid_request(what)));
    };
    let id = m.remove("id");
    let usable_id = id.clone().filter(valid_id);
    if m.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err((
            usable_id,
            RpcError::invalid_request("\"jsonrpc\" must be \"2.0\""),
        ));
    }
    let method = match m.remove("method") {
        Some(Value::String(s)) => s,
        Some(_) => {
            return Err((
                usable_id,
                RpcError::invalid_request("\"method\" must be a string"),
            ))
        }
        None => {
            return if m.contains_key("result") || m.contains_key("error") {
                Ok(Incoming::Response)
            } else {
                Err((
                    usable_id,
                    RpcError::invalid_request("a message needs a \"method\""),
                ))
            }
        }
    };
    let params = match m.remove("params") {
        None => json!({}),
        Some(p @ Value::Object(_)) => p,
        Some(_) => {
            return Err((
                usable_id,
                RpcError::invalid_params("\"params\" must be an object").status(400),
            ))
        }
    };
    match id {
        None => Ok(Incoming::Notification { method, params }),
        Some(id) if valid_id(&id) => Ok(Incoming::Request { id, method, params }),
        Some(_) => Err((
            None,
            RpcError::invalid_request("\"id\" must be a string or an integer"),
        )),
    }
}

fn valid_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}

/// A stable key for a request id, so `1` and `"1"` stay different requests.
pub fn id_key(id: &Value) -> String {
    id.to_string()
}

/// An opaque pagination cursor: the offset of the next page.
pub fn encode_cursor(offset: usize) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(format!("o:{offset}"))
}

pub fn decode_cursor(cursor: &str) -> Option<usize> {
    use base64::Engine;
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(cursor)
        .ok()?;
    std::str::from_utf8(&raw)
        .ok()?
        .strip_prefix("o:")?
        .parse()
        .ok()
}

/// One page of `items` starting at the cursor in `params`, and the cursor of the next page when there is one.
pub fn paginate(
    items: &[Value],
    params: &Value,
    page_size: usize,
) -> Result<(Vec<Value>, Option<String>), RpcError> {
    let start = match params.get("cursor") {
        None | Some(Value::Null) => 0,
        Some(Value::String(c)) => decode_cursor(c)
            .filter(|o| *o <= items.len())
            .ok_or_else(|| RpcError::invalid_params("Invalid cursor"))?,
        Some(_) => return Err(RpcError::invalid_params("Invalid cursor")),
    };
    let end = (start + page_size.max(1)).min(items.len());
    let next = (end < items.len()).then(|| encode_cursor(end));
    Ok((items[start..end].to_vec(), next))
}

/// Percent-encode one path segment or query value (RFC 3986 unreserved characters are kept).
pub fn pct(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursors_round_trip_and_reject_noise() {
        assert_eq!(decode_cursor(&encode_cursor(150)), Some(150));
        assert_eq!(decode_cursor("not a cursor"), None);
        assert_eq!(decode_cursor(""), None);
    }

    #[test]
    fn pages_cover_every_item_once() {
        let items: Vec<Value> = (0..7).map(|i| json!(i)).collect();
        let (a, c1) = paginate(&items, &json!({}), 3).unwrap();
        let (b, c2) = paginate(&items, &json!({"cursor": c1.unwrap()}), 3).unwrap();
        let (c, c3) = paginate(&items, &json!({"cursor": c2.unwrap()}), 3).unwrap();
        assert_eq!([a, b, c].concat(), items);
        assert!(c3.is_none());
        assert!(paginate(&items, &json!({"cursor": encode_cursor(99)}), 3).is_err());
        assert!(paginate(&items, &json!({"cursor": 4}), 3).is_err());
    }

    #[test]
    fn classify_tells_requests_from_notifications() {
        assert!(matches!(
            classify(json!({"jsonrpc": "2.0", "id": 1, "method": "ping"})),
            Ok(Incoming::Request { .. })
        ));
        assert!(matches!(
            classify(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})),
            Ok(Incoming::Notification { .. })
        ));
        assert!(matches!(
            classify(json!({"jsonrpc": "2.0", "id": 1, "result": {}})),
            Ok(Incoming::Response)
        ));
        assert!(classify(json!([{"jsonrpc": "2.0", "id": 1, "method": "ping"}])).is_err());
        assert!(classify(json!({"jsonrpc": "2.0", "id": null, "method": "ping"})).is_err());
        assert!(classify(json!({"jsonrpc": "2.0", "id": 1.5, "method": "ping"})).is_err());
        assert!(classify(json!({"id": 1, "method": "ping"})).is_err());
        assert!(
            classify(json!({"jsonrpc": "2.0", "id": 1, "method": "ping", "params": [1]})).is_err()
        );
    }

    #[test]
    fn percent_encoding_keeps_a_segment_in_its_place() {
        assert_eq!(pct("a/b?c=d e"), "a%2Fb%3Fc%3Dd%20e");
        assert_eq!(pct("nafs://kb/x"), "nafs%3A%2F%2Fkb%2Fx");
    }
}
