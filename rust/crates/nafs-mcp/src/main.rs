//! `nafs-mcp`: the Model Context Protocol server of Nafs-Aql. stdio by default; `--http <addr>` serves
//! Streamable HTTP at `/mcp`. On stdio nothing but protocol messages is written to stdout; logs go to stderr.

use clap::Parser;
use nafs_mcp::gateway::Gateway;
use nafs_mcp::http::{router, HttpOptions};
use nafs_mcp::server::McpServer;
use nafs_mcp::{is_loopback_host, parse_tokens, tools, Config};
use std::sync::Arc;
use std::time::Duration;

#[derive(Parser, Debug)]
#[command(
    name = "nafs-mcp",
    version,
    about = "Model Context Protocol server for Nafs-Aql (a client of the gateway's HTTP API)"
)]
struct Args {
    /// Serve over stdio (the default when --http is not given).
    #[arg(long)]
    stdio: bool,
    /// Serve Streamable HTTP at http://<ADDR>/mcp, for example 127.0.0.1:8090.
    #[arg(long, value_name = "ADDR")]
    http: Option<String>,
    /// Base URL of the Nafs-Aql gateway.
    #[arg(
        long,
        env = "NAFS_GATEWAY_URL",
        default_value = "http://127.0.0.1:8080"
    )]
    gateway_url: String,
    /// Bearer token for the gateway (one of its NAFS_AUTH_TOKENS). Prefer the environment variable or
    /// --token-file: a flag is visible in the process list.
    #[arg(long, env = "NAFS_TOKEN", hide_env_values = true)]
    token: Option<String>,
    /// File whose first line is the gateway token.
    #[arg(long, env = "NAFS_TOKEN_FILE", value_name = "PATH")]
    token_file: Option<String>,
    /// Offer the tools that change stored data or start long runs (fs_write, memory_add, memory_forget,
    /// code_agent, code_run_stop) and let ask save conversations.
    #[arg(long, env = "NAFS_MCP_ALLOW_WRITE")]
    allow_write: bool,
    /// Toolsets to offer, comma-separated: chat, knowledge, files, memory, conversations, verify, code, system.
    /// All of them when not given.
    #[arg(long, env = "NAFS_MCP_TOOLSETS", value_delimiter = ',')]
    toolsets: Vec<String>,
    /// Access tokens for the HTTP endpoint, comma-separated, at least 16 characters each.
    #[arg(long, env = "NAFS_MCP_AUTH_TOKENS", hide_env_values = true)]
    auth_tokens: Option<String>,
    /// File with the HTTP access tokens, one per line.
    #[arg(long, env = "NAFS_MCP_AUTH_TOKENS_FILE", value_name = "PATH")]
    auth_tokens_file: Option<String>,
    /// An Origin accepted by the HTTP endpoint besides loopback ones (repeatable), for example https://app.example.
    #[arg(long = "allow-origin", value_name = "ORIGIN")]
    allow_origin: Vec<String>,
    /// A Host name accepted besides loopback ones when no access token is set (repeatable).
    #[arg(long = "allowed-host", value_name = "HOST")]
    allowed_host: Vec<String>,
    /// Listen on a non-loopback address without access tokens (an isolated lab network only).
    #[arg(long, env = "NAFS_MCP_ALLOW_INSECURE")]
    allow_insecure: bool,
    /// Seconds an ordinary gateway call may take.
    #[arg(long, default_value_t = 120)]
    timeout_s: u64,
    /// Seconds a chat turn or a code-agent run may take.
    #[arg(long, default_value_t = 1800)]
    long_timeout_s: u64,
    /// Items per page of tools/list, resources/list and prompts/list.
    #[arg(long, default_value_t = 50)]
    page_size: usize,
    /// Largest tool result or resource text, in KiB.
    #[arg(long, default_value_t = 512)]
    max_result_kb: usize,
    /// Largest incoming message, in KiB.
    #[arg(long, default_value_t = 4096)]
    max_message_kb: usize,
    /// Tool calls running at once; further calls wait.
    #[arg(long, default_value_t = 4)]
    max_concurrent: usize,
    /// Log level on stderr: error, warn, info, debug or trace.
    #[arg(long, env = "NAFS_MCP_LOG", default_value = "info")]
    log_level: String,
}

fn read_secret(inline: Option<String>, file: Option<String>, what: &str) -> Result<String, String> {
    match file.filter(|p| !p.trim().is_empty()) {
        Some(path) => std::fs::read_to_string(path.trim()).map_err(|e| format!("{what} file: {e}")),
        None => Ok(inline.unwrap_or_default()),
    }
}

async fn run(args: Args) -> Result<(), String> {
    for t in &args.toolsets {
        if !tools::TOOLSETS.contains(&t.trim()) {
            return Err(format!(
                "unknown toolset \"{t}\" (known: {})",
                tools::TOOLSETS.join(", ")
            ));
        }
    }
    let token = read_secret(args.token, args.token_file, "gateway token")?;
    let token = token.lines().next().unwrap_or("").trim().to_string();
    let gw = Gateway::new(
        &args.gateway_url,
        Some(token),
        Duration::from_secs(args.timeout_s.max(1)),
        Duration::from_secs(args.long_timeout_s.max(1)),
    )?;
    let cfg = Config {
        allow_write: args.allow_write,
        toolsets: args.toolsets.iter().map(|t| t.trim().to_string()).collect(),
        page_size: args.page_size.clamp(1, 1000),
        max_result_bytes: args.max_result_kb.max(1) * 1024,
        max_concurrent_calls: args.max_concurrent.max(1),
        ..Config::default()
    };
    let server = Arc::new(McpServer::new(cfg, gw));
    let max_message = args.max_message_kb.max(1) * 1024;
    tracing::info!(
        gateway = %args.gateway_url,
        write = args.allow_write,
        tools = server.tool_names().len(),
        "nafs-mcp {}", env!("CARGO_PKG_VERSION")
    );

    let Some(addr) = args.http else {
        return nafs_mcp::stdio::serve(
            server,
            tokio::io::stdin(),
            tokio::io::stdout(),
            max_message,
        )
        .await
        .map_err(|e| e.to_string());
    };
    if args.stdio {
        return Err("choose one transport: --stdio or --http".into());
    }
    let tokens = parse_tokens(&read_secret(
        args.auth_tokens,
        args.auth_tokens_file,
        "access tokens",
    )?)?;
    if tokens.is_empty() && !is_loopback_host(&addr) && !args.allow_insecure {
        return Err(format!(
            "refusing to listen on {addr} without access tokens: set NAFS_MCP_AUTH_TOKENS (or NAFS_MCP_AUTH_TOKENS_FILE), \
             listen on 127.0.0.1 behind a TLS proxy, or pass --allow-insecure on an isolated lab network"
        ));
    }
    let opts = HttpOptions {
        tokens,
        allowed_origins: args.allow_origin,
        allowed_hosts: args.allowed_host,
        max_body_bytes: max_message,
    };
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .map_err(|e| format!("cannot listen on {addr}: {e}"))?;
    tracing::info!(
        "Streamable HTTP at http://{}/mcp (access tokens: {})",
        listener.local_addr().map(|a| a.to_string()).unwrap_or(addr),
        if opts.tokens.is_empty() {
            "none"
        } else {
            "required"
        }
    );
    axum::serve(listener, router(server, opts))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .map_err(|e| e.to_string())
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    // stdout belongs to the protocol on stdio, so every log line goes to stderr.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_new(format!("nafs_mcp={0},{0}", args.log_level))
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    if let Err(e) = run(args).await {
        eprintln!("nafs-mcp: {e}");
        std::process::exit(2);
    }
}
