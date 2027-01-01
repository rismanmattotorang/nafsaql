//! Phase 40: select the personal-harness generator on TRAIN users and measure it on held-out TEST users, with no
//! model (context-level scores; spec FR-PH-30 to FR-PH-33).
//!
//! cargo run --release -p nafs-memory --example persona_select -- \
//!     --train benchmarks/persona_phase40/cohort_train.json --test benchmarks/persona_phase40/cohort_test.json \
//!     --out benchmarks/persona_phase40 --generator-file config/persona_generator.json
use nafs_memory::persona::{assemble, episodes_of, evaluate_cohort, Cohort};
use nafs_memory::recall::{should_recall, RecallOpts};
use nafs_persona::construct::rules;
use nafs_persona::generator::{Guide, Pack};
use nafs_persona::select::{mean, search, task_gate, Eval, Gate};
use nafs_persona::{check, digest, GeneratorSpec, Limits, Program};
use serde_json::{json, Value};
use std::time::Instant;

fn arg(name: &str, default: &str) -> String {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
        .unwrap_or_else(|| default.to_string())
}

fn load(path: &str) -> Cohort {
    serde_json::from_str(&std::fs::read_to_string(path).expect("cohort file")).expect("cohort json")
}

fn summary(e: &Eval) -> Value {
    json!({
        "mean": round(mean(&e.users)),
        "tasks": e.tasks.iter().map(|(k, v)| (k.clone(), json!(round(mean(v))))).collect::<serde_json::Map<_, _>>(),
        "chars_per_request": round(e.chars),
    })
}

fn round(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// Paired difference of user means with its standard error and the users better, worse and equal.
fn paired(a: &Eval, b: &Eval) -> Value {
    let d: Vec<f64> = a
        .users
        .iter()
        .filter_map(|(u, x)| b.users.get(u).map(|y| x - y))
        .collect();
    let n = d.len() as f64;
    let m = d.iter().sum::<f64>() / n.max(1.0);
    let var = d.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (n - 1.0).max(1.0);
    json!({
        "mean_delta": round(m),
        "se": round((var / n.max(1.0)).sqrt()),
        "better": d.iter().filter(|x| **x > 1e-9).count(),
        "worse": d.iter().filter(|x| **x < -1e-9).count(),
        "equal": d.iter().filter(|x| x.abs() <= 1e-9).count(),
    })
}

/// The selected generator with one mechanism set back to its initial value.
fn without(g: &GeneratorSpec, what: &str) -> GeneratorSpec {
    let i = GeneratorSpec::initial();
    let mut x = g.clone();
    match what {
        "open_on_topic" => x.open_on_topic = i.open_on_topic,
        "open_on_ask" => x.open_on_ask = i.open_on_ask,
        "restrain" => x.restrain = i.restrain,
        "expand_queries" => x.expand_queries = i.expand_queries,
        "stale_filter" => x.stale_filter = i.stale_filter,
        "forget_filter" => x.forget_filter = i.forget_filter,
        "guide" => x.guide = Guide::None,
        "pack" => x.pack = Pack::Sequential,
        "per_record" => x.per_record = i.per_record,
        "context_terms" => x.context_terms = i.context_terms,
        "max_queries" => x.max_queries = i.max_queries,
        "top_k" => x.top_k = i.top_k,
        "guidance_chars" => x.guidance_chars = i.guidance_chars,
        _ => {}
    }
    x
}

fn main() {
    let train = load(&arg(
        "--train",
        "benchmarks/persona_phase40/cohort_train.json",
    ));
    let test = load(&arg(
        "--test",
        "benchmarks/persona_phase40/cohort_test.json",
    ));
    let out = arg("--out", "benchmarks/persona_phase40");
    let rounds: usize = arg("--rounds", "10").parse().unwrap_or(10);
    let seed: u64 = arg("--seed", "40").parse().unwrap_or(40);
    let gen_file = arg("--generator-file", "");
    let lim = Limits::default();
    // The shipped `[recall]` values.
    let opts = RecallOpts {
        limit: 3,
        min_score: 0.35,
        half_life_days: 30.0,
        budget_chars: 1500,
        ..Default::default()
    };
    std::fs::create_dir_all(format!("{out}/train")).ok();
    std::fs::create_dir_all(format!("{out}/test")).ok();

    // Selection on TRAIN: the paper's rule (strictly higher equal-user mean; a tie keeps the incumbent), and with
    // the group and task gates for comparison.
    let mut calls = 0usize;
    let t0 = Instant::now();
    let mut eval_train = |g: &GeneratorSpec| {
        calls += 1;
        evaluate_cohort(&train, g, &lim, &opts).0
    };
    let s_mean = search(
        GeneratorSpec::initial(),
        &mut eval_train,
        rounds,
        Gate::Mean,
        seed,
    );
    let mut eval_train2 = |g: &GeneratorSpec| evaluate_cohort(&train, g, &lim, &opts).0;
    let s_groups = search(
        GeneratorSpec::initial(),
        &mut eval_train2,
        rounds,
        Gate::Groups,
        seed,
    );
    let search_s = t0.elapsed().as_secs_f64();
    let selected = s_mean.selected.clone();
    std::fs::write(
        format!("{out}/train/selection.json"),
        serde_json::to_string_pretty(&json!({
            "rule": "candidate adopted when its TRAIN equal-user mean is strictly higher; ties keep the incumbent (HyperHarness eq. 5)",
            "evaluations": calls,
            "seconds": round(search_s),
            "mean_gate": s_mean,
            "groups_gate": s_groups,
        }))
        .unwrap(),
    )
    .unwrap();

    // TEST: initial, selected (mean gate), selected (group gate), and leave-one-out ablations.
    let (init_test, init_rows) = evaluate_cohort(&test, &GeneratorSpec::initial(), &lim, &opts);
    let (sel_test, sel_rows) = evaluate_cohort(&test, &selected, &lim, &opts);
    let (grp_test, _) = evaluate_cohort(&test, &s_groups.selected, &lim, &opts);
    let hard_path = arg("--hard", "");
    let hard = (!hard_path.is_empty()).then(|| {
        let h = load(&hard_path);
        let (i, ir) = evaluate_cohort(&h, &GeneratorSpec::initial(), &lim, &opts);
        let (s, sr) = evaluate_cohort(&h, &selected, &lim, &opts);
        (
            json!({"initial": summary(&i), "selected": summary(&s), "selected_vs_initial": paired(&s, &i)}),
            json!({"initial": ir, "selected": sr}),
            (mean(&i.users), mean(&s.users)),
        )
    });
    let (init_train, _) = evaluate_cohort(&train, &GeneratorSpec::initial(), &lim, &opts);
    let (sel_train, _) = evaluate_cohort(&train, &selected, &lim, &opts);
    let mut ablations = serde_json::Map::new();
    for what in [
        "open_on_topic",
        "open_on_ask",
        "restrain",
        "expand_queries",
        "stale_filter",
        "forget_filter",
        "guide",
        "pack",
        "per_record",
        "context_terms",
        "max_queries",
    ] {
        let g = without(&selected, what);
        if g == selected {
            continue;
        }
        let (e, _) = evaluate_cohort(&test, &g, &lim, &opts);
        let mut v = summary(&e);
        v["delta_vs_selected"] = paired(&e, &sel_test);
        ablations.insert(what.to_string(), v);
    }
    std::fs::write(
        format!("{out}/test/eval.json"),
        serde_json::to_string_pretty(&json!({
            "train": {"initial": summary(&init_train), "selected": summary(&sel_train)},
            "test": {
                "initial": summary(&init_test),
                "selected": summary(&sel_test),
                "selected_with_group_gate": summary(&grp_test),
                "selected_vs_initial": paired(&sel_test, &init_test),
                "task_gate_vs_initial": task_gate(&sel_test, &init_test),
            },
            "hard": hard.as_ref().map(|h| h.0.clone()),
            "ablations_on_test": ablations,
            "generators": {"initial": GeneratorSpec::initial(), "selected": selected, "selected_with_group_gate": s_groups.selected},
        }))
        .unwrap(),
    )
    .unwrap();
    if let Some(h) = &hard {
        std::fs::write(
            format!("{out}/test/requests_hard.json"),
            serde_json::to_string_pretty(&h.1).unwrap(),
        )
        .unwrap();
        println!("HARD  mean {:.2} -> {:.2}", h.2 .0, h.2 .1);
    }
    std::fs::write(
        format!("{out}/test/requests.json"),
        serde_json::to_string_pretty(&json!({"initial": init_rows, "selected": sel_rows})).unwrap(),
    )
    .unwrap();

    // Cost on TEST: one construction per user (digest, rules, check) and one assembly per request, both arms.
    let now = nafs_types::now_utc();
    let (mut build_ms, mut shared_us, mut personal_us, mut personal_ok, mut checked) =
        (vec![], vec![], vec![], 0usize, 0usize);
    let mut statements = 0usize;
    for u in &test.users {
        let t = Instant::now();
        let d = digest(&u.history);
        let p = rules(&d, &selected, &lim);
        let rep = check(&p, &u.history, &d, &selected, &lim, opts.budget_chars);
        build_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        statements += d.statements.len();
        checked += 1;
        if rep.ok && rep.personal {
            personal_ok += 1;
        }
        let p = if rep.ok { p } else { Program::neutral() };
        let eps = episodes_of(&u.history, now);
        for r in &u.requests {
            let gate = should_recall(&r.text, false);
            for _ in 0..5 {
                let t = Instant::now();
                let _ = assemble(
                    &eps,
                    &Program::neutral(),
                    &GeneratorSpec::initial(),
                    &lim,
                    &r.text,
                    gate,
                    None,
                    &opts,
                    now,
                );
                shared_us.push(t.elapsed().as_secs_f64() * 1e6);
                let t = Instant::now();
                let _ = assemble(&eps, &p, &selected, &lim, &r.text, gate, None, &opts, now);
                personal_us.push(t.elapsed().as_secs_f64() * 1e6);
            }
        }
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2]
    };
    let p95 = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[(v.len() * 95 / 100).min(v.len() - 1)]
    };
    let timing = json!({
        "users": checked,
        "programs_accepted_personal": personal_ok,
        "statements_read": statements,
        "build_ms_median": round(median(&mut build_ms)),
        "build_ms_p95": round(p95(&mut build_ms)),
        "assemble_us_median": {"shared": round(median(&mut shared_us)), "personal": round(median(&mut personal_us))},
        "assemble_us_p95": {"shared": round(p95(&mut shared_us)), "personal": round(p95(&mut personal_us))},
        "note": "release build, one core, reference machine; measured while other work shared the host",
    });
    std::fs::write(
        format!("{out}/test/timing.json"),
        serde_json::to_string_pretty(&timing).unwrap(),
    )
    .unwrap();

    if !gen_file.is_empty() {
        std::fs::write(
            &gen_file,
            serde_json::to_string_pretty(&json!({
                "generator": selected,
                "hash": selected.hash(),
                "selected_round": s_mean.selected_round,
                "initial_hash": GeneratorSpec::initial().hash(),
                "selection": "benchmarks/persona_phase40/train/selection.json",
                "train_mean": round(s_mean.selected_mean),
                "train_initial_mean": round(s_mean.initial_mean),
            }))
            .unwrap()
                + "\n",
        )
        .unwrap();
    }
    println!(
        "TRAIN mean {:.2} -> {:.2} (round {}), group gate -> {:.2} (round {})",
        s_mean.initial_mean,
        s_mean.selected_mean,
        s_mean.selected_round,
        s_groups.selected_mean,
        s_groups.selected_round
    );
    println!(
        "TEST  mean {:.2} -> {:.2}; chars/request {:.0} -> {:.0}",
        mean(&init_test.users),
        mean(&sel_test.users),
        init_test.chars,
        sel_test.chars
    );
    for (k, v) in &sel_test.tasks {
        println!(
            "  {k:10} {:6.2} -> {:6.2}",
            mean(&init_test.tasks[k]),
            mean(v)
        );
    }
    println!("selected: {}", selected.to_json());
    println!("timing: {timing}");
    println!("evaluations: {calls}, {search_s:.1} s");
}
