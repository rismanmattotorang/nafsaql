//! nafs-aql: prompt and writing speed through the serving engine, as one JSON line (`benchmarks/engines/compare.py`).
//!
//!     cargo run --release -p smiley-core --example speed -- <model.gguf> [threads] [prompt] [written] [rounds]

use smiley_core::kv::KvPrec;
use smiley_core::serve::{Engine, SlotCfg};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize, d: usize| a.get(i).and_then(|x| x.parse().ok()).unwrap_or(d);
    let path = a
        .first()
        .expect("usage: speed <model.gguf> [threads] [prompt] [written] [rounds]");
    let (threads, prompt, written, rounds) = (num(1, 4), num(2, 512), num(3, 64), num(4, 3));
    let model = smiley_core::model::keep::open(std::path::Path::new(path)).expect("open model");
    model.read_ahead();
    let (mut read, mut write) = (vec![], vec![]);
    // Milliseconds of the prompt passes: weight products, output head, attention, everything else.
    let mut phases = [0.0f64; 4];
    for round in 0..rounds {
        let ctx = prompt + written + 8;
        // No prefix store: every round reads its whole prompt.
        let mut e = Engine::new(model.clone(), threads, ctx, 1, KvPrec::F16, 0);
        let ids = (0..prompt)
            .map(|i| ((i * 37 + round) % 1000 + 5) as u32)
            .collect();
        let cfg = SlotCfg {
            max_tokens: written,
            ..SlotCfg::default()
        };
        e.admit(ids, cfg).expect("admit");
        while e.active() > 0 {
            let before = e.phases_ms();
            let out = e.step();
            if e.decode_steps == 0 {
                for (i, p) in phases.iter_mut().enumerate() {
                    *p += e.phases_ms()[i] - before[i];
                }
            }
            for em in out {
                if let Some(c) = em.cost {
                    read.push(c.prefilled as f64 / c.prefill_s);
                    write.push(c.produced as f64 / c.decode_s);
                }
            }
        }
    }
    let list = |v: &[f64]| {
        v.iter()
            .map(|x| format!("{x:.2}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    println!(
        "{{\"engine\": \"nafs-aql\", \"kernels\": \"{}\", \"threads\": {threads}, \"prompt\": {prompt}, \"written\": {written}, \"read_tps\": [{}], \"write_tps\": [{}], \"read_ms\": {{\"weights\": {:.0}, \"head\": {:.0}, \"attention\": {:.0}, \"other\": {:.0}}}}}",
        smiley_core::simd_name(),
        list(&read),
        list(&write),
        phases[0] / rounds as f64,
        phases[1] / rounds as f64,
        phases[2] / rounds as f64,
        phases[3] / rounds as f64
    );
}
