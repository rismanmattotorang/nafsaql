//! Nafs-Aql's Model Context Protocol server (Phase 47).
//!
//! It is a client of the gateway's HTTP API and holds no model, store or index of its own. Two transports are
//! served, stdio and Streamable HTTP, and two protocol eras: the stateless revision 2026-07-28 and the handshake
//! revisions back to 2024-11-05. The design and the reasons are in `docs/spec/mcp_server_spec.md`.

pub mod gateway;
pub mod http;
pub mod protocol;
pub mod server;
pub mod stdio;
pub mod tools;

use std::time::Duration;

/// What the server offers and how much it will carry.
#[derive(Debug, Clone)]
pub struct Config {
    /// Offer the tools that change stored data or start long runs. Off unless asked for.
    pub allow_write: bool,
    /// Toolsets to offer; empty means all of them (see `tools::TOOLSETS`).
    pub toolsets: Vec<String>,
    /// Items per page of a list method.
    pub page_size: usize,
    /// Largest tool result or resource text, in bytes.
    pub max_result_bytes: usize,
    /// Tool calls running at once; further calls wait.
    pub max_concurrent_calls: usize,
    /// How often a waiting `code_agent` call looks at its run.
    pub poll_interval: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            allow_write: false,
            toolsets: Vec::new(),
            page_size: 50,
            max_result_bytes: 512 * 1024,
            max_concurrent_calls: 4,
            poll_interval: Duration::from_secs(2),
        }
    }
}

/// Split a comma- or newline-separated token list; `#` starts a comment line. A token shorter than 16 characters
/// is refused, as the gateway refuses it.
pub fn parse_tokens(raw: &str) -> Result<Vec<String>, String> {
    let toks: Vec<String> = raw
        .split([',', '\n'])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
        .collect();
    if let Some(t) = toks.iter().find(|t| t.len() < 16) {
        return Err(format!(
            "an access token of length {} is too short (minimum 16 characters)",
            t.len()
        ));
    }
    Ok(toks)
}

/// The host of `host:port`, lower-cased, without brackets.
pub fn host_only(host: &str) -> String {
    let h = host.trim();
    let h = if let Some(rest) = h.strip_prefix('[') {
        rest.split(']').next().unwrap_or(rest)
    } else if h.matches(':').count() == 1 {
        h.split(':').next().unwrap_or(h)
    } else {
        h
    };
    h.to_lowercase()
}

pub fn is_loopback_host(host: &str) -> bool {
    let h = host_only(host);
    // Parsed as an address, so a name such as 127.evil.example does not pass for loopback.
    h == "localhost"
        || h.parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_split_and_short_ones_refused() {
        assert_eq!(
            parse_tokens("# note\nabcdefghijklmnop, qrstuvwxyz0123456\n").unwrap(),
            vec!["abcdefghijklmnop", "qrstuvwxyz0123456"]
        );
        assert!(parse_tokens("short").is_err());
        assert!(parse_tokens("").unwrap().is_empty());
    }

    #[test]
    fn hosts_are_read_with_and_without_ports() {
        assert_eq!(host_only("LocalHost:8090"), "localhost");
        assert_eq!(host_only("[::1]:8090"), "::1");
        assert_eq!(host_only("::1"), "::1");
        assert!(is_loopback_host("127.0.0.1:9"));
        assert!(is_loopback_host("[::1]:9"));
        assert!(!is_loopback_host("0.0.0.0:9"));
        assert!(!is_loopback_host("evil.example:80"));
        assert!(!is_loopback_host("127.evil.example"));
    }
}
