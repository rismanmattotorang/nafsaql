//! Server-Sent Events from `POST /v1/chat/stream`.
//!
//! The gateway writes one event per step of an answer:
//!
//! ```text
//! event: token
//! data: {"event":"token","data":{"text":"Hi","mode":"fast","reasoning":false,"round":0}}
//! ```
//!
//! The JSON repeats the event name and nests the fields under `data`. Names: `start`, `phase`, `token`,
//! `decision`, `verification`, `retry`, `degraded`, `done`, `error`. Every 10 s of silence the gateway sends a
//! comment line (`:`), which is ignored here.

use serde_json::Value;

/// One event as it came off the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawEvent {
    pub event: String,
    pub data: String,
}

/// Incremental parser: feed it bytes as they arrive, in pieces of any size.
#[derive(Debug, Default)]
pub struct SseParser {
    buf: Vec<u8>,
    event: String,
    data: Vec<String>,
}

impl SseParser {
    pub fn new() -> SseParser {
        SseParser::default()
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<RawEvent> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        let mut start = 0;
        while let Some(i) = self.buf[start..].iter().position(|b| *b == b'\n') {
            let mut line = &self.buf[start..start + i];
            if line.last() == Some(&b'\r') {
                line = &line[..line.len() - 1];
            }
            // A line is decoded only when it is complete, so a character split across two reads is never broken.
            let line = String::from_utf8_lossy(line).into_owned();
            start += i + 1;
            if let Some(ev) = self.line(&line) {
                out.push(ev);
            }
        }
        self.buf.drain(..start);
        out
    }

    /// The stream ended: an event that was not closed by a blank line is still delivered.
    pub fn finish(&mut self) -> Option<RawEvent> {
        if !self.buf.is_empty() {
            let rest = String::from_utf8_lossy(&std::mem::take(&mut self.buf)).into_owned();
            self.line(rest.trim_end_matches('\r'));
        }
        self.line("")
    }

    fn line(&mut self, line: &str) -> Option<RawEvent> {
        if line.is_empty() {
            let event = std::mem::take(&mut self.event);
            if self.data.is_empty() {
                return None;
            }
            let data = std::mem::take(&mut self.data).join("\n");
            return Some(RawEvent {
                event: if event.is_empty() {
                    "message".into()
                } else {
                    event
                },
                data,
            });
        }
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => self.event = value.to_string(),
            "data" => self.data.push(value.to_string()),
            _ => {}
        }
        None
    }
}

/// A finished reply (the `done` event, and the `reply` stored with each assistant message of a conversation).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reply {
    pub reply_id: String,
    pub conversation_id: Option<String>,
    /// True when System 2 wrote the answer.
    pub slow: bool,
    /// `verified`, `consensus`, `unverified` or `abstained`.
    pub assurance: String,
    /// Last step of the answer: `T` accepted, `X` abstained, `C` reused from the reasoning cache.
    pub trace_state: String,
    pub text: String,
    pub uncertainty_notice: Option<String>,
    pub verifier: Option<Check>,
    pub degraded: bool,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub reasoning_tokens: u64,
    pub wall_ms: u64,
    pub ttft_ms: Option<u64>,
    /// Titles of the knowledge-base passages the answer was given.
    pub sources: Vec<String>,
    pub domain: String,
}

/// The verdict of one check.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Check {
    pub verifier: String,
    pub passed: bool,
    pub exact: bool,
    pub evidence: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    Start {
        request_id: String,
        conversation_id: Option<String>,
        domain: String,
        backend: String,
    },
    /// A step of the answer began: `A` draft, `L` flagged, `M` thinking, `T` accepted, `X` abstain, `C` reused.
    Phase {
        state: String,
        label: String,
    },
    Token {
        text: String,
        /// System 2 wrote it.
        slow: bool,
        /// Thinking, not part of the answer.
        reasoning: bool,
        round: u64,
    },
    /// The routing decided whether System 2 answers.
    Decision {
        escalate: bool,
        rule: String,
        explanation: String,
    },
    Verification {
        round: u64,
        check: Check,
    },
    Retry {
        round: u64,
        of: u64,
        with_feedback: bool,
    },
    Degraded {
        reason: String,
    },
    Done(Box<Reply>),
    Error {
        code: String,
        message: String,
    },
    /// An event this version does not know; it is skipped.
    Unknown(String),
}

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

pub(crate) fn check_of(v: &Value) -> Option<Check> {
    v.is_object().then(|| Check {
        verifier: s(v, "verifier"),
        passed: v["passed"].as_bool().unwrap_or(false),
        exact: v["exact"].as_bool().unwrap_or(false),
        evidence: opt_s(v, "evidence"),
    })
}

impl Reply {
    pub fn from_value(v: &Value) -> Reply {
        let u = &v["usage"];
        let sources = v["sources"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|x| {
                        let title = ["doc_title", "title", "document"]
                            .iter()
                            .find_map(|k| opt_s(x, k));
                        let heading = opt_s(x, "heading");
                        match (title, heading) {
                            (Some(t), Some(h)) => format!("{t} · {h}"),
                            (Some(t), None) => t,
                            (None, Some(h)) => h,
                            (None, None) => "source".into(),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        Reply {
            reply_id: s(v, "reply_id"),
            conversation_id: opt_s(v, "conversation_id"),
            slow: v["reasoning_mode"] == "slow",
            assurance: s(v, "assurance"),
            trace_state: s(v, "trace_state"),
            text: s(&v["message"], "content"),
            uncertainty_notice: opt_s(v, "uncertainty_notice"),
            verifier: check_of(&v["verifier"]),
            degraded: v["degraded"].as_bool().unwrap_or(false),
            prompt_tokens: u["prompt_tokens"].as_u64().unwrap_or(0),
            completion_tokens: u["completion_tokens"].as_u64().unwrap_or(0),
            reasoning_tokens: u["reasoning_tokens"].as_u64().unwrap_or(0),
            wall_ms: u["wall_ms"].as_u64().unwrap_or(0),
            ttft_ms: u["ttft_ms"].as_u64(),
            sources,
            domain: s(v, "domain"),
        }
    }

    /// Tokens written per second, counted from the first token when the gateway reports it.
    pub fn tokens_per_s(&self) -> Option<f64> {
        let tokens = self.completion_tokens + self.reasoning_tokens;
        let ms = self.wall_ms.saturating_sub(self.ttft_ms.unwrap_or(0));
        (tokens > 0 && ms > 0).then_some(tokens as f64 * 1000.0 / ms as f64)
    }
}

impl StreamEvent {
    /// Reads one event. `data` is JSON; the fields are under `data` (the gateway's form) or at the top level.
    pub fn parse(raw: &RawEvent) -> StreamEvent {
        let Ok(v) = serde_json::from_str::<Value>(&raw.data) else {
            return StreamEvent::Unknown(raw.event.clone());
        };
        let nested = v.get("event").is_some() && v.get("data").is_some();
        let name = if raw.event == "message" && nested {
            s(&v, "event")
        } else {
            raw.event.clone()
        };
        let d = if nested { &v["data"] } else { &v };
        match name.as_str() {
            "start" => StreamEvent::Start {
                request_id: s(d, "request_id"),
                conversation_id: opt_s(d, "conversation_id"),
                domain: s(d, "domain"),
                backend: s(d, "backend"),
            },
            "phase" => StreamEvent::Phase {
                state: s(d, "state"),
                label: s(d, "label"),
            },
            "token" => StreamEvent::Token {
                text: s(d, "text"),
                slow: d["mode"] == "slow",
                reasoning: d["reasoning"].as_bool().unwrap_or(false),
                round: d["round"].as_u64().unwrap_or(0),
            },
            "decision" => StreamEvent::Decision {
                escalate: d["escalate"].as_bool().unwrap_or(false),
                rule: s(d, "rule"),
                explanation: s(d, "explanation"),
            },
            "verification" => StreamEvent::Verification {
                round: d["round"].as_u64().unwrap_or(0),
                check: check_of(&d["result"]).unwrap_or_default(),
            },
            "retry" => StreamEvent::Retry {
                round: d["round"].as_u64().unwrap_or(0),
                of: d["of"].as_u64().unwrap_or(0),
                with_feedback: opt_s(d, "evidence").is_some(),
            },
            "degraded" => StreamEvent::Degraded {
                reason: s(d, "reason"),
            },
            "done" => StreamEvent::Done(Box::new(Reply::from_value(d))),
            "error" => StreamEvent::Error {
                code: s(d, "code"),
                message: s(d, "message"),
            },
            other => StreamEvent::Unknown(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(p: &mut SseParser, chunks: &[&[u8]]) -> Vec<RawEvent> {
        let mut out = Vec::new();
        for c in chunks {
            out.extend(p.push(c));
        }
        out.extend(p.finish());
        out
    }

    #[test]
    fn reads_events_and_skips_keep_alives() {
        let mut p = SseParser::new();
        let evs = all(
            &mut p,
            &[b": keep-alive\n\nevent: token\ndata: {\"a\":1}\n\nevent: done\ndata: {}\n\n"],
        );
        assert_eq!(
            evs,
            vec![
                RawEvent {
                    event: "token".into(),
                    data: "{\"a\":1}".into()
                },
                RawEvent {
                    event: "done".into(),
                    data: "{}".into()
                },
            ]
        );
    }

    #[test]
    fn any_split_of_the_bytes_gives_the_same_events() {
        let wire = "event: token\r\ndata: {\"text\":\"日本語 👍\"}\r\n\r\nevent: phase\ndata: line one\ndata: line two\n\ndata: bare\n\n";
        let whole = all(&mut SseParser::new(), &[wire.as_bytes()]);
        assert_eq!(whole.len(), 3);
        assert_eq!(whole[0].data, "{\"text\":\"日本語 👍\"}");
        assert_eq!(whole[1].data, "line one\nline two");
        assert_eq!(whole[2].event, "message");
        for cut in 1..wire.len() {
            let (a, b) = wire.as_bytes().split_at(cut);
            assert_eq!(all(&mut SseParser::new(), &[a, b]), whole, "cut at {cut}");
        }
        let bytes: Vec<&[u8]> = wire.as_bytes().chunks(1).collect();
        assert_eq!(all(&mut SseParser::new(), &bytes), whole);
    }

    #[test]
    fn an_unterminated_last_event_is_delivered() {
        let mut p = SseParser::new();
        assert!(p.push(b"event: error\ndata: {\"x\":1}").is_empty());
        assert_eq!(
            p.finish(),
            Some(RawEvent {
                event: "error".into(),
                data: "{\"x\":1}".into()
            })
        );
        assert_eq!(p.finish(), None);
    }

    fn ev(name: &str, data: &str) -> StreamEvent {
        StreamEvent::parse(&RawEvent {
            event: name.into(),
            data: data.into(),
        })
    }

    #[test]
    fn parses_the_gateway_shapes() {
        assert_eq!(
            ev(
                "start",
                r#"{"event":"start","data":{"request_id":"r1","conversation_id":"c1","domain":"math","backend":"smiley"}}"#
            ),
            StreamEvent::Start {
                request_id: "r1".into(),
                conversation_id: Some("c1".into()),
                domain: "math".into(),
                backend: "smiley".into()
            }
        );
        assert_eq!(
            ev(
                "token",
                r#"{"event":"token","data":{"text":"Hi","mode":"slow","reasoning":true,"round":2}}"#
            ),
            StreamEvent::Token {
                text: "Hi".into(),
                slow: true,
                reasoning: true,
                round: 2
            }
        );
        assert_eq!(
            ev(
                "decision",
                r#"{"event":"decision","data":{"escalate":true,"rule":"fixed","explanation":"low agreement"}}"#
            ),
            StreamEvent::Decision {
                escalate: true,
                rule: "fixed".into(),
                explanation: "low agreement".into()
            }
        );
        assert_eq!(
            ev(
                "verification",
                r#"{"event":"verification","data":{"round":1,"result":{"verifier":"python_tests","passed":false,"exact":true,"evidence":"AssertionError"}}}"#
            ),
            StreamEvent::Verification {
                round: 1,
                check: Check {
                    verifier: "python_tests".into(),
                    passed: false,
                    exact: true,
                    evidence: Some("AssertionError".into())
                }
            }
        );
        assert_eq!(
            ev(
                "retry",
                r#"{"event":"retry","data":{"round":1,"of":3,"evidence":null}}"#
            ),
            StreamEvent::Retry {
                round: 1,
                of: 3,
                with_feedback: false
            }
        );
        assert_eq!(
            ev(
                "error",
                r#"{"event":"error","data":{"code":"E_BACKEND_UNAVAILABLE","message":"down"}}"#
            ),
            StreamEvent::Error {
                code: "E_BACKEND_UNAVAILABLE".into(),
                message: "down".into()
            }
        );
        // Flat data and an unnamed event are accepted too.
        assert_eq!(
            ev("phase", r#"{"state":"M","label":"Thinking"}"#),
            StreamEvent::Phase {
                state: "M".into(),
                label: "Thinking".into()
            }
        );
        assert_eq!(
            ev(
                "message",
                r#"{"event":"degraded","data":{"reason":"System 2 is down"}}"#
            ),
            StreamEvent::Degraded {
                reason: "System 2 is down".into()
            }
        );
        assert_eq!(ev("later", "{}"), StreamEvent::Unknown("later".into()));
        assert_eq!(
            ev("token", "not json"),
            StreamEvent::Unknown("token".into())
        );
    }

    #[test]
    fn reads_a_finished_reply() {
        let e = ev(
            "done",
            r#"{"event":"done","data":{"reply_id":"p1","conversation_id":"c1","reasoning_mode":"slow","assurance":"verified","trace_state":"T",
            "message":{"role":"assistant","content":"42"},"verifier":{"verifier":"exact_match","passed":true,"exact":true},
            "usage":{"prompt_tokens":10,"completion_tokens":30,"reasoning_tokens":70,"wall_ms":11000,"ttft_ms":1000,"model_calls":2,"verifier_calls":1},
            "domain":"math","sources":[{"doc_title":"Paper","heading":"Results"},{"doc_title":"Notes"}]}}"#,
        );
        let StreamEvent::Done(r) = e else {
            panic!("not done")
        };
        assert!(r.slow);
        assert_eq!(r.assurance, "verified");
        assert_eq!(r.text, "42");
        assert_eq!(r.verifier.as_ref().map(|c| c.passed), Some(true));
        assert_eq!(
            r.sources,
            vec!["Paper · Results".to_string(), "Notes".to_string()]
        );
        assert_eq!(r.tokens_per_s(), Some(10.0));
    }
}
