//! The knowledge graph (Phase 3, FR-K30..K34): entities and relations extracted from each passage by the quick model,
//! checked against a JSON Schema, merged by name (and by meaning, in `Kb`), stored as SurrealDB edges, and grouped into
//! communities (Louvain). Graph search starts from the entities closest to a question and walks their relations.
//!
//! Phase 41 (FR-K83..K94): the reply is read under the base's ontology (types and relation types with domain and
//! range, `ontology.rs`), each relation's quote must name both ends (`ground.rs`), short names join the entity they
//! stand for, tables are read without the model (`records.rs`), and whatever is not stored is held with a reason.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::ground::{self, Grounding};
use crate::KbError;

pub use crate::ontology::{
    OntoMode, OntoProperty, OntoRelation, OntoType, Ontology, DEFAULT_TYPES,
};

/// The JSON Schema every extraction must satisfy before it is stored (FR-K30).
pub fn extraction_schema() -> &'static Value {
    static S: OnceLock<Value> = OnceLock::new();
    S.get_or_init(|| {
        json!({
            "type": "object",
            "required": ["entities"],
            "properties": {
                "entities": { "type": "array", "maxItems": 40, "items": {
                    "type": "object", "required": ["name"],
                    "properties": { "name": { "type": "string", "minLength": 1 }, "type": { "type": "string" } } } },
                "relations": { "type": "array", "maxItems": 40, "items": {
                    "type": "object", "required": ["source", "predicate", "target"],
                    "properties": { "source": { "type": "string", "minLength": 1 }, "predicate": { "type": "string", "minLength": 1 },
                                    "target": { "type": "string", "minLength": 1 },
                                    "quote": { "type": "string" } } } },
                "context": { "type": "string" }
            }
        })
    })
}

/// Phase 39: the schema the reply is constrained to when `GraphConfig::constrain` is on. Stricter than
/// [`extraction_schema`] (every field present, at most 10 of each, as the prompt asks) and in the prompt's field
/// order: a constrained decoder writes properties in schema order, and the context line first is what the prompt's
/// example teaches. Uses only keywords Peregrine and llama.cpp both honour.
pub fn constrained_extraction_schema() -> &'static Value {
    static S: OnceLock<Value> = OnceLock::new();
    S.get_or_init(|| {
        json!({
            "type": "object",
            "properties": {
                "context": { "type": "string", "maxLength": 300 },
                "entities": { "type": "array", "maxItems": 10, "items": {
                    "type": "object",
                    "properties": { "name": { "type": "string", "minLength": 1, "maxLength": 80 }, "type": { "type": "string", "maxLength": 40 } },
                    "required": ["name", "type"], "additionalProperties": false } },
                "relations": { "type": "array", "maxItems": 10, "items": {
                    "type": "object",
                    "properties": { "source": { "type": "string", "minLength": 1, "maxLength": 80 }, "predicate": { "type": "string", "minLength": 1, "maxLength": 60 },
                                    "target": { "type": "string", "minLength": 1, "maxLength": 80 }, "quote": { "type": "string", "maxLength": 400 } },
                    "required": ["source", "predicate", "target", "quote"], "additionalProperties": false } }
            },
            "required": ["context", "entities", "relations"],
            "additionalProperties": false
        })
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExtractedEntity {
    pub name: String,
    pub kind: String,
    pub key: String,
    /// FR-K92: other names the passage uses for it (a short form, or a spelling merged by key).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// FR-K94: properties read from a table row.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExtractedRelation {
    pub source: String,
    pub predicate: String,
    pub target: String,
    /// FR-K55, FR-K90: the evidence as the passage states it (the quote, or the sentence or window it was widened
    /// to), whitespace collapsed.
    pub quote: String,
    /// FR-K93: char span of the evidence in the passage.
    pub span: Option<(usize, usize)>,
    /// FR-K93: which check accepted it: `quote`, `sentence`, `window` or `table`.
    pub accepted_by: String,
}

/// FR-K91: a fact that was not stored, and why.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Held {
    /// `entity`, `relation` or `passage`.
    pub kind: String,
    /// The entity's name, or `source -> predicate -> target`.
    pub name: String,
    /// `evidence_not_found`, `weak_evidence`, `type_conflict`, `conflict` or `reply_invalid`.
    pub reason: String,
    pub detail: String,
    pub quote: String,
}

/// At most this many held facts are kept per passage.
pub const HELD_PER_PASSAGE: usize = 24;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Extraction {
    pub entities: Vec<ExtractedEntity>,
    pub relations: Vec<ExtractedRelation>,
    /// FR-K53: one sentence saying what the passage is about, in the document's own terms. Indexed with the passage
    /// so a passage that says "it" is still found by what it is about; never shown to the person.
    pub context: String,
    /// FR-K55: relations dropped because their evidence was not found. Recorded, not hidden.
    pub quote_drops: usize,
    /// FR-K91: what was not stored, with the reason.
    pub held: Vec<Held>,
}

impl Extraction {
    fn hold(&mut self, kind: &str, name: String, reason: &str, detail: String, quote: &str) {
        if self.held.len() < HELD_PER_PASSAGE {
            self.held.push(Held {
                kind: kind.into(),
                name,
                reason: reason.into(),
                detail,
                quote: quote.chars().take(400).collect(),
            });
        }
    }
}

/// The matching key of an entity name: lower case, letters and digits only, words joined by one space, a leading
/// article dropped. "The KV-cache" and "kv cache" share a key.
pub fn entity_key(name: &str) -> String {
    let lower = name.to_lowercase();
    let words: Vec<String> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '.')
        .map(|w| w.trim_matches('.').to_string())
        .filter(|w| !w.is_empty())
        .collect();
    let start = usize::from(words.len() > 1 && matches!(words[0].as_str(), "the" | "a" | "an"));
    // FR-P41: "Acme Ltd." and "Acme" are one company.
    let legal = words.len() > start + 1
        && matches!(
            words[words.len() - 1].as_str(),
            "inc" | "incorporated" | "corp" | "ltd" | "llc" | "llp" | "plc" | "gmbh" | "tbk"
        );
    words[start..words.len() - usize::from(legal)].join(" ")
}

fn clean_name(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_control()).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.trim_matches(|c: char| c == '"' || c == '\'' || c == '`')
        .chars()
        .take(80)
        .collect()
}

/// Words too generic to be an entity on their own (the type names, and what documents call their own parts).
const GENERIC: [&str; 18] = [
    "system",
    "model",
    "method",
    "dataset",
    "metric",
    "person",
    "organization",
    "concept",
    "architecture",
    "components",
    "component",
    "data",
    "paper",
    "passage",
    "section",
    "figure",
    "table",
    "document",
];

/// The passage as the extractor reads it: Markdown heading lines dropped (a heading names a part of the document, not
/// a thing in it; measured: with headings in the input the model extracted "Architecture and Design" as the most
/// mentioned entity).
pub fn extraction_input(text: &str) -> String {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// Parse the model's reply under the default ontology.
pub fn parse_extraction(reply: &str, passage: &str) -> Result<Extraction, String> {
    parse_extraction_under(reply, passage, &Ontology::default())
}

/// An entity while a reply is read: `kind` is `None` for one named only as a relation's end.
struct Ent {
    name: String,
    key: String,
    kind: Option<String>,
    aliases: Vec<String>,
}

fn same_name(a: &str, b: &str) -> bool {
    crate::ontology::fold(a) == crate::ontology::fold(b)
}

/// Parse the model's reply under one knowledge base's ontology: the first JSON object in it, checked against the
/// schema, then read fact by fact.
///
/// - Entities are deduplicated by key and **grounded**: every word of the name must occur in the passage (measured:
///   the 1.7B model sometimes copies the prompt's example, "LLVM", into unrelated passages). Generic words are
///   dropped. Types map onto the ontology's (FR-K85); in strict mode an undeclared type is held.
/// - A name that is a short form of exactly one other entity of the passage is that entity (FR-K92).
/// - A predicate maps onto a relation type, whose domain and range are checked; a reversed edge is turned round
///   (FR-K87). A relation's quote must name both ends, or be widened to a sentence or window that does (FR-K90).
/// - A single-valued relation with two targets for one source is held as a conflict (FR-K88).
/// - At most 12 entities and 12 relations; everything not stored is in `held` (FR-K91).
pub fn parse_extraction_under(
    reply: &str,
    passage: &str,
    ontology: &Ontology,
) -> Result<Extraction, String> {
    let words: HashSet<String> = entity_key(passage).split(' ').map(str::to_string).collect();
    let start = reply.find('{').ok_or("no JSON object in the reply")?;
    // A model that copies a sentence out of LaTeX source writes its backslashes unescaped, which is invalid JSON
    // and used to lose the whole passage (seen on the technical paper's own sources). Repair first, then parse.
    let repaired = repair_escapes(&reply[start..]);
    let mut de = serde_json::Deserializer::from_str(&repaired).into_iter::<Value>();
    let v = match de.next() {
        Some(Ok(v)) => v,
        Some(Err(e)) => return Err(format!("the reply is not valid JSON: {e}")),
        None => return Err("no JSON object in the reply".into()),
    };
    if !jsonschema::is_valid(extraction_schema(), &v) {
        return Err("the reply does not match the extraction schema".into());
    }
    let strict = ontology.mode() == OntoMode::Strict;
    let mut out = Extraction::default();
    let mut ents: Vec<Ent> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();
    // Keys held for their type: a relation using one is held too.
    let mut refused: HashSet<String> = HashSet::new();
    let grounded = |name: &str| -> Option<(String, String)> {
        let name = clean_name(name);
        let key = entity_key(&name);
        if key.is_empty() || key.len() < 2 && !key.chars().all(|c| c.is_ascii_uppercase()) {
            return None;
        }
        if GENERIC.contains(&key.as_str()) || !key.split(' ').all(|w| words.contains(w)) {
            return None;
        }
        Some((name, key))
    };
    for e in v["entities"].as_array().into_iter().flatten() {
        let Some((name, key)) = grounded(e["name"].as_str().unwrap_or("")) else {
            continue;
        };
        let written = e["type"].as_str().unwrap_or("concept");
        let kind = match ontology.map_type(written) {
            Some(k) => Some(k),
            None if strict => {
                if refused.insert(key.clone()) {
                    out.hold(
                        "entity",
                        name,
                        "type_conflict",
                        format!("type \"{written}\" is not in the ontology"),
                        "",
                    );
                }
                continue;
            }
            // Open mode: untyped for now. A relation may give it its declared type; otherwise the catch-all.
            None => None,
        };
        if let Some(&i) = by_key.get(&key) {
            if ents[i].kind.is_none() {
                ents[i].kind = kind;
            }
            if !same_name(&ents[i].name, &name)
                && !ents[i].aliases.iter().any(|a| same_name(a, &name))
            {
                ents[i].aliases.push(name);
            }
            continue;
        }
        if ents.len() < 12 {
            by_key.insert(key.clone(), ents.len());
            ents.push(Ent {
                name,
                key,
                kind,
                aliases: Vec::new(),
            });
        }
    }
    // The relations as written, their ends resolved to keys (an end not listed joins as an untyped entity).
    let mut raw: Vec<(String, String, String, String)> = Vec::new();
    for r in v["relations"].as_array().into_iter().flatten() {
        let mut keys = Vec::with_capacity(2);
        for end in ["source", "target"] {
            let Some((name, key)) = grounded(r[end].as_str().unwrap_or("")) else {
                break;
            };
            if !by_key.contains_key(&key) && !refused.contains(&key) {
                if ents.len() >= 12 {
                    break;
                }
                by_key.insert(key.clone(), ents.len());
                ents.push(Ent {
                    name,
                    key: key.clone(),
                    kind: None,
                    aliases: Vec::new(),
                });
            }
            keys.push(key);
        }
        if keys.len() < 2 {
            continue;
        }
        let p = r["predicate"]
            .as_str()
            .unwrap_or("")
            .replace('_', " ")
            .to_lowercase();
        let p: String = p
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(60)
            .collect();
        let quote = r["quote"].as_str().unwrap_or("").to_string();
        if keys.iter().any(|k| refused.contains(k)) {
            out.hold(
                "relation",
                format!("{} -> {p} -> {}", keys[0], keys[1]),
                "type_conflict",
                "an end's type is not in the ontology".into(),
                &quote,
            );
            continue;
        }
        raw.push((keys[0].clone(), p, keys[1].clone(), quote));
    }
    // FR-K92: a name that is a short form of exactly one other entity of a compatible type is that entity.
    let mut redirect: HashMap<usize, usize> = HashMap::new();
    for i in 0..ents.len() {
        let fits: Vec<usize> = (0..ents.len())
            .filter(|&j| {
                j != i
                    && (ents[i].kind.is_none()
                        || ents[j].kind.is_none()
                        || ents[i].kind == ents[j].kind)
                    && ground::is_short_form(&ents[i].name, &ents[j].name)
            })
            .collect();
        if let [j] = fits[..] {
            if !redirect.contains_key(&j) {
                redirect.insert(i, j);
            }
        }
    }
    for (&i, &j) in &redirect {
        let (name, kind) = (ents[i].name.clone(), ents[i].kind.clone());
        if !ents[j].aliases.iter().any(|a| same_name(a, &name)) {
            ents[j].aliases.push(name);
        }
        if ents[j].kind.is_none() {
            ents[j].kind = kind;
        }
    }
    let canon = |k: &str| -> usize {
        let i = by_key[k];
        *redirect.get(&i).unwrap_or(&i)
    };
    // The surface forms of each entity: its name, aliases, and short forms no other entity of the passage shares.
    let forms: Vec<Vec<String>> = (0..ents.len())
        .map(|i| {
            let mut f = vec![ents[i].name.clone()];
            f.extend(ents[i].aliases.iter().cloned());
            for s in ground::short_forms(&ents[i].name) {
                let shared = (0..ents.len()).any(|j| {
                    j != i
                        && redirect.get(&j) != Some(&i)
                        && redirect.get(&i) != Some(&j)
                        && (ground::is_short_form(&s, &ents[j].name)
                            || same_name(&s, &ents[j].name))
                });
                if !shared {
                    f.push(s);
                }
            }
            f
        })
        .collect();
    let mut kept: Vec<(usize, String, usize, ExtractedRelation, Option<String>)> = Vec::new();
    let mut seen = HashSet::new();
    for (sk, p, tk, quote) in raw {
        let (mut s, mut t) = (canon(&sk), canon(&tk));
        let label = |a: usize, p: &str, b: usize, e: &[Ent]| {
            format!("{} -> {p} -> {}", e[a].name, e[b].name)
        };
        if s == t || p.is_empty() {
            continue;
        }
        let mut pred = p.clone();
        let mut relation: Option<&OntoRelation> = None;
        match ontology.map_relation(&p) {
            Some(m) => {
                let r = m.relation;
                pred = r.name.clone();
                if m.passive {
                    std::mem::swap(&mut s, &mut t);
                }
                let fit = |i: usize, d: &str| {
                    ents[i].kind.as_deref().is_none_or(|k| Ontology::fits(d, k))
                };
                if fit(s, &r.source) && fit(t, &r.target) {
                } else if fit(t, &r.source) && fit(s, &r.target) {
                    std::mem::swap(&mut s, &mut t);
                } else {
                    let ks = ents[s].kind.clone().unwrap_or_default();
                    let kt = ents[t].kind.clone().unwrap_or_default();
                    out.hold(
                        "relation",
                        label(s, &pred, t, &ents),
                        "type_conflict",
                        format!(
                            "{pred} joins {} to {}; here {ks} and {kt}",
                            r.source, r.target
                        ),
                        &quote,
                    );
                    continue;
                }
                relation = Some(r);
            }
            None if strict => {
                out.hold(
                    "relation",
                    label(s, &p, t, &ents),
                    "type_conflict",
                    format!("relation type \"{p}\" is not in the ontology"),
                    &quote,
                );
                continue;
            }
            None => {}
        }
        if kept.len() >= 12 || !seen.insert((s, pred.clone(), t)) {
            continue;
        }
        // FR-K55, FR-K90, SR-K10: a relation is kept only with evidence in the passage that names both ends.
        match ground::ground_relation(passage, &quote, &forms[s], &forms[t]) {
            Grounding::Accepted { evidence, span, by } => {
                kept.push((
                    s,
                    pred.clone(),
                    t,
                    ExtractedRelation {
                        source: ents[s].key.clone(),
                        predicate: pred,
                        target: ents[t].key.clone(),
                        quote: evidence.chars().take(400).collect(),
                        span: Some(span),
                        accepted_by: by.into(),
                    },
                    relation.map(|r| r.cardinality.clone()),
                ));
                // FR-K87: an end the model did not type takes the relation's declared type.
                if let Some(r) = relation {
                    for (i, d) in [(s, &r.source), (t, &r.target)] {
                        if ents[i].kind.is_none() && d != "*" {
                            ents[i].kind = Some(d.clone());
                        }
                    }
                }
            }
            Grounding::Weak { evidence } => {
                out.quote_drops += 1;
                out.hold(
                    "relation",
                    label(s, &pred, t, &ents),
                    "weak_evidence",
                    "the quote names one end; the other is named elsewhere in the passage".into(),
                    &evidence,
                );
            }
            Grounding::NotFound(why) => {
                out.quote_drops += 1;
                out.hold(
                    "relation",
                    label(s, &pred, t, &ents),
                    "evidence_not_found",
                    why.into(),
                    &quote,
                );
            }
        }
    }
    // FR-K88: a single-valued relation with two targets for one source holds both.
    let mut targets: HashMap<(usize, String), HashSet<usize>> = HashMap::new();
    for (s, p, t, _, card) in &kept {
        if card.as_deref() == Some("one") {
            targets.entry((*s, p.clone())).or_default().insert(*t);
        }
    }
    for (s, p, t, rel, _) in kept {
        if targets.get(&(s, p.clone())).is_some_and(|ts| ts.len() > 1) {
            out.hold(
                "relation",
                format!("{} -> {p} -> {}", ents[s].name, ents[t].name),
                "conflict",
                format!("{p} allows one target per source; the passage gives several"),
                &rel.quote,
            );
            continue;
        }
        out.relations.push(rel);
    }
    let used: HashSet<&str> = out
        .relations
        .iter()
        .flat_map(|r| [r.source.as_str(), r.target.as_str()])
        .collect();
    let catch_all = ontology.catch_all();
    for (i, e) in ents.into_iter().enumerate() {
        if redirect.contains_key(&i) {
            continue;
        }
        // In strict mode an entity named only as the end of a relation that was not kept has no type to take.
        if strict && e.kind.is_none() && !used.contains(e.key.as_str()) {
            continue;
        }
        out.entities.push(ExtractedEntity {
            name: e.name,
            kind: e.kind.unwrap_or_else(|| catch_all.clone()),
            key: e.key,
            aliases: e.aliases,
            props: BTreeMap::new(),
        });
    }
    out.context = context_line(v["context"].as_str().unwrap_or(""), passage);
    Ok(out)
}

/// Phase 41: whether a passage needs the model at all. A passage the table reader covers, with less than 200
/// characters of other text, does not (FR-K94).
pub fn needs_model(passage: &str, ontology: &Ontology) -> bool {
    let t = crate::records::read_tables(passage, ontology);
    t.facts == 0 || t.rest_chars >= 200
}

/// Phase 41: read one passage: the table reader's facts, merged with the model's reply when there is one. A reply
/// that fails the schema is an error only when the table reader found nothing; otherwise it is held.
pub fn read_passage(
    reply: Option<&str>,
    passage: &str,
    ontology: &Ontology,
) -> Result<Extraction, String> {
    let table = crate::records::read_tables(passage, ontology);
    let mut out = table.extraction;
    let Some(reply) = reply else {
        return Ok(out);
    };
    match parse_extraction_under(reply, passage, ontology) {
        Ok(m) => {
            if out.entities.is_empty() && out.relations.is_empty() {
                return Ok(Extraction {
                    held: [out.held, m.held].concat(),
                    ..m
                });
            }
            let mut keys: HashSet<String> = out.entities.iter().map(|e| e.key.clone()).collect();
            for e in m.entities {
                if keys.insert(e.key.clone()) {
                    out.entities.push(e);
                }
            }
            let mut seen: HashSet<(String, String, String)> = out
                .relations
                .iter()
                .map(|r| (r.source.clone(), r.predicate.clone(), r.target.clone()))
                .collect();
            for r in m.relations {
                if seen.insert((r.source.clone(), r.predicate.clone(), r.target.clone())) {
                    out.relations.push(r);
                }
            }
            out.context = m.context;
            out.quote_drops += m.quote_drops;
            for h in m.held {
                if out.held.len() < HELD_PER_PASSAGE {
                    out.held.push(h);
                }
            }
            Ok(out)
        }
        Err(why) if out.entities.is_empty() => Err(why),
        Err(why) => {
            out.hold("passage", String::new(), "reply_invalid", why, "");
            Ok(out)
        }
    }
}

/// Double every backslash in a JSON reply that does not start a valid escape (`\\"`, `\\\\`, `\\/`, `\\b`, `\\f`, `\\n`, `\\r`, `\\t`,
/// or `\\u` and four hex digits), so `\\emph{x}` and `\\%` survive as the characters the passage holds. Valid
/// escapes are left exactly as written.
pub fn repair_escapes(json: &str) -> String {
    let b: Vec<char> = json.chars().collect();
    let mut out = String::with_capacity(json.len() + 8);
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c != '\\' {
            out.push(c);
            i += 1;
            continue;
        }
        match b.get(i + 1) {
            Some('"') | Some('\\') | Some('/') | Some('b') | Some('f') | Some('n') | Some('r')
            | Some('t') => {
                out.push(c);
                out.push(b[i + 1]);
                i += 2;
            }
            Some('u')
                if b.len() >= i + 6 && b[i + 2..i + 6].iter().all(|h| h.is_ascii_hexdigit()) =>
            {
                out.extend(&b[i..i + 6]);
                i += 6;
            }
            _ => {
                out.push_str("\\\\");
                i += 1;
            }
        }
    }
    out
}

/// FR-K55: the quote as the passage states it, or `None`. The claimed sentence must occur in the passage after
/// whitespace is normalised on both sides; the stored form is the passage's own spacing, cut to 400 characters.
pub fn verified_quote(claimed: &str, passage: &str) -> Option<String> {
    let norm = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let (q, p) = (norm(claimed), norm(passage));
    if q.len() < 12 || !p.contains(&q) {
        return None;
    }
    Some(q.chars().take(400).collect())
}

/// FR-K53: the extractor's context line, kept only when it says something of its own. One sentence, cut to 200
/// characters; a line that merely repeats the passage's first words adds nothing to the index and is dropped.
pub fn context_line(claimed: &str, passage: &str) -> String {
    let line: String = claimed
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect();
    if line.chars().count() < 12 {
        return String::new();
    }
    // A line that opens the way the passage opens is the passage, not a description of it. Comparing the line's
    // first words against the passage's own opening catches it whether the line is shorter or longer.
    let opening: String = line
        .split_whitespace()
        .take(6)
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let passage_open = passage
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if !opening.is_empty() && passage_open.starts_with(&opening) {
        return String::new();
    }
    line
}

/// A stable record key for an entity of a knowledge base (so the same entity is upserted, never duplicated).
pub fn entity_id(kb: &str, key: &str) -> String {
    format!(
        "e{}",
        &hex(&Sha256::digest(format!("{kb}\0{key}").as_bytes()))[..24]
    )
}

/// A stable record key for a relation (source key, predicate, target key): repeats raise its weight.
pub fn relation_id(kb: &str, source: &str, predicate: &str, target: &str) -> String {
    format!(
        "r{}",
        &hex(&Sha256::digest(
            format!("{kb}\0{source}\0{predicate}\0{target}").as_bytes()
        ))[..24]
    )
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[derive(Debug, Clone)]
pub struct GraphConfig {
    /// OpenAI-compatible base URL of the extraction model (System 1's server), e.g. `http://127.0.0.1:8201/v1`.
    pub llm_url: String,
    pub model: String,
    pub max_tokens: usize,
    /// Two entities of the same type whose name vectors are at least this similar are one entity.
    pub merge_similarity: f64,
    /// Phase 39: passages of one document extracted at once. The replies are still stored in passage order, so the
    /// graph is the same as with one at a time (greedy decoding). Worth more than 1 only on an engine that batches
    /// concurrent requests (Peregrine, llama.cpp); Smiley Core serves one stream per model and queues them.
    pub concurrency: usize,
    /// Phase 39: send the extraction's JSON Schema as `response_format`, so an engine with constrained decoding
    /// (Peregrine, llama.cpp) can only write a reply that parses. An engine without it ignores the field.
    pub constrain: bool,
}

impl Default for GraphConfig {
    fn default() -> Self {
        Self {
            llm_url: String::new(),
            model: "system1".into(),
            max_tokens: 400,
            merge_similarity: 0.9,
            concurrency: 1,
            constrain: false,
        }
    }
}

#[derive(Clone)]
pub struct Extractor {
    http: reqwest::Client,
    pub cfg: GraphConfig,
    /// FR-K54: the types this extractor runs under, and the prompt built from them.
    ontology: Ontology,
    prompt: String,
}

/// One extraction call's result and cost.
pub struct ExtractCall {
    pub result: Result<Extraction, String>,
    pub completion_tokens: u64,
    pub ms: u64,
}

impl Extractor {
    pub fn new(cfg: GraphConfig) -> Extractor {
        Extractor::with_ontology(cfg, Ontology::default())
    }

    /// FR-K54: the extractor built for one knowledge base's ontology; its prompt is built from the types.
    pub fn with_ontology(cfg: GraphConfig, ontology: Ontology) -> Extractor {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(900))
            .build()
            .expect("HTTP client");
        let prompt = ontology.extraction_prompt();
        Extractor {
            http,
            cfg,
            ontology,
            prompt,
        }
    }

    pub fn ontology(&self) -> &Ontology {
        &self.ontology
    }

    /// Phase 48: one greedy JSON answer of the quick model (a plan, study questions). The schema is enforced only by an
    /// engine with constrained decoding, so the caller checks every part of the reply.
    pub async fn ask_json(
        &self,
        system: &str,
        user: &str,
        schema: Value,
        max_tokens: usize,
    ) -> Result<String, KbError> {
        let mut body = json!({
            "model": self.cfg.model,
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
            "temperature": 0, "max_tokens": max_tokens,
            "chat_template_kwargs": {"enable_thinking": false},
        });
        if self.cfg.constrain {
            body["response_format"] =
                json!({"type": "json_schema", "json_schema": {"name": "reply", "schema": schema}});
        }
        let down =
            |e: String| KbError::Unavailable(format!("the quick model is not available: {e}"));
        let resp = self
            .http
            .post(format!(
                "{}/chat/completions",
                self.cfg.llm_url.trim_end_matches('/')
            ))
            .timeout(Duration::from_secs(180))
            .json(&body)
            .send()
            .await
            .map_err(|e| down(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(down(format!("it answered {}", resp.status())));
        }
        let v: Value = resp.json().await.map_err(|e| down(e.to_string()))?;
        Ok(v.pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string())
    }

    /// Extract one passage (greedy, thinking off) under the ontology this extractor was built with. Network errors
    /// are `Err`; a reply that fails the schema is an `Ok` call whose `result` is the reason (the passage is then
    /// skipped, not retried).
    pub async fn extract(&self, passage: &str) -> Result<ExtractCall, KbError> {
        self.extract_with(passage, &self.ontology, &self.prompt)
            .await
    }

    /// FR-K54: extract under a knowledge base's own ontology. The prompt is built by the caller once per document
    /// (`Ontology::extraction_prompt`), not once per passage.
    pub async fn extract_with(
        &self,
        passage: &str,
        ontology: &Ontology,
        prompt: &str,
    ) -> Result<ExtractCall, KbError> {
        let t0 = std::time::Instant::now();
        // FR-K94: a passage the table reader covers is read without the model.
        if !needs_model(passage, ontology) {
            return Ok(ExtractCall {
                result: read_passage(None, passage, ontology),
                completion_tokens: 0,
                ms: t0.elapsed().as_millis() as u64,
            });
        }
        let mut body = json!({
            "model": self.cfg.model,
            "messages": [{"role": "system", "content": prompt}, {"role": "user", "content": format!("Passage:\n{}", extraction_input(passage))}],
            "temperature": 0, "max_tokens": self.cfg.max_tokens,
            "chat_template_kwargs": {"enable_thinking": false},
        });
        if self.cfg.constrain {
            body["response_format"] = json!({"type": "json_schema",
                "json_schema": {"name": "extraction", "schema": ontology.constrained_schema()}});
        }
        let resp = self
            .http
            .post(format!(
                "{}/chat/completions",
                self.cfg.llm_url.trim_end_matches('/')
            ))
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                KbError::Unavailable(format!("the extraction model is not reachable: {e}"))
            })?;
        let status = resp.status();
        let v: Value = resp.json().await.map_err(|e| {
            KbError::Store(format!(
                "bad reply from the extraction model ({status}): {e}"
            ))
        })?;
        if !status.is_success() {
            return Err(KbError::Store(format!(
                "the extraction model refused the request ({status})"
            )));
        }
        let text = v
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .unwrap_or("");
        Ok(ExtractCall {
            result: read_passage(Some(text), passage, ontology),
            completion_tokens: v
                .pointer("/usage/completion_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            ms: t0.elapsed().as_millis() as u64,
        })
    }
}

/// Louvain community detection (Blondel et al. 2008) on an undirected weighted graph of `n` nodes. Returns a community
/// index per node, numbered from 0 by size (largest first). Deterministic: nodes are visited in index order.
pub fn louvain(n: usize, edges: &[(usize, usize, f64)]) -> Vec<usize> {
    // `node_of[i]`: the current super-node of original node i.
    let mut node_of: Vec<usize> = (0..n).collect();
    let mut level_edges: Vec<(usize, usize, f64)> = edges
        .iter()
        .filter(|e| e.0 < n && e.1 < n)
        .copied()
        .collect();
    let mut m = n;
    loop {
        let comm = one_level(m, &level_edges);
        let distinct = {
            let mut c = comm.clone();
            c.sort_unstable();
            c.dedup();
            c.len()
        };
        for x in node_of.iter_mut() {
            *x = comm[*x];
        }
        if distinct == m {
            break;
        }
        // Aggregate: communities become nodes, edge weights summed (self-loops keep internal weight).
        let mut agg: HashMap<(usize, usize), f64> = HashMap::new();
        for &(a, b, w) in &level_edges {
            let (x, y) = (comm[a].min(comm[b]), comm[a].max(comm[b]));
            *agg.entry((x, y)).or_default() += w;
        }
        level_edges = agg.into_iter().map(|((a, b), w)| (a, b, w)).collect();
        level_edges.sort_by_key(|e| (e.0, e.1));
        m = distinct;
    }
    // Renumber by size, largest first.
    let mut size: HashMap<usize, usize> = HashMap::new();
    for &c in &node_of {
        *size.entry(c).or_default() += 1;
    }
    let mut order: Vec<(usize, usize)> = size.into_iter().collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let rank: HashMap<usize, usize> = order
        .iter()
        .enumerate()
        .map(|(i, (c, _))| (*c, i))
        .collect();
    node_of.into_iter().map(|c| rank[&c]).collect()
}

/// One Louvain pass: local moves until no node improves modularity; communities numbered 0..k densely.
fn one_level(n: usize, edges: &[(usize, usize, f64)]) -> Vec<usize> {
    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    let mut k = vec![0.0f64; n];
    let mut m2 = 0.0;
    for &(a, b, w) in edges {
        if a == b {
            k[a] += 2.0 * w;
            m2 += 2.0 * w;
            adj[a].push((a, 2.0 * w));
            continue;
        }
        adj[a].push((b, w));
        adj[b].push((a, w));
        k[a] += w;
        k[b] += w;
        m2 += 2.0 * w;
    }
    let mut comm: Vec<usize> = (0..n).collect();
    if m2 == 0.0 {
        return comm;
    }
    let mut tot = k.clone();
    let mut improved = true;
    let mut rounds = 0;
    while improved && rounds < 50 {
        improved = false;
        rounds += 1;
        for i in 0..n {
            let ci = comm[i];
            let mut w_to: HashMap<usize, f64> = HashMap::new();
            for &(j, w) in &adj[i] {
                if j != i {
                    *w_to.entry(comm[j]).or_default() += w;
                }
            }
            tot[ci] -= k[i];
            let gain = |c: usize, wic: f64| wic - tot[c] * k[i] / m2;
            let mut best = (ci, gain(ci, *w_to.get(&ci).unwrap_or(&0.0)));
            let mut cands: Vec<(usize, f64)> = w_to.into_iter().collect();
            cands.sort_by_key(|x| x.0);
            for (c, wic) in cands {
                let g = gain(c, wic);
                if g > best.1 + 1e-12 {
                    best = (c, g);
                }
            }
            tot[best.0] += k[i];
            if best.0 != ci {
                comm[i] = best.0;
                improved = true;
            }
        }
    }
    let mut ids: HashMap<usize, usize> = HashMap::new();
    comm.iter()
        .map(|c| {
            let l = ids.len();
            *ids.entry(*c).or_insert(l)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_merge_spelling_variants() {
        assert_eq!(entity_key("The KV-cache"), "kv cache");
        assert_eq!(entity_key("kv cache"), "kv cache");
        assert_eq!(entity_key("Qwen3-8B"), "qwen3 8b");
        assert_eq!(entity_key("vLLM"), "vllm");
        assert_eq!(entity_key("Qwen3.5"), "qwen3.5");
        assert_eq!(entity_key("the"), "the");
        assert_eq!(entity_key("The Acme Ltd."), "acme");
        assert_eq!(entity_key("Inc"), "inc");
        assert_ne!(entity_id("kb1", "vllm"), entity_id("kb2", "vllm"));
        assert!(entity_id("kb1", "vllm").starts_with('e'));
    }

    #[test]
    fn extraction_from_the_measured_reply() {
        let q1 =
            "To address this, PagedAttention is inspired by virtual memory and paging techniques.";
        let q2 = "vLLM uses it and is compared to Orca.";
        let reply = format!(
            r#"Here: {{"context":"How PagedAttention came about and what uses it.","entities":[{{"name":"PagedAttention","type":"algorithm"}},{{"name":"vLLM","type":"system"}},{{"name":"vllm","type":"system"}},{{"name":"Orca","type":"model"}}],"relations":[{{"source":"PagedAttention","predicate":"inspired_by","target":"virtual memory and paging techniques","quote":"{q1}"}},{{"source":"vLLM","predicate":"uses","target":"PagedAttention","quote":"{q2}"}},{{"source":"vLLM","predicate":"compared_to","target":"Orca","quote":"{q2}"}},{{"source":"vLLM","predicate":"uses","target":"PagedAttention","quote":"{q2}"}},{{"source":"vLLM","predicate":"is","target":"vLLM","quote":"{q2}"}}]}} trailing"#
        );
        let reply = reply.as_str();
        let passage = "To address this, PagedAttention is inspired by virtual memory and paging techniques. vLLM uses it \
                       and is compared to Orca. The system is fast.";
        let x = parse_extraction(reply, passage).unwrap();
        let names: Vec<&str> = x.entities.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "PagedAttention",
                "vLLM",
                "Orca",
                "virtual memory and paging techniques"
            ]
        );
        assert_eq!(x.entities[0].kind, "method");
        assert_eq!(x.entities[3].kind, "concept");
        assert_eq!(x.relations.len(), 3, "{:?}", x.relations);
        assert_eq!(x.relations[0].predicate, "inspired by");
        assert_eq!(
            x.relations[0].target,
            "virtual memory and paging techniques"
        );
        // FR-K53, FR-K55: the context line and a quote the passage really contains.
        assert_eq!(x.context, "How PagedAttention came about and what uses it.");
        assert_eq!(x.relations[0].quote, q1);
        assert_eq!(x.quote_drops, 0);
    }

    /// FR-K55, SR-K10: a relation is kept only with a sentence the passage states, and a drop is counted.
    #[test]
    fn a_relation_without_a_real_quote_is_dropped_and_counted() {
        let passage = "The gateway reaches SurrealDB over HTTP on port 8300.";
        let reply = r#"{"entities":[{"name":"gateway","type":"system"},{"name":"SurrealDB","type":"system"}],
            "relations":[{"source":"gateway","predicate":"reaches","target":"SurrealDB","quote":"The gateway reaches SurrealDB over HTTP on port 8300."},
                         {"source":"SurrealDB","predicate":"stores","target":"gateway","quote":"SurrealDB stores every passage of the knowledge base."},
                         {"source":"gateway","predicate":"uses","target":"SurrealDB"}]}"#;
        let x = parse_extraction(reply, passage).unwrap();
        // Phase 41 (FR-K90): a relation with no quote is read from the sentence that names both ends.
        assert_eq!(x.relations.len(), 2, "{:?}", x.relations);
        assert_eq!(x.relations[0].predicate, "reaches");
        assert_eq!(x.relations[0].accepted_by, "quote");
        assert_eq!(x.relations[1].predicate, "uses");
        assert_eq!(x.relations[1].accepted_by, "sentence");
        assert_eq!(x.quote_drops, 1, "an invented quote");
        assert_eq!(x.held.len(), 1);
        assert_eq!(x.held[0].reason, "evidence_not_found");
        assert_eq!(x.held[0].name, "SurrealDB -> stores -> gateway");

        // Whitespace differs, the words do not: that is the same sentence.
        assert_eq!(
            verified_quote(
                "The  gateway\n reaches SurrealDB over HTTP on port 8300.",
                passage
            ),
            Some("The gateway reaches SurrealDB over HTTP on port 8300.".to_string())
        );
        assert_eq!(verified_quote("short", passage), None);
        assert_eq!(verified_quote("", passage), None);
    }

    /// FR-K53: a context line that only repeats the passage's opening adds nothing to the index.
    #[test]
    fn a_context_line_must_say_something_of_its_own() {
        let passage = "The gateway reaches SurrealDB over HTTP on port 8300.";
        assert_eq!(
            context_line("What the gateway talks to.", passage),
            "What the gateway talks to."
        );
        assert_eq!(
            context_line("The gateway reaches SurrealDB over HTTP", passage),
            ""
        );
        assert_eq!(context_line("too short", passage), "");
    }

    /// A quote copied out of LaTeX source has bare backslashes; the reply must still parse and the quote still verify.
    #[test]
    fn a_reply_with_bare_backslashes_is_repaired_not_lost() {
        let passage = r"The gate is \emph{derived, not tuned}, and it costs 5\% of the budget.";
        let reply = r#"{"context":"What the gate is.","entities":[{"name":"gate","type":"system"},{"name":"budget","type":"concept"}],
            "relations":[{"source":"gate","predicate":"costs","target":"budget","quote":"The gate is \emph{derived, not tuned}, and it costs 5\% of the budget."}]}"#;
        assert!(
            serde_json::from_str::<Value>(reply).is_err(),
            "the fixture is invalid JSON on purpose"
        );
        let x = parse_extraction(reply, passage).expect("repaired");
        assert_eq!(x.relations.len(), 1, "{:?}", x);
        assert_eq!(x.quote_drops, 0);
        // Valid escapes are left alone.
        assert_eq!(
            repair_escapes(r#"{"a":"x\ny\"z\\w\u00e9"}"#),
            r#"{"a":"x\ny\"z\\w\u00e9"}"#
        );
        assert_eq!(repair_escapes(r"\q"), r"\\q");
    }

    /// FR-K54: the types are data; the prompt is built from them and a type outside them is mapped onto one inside.
    #[test]
    fn the_ontology_builds_the_prompt_and_bounds_the_types() {
        let o = Ontology::default();
        assert!(o
            .extraction_prompt()
            .contains("system (a program, service or piece of software)"));
        assert!(o.extraction_prompt().contains("\"quote\""));
        assert_eq!(o.hash().len(), 16);
        let mine = Ontology::from_types(vec![
            ("ship".into(), "a named vessel".into()),
            ("port".into(), "a place a ship calls at".into()),
        ]);
        assert!(mine.validate().is_ok());
        assert!(Ontology::from_types(vec![]).validate().is_err());
        assert!(Ontology::from_types(vec![("Bad Name".into(), "x".into())])
            .validate()
            .is_err());
        assert!(
            Ontology::from_types(vec![("a".into(), "x".into()), ("a".into(), "y".into())])
                .validate()
                .is_err()
        );
        assert_ne!(mine.hash(), o.hash());
        assert!(mine.extraction_prompt().contains("ship (a named vessel)"));
        assert!(!mine.extraction_prompt().contains("organization"));
        // "system" is not in this ontology, so it falls to the last declared type.
        let x = parse_extraction_under(
            r#"{"entities":[{"name":"Endeavour","type":"system"}],"relations":[]}"#,
            "Endeavour sailed in 1768.",
            &mine,
        )
        .unwrap();
        assert_eq!(x.entities[0].kind, "port");
        // FR-K85 (the Phase 41 fix): a type the ontology declares survives. It used to become the catch-all.
        let x = parse_extraction_under(
            r#"{"entities":[{"name":"Endeavour","type":"Ship"},{"name":"Plymouth","type":"port"}],"relations":[]}"#,
            "Endeavour sailed from Plymouth in 1768.",
            &mine,
        )
        .unwrap();
        assert_eq!(x.entities[0].kind, "ship");
        assert_eq!(x.entities[1].kind, "port");
    }

    #[test]
    fn bad_replies_are_refused() {
        assert!(parse_extraction("no json", "").is_err());
        assert!(parse_extraction(r#"{"entities": "x"}"#, "")
            .unwrap_err()
            .contains("schema"));
        assert!(parse_extraction(r#"{"relations": []}"#, "")
            .unwrap_err()
            .contains("schema"));
        assert!(parse_extraction(r#"{"entities": [{"name": ""}]}"#, "").is_err());
        assert!(
            parse_extraction(r#"{"entities": [], "relations": [{"source": "a"}]}"#, "").is_err()
        );
    }

    #[test]
    fn entities_must_be_in_the_passage_and_specific() {
        let reply = r#"{"entities":[{"name":"LLVM","type":"system"},{"name":"Rust compiler","type":"system"},{"name":"SurrealDB","type":"system"},{"name":"system","type":"concept"},{"name":"the gateway","type":"system"}],
            "relations":[{"source":"gateway","predicate":"reaches","target":"SurrealDB","quote":"The gateway reaches SurrealDB over HTTP."},{"source":"Rust compiler","predicate":"uses","target":"LLVM","quote":"The gateway reaches SurrealDB over HTTP."}]}"#;
        let x = parse_extraction(
            reply,
            "The gateway reaches SurrealDB over HTTP. The system is local.",
        )
        .unwrap();
        let names: Vec<&str> = x.entities.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["SurrealDB", "the gateway"]);
        assert_eq!(x.relations.len(), 1);
        assert_eq!(
            extraction_input("# Title\n\nBody line\n## Sub\nMore"),
            "Body line\nMore"
        );
    }

    fn papers() -> Ontology {
        Ontology::from_any(&json!({
            "entity_types": [
                {"name": "Paper", "description": "a research paper"},
                {"name": "Author", "description": "a person who wrote a paper"},
                {"name": "Institution", "description": "a university or lab"},
                {"name": "Method", "description": "a technique"}],
            "relation_types": [
                {"name": "AUTHORED", "description": "author wrote paper", "source": "Author", "target": "Paper"},
                {"name": "AFFILIATED_WITH", "description": "author works at", "source": "Author", "target": "Institution", "cardinality": "n:1"},
                {"name": "EXTENDS", "description": "method builds on method", "source": "Method", "target": "Method"},
                {"name": "PROPOSES", "description": "paper introduces method", "source": "Paper", "target": "Method"}]
        }))
        .unwrap()
        .0
    }

    /// FR-K87, FR-K88, FR-K90, FR-K92 on one reply under a strict ontology.
    #[test]
    fn a_typed_ontology_checks_direction_types_evidence_and_short_names() {
        let passage = "TideNet: Lightweight Segmentation was written by Mireille Okonjo. Okonjo works at the Halden \
                       Institute and at Northgate University. TideNet builds on U-Lattice. The paper proposes TideNet.";
        let reply = r#"{"context":"A paper.","entities":[
            {"name":"TideNet: Lightweight Segmentation","type":"Paper"},{"name":"Mireille Okonjo","type":"Author"},
            {"name":"Okonjo","type":"Author"},{"name":"Halden Institute","type":"Institution"},
            {"name":"Northgate University","type":"Institution"},{"name":"TideNet","type":"Method"},
            {"name":"U-Lattice","type":"Method"},{"name":"Halden","type":"Venue"}],
          "relations":[
            {"source":"TideNet: Lightweight Segmentation","predicate":"AUTHORED","target":"Mireille Okonjo","quote":"TideNet: Lightweight Segmentation was written by Mireille Okonjo."},
            {"source":"Okonjo","predicate":"affiliated with","target":"Halden Institute","quote":"Okonjo works at the Halden Institute"},
            {"source":"Okonjo","predicate":"affiliated_with","target":"Northgate University","quote":"Okonjo works at the Halden Institute and at Northgate University."},
            {"source":"U-Lattice","predicate":"extended by","target":"TideNet","quote":"TideNet builds on U-Lattice."},
            {"source":"Halden Institute","predicate":"authored","target":"TideNet","quote":"TideNet builds on U-Lattice."},
            {"source":"Mireille Okonjo","predicate":"likes","target":"U-Lattice","quote":"TideNet builds on U-Lattice."}]}"#;
        let x = parse_extraction_under(reply, passage, &papers()).unwrap();
        let rels: Vec<(&str, &str, &str, &str)> = x
            .relations
            .iter()
            .map(|r| {
                (
                    r.source.as_str(),
                    r.predicate.as_str(),
                    r.target.as_str(),
                    r.accepted_by.as_str(),
                )
            })
            .collect();
        // Reversed ends turned round; the passive "extended by" read the other way.
        assert_eq!(
            rels,
            [
                (
                    "mireille okonjo",
                    "authored",
                    "tidenet lightweight segmentation",
                    "quote"
                ),
                ("tidenet", "extends", "u lattice", "quote"),
            ],
            "{:#?}",
            x.held
        );
        // "Okonjo" is Mireille Okonjo; the paper title's label "TideNet" is not merged (another type has that name).
        let okonjo = x
            .entities
            .iter()
            .find(|e| e.key == "mireille okonjo")
            .unwrap();
        assert_eq!(okonjo.aliases, ["Okonjo"]);
        assert!(x.entities.iter().all(|e| e.key != "okonjo"));
        let reasons: Vec<(&str, &str)> = x
            .held
            .iter()
            .map(|h| (h.reason.as_str(), h.name.as_str()))
            .collect();
        assert!(
            reasons.contains(&("type_conflict", "Halden")),
            "{reasons:?}"
        );
        assert!(reasons
            .iter()
            .any(|r| r.0 == "type_conflict" && r.1.contains("authored")));
        assert!(reasons
            .iter()
            .any(|r| r.0 == "type_conflict" && r.1.contains("likes")));
        // Two institutions for a single-valued relation: both held as a conflict.
        assert_eq!(
            reasons.iter().filter(|r| r.0 == "conflict").count(),
            2,
            "{reasons:?}"
        );
    }

    #[test]
    fn an_untyped_end_takes_the_relations_type_and_open_mode_keeps_free_predicates() {
        let mut o = papers();
        o.mode = Some(OntoMode::Open);
        let passage = "Mireille Okonjo wrote TideNet. TideNet is fast and runs on GPUs.";
        let reply = r#"{"entities":[{"name":"Mireille Okonjo","type":"person"}],
            "relations":[{"source":"Mireille Okonjo","predicate":"authored","target":"TideNet","quote":"Mireille Okonjo wrote TideNet."},
                         {"source":"TideNet","predicate":"runs on","target":"GPUs","quote":"TideNet is fast and runs on GPUs."}]}"#;
        let x = parse_extraction_under(reply, passage, &o).unwrap();
        assert_eq!(x.relations.len(), 2, "{:?}", x.held);
        assert_eq!(x.relations[1].predicate, "runs on");
        let kinds: Vec<(&str, &str)> = x
            .entities
            .iter()
            .map(|e| (e.name.as_str(), e.kind.as_str()))
            .collect();
        // "person" maps onto nothing declared here, so open mode leaves it untyped and the relation types both ends;
        // an end no declared relation types gets the catch-all.
        assert_eq!(
            kinds,
            [
                ("Mireille Okonjo", "author"),
                ("TideNet", "paper"),
                ("GPUs", "method")
            ]
        );
    }

    #[test]
    fn a_table_passage_is_read_without_the_model_and_merged_with_it() {
        let o = papers();
        let passage =
            "| Author | Affiliation |\n|---|---|\n| Elena Marchetti | Verdana University |\n";
        assert!(!needs_model(passage, &o));
        let x = read_passage(None, passage, &o).unwrap();
        assert_eq!(x.relations.len(), 1);
        assert_eq!(x.relations[0].predicate, "affiliated_with");
        let passage = format!("{passage}\nElena Marchetti wrote Soil Maps, a paper on remote sensing that the team spent two full seasons preparing in the field, with help from many local farmers and students who sampled every plot by hand and wrote down what they found.");
        assert!(needs_model(&passage, &o));
        let reply = r#"{"entities":[{"name":"Elena Marchetti","type":"author"},{"name":"Soil Maps","type":"paper"}],
            "relations":[{"source":"Elena Marchetti","predicate":"authored","target":"Soil Maps","quote":"Elena Marchetti wrote Soil Maps"}]}"#;
        let x = read_passage(Some(reply), &passage, &o).unwrap();
        assert_eq!(x.relations.len(), 2);
        assert_eq!(
            x.entities
                .iter()
                .filter(|e| e.key == "elena marchetti")
                .count(),
            1
        );
        let x = read_passage(Some("not json"), &passage, &o).unwrap();
        assert_eq!(x.held[0].reason, "reply_invalid");
        assert!(read_passage(Some("not json"), "plain prose", &o).is_err());
    }

    #[test]
    fn louvain_finds_two_cliques_joined_by_one_edge() {
        let mut e = Vec::new();
        for (a, b) in [(0, 1), (0, 2), (1, 2), (0, 3), (1, 3), (2, 3)] {
            e.push((a, b, 1.0));
            e.push((a + 4, b + 4, 1.0));
        }
        e.push((3, 4, 1.0));
        let c = louvain(9, &e); // node 8 is isolated
        assert!(c[0] == c[1] && c[1] == c[2] && c[2] == c[3]);
        assert!(c[4] == c[5] && c[5] == c[6] && c[6] == c[7]);
        assert_ne!(c[0], c[4]);
        assert_ne!(c[8], c[0]);
        assert_eq!(c[8], 2, "the singleton is the smallest community");
        assert_eq!(louvain(3, &[]), vec![0, 1, 2]);
    }
}
