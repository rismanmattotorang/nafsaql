//! Protocol tests against the stand-in gateway: the core methods under both eras, the tools, resources and
//! prompts, and the stdio line protocol (in memory). No model and no real gateway are needed.

mod common;

use common::*;
use nafs_mcp::gateway::Gateway;
use nafs_mcp::protocol::*;
use nafs_mcp::server::{Connection, McpServer};
use nafs_mcp::Config;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

const WRITE_TOOLS: [&str; 7] = [
    "kb_unit_add",
    "kb_unit_refresh",
    "fs_write",
    "memory_add",
    "memory_forget",
    "code_agent",
    "code_run_stop",
];

fn gateway(url: &str, token: Option<&str>) -> Gateway {
    Gateway::new(
        url,
        token.map(String::from),
        Duration::from_secs(10),
        Duration::from_secs(20),
    )
    .unwrap()
}

fn fast(cfg: Config) -> Config {
    Config {
        poll_interval: Duration::from_millis(20),
        ..cfg
    }
}

async fn setup_with(cfg: Config) -> (Arc<McpServer>, Arc<Mock>) {
    let mock = Arc::new(Mock::default());
    let url = start(mock.clone()).await;
    (
        Arc::new(McpServer::new(fast(cfg), gateway(&url, None))),
        mock,
    )
}

async fn setup() -> (Arc<McpServer>, Arc<Mock>) {
    setup_with(Config::default()).await
}

fn writable() -> Config {
    Config {
        allow_write: true,
        ..Config::default()
    }
}

/// One request; the whole response message comes back.
async fn rpc(s: &McpServer, c: &Connection, method: &str, params: Value) -> Value {
    s.handle_request(c, &json!(1), method, params, None)
        .await
        .response
}

/// A connection that has done the handshake at the newest handshake revision.
async fn legacy(s: &McpServer) -> Connection {
    let c = Connection::stdio();
    let r = rpc(
        s,
        &c,
        "initialize",
        json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}),
    )
    .await;
    assert_eq!(r["result"]["protocolVersion"], "2025-11-25");
    c
}

/// Add the per-request metadata of revision 2026-07-28.
fn modern(mut params: Value) -> Value {
    params["_meta"][META_PROTOCOL_VERSION] = json!(MODERN_VERSION);
    params["_meta"][META_CLIENT_CAPABILITIES] = json!({});
    params["_meta"][META_CLIENT_INFO] = json!({"name": "test", "version": "0"});
    params
}

async fn call(s: &McpServer, c: &Connection, name: &str, args: Value) -> Value {
    let r = rpc(s, c, "tools/call", json!({"name": name, "arguments": args})).await;
    assert!(r["error"].is_null(), "{name}: {r}");
    r["result"].clone()
}

fn text_of(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap_or("")
}

// ---------------------------------------------------------------------------------------------- negotiation

#[tokio::test]
async fn initialize_echoes_a_known_version_and_offers_the_newest_otherwise() {
    let (s, _) = setup().await;
    for v in LEGACY_VERSIONS {
        let c = Connection::stdio();
        let r = rpc(
            &s,
            &c,
            "initialize",
            json!({"protocolVersion": v, "capabilities": {}}),
        )
        .await;
        assert_eq!(r["result"]["protocolVersion"], v);
        assert_eq!(r["result"]["serverInfo"]["name"], "nafs-aql");
        assert!(r["result"]["capabilities"]["tools"].is_object());
        assert!(r["result"]["capabilities"]["resources"].is_object());
        assert!(r["result"]["capabilities"]["prompts"].is_object());
        assert!(r["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("System 2"));
        // A handshake-era result carries none of the 2026-07-28 fields.
        assert!(r["result"].get("resultType").is_none());
    }
    let c = Connection::stdio();
    let r = rpc(
        &s,
        &c,
        "initialize",
        json!({"protocolVersion": "1999-01-01", "capabilities": {}}),
    )
    .await;
    assert_eq!(r["result"]["protocolVersion"], LEGACY_VERSIONS[0]);
    let r = rpc(
        &s,
        &Connection::stdio(),
        "initialize",
        json!({"capabilities": {}}),
    )
    .await;
    assert_eq!(r["error"]["code"], INVALID_PARAMS);
}

#[tokio::test]
async fn a_legacy_client_must_initialize_before_anything_but_ping() {
    let (s, _) = setup().await;
    let c = Connection::stdio();
    let r = rpc(&s, &c, "tools/list", json!({})).await;
    assert_eq!(r["error"]["code"], INVALID_REQUEST);
    assert!(r["error"]["message"]
        .as_str()
        .unwrap()
        .contains("initialize"));
    assert_eq!(rpc(&s, &c, "ping", json!({})).await["result"], json!({}));
    let c = legacy(&s).await;
    assert!(rpc(&s, &c, "tools/list", json!({})).await["result"]["tools"].is_array());
}

#[tokio::test]
async fn discover_describes_the_server_without_a_handshake() {
    let (s, _) = setup().await;
    let c = Connection::stdio();
    let r = rpc(&s, &c, "server/discover", modern(json!({}))).await;
    let res = &r["result"];
    assert_eq!(res["resultType"], "complete");
    assert_eq!(res["supportedVersions"][0], MODERN_VERSION);
    assert!(res["supportedVersions"]
        .as_array()
        .unwrap()
        .contains(&json!("2025-11-25")));
    assert_eq!(res["_meta"][META_SERVER_INFO]["name"], "nafs-aql");
    assert_eq!(res["cacheScope"], "public");
    assert!(res["ttlMs"].as_u64().unwrap() > 0);
    assert!(res["capabilities"]["tools"].is_object());
    // No handshake happened, and the next request still works: every request stands alone.
    let r = rpc(&s, &c, "tools/list", modern(json!({}))).await;
    assert_eq!(r["result"]["resultType"], "complete");
    assert!(r["result"]["ttlMs"].is_u64());
    // The same connection without the metadata is still an uninitialized legacy connection.
    assert_eq!(
        rpc(&s, &c, "tools/list", json!({})).await["error"]["code"],
        INVALID_REQUEST
    );
}

#[tokio::test]
async fn a_modern_request_with_a_wrong_version_or_missing_metadata_is_refused() {
    let (s, _) = setup().await;
    let c = Connection::stdio();
    let out = s
        .handle_request(
            &c,
            &json!("a"),
            "tools/list",
            json!({"_meta": {META_PROTOCOL_VERSION: "2030-01-01", META_CLIENT_CAPABILITIES: {}}}),
            None,
        )
        .await;
    assert_eq!(out.http_status, 400);
    assert_eq!(out.response["id"], "a");
    assert_eq!(out.response["error"]["code"], UNSUPPORTED_PROTOCOL_VERSION);
    assert_eq!(out.response["error"]["data"]["requested"], "2030-01-01");
    assert!(out.response["error"]["data"]["supported"]
        .as_array()
        .unwrap()
        .contains(&json!(MODERN_VERSION)));
    // A handshake revision named in _meta is not a modern version either.
    let r = rpc(
        &s,
        &c,
        "tools/list",
        json!({"_meta": {META_PROTOCOL_VERSION: "2025-11-25", META_CLIENT_CAPABILITIES: {}}}),
    )
    .await;
    assert_eq!(r["error"]["code"], UNSUPPORTED_PROTOCOL_VERSION);
    let out = s
        .handle_request(
            &c,
            &json!(2),
            "tools/list",
            json!({"_meta": {META_PROTOCOL_VERSION: MODERN_VERSION}}),
            None,
        )
        .await;
    assert_eq!(out.http_status, 400);
    assert_eq!(out.response["error"]["code"], INVALID_PARAMS);
    assert!(out.response["error"]["message"]
        .as_str()
        .unwrap()
        .contains("clientCapabilities"));
    let r = rpc(&s, &c, "server/discover", json!({})).await;
    assert_eq!(r["error"]["code"], INVALID_PARAMS);
}

#[tokio::test]
async fn methods_removed_in_2026_07_28_are_not_found_there() {
    let (s, _) = setup().await;
    let c = Connection::stdio();
    for m in [
        "ping",
        "initialize",
        "logging/setLevel",
        "resources/subscribe",
        "no/such",
    ] {
        let out = s
            .handle_request(&c, &json!(1), m, modern(json!({})), None)
            .await;
        assert_eq!(out.response["error"]["code"], METHOD_NOT_FOUND, "{m}");
        assert_eq!(out.http_status, 404, "{m}");
    }
    let c = legacy(&s).await;
    let out = s
        .handle_request(&c, &json!(1), "no/such", json!({}), None)
        .await;
    assert_eq!(out.response["error"]["code"], METHOD_NOT_FOUND);
    assert_eq!(out.http_status, 200);
    // discover belongs to the modern era only.
    assert_eq!(
        rpc(&s, &c, "server/discover", json!({})).await["error"]["code"],
        INVALID_PARAMS
    );
}

// ---------------------------------------------------------------------------------------------------- tools

#[tokio::test]
async fn tools_list_is_read_only_by_default_and_complete_with_write() {
    let (s, _) = setup().await;
    let c = legacy(&s).await;
    let r = rpc(&s, &c, "tools/list", json!({})).await;
    let tools = r["result"]["tools"].as_array().unwrap().clone();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), 19);
    for w in WRITE_TOOLS {
        assert!(!names.contains(&w), "{w} is offered without --allow-write");
    }
    for t in &tools {
        assert!(t["description"].as_str().unwrap().len() > 20);
        assert_eq!(t["inputSchema"]["type"], "object");
        assert_eq!(t["outputSchema"]["type"], "object");
        assert!(t["annotations"]["readOnlyHint"].is_boolean());
        assert_eq!(t["annotations"]["openWorldHint"], false);
        assert!(t["title"].is_string());
    }
    // Everything offered by default is read-only except ask, which spends model time and is logged.
    let not_read_only: Vec<&str> = tools
        .iter()
        .filter(|t| t["annotations"]["readOnlyHint"] == false)
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(not_read_only, ["ask"]);
    // The order is the same on every call.
    let again = rpc(&s, &c, "tools/list", json!({})).await;
    assert_eq!(again["result"]["tools"], r["result"]["tools"]);

    let (s, _) = setup_with(writable()).await;
    let c = legacy(&s).await;
    let r = rpc(&s, &c, "tools/list", json!({})).await;
    let all = r["result"]["tools"].as_array().unwrap();
    assert_eq!(all.len(), 26);
    let destructive: Vec<&str> = all
        .iter()
        .filter(|t| t["annotations"]["destructiveHint"] == true)
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(destructive, ["fs_write", "memory_forget"]);
}

#[tokio::test]
async fn toolsets_narrow_what_is_offered() {
    let (s, _) = setup_with(Config {
        toolsets: vec!["knowledge".into(), "system".into()],
        ..Config::default()
    })
    .await;
    assert_eq!(
        s.tool_names(),
        [
            "kb_list",
            "kb_search",
            "kb_units",
            "system_status",
            "models_list"
        ]
    );
    let c = legacy(&s).await;
    let r = rpc(
        &s,
        &c,
        "tools/call",
        json!({"name": "ask", "arguments": {"question": "hi"}}),
    )
    .await;
    assert_eq!(r["error"]["code"], INVALID_PARAMS);
    assert!(r["error"]["message"].as_str().unwrap().contains("toolset"));
}

#[tokio::test]
async fn lists_are_paged_with_opaque_cursors() {
    let (s, _) = setup_with(Config {
        page_size: 5,
        ..Config::default()
    })
    .await;
    let c = legacy(&s).await;
    let mut names = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let params = match &cursor {
            Some(c) => json!({"cursor": c}),
            None => json!({}),
        };
        let r = rpc(&s, &c, "tools/list", params).await;
        let page = r["result"]["tools"].as_array().unwrap();
        assert!(page.len() <= 5);
        names.extend(page.iter().map(|t| t["name"].as_str().unwrap().to_string()));
        pages += 1;
        match r["result"]["nextCursor"].as_str() {
            Some(n) => cursor = Some(n.to_string()),
            None => break,
        }
    }
    assert_eq!(pages, 4);
    assert_eq!(names.len(), 19);
    let mut unique = names.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 19);
    for bad in [json!("zzz"), json!(7), json!(encode_cursor(10_000))] {
        let r = rpc(&s, &c, "tools/list", json!({"cursor": bad})).await;
        assert_eq!(r["error"]["code"], INVALID_PARAMS);
    }
    // Resources and prompts page the same way.
    let r = rpc(&s, &c, "resources/list", json!({})).await;
    assert_eq!(r["result"]["resources"].as_array().unwrap().len(), 5);
    let next = r["result"]["nextCursor"].as_str().unwrap();
    let r = rpc(&s, &c, "resources/list", json!({"cursor": next})).await;
    assert_eq!(r["result"]["resources"].as_array().unwrap().len(), 3);
    assert!(r["result"]["nextCursor"].is_null());
    let (s, _) = setup_with(Config {
        page_size: 3,
        ..Config::default()
    })
    .await;
    let c = legacy(&s).await;
    let r = rpc(&s, &c, "prompts/list", json!({})).await;
    assert_eq!(r["result"]["prompts"].as_array().unwrap().len(), 3);
    assert!(r["result"]["nextCursor"].is_string());
}

#[tokio::test]
async fn every_read_tool_answers_and_matches_its_output_schema() {
    let (s, _) = setup().await;
    let c = legacy(&s).await;
    let listed = rpc(&s, &c, "tools/list", json!({})).await;
    let calls = [
        ("ask", json!({"question": "What is 2 + 2?"})),
        ("kb_list", json!({})),
        (
            "kb_search",
            json!({"kb": "papers", "query": "dual process", "k": 3}),
        ),
        ("kb_units", json!({"kb": "papers"})),
        ("fs_ls", json!({})),
        ("fs_tree", json!({"uri": "nafs://kb", "depth": 2})),
        ("fs_read", json!({"uri": "nafs://memory/profile/name"})),
        ("fs_stat", json!({"uri": "nafs://memory/profile/name"})),
        ("fs_glob", json!({"pattern": "nafs://memory/**"})),
        ("fs_grep", json!({"pattern": "Ada"})),
        (
            "fs_find",
            json!({"query": "name", "scope": "nafs://memory"}),
        ),
        ("fs_search", json!({"query": "what is my name"})),
        ("memory_list", json!({"limit": 10})),
        ("conversations_list", json!({"query": "hello"})),
        ("conversation_get", json!({"id": CONV_ID})),
        (
            "verify",
            json!({"answer": "def add(a, b):\n    return a + b", "tests": ["assert add(1, 2) == 3"]}),
        ),
        ("code_run_get", json!({"run_id": RUN_ID})),
        ("system_status", json!({})),
        ("models_list", json!({})),
    ];
    assert_eq!(
        calls.len(),
        listed["result"]["tools"].as_array().unwrap().len()
    );
    for (name, args) in calls {
        let res = call(&s, &c, name, args).await;
        assert_eq!(res["isError"], false, "{name}: {res}");
        let structured = &res["structuredContent"];
        assert!(structured.is_object(), "{name}");
        // The text block is the same data, for clients that do not read structuredContent.
        let parsed: Value = serde_json::from_str(text_of(&res)).unwrap();
        assert_eq!(&parsed, structured, "{name}");
        let schema = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap()["outputSchema"]
            .clone();
        assert!(
            jsonschema::is_valid(&schema, structured),
            "{name}: {structured}"
        );
    }
}

#[tokio::test]
async fn kb_search_passes_the_query_through() {
    let (s, _) = setup().await;
    let c = legacy(&s).await;
    let res = call(
        &s,
        &c,
        "kb_search",
        json!({"kb": "papers", "query": "gate", "k": 4, "mode": "lexical"}),
    )
    .await;
    let sc = &res["structuredContent"];
    assert_eq!(sc["hits"].as_array().unwrap().len(), 4);
    assert_eq!(sc["mode"], "lexical");
    assert_eq!(sc["query"], "gate");
    // Under 2026-07-28 the same call carries resultType and the server's identity.
    let r = rpc(
        &s,
        &c,
        "tools/call",
        modern(json!({"name": "kb_list", "arguments": {}})),
    )
    .await;
    assert_eq!(r["result"]["resultType"], "complete");
    assert_eq!(r["result"]["_meta"][META_SERVER_INFO]["name"], "nafs-aql");
    assert!(r["result"].get("ttlMs").is_none());
}

#[tokio::test]
async fn tool_failures_are_protocol_errors_or_readable_tool_errors() {
    let (s, _) = setup().await;
    let c = legacy(&s).await;
    // Not a tool at all: a protocol error.
    let r = rpc(
        &s,
        &c,
        "tools/call",
        json!({"name": "rm_rf", "arguments": {}}),
    )
    .await;
    assert_eq!(r["error"]["code"], INVALID_PARAMS);
    assert!(r["error"]["message"]
        .as_str()
        .unwrap()
        .contains("Unknown tool"));
    let r = rpc(&s, &c, "tools/call", json!({"arguments": {}})).await;
    assert_eq!(r["error"]["code"], INVALID_PARAMS);
    let r = rpc(
        &s,
        &c,
        "tools/call",
        json!({"name": "kb_list", "arguments": [1]}),
    )
    .await;
    assert_eq!(r["error"]["code"], INVALID_PARAMS);
    // A tool that exists but is switched off says how to switch it on.
    for w in WRITE_TOOLS {
        let r = rpc(&s, &c, "tools/call", json!({"name": w, "arguments": {}})).await;
        assert_eq!(r["error"]["code"], INVALID_PARAMS, "{w}");
        assert!(
            r["error"]["message"]
                .as_str()
                .unwrap()
                .contains("--allow-write"),
            "{w}"
        );
    }
    // Bad arguments: the model can read the reason and try again.
    for (name, args, needle) in [
        ("kb_search", json!({"kb": "papers"}), "query"),
        (
            "kb_search",
            json!({"kb": "papers", "query": "x", "k": 500}),
            "500",
        ),
        ("kb_search", json!({"kb": "../../etc", "query": "x"}), "kb"),
        (
            "kb_search",
            json!({"kb": "papers", "query": "x", "extra": 1}),
            "extra",
        ),
        ("fs_read", json!({"uri": "file:///etc/passwd"}), "uri"),
        ("conversation_get", json!({"id": "not-a-uuid"}), "id"),
        ("ask", json!({"question": ""}), "question"),
        ("ask", json!({"question": "x".repeat(40_000)}), "question"),
    ] {
        let res = call(&s, &c, name, args).await;
        assert_eq!(res["isError"], true, "{name}");
        assert!(text_of(&res).contains("Invalid arguments"), "{name}: {res}");
        assert!(text_of(&res).contains(needle), "{name}: {res}");
        assert!(res.get("structuredContent").is_none());
    }
    // The gateway said no: its code and message are passed on.
    let res = call(&s, &c, "kb_search", json!({"kb": "missing", "query": "x"})).await;
    assert_eq!(res["isError"], true);
    assert!(text_of(&res).contains("E_KB_NOT_FOUND"));
    let res = call(&s, &c, "verify", json!({"answer": "42"})).await;
    assert_eq!(res["isError"], true);
    assert!(text_of(&res).contains("at least one check"));
}

#[tokio::test]
async fn a_gateway_that_is_down_is_reported_plainly() {
    let s = McpServer::new(Config::default(), gateway(&dead_url().await, None));
    let c = legacy(&s).await;
    let res = call(&s, &c, "kb_list", json!({})).await;
    assert_eq!(res["isError"], true);
    assert!(text_of(&res).contains("did not answer"), "{res}");
    // The lists that do not need the gateway still work, and resources/list falls back to the fixed entries.
    assert_eq!(
        rpc(&s, &c, "tools/list", json!({})).await["result"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        19
    );
    let r = rpc(&s, &c, "resources/list", json!({})).await;
    assert_eq!(r["result"]["resources"].as_array().unwrap().len(), 2);
    let r = rpc(
        &s,
        &c,
        "resources/read",
        json!({"uri": "nafs://memory/profile/name"}),
    )
    .await;
    assert_eq!(r["error"]["code"], INTERNAL_ERROR);
}

#[tokio::test]
async fn the_gateway_token_is_sent_upstream_and_never_shown() {
    let secret = "gateway-secret-0123456789";
    let mock = Arc::new(Mock {
        token: Some(secret.to_string()),
        ..Mock::default()
    });
    let url = start(mock.clone()).await;
    let s = McpServer::new(Config::default(), gateway(&url, Some(secret)));
    let c = legacy(&s).await;
    let res = call(&s, &c, "kb_list", json!({})).await;
    assert_eq!(res["isError"], false);
    assert_eq!(
        mock.seen_auth.lock().unwrap().last().unwrap().as_deref(),
        Some(format!("Bearer {secret}").as_str())
    );
    // A wrong token: the error names the fix and does not repeat the token.
    let wrong = "wrong-token-0123456789abcdef";
    let s = McpServer::new(Config::default(), gateway(&url, Some(wrong)));
    let c = legacy(&s).await;
    let res = call(&s, &c, "kb_list", json!({})).await;
    assert_eq!(res["isError"], true);
    assert!(text_of(&res).contains("NAFS_TOKEN"));
    assert!(!res.to_string().contains(wrong));
}

#[tokio::test]
async fn ask_reports_the_path_and_the_assurance() {
    let (s, mock) = setup().await;
    let c = legacy(&s).await;
    let res = call(
        &s,
        &c,
        "ask",
        json!({"question": "What is 2 + 2?", "mode": "slow", "domain": "math", "reference_answer": "4",
               "knowledge_base": "papers", "system": "Be brief."}),
    )
    .await;
    let sc = &res["structuredContent"];
    assert_eq!(sc["answer"], "4");
    assert_eq!(sc["reasoning_mode"], "slow");
    assert_eq!(sc["assurance"], "verified");
    assert_eq!(sc["usage"]["model_calls"], 1);
    // The bulky parts of the gateway's reply are left out.
    assert!(sc.get("decision").is_none());
    assert!(sc["usage"].get("stages").is_none());
    let body = mock.chat_bodies.lock().unwrap().last().unwrap().clone();
    assert_eq!(body["ephemeral"], true);
    assert_eq!(body["force_mode"], "slow");
    assert_eq!(body["domain_hint"], "math");
    assert_eq!(body["verification"]["reference_answer"], "4");
    assert_eq!(body["knowledge"], json!({"kb": "papers", "mode": "auto"}));
    assert_eq!(
        body["messages"][0],
        json!({"role": "system", "content": "Be brief."})
    );
    assert_eq!(body["messages"][1]["role"], "user");
    // auto leaves the choice to the router.
    call(&s, &c, "ask", json!({"question": "hi"})).await;
    assert!(mock
        .chat_bodies
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .get("force_mode")
        .is_none());

    // Saving needs the write switch.
    for args in [
        json!({"question": "hi", "save": true}),
        json!({"question": "hi", "conversation_id": CONV_ID}),
    ] {
        let res = call(&s, &c, "ask", args).await;
        assert_eq!(res["isError"], true);
        assert!(text_of(&res).contains("--allow-write"));
    }
    // A turn that fails inside the gateway, before or after the stream starts.
    let res = call(&s, &c, "ask", json!({"question": "boom"})).await;
    assert_eq!(res["isError"], true);
    assert!(text_of(&res).contains("E_BACKEND_TIMEOUT"));
    let res = call(&s, &c, "ask", json!({"question": "refuse"})).await;
    assert_eq!(res["isError"], true);
    assert!(text_of(&res).contains("E_BAD_REQUEST"));

    let (s, mock) = setup_with(writable()).await;
    let c = legacy(&s).await;
    let res = call(
        &s,
        &c,
        "ask",
        json!({"question": "hi", "conversation_id": CONV_ID}),
    )
    .await;
    assert_eq!(res["isError"], false);
    let body = mock.chat_bodies.lock().unwrap().last().unwrap().clone();
    assert_eq!(body["ephemeral"], false);
    assert_eq!(body["conversation_id"], CONV_ID);
}

#[tokio::test]
async fn progress_is_sent_only_when_asked_for_and_only_goes_up() {
    let (s, _) = setup().await;
    let c = legacy(&s).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let out = s
        .handle_request(
            &c,
            &json!(5),
            "tools/call",
            json!({"name": "ask", "arguments": {"question": "2 + 2?"}, "_meta": {"progressToken": "tok-1"}}),
            Some(tx),
        )
        .await;
    assert_eq!(out.response["result"]["isError"], false);
    let mut last = 0.0;
    let mut messages = Vec::new();
    while let Ok(n) = rx.try_recv() {
        assert_eq!(n["method"], "notifications/progress");
        assert!(n.get("id").is_none());
        assert_eq!(n["params"]["progressToken"], "tok-1");
        let p = n["params"]["progress"].as_f64().unwrap();
        assert!(p > last);
        last = p;
        messages.push(n["params"]["message"].as_str().unwrap().to_string());
    }
    assert!(messages.len() >= 3, "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("Drafting")));
    assert!(messages.iter().any(|m| m.contains("Check 1: passed")));
    // No token, no notifications.
    let (tx, mut rx) = mpsc::unbounded_channel();
    s.handle_request(
        &c,
        &json!(6),
        "tools/call",
        json!({"name": "ask", "arguments": {"question": "2 + 2?"}}),
        Some(tx),
    )
    .await;
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn long_text_is_read_in_pieces() {
    let (s, _) = setup().await;
    let c = legacy(&s).await;
    let res = call(
        &s,
        &c,
        "fs_read",
        json!({"uri": "nafs://memory/profile/long", "max_chars": 20000}),
    )
    .await;
    let sc = &res["structuredContent"];
    assert_eq!(sc["total_chars"], 50000);
    assert_eq!(sc["truncated"], true);
    assert_eq!(sc["next_offset"], 20000);
    assert_eq!(sc["content"].as_str().unwrap().len(), 20000);
    let res = call(
        &s,
        &c,
        "fs_read",
        json!({"uri": "nafs://memory/profile/long", "offset": 40000, "max_chars": 20000}),
    )
    .await;
    let sc = &res["structuredContent"];
    assert_eq!(sc["content"].as_str().unwrap().len(), 10000);
    assert_eq!(sc["truncated"], false);
    assert!(sc["next_offset"].is_null());
    // Offsets count characters, so a piece never ends inside one.
    let res = call(
        &s,
        &c,
        "fs_read",
        json!({"uri": "nafs://memory/profile/wide", "offset": 1, "max_chars": 10}),
    )
    .await;
    assert_eq!(res["structuredContent"]["content"], "é".repeat(10));
    assert_eq!(res["structuredContent"]["next_offset"], 11);
    let res = call(
        &s,
        &c,
        "fs_read",
        json!({"uri": "nafs://memory/profile/none"}),
    )
    .await;
    assert_eq!(res["isError"], true);
    assert!(text_of(&res).contains("E_NOT_FOUND"));
}

#[tokio::test]
async fn a_result_over_the_size_limit_is_refused_with_advice() {
    let (s, _) = setup_with(Config {
        max_result_bytes: 2000,
        ..Config::default()
    })
    .await;
    let c = legacy(&s).await;
    let res = call(
        &s,
        &c,
        "fs_read",
        json!({"uri": "nafs://memory/profile/long", "max_chars": 20000}),
    )
    .await;
    assert_eq!(res["isError"], true);
    assert!(text_of(&res).contains("over the limit"));
    let res = call(
        &s,
        &c,
        "fs_read",
        json!({"uri": "nafs://memory/profile/long", "max_chars": 500}),
    )
    .await;
    assert_eq!(res["isError"], false);
    // A resource is cut at the limit and says so.
    let r = rpc(
        &s,
        &c,
        "resources/read",
        json!({"uri": "nafs://memory/profile/wide"}),
    )
    .await;
    let text = r["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(text.contains("[cut at 2000 bytes"));
    assert!(text.len() < 2200);
}

#[tokio::test]
async fn write_tools_reach_the_gateway_when_allowed() {
    let (s, mock) = setup_with(writable()).await;
    let c = legacy(&s).await;
    let res = call(
        &s,
        &c,
        "fs_write",
        json!({"uri": "nafs://memory/profile/city", "content": "Lives in Makassar"}),
    )
    .await;
    assert_eq!(res["isError"], false);
    assert_eq!(
        mock.writes.lock().unwrap().as_slice(),
        [(
            "nafs://memory/profile/city".to_string(),
            "Lives in Makassar".to_string()
        )]
    );
    let res = call(
        &s,
        &c,
        "memory_add",
        json!({"text": "Prefers short answers"}),
    )
    .await;
    assert_eq!(res["structuredContent"]["id"], NOTE_ID);
    assert_eq!(
        mock.notes.lock().unwrap().as_slice(),
        ["Prefers short answers"]
    );
    let res = call(&s, &c, "memory_forget", json!({"id": NOTE_ID})).await;
    assert_eq!(res["structuredContent"]["forgotten"], NOTE_ID);
    assert_eq!(mock.forgotten.lock().unwrap().len(), 1);
    let res = call(&s, &c, "memory_forget", json!({"id": CONV_ID})).await;
    assert_eq!(res["isError"], true);
    let res = call(&s, &c, "code_run_stop", json!({"run_id": RUN_ID})).await;
    assert_eq!(res["structuredContent"]["stopping"], true);
}

#[tokio::test]
async fn the_code_agent_waits_for_its_run_and_reports_steps() {
    let (s, mock) = setup_with(writable()).await;
    let c = legacy(&s).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let out = s
        .handle_request(
            &c,
            &json!(9),
            "tools/call",
            json!({"name": "code_agent", "_meta": {"progressToken": 77},
                   "arguments": {"task": "Write add(a, b)", "tests": ["assert add(1, 2) == 3"], "max_steps": 4}}),
            Some(tx),
        )
        .await;
    let sc = &out.response["result"]["structuredContent"];
    assert_eq!(sc["run_id"], RUN_ID);
    assert_eq!(sc["status"], "verified");
    assert_eq!(sc["done"], true);
    assert_eq!(sc["run"]["result"]["passed"], true);
    let body = mock.run_bodies.lock().unwrap().last().unwrap().clone();
    assert_eq!(body["verification"]["tests"][0], "assert add(1, 2) == 3");
    assert_eq!(body["max_steps"], 4);
    assert!(body.get("wait").is_none());
    let mut steps = 0;
    while let Ok(n) = rx.try_recv() {
        assert_eq!(n["params"]["progressToken"], 77);
        steps += 1;
    }
    assert!(steps >= 2);
    // The run ended by itself, so nothing was stopped.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(mock.stops.load(Ordering::SeqCst), 0);

    let res = call(
        &s,
        &c,
        "code_agent",
        json!({"task": "x", "tests": ["assert True"], "wait": false}),
    )
    .await;
    assert_eq!(
        res["structuredContent"],
        json!({"run_id": RUN_ID, "status": "running", "done": false, "run": null})
    );
    let res = call(&s, &c, "code_agent", json!({"task": "x"})).await;
    assert_eq!(res["isError"], true);
    assert!(text_of(&res).contains("hidden tests"));
}

#[tokio::test]
async fn a_cancelled_code_agent_call_stops_its_run() {
    let (s, mock) = setup_with(writable()).await;
    mock.run_never_ends.store(true, Ordering::SeqCst);
    let c = Arc::new(legacy(&s).await);
    let (s2, c2) = (s.clone(), c.clone());
    let task = tokio::spawn(async move {
        call(
            &s2,
            &c2,
            "code_agent",
            json!({"task": "x", "tests": ["assert True"]}),
        )
        .await
    });
    while mock.polls.load(Ordering::SeqCst) < 2 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    task.abort();
    for _ in 0..200 {
        if mock.stops.load(Ordering::SeqCst) == 1 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the run was not stopped");
}

// ------------------------------------------------------------------------------------------------ resources

#[tokio::test]
async fn resources_list_the_tree_and_read_files_and_folders() {
    let (s, _) = setup().await;
    let c = legacy(&s).await;
    let r = rpc(&s, &c, "resources/list", json!({})).await;
    let uris: Vec<&str> = r["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["uri"].as_str().unwrap())
        .collect();
    assert_eq!(
        uris,
        [
            "nafs-aql://status",
            "nafs://",
            "nafs://kb",
            "nafs://memory",
            "nafs://skills",
            "nafs://sessions",
            "nafs://kb/papers",
            "nafs://kb/notes"
        ]
    );
    assert_eq!(
        r["result"]["resources"][6]["description"],
        "Research papers"
    );
    let r = rpc(&s, &c, "resources/templates/list", json!({})).await;
    let templates: Vec<&str> = r["result"]["resourceTemplates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["uriTemplate"].as_str().unwrap())
        .collect();
    assert_eq!(
        templates,
        [
            "nafs://{+path}",
            "nafs-aql://kb/{kb}",
            "nafs-aql://conversations/{id}"
        ]
    );

    let r = rpc(
        &s,
        &c,
        "resources/read",
        json!({"uri": "nafs://memory/profile/name"}),
    )
    .await;
    let content = &r["result"]["contents"][0];
    assert_eq!(content["uri"], "nafs://memory/profile/name");
    assert_eq!(content["mimeType"], "text/plain");
    assert_eq!(content["text"], "The user is called Ada.");
    // A folder reads as its listing.
    let r = rpc(&s, &c, "resources/read", json!({"uri": "nafs://memory"})).await;
    let content = &r["result"]["contents"][0];
    assert_eq!(content["mimeType"], "application/json");
    let listing: Value = serde_json::from_str(content["text"].as_str().unwrap()).unwrap();
    assert_eq!(listing["items"][0]["uri"], "nafs://memory/profile/name");
    for (uri, key, want) in [
        ("nafs-aql://status", "status", json!("ok")),
        ("nafs-aql://kb/papers", "name", json!("Papers")),
        (
            &format!("nafs-aql://conversations/{CONV_ID}"),
            "title",
            json!("Chat"),
        ),
    ] {
        let r = rpc(&s, &c, "resources/read", json!({"uri": uri})).await;
        let v: Value =
            serde_json::from_str(r["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(v[key], want, "{uri}");
    }
    // The status resource carries what a client can act on, not the gateway's configuration.
    let r = rpc(
        &s,
        &c,
        "resources/read",
        json!({"uri": "nafs-aql://status"}),
    )
    .await;
    assert!(!r["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("private"));
    // Under 2026-07-28 a read carries caching hints: private, and stale at once.
    let r = rpc(
        &s,
        &c,
        "resources/read",
        modern(json!({"uri": "nafs://memory/profile/name"})),
    )
    .await;
    assert_eq!(r["result"]["ttlMs"], 0);
    assert_eq!(r["result"]["cacheScope"], "private");
    let r = rpc(&s, &c, "resources/list", modern(json!({}))).await;
    assert_eq!(r["result"]["cacheScope"], "private");
}

#[tokio::test]
async fn a_missing_resource_is_an_error_whose_code_depends_on_the_revision() {
    let (s, _) = setup().await;
    let c = legacy(&s).await;
    for uri in [
        "nafs://memory/profile/none",
        "nafs://nowhere",
        "file:///etc/passwd",
        "https://example.com/",
        "nafs-aql://kb/missing",
        "nafs-aql://kb/a/b",
        "nafs-aql://conversations/../system",
        "nafs-aql://other",
    ] {
        let r = rpc(&s, &c, "resources/read", json!({"uri": uri})).await;
        assert_eq!(r["error"]["code"], LEGACY_RESOURCE_NOT_FOUND, "{uri}: {r}");
        assert_eq!(r["error"]["data"]["uri"], uri);
        let r = rpc(&s, &c, "resources/read", modern(json!({"uri": uri}))).await;
        assert_eq!(r["error"]["code"], INVALID_PARAMS, "{uri}");
    }
    let r = rpc(&s, &c, "resources/read", json!({})).await;
    assert_eq!(r["error"]["code"], INVALID_PARAMS);
}

// -------------------------------------------------------------------------------------------------- prompts

#[tokio::test]
async fn prompts_are_listed_filled_and_checked() {
    let (s, _) = setup().await;
    let c = legacy(&s).await;
    let r = rpc(&s, &c, "prompts/list", json!({})).await;
    let prompts = r["result"]["prompts"].as_array().unwrap();
    assert_eq!(prompts.len(), 4);
    assert_eq!(prompts[0]["name"], "answer_from_knowledge");
    assert_eq!(
        prompts[0]["arguments"][0],
        json!({"name": "question", "description": "The question to answer", "required": true})
    );
    let r = rpc(
        &s,
        &c,
        "prompts/get",
        json!({"name": "answer_from_knowledge", "arguments": {"question": "What is the gate?", "kb": "papers"}}),
    )
    .await;
    let m = &r["result"]["messages"][0];
    assert_eq!(m["role"], "user");
    assert_eq!(m["content"]["type"], "text");
    let text = m["content"]["text"].as_str().unwrap();
    assert!(
        text.contains("What is the gate?")
            && text.contains("\"papers\"")
            && text.contains("kb_search")
    );
    for name in ["verified_answer", "fix_with_tests", "recall_context"] {
        let r = rpc(&s, &c, "prompts/get", json!({"name": name, "arguments": {"question": "q", "task": "t", "tests": "assert True", "topic": "x"}})).await;
        assert!(
            r["result"]["messages"][0]["content"]["text"].is_string(),
            "{name}"
        );
    }
    for (params, needle) in [
        (
            json!({"name": "answer_from_knowledge", "arguments": {"question": "q"}}),
            "kb",
        ),
        (json!({"name": "answer_from_knowledge"}), "question"),
        (
            json!({"name": "recall_context", "arguments": {"topic": 5}}),
            "string",
        ),
        (
            json!({"name": "recall_context", "arguments": {"topic": "  "}}),
            "topic",
        ),
        (json!({"name": "nope"}), "Unknown prompt"),
        (json!({}), "name"),
    ] {
        let r = rpc(&s, &c, "prompts/get", params).await;
        assert_eq!(r["error"]["code"], INVALID_PARAMS);
        assert!(
            r["error"]["message"].as_str().unwrap().contains(needle),
            "{r}"
        );
    }
}

#[tokio::test]
async fn completion_offers_knowledge_bases_and_domains() {
    let (s, _) = setup().await;
    let c = legacy(&s).await;
    let r = rpc(
        &s,
        &c,
        "completion/complete",
        json!({"ref": {"type": "ref/prompt", "name": "answer_from_knowledge"}, "argument": {"name": "kb", "value": "pa"}}),
    )
    .await;
    assert_eq!(r["result"]["completion"]["values"], json!(["papers"]));
    assert_eq!(r["result"]["completion"]["hasMore"], false);
    let r = rpc(
        &s,
        &c,
        "completion/complete",
        json!({"ref": {"type": "ref/resource", "uri": "nafs-aql://kb/{kb}"}, "argument": {"name": "kb", "value": ""}}),
    )
    .await;
    assert_eq!(r["result"]["completion"]["total"], 2);
    let r = rpc(
        &s,
        &c,
        "completion/complete",
        json!({"ref": {"type": "ref/prompt", "name": "verified_answer"}, "argument": {"name": "domain", "value": "o"}}),
    )
    .await;
    assert_eq!(
        r["result"]["completion"]["values"],
        json!(["open", "other"])
    );
    let r = rpc(
        &s,
        &c,
        "completion/complete",
        json!({"ref": {"type": "x"}, "argument": {"name": "kb", "value": ""}}),
    )
    .await;
    assert_eq!(r["error"]["code"], INVALID_PARAMS);
}

// ---------------------------------------------------------------------------------------------------- stdio

struct Wire {
    to_server: tokio::io::DuplexStream,
    from_server: tokio::io::Lines<BufReader<tokio::io::DuplexStream>>,
}

impl Wire {
    fn open(server: Arc<McpServer>, max_message: usize) -> Wire {
        let (to_server, server_in) = tokio::io::duplex(1 << 20);
        let (server_out, from_server) = tokio::io::duplex(1 << 20);
        tokio::spawn(nafs_mcp::stdio::serve(
            server,
            server_in,
            server_out,
            max_message,
        ));
        Wire {
            to_server,
            from_server: BufReader::new(from_server).lines(),
        }
    }
    async fn send_raw(&mut self, line: &str) {
        self.to_server.write_all(line.as_bytes()).await.unwrap();
        self.to_server.write_all(b"\n").await.unwrap();
    }
    async fn send(&mut self, msg: Value) {
        self.send_raw(&msg.to_string()).await;
    }
    async fn next(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(10), self.from_server.next_line())
            .await
            .expect("the server did not answer in time")
            .unwrap()
            .expect("the server closed its output");
        serde_json::from_str(&line).expect("every output line is one JSON message")
    }
    async fn quiet_for(&mut self, d: Duration) -> bool {
        tokio::time::timeout(d, self.from_server.next_line())
            .await
            .is_err()
    }
    async fn handshake(&mut self) {
        self.send(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "wire", "version": "0"}}}))
            .await;
        assert_eq!(self.next().await["result"]["protocolVersion"], "2025-06-18");
        self.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
    }
}

#[tokio::test]
async fn stdio_answers_line_by_line_and_survives_bad_input() {
    let (s, _) = setup().await;
    let mut w = Wire::open(s, 1 << 20);
    w.send_raw("{not json").await;
    let r = w.next().await;
    assert_eq!(r["error"]["code"], PARSE_ERROR);
    assert!(r.get("id").is_none());
    w.send_raw("").await;
    w.send_raw("[{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}]")
        .await;
    assert_eq!(w.next().await["error"]["code"], INVALID_REQUEST);
    w.send(json!({"jsonrpc": "1.0", "id": 3, "method": "ping"}))
        .await;
    let r = w.next().await;
    assert_eq!(
        (r["id"].clone(), r["error"]["code"].clone()),
        (json!(3), json!(INVALID_REQUEST))
    );
    w.send(json!({"jsonrpc": "2.0", "id": null, "method": "ping"}))
        .await;
    assert_eq!(w.next().await["error"]["code"], INVALID_REQUEST);
    w.handshake().await;
    // Notifications and stray responses get no answer; the next request does.
    w.send(json!({"jsonrpc": "2.0", "method": "notifications/whatever", "params": {}}))
        .await;
    w.send(json!({"jsonrpc": "2.0", "id": 99, "result": {}}))
        .await;
    w.send(json!({"jsonrpc": "2.0", "id": "p", "method": "ping"}))
        .await;
    assert_eq!(
        w.next().await,
        json!({"jsonrpc": "2.0", "id": "p", "result": {}})
    );
    w.send(json!({"jsonrpc": "2.0", "id": 4, "method": "nope/nope"}))
        .await;
    let r = w.next().await;
    assert_eq!(r["id"], 4);
    assert_eq!(r["error"]["code"], METHOD_NOT_FOUND);
    w.send(json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "kb_search", "arguments": {"kb": "papers", "query": "gate"}}})).await;
    let r = w.next().await;
    assert_eq!(r["id"], 5);
    assert_eq!(
        r["result"]["structuredContent"]["hits"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // Both eras on one connection.
    w.send(json!({"jsonrpc": "2.0", "id": 6, "method": "server/discover", "params": modern(json!({}))})).await;
    assert_eq!(w.next().await["result"]["resultType"], "complete");
}

#[tokio::test]
async fn stdio_refuses_an_oversized_message_and_carries_on() {
    let (s, _) = setup().await;
    let mut w = Wire::open(s, 2048);
    w.send_raw(&format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"params\":{{\"pad\":\"{}\"}}}}",
        "x".repeat(5000)
    ))
    .await;
    let r = w.next().await;
    assert_eq!(r["error"]["code"], INVALID_REQUEST);
    assert!(r["error"]["message"].as_str().unwrap().contains("2048"));
    w.send(json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}))
        .await;
    assert_eq!(w.next().await["id"], 2);
}

#[tokio::test]
async fn stdio_cancellation_stops_the_request_and_sends_nothing_more() {
    let (s, mock) = setup().await;
    let mut w = Wire::open(s, 1 << 20);
    w.handshake().await;
    w.send(json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
        "params": {"name": "ask", "arguments": {"question": "a slow one"}, "_meta": {"progressToken": "p7"}}}))
        .await;
    // The first progress line shows the turn has started upstream.
    let n = w.next().await;
    assert_eq!(n["method"], "notifications/progress");
    // A request sent meanwhile is answered while the slow one runs.
    w.send(json!({"jsonrpc": "2.0", "id": 8, "method": "ping"}))
        .await;
    assert_eq!(w.next().await["id"], 8);
    // The id of a running request cannot be used again.
    w.send(json!({"jsonrpc": "2.0", "id": 7, "method": "ping"}))
        .await;
    let r = w.next().await;
    assert_eq!(r["error"]["code"], INVALID_REQUEST);
    w.send(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 7, "reason": "test"}})).await;
    // Nothing is written for request 7, and the gateway sees the connection close.
    assert!(w.quiet_for(Duration::from_millis(400)).await);
    for _ in 0..300 {
        if mock.chat_dropped.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        mock.chat_dropped.load(Ordering::SeqCst),
        "the upstream turn kept running"
    );
    // Cancelling something unknown or finished is ignored, and the connection still works.
    w.send(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 12345}})).await;
    w.send(json!({"jsonrpc": "2.0", "id": 7, "method": "ping"}))
        .await;
    assert_eq!(
        w.next().await,
        json!({"jsonrpc": "2.0", "id": 7, "result": {}})
    );
}

#[tokio::test]
async fn stdio_ends_when_its_input_closes() {
    let (s, _) = setup().await;
    let (mut to_server, server_in) = tokio::io::duplex(1 << 16);
    let (server_out, from_server) = tokio::io::duplex(1 << 16);
    let serving = tokio::spawn(nafs_mcp::stdio::serve(s, server_in, server_out, 1 << 20));
    // A request followed at once by end of input is still answered.
    to_server
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n")
        .await
        .unwrap();
    drop(to_server);
    let mut lines = BufReader::new(from_server).lines();
    let line = lines.next_line().await.unwrap().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["id"], 1);
    assert!(lines.next_line().await.unwrap().is_none());
    tokio::time::timeout(Duration::from_secs(5), serving)
        .await
        .expect("serve returns after end of input")
        .unwrap()
        .unwrap();
}
