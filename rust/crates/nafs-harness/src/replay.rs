//! FR-H6: every model request of a run, rebuilt byte for byte from the run's record.
//!
//! The record (`session`) gains one `request` line per model call. It does not repeat the prompt: a run's requests
//! share most of their text (that is the point of an append-only transcript), so a line holds what changed since the
//! request before it:
//!
//! - **messages** as a list of [`Edit`]s: a message appended (the task, an action, an observation with its notices),
//!   a byte range of a message replaced (what a prune leaves, with the range it replaced), or the list cut (what a
//!   compaction does before it writes the new task message). The edits are computed from the two message lists, not
//!   reported by the code that changed them, so a new way to shorten a transcript cannot be missed;
//! - **settings** (every other field of the request body: model, sampling, seed, grammar) that differ;
//! - the **SHA-256** of the body that was sent, taken from the bytes themselves.
//!
//! [`Recorder`] applies each line to its own copy and compares the result with the body before it is written. A body
//! the edits cannot reproduce is kept whole (`raw`), so a request is never recorded as something it was not.
//! DeepSeek Harness rebuilds its prompts from its event log in the same spirit (`deriveMessages()`); no code is copied.
//!
//! The body is a JSON object serialised without spaces. Its keys are sorted, or in the order they were written when the
//! build turns on serde_json's `preserve_order` (one crate that does decides for the whole program). A line names the
//! order when it changes and is not the sorted one, so a record reads the same in every build.
use crate::session::{FORMAT_VERSION, SessionItem};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// One change to the message list. Offsets are bytes of the message's text, on character boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Edit {
    /// A message added at the end.
    Append { role: String, text: String },
    /// Bytes `start..end` of message `at` replaced by `text`.
    Replace {
        at: usize,
        start: usize,
        end: usize,
        text: String,
    },
    /// The list cut to its first `len` messages.
    Cut { len: usize },
}

/// One model request, as the record holds it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Request {
    pub step: u32,
    /// 1 for the run's first model request, then counting up (a retried call has a number of its own).
    pub call: u32,
    /// Older outputs were shortened before this request.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pruned: bool,
    /// The transcript was compacted before this request.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compacted: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<Edit>,
    /// Fields of the body other than `messages` that changed: their JSON text (kept as text, so that a number is
    /// written again exactly as it was), or None for a field that is no longer sent.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, Option<String>>,
    /// The order of the body's fields, and of a message's, when it changed; an empty list is the sorted order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_order: Option<Vec<String>>,
    /// SHA-256 of the body that was sent, in hexadecimal.
    pub sha256: String,
    /// The whole body, when the edits and settings do not reproduce it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A request body in its parts: the messages, and the JSON text of every other field.
#[derive(Debug, Clone, Default, PartialEq)]
struct Body {
    messages: Vec<(String, String)>,
    settings: BTreeMap<String, String>,
    /// The fields in the order they are written, `messages` among them, or empty when that order is the sorted one.
    order: Vec<String>,
    /// The same for the fields of a message.
    message_order: Vec<String>,
}

/// The names of an object's fields as they are written, or nothing when they are sorted.
fn field_order(v: &Value) -> Vec<String> {
    let names: Vec<String> = v
        .as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default();
    if names.is_sorted() { vec![] } else { names }
}

/// `{"name":value,...}` in the given order; an empty order is the sorted one.
fn object(fields: &BTreeMap<&str, &str>, order: &[String]) -> String {
    let field = |k: &str, v: &str| format!("{}:{v}", Value::from(k));
    let parts: Vec<String> = if order.is_empty() {
        fields.iter().map(|(k, v)| field(k, v)).collect()
    } else {
        order
            .iter()
            .filter_map(|k| fields.get(k.as_str()).map(|v| field(k, v)))
            .collect()
    };
    format!("{{{}}}", parts.join(","))
}

impl Body {
    /// The parts of `body`, as far as it has them (a body of another shape is then kept whole by the recorder).
    fn read(body: &Value) -> Body {
        let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
        Body {
            messages: body["messages"]
                .as_array()
                .map(|m| {
                    m.iter()
                        .map(|m| (text(m, "role"), text(m, "content")))
                        .collect()
                })
                .unwrap_or_default(),
            settings: body
                .as_object()
                .map(|o| {
                    o.iter()
                        .filter(|(k, _)| *k != "messages")
                        .map(|(k, v)| (k.clone(), v.to_string()))
                        .collect()
                })
                .unwrap_or_default(),
            order: field_order(body),
            message_order: field_order(&body["messages"][0]),
        }
    }

    /// The body as it is sent: keys in their order, no spaces.
    fn text(&self) -> String {
        let quoted = |s: &str| Value::from(s).to_string();
        let messages: Vec<String> = self
            .messages
            .iter()
            .map(|(r, c)| {
                let (role, content) = (quoted(r), quoted(c));
                let fields = BTreeMap::from([("content", &*content), ("role", &*role)]);
                object(&fields, &self.message_order)
            })
            .collect();
        let messages = format!("[{}]", messages.join(","));
        let mut fields: BTreeMap<&str, &str> = self
            .settings
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        fields.insert("messages", &messages);
        object(&fields, &self.order)
    }

    fn apply(&mut self, r: &Request) -> Result<(), String> {
        for e in &r.edits {
            match e {
                Edit::Append { role, text } => self.messages.push((role.clone(), text.clone())),
                Edit::Cut { len } if *len <= self.messages.len() => self.messages.truncate(*len),
                Edit::Replace {
                    at,
                    start,
                    end,
                    text,
                } if self
                    .messages
                    .get(*at)
                    .is_some_and(|(_, c)| start <= end && c.get(*start..*end).is_some()) =>
                {
                    self.messages[*at].1.replace_range(*start..*end, text);
                }
                _ => {
                    return Err(format!(
                        "request {} changes text the record does not hold: an earlier line is missing",
                        r.call
                    ));
                }
            }
        }
        for (k, v) in &r.settings {
            match v {
                Some(v) => self.settings.insert(k.clone(), v.clone()),
                None => self.settings.remove(k),
            };
        }
        if let Some(o) = &r.order {
            self.order.clone_from(o);
        }
        if let Some(o) = &r.message_order {
            self.message_order.clone_from(o);
        }
        Ok(())
    }
}

/// The byte range of `old` that `new` replaces, and the new bytes: what is left without the longest common start
/// and end.
fn changed_range(old: &str, new: &str) -> (usize, usize, String) {
    let start: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let tail: usize = old[start..]
        .chars()
        .rev()
        .zip(new[start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    (
        start,
        old.len() - tail,
        new[start..new.len() - tail].to_string(),
    )
}

fn edits(old: &[(String, String)], new: &[(String, String)]) -> Vec<Edit> {
    // Messages keep their place and their role; from the first that does not, the list is written again.
    let keep = old
        .iter()
        .zip(new)
        .take_while(|((a, _), (b, _))| a == b)
        .count();
    let mut out = vec![];
    if keep < old.len() {
        out.push(Edit::Cut { len: keep });
    }
    for (at, ((_, a), (_, b))) in old.iter().zip(new).take(keep).enumerate() {
        if a != b {
            let (start, end, text) = changed_range(a, b);
            out.push(Edit::Replace {
                at,
                start,
                end,
                text,
            });
        }
    }
    out.extend(new[keep..].iter().map(|(role, text)| Edit::Append {
        role: role.clone(),
        text: text.clone(),
    }));
    out
}

/// Writes the `request` lines of one run. A host calls [`Recorder::note`] with each body just before it sends it.
#[derive(Debug, Default)]
pub struct Recorder {
    last: Body,
    calls: u32,
}

impl Recorder {
    pub fn note(&mut self, step: u32, pruned: bool, compacted: bool, body: &Value) -> SessionItem {
        let sent = body.to_string();
        let next = Body::read(body);
        self.calls += 1;
        let mut r = Request {
            step,
            call: self.calls,
            pruned,
            compacted,
            edits: edits(&self.last.messages, &next.messages),
            settings: next
                .settings
                .iter()
                .filter(|(k, v)| self.last.settings.get(*k) != Some(v))
                .map(|(k, v)| (k.clone(), Some(v.clone())))
                .chain(
                    self.last
                        .settings
                        .keys()
                        .filter(|k| !next.settings.contains_key(*k))
                        .map(|k| (k.clone(), None)),
                )
                .collect(),
            order: (next.order != self.last.order).then_some(next.order),
            message_order: (next.message_order != self.last.message_order)
                .then_some(next.message_order),
            sha256: sha256_hex(sent.as_bytes()),
            raw: None,
        };
        let rebuilt = self.last.apply(&r).map(|()| self.last.text());
        if rebuilt.as_deref() != Ok(sent.as_str()) {
            r.raw = Some(sent);
        }
        SessionItem::Request(Box::new(r))
    }
}

/// One request, rebuilt.
#[derive(Debug, Clone, PartialEq)]
pub struct Replayed {
    pub step: u32,
    pub call: u32,
    pub pruned: bool,
    pub compacted: bool,
    /// The body, byte for byte as it was sent when `exact`.
    pub body: String,
    /// The rebuilt body has the hash that was recorded when the request was sent.
    pub exact: bool,
}

/// Every model request of a run, in the order they were sent, from the lines of its record. Fails for a record
/// that holds no requests (one written before FR-H6), one from a newer version, and one with a line missing.
pub fn replay<'a>(lines: impl IntoIterator<Item = &'a str>) -> Result<Vec<Replayed>, String> {
    let mut out: Vec<Replayed> = vec![];
    let mut body = Body::default();
    let mut version = 0;
    for line in lines.into_iter().filter(|l| !l.trim().is_empty()) {
        // A line that cannot be read is skipped as `session::reconstruct` skips it (a torn last line is expected
        // after a crash). If it was a request, the next one's number shows it.
        match serde_json::from_str::<SessionItem>(line.trim()) {
            Ok(SessionItem::Meta { version: v, .. }) => {
                if v > FORMAT_VERSION {
                    return Err(format!(
                        "the record has format {v}; this program reads up to {FORMAT_VERSION}"
                    ));
                }
                version = v;
            }
            Ok(SessionItem::Request(r)) => {
                let expected = out.len() as u32 + 1;
                if r.call != expected {
                    return Err(format!(
                        "request {expected} is missing from the record (the next one is {})",
                        r.call
                    ));
                }
                body.apply(&r)?;
                let text = r.raw.unwrap_or_else(|| body.text());
                out.push(Replayed {
                    step: r.step,
                    call: r.call,
                    pruned: r.pruned,
                    compacted: r.compacted,
                    exact: sha256_hex(text.as_bytes()) == r.sha256,
                    body: text,
                });
            }
            _ => {}
        }
    }
    if version == 0 {
        return Err("the record has no first line that names the task".into());
    }
    if out.is_empty() {
        return Err(if version < 2 {
            "the record was written before requests were recorded (format 1): it cannot be replayed"
                .into()
        } else {
            "the record holds no model request".into()
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patch::Workspace;
    use serde_json::json;

    fn body(messages: &[(&str, &str)], more: Value) -> Value {
        let mut b = json!({
            "model": "system2", "temperature": 0.7f32, "stream": true,
            "messages": messages.iter().map(|(r, c)| json!({"role": r, "content": c})).collect::<Vec<_>>(),
        });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    }

    fn meta(version: u32) -> String {
        SessionItem::Meta {
            version,
            task: "t".into(),
            files: Workspace::new(),
        }
        .to_line()
    }

    /// Record `bodies`, read the record back and compare with what was sent.
    fn round_trip(bodies: &[Value]) -> Vec<Request> {
        let mut rec = Recorder::default();
        let items: Vec<SessionItem> = bodies
            .iter()
            .enumerate()
            .map(|(i, b)| rec.note(i as u32 + 1, false, false, b))
            .collect();
        let mut lines = vec![meta(FORMAT_VERSION)];
        lines.extend(items.iter().map(SessionItem::to_line));
        let out = replay(lines.iter().map(String::as_str)).unwrap();
        assert_eq!(out.len(), bodies.len());
        for (r, b) in out.iter().zip(bodies) {
            assert!(r.exact);
            assert_eq!(r.body.as_bytes(), serde_json::to_vec(b).unwrap());
        }
        items
            .into_iter()
            .map(|i| match i {
                SessionItem::Request(r) => *r,
                _ => unreachable!(),
            })
            .collect()
    }

    #[test]
    fn appends_a_cut_range_and_a_compaction_are_recorded_as_changes() {
        let long = format!("head é {} tail", "x".repeat(4000));
        let r = round_trip(&[
            body(
                &[("system", "s"), ("user", "Task: a\u{2028}b \"q\"\n")],
                json!({"seed": 1, "grammar": "root ::= x"}),
            ),
            body(
                &[
                    ("system", "s"),
                    ("user", "Task: a\u{2028}b \"q\"\n"),
                    ("assistant", "a"),
                    ("user", &long),
                ],
                json!({"seed": 2, "grammar": "root ::= x"}),
            ),
            // The long output is pruned.
            body(
                &[
                    ("system", "s"),
                    ("user", "Task: a\u{2028}b \"q\"\n"),
                    ("assistant", "a"),
                    ("user", "head é …pruned… tail"),
                ],
                json!({"seed": 3}),
            ),
            // Compacted: one message after the system prompt.
            body(
                &[("system", "s"), ("user", "Task: a\u{2028}b, again")],
                json!({"seed": 4}),
            ),
        ]);
        assert!(r.iter().all(|r| r.raw.is_none()));
        assert_eq!(r[1].edits.len(), 2, "only the new messages");
        assert_eq!(r[1].settings.keys().collect::<Vec<_>>(), ["seed"]);
        let Edit::Replace {
            at,
            start,
            end,
            text,
        } = &r[2].edits[0]
        else {
            panic!("{:?}", r[2].edits)
        };
        assert_eq!(
            (*at, *start, text.as_str()),
            (3, "head é ".len(), "…pruned…")
        );
        assert_eq!(*end, long.len() - " tail".len());
        assert_eq!(r[2].settings["grammar"], None, "a field no longer sent");
        assert_eq!(r[3].edits[0], Edit::Cut { len: 2 });
    }

    /// Holds in a build with sorted keys and in one that keeps the order written, whichever this one is.
    #[test]
    fn a_record_written_in_either_key_order_is_rebuilt_in_it() {
        let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let first = Request {
            call: 1,
            edits: edits(&[], &[("user".into(), "x".into())]),
            settings: BTreeMap::from([("a".into(), Some("{\"z\":1,\"b\":2}".into()))]),
            order: Some(names(&["model", "messages", "a"])),
            message_order: Some(names(&["role", "content"])),
            ..Default::default()
        };
        let mut b = Body::default();
        b.settings.insert("model".into(), "\"m\"".into());
        b.apply(&first).unwrap();
        assert_eq!(
            b.text(),
            r#"{"model":"m","messages":[{"role":"user","content":"x"}],"a":{"z":1,"b":2}}"#
        );
        let sorted = Request {
            order: Some(vec![]),
            message_order: Some(vec![]),
            ..Default::default()
        };
        b.apply(&sorted).unwrap();
        assert_eq!(
            b.text(),
            r#"{"a":{"z":1,"b":2},"messages":[{"content":"x","role":"user"}],"model":"m"}"#
        );
        // The order is named once, and only where it is not the sorted one.
        let r = round_trip(&[
            body(&[("user", "x")], json!({})),
            body(&[("user", "x"), ("assistant", "y")], json!({})),
        ]);
        let kept = json!({"b": 1, "a": 1}).to_string().starts_with("{\"b\"");
        assert_eq!(r[0].order.is_some(), kept);
        assert!(r[1].order.is_none() && r[1].message_order.is_none());
        assert!(r.iter().all(|r| r.raw.is_none()));
    }

    #[test]
    fn a_body_the_edits_cannot_rebuild_is_kept_whole() {
        let odd = json!({"messages": [{"role": "user", "content": "x", "name": "n"}], "a": 1});
        let r = round_trip(&[odd, body(&[("user", "x")], json!({}))]);
        assert!(r[0].raw.is_some() && r[1].raw.is_none());
    }

    #[test]
    fn a_missing_or_changed_line_is_never_reported_as_exact() {
        let mut rec = Recorder::default();
        let long = "y".repeat(50);
        let msgs = [("system", "s"), ("user", "t"), ("assistant", long.as_str())];
        let mut lines = vec![meta(2)];
        for n in 1..=3 {
            lines.push(
                rec.note(n as u32, false, false, &body(&msgs[..n], json!({})))
                    .to_line(),
            );
        }
        let run = |l: &[String]| replay(l.iter().map(String::as_str));
        assert_eq!(run(&lines).unwrap().len(), 3);
        // A torn last line leaves the requests before it.
        let mut torn = lines.clone();
        let last = torn.last_mut().unwrap();
        last.truncate(last.len() / 2);
        assert_eq!(run(&torn).unwrap().len(), 2);
        let mut gap = lines.clone();
        gap.remove(2);
        assert!(run(&gap).unwrap_err().contains("request 2 is missing"));
        let edited: Vec<String> = lines.iter().map(|l| l.replace("yyyy", "yyyz")).collect();
        assert!(!run(&edited).unwrap()[2].exact);
        // Older and newer records say why.
        assert!(run(&[meta(1)]).unwrap_err().contains("format 1"));
        assert!(
            run(&[meta(FORMAT_VERSION + 1)])
                .unwrap_err()
                .contains("reads up to")
        );
        assert!(run(&lines[1..]).is_err());
    }

    #[test]
    fn the_changed_range_never_overlaps_or_splits_a_character() {
        for (a, b) in [
            ("aaa", "aa"),
            ("", "x"),
            ("é", "è"),
            ("abcabc", "abc"),
            ("x", ""),
        ] {
            let (s, e, t) = changed_range(a, b);
            assert_eq!(format!("{}{t}{}", &a[..s], &a[e..]), b);
        }
    }
}
