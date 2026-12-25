//! `nafs ask "question"`: one question, the answer on standard output, for scripts and pipes.
//!
//! Standard output carries the answer and nothing else; notes about who answered and how sure the answer is go to
//! standard error. With `--json` every event of the answer is written as one line of JSON, as it happens.

use crate::api::{ApiError, ChatRequest, Client};
use crate::sse::{RawEvent, SseParser, StreamEvent};
use crate::text::seconds;
use futures::StreamExt;
use serde_json::{json, Value};
use std::io::Write;

#[derive(Debug, Clone, Default)]
pub struct AskOptions {
    pub question: String,
    /// One JSON object per line instead of text.
    pub json: bool,
    /// Write the words as they arrive. Without it the finished answer is written once, which is what a pipe wants.
    pub live: bool,
    /// `Some(false)` System 1 only, `Some(true)` System 2 only.
    pub force_slow: Option<bool>,
    /// Knowledge base, by name or id.
    pub kb: Option<String>,
    pub conversation: Option<String>,
    /// Keep the question and answer as a chat.
    pub save: bool,
    /// No notes on standard error.
    pub quiet: bool,
}

/// Exit codes: 0 answered, 1 the gateway refused or the answer failed, 2 the gateway could not be reached.
pub const EXIT_OK: i32 = 0;
pub const EXIT_FAILED: i32 = 1;
pub const EXIT_UNREACHABLE: i32 = 2;

fn fail(err: &mut impl Write, e: &ApiError) -> i32 {
    let _ = writeln!(err, "nafs: {}", e.user_message());
    if e.is_unreachable() {
        EXIT_UNREACHABLE
    } else {
        EXIT_FAILED
    }
}

/// The event as one JSON object `{"event": …, "data": …}`.
fn json_line(raw: &RawEvent) -> Value {
    match serde_json::from_str::<Value>(&raw.data) {
        Ok(v) if v.get("event").is_some() && v.get("data").is_some() => v,
        Ok(v) => json!({"event": raw.event, "data": v}),
        Err(_) => json!({"event": raw.event, "data": raw.data}),
    }
}

pub async fn ask(
    client: &Client,
    o: &AskOptions,
    out: &mut impl Write,
    err: &mut impl Write,
) -> i32 {
    let mut kb = o.kb.clone();
    if let Some(name) = &o.kb {
        // A name is turned into its id; when the list cannot be read the text is sent as the id.
        if let Ok(bases) = client.knowledge_bases().await {
            match bases
                .iter()
                .find(|b| b.id == *name || b.name.eq_ignore_ascii_case(name))
            {
                Some(b) => kb = Some(b.id.clone()),
                None => {
                    let names: Vec<&str> = bases.iter().map(|b| b.name.as_str()).collect();
                    let _ = writeln!(
                        err,
                        "nafs: There is no knowledge base named \"{name}\". Known: {}.",
                        if names.is_empty() {
                            "none".into()
                        } else {
                            names.join(", ")
                        }
                    );
                    return EXIT_FAILED;
                }
            }
        }
    }
    let request = ChatRequest {
        conversation_id: o.conversation.clone(),
        text: o.question.clone(),
        force_slow: o.force_slow,
        kb,
        rewind_to: None,
        ephemeral: !o.save && o.conversation.is_none(),
    };
    let resp = match client.chat_stream(&request).await {
        Ok(r) => r,
        Err(e) => return fail(err, &e),
    };
    let mut parser = SseParser::new();
    let mut body = resp.bytes_stream();
    let mut printed_fast = false;
    let mut printed_slow = false;
    let note = |err: &mut dyn Write, text: &str| {
        if !o.quiet && !o.json {
            let _ = writeln!(err, "{text}");
        }
    };
    loop {
        let events = match body.next().await {
            Some(Ok(bytes)) => parser.push(&bytes),
            Some(Err(e)) => return fail(err, &ApiError::Unreachable(e.to_string())),
            None => match parser.finish() {
                Some(raw) => vec![raw],
                None => break,
            },
        };
        for raw in events {
            if o.json {
                let _ = writeln!(out, "{}", json_line(&raw));
                let _ = out.flush();
            }
            match StreamEvent::parse(&raw) {
                StreamEvent::Token {
                    text,
                    slow,
                    reasoning,
                    ..
                } if o.live && !o.json && !reasoning => {
                    if slow && !printed_slow && printed_fast {
                        let _ = write!(out, "\n\n");
                    }
                    printed_fast |= !slow;
                    printed_slow |= slow;
                    let _ = write!(out, "{text}");
                    let _ = out.flush();
                }
                StreamEvent::Decision { escalate: true, .. } => note(
                    err,
                    "System 2 is taking a closer look; its answer replaces the quick draft.",
                ),
                StreamEvent::Retry { .. } => {
                    note(err, "An attempt was rejected by its check; trying again.");
                    if o.live && !o.json && printed_slow {
                        let _ = write!(out, "\n\n");
                    }
                }
                StreamEvent::Degraded { reason } => {
                    note(err, &format!("Reduced service: {reason}"))
                }
                StreamEvent::Done(reply) => {
                    if !o.json {
                        if printed_fast || printed_slow {
                            let _ = writeln!(out);
                        } else {
                            let _ = writeln!(out, "{}", reply.text.trim_end());
                        }
                        let _ = out.flush();
                    }
                    let who = if reply.trace_state == "C" {
                        "Reused method"
                    } else if reply.slow {
                        "System 2"
                    } else {
                        "System 1"
                    };
                    let sure = match reply.assurance.as_str() {
                        "verified" => "checked",
                        "consensus" => "cross-checked",
                        "abstained" => "not sure",
                        _ => "not checked",
                    };
                    note(err, &format!("{who} · {sure} · {}", seconds(reply.wall_ms)));
                    if let Some(n) = &reply.uncertainty_notice {
                        note(err, n);
                    }
                    return EXIT_OK;
                }
                StreamEvent::Error { code, message } => {
                    let _ = writeln!(err, "nafs: {}", crate::app::plain_error(&code, &message));
                    return EXIT_FAILED;
                }
                _ => {}
            }
        }
    }
    let _ = writeln!(err, "nafs: The answer stopped early.");
    EXIT_FAILED
}

/// `nafs status`: is the gateway there, and are the models running.
pub async fn status(
    client: &Client,
    as_json: bool,
    out: &mut impl Write,
    err: &mut impl Write,
) -> i32 {
    match client.system().await {
        Err(e) => fail(err, &e),
        Ok(s) => {
            let (r1, r2) = (
                s.system1().cloned().unwrap_or_default(),
                s.system2().cloned().unwrap_or_default(),
            );
            if as_json {
                let v = json!({
                    "gateway": client.base(), "version": s.version, "engine": s.engine_label(), "answers_in_progress": s.inflight,
                    "system1": {"running": r1.ok, "model": r1.model}, "system2": {"running": r2.ok, "model": r2.model},
                });
                let _ = writeln!(out, "{v}");
            } else {
                let run = |ok: bool| if ok { "running" } else { "not running" };
                let _ = writeln!(out, "Gateway   {} (version {})", client.base(), s.version);
                let _ = writeln!(out, "Engine    {}", s.engine_label());
                let _ = writeln!(out, "System 1  {} · {}", run(r1.ok), r1.model);
                let _ = writeln!(out, "System 2  {} · {}", run(r2.ok), r2.model);
                let _ = writeln!(out, "Load      {} answers in progress", s.inflight);
            }
            if r1.ok && r2.ok {
                EXIT_OK
            } else {
                EXIT_FAILED
            }
        }
    }
}
