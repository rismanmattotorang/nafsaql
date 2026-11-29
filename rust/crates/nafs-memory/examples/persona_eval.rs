//! Phase 40 diagnostic: the context-level score of one generator on a cohort (no selection).
//! cargo run --release -p nafs-memory --example persona_eval -- <cohort.json> '<generator json>'
use nafs_memory::persona::{evaluate_cohort, Cohort};
use nafs_memory::recall::RecallOpts;
use nafs_persona::select::mean;
use nafs_persona::{GeneratorSpec, Limits};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let cohort: Cohort = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let g = GeneratorSpec::from_json(&a[2]).unwrap();
    let opts = RecallOpts {
        limit: 3,
        min_score: 0.35,
        half_life_days: 30.0,
        budget_chars: 1500,
        ..Default::default()
    };
    let (e, _) = evaluate_cohort(&cohort, &g, &Limits::default(), &opts);
    let tasks: Vec<String> = e
        .tasks
        .iter()
        .map(|(k, v)| format!("{k} {:.1}", mean(v)))
        .collect();
    println!(
        "mean {:.2}; chars {:.0}; {}",
        mean(&e.users),
        e.chars,
        tasks.join(", ")
    );
}
