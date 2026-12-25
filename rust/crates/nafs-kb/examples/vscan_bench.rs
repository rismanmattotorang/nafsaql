//! Speed and recall of the vector scans (Phase 47, FR-481 to FR-484): the scan `vcache` used until now against the
//! heap scan, the scan split over threads, and the two-pass searches over byte and bit codes.
//!
//!     cargo run --release -p nafs-kb --example vscan_bench -- --n 10000,100000 --dims 1024 --rounds 7 \
//!         [--real data/runtime/kb_eval_pvec.json --queries data/runtime/kb_eval_qvec.json] [--out file.json]
//!
//! Methods run interleaved: in every round each method answers the same queries, and the order of the methods
//! rotates from round to round, so a burst of load from another job falls on all of them. The load average is
//! recorded with every round. A method "wins every round" when its median time is below the baseline's in each one.
//!
//! Synthetic vectors are clustered (a centre plus noise), not uniform: uniform random vectors in 1,024 dimensions are
//! all nearly orthogonal, which no embedding model produces and which makes every approximate method look worse than
//! it is. `--real` takes vectors of real passages (a JSON map of text to vector) and, when `--n` asks for more than
//! there are, fills up with normalised mixtures of two real vectors, which keeps the real distribution's shape.

use std::collections::HashMap;
use std::time::Instant;

use nafs_kb::vcache::dot;
use nafs_kb::vscan::{scan_f32, search_bits, search_i8, Bits, Codes};
use serde_json::{json, Value};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// Roughly normal: the sum of four uniforms.
    fn gauss(&mut self) -> f32 {
        let x = self.next();
        let u = |s: u32| ((x >> s) & 0xffff) as f32 / 65535.0 - 0.5;
        (u(0) + u(16) + u(32) + u(48)) * 1.732
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn normalise(v: &mut [f32]) {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        v.iter_mut().for_each(|x| *x /= n);
    }
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn load_avg() -> String {
    std::process::Command::new("uptime")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| {
            s.rsplit("load averages:")
                .next()
                .map(|x| x.trim().to_string())
        })
        .unwrap_or_default()
}

fn read_vectors(path: &str, dims: usize) -> Vec<Vec<f32>> {
    let map: HashMap<String, Vec<f32>> = std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mut rows: Vec<(String, Vec<f32>)> = map.into_iter().filter(|x| x.1.len() == dims).collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows.into_iter()
        .map(|(_, mut v)| {
            normalise(&mut v);
            v
        })
        .collect()
}

/// The scan as `vcache::Loaded::top` did it before Phase 47: a score for every row, a selection, a sort.
fn baseline(data: &[f32], dims: usize, q: &[f32], k: usize) -> Vec<(u32, f32)> {
    let mut scored: Vec<(f32, usize)> = data
        .chunks_exact(dims)
        .enumerate()
        .map(|(i, row)| (dot(row, q), i))
        .collect();
    let k = k.min(scored.len());
    if k < scored.len() {
        scored.select_nth_unstable_by(k, |a, b| b.0.total_cmp(&a.0));
        scored.truncate(k);
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().map(|(s, i)| (i as u32, s)).collect()
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

type Method<'a> = (String, Box<dyn Fn(&[f32]) -> Vec<(u32, f32)> + 'a>);

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dims: usize = arg(&args, "--dims")
        .and_then(|x| x.parse().ok())
        .unwrap_or(1024);
    let sizes: Vec<usize> = arg(&args, "--n")
        .unwrap_or_else(|| "10000,100000".into())
        .split(',')
        .filter_map(|x| x.parse().ok())
        .collect();
    let rounds: usize = arg(&args, "--rounds")
        .and_then(|x| x.parse().ok())
        .unwrap_or(7);
    let nq: usize = arg(&args, "--nq")
        .and_then(|x| x.parse().ok())
        .unwrap_or(20);
    let k: usize = arg(&args, "--k").and_then(|x| x.parse().ok()).unwrap_or(10);
    let real = arg(&args, "--real").map(|p| read_vectors(&p, dims));
    let real_q = arg(&args, "--queries").map(|p| read_vectors(&p, dims));
    let mut report = Vec::new();

    for &n in &sizes {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ n as u64);
        let tg = Instant::now();
        let mut data = vec![0f32; n * dims];
        let source = match &real {
            Some(r) if !r.is_empty() => {
                for (i, row) in data.chunks_exact_mut(dims).enumerate() {
                    if i < r.len() {
                        row.copy_from_slice(&r[i]);
                    } else {
                        let (a, b) = (&r[rng.below(r.len())], &r[rng.below(r.len())]);
                        let t = 0.2 + 0.6 * (rng.next() % 1000) as f32 / 1000.0;
                        for d in 0..dims {
                            row[d] = t * a[d] + (1.0 - t) * b[d];
                        }
                        normalise(row);
                    }
                }
                format!(
                    "{} real passage vectors, the rest mixtures of two of them",
                    r.len().min(n)
                )
            }
            _ => {
                let centres = ((n as f64).sqrt() as usize).clamp(8, 2000);
                let cs: Vec<f32> = (0..centres * dims).map(|_| rng.gauss()).collect();
                for row in data.chunks_exact_mut(dims) {
                    let c = rng.below(centres);
                    for d in 0..dims {
                        row[d] = cs[c * dims + d] + 0.6 * rng.gauss();
                    }
                    normalise(row);
                }
                format!("synthetic, {centres} clusters, noise 0.6")
            }
        };
        let queries: Vec<Vec<f32>> = (0..nq)
            .map(|i| match &real_q {
                Some(q) if !q.is_empty() => q[(i * 7919) % q.len()].clone(),
                _ => {
                    // A noisy copy of a row: a query with real neighbours.
                    let r = rng.below(n);
                    let mut v: Vec<f32> = data[r * dims..(r + 1) * dims]
                        .iter()
                        .map(|x| x + 0.5 * rng.gauss() / (dims as f32).sqrt())
                        .collect();
                    normalise(&mut v);
                    v
                }
            })
            .collect();
        let gen_s = tg.elapsed().as_secs_f64();
        let tc = Instant::now();
        let codes = Codes::build(&data, dims);
        let codes_s = tc.elapsed().as_secs_f64();
        let tb = Instant::now();
        let bits = Bits::build(&data, dims);
        let bits_s = tb.elapsed().as_secs_f64();
        println!(
            "\nn = {n}, dims = {dims} ({source}); f32 {} MB, bytes {} MB (built in {codes_s:.2} s), bits {} MB ({bits_s:.2} s); made in {gen_s:.1} s",
            data.len() * 4 / 1_048_576,
            codes.bytes() / 1_048_576,
            bits.bytes() / 1_048_576
        );
        let (data, codes, bits) = (&data, &codes, &bits);
        let mut methods: Vec<Method> = vec![
            (
                "f32 exact, score array + select (before)".into(),
                Box::new(move |q| baseline(data, dims, q, k)),
            ),
            (
                "f32 exact, heap, 1 thread".into(),
                Box::new(move |q| scan_f32(data, dims, q, k, 1)),
            ),
            (
                "f32 exact, heap, 2 threads".into(),
                Box::new(move |q| scan_f32(data, dims, q, k, 2)),
            ),
            (
                "f32 exact, heap, 4 threads".into(),
                Box::new(move |q| scan_f32(data, dims, q, k, 4)),
            ),
        ];
        for (over, threads) in [(4usize, 1usize), (10, 1), (10, 2), (10, 4)] {
            methods.push((
                format!("bytes x{over} then exact, {threads} thread(s)"),
                Box::new(move |q| search_i8(data, codes, q, k, over, threads)),
            ));
        }
        for (over, threads) in [(10usize, 1usize), (40, 1), (100, 1), (40, 4)] {
            methods.push((
                format!("bits x{over} then exact, {threads} thread(s)"),
                Box::new(move |q| search_bits(data, bits, q, k, over, threads)),
            ));
        }
        // Truth, and each method's recall (the same in every round: the methods are deterministic).
        let truth: Vec<Vec<(u32, f32)>> =
            queries.iter().map(|q| baseline(data, dims, q, k)).collect();
        let mut recall = vec![0f64; methods.len()];
        let mut same_order = vec![true; methods.len()];
        for (m, (_, f)) in methods.iter().enumerate() {
            for (q, t) in queries.iter().zip(&truth) {
                let got = f(q);
                // Rows whose score ties the k-th are interchangeable: compare by score, not by row number.
                let floor = t.last().map_or(f32::NEG_INFINITY, |x| x.1);
                recall[m] +=
                    got.iter().filter(|g| g.1 >= floor).count() as f64 / t.len().max(1) as f64;
                same_order[m] &= got.len() == t.len()
                    && got
                        .iter()
                        .zip(t)
                        .all(|(g, w)| g.1.to_bits() == w.1.to_bits());
            }
            recall[m] /= queries.len() as f64;
        }
        let mut times: Vec<Vec<f64>> = vec![Vec::new(); methods.len()];
        let mut loads = Vec::new();
        for round in 0..rounds {
            loads.push(load_avg());
            let mut round_ms = vec![0f64; methods.len()];
            for step in 0..methods.len() {
                let m = (step + round) % methods.len();
                let mut per: Vec<f64> = queries
                    .iter()
                    .map(|q| {
                        let t = Instant::now();
                        std::hint::black_box((methods[m].1)(q));
                        t.elapsed().as_secs_f64() * 1e3
                    })
                    .collect();
                round_ms[m] = median(&mut per);
            }
            for (m, t) in round_ms.into_iter().enumerate() {
                times[m].push(t);
            }
        }
        let base_rounds = times[0].clone();
        let mut rows = Vec::new();
        for (m, (name, _)) in methods.iter().enumerate() {
            let wins = times[m].iter().zip(&base_rounds).all(|(a, b)| a < b);
            let ratios: Vec<f64> = times[m]
                .iter()
                .zip(&base_rounds)
                .map(|(a, b)| b / a)
                .collect();
            let med = median(&mut times[m].clone());
            let ratio = median(&mut ratios.clone());
            let worst = ratios.iter().cloned().fold(f64::INFINITY, f64::min);
            println!(
                "  {name:<44} median {med:>9.3} ms  x{ratio:>5.2} (worst round x{worst:.2}){}  recall@{k} {:.4}{}",
                if m > 0 && wins { "  wins every round" } else { "" },
                recall[m],
                if same_order[m] { "  identical to exact" } else { "" }
            );
            rows.push(json!({
                "method": name, "median_ms": med, "rounds_ms": times[m], "speedup_median": ratio,
                "speedup_worst_round": worst, "wins_every_round": m > 0 && wins,
                "recall_at_k": recall[m], "identical_to_exact": same_order[m],
            }));
        }
        println!("  load per round: {}", loads.join(" | "));
        report.push(json!({
            "n": n, "dims": dims, "k": k, "queries": queries.len(), "rounds": rounds, "source": source,
            "f32_mb": data.len() * 4 / 1_048_576, "bytes_mb": codes.bytes() / 1_048_576,
            "bits_mb": bits.bytes() / 1_048_576, "build_bytes_s": codes_s, "build_bits_s": bits_s,
            "load_per_round": loads, "methods": rows,
        }));
    }
    if let Some(out) = arg(&args, "--out") {
        let v: Value =
            json!({ "machine": "Intel i3-8100, 4 cores, AVX2, shared machine", "runs": report });
        std::fs::write(&out, serde_json::to_vec_pretty(&v).unwrap_or_default()).ok();
        println!("\nwrote {out}");
    }
}
