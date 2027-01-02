//! Measures the exact verifiers' (r, phi) without a running stack or a model (FR-032, ER-003):
//! `cargo run --release -p nafs-eval --example verifier_rates -- OUT.json [ITEMS] [DATASET,...]`, from the repository root.
//! It writes the report only; the published rates of an installation come from `POST /v1/verifiers/runs`.
use nafs_eval::rates::{exact_cases, RatesRequest};
use nafs_verify::{mutation, SandboxLimits, VerifierHub};
use serde_json::json;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args
        .first()
        .ok_or_else(|| anyhow::anyhow!("usage: verifier_rates OUT.json [ITEMS] [DATASET,...]"))?;
    let mut req: RatesRequest = serde_json::from_value(json!({}))?;
    if let Some(n) = args.get(1) {
        req.items_per_dataset = n.parse()?;
    }
    if let Some(d) = args.get(2) {
        req.code_datasets = d.split(',').map(String::from).collect();
    }
    req.concurrency = 2;
    let limits = SandboxLimits {
        cpu_time_s: 20,
        wall_clock_s: 60,
        memory_mb: 1024,
        ..Default::default()
    };
    let hub = VerifierHub::new(limits, 1e-6);
    let cases = exact_cases("data/bench", &req)?;
    let mut report = mutation::run(&hub, cases, req.concurrency, |d, t| eprint!("\r{d}/{t}")).await;
    eprintln!();
    report["request"] = json!(req);
    std::fs::write(out, serde_json::to_string_pretty(&report)? + "\n")?;
    for (k, v) in report["verifiers"].as_object().into_iter().flatten() {
        println!(
            "{k}: r {} phi {} {} unfiltered {}",
            v["r"], v["phi"], v["phi_ci95"], v["unfiltered"]
        );
    }
    Ok(())
}
