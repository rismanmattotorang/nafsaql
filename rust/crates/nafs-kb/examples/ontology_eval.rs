//! Phase 41: how well the knowledge graph builder reads documents under a user's ontology, scored against a gold
//! graph. The data is the domain benchmark of Ontology Anything (5 user schemas, 30 self-authored documents with
//! hand-written gold), copied to `benchmarks/ontology_phase41/domains/` with its licence.
//!
//! Two steps, so the checks can be compared on the same model replies without calling the model again:
//!
//!   # 1. record the extraction model's replies (one per passage the model reads)
//!   cargo run --release -p nafs-kb --example ontology_eval -- record --domains benchmarks/ontology_phase41/domains \
//!     --onto v2 --url http://127.0.0.1:8201/v1 --max-tokens 700 --out benchmarks/ontology_phase41/replies_v2.json
//!   # 2. score them under the checks of this build
//!   cargo run --release -p nafs-kb --example ontology_eval -- score --domains benchmarks/ontology_phase41/domains \
//!     --onto v2 --replies benchmarks/ontology_phase41/replies_v2.json > benchmarks/ontology_phase41/score_v2.json
//!
//! `--onto v1` gives the ontology Phase 40 could express (each schema's entity types with their descriptions);
//! `--onto v2` the whole schema (relation types with source and target, properties). The program uses only
//! `Ontology` (through serde), `extraction_prompt`, `read_passage`, `needs_model`, `chunk` and `parse`, so the same
//! file builds against the Phase 40 crate (with `read_passage` = `parse_extraction_under` and `needs_model` = true),
//! which is how arm A of `benchmarks/ontology_phase41/README.md` was scored.
//!
//! Scores (after Ontology Anything's `bench/accuracy.rs`): an entity matches a gold entity of the same type sharing
//! a normalised name or alias, each gold entity once; a relation matches when its type equals the gold type and both
//! ends match, in direction; "untyped" relations ignore the type. An extra entity is unsupported when its name is not
//! in the document; an extra relation when its ends are not named within two sentences of each other.
use nafs_kb::graph::{self, Ontology};
use nafs_kb::{chunk, parse, ChunkOpts, Kind};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

const DOMAINS: [&str; 5] = ["contracts", "orders", "papers", "medical", "meetings"];

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn snake(s: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = s.trim().chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_alphanumeric() {
            let boundary = c.is_uppercase()
                && i > 0
                && (chars[i - 1].is_lowercase()
                    || chars[i - 1].is_ascii_digit()
                    || chars.get(i + 1).is_some_and(|n| n.is_lowercase())
                        && chars[i - 1].is_uppercase());
            if boundary && !out.ends_with('_') && !out.is_empty() {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_string()
}

/// The ontology for one domain's schema: `v1` entity types only, `v2` the whole schema.
fn ontology(schema: &Value, version: &str) -> Ontology {
    let cut = |s: &str| -> String { s.chars().take(200).collect() };
    let types: Vec<Value> = schema["entity_types"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            let mut v = json!({"name": snake(t["name"].as_str().unwrap_or("")),
                               "definition": cut(t["description"].as_str().unwrap_or("a thing"))});
            if version == "v2" {
                let mut props = serde_json::Map::new();
                for (pn, pd) in t["properties"].as_object().into_iter().flatten() {
                    if pn == "name" {
                        continue;
                    }
                    let kind = match pd["type"].as_str().unwrap_or("string") {
                        "integer" | "int" => "integer",
                        "number" | "float" => "number",
                        "boolean" | "bool" => "boolean",
                        "date" | "datetime" => "date",
                        _ => "string",
                    };
                    props.insert(snake(pn), json!({"type": kind}));
                }
                if !props.is_empty() {
                    v["properties"] = Value::Object(props);
                }
            }
            v
        })
        .collect();
    let mut o = json!({"types": types});
    if version == "v2" {
        o["version"] = json!(2);
        o["relations"] = json!(schema["relation_types"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| json!({"name": snake(r["name"].as_str().unwrap_or("")),
                            "definition": cut(r["description"].as_str().unwrap_or("related")),
                            "source": snake(r["source"].as_str().unwrap_or("*")),
                            "target": snake(r["target"].as_str().unwrap_or("*"))}))
            .collect::<Vec<_>>());
    }
    serde_json::from_value(o).expect("ontology")
}

struct Doc {
    domain: String,
    id: String,
    text: String,
    passages: Vec<String>,
    gold: Value,
}

fn load(domains: &Path) -> Vec<Doc> {
    let mut out = Vec::new();
    for d in present(domains) {
        let gold: Value = serde_json::from_slice(
            &std::fs::read(domains.join(d).join("test/gold.json")).expect("gold.json"),
        )
        .expect("gold json");
        for g in gold["docs"].as_array().into_iter().flatten() {
            let file = domains
                .join(d)
                .join("test")
                .join(g["file"].as_str().unwrap());
            let bytes = std::fs::read(&file).expect("doc");
            let kind = Kind::from_filename(&file.to_string_lossy()).unwrap_or(Kind::Txt);
            let parsed = parse(kind, &bytes).expect("parse");
            let passages = chunk(&parsed, ChunkOpts::default())
                .into_iter()
                .map(|c| c.text)
                .collect();
            out.push(Doc {
                domain: d.to_string(),
                id: g["id"].as_str().unwrap().to_string(),
                text: String::from_utf8_lossy(&bytes).to_string(),
                passages,
                gold: g.clone(),
            });
        }
    }
    out
}

/// The domains this checkout has: `.gitignore` keeps folders named `papers` out of the repository.
fn present(domains: &Path) -> Vec<&'static str> {
    let (have, missing): (Vec<_>, Vec<_>) = DOMAINS
        .into_iter()
        .partition(|d| domains.join(d).join("schema.json").is_file());
    if !missing.is_empty() {
        eprintln!("left out, not in this checkout: {}", missing.join(", "));
    }
    have
}

fn schemas(domains: &Path) -> HashMap<String, Value> {
    present(domains)
        .iter()
        .map(|d| {
            (
                d.to_string(),
                serde_json::from_slice(
                    &std::fs::read(domains.join(d).join("schema.json")).unwrap(),
                )
                .unwrap(),
            )
        })
        .collect()
}

async fn record(args: &[String]) {
    let domains = PathBuf::from(arg(args, "--domains").expect("--domains"));
    let version = arg(args, "--onto").unwrap_or_else(|| "v2".into());
    let url = arg(args, "--url").unwrap_or_else(|| "http://127.0.0.1:8201/v1".into());
    let max_tokens: u64 = arg(args, "--max-tokens")
        .and_then(|x| x.parse().ok())
        .unwrap_or(700);
    let out = PathBuf::from(arg(args, "--out").expect("--out"));
    let only = arg(args, "--only");
    // Call the model for every passage, as Phase 40 did (the table reader is then applied when scoring).
    let all = args.iter().any(|a| a == "--all-passages");
    // Hold each reply to the extraction's JSON Schema, as the gateway does (FR-E60).
    let held = args.iter().any(|a| a == "--constrain");
    let schemas = schemas(&domains);
    let http = reqwest::Client::new();
    // Resume: replies already recorded are kept.
    let mut done: HashMap<String, Value> = std::fs::read(&out)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["docs"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|d| Some((d["id"].as_str()?.to_string(), d)))
        .collect();
    let docs = load(&domains);
    let t0 = Instant::now();
    for doc in &docs {
        if done.contains_key(&doc.id) || only.as_deref().is_some_and(|o| !doc.id.starts_with(o)) {
            continue;
        }
        let o = ontology(&schemas[&doc.domain], &version);
        let prompt = o.extraction_prompt();
        let mut rows = Vec::new();
        for p in &doc.passages {
            if !all && !graph::needs_model(p, &o) {
                rows.push(json!({"text": p, "reply": null, "tokens": 0, "ms": 0}));
                continue;
            }
            let t = Instant::now();
            let mut body = json!({
                "model": "system1",
                "messages": [{"role": "system", "content": prompt},
                             {"role": "user", "content": format!("Passage:\n{}", graph::extraction_input(p))}],
                "temperature": 0, "max_tokens": max_tokens,
                "chat_template_kwargs": {"enable_thinking": false},
            });
            if held {
                body["response_format"] = json!({"type": "json_schema", "json_schema":
                    {"name": "extraction", "schema": o.constrained_schema()}});
            }
            let v: Value = http
                .post(format!("{}/chat/completions", url.trim_end_matches('/')))
                .json(&body)
                .send()
                .await
                .expect("model reachable")
                .json()
                .await
                .expect("model reply");
            let reply = v
                .pointer("/choices/0/message/content")
                .and_then(Value::as_str)
                .unwrap_or("");
            rows.push(json!({"text": p, "reply": reply,
                "tokens": v.pointer("/usage/completion_tokens").and_then(Value::as_u64).unwrap_or(0),
                "finish": v.pointer("/choices/0/finish_reason"), "ms": t.elapsed().as_millis() as u64}));
        }
        eprintln!(
            "{} {} passages, {:.0} s so far",
            doc.id,
            rows.len(),
            t0.elapsed().as_secs_f64()
        );
        done.insert(
            doc.id.clone(),
            json!({"id": doc.id, "domain": doc.domain, "passages": rows}),
        );
        let all: Vec<&Value> = docs.iter().filter_map(|d| done.get(&d.id)).collect();
        std::fs::write(
            &out,
            serde_json::to_vec_pretty(
                &json!({"onto": version, "url": url, "max_tokens": max_tokens, "docs": all}),
            )
            .unwrap(),
        )
        .unwrap();
    }
}

fn norm(s: &str) -> String {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn fold(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn contains_words(hay: &str, needle: &str) -> bool {
    !needle.is_empty() && format!(" {hay} ").contains(&format!(" {needle} "))
}

#[derive(Default, Clone, Copy)]
struct Prf {
    tp: usize,
    fp: usize,
    fn_: usize,
}

impl Prf {
    fn add(&mut self, o: Prf) {
        self.tp += o.tp;
        self.fp += o.fp;
        self.fn_ += o.fn_;
    }
    fn json(&self) -> Value {
        let p = self.tp as f64 / (self.tp + self.fp).max(1) as f64;
        let r = self.tp as f64 / (self.tp + self.fn_).max(1) as f64;
        let f = if p + r > 0.0 {
            2.0 * p * r / (p + r)
        } else {
            0.0
        };
        json!({"tp": self.tp, "fp": self.fp, "fn": self.fn_,
               "precision": (p * 1000.0).round() / 1000.0, "recall": (r * 1000.0).round() / 1000.0, "f1": (f * 1000.0).round() / 1000.0})
    }
}

#[derive(Default, Clone, Copy)]
struct Score {
    ent: Prf,
    rel: Prf,
    rel_untyped: Prf,
    ent_unsupported: usize,
    rel_unsupported: usize,
}

fn score_doc(doc: &Doc, ents: &[(String, String)], rels: &[(String, String, String)]) -> Score {
    // Gold entities: (type fold, names).
    let gold_ents: Vec<(String, HashSet<String>)> = doc.gold["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| {
            let mut names: HashSet<String> = HashSet::new();
            names.insert(norm(e["name"].as_str().unwrap_or("")));
            for a in e["aliases"].as_array().into_iter().flatten() {
                names.insert(norm(a.as_str().unwrap_or("")));
            }
            (fold(e["type"].as_str().unwrap_or("")), names)
        })
        .collect();
    let mut s = Score::default();
    let mut used = vec![false; gold_ents.len()];
    let text = norm(&doc.text);
    for (kind, name) in ents {
        let n = norm(name);
        let hit = gold_ents
            .iter()
            .enumerate()
            .find(|(i, g)| !used[*i] && g.0 == fold(kind) && g.1.contains(&n));
        match hit {
            Some((i, _)) => {
                used[i] = true;
                s.ent.tp += 1;
            }
            None => {
                s.ent.fp += 1;
                if !contains_words(&text, &n) {
                    s.ent_unsupported += 1;
                }
            }
        }
    }
    s.ent.fn_ = used.iter().filter(|u| !**u).count();
    // Gold relations, with each end's names (its gold entity's aliases too).
    let names_of = |name: &str| -> HashSet<String> {
        let n = norm(name);
        gold_ents
            .iter()
            .find(|g| g.1.contains(&n))
            .map(|g| g.1.clone())
            .unwrap_or_else(|| [n].into_iter().collect())
    };
    let gold_rels: Vec<(String, HashSet<String>, HashSet<String>)> = doc.gold["relations"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            (
                fold(r["type"].as_str().unwrap_or("")),
                names_of(r["source"].as_str().unwrap_or("")),
                names_of(r["target"].as_str().unwrap_or("")),
            )
        })
        .collect();
    let sentences: Vec<String> = doc
        .text
        .split(['.', '!', '?', '\n'])
        .map(norm)
        .filter(|x| !x.is_empty())
        .collect();
    for typed in [true, false] {
        let mut used = vec![false; gold_rels.len()];
        let mut prf = Prf::default();
        let mut seen = HashSet::new();
        for (sname, p, tname) in rels {
            let (sn, tn) = (norm(sname), norm(tname));
            if !seen.insert((
                if typed { fold(p) } else { String::new() },
                sn.clone(),
                tn.clone(),
            )) {
                continue;
            }
            let hit = gold_rels.iter().enumerate().find(|(i, g)| {
                !used[*i] && (!typed || g.0 == fold(p)) && g.1.contains(&sn) && g.2.contains(&tn)
            });
            match hit {
                Some((i, _)) => {
                    used[i] = true;
                    prf.tp += 1;
                }
                None => {
                    prf.fp += 1;
                    if typed {
                        let at = |n: &str| -> Vec<usize> {
                            sentences
                                .iter()
                                .enumerate()
                                .filter(|(_, x)| contains_words(x, n))
                                .map(|(i, _)| i)
                                .collect()
                        };
                        let (a, b) = (at(&sn), at(&tn));
                        if !a.iter().any(|i| b.iter().any(|j| i.abs_diff(*j) <= 2)) {
                            s.rel_unsupported += 1;
                        }
                    }
                }
            }
        }
        if typed {
            prf.fn_ = used.iter().filter(|u| !**u).count();
            s.rel = prf;
        } else {
            // Untyped: one prediction per (source, target) pair, and a gold pair counted once.
            let pairs: HashSet<(String, String)> = gold_rels
                .iter()
                .map(|g| {
                    let mut a: Vec<&String> = g.1.iter().collect();
                    let mut b: Vec<&String> = g.2.iter().collect();
                    a.sort();
                    b.sort();
                    (a[0].clone(), b[0].clone())
                })
                .collect();
            prf.fn_ = pairs.len().saturating_sub(prf.tp);
            s.rel_untyped = prf;
        }
    }
    s
}

fn score(args: &[String]) {
    let domains = PathBuf::from(arg(args, "--domains").expect("--domains"));
    let version = arg(args, "--onto").unwrap_or_else(|| "v2".into());
    let replies: Value =
        serde_json::from_slice(&std::fs::read(arg(args, "--replies").expect("--replies")).unwrap())
            .unwrap();
    let schemas = schemas(&domains);
    let docs = load(&domains);
    let by_id: HashMap<&str, &Value> = replies["docs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| Some((d["id"].as_str()?, d)))
        .collect();
    let mut total = Score::default();
    let mut per_domain: HashMap<String, Score> = HashMap::new();
    let (mut passages, mut invalid, mut model_calls, mut tokens, mut model_ms, mut held) =
        (0, 0, 0, 0u64, 0u64, 0usize);
    let mut accepted: HashMap<String, usize> = HashMap::new();
    let mut check_us = 0u128;
    let mut scored = 0;
    for doc in &docs {
        let Some(rec) = by_id.get(doc.id.as_str()) else {
            continue;
        };
        scored += 1;
        let o = ontology(&schemas[&doc.domain], &version);
        let mut ents: Vec<(String, String)> = Vec::new();
        let mut keys: HashMap<String, String> = HashMap::new();
        let mut rels: Vec<(String, String, String)> = Vec::new();
        for p in rec["passages"].as_array().into_iter().flatten() {
            passages += 1;
            let text = p["text"].as_str().unwrap_or("");
            let reply = p["reply"].as_str();
            if reply.is_some() {
                model_calls += 1;
            }
            tokens += p["tokens"].as_u64().unwrap_or(0);
            model_ms += p["ms"].as_u64().unwrap_or(0);
            let t = Instant::now();
            let x = graph::read_passage(reply, text, &o);
            check_us += t.elapsed().as_micros();
            let Ok(x) = x else {
                invalid += 1;
                continue;
            };
            let xv = serde_json::to_value(&x).unwrap_or(Value::Null);
            held += xv["held"].as_array().map_or(0, Vec::len);
            for r in xv["relations"].as_array().into_iter().flatten() {
                *accepted
                    .entry(r["accepted_by"].as_str().unwrap_or("verbatim").to_string())
                    .or_default() += 1;
            }
            for e in &x.entities {
                if !keys.contains_key(&e.key) {
                    keys.insert(e.key.clone(), e.name.clone());
                    ents.push((e.kind.clone(), e.name.clone()));
                }
            }
            for r in &x.relations {
                let (Some(s), Some(t)) = (keys.get(&r.source), keys.get(&r.target)) else {
                    continue;
                };
                rels.push((s.clone(), r.predicate.clone(), t.clone()));
            }
        }
        let s = score_doc(doc, &ents, &rels);
        for acc in [
            &mut total,
            per_domain.entry(doc.domain.clone()).or_default(),
        ] {
            acc.ent.add(s.ent);
            acc.rel.add(s.rel);
            acc.rel_untyped.add(s.rel_untyped);
            acc.ent_unsupported += s.ent_unsupported;
            acc.rel_unsupported += s.rel_unsupported;
        }
    }
    let show = |s: &Score| {
        let facts = s.ent.tp + s.ent.fp + s.rel.tp + s.rel.fp;
        json!({"entities": s.ent.json(), "relations": s.rel.json(), "relations_untyped": s.rel_untyped.json(),
               "unsupported": {"entities": s.ent_unsupported, "relations": s.rel_unsupported,
                               "rate": ((s.ent_unsupported + s.rel_unsupported) as f64 / facts.max(1) as f64 * 10000.0).round() / 10000.0},
               "mean_f1": ((s.ent.json()["f1"].as_f64().unwrap() + s.rel.json()["f1"].as_f64().unwrap()) / 2.0 * 1000.0).round() / 1000.0})
    };
    let mut doms = serde_json::Map::new();
    for d in DOMAINS {
        if let Some(s) = per_domain.get(d) {
            doms.insert(d.to_string(), show(s));
        }
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "onto": version, "docs": scored, "passages": passages, "model_calls": model_calls,
            "replies_invalid": invalid, "tokens": tokens, "model_s": model_ms / 1000, "held": held,
            "accepted_by": accepted, "check_ms_per_passage": (check_us as f64 / passages.max(1) as f64 / 10.0).round() / 100.0,
            "total": show(&total), "domains": doms,
        }))
        .unwrap()
    );
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("record") => record(&args).await,
        Some("score") => score(&args),
        _ => eprintln!("usage: ontology_eval record|score --domains DIR --onto v1|v2 ..."),
    }
}
