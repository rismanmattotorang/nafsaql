//! The interpreter: the three hooks of a program (spec FR-PH-02 to FR-PH-06). Pure functions; no model, no I/O.

use crate::generator::GeneratorSpec;
use crate::program::{Cond, Limits, Program};
use crate::text::{clip, Words};
use serde::Serialize;
use serde_json::Value;

/// What `route` decided for one request.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    /// Read earlier conversations.
    pub history: bool,
    pub queries: Vec<String>,
    pub top_k: usize,
    /// Characters kept of each record (0: the whole record).
    pub per_record: usize,
    /// The route rule that decided (0-based), or `None` for the neutral plan.
    pub rule: Option<usize>,
    /// The rule's label, or "neutral".
    pub name: String,
    /// The step budget ran out; the plan is the neutral one.
    pub exceeded: bool,
}

/// A retrieved record, as `keep` sees it.
#[derive(Debug, Clone, Copy)]
pub struct Record<'a> {
    pub text: &'a str,
    pub kind: &'a str,
    pub age_days: f64,
}

/// What `guidance` returned for one request.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Guidance {
    pub text: String,
    /// The guidance rules that spoke (0-based).
    pub rules: Vec<usize>,
    pub exceeded: bool,
}

struct Steps(u32);
impl Steps {
    fn take(&mut self, n: u32) -> Option<()> {
        if self.0 < n {
            self.0 = 0;
            return None;
        }
        self.0 -= n;
        Some(())
    }
}

/// What a condition is evaluated against.
struct Ctx<'a> {
    /// The request; in `keep`, the record.
    subject: &'a Words,
    subject_text: &'a str,
    gate: bool,
    /// Retrieved text and whether there is any (`guidance`).
    evidence: Option<(&'a Words, bool)>,
    /// Kind and age of the record (`keep`).
    record: Option<(&'a str, f64)>,
}

/// `None` when the step budget ran out.
fn eval(c: &Cond, x: &Ctx, steps: &mut Steps) -> Option<bool> {
    steps.take(1)?;
    Some(match c {
        Cond::Any(t) => {
            steps.take(t.len() as u32)?;
            t.iter().any(|term| x.subject.has(term))
        }
        Cond::All(t) => {
            steps.take(t.len() as u32)?;
            t.iter().all(|term| x.subject.has(term))
        }
        Cond::NoneOf(t) => {
            steps.take(t.len() as u32)?;
            !t.iter().any(|term| x.subject.has(term))
        }
        Cond::Starts(s) => x
            .subject_text
            .trim_start()
            .to_lowercase()
            .starts_with(&s.trim().to_lowercase()),
        Cond::Gate(g) => x.gate == *g,
        Cond::Always(b) => *b,
        Cond::Not(inner) => !eval(inner, x, steps)?,
        Cond::And(cs) => {
            for c in cs {
                if !eval(c, x, steps)? {
                    return Some(false);
                }
            }
            true
        }
        Cond::Or(cs) => {
            for c in cs {
                if eval(c, x, steps)? {
                    return Some(true);
                }
            }
            false
        }
        Cond::Evidence(b) => x.evidence.is_some_and(|(_, has)| has) == *b,
        Cond::EvidenceAny(t) => {
            steps.take(t.len() as u32)?;
            x.evidence
                .is_some_and(|(w, _)| t.iter().any(|term| w.has(term)))
        }
        Cond::Kind(k) => x.record.is_some_and(|(kind, _)| kind == k),
        Cond::OlderDays(d) => x.record.is_some_and(|(_, age)| age > *d),
    })
}

/// A template with `{request}` and `{model.NAME}` filled in. A list is joined by `list_join`.
fn render(tpl: &str, request: &str, p: &Program, list_join: &str) -> String {
    let mut out = String::with_capacity(tpl.len() + 32);
    let mut rest = tpl;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        let name = rest[open + 1..open + close].trim();
        if name == "request" {
            out.push_str(request);
        } else if let Some(v) = name.strip_prefix("model.").and_then(|k| p.model.get(k)) {
            match v {
                Value::String(s) => out.push_str(s),
                Value::Array(a) => out.push_str(
                    &a.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(list_join),
                ),
                other => out.push_str(&other.to_string()),
            }
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

fn neutral_plan(p: &Program, request: &str, gate: bool, g: &GeneratorSpec, lim: &Limits) -> Plan {
    let top_k = p
        .model
        .get("top_k")
        .and_then(Value::as_u64)
        .unwrap_or(u64::from(g.top_k)) as usize;
    Plan {
        history: gate,
        queries: vec![clip(request.trim(), lim.query_chars.max(2000))],
        top_k: top_k.clamp(1, lim.max_top_k),
        per_record: g.per_record as usize,
        rule: None,
        name: "neutral".into(),
        exceeded: false,
    }
}

/// The plan for one request. `gate` is the shared gate's verdict; `budget_chars` is the recall budget, the upper
/// bound of a per-record cut.
pub fn route(
    p: &Program,
    request: &str,
    gate: bool,
    g: &GeneratorSpec,
    lim: &Limits,
    budget_chars: usize,
) -> Plan {
    let w = Words::new(request);
    let ctx = Ctx {
        subject: &w,
        subject_text: request,
        gate,
        evidence: None,
        record: None,
    };
    let mut steps = Steps(lim.steps);
    let neutral = neutral_plan(p, request, gate, g, lim);
    for (i, r) in p.route.iter().enumerate() {
        match eval(&r.when, &ctx, &mut steps) {
            None => {
                return Plan {
                    exceeded: true,
                    ..neutral
                }
            }
            Some(false) => continue,
            Some(true) => {}
        }
        let max_queries = (g.max_queries as usize).clamp(1, lim.max_queries);
        let mut queries: Vec<String> = Vec::new();
        for q in &r.queries {
            // The request is searched whole (it is the person's own text); a personal query is short.
            let is_request = q.trim() == "{request}";
            // A list in a query is a set of alternatives.
            let text = render(q, request.trim(), p, " | ");
            let text = if is_request {
                clip(text.trim(), lim.query_chars.max(2000))
            } else {
                clip(text.trim(), lim.query_chars)
            };
            if !text.is_empty() && !queries.contains(&text) && queries.len() < max_queries {
                queries.push(text);
            }
        }
        if queries.is_empty() {
            queries = neutral.queries.clone();
        }
        let top_k = r
            .top_k
            .map(|k| k as usize)
            .unwrap_or(neutral.top_k)
            .clamp(1, lim.max_top_k);
        let per_record = match r
            .per_record
            .map(|n| n as usize)
            .unwrap_or(neutral.per_record)
        {
            0 => 0,
            n => n.clamp(lim.min_per_record, budget_chars.max(lim.min_per_record)),
        };
        return Plan {
            history: r.history.unwrap_or(true),
            queries,
            top_k,
            per_record,
            rule: Some(i),
            name: r.name.clone().unwrap_or_else(|| format!("rule {}", i + 1)),
            exceeded: false,
        };
    }
    neutral
}

/// Whether a retrieved record stays. A record stays when the step budget runs out (the neutral answer).
pub fn keep(p: &Program, rec: &Record, lim: &Limits) -> bool {
    if p.keep.is_empty() {
        return true;
    }
    let w = Words::new(rec.text);
    let ctx = Ctx {
        subject: &w,
        subject_text: rec.text,
        gate: false,
        evidence: None,
        record: Some((rec.kind, rec.age_days)),
    };
    let mut steps = Steps(lim.steps);
    for r in &p.keep {
        match eval(&r.when, &ctx, &mut steps) {
            None => return true,
            Some(true) if r.drop => return false,
            _ => {}
        }
    }
    true
}

/// The guidance for one request, given the text of the records that were retrieved (empty when none).
pub fn guidance(
    p: &Program,
    request: &str,
    gate: bool,
    evidence: &str,
    g: &GeneratorSpec,
    lim: &Limits,
) -> Guidance {
    let cap = (g.guidance_chars as usize).min(lim.max_guidance_chars);
    if p.guidance.is_empty() || cap == 0 {
        return Guidance::default();
    }
    let (w, ev) = (Words::new(request), Words::new(evidence));
    let ctx = Ctx {
        subject: &w,
        subject_text: request,
        gate,
        evidence: Some((&ev, !evidence.trim().is_empty())),
        record: None,
    };
    let mut steps = Steps(lim.steps);
    let mut parts: Vec<String> = Vec::new();
    let mut rules = Vec::new();
    for (i, r) in p.guidance.iter().enumerate() {
        match eval(&r.when, &ctx, &mut steps) {
            None => {
                return Guidance {
                    exceeded: true,
                    ..Default::default()
                }
            }
            Some(true) => {
                let said = render(&r.say, &clip(request.trim(), 200), p, ", ");
                let said = said.trim();
                if !said.is_empty() && !parts.iter().any(|x| x == said) {
                    parts.push(said.to_string());
                    rules.push(i);
                }
            }
            Some(false) => {}
        }
    }
    Guidance {
        text: clip(&parts.join(" "), cap),
        rules,
        exceeded: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program() -> Program {
        Program::from_json(
            r#"{"model":{"top_k":2,"avoid":["peanuts","shellfish"],"diet":"vegetarian"},
            "route":[
              {"when":{"any":["dinner","recipe","restaurant"]},"queries":["{request}","{model.diet} {model.avoid}"],"top_k":4,"per_record":300,"name":"food"},
              {"when":{"and":[{"gate":true},{"starts":"translate"}]},"history":false,"name":"restrain"},
              {"when":{"all":["birthday","sister"]},"top_k":40,"per_record":5}
            ],
            "keep":[{"when":{"all":["steak","love"]}},{"when":{"and":[{"kind":"window"},{"older_days":90}]}}],
            "guidance":[
              {"when":{"any":["dinner","recipe"]},"say":"This person is {model.diet} and avoids {model.avoid}."},
              {"when":{"evidence_any":["marathon"]},"say":"They are training for a marathon."},
              {"when":{"evidence":false},"say":"Nothing was found in earlier chats."}
            ]}"#,
        )
        .unwrap()
    }

    fn gen() -> GeneratorSpec {
        GeneratorSpec {
            max_queries: 2,
            guidance_chars: 300,
            ..GeneratorSpec::initial()
        }
    }

    #[test]
    fn the_first_matching_rule_gives_the_plan() {
        let (p, lim) = (program(), Limits::default());
        let plan = route(
            &p,
            "Any ideas for dinner tonight?",
            false,
            &gen(),
            &lim,
            1500,
        );
        assert!(plan.history);
        assert_eq!(plan.name, "food");
        assert_eq!(plan.rule, Some(0));
        assert_eq!(
            plan.queries,
            vec![
                "Any ideas for dinner tonight?",
                // A list is a set of alternatives in a query.
                "vegetarian peanuts | shellfish"
            ]
        );
        assert_eq!((plan.top_k, plan.per_record), (4, 300));
    }

    #[test]
    fn no_matching_rule_gives_the_shared_workflow() {
        let (p, lim) = (program(), Limits::default());
        for gate in [true, false] {
            let plan = route(
                &p,
                "What did I say about the budget?",
                gate,
                &gen(),
                &lim,
                1500,
            );
            assert_eq!(plan.history, gate);
            assert_eq!(plan.queries, vec!["What did I say about the budget?"]);
            // model.top_k is the person's own depth.
            assert_eq!(
                (plan.top_k, plan.rule, plan.name.as_str()),
                (2, None, "neutral")
            );
        }
        let plan = route(&Program::neutral(), "My plan?", true, &gen(), &lim, 1500);
        assert_eq!((plan.history, plan.top_k), (true, 3));
    }

    #[test]
    fn a_rule_can_withhold_history_and_the_gate_is_a_condition() {
        let (p, lim) = (program(), Limits::default());
        let plan = route(
            &p,
            "Translate my note into French",
            true,
            &gen(),
            &lim,
            1500,
        );
        assert!(!plan.history);
        assert_eq!(plan.name, "restrain");
        // The same words with the gate closed do not match the rule: the neutral plan, which reads nothing either.
        let plan = route(
            &p,
            "Translate this note into French",
            false,
            &gen(),
            &lim,
            1500,
        );
        assert_eq!((plan.history, plan.rule), (false, None));
    }

    #[test]
    fn the_host_clamps_what_a_rule_asks_for() {
        // A program that passed no validation: the interpreter still clamps.
        let (p, lim) = (program(), Limits::default());
        let plan = route(
            &p,
            "A gift for my sister's birthday",
            true,
            &gen(),
            &lim,
            1500,
        );
        assert_eq!(plan.top_k, lim.max_top_k);
        assert_eq!(plan.per_record, lim.min_per_record);
        // One query allowed by the generator: the second is not issued.
        let one = GeneratorSpec::initial();
        let plan = route(&p, "dinner?", false, &one, &lim, 1500);
        assert_eq!(plan.queries.len(), 1);
        // A per-record cut never exceeds the budget.
        let mut q = program();
        q.route[0].per_record = Some(9000);
        assert_eq!(
            route(&q, "dinner?", false, &gen(), &lim, 1500).per_record,
            1500
        );
    }

    #[test]
    fn keep_drops_what_a_rule_names_and_nothing_else() {
        let (p, lim) = (program(), Limits::default());
        let rec = |text, kind, age_days| Record {
            text,
            kind,
            age_days,
        };
        assert!(!keep(
            &p,
            &rec("Q: I love a good steak\nA: Noted.", "turn", 3.0),
            &lim
        ));
        assert!(keep(
            &p,
            &rec("Q: I love tofu\nA: Noted.", "turn", 3.0),
            &lim
        ));
        assert!(!keep(&p, &rec("old summary", "window", 120.0), &lim));
        assert!(keep(&p, &rec("old summary", "window", 30.0), &lim));
        assert!(keep(&p, &rec("old summary", "turn", 120.0), &lim));
        assert!(keep(
            &Program::neutral(),
            &rec("anything", "turn", 1.0),
            &lim
        ));
    }

    #[test]
    fn guidance_joins_the_rules_that_hold_and_is_cut() {
        let (p, lim) = (program(), Limits::default());
        let g = guidance(
            &p,
            "A recipe for dinner",
            false,
            "Q: I run\nA: ok",
            &gen(),
            &lim,
        );
        assert_eq!(
            g.text,
            "This person is vegetarian and avoids peanuts, shellfish."
        );
        assert_eq!(g.rules, vec![0]);
        let g = guidance(
            &p,
            "What should I eat?",
            true,
            "my marathon is in May",
            &gen(),
            &lim,
        );
        assert_eq!(g.text, "They are training for a marathon.");
        let g = guidance(&p, "A recipe", false, "", &gen(), &lim);
        assert_eq!(g.rules, vec![0, 2]);
        let short = GeneratorSpec {
            guidance_chars: 0,
            ..gen()
        };
        assert_eq!(
            guidance(&p, "A recipe", false, "", &short, &lim),
            Guidance::default()
        );
        let mut tight = lim.clone();
        tight.max_guidance_chars = 10;
        assert_eq!(
            guidance(&p, "A recipe", false, "x", &gen(), &tight).text,
            "This perso"
        );
    }

    #[test]
    fn running_out_of_steps_gives_the_neutral_result() {
        let p = program();
        let lim = Limits {
            steps: 2,
            ..Limits::default()
        };
        let plan = route(
            &p,
            "Any ideas for dinner tonight?",
            true,
            &gen(),
            &lim,
            1500,
        );
        assert!(plan.exceeded);
        assert_eq!((plan.history, plan.rule), (true, None));
        assert!(keep(
            &p,
            &Record {
                text: "I love steak",
                kind: "turn",
                age_days: 1.0
            },
            &lim
        ));
        let g = guidance(&p, "dinner", false, "", &gen(), &lim);
        assert!(g.exceeded && g.text.is_empty());
    }

    #[test]
    fn a_request_cannot_inject_a_placeholder() {
        let (p, lim) = (program(), Limits::default());
        let plan = route(&p, "dinner {model.avoid}", false, &gen(), &lim, 1500);
        assert_eq!(plan.queries[0], "dinner {model.avoid}");
    }
}
