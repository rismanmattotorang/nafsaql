//! The Streamable HTTP endpoint, over real sockets on 127.0.0.1:0: origin and host checks, access tokens, the
//! 2026-07-28 header rules, status codes, the progress stream, and cancellation by disconnect.

mod common;

use common::*;
use nafs_mcp::gateway::Gateway;
use nafs_mcp::http::{router, HttpOptions};
use nafs_mcp::protocol::*;
use nafs_mcp::server::McpServer;
use nafs_mcp::Config;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

const CLIENT_TOKEN: &str = "client-access-token-0001";

struct Http {
    url: String,
    mock: Arc<Mock>,
    client: reqwest::Client,
}

async fn serve(opts: HttpOptions, gateway_token: Option<&str>) -> Http {
    let mock = Arc::new(Mock {
        token: gateway_token.map(String::from),
        ..Mock::default()
    });
    let gw_url = start(mock.clone()).await;
    let gw = Gateway::new(
        &gw_url,
        gateway_token.map(String::from),
        Duration::from_secs(10),
        Duration::from_secs(20),
    )
    .unwrap();
    let server = Arc::new(McpServer::new(Config::default(), gw));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(server, opts)).await.unwrap();
    });
    Http {
        url: format!("http://{addr}/mcp"),
        mock,
        client: reqwest::Client::new(),
    }
}

impl Http {
    fn post(&self, body: &Value) -> reqwest::RequestBuilder {
        self.client
            .post(&self.url)
            .header("accept", "application/json, text/event-stream")
            .json(body)
    }
    /// A 2026-07-28 request with the headers the revision requires.
    fn modern(&self, id: u64, method: &str, mut params: Value) -> reqwest::RequestBuilder {
        params["_meta"][META_PROTOCOL_VERSION] = json!(MODERN_VERSION);
        params["_meta"][META_CLIENT_CAPABILITIES] = json!({});
        let mut r = self
            .post(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .header("MCP-Protocol-Version", MODERN_VERSION)
            .header("Mcp-Method", method);
        if let Some(name) = params["name"].as_str().or(params["uri"].as_str()) {
            r = r.header("Mcp-Name", name);
        }
        r
    }
}

async fn json_of(r: reqwest::Response) -> (u16, Value) {
    let status = r.status().as_u16();
    let text = r.text().await.unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn req(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

#[tokio::test]
async fn a_legacy_client_initializes_and_lists_tools_without_a_session() {
    let h = serve(HttpOptions::default(), None).await;
    let r = h
        .post(&req(
            1,
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}}),
        ))
        .send()
        .await
        .unwrap();
    assert!(r.headers().get("mcp-session-id").is_none());
    assert_eq!(r.headers()["content-type"], "application/json");
    let (status, body) = json_of(r).await;
    assert_eq!(status, 200);
    assert_eq!(body["result"]["protocolVersion"], "2025-06-18");
    let (status, _) = json_of(
        h.post(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, 202);
    let (status, body) = json_of(
        h.post(&req(2, "tools/list", json!({})))
            .header("MCP-Protocol-Version", "2025-06-18")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["result"]["tools"].as_array().unwrap().len(), 18);
    assert!(body["result"].get("resultType").is_none());
    // A client older than 2025-06-18 sends no version header.
    let (status, body) = json_of(h.post(&req(3, "ping", json!({}))).send().await.unwrap()).await;
    assert_eq!((status, body["result"].clone()), (200, json!({})));
    // A version header this server does not know.
    let (status, body) = json_of(
        h.post(&req(4, "tools/list", json!({})))
            .header("MCP-Protocol-Version", "2031-01-01")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(body["error"]["code"], UNSUPPORTED_PROTOCOL_VERSION);
    // An error of the handshake era travels in a 200.
    let (status, body) = json_of(h.post(&req(5, "no/such", json!({}))).send().await.unwrap()).await;
    assert_eq!(
        (status, body["error"]["code"].clone()),
        (200, json!(METHOD_NOT_FOUND))
    );
}

#[tokio::test]
async fn only_post_is_served() {
    let h = serve(HttpOptions::default(), None).await;
    for m in [
        reqwest::Method::GET,
        reqwest::Method::DELETE,
        reqwest::Method::PUT,
    ] {
        let r = h.client.request(m.clone(), &h.url).send().await.unwrap();
        assert_eq!(r.status(), 405, "{m}");
        assert!(r.headers()["allow"].to_str().unwrap().contains("POST"));
    }
    let r = h
        .client
        .get(h.url.replace("/mcp", "/healthz"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(
        h.client
            .get(h.url.replace("/mcp", "/other"))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
}

#[tokio::test]
async fn foreign_origins_and_host_names_are_refused() {
    let h = serve(
        HttpOptions {
            allowed_origins: vec!["https://app.example".into()],
            ..HttpOptions::default()
        },
        None,
    )
    .await;
    let ping = req(1, "ping", json!({}));
    for (origin, want) in [
        ("http://localhost:3000", 200),
        ("http://127.0.0.1:5173", 200),
        ("http://[::1]:8000", 200),
        ("https://app.example", 200),
        ("https://evil.example", 403),
        ("http://localhost.evil.example", 403),
        ("http://127.0.0.1.evil.example", 403),
        ("http://evil.example@127.0.0.1", 403),
        ("null", 403),
        ("file://", 403),
    ] {
        let r = h.post(&ping).header("origin", origin).send().await.unwrap();
        assert_eq!(r.status().as_u16(), want, "{origin}");
        if want == 403 {
            let body: Value = r.json().await.unwrap();
            assert_eq!(body["error"]["code"], INVALID_REQUEST);
            assert!(body.get("id").is_none());
        }
    }
    // DNS rebinding: the browser sends the attacker's host name to a loopback address.
    let r = h
        .post(&ping)
        .header("host", "evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    let r = h
        .post(&ping)
        .header("host", "localhost:9999")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
}

#[tokio::test]
async fn access_tokens_are_checked_and_never_forwarded() {
    let gateway_token = "gateway-secret-0123456789";
    let h = serve(
        HttpOptions {
            tokens: vec![CLIENT_TOKEN.into(), "second-access-token-02".into()],
            ..HttpOptions::default()
        },
        Some(gateway_token),
    )
    .await;
    let call = req(1, "tools/call", json!({"name": "kb_list", "arguments": {}}));
    let r = h.post(&call).send().await.unwrap();
    assert_eq!(r.status(), 401);
    assert!(r.headers()["www-authenticate"]
        .to_str()
        .unwrap()
        .starts_with("Bearer"));
    for bad in [
        "Bearer wrong-token-000000000000",
        "Bearer ",
        "Basic abc",
        &format!("Bearer {gateway_token}"),
    ] {
        let r = h
            .post(&call)
            .header("authorization", bad)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 401, "{bad}");
    }
    assert!(
        h.mock.seen_auth.lock().unwrap().is_empty(),
        "a refused request reached the gateway"
    );
    for good in [CLIENT_TOKEN, "second-access-token-02"] {
        let (status, body) = json_of(h.post(&call).bearer_auth(good).send().await.unwrap()).await;
        assert_eq!(status, 200);
        assert_eq!(body["result"]["isError"], false);
    }
    // The gateway saw its own token each time, not the client's.
    let seen = h.mock.seen_auth.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    for a in seen {
        assert_eq!(
            a.as_deref(),
            Some(format!("Bearer {gateway_token}").as_str())
        );
    }
    // With tokens set, the Host check is not needed (a rebinding page cannot know the token).
    let r = h
        .post(&call)
        .bearer_auth(CLIENT_TOKEN)
        .header("host", "mcp.internal")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    // The origin check still applies.
    let r = h
        .post(&call)
        .bearer_auth(CLIENT_TOKEN)
        .header("origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
}

#[tokio::test]
async fn modern_requests_need_matching_headers() {
    let h = serve(HttpOptions::default(), None).await;
    let (status, body) = json_of(
        h.modern(1, "server/discover", json!({}))
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["result"]["resultType"], "complete");
    let (status, body) = json_of(
        h.modern(
            2,
            "tools/call",
            json!({"name": "kb_search", "arguments": {"kb": "papers", "query": "gate"}}),
        )
        .send()
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        body["result"]["structuredContent"]["hits"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let (status, body) = json_of(
        h.modern(
            3,
            "resources/read",
            json!({"uri": "nafs://memory/profile/name"}),
        )
        .send()
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        body["result"]["contents"][0]["text"],
        "The user is called Ada."
    );

    let meta = json!({META_PROTOCOL_VERSION: MODERN_VERSION, META_CLIENT_CAPABILITIES: {}});
    let list = req(4, "tools/list", json!({"_meta": meta}));
    let call = req(
        5,
        "tools/call",
        json!({"name": "kb_list", "arguments": {}, "_meta": meta}),
    );
    let cases: Vec<(&str, reqwest::RequestBuilder)> = vec![
        (
            "no version header",
            h.post(&list).header("Mcp-Method", "tools/list"),
        ),
        (
            "another version",
            h.post(&list)
                .header("MCP-Protocol-Version", "2025-11-25")
                .header("Mcp-Method", "tools/list"),
        ),
        (
            "no method header",
            h.post(&list).header("MCP-Protocol-Version", MODERN_VERSION),
        ),
        (
            "another method",
            h.post(&list)
                .header("MCP-Protocol-Version", MODERN_VERSION)
                .header("Mcp-Method", "tools/call"),
        ),
        (
            "no name header",
            h.post(&call)
                .header("MCP-Protocol-Version", MODERN_VERSION)
                .header("Mcp-Method", "tools/call"),
        ),
        (
            "another name",
            h.post(&call)
                .header("MCP-Protocol-Version", MODERN_VERSION)
                .header("Mcp-Method", "tools/call")
                .header("Mcp-Name", "fs_write"),
        ),
        (
            "broken base64",
            h.post(&call)
                .header("MCP-Protocol-Version", MODERN_VERSION)
                .header("Mcp-Method", "tools/call")
                .header("Mcp-Name", "=?base64?!!!?="),
        ),
    ];
    for (what, r) in cases {
        let (status, body) = json_of(r.send().await.unwrap()).await;
        assert_eq!(status, 400, "{what}");
        assert_eq!(body["error"]["code"], HEADER_MISMATCH, "{what}");
        assert!(body["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("Header mismatch"));
    }
    // The name may travel Base64-encoded.
    let (status, body) = json_of(
        h.post(&call)
            .header("MCP-Protocol-Version", MODERN_VERSION)
            .header("Mcp-Method", "tools/call")
            .header("Mcp-Name", "=?base64?a2JfbGlzdA==?=")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        (status, body["result"]["isError"].clone()),
        (200, json!(false))
    );
    // Header names are case-insensitive.
    let (status, _) = json_of(
        h.post(&list)
            .header("mcp-protocol-version", MODERN_VERSION)
            .header("MCP-METHOD", "tools/list")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn modern_errors_use_the_status_codes_of_the_revision() {
    let h = serve(HttpOptions::default(), None).await;
    // Unknown method: 404 with a JSON-RPC body, so a client can tell it from a missing endpoint.
    let (status, body) = json_of(h.modern(1, "ping", json!({})).send().await.unwrap()).await;
    assert_eq!(
        (status, body["error"]["code"].clone()),
        (404, json!(METHOD_NOT_FOUND))
    );
    // A version this server does not speak: header and body agree, and the answer lists what it does speak.
    let body = req(
        2,
        "tools/list",
        json!({"_meta": {META_PROTOCOL_VERSION: "2030-01-01", META_CLIENT_CAPABILITIES: {}}}),
    );
    let (status, body) = json_of(
        h.post(&body)
            .header("MCP-Protocol-Version", "2030-01-01")
            .header("Mcp-Method", "tools/list")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(body["error"]["code"], UNSUPPORTED_PROTOCOL_VERSION);
    assert_eq!(body["error"]["data"]["supported"][0], MODERN_VERSION);
    // The modern header without the body metadata, and the metadata without the capabilities.
    let (status, body) = json_of(
        h.post(&req(3, "tools/list", json!({})))
            .header("MCP-Protocol-Version", MODERN_VERSION)
            .header("Mcp-Method", "tools/list")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        (status, body["error"]["code"].clone()),
        (400, json!(INVALID_PARAMS))
    );
    let body = req(
        4,
        "tools/list",
        json!({"_meta": {META_PROTOCOL_VERSION: MODERN_VERSION}}),
    );
    let (status, body) = json_of(
        h.post(&body)
            .header("MCP-Protocol-Version", MODERN_VERSION)
            .header("Mcp-Method", "tools/list")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        (status, body["error"]["code"].clone()),
        (400, json!(INVALID_PARAMS))
    );
    // A tool the model got wrong is an ordinary result, not an HTTP error.
    let (status, body) = json_of(
        h.modern(
            5,
            "tools/call",
            json!({"name": "kb_search", "arguments": {"kb": "papers"}}),
        )
        .send()
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(
        (status, body["result"]["isError"].clone()),
        (200, json!(true))
    );
}

#[tokio::test]
async fn malformed_and_oversized_bodies_are_refused() {
    let h = serve(
        HttpOptions {
            max_body_bytes: 4096,
            ..HttpOptions::default()
        },
        None,
    )
    .await;
    let r = h
        .client
        .post(&h.url)
        .header("content-type", "application/json")
        .body("{oops")
        .send()
        .await
        .unwrap();
    let (status, body) = json_of(r).await;
    assert_eq!(
        (status, body["error"]["code"].clone()),
        (400, json!(PARSE_ERROR))
    );
    let (status, body) = json_of(
        h.post(&json!([req(1, "ping", json!({}))]))
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        (status, body["error"]["code"].clone()),
        (400, json!(INVALID_REQUEST))
    );
    let (status, body) = json_of(
        h.post(&json!({"jsonrpc": "2.0", "id": 1}))
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        (status, body["error"]["code"].clone()),
        (400, json!(INVALID_REQUEST))
    );
    let big = req(1, "ping", json!({"pad": "x".repeat(10_000)}));
    assert_eq!(h.post(&big).send().await.unwrap().status(), 413);
}

#[tokio::test]
async fn a_call_with_a_progress_token_is_answered_as_a_stream() {
    let h = serve(HttpOptions::default(), None).await;
    let r = h
        .modern(1, "tools/call", json!({"name": "ask", "arguments": {"question": "2 + 2?"}, "_meta": {"progressToken": "p1"}}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.headers()["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/event-stream"));
    assert_eq!(r.headers()["x-accel-buffering"], "no");
    let text = r.text().await.unwrap();
    let messages: Vec<Value> = text
        .lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .map(|d| serde_json::from_str(d.trim()).unwrap())
        .collect();
    assert!(messages.len() >= 4, "{text}");
    let (last, progress) = messages.split_last().unwrap();
    for n in progress {
        assert_eq!(n["method"], "notifications/progress");
        assert_eq!(n["params"]["progressToken"], "p1");
    }
    // The response comes last and ends the stream.
    assert_eq!(last["id"], 1);
    assert_eq!(last["result"]["structuredContent"]["answer"], "4");
    assert_eq!(last["result"]["resultType"], "complete");

    // Without the token, or for a client that takes JSON only, the answer is one JSON object.
    let r = h
        .modern(
            2,
            "tools/call",
            json!({"name": "ask", "arguments": {"question": "2 + 2?"}}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.headers()["content-type"], "application/json");
    let mut params = json!({"name": "ask", "arguments": {"question": "2 + 2?"}, "_meta": {"progressToken": "p3"}});
    params["_meta"][META_PROTOCOL_VERSION] = json!(MODERN_VERSION);
    params["_meta"][META_CLIENT_CAPABILITIES] = json!({});
    let r = h
        .client
        .post(&h.url)
        .json(&req(3, "tools/call", params))
        .header("accept", "application/json")
        .header("MCP-Protocol-Version", MODERN_VERSION)
        .header("Mcp-Method", "tools/call")
        .header("Mcp-Name", "ask")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "application/json");
    // A request that cannot be served is refused with its status before any stream opens.
    let mut params =
        json!({"name": "ask", "arguments": {"question": "x"}, "_meta": {"progressToken": "p4"}});
    params["_meta"][META_PROTOCOL_VERSION] = json!(MODERN_VERSION);
    let r = h
        .post(&req(4, "tools/call", params))
        .header("MCP-Protocol-Version", MODERN_VERSION)
        .header("Mcp-Method", "tools/call")
        .header("Mcp-Name", "ask")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    assert_eq!(r.headers()["content-type"], "application/json");
}

#[tokio::test]
async fn closing_the_connection_cancels_the_call() {
    for stream in [false, true] {
        let h = serve(HttpOptions::default(), None).await;
        let mut params = json!({"name": "ask", "arguments": {"question": "a slow one"}});
        if stream {
            params["_meta"]["progressToken"] = json!("p");
        }
        let request = h
            .modern(1, "tools/call", params)
            .timeout(Duration::from_millis(600));
        let r = request.send().await;
        // The JSON answer never comes; the stream opens and then the client gives up reading it.
        match r {
            Ok(resp) => assert!(resp.text().await.is_err(), "stream = {stream}"),
            Err(e) => assert!(e.is_timeout(), "stream = {stream}"),
        }
        assert!(h.mock.chat_started.load(Ordering::SeqCst));
        for _ in 0..300 {
            if h.mock.chat_dropped.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            h.mock.chat_dropped.load(Ordering::SeqCst),
            "stream = {stream}: the upstream turn kept running"
        );
    }
}
