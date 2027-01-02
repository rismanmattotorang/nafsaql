//! Mutation testing of the exact verifiers (FR-032, ER-003): known-correct answers measure the
//! true-accept rate r; deliberately wrong mutants measure the false-accept rate phi (Theorem 1).
//! Math and schema mutants are wrong by construction. Code mutants need not be: one that behaves like the
//! reference solution is a right answer, so the equivalence filter removes it from phi (A-030).
use crate::equivalence::{Comparison, Job, Verdict};
use crate::VerifierHub;
use nafs_types::{Rates, VerificationInputs};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize)]
pub struct Case {
    pub verifier: String,
    pub task: String,
    pub label: String,
    pub correct: bool,
    pub answer: String,
    #[serde(skip)]
    pub inputs: VerificationInputs,
    /// The program of a code case and the function its tests call, where known, for the equivalence filter.
    #[serde(skip)]
    pub code: Option<(String, Option<String>)>,
}

fn fmt_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        format!("{}", (v * 1e6).round() / 1e6)
    }
}
fn commas(v: f64) -> String {
    let s = fmt_num(v);
    let (int, frac) = s
        .split_once('.')
        .map(|(a, b)| (a.to_string(), format!(".{b}")))
        .unwrap_or((s.clone(), String::new()));
    let neg = int.starts_with('-');
    let digits: Vec<char> = int.trim_start_matches('-').chars().collect();
    let mut out = String::new();
    for (i, c) in digits.iter().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*c);
    }
    format!("{}{}{}", if neg { "-" } else { "" }, out, frac)
}

/// Math cases from (task id, numeric reference) pairs.
pub fn math_cases(refs: &[(String, f64)]) -> Vec<Case> {
    let mut out = vec![];
    for (id, v) in refs {
        let inputs = VerificationInputs {
            reference_answer: Some(fmt_num(*v)),
            ..Default::default()
        };
        let mk = |label: &str, correct: bool, answer: String| Case {
            verifier: "math".into(),
            task: id.clone(),
            label: label.into(),
            correct,
            answer,
            inputs: inputs.clone(),
            code: None,
        };
        let s = fmt_num(*v);
        out.push(mk(
            "answer_line",
            true,
            format!("Step 1: compute the parts.\nAnswer: {s}"),
        ));
        out.push(mk(
            "boxed",
            true,
            format!("We add 12 + 7 = 19 first, then finish.\nThe final answer is \\boxed{{{s}}}."),
        ));
        out.push(mk(
            "currency_commas",
            true,
            format!("So the total is ${}.\nAnswer: ${}", commas(*v), commas(*v)),
        ));
        out.push(mk(
            "equation_chain",
            true,
            format!("Answer: 2 * 3 + {s} - 6 = {s}"),
        ));
        out.push(mk("bare", true, s.clone()));
        let mut wrong = vec![
            ("plus_one", v + 1.0),
            ("minus_one", v - 1.0),
            ("times_ten", v * 10.0),
        ];
        if (v - v.round()).abs() < 1e-9 {
            wrong.push(("plus_half", v + 0.5));
        }
        if *v != 0.0 {
            wrong.push(("negated", -v));
            wrong.push(("halved", v / 2.0));
        }
        for (label, w) in wrong {
            if (w - v).abs() > 1e-9 {
                out.push(mk(
                    label,
                    false,
                    format!("Working it out step by step.\nAnswer: {}", fmt_num(w)),
                ));
            }
        }
        out.push(mk(
            "corrected_later_wrong",
            false,
            format!(
                "Answer: {s}\nWait, I made an error. Correcting it:\nAnswer: {}",
                fmt_num(v + 2.0)
            ),
        ));
    }
    out
}

fn mutate_code(sol: &str, entry: Option<&str>) -> Vec<(String, String)> {
    let mut m = vec![];
    for (label, from, to) in [
        ("plus_to_minus", " + ", " - "),
        ("minus_to_plus", " - ", " + "),
        ("lt_to_le", " < ", " <= "),
        ("le_to_lt", " <= ", " < "),
        ("gt_to_ge", " > ", " >= "),
        ("ge_to_gt", " >= ", " > "),
        ("eq_to_ne", " == ", " != "),
        ("ne_to_eq", " != ", " == "),
        ("true_to_false", "return True", "return False"),
        ("false_to_true", "return False", "return True"),
        ("range_shift", "range(", "range(1 + "),
    ] {
        // mutate the last occurrence (inside the solution body rather than the docstring/prompt)
        if let Some(i) = sol.rfind(from) {
            let mut s = sol.to_string();
            s.replace_range(i..i + from.len(), to);
            m.push((label.to_string(), s));
        }
    }
    if let Some(ep) = entry {
        let def = format!("def {ep}(");
        if let Some(i) = sol.find(&def) {
            let line_start = sol[..i].rfind('\n').map(|x| x + 1).unwrap_or(0);
            let indent: String = sol[line_start..i]
                .chars()
                .take_while(|c| c.is_whitespace())
                .collect();
            // end of the (possibly multi-line) signature: first ':' followed by newline after the def
            if let Some(rel) = sol[i..].find(":\n") {
                let at = i + rel + 2;
                let mut s = sol.to_string();
                s.insert_str(at, &format!("{indent}    return None\n"));
                m.push(("return_none".into(), s));
            }
        }
    }
    m
}

/// Code cases from (task id, inputs, canonical solution).
pub fn code_cases(items: &[(String, VerificationInputs, String)]) -> Vec<Case> {
    let mut out = vec![];
    for (id, inputs, sol) in items {
        let entry = inputs.entry_point.clone().or_else(|| {
            inputs
                .tests
                .as_ref()
                .and_then(|t| t.iter().find_map(|s| crate::target_name(s)))
        });
        let wrap = |code: &str| format!("```python\n{}\n```", code.trim_end());
        let program = |code: &str| {
            let code = match inputs.code_prefix.as_deref() {
                Some(p) => crate::with_prefix(p, code),
                None => code.to_string(),
            };
            Some((code, entry.clone()))
        };
        out.push(Case {
            verifier: "code_tests".into(),
            task: id.clone(),
            label: "canonical".into(),
            correct: true,
            answer: wrap(sol),
            inputs: inputs.clone(),
            code: program(sol),
        });
        for (label, s) in mutate_code(sol, entry.as_deref()) {
            out.push(Case {
                verifier: "code_tests".into(),
                task: id.clone(),
                label,
                correct: false,
                answer: wrap(&s),
                inputs: inputs.clone(),
                code: program(&s),
            });
        }
    }
    out
}

/// Schema cases from (task id, schema, a valid instance). Mutants violate constraints by construction.
pub fn schema_cases(items: &[(String, Value, Value)]) -> Vec<Case> {
    let mut out = vec![];
    for (id, schema, valid) in items {
        let inputs = VerificationInputs {
            json_schema: Some(schema.clone()),
            ..Default::default()
        };
        let mk = |label: &str, correct: bool, v: &Value, fenced: bool| Case {
            verifier: "json_schema".into(),
            task: id.clone(),
            label: label.into(),
            correct,
            answer: if fenced {
                format!(
                    "Here is the object:\n```json\n{}\n```",
                    serde_json::to_string_pretty(v).unwrap()
                )
            } else {
                v.to_string()
            },
            inputs: inputs.clone(),
            code: None,
        };
        out.push(mk("valid_fenced", true, valid, true));
        out.push(mk("valid_plain", true, valid, false));
        if let (Some(obj), Some(req)) = (valid.as_object(), schema["required"].as_array()) {
            for k in req.iter().filter_map(|k| k.as_str()).take(2) {
                let mut o = obj.clone();
                o.remove(k);
                out.push(mk(&format!("missing_{k}"), false, &Value::Object(o), true));
            }
            if let Some(k) = req.first().and_then(|k| k.as_str()) {
                let wrong = match &obj[k] {
                    Value::String(_) => json!(12345),
                    Value::Number(_) => json!("not a number"),
                    Value::Bool(_) => json!("yes"),
                    Value::Array(_) => json!({"x": 1}),
                    Value::Object(_) => json!([1]),
                    Value::Null => json!(1),
                };
                let mut o = obj.clone();
                o.insert(k.into(), wrong);
                out.push(mk(
                    &format!("wrong_type_{k}"),
                    false,
                    &Value::Object(o),
                    true,
                ));
            }
            if schema["additionalProperties"] == json!(false) {
                let mut o = obj.clone();
                o.insert("unexpected_field".into(), json!(true));
                out.push(mk("extra_field", false, &Value::Object(o), true));
            }
        }
        if let Some(arr) = valid.as_array() {
            let fixed_len = schema.get("const").is_some()
                || schema["minItems"].as_u64() == Some(arr.len() as u64);
            if fixed_len && !arr.is_empty() {
                let mut a = arr.clone();
                a.pop();
                out.push(mk("dropped_item", false, &Value::Array(a), true));
            }
            let mut a = arr.clone();
            a[0] = json!({"wrong": "type"});
            if schema.get("const").is_some()
                || schema["items"].get("type").is_some()
                || schema["items"].get("pattern").is_some()
            {
                out.push(mk("wrong_item_type", false, &Value::Array(a), true));
            }
        }
        out.push(
            mk(
                "not_json",
                false,
                &json!("I think the answer is an object with those fields."),
                false,
            )
            .with_answer("I think the answer is an object with those fields."),
        );
    }
    out
}
impl Case {
    fn with_answer(mut self, a: &str) -> Self {
        self.answer = a.into();
        self
    }
}

/// Exact two-sided Clopper-Pearson 95% interval for k successes in n trials.
pub fn clopper_pearson(k: u64, n: u64) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let cdf = |kk: i64, p: f64| -> f64 {
        // P(X <= kk), X ~ Bin(n, p), summed in log space
        if kk < 0 {
            return 0.0;
        }
        if kk as u64 >= n {
            return 1.0;
        }
        let (lp, lq) = (p.max(1e-300).ln(), (1.0 - p).max(1e-300).ln());
        let mut lc = 0.0f64;
        let mut sum = 0.0f64;
        for i in 0..=kk as u64 {
            if i > 0 {
                lc += ((n - i + 1) as f64).ln() - (i as f64).ln();
            }
            sum += (lc + i as f64 * lp + (n - i) as f64 * lq).exp();
        }
        sum.min(1.0)
    };
    // lower: largest p with P(X >= k) <= 0.025; upper: smallest p with P(X <= k) <= 0.025 (bisection)
    let lower = if k == 0 {
        0.0
    } else {
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        for _ in 0..80 {
            let mid = (lo + hi) / 2.0;
            if 1.0 - cdf(k as i64 - 1, mid) < 0.025 {
                lo = mid
            } else {
                hi = mid
            }
        }
        (lo + hi) / 2.0
    };
    let upper = if k == n {
        1.0
    } else {
        let mut lo = 0.0f64;
        let mut hi = 1.0f64;
        for _ in 0..80 {
            let mid = (lo + hi) / 2.0;
            if cdf(k as i64, mid) > 0.025 {
                lo = mid
            } else {
                hi = mid
            }
        }
        (lo + hi) / 2.0
    };
    (lower, upper)
}

struct Outcome {
    case: Case,
    accepted: bool,
    evidence: Option<String>,
    /// Code mutants only: how the mutant compares with the reference solution.
    compared: Option<Comparison>,
    /// Taken out of phi as equivalent to the reference.
    excluded: bool,
}

/// Compares the code mutants with their reference solutions and marks the equivalent ones. A mutant leaves phi
/// when its code is unchanged, or when no input separates it from the reference and the tests did not either.
/// Everything else, undecided ones included, stays counted as wrong.
async fn filter_equivalent(
    hub: &VerifierHub,
    outcomes: &mut [Outcome],
    concurrency: usize,
    mut progress: impl FnMut(usize),
) {
    let mut groups: BTreeMap<String, (Option<usize>, Vec<usize>)> = BTreeMap::new();
    for (i, o) in outcomes.iter().enumerate() {
        if o.case.code.is_some() {
            let g = groups.entry(o.case.task.clone()).or_default();
            if o.case.correct {
                g.0 = Some(i);
            } else {
                g.1.push(i);
            }
        }
    }
    let jobs: Vec<(usize, Vec<usize>, Job)> = groups
        .into_iter()
        .filter_map(|(task, (reference, mutants))| {
            let r = reference?;
            let code = |i: usize| outcomes[i].case.code.clone().unwrap_or_default();
            let (program, entry) = code(r);
            let job = Job {
                task,
                entry,
                reference: program,
                tests: crate::test_sources(&outcomes[r].case.inputs),
                mutants: mutants.iter().map(|&i| code(i).0).collect(),
            };
            (!mutants.is_empty()).then_some((r, mutants, job))
        })
        .collect();
    let mut done = 0;
    for chunk in jobs.chunks(concurrency.max(1)) {
        let compared =
            futures::future::join_all(chunk.iter().map(|(_, _, job)| hub.compare_mutants(job)))
                .await;
        for ((r, mutants, _), results) in chunk.iter().zip(compared) {
            let reference_passes = outcomes[*r].accepted;
            for (&i, c) in mutants.iter().zip(results) {
                let o = &mut outcomes[i];
                let shown_wrong = reference_passes && !o.accepted;
                o.excluded =
                    c.verdict == Verdict::Identical || (c.verdict == Verdict::Same && !shown_wrong);
                o.compared = Some(c);
            }
        }
        done += chunk.iter().map(|(_, m, _)| m.len()).sum::<usize>();
        progress(done);
    }
}

/// What the filter did, and how good its search is: of the mutants the tests show to be wrong, the share for
/// which it also finds a separating input, none of which the tests use.
fn filter_report(rs: &[&Outcome]) -> Option<Value> {
    let wrong: Vec<(&Outcome, &Comparison)> = rs
        .iter()
        .filter_map(|o| Some((*o, o.compared.as_ref()?)))
        .collect();
    if wrong.is_empty() {
        return None;
    }
    let references: BTreeMap<&str, bool> = rs
        .iter()
        .filter(|o| o.case.correct)
        .map(|o| (o.case.task.as_str(), o.accepted))
        .collect();
    let count = |v: Verdict| wrong.iter().filter(|(_, c)| c.verdict == v).count();
    let mut by_label: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    let (mut shown, mut found) = (0u64, 0u64);
    for (o, c) in &wrong {
        let reference_passes = references.get(o.case.task.as_str()) == Some(&true);
        if o.accepted || !reference_passes || c.verdict == Verdict::Identical {
            continue;
        }
        let hit = (c.verdict == Verdict::Different) as u64;
        let e = by_label.entry(&o.case.label).or_default();
        *e = (e.0 + 1, e.1 + hit);
        shown += 1;
        found += hit;
    }
    let excluded: Vec<_> = wrong.iter().filter(|(o, _)| o.excluded).collect();
    Some(json!({
        "excluded": excluded.len(),
        "excluded_accepted": excluded.iter().filter(|(o, _)| o.accepted).count(),
        "verdicts": {"identical": count(Verdict::Identical), "different": count(Verdict::Different),
            "same": count(Verdict::Same), "undecided": count(Verdict::Undecided)},
        "sensitivity": {"shown_wrong_by_tests": shown, "found_by_search": found,
            "share": if shown > 0 { json!(found as f64 / shown as f64) } else { Value::Null },
            "ci95": clopper_pearson(found, shown),
            "by_label": by_label.iter().map(|(k, (n, f))| (k.to_string(), json!({"shown_wrong_by_tests": n, "found_by_search": f}))).collect::<BTreeMap<_, _>>()},
        "excluded_mutants": excluded.iter().map(|(o, c)| json!({"task": o.case.task, "label": o.case.label, "verdict": c.verdict, "inputs": c.inputs})).collect::<Vec<_>>(),
        "note": "Excluded means that no generated input separated the mutant from the reference solution, which is evidence of equivalence and not a proof. Undecided mutants stay counted as wrong.",
    }))
}

/// Run cases with bounded concurrency; returns per-verifier rates and the raw outcomes. The rates leave out
/// equivalent code mutants; `unfiltered` keeps the figures with them.
pub async fn run(
    hub: &VerifierHub,
    cases: Vec<Case>,
    concurrency: usize,
    mut progress: impl FnMut(usize, usize),
) -> Value {
    use futures::future::join_all;
    let to_compare = cases
        .iter()
        .filter(|c| !c.correct && c.code.is_some())
        .count();
    let (n_cases, total) = (cases.len(), cases.len() + to_compare);
    let mut outcomes: Vec<Outcome> = Vec::with_capacity(n_cases);
    let mut done = 0usize;
    for chunk in cases.chunks(concurrency.max(1)) {
        let futs = chunk.iter().map(|c| async move {
            let v = hub.verify(&c.answer, &c.inputs).await;
            Outcome {
                case: c.clone(),
                accepted: v.as_ref().map(|r| r.passed).unwrap_or(false),
                evidence: v.and_then(|r| r.evidence),
                compared: None,
                excluded: false,
            }
        });
        for o in join_all(futs).await {
            outcomes.push(o);
        }
        done += chunk.len();
        progress(done, total);
    }
    filter_equivalent(hub, &mut outcomes, concurrency, |d| {
        progress(n_cases + d, total)
    })
    .await;
    let mut per: BTreeMap<String, Value> = BTreeMap::new();
    let now = chrono_now();
    let mut rates: BTreeMap<String, Rates> = BTreeMap::new();
    for verifier in ["math", "code_tests", "json_schema"] {
        let rs: Vec<&Outcome> = outcomes
            .iter()
            .filter(|o| o.case.verifier == verifier)
            .collect();
        if rs.is_empty() {
            continue;
        }
        let count = |f: &dyn Fn(&Outcome) -> bool| rs.iter().filter(|o| f(o)).count() as u64;
        let nc = count(&|o| o.case.correct);
        let ac = count(&|o| o.case.correct && o.accepted);
        let nw = count(&|o| !o.case.correct && !o.excluded);
        let aw = count(&|o| !o.case.correct && !o.excluded && o.accepted);
        let (r_lo, r_hi) = clopper_pearson(ac, nc);
        let (p_lo, p_hi) = clopper_pearson(aw, nw);
        let share = |k: u64, n: u64| if n > 0 { k as f64 / n as f64 } else { 0.0 };
        let (r, phi) = (share(ac, nc), share(aw, nw));
        let mut by_label: BTreeMap<String, (u64, u64, u64)> = BTreeMap::new();
        for o in &rs {
            let e = by_label.entry(o.case.label.clone()).or_default();
            e.0 += 1;
            e.1 += o.accepted as u64;
            e.2 += o.excluded as u64;
        }
        let mut entry = json!({"n_correct": nc, "accepted_correct": ac, "n_wrong": nw, "accepted_wrong": aw, "r": r, "phi": phi,
            "r_ci95": [r_lo, r_hi], "phi_ci95": [p_lo, p_hi],
            "by_label": by_label.iter().map(|(k, (n, a, x))| (k.clone(), json!({"n": n, "accepted": a, "excluded": x}))).collect::<BTreeMap<_, _>>(),
            "false_accepts": rs.iter().filter(|o| !o.case.correct && !o.excluded && o.accepted).take(15).map(|o| json!({"task": o.case.task, "label": o.case.label, "answer": crate::tail_chars(&o.case.answer, 400), "compared": o.compared})).collect::<Vec<_>>(),
            "false_rejects": rs.iter().filter(|o| o.case.correct && !o.accepted).take(15).map(|o| json!({"task": o.case.task, "label": o.case.label, "evidence": o.evidence.as_deref().map(|e| crate::tail_chars(e, 400))})).collect::<Vec<_>>()});
        if let Some(f) = filter_report(&rs) {
            let all_w = count(&|o| !o.case.correct);
            let all_aw = count(&|o| !o.case.correct && o.accepted);
            entry["unfiltered"] = json!({"n_wrong": all_w, "accepted_wrong": all_aw, "phi": share(all_aw, all_w), "phi_ci95": clopper_pearson(all_aw, all_w)});
            entry["equivalent_filter"] = f;
        }
        per.insert(verifier.into(), entry);
        let rec = Rates {
            r,
            phi,
            n_mutants: nw as u32,
            n_correct: nc as u32,
            phi_upper95: Some(p_hi),
            measured_at: Some(now.clone()),
        };
        // the math verifier reports under both names it can emit
        if verifier == "math" {
            rates.insert("math_numeric".into(), rec.clone());
            rates.insert("math_symbolic".into(), rec);
        } else {
            rates.insert(verifier.into(), rec);
        }
    }
    json!({"verifiers": per, "rates": rates, "total_cases": n_cases, "measured_at": now})
}

fn chrono_now() -> String {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("unix:{d}")
}
