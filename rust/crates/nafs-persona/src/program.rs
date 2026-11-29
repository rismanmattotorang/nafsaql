//! The program: one person's harness as data, and the host limits it must stay within (spec FR-PH-01, FR-PH-05).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The version of the program form this host runs.
pub const API: u32 = 1;

/// A condition. Exactly one key per object: `{"any": ["dinner", "recipe"]}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Cond {
    /// At least one term occurs (in the request; in `keep`, in the record).
    Any(Vec<String>),
    /// Every term occurs.
    All(Vec<String>),
    /// No term occurs.
    #[serde(rename = "none")]
    NoneOf(Vec<String>),
    /// The text begins with this (case-insensitive, leading space ignored).
    Starts(String),
    /// The shared gate's verdict for the request equals this. Not in `keep`.
    Gate(bool),
    /// Holds when true.
    Always(bool),
    Not(Box<Cond>),
    And(Vec<Cond>),
    Or(Vec<Cond>),
    /// Whether any record was retrieved. `guidance` only.
    Evidence(bool),
    /// A term occurs in the retrieved text. `guidance` only.
    EvidenceAny(Vec<String>),
    /// The record is of this kind ("turn", "window", "note"). `keep` only.
    Kind(String),
    /// The record is older than this many days. `keep` only.
    OlderDays(f64),
}

fn yes() -> bool {
    true
}
fn api() -> u32 {
    API
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteRule {
    pub when: Cond,
    /// Read earlier conversations (default) or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<bool>,
    /// Query templates; empty means the request itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queries: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_k: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_record: Option<u32>,
    /// A label shown in the reply's details; no effect on what the rule does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeepRule {
    pub when: Cond,
    #[serde(default = "yes")]
    pub drop: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuidanceRule {
    pub when: Cond,
    pub say: String,
}

/// One person's harness.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    #[serde(default = "api")]
    pub api: u32,
    /// What is known about the person, by name: a string, a number, a boolean or a list of strings.
    #[serde(default)]
    pub model: BTreeMap<String, Value>,
    #[serde(default)]
    pub route: Vec<RouteRule>,
    #[serde(default)]
    pub keep: Vec<KeepRule>,
    #[serde(default)]
    pub guidance: Vec<GuidanceRule>,
}

impl Default for Program {
    fn default() -> Self {
        Self::neutral()
    }
}

/// Which part of a program a condition stands in; it decides which conditions are allowed there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Route,
    Keep,
    Guidance,
}

/// What a program may be and do. Host values: a generator or a program cannot change them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Limits {
    pub program_chars: usize,
    pub rules: usize,
    pub nodes: usize,
    pub depth: usize,
    pub terms: usize,
    pub term_chars: usize,
    pub say_chars: usize,
    pub model_entries: usize,
    pub list_items: usize,
    pub value_chars: usize,
    /// Interpreter steps per hook call (one per condition node and one per term tested).
    pub steps: u32,
    /// Most queries in one plan, and the most characters of each.
    pub max_queries: usize,
    pub query_chars: usize,
    /// Greatest depth a plan may ask for.
    pub max_top_k: usize,
    /// Smallest per-record cut a plan may ask for.
    pub min_per_record: usize,
    /// Most characters of guidance, whatever the generator says.
    pub max_guidance_chars: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            program_chars: 12_000,
            rules: 24,
            nodes: 400,
            depth: 6,
            terms: 32,
            term_chars: 60,
            say_chars: 400,
            model_entries: 40,
            list_items: 24,
            value_chars: 400,
            steps: 20_000,
            max_queries: 3,
            query_chars: 400,
            max_top_k: 8,
            min_per_record: 120,
            max_guidance_chars: 800,
        }
    }
}

impl Cond {
    /// Nodes in this condition and its greatest depth; errors for what the scope or the limits do not allow.
    fn walk(
        &self,
        scope: Scope,
        depth: usize,
        lim: &Limits,
        nodes: &mut usize,
        errs: &mut Vec<String>,
    ) {
        *nodes += 1;
        if depth > lim.depth {
            errs.push(format!("a condition is nested deeper than {}", lim.depth));
            return;
        }
        let terms = |t: &[String], errs: &mut Vec<String>| {
            if t.is_empty() {
                errs.push("a term list is empty".into());
            }
            if t.len() > lim.terms {
                errs.push(format!(
                    "a term list has {} terms; at most {}",
                    t.len(),
                    lim.terms
                ));
            }
            for x in t {
                if x.trim().is_empty() || x.chars().count() > lim.term_chars {
                    errs.push(format!(
                        "the term \"{}\" is empty or longer than {} characters",
                        crate::text::clip(x, 40),
                        lim.term_chars
                    ));
                }
            }
        };
        match self {
            Cond::Any(t) | Cond::All(t) | Cond::NoneOf(t) => terms(t, errs),
            Cond::Starts(s) => {
                if s.trim().is_empty() || s.chars().count() > lim.term_chars {
                    errs.push("\"starts\" needs 1 to 60 characters".into());
                }
            }
            Cond::Gate(_) => {
                if scope == Scope::Keep {
                    errs.push("\"gate\" is not allowed in keep".into());
                }
            }
            Cond::Always(_) => {}
            Cond::Not(c) => c.walk(scope, depth + 1, lim, nodes, errs),
            Cond::And(cs) | Cond::Or(cs) => {
                if cs.is_empty() {
                    errs.push("\"and\" and \"or\" need at least one condition".into());
                }
                for c in cs {
                    c.walk(scope, depth + 1, lim, nodes, errs);
                }
            }
            Cond::Evidence(_) => {
                if scope != Scope::Guidance {
                    errs.push("\"evidence\" is allowed in guidance only".into());
                }
            }
            Cond::EvidenceAny(t) => {
                if scope != Scope::Guidance {
                    errs.push("\"evidence_any\" is allowed in guidance only".into());
                }
                terms(t, errs);
            }
            Cond::Kind(k) => {
                if scope != Scope::Keep {
                    errs.push("\"kind\" is allowed in keep only".into());
                }
                if !["turn", "window", "note"].contains(&k.as_str()) {
                    errs.push(format!("\"kind\" is turn, window or note, not \"{k}\""));
                }
            }
            Cond::OlderDays(d) => {
                if scope != Scope::Keep {
                    errs.push("\"older_days\" is allowed in keep only".into());
                }
                if !d.is_finite() || *d < 0.0 {
                    errs.push("\"older_days\" needs a number of days, 0 or more".into());
                }
            }
        }
    }
}

/// The placeholders of a template: `request` and `model.NAME`. `Err` names a brace that does not close.
pub fn placeholders(template: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            return Err("a \"{\" has no \"}\"".into());
        };
        out.push(rest[open + 1..open + close].trim().to_string());
        rest = &rest[open + close + 1..];
    }
    Ok(out)
}

impl Program {
    /// The program with no rules: it changes nothing (the shared workflow).
    pub fn neutral() -> Self {
        Self {
            api: API,
            model: BTreeMap::new(),
            route: vec![],
            keep: vec![],
            guidance: vec![],
        }
    }

    pub fn is_neutral(&self) -> bool {
        self.route.is_empty() && self.keep.is_empty() && self.guidance.is_empty()
    }

    /// The program as one line of JSON with sorted keys; what is stored and hashed.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| format!("the program is not valid: {e}"))
    }

    fn check_template(&self, what: &str, tpl: &str, errs: &mut Vec<String>) {
        match placeholders(tpl) {
            Err(e) => errs.push(format!("{what}: {e}")),
            Ok(ps) => {
                for p in ps {
                    let known = p == "request"
                        || p.strip_prefix("model.")
                            .is_some_and(|k| self.model.contains_key(k));
                    if !known {
                        errs.push(format!(
                            "{what}: \"{{{p}}}\" is not {{request}} or a {{model.NAME}} that the model defines"
                        ));
                    }
                }
            }
        }
    }

    /// Everything about this program that the host does not allow; empty when it may run.
    pub fn validate(&self, lim: &Limits) -> Vec<String> {
        let mut errs = Vec::new();
        if self.api != API {
            errs.push(format!("\"api\" must be {API}"));
        }
        let size = self.to_json().chars().count();
        if size > lim.program_chars {
            errs.push(format!(
                "the program has {size} characters; at most {}",
                lim.program_chars
            ));
        }
        if self.model.len() > lim.model_entries {
            errs.push(format!(
                "the model has {} entries; at most {}",
                self.model.len(),
                lim.model_entries
            ));
        }
        for (k, v) in &self.model {
            let bad_name = k.is_empty()
                || k.chars().count() > 40
                || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if bad_name {
                errs.push(format!(
                    "the model name \"{}\" must be 1 to 40 letters, digits or underscores",
                    crate::text::clip(k, 40)
                ));
            }
            let ok = match v {
                Value::String(s) => s.chars().count() <= lim.value_chars,
                Value::Number(_) | Value::Bool(_) => true,
                Value::Array(a) => {
                    a.len() <= lim.list_items
                        && a.iter().all(|x| {
                            x.as_str()
                                .is_some_and(|s| s.chars().count() <= lim.value_chars)
                        })
                }
                _ => false,
            };
            if !ok {
                errs.push(format!(
                    "model.{k} must be a string, a number, true or false, or a list of at most {} strings, each at most {} characters",
                    lim.list_items, lim.value_chars
                ));
            }
        }
        for (name, n) in [
            ("route", self.route.len()),
            ("keep", self.keep.len()),
            ("guidance", self.guidance.len()),
        ] {
            if n > lim.rules {
                errs.push(format!("{name} has {n} rules; at most {}", lim.rules));
            }
        }
        let mut nodes = 0usize;
        for (i, r) in self.route.iter().enumerate() {
            r.when.walk(Scope::Route, 1, lim, &mut nodes, &mut errs);
            if r.queries.len() > lim.max_queries {
                errs.push(format!(
                    "route rule {} has {} queries; at most {}",
                    i + 1,
                    r.queries.len(),
                    lim.max_queries
                ));
            }
            for q in &r.queries {
                if q.trim().is_empty() || q.chars().count() > lim.query_chars {
                    errs.push(format!(
                        "route rule {}: a query is empty or longer than {} characters",
                        i + 1,
                        lim.query_chars
                    ));
                }
                self.check_template(&format!("route rule {}", i + 1), q, &mut errs);
            }
            if r.top_k
                .is_some_and(|k| k == 0 || k as usize > lim.max_top_k)
            {
                errs.push(format!(
                    "route rule {}: top_k must be 1 to {}",
                    i + 1,
                    lim.max_top_k
                ));
            }
            if r.name.as_ref().is_some_and(|n| n.chars().count() > 60) {
                errs.push(format!(
                    "route rule {}: the name is longer than 60 characters",
                    i + 1
                ));
            }
        }
        for r in &self.keep {
            r.when.walk(Scope::Keep, 1, lim, &mut nodes, &mut errs);
        }
        for (i, r) in self.guidance.iter().enumerate() {
            r.when.walk(Scope::Guidance, 1, lim, &mut nodes, &mut errs);
            if r.say.trim().is_empty() || r.say.chars().count() > lim.say_chars {
                errs.push(format!(
                    "guidance rule {}: \"say\" is empty or longer than {} characters",
                    i + 1,
                    lim.say_chars
                ));
            }
            self.check_template(&format!("guidance rule {}", i + 1), &r.say, &mut errs);
        }
        if nodes > lim.nodes {
            errs.push(format!(
                "the program has {nodes} conditions; at most {}",
                lim.nodes
            ));
        }
        if self.model.get("top_k").is_some_and(|v| {
            !v.as_u64()
                .is_some_and(|k| k >= 1 && k as usize <= lim.max_top_k)
        }) {
            errs.push(format!("model.top_k must be 1 to {}", lim.max_top_k));
        }
        errs.dedup();
        errs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Program {
        Program::from_json(
            r#"{"api":1,"model":{"top_k":3,"avoid":["peanuts"],"diet":"vegetarian"},
            "route":[{"when":{"any":["dinner","recipe"]},"history":true,"queries":["{request}","vegetarian peanuts"],"top_k":4,"per_record":400}],
            "keep":[{"when":{"all":["steak","love"]},"drop":true}],
            "guidance":[{"when":{"and":[{"any":["dinner"]},{"evidence":true}]},"say":"This person is {model.diet} and avoids {model.avoid}."}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn the_spec_example_parses_and_is_valid() {
        let p = sample();
        assert_eq!(p.route.len(), 1);
        assert!(p.validate(&Limits::default()).is_empty());
        assert_eq!(Program::from_json(&p.to_json()).unwrap(), p);
    }

    #[test]
    fn the_neutral_program_is_valid_and_empty() {
        let p = Program::neutral();
        assert!(p.is_neutral());
        assert!(p.validate(&Limits::default()).is_empty());
        assert_eq!(Program::from_json("{}").unwrap(), p);
    }

    #[test]
    fn unknown_fields_and_conditions_are_refused() {
        assert!(Program::from_json(r#"{"route":[{"when":{"any":["a"]},"then":1}]}"#).is_err());
        assert!(Program::from_json(r#"{"route":[{"when":{"regex":"a.*"}}]}"#).is_err());
        assert!(Program::from_json(r#"{"route":[{"when":{"any":["a"],"all":["b"]}}]}"#).is_err());
        assert!(Program::from_json(r#"{"script":"import os"}"#).is_err());
    }

    #[test]
    fn a_condition_outside_its_scope_is_an_error() {
        let mut p = sample();
        p.route[0].when = Cond::Evidence(true);
        assert!(p.validate(&Limits::default())[0].contains("guidance only"));
        let mut p = sample();
        p.guidance[0].when = Cond::Kind("turn".into());
        assert!(p.validate(&Limits::default())[0].contains("keep only"));
        let mut p = sample();
        p.keep[0].when = Cond::Gate(true);
        assert!(p.validate(&Limits::default())[0].contains("not allowed in keep"));
    }

    #[test]
    fn limits_are_enforced() {
        let lim = Limits::default();
        let mut p = sample();
        p.route[0].top_k = Some(64);
        assert!(p.validate(&lim).iter().any(|e| e.contains("top_k")));
        let mut p = sample();
        p.route = vec![p.route[0].clone(); 25];
        assert!(p.validate(&lim).iter().any(|e| e.contains("25 rules")));
        let mut p = sample();
        p.guidance[0].say = "x".repeat(401);
        assert!(p.validate(&lim).iter().any(|e| e.contains("say")));
        let mut p = sample();
        let mut c = Cond::Always(true);
        for _ in 0..7 {
            c = Cond::Not(Box::new(c));
        }
        p.route[0].when = c;
        assert!(p.validate(&lim).iter().any(|e| e.contains("nested deeper")));
        let mut p = sample();
        p.route[0].when = Cond::Any((0..33).map(|i| format!("t{i}")).collect());
        assert!(p.validate(&lim).iter().any(|e| e.contains("33 terms")));
        let mut p = sample();
        p.model.insert("x".into(), json!({"nested": 1}));
        assert!(p.validate(&lim).iter().any(|e| e.contains("model.x")));
        let mut p = sample();
        p.model.insert("bad name".into(), json!("v"));
        assert!(p
            .validate(&lim)
            .iter()
            .any(|e| e.contains("letters, digits")));
    }

    #[test]
    fn a_template_may_only_name_the_request_and_defined_model_entries() {
        let mut p = sample();
        p.guidance[0].say = "Likes {model.music}.".into();
        assert!(p.validate(&Limits::default())[0].contains("model.music"));
        p.guidance[0].say = "Open {brace".into();
        assert!(p.validate(&Limits::default())[0].contains("no \"}\""));
        p.guidance[0].say = "{request} and {model.diet}".into();
        assert!(p.validate(&Limits::default()).is_empty());
    }

    #[test]
    fn a_program_that_is_too_large_is_refused() {
        let mut p = sample();
        for i in 0..40 {
            p.model.insert(format!("k{i}"), json!("v".repeat(400)));
        }
        assert!(p
            .validate(&Limits::default())
            .iter()
            .any(|e| e.contains("characters; at most 12000")));
    }
}
