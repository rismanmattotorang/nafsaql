//! Equivalent-mutant filter for the code verifier's false-accept rate (A-030). A mutant that behaves like
//! the reference solution is a right answer, so accepting it is no false accept. Equivalence is undecidable
//! in general; this looks for an input on which the two differ and reports what it found, never a proof.
use crate::{sandbox, VerifierHub};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

const RUNNER: &str = include_str!("equivalence.py");

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The mutation changed no code (it hit a comment or a docstring).
    Identical,
    /// A generated input separates the mutant from the reference.
    Different,
    /// No generated input separates them: presumed equivalent.
    Same,
    /// Too few inputs could be compared, or the run stopped. Such a mutant stays counted as wrong.
    #[default]
    Undecided,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Comparison {
    pub verdict: Verdict,
    /// Inputs compared, up to the first difference.
    #[serde(default)]
    pub inputs: u32,
    /// The separating input, with both results.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub got: Option<String>,
}

/// One reference solution with its mutants.
#[derive(Debug, Clone)]
pub struct Job {
    pub task: String,
    /// The function under test; None looks for the reference's function that the tests name.
    pub entry: Option<String>,
    pub reference: String,
    /// Test sources, run on the reference only, to learn what its inputs look like.
    pub tests: Vec<String>,
    pub mutants: Vec<String>,
}

impl VerifierHub {
    /// Compares every mutant with the reference on generated inputs, in the sandbox. One result per mutant,
    /// in order. A mutant that brings the run down is undecided, and the run goes on with the next one.
    pub async fn compare_mutants(&self, job: &Job) -> Vec<Comparison> {
        let mut limits = self.limits.clone();
        limits.cpu_time_s = limits.cpu_time_s.max(30);
        limits.wall_clock_s = limits.wall_clock_s.max(90);
        limits.memory_mb = limits.memory_mb.max(1024);
        limits.max_output_bytes = limits.max_output_bytes.max(256 << 10);
        let mut out = vec![Comparison::default(); job.mutants.len()];
        let mut pending: Vec<usize> = (0..job.mutants.len()).collect();
        while !pending.is_empty() {
            let nonce = format!("NAFS-EQ-{}", uuid::Uuid::new_v4().simple());
            let mutants: Vec<_> = pending
                .iter()
                .map(|&i| json!({"id": i, "code": job.mutants[i]}))
                .collect();
            let input = json!({"task": job.task, "entry": job.entry, "reference": job.reference,
                "tests": job.tests, "mutants": mutants})
            .to_string();
            let Ok(run) = sandbox::run(
                &[("compare.py", RUNNER), ("job.json", &input)],
                "compare.py",
                Some(&format!("{nonce}\n")),
                &limits.python,
                &limits,
            )
            .await
            else {
                break;
            };
            let rows = parse(&run.stdout, &nonce);
            // The run goes on without the mutant that stopped it. With none to blame, either all are judged or
            // the reference itself could not be run, which no retry changes.
            let stopped_by_a_mutant = rows.values().any(|c| c.is_none());
            pending.retain(|i| !rows.contains_key(i));
            for (i, c) in rows {
                if let (Some(slot), Some(c)) = (out.get_mut(i), c) {
                    *slot = c;
                }
            }
            if !stopped_by_a_mutant {
                break;
            }
        }
        out
    }
}

/// Result lines by mutant; None for a mutant that was started and never judged.
fn parse(stdout: &str, nonce: &str) -> BTreeMap<usize, Option<Comparison>> {
    #[derive(Deserialize)]
    struct Row {
        id: usize,
        #[serde(flatten)]
        rest: serde_json::Value,
    }
    let mut rows = BTreeMap::new();
    for line in stdout.lines() {
        let Some(r) = line
            .trim()
            .strip_prefix(nonce)
            .and_then(|l| serde_json::from_str::<Row>(l.trim()).ok())
        else {
            continue;
        };
        // "started" is no verdict, so it reads as None and the real row replaces it.
        rows.insert(r.id, serde_json::from_value::<Comparison>(r.rest).ok());
    }
    rows
}
