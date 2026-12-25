//! End to end: the built `nafs-mcp` binary, driven over its real stdin and stdout, against the stand-in gateway.

mod common;

use common::*;
use serde_json::{json, Value};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

async fn exchange(
    stdin: &mut tokio::process::ChildStdin,
    lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    msg: Value,
) -> Value {
    stdin
        .write_all(format!("{msg}\n").as_bytes())
        .await
        .unwrap();
    let line = tokio::time::timeout(Duration::from_secs(20), lines.next_line())
        .await
        .expect("the binary did not answer in time")
        .unwrap()
        .expect("the binary closed stdout");
    let v: Value = serde_json::from_str(&line).expect("stdout carries only JSON-RPC messages");
    assert_eq!(v["jsonrpc"], "2.0");
    v
}

#[tokio::test]
async fn the_binary_speaks_mcp_over_stdio() {
    let mock = Arc::new(Mock::default());
    let url = start(mock.clone()).await;
    let mut child = Command::new(env!("CARGO_BIN_EXE_nafs-mcp"))
        .arg("--stdio")
        .env("NAFS_GATEWAY_URL", &url)
        .env("NAFS_MCP_LOG", "debug")
        .env_remove("NAFS_TOKEN")
        .env_remove("NAFS_TOKEN_FILE")
        .env_remove("NAFS_MCP_ALLOW_WRITE")
        .env_remove("NAFS_MCP_TOOLSETS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("the nafs-mcp binary starts");
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut stderr = child.stderr.take().unwrap();

    // A dual-era client probes first: the server answers discover, so it is a modern server.
    let meta = json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {}});
    let r = exchange(&mut stdin, &mut lines, json!({"jsonrpc": "2.0", "id": "d", "method": "server/discover", "params": {"_meta": meta}})).await;
    assert_eq!(r["id"], "d");
    assert_eq!(r["result"]["supportedVersions"][0], "2026-07-28");

    // A legacy client does the handshake on the same process.
    let r = exchange(
        &mut stdin,
        &mut lines,
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "0"}}}),
    )
    .await;
    assert_eq!(r["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(r["result"]["serverInfo"]["name"], "nafs-aql");
    stdin
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
        .await
        .unwrap();

    let r = exchange(
        &mut stdin,
        &mut lines,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    )
    .await;
    let names: Vec<&str> = r["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"ask") && names.contains(&"kb_search"));
    assert!(
        !names.contains(&"fs_write"),
        "the binary offers write tools without --allow-write"
    );

    let r = exchange(
        &mut stdin,
        &mut lines,
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {"name": "kb_search", "arguments": {"kb": "papers", "query": "dual process", "k": 2}}}),
    )
    .await;
    assert_eq!(r["result"]["isError"], false);
    assert_eq!(
        r["result"]["structuredContent"]["hits"][0]["document"],
        "dual-process.pdf"
    );

    // A call with progress: the notifications come before the response, on the same stream.
    stdin
        .write_all(
            format!(
                "{}\n",
                json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call",
                    "params": {"name": "ask", "arguments": {"question": "2 + 2?", "reference_answer": "4"}, "_meta": {"progressToken": "e2e"}}})
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let mut progress = 0;
    let answer = loop {
        let line = tokio::time::timeout(Duration::from_secs(20), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        if v["method"] == "notifications/progress" {
            progress += 1;
            continue;
        }
        break v;
    };
    assert!(progress >= 3);
    assert_eq!(answer["id"], 4);
    assert_eq!(
        answer["result"]["structuredContent"]["assurance"],
        "verified"
    );

    let r = exchange(&mut stdin, &mut lines, json!({"jsonrpc": "2.0", "id": 5, "method": "resources/read", "params": {"uri": "nafs://memory/profile/name"}})).await;
    assert_eq!(
        r["result"]["contents"][0]["text"],
        "The user is called Ada."
    );

    stdin.write_all(b"this is not json\n").await.unwrap();
    let line = lines.next_line().await.unwrap().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&line).unwrap()["error"]["code"],
        -32700
    );

    // Closing stdin ends the process, with nothing more on stdout and its logs on stderr.
    drop(stdin);
    assert!(lines.next_line().await.unwrap().is_none());
    let status = tokio::time::timeout(Duration::from_secs(10), child.wait())
        .await
        .expect("the binary exits when stdin closes")
        .unwrap();
    assert!(status.success());
    let mut log = String::new();
    stderr.read_to_string(&mut log).await.unwrap();
    assert!(log.contains("nafs-mcp"), "stderr: {log}");
    assert!(log.contains("tools/call"));
}

#[tokio::test]
async fn the_binary_refuses_an_open_listener_without_tokens() {
    let out = Command::new(env!("CARGO_BIN_EXE_nafs-mcp"))
        .args(["--http", "0.0.0.0:0"])
        .env_remove("NAFS_MCP_AUTH_TOKENS")
        .env_remove("NAFS_MCP_AUTH_TOKENS_FILE")
        .env_remove("NAFS_MCP_ALLOW_INSECURE")
        .output()
        .await
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("refusing to listen"));
    let out = Command::new(env!("CARGO_BIN_EXE_nafs-mcp"))
        .args(["--toolsets", "knowledge,nonsense"])
        .output()
        .await
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown toolset"));
}
