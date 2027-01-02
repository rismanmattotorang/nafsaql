//! Phase 47 retrieval evaluation at the library level (no gateway, no chat model): where does the passage that
//! states the answer rank under each of the Phase 47 search steps (`nafs_kb::index::Extras`), and where does the
//! time of a search go.
//!
//!     cargo run --release -p nafs-kb --example kb_p47 -- --kb <id> \
//!         --set quoted=scripts/kb_p25_quoted.json --set para=scripts/kb_p25_para.json [...] \
//!         [--profile 30] [--out benchmarks/phase47_rag/eval_<kb>.json]
//!
//! Needs SurrealDB (the base is read once into the in-process index). Question vectors come from
//! `data/runtime/kb_eval_qvec.json`; a question that is not there is embedded if the embedding server answers and
//! skipped (and counted) if it does not. The output holds the rank of the answering passage for every question under
//! every variant, so settings can be fitted on some sets and scored on others afterwards
//! (`scripts/kb_p47_fit.py`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use nafs_kb::index::{top, Analyzer, Base, Bridge, Extras, Fusion, Params, Ppr, Rocchio};
use nafs_kb::{
    ChunkOpts, EmbedConfig, Embedder, IndexConfig, Kb, KbConfig, Limits, SearchMode, StoreConfig,
    QUERY_INSTRUCTION,
};
use serde_json::{json, Value};

struct Question {
    text: String,
    needs: Vec<Vec<String>>,
    vector: Vec<f32>,
}

fn norm(s: &str) -> String {
    let cleaned: String = s
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c.is_whitespace() || ".%/-".contains(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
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

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

/// Summary of ranks (one list per question: a rank, or none, for each passage the answer needs).
fn summary(ranks: &[Vec<Option<usize>>]) -> Value {
    let n = ranks.len().max(1) as f64;
    let mut s = [0f64; 8];
    for q in ranks {
        let share = 1.0 / q.len().max(1) as f64;
        for r in q.iter().flatten() {
            s[0] += share * (*r <= 1) as u8 as f64;
            s[1] += share * (*r <= 4) as u8 as f64;
            s[2] += share * (*r <= 8) as u8 as f64;
            s[3] += share * (*r <= 20) as u8 as f64;
            s[4] += share / *r as f64;
        }
        let within = |k: usize| q.iter().all(|r| r.is_some_and(|r| r <= k)) as u8 as f64;
        s[5] += within(4);
        s[6] += within(8);
        s[7] += within(20);
    }
    let r = |x: f64| (x / n * 1000.0).round() / 1000.0;
    json!({ "n": ranks.len(), "R@1": r(s[0]), "R@4": r(s[1]), "R@8": r(s[2]), "R@20": r(s[3]), "MRR": r(s[4]),
            "all@4": r(s[5]), "all@8": r(s[6]), "all@20": r(s[7]) })
}

// A measurement script: the stage table below is a list of (name, closure) pairs.
#[allow(clippy::type_complexity)]
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
    let kb_id = arg(&args, "--kb").ok_or("--kb <id> is required")?;
    let sets: Vec<(String, String)> = args
        .iter()
        .enumerate()
        .filter(|(_, a)| *a == "--set")
        .filter_map(|(i, _)| args.get(i + 1))
        .filter_map(|s| {
            s.split_once('=')
                .map(|(a, b)| (a.to_string(), b.to_string()))
        })
        .collect();
    let profile: usize = arg(&args, "--profile")
        .and_then(|x| x.parse().ok())
        .unwrap_or(0);
    let password = std::fs::read_to_string(format!("{root}/data/runtime/surreal/root.secret"))?
        .trim()
        .to_string();
    let embed = EmbedConfig {
        url: std::env::var("NAFS_EMBED_URL").unwrap_or_else(|_| "http://127.0.0.1:8203".into()),
        model: "Qwen3-Embedding-0.6B".into(),
        dims: 1024,
        batch: 8,
    };
    let kb = Kb::start(KbConfig {
        store: StoreConfig {
            url: std::env::var("NAFS_KB_URL").unwrap_or_else(|_| "http://127.0.0.1:8300".into()),
            namespace: "nafs".into(),
            database: std::env::var("NAFS_KB_DB").unwrap_or_else(|_| "kb".into()),
            user: "root".into(),
            password,
        },
        files_dir: std::env::temp_dir().join("nafs-kb-eval"),
        max_upload_bytes: 1 << 20,
        max_files_per_request: 1,
        chunk: ChunkOpts::default(),
        search_k: 8,
        embed: Some(embed.clone()),
        exact_search_below: 5000,
        graph: None,
        graph_weight: 1.0,
        vector_weight: 0.1,
        vector_cache_mb: 0,
        graph_beam: 8,
        graph_decay: 0.6,
        index: IndexConfig::default(),
        limits: Limits::default(),
        crawl: None,
    });
    let t0 = Instant::now();
    let base: Arc<Base> = loop {
        if let Some(b) = kb.index_of(&kb_id).await? {
            break b;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    };
    let load_ms = t0.elapsed().as_millis();
    let graph = base.graph();
    println!(
        "base {kb_id}: {} documents, {} passages, {} vectors, {} MB, loaded in {load_ms} ms; graph {} terms, {} links",
        base.documents(),
        base.passages(),
        base.vectors(),
        base.bytes() / 1_048_576,
        graph.terms(),
        graph.links()
    );

    let cache_path = format!("{root}/data/runtime/kb_eval_qvec.json");
    let mut cache: HashMap<String, Vec<f32>> = std::fs::read(&cache_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let embedder = Embedder::new(embed);
    let online = embedder.health().await;
    let (mut added, mut skipped) = (0usize, 0usize);
    let mut loaded: Vec<(String, Vec<Question>)> = Vec::new();
    for (name, path) in &sets {
        let raw: Vec<Value> = serde_json::from_slice(&std::fs::read(format!("{root}/{path}"))?)?;
        let mut qs = Vec::new();
        for item in raw {
            let text = item[0].as_str().unwrap_or("").to_string();
            let needs: Vec<Vec<String>> = item
                .as_array()
                .into_iter()
                .flatten()
                .skip(1)
                .map(|l| {
                    l.as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(norm)
                        .collect()
                })
                .collect();
            if !cache.contains_key(&text) {
                if !online {
                    skipped += 1;
                    continue;
                }
                let v = embedder
                    .embed(std::slice::from_ref(&text), Some(QUERY_INSTRUCTION))
                    .await?
                    .remove(0);
                cache.insert(text.clone(), v);
                added += 1;
            }
            let vector = cache[&text].clone();
            qs.push(Question {
                text,
                needs,
                vector,
            });
        }
        println!("set {name}: {} questions ({path})", qs.len());
        loaded.push((name.clone(), qs));
    }
    if added > 0 {
        std::fs::write(&cache_path, serde_json::to_vec(&cache)?)?;
    }
    println!("question vectors: {added} embedded now, {skipped} questions skipped (no vector, embedder down)");

    let an = Analyzer::default();
    let p0 = Params::default();
    let off = Extras::OFF;
    let rrf = |w: f64| Params {
        fusion: Fusion::Rrf { vector_weight: w },
        ..p0
    };
    let mut variants: Vec<(String, SearchMode, Params, Extras)> = vec![
        ("baseline (rrf 0.1)".into(), SearchMode::Hybrid, p0, off),
        ("words only".into(), SearchMode::Lexical, p0, off),
        ("vector only".into(), SearchMode::Vector, p0, off),
        ("rrf 0.3".into(), SearchMode::Hybrid, rrf(0.3), off),
        (
            "default extras".into(),
            SearchMode::Hybrid,
            p0,
            Extras::default(),
        ),
        (
            "graph arm (ppr 0.5)".into(),
            SearchMode::Hybrid,
            Params {
                ppr: Some(Ppr::default()),
                ..p0
            },
            off,
        ),
    ];
    for cos in [0.90f32, 0.93, 0.95, 0.97, 0.985] {
        variants.push((
            format!("dedup {cos}"),
            SearchMode::Hybrid,
            p0,
            Extras {
                dedup_cos: cos,
                ..off
            },
        ));
    }
    for w in [0.25f32, 0.5, 1.0, 2.0] {
        variants.push((
            format!("proximity {w}"),
            SearchMode::Hybrid,
            p0,
            Extras {
                proximity: w,
                ..off
            },
        ));
        variants.push((
            format!("words + proximity {w}"),
            SearchMode::Lexical,
            p0,
            Extras {
                proximity: w,
                ..off
            },
        ));
    }
    for (passages, terms) in [(3usize, 5usize), (5, 8), (8, 12)] {
        for weight in [0.15f32, 0.3, 0.5] {
            for below in [9.0f32, 0.5, 0.35] {
                let b = Bridge {
                    passages,
                    terms,
                    weight,
                    below_cover: below,
                };
                variants.push((
                    format!("bridge p{passages} t{terms} w{weight} cover<{below}"),
                    SearchMode::Hybrid,
                    p0,
                    Extras {
                        bridge: Some(b),
                        ..off
                    },
                ));
            }
        }
    }
    for passages in [3usize, 5, 10] {
        for beta in [0.3f32, 0.6, 1.0] {
            let r = Rocchio { passages, beta };
            variants.push((
                format!("rocchio p{passages} b{beta}"),
                SearchMode::Hybrid,
                p0,
                Extras {
                    rocchio: Some(r),
                    ..off
                },
            ));
            variants.push((
                format!("vector + rocchio p{passages} b{beta}"),
                SearchMode::Vector,
                p0,
                Extras {
                    rocchio: Some(r),
                    ..off
                },
            ));
        }
    }
    // Combinations of the single steps.
    for cos in [0.95f32, 0.97] {
        for prox in [0.5f32, 1.0] {
            variants.push((
                format!("dedup {cos} + proximity {prox}"),
                SearchMode::Hybrid,
                p0,
                Extras {
                    dedup_cos: cos,
                    proximity: prox,
                    ..off
                },
            ));
            let b = Bridge {
                passages: 5,
                terms: 8,
                weight: 0.3,
                below_cover: 0.5,
            };
            variants.push((
                format!("dedup {cos} + proximity {prox} + bridge p5 t8 w0.3 cover<0.5"),
                SearchMode::Hybrid,
                p0,
                Extras {
                    dedup_cos: cos,
                    proximity: prox,
                    bridge: Some(b),
                    ..off
                },
            ));
        }
    }

    let mut out_variants = Vec::new();
    for (name, mode, params, extras) in &variants {
        let mut per_set = serde_json::Map::new();
        let mut line = format!("{name:<58}");
        for (set, qs) in &loaded {
            let ranks: Vec<Vec<Option<usize>>> = qs
                .iter()
                .map(|q| {
                    let hits = base.search_ext(
                        &an,
                        &q.text,
                        Some(&q.vector),
                        *mode,
                        20,
                        params,
                        None,
                        extras,
                    );
                    let texts: Vec<String> = hits.iter().map(|h| norm(&h.text)).collect();
                    q.needs
                        .iter()
                        .map(|p| {
                            texts
                                .iter()
                                .position(|t| p.iter().any(|x| t.contains(x.as_str())))
                                .map(|i| i + 1)
                        })
                        .collect()
                })
                .collect();
            let s = summary(&ranks);
            line.push_str(&format!(
                " | {set} R@1 {:.3} R@4 {:.3} R@8 {:.3} MRR {:.3}",
                s["R@1"].as_f64().unwrap_or(0.0),
                s["R@4"].as_f64().unwrap_or(0.0),
                s["R@8"].as_f64().unwrap_or(0.0),
                s["MRR"].as_f64().unwrap_or(0.0)
            ));
            per_set.insert(set.clone(), json!({ "summary": s, "ranks": ranks }));
        }
        println!("{line}");
        out_variants.push(json!({ "variant": name, "sets": per_set }));
    }

    // How many of the first 4 and 8 passages repeat an earlier one (cosine 0.95 or more), before and after.
    let mut repeats = serde_json::Map::new();
    for (set, qs) in &loaded {
        let count = |x: &Extras, k: usize| -> f64 {
            let mut total = 0usize;
            for q in qs {
                let hits = base.search_ext(
                    &an,
                    &q.text,
                    Some(&q.vector),
                    SearchMode::Hybrid,
                    k,
                    &p0,
                    None,
                    x,
                );
                let ids: Vec<u32> = hits
                    .iter()
                    .filter_map(|h| base.number_of(&h.chunk_id))
                    .collect();
                for (i, g) in ids.iter().enumerate() {
                    if ids[..i]
                        .iter()
                        .any(|h| base.cosine_between(*h, *g).is_some_and(|c| c >= 0.95))
                    {
                        total += 1;
                    }
                }
            }
            total as f64 / qs.len().max(1) as f64
        };
        let d = Extras {
            dedup_cos: 0.95,
            ..off
        };
        repeats.insert(
            set.clone(),
            json!({ "repeats_in_first_4_before": count(&off, 4), "repeats_in_first_4_after": count(&d, 4),
                    "repeats_in_first_8_before": count(&off, 8), "repeats_in_first_8_after": count(&d, 8) }),
        );
    }
    println!(
        "repeats per question (cosine >= 0.95): {}",
        Value::Object(repeats.clone())
    );

    // Where the time goes: each stage over every question, `profile` times, median per call.
    let mut prof = serde_json::Map::new();
    if profile > 0 {
        let all: Vec<&Question> = loaded.iter().flat_map(|(_, qs)| qs.iter()).collect();
        let time = |f: &dyn Fn(&Question)| -> f64 {
            let mut per = Vec::with_capacity(all.len() * profile);
            for _ in 0..profile {
                for q in &all {
                    let t = Instant::now();
                    f(q);
                    per.push(t.elapsed().as_secs_f64() * 1e6);
                }
            }
            median(&mut per)
        };
        let before = load_avg();
        let full = Extras {
            dedup_cos: 0.95,
            proximity: 1.0,
            ..off
        };
        let pg = Params {
            ppr: Some(Ppr::default()),
            ..p0
        };
        let stages: Vec<(&str, Box<dyn Fn(&Question)>)> = vec![
            (
                "analyse the question (terms)",
                Box::new(|q| {
                    std::hint::black_box(an.query(&q.text));
                }),
            ),
            (
                "words: full search, k 8",
                Box::new(|q| {
                    std::hint::black_box(base.search_ext(
                        &an,
                        &q.text,
                        None,
                        SearchMode::Lexical,
                        8,
                        &p0,
                        None,
                        &off,
                    ));
                }),
            ),
            (
                "vectors: scan passages + windows (score array)",
                Box::new(|q| {
                    std::hint::black_box(base.similarities_mixed(&q.vector, 0.5));
                }),
            ),
            (
                "vectors: scan passages only",
                Box::new(|q| {
                    std::hint::black_box(base.similarities(&q.vector));
                }),
            ),
            (
                "vectors: best 24 of the score array",
                Box::new(|q| {
                    let s = base.similarities(&q.vector).unwrap_or_default();
                    let t = Instant::now();
                    std::hint::black_box(top(&s, 24, f32::NEG_INFINITY));
                    std::hint::black_box(t);
                }),
            ),
            (
                "vectors: full search, k 8",
                Box::new(|q| {
                    std::hint::black_box(base.search_ext(
                        &an,
                        &q.text,
                        Some(&q.vector),
                        SearchMode::Vector,
                        8,
                        &p0,
                        None,
                        &off,
                    ));
                }),
            ),
            (
                "hybrid: full search, k 8 (before Phase 47)",
                Box::new(|q| {
                    std::hint::black_box(base.search_ext(
                        &an,
                        &q.text,
                        Some(&q.vector),
                        SearchMode::Hybrid,
                        8,
                        &p0,
                        None,
                        &off,
                    ));
                }),
            ),
            (
                "hybrid + graph arm (PageRank, 20 rounds)",
                Box::new(|q| {
                    std::hint::black_box(base.search_ext(
                        &an,
                        &q.text,
                        Some(&q.vector),
                        SearchMode::Hybrid,
                        8,
                        &pg,
                        None,
                        &off,
                    ));
                }),
            ),
            (
                "hybrid + repeats collapsed",
                Box::new(|q| {
                    std::hint::black_box(base.search_ext(
                        &an,
                        &q.text,
                        Some(&q.vector),
                        SearchMode::Hybrid,
                        8,
                        &p0,
                        None,
                        &Extras {
                            dedup_cos: 0.95,
                            ..off
                        },
                    ));
                }),
            ),
            (
                "hybrid + proximity",
                Box::new(|q| {
                    std::hint::black_box(base.search_ext(
                        &an,
                        &q.text,
                        Some(&q.vector),
                        SearchMode::Hybrid,
                        8,
                        &p0,
                        None,
                        &Extras {
                            proximity: 1.0,
                            ..off
                        },
                    ));
                }),
            ),
            (
                "hybrid + repeats + proximity",
                Box::new(|q| {
                    std::hint::black_box(base.search_ext(
                        &an,
                        &q.text,
                        Some(&q.vector),
                        SearchMode::Hybrid,
                        8,
                        &p0,
                        None,
                        &full,
                    ));
                }),
            ),
            (
                "hybrid, default extras",
                Box::new(|q| {
                    std::hint::black_box(base.search_ext(
                        &an,
                        &q.text,
                        Some(&q.vector),
                        SearchMode::Hybrid,
                        8,
                        &p0,
                        None,
                        &Extras::default(),
                    ));
                }),
            ),
        ];
        println!(
            "\nprofile over {} questions x {profile} (median microseconds per call), load {before}",
            all.len()
        );
        for (name, f) in &stages {
            let us = time(f.as_ref());
            println!("  {name:<50} {us:>10.1} us");
            prof.insert(name.to_string(), json!(us));
        }
        prof.insert("load_before".into(), json!(before));
        prof.insert("load_after".into(), json!(load_avg()));
        prof.insert("questions".into(), json!(all.len()));
        // The embedding of a new question, when the server is up (5 questions never seen, so no cache answers).
        if online {
            let mut ms = Vec::new();
            for i in 0..5 {
                let text = format!("How is the {i}th profile question of phase forty-seven embedded, and how long does it take?");
                let t = Instant::now();
                let _ = embedder.embed(&[text], Some(QUERY_INSTRUCTION)).await;
                ms.push(t.elapsed().as_secs_f64() * 1e3);
            }
            println!(
                "  embed a new question (server on :8203): median {:.0} ms {:?}",
                median(&mut ms.clone()),
                ms
            );
            prof.insert("embed_new_question_ms".into(), json!(ms));
        }
    }

    if let Some(out) = arg(&args, "--out") {
        let v = json!({
            "kb": kb_id, "machine": "Intel i3-8100, shared machine", "passages": base.passages(), "vectors": base.vectors(),
            "documents": base.documents(), "load": load_avg(), "sets": sets, "skipped_questions": skipped,
            "variants": out_variants, "repeats": repeats, "profile": prof,
        });
        std::fs::write(format!("{root}/{out}"), serde_json::to_vec(&v)?)?;
        println!("wrote {out}");
    }
    Ok(())
}
