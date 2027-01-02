//! Domain classification (gate feature). Verification inputs win; then the client hint; then text heuristics.
use nafs_types::{Domain, VerificationInputs};
use regex::Regex;
use std::sync::OnceLock;

pub fn classify(text: &str, hint: Option<Domain>, v: Option<&VerificationInputs>) -> Domain {
    if let Some(v) = v {
        if v.json_schema.is_some() {
            return Domain::Structured;
        }
        if v.tests.as_ref().map(|t| !t.is_empty()).unwrap_or(false) || v.test_code.is_some() {
            return Domain::Code;
        }
        // FR-090: a formal proof is mathematics (the maths caps: retries and a larger budget).
        if v.lean.is_some() {
            return Domain::Math;
        }
        if v.reference_answer
            .as_ref()
            .map(|r| !r.trim().is_empty())
            .unwrap_or(false)
        {
            return Domain::Math;
        }
    }
    if let Some(h) = hint {
        return h;
    }
    static CODE: OnceLock<Regex> = OnceLock::new();
    static MATH: OnceLock<Regex> = OnceLock::new();
    static JSON: OnceLock<Regex> = OnceLock::new();
    static FACT: OnceLock<Regex> = OnceLock::new();
    let t = text.to_lowercase();
    let code = CODE.get_or_init(|| Regex::new(r"```|\bdef \w+\(|\bfunction\b|\bpython\b|\brust\b|\bjavascript\b|\bimplement\b|\bcode\b|\bbug\b|\bcompile|\bregex\b|\bsql\b|\balgorithm\b").unwrap());
    let math = MATH.get_or_init(|| Regex::new(r"\d+\s*[-+*/x×^=]\s*\d+|\bhow (many|much)\b|\bcalculate\b|\bcompute\b|\bsolve\b|\bequation\b|\bpercent|\bprobability\b|\bintegral\b|\bderivative\b|\bsum of\b|\bminutes?\b.*\d|\d.*\bminutes?\b").unwrap());
    let json = JSON.get_or_init(|| Regex::new(r"\bjson\b|\bschema\b|\byaml\b").unwrap());
    let fact = FACT.get_or_init(|| Regex::new(r"^(who|when|where|which|what) (is|was|are|were|did)\b|\bcapital of\b|\bpopulation of\b|\bin what year\b").unwrap());
    if json.is_match(&t) {
        Domain::Structured
    } else if code.is_match(&t) {
        Domain::Code
    } else if math.is_match(&t) {
        Domain::Math
    } else if fact.is_match(t.trim()) {
        Domain::Factual
    } else {
        Domain::Open
    }
}

/// The kind of a question about a knowledge pack. "What does Rust call this?" over a book about Rust is a question
/// about the book, not a request for a program, and "how many eggs does it lay?" is read, not worked out: only a
/// question that asks for the program or the calculation itself keeps the instruction for one.
pub fn of_documents(text: &str, d: Domain) -> Domain {
    static ASKS: OnceLock<Regex> = OnceLock::new();
    static SUM: OnceLock<Regex> = OnceLock::new();
    let t = text.to_lowercase();
    let asks = ASKS.get_or_init(|| Regex::new(r"```|\bdef \w+\(|\b(write|implement|fix|debug|refactor)\b|\b(as|in|into|to) (valid )?(json|yaml)\b").unwrap());
    let sum = SUM.get_or_init(|| {
        Regex::new(r"\d+\s*[-+*/x×^=]\s*\d+|\b(calculate|compute|solve)\b").unwrap()
    });
    match d {
        Domain::Code | Domain::Structured if !asks.is_match(&t) => Domain::Open,
        Domain::Math if !sum.is_match(&t) => Domain::Open,
        d => d,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_question_about_a_pack_is_not_a_request_for_code() {
        let of = |q: &str| of_documents(q, classify(q, None, None));
        assert_eq!(
            of("What does Rust call the action of creating a reference?"),
            Domain::Open
        );
        assert_eq!(of("How many eggs does a barn owl lay?"), Domain::Open);
        assert_eq!(of("What is a JSON schema used for here?"), Domain::Open);
        assert_eq!(
            of("Write a Python function that does what section 2 says"),
            Domain::Code
        );
        assert_eq!(of("List the chapters as JSON"), Domain::Structured);
        assert_eq!(
            of("Calculate the total of the two amounts, 12 + 30"),
            Domain::Math
        );
        assert_eq!(
            of("When was Alan Turing born?"),
            classify("When was Alan Turing born?", None, None)
        );
    }

    #[test]
    fn lean_tasks_are_mathematics() {
        let v = VerificationInputs {
            lean: Some(nafs_types::LeanTask {
                statement: "theorem t : True :=\nsorry".into(),
                theorem: None,
            }),
            ..Default::default()
        };
        // Whatever the wording, a Lean task gets the maths caps, not the open-question ones.
        assert_eq!(
            classify("Tell me about patience", None, Some(&v)),
            Domain::Math
        );
    }

    #[test]
    fn heuristics() {
        assert_eq!(
            classify("Write a python function to reverse a list", None, None),
            Domain::Code
        );
        assert_eq!(
            classify("How many minutes from 3:40 pm to 6:05 pm?", None, None),
            Domain::Math
        );
        assert_eq!(
            classify("What is the capital of Indonesia?", None, None),
            Domain::Factual
        );
        assert_eq!(
            classify("Give me a JSON object for a user", None, None),
            Domain::Structured
        );
        assert_eq!(classify("Tell me about patience", None, None), Domain::Open);
    }
}
