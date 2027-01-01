//! Phase 40 diagnostic: what a generator assembles for each request of the first users of a cohort.
//! cargo run --release -p nafs-memory --example persona_probe -- <cohort.json> <users> '<generator json>'
use nafs_memory::persona::{assemble, context_right, episodes_of, Cohort};
use nafs_memory::recall::{should_recall, RecallOpts};
use nafs_persona::construct::rules;
use nafs_persona::{check, digest, GeneratorSpec, Limits, Program};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let cohort: Cohort = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let n: usize = a.get(2).and_then(|x| x.parse().ok()).unwrap_or(1);
    let g: GeneratorSpec = a
        .get(3)
        .map(|j| GeneratorSpec::from_json(j).unwrap())
        .unwrap_or_else(GeneratorSpec::selected);
    let lim = Limits::default();
    let opts = RecallOpts {
        limit: 3,
        min_score: 0.35,
        half_life_days: 30.0,
        budget_chars: 1500,
        ..Default::default()
    };
    let now = nafs_types::now_utc();
    for u in cohort.users.iter().take(n) {
        let d = digest(&u.history);
        let p = rules(&d, &g, &lim);
        let rep = check(&p, &u.history, &d, &g, &lim, 1500);
        println!("=== {} check ok={} errors={:?}", u.id, rep.ok, rep.errors);
        for s in &d.statements {
            println!(
                "  stmt {:?} cur={} {:?} subj={:?} ctx={:?}",
                s.class,
                s.current(),
                s.text,
                s.subject,
                s.context
            );
        }
        let p = if rep.ok { p } else { Program::neutral() };
        println!("  program: {}", p.to_json());
        let eps = episodes_of(&u.history, now);
        for r in &u.requests {
            let gate = should_recall(&r.text, false);
            let x = assemble(&eps, &p, &g, &lim, &r.text, gate, None, &opts, now);
            println!(
                "--- [{}] {} gate={} right={} rule={} q={:?} dropped={}",
                r.kind,
                r.text,
                gate,
                context_right(r, &x),
                x.plan.name,
                x.plan.queries,
                x.dropped
            );
            for i in &x.items {
                println!("     rec: {}", i.text.replace('\n', " | "));
            }
            if !x.guidance.text.is_empty() {
                println!("     guide: {}", x.guidance.text);
            }
        }
    }
}
