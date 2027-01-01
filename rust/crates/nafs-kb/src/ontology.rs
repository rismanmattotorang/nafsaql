//! The ontology of one knowledge base (FR-K54, Phase 41 FR-K83..K88): entity types with synonyms and properties,
//! relation types with a source and a target type, and a mode. Version 1 (`{"types": [...]}`) is still read and
//! means "entity types only, free predicates".
//!
//! The relation types, domain and range, synonyms, cardinality and the strict mode follow the schema model of Ontology
//! Anything (github.com/gogoymh/ontology-anything @ e8d4632, Apache-2.0, `src/schema/mod.rs`); the code is our own.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// The default ontology (FR-K54): the entity types a knowledge base starts from, each with the one-line definition
/// that reaches the extraction prompt. A base may replace it; the types are data, not a branch in the code.
///
/// Measured on the quick model (Qwen3-1.7B) in Phase 3: objects with one worked example on an unrelated topic give
/// valid, faithful JSON; a description per extracted item costs 2.4x the output tokens, and arrays or line formats
/// made the model copy the template.
pub const DEFAULT_TYPES: [(&str, &str); 8] = [
    ("system", "a program, service or piece of software"),
    ("model", "a trained model or model family"),
    ("method", "a technique, algorithm or procedure"),
    ("dataset", "a named collection of data"),
    ("metric", "a measure or score"),
    ("person", "a named individual"),
    ("organization", "a company, institution or group"),
    ("concept", "anything else the passage names specifically"),
];

/// A typed property of an entity type (FR-K83). Filled from tables (FR-K94).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OntoProperty {
    #[serde(rename = "type", default = "string_kind")]
    pub kind: String,
    #[serde(rename = "enum", default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
}

fn string_kind() -> String {
    "string".into()
}

/// One entity type of an ontology: its name as the model writes it, and the definition the prompt carries.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OntoType {
    pub name: String,
    pub definition: String,
    /// Words the model may write for this type ("researcher" for `author`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, OntoProperty>,
}

/// A relation type (FR-K83): from an entity of type `source` to one of type `target` (`*` is any type).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OntoRelation {
    pub name: String,
    pub definition: String,
    pub source: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
    /// `many` (default) or `one`: a source has at most one target (FR-K88).
    #[serde(default = "many", skip_serializing_if = "is_many")]
    pub cardinality: String,
}

fn many() -> String {
    "many".into()
}
fn is_many(s: &String) -> bool {
    s == "many"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OntoMode {
    /// Types are mapped onto the declared ones (the last is the catch-all); undeclared predicates are kept as written.
    Open,
    /// Only declared types and relation types are stored; the rest is held with a reason.
    Strict,
}

/// FR-K54, FR-K83: the ontology of one knowledge base — the types a build runs under, as data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ontology {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<OntoMode>,
    /// In the order they reach the prompt; the last one is the catch-all a stray type is mapped onto.
    pub types: Vec<OntoType>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<OntoRelation>,
}

impl Default for Ontology {
    fn default() -> Self {
        Ontology::from_types(
            DEFAULT_TYPES
                .iter()
                .map(|(t, d)| (t.to_string(), d.to_string()))
                .collect(),
        )
    }
}

/// Lower case, letters and digits only: how type and relation names are compared (`ActionItem` = `action_item`).
pub fn fold(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// `PascalCase`, `UPPER_SNAKE` or `Two Words` as `snake_case`.
pub fn snake(s: &str) -> String {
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

/// The built-in synonym table of Phase 3, onto the default type names. `None` when the word is not in it.
fn builtin_type(t: &str) -> Option<&'static str> {
    Some(match t {
        "system" | "software" | "tool" | "framework" | "library" | "engine" | "service" => "system",
        "model" => "model",
        "method" | "algorithm" | "technique" | "approach" | "architecture" | "module" => "method",
        "dataset" | "benchmark" | "corpus" | "data" => "dataset",
        "metric" | "measure" | "score" | "quantity" => "metric",
        "person" | "author" | "researcher" | "people" => "person",
        "organization" | "organisation" | "company" | "institution" | "university" | "lab"
        | "team" => "organization",
        "concept" => "concept",
        _ => return None,
    })
}

/// A folded verb phrase without its inflection on the first word's end: "extended" and "extends" share "extend".
fn verb_root(f: &str) -> String {
    for suffix in ["ing", "ed", "es", "s"] {
        if let Some(r) = f.strip_suffix(suffix) {
            if r.len() >= 4 {
                return r.to_string();
            }
        }
    }
    f.to_string()
}

fn valid_name(s: &str, max: usize, dash: bool) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || dash && c == '-')
        && s.chars().next().is_some_and(|c| c.is_ascii_lowercase())
}

/// How a predicate the model wrote maps onto a relation type.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RelationMatch<'a> {
    pub relation: &'a OntoRelation,
    /// The model wrote the passive ("authored by"): source and target are the other way round.
    pub passive: bool,
}

impl Ontology {
    /// A version 1 ontology from (name, definition) pairs.
    pub fn from_types(types: Vec<(String, String)>) -> Ontology {
        Ontology {
            version: None,
            mode: None,
            types: types
                .into_iter()
                .map(|(name, definition)| OntoType {
                    name,
                    definition,
                    ..OntoType::default()
                })
                .collect(),
            relations: Vec::new(),
        }
    }

    /// The mode in force: as set, else `open` without relation types and `strict` with them (FR-K83).
    pub fn mode(&self) -> OntoMode {
        self.mode.unwrap_or(if self.relations.is_empty() {
            OntoMode::Open
        } else {
            OntoMode::Strict
        })
    }

    /// Whether this ontology says nothing a version 1 ontology could not.
    fn is_v1(&self) -> bool {
        self.relations.is_empty()
            && self.mode.is_none()
            && self
                .types
                .iter()
                .all(|t| t.synonyms.is_empty() && t.properties.is_empty())
    }

    /// The sha256 of the ontology as the prompt and the checks see it, recorded with every extraction (FR-K93) so a
    /// graph says what it was built under. A version 1 ontology keeps its Phase 21 hash.
    pub fn hash(&self) -> String {
        let mut joined = self
            .types
            .iter()
            .map(|t| format!("{}={}", t.name, t.definition))
            .collect::<Vec<_>>()
            .join(";");
        if !self.is_v1() {
            let canon =
                json!({ "mode": self.mode(), "types": self.types, "relations": self.relations });
            joined.push('\n');
            joined.push_str(&canon.to_string());
        }
        hex(&Sha256::digest(joined.as_bytes()))[..16].to_string()
    }

    /// Whether a type name is one of ours.
    pub fn has(&self, t: &str) -> bool {
        self.types.iter().any(|x| x.name == t)
    }

    /// The type a stray type is mapped onto in open mode: the last declared one.
    pub fn catch_all(&self) -> String {
        self.types
            .last()
            .map(|t| t.name.clone())
            .unwrap_or_else(|| "concept".into())
    }

    /// FR-K85: the declared type a type the model wrote stands for, by name, synonym, then the built-in table.
    pub fn map_type(&self, written: &str) -> Option<String> {
        let f = fold(written);
        if f.is_empty() {
            return None;
        }
        if let Some(t) = self.types.iter().find(|t| fold(&t.name) == f) {
            return Some(t.name.clone());
        }
        if let Some(t) = self
            .types
            .iter()
            .find(|t| t.synonyms.iter().any(|s| fold(s) == f))
        {
            return Some(t.name.clone());
        }
        let b = builtin_type(&written.trim().to_lowercase())?;
        self.has(b).then(|| b.to_string())
    }

    /// FR-K87: the relation type a predicate stands for: its name or a synonym, or the passive "<name> by".
    pub fn map_relation(&self, predicate: &str) -> Option<RelationMatch<'_>> {
        // By name or synonym, folded; then by verb root, so "extended" finds `extends` and "authors" `authored`.
        let find = |p: &str| {
            let f = fold(p);
            if f.is_empty() {
                return None;
            }
            let names = |r: &'_ OntoRelation| {
                std::iter::once(fold(&r.name))
                    .chain(r.synonyms.iter().map(|s| fold(s)))
                    .collect::<Vec<_>>()
            };
            self.relations
                .iter()
                .find(|r| names(r).contains(&f))
                .or_else(|| {
                    let root = verb_root(&f);
                    self.relations
                        .iter()
                        .find(|r| names(r).iter().any(|n| verb_root(n) == root))
                })
        };
        if let Some(r) = find(predicate) {
            return Some(RelationMatch {
                relation: r,
                passive: false,
            });
        }
        let p = predicate.trim().to_lowercase();
        let stem = p
            .strip_suffix(" by")
            .or_else(|| p.strip_suffix("_by"))?
            .trim_start_matches("is ")
            .trim_start_matches("was ");
        find(stem).map(|r| RelationMatch {
            relation: r,
            passive: true,
        })
    }

    /// FR-K83: what an ontology a person submits must satisfy.
    pub fn validate(&self) -> Result<(), String> {
        if self.types.is_empty() || self.types.len() > 24 {
            return Err("an ontology has between 1 and 24 types".into());
        }
        let mut seen = std::collections::HashSet::new();
        for t in &self.types {
            if !valid_name(&t.name, 32, true) {
                return Err(format!(
                    "type name \"{}\" must be lower-case letters, digits, _ or -, starting with a letter",
                    t.name
                ));
            }
            if !seen.insert(t.name.as_str()) {
                return Err(format!("type \"{}\" is listed twice", t.name));
            }
            if t.definition.trim().is_empty() || t.definition.chars().count() > 200 {
                return Err(format!(
                    "type \"{}\" needs a definition of 1 to 200 characters",
                    t.name
                ));
            }
            if t.synonyms.len() > 8
                || t.synonyms
                    .iter()
                    .any(|s| s.trim().is_empty() || s.chars().count() > 40)
            {
                return Err(format!(
                    "type \"{}\" may have up to 8 synonyms of 1 to 40 characters",
                    t.name
                ));
            }
            if t.properties.len() > 12 {
                return Err(format!("type \"{}\" may have up to 12 properties", t.name));
            }
            for (pn, p) in &t.properties {
                if !valid_name(pn, 40, false) {
                    return Err(format!(
                        "property \"{pn}\" of \"{}\" must be lower-case letters, digits or _",
                        t.name
                    ));
                }
                if !matches!(
                    p.kind.as_str(),
                    "string" | "integer" | "number" | "boolean" | "date"
                ) {
                    return Err(format!(
                        "property \"{pn}\" has type \"{}\"; use string, integer, number, boolean or date",
                        p.kind
                    ));
                }
            }
        }
        if self.relations.len() > 32 {
            return Err("an ontology has at most 32 relation types".into());
        }
        let mut rseen = std::collections::HashSet::new();
        for r in &self.relations {
            if !valid_name(&r.name, 40, false) {
                return Err(format!(
                    "relation name \"{}\" must be lower-case letters, digits or _, starting with a letter",
                    r.name
                ));
            }
            if self.has(&r.name) {
                return Err(format!(
                    "relation \"{}\" has the name of an entity type",
                    r.name
                ));
            }
            if !rseen.insert(r.name.as_str()) {
                return Err(format!("relation \"{}\" is listed twice", r.name));
            }
            if r.definition.trim().is_empty() || r.definition.chars().count() > 200 {
                return Err(format!(
                    "relation \"{}\" needs a definition of 1 to 200 characters",
                    r.name
                ));
            }
            for end in [&r.source, &r.target] {
                if end != "*" && !self.has(end) {
                    return Err(format!(
                        "relation \"{}\" refers to \"{end}\", which is not a declared type",
                        r.name
                    ));
                }
            }
            if !matches!(r.cardinality.as_str(), "many" | "one") {
                return Err(format!(
                    "relation \"{}\": cardinality is \"many\" or \"one\"",
                    r.name
                ));
            }
            if r.synonyms.len() > 8 {
                return Err(format!("relation \"{}\" may have up to 8 synonyms", r.name));
            }
        }
        Ok(())
    }

    fn types_line(&self) -> String {
        self.types
            .iter()
            .map(|t| {
                if t.synonyms.is_empty() {
                    format!("{} ({})", t.name, t.definition.trim())
                } else {
                    format!(
                        "{} ({}; also called {})",
                        t.name,
                        t.definition.trim(),
                        t.synonyms.join(", ")
                    )
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The extraction prompt built from this ontology (FR-K53..K55, FR-K86). Without relation types it is the Phase 21
    /// prompt, unchanged.
    pub fn extraction_prompt(&self) -> String {
        let types = self.types_line();
        let names = self
            .types
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        if self.relations.is_empty() {
            // The worked example is typed with this ontology's own first type: an example naming a type the ontology
            // does not declare teaches the model to write one we would have to map away.
            let any = self
                .types
                .first()
                .map(|t| t.name.as_str())
                .unwrap_or("concept");
            return format!(
                r#"You extract a knowledge graph from one passage and reply with one JSON object only.

Example passage: "The Rust compiler, maintained by the Rust Foundation, uses LLVM to generate machine code."
Example reply: {{"context":"How the Rust compiler is maintained and what it generates code with.","entities":[{{"name":"Rust compiler","type":"{any}"}},{{"name":"Rust Foundation","type":"{any}"}},{{"name":"LLVM","type":"{any}"}}],"relations":[{{"source":"Rust Foundation","predicate":"maintains","target":"Rust compiler","quote":"The Rust compiler, maintained by the Rust Foundation, uses LLVM to generate machine code."}}]}}

Rules: "context" is one sentence saying what this passage is about, in the document's own terms. Entities are the specific things the passage names; "type" is one of: {names}. The types mean: {types}. Each relation joins two listed entities with a short lower-case verb phrase, and "quote" is the sentence of the passage that states it, copied word for word. Only facts stated in the passage. At most 10 entities and 10 relations."#
            );
        }
        // FR-K86: with relation types the example is the reply's shape. An example passage on an unrelated topic
        // cannot use this ontology's relation types without misusing them, and a misused example is copied.
        let end = |t: &str| {
            if t == "*" {
                "any type".to_string()
            } else {
                t.to_string()
            }
        };
        let rels = self
            .relations
            .iter()
            .map(|r| {
                format!(
                    "{} ({} -> {}): {}",
                    r.name,
                    end(&r.source),
                    end(&r.target),
                    r.definition.trim()
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        let rnames = self
            .relations
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            r#"You extract a knowledge graph from one passage and reply with one JSON object only, in this form:
{{"context":"<one sentence: what the passage is about>","entities":[{{"name":"<a name exactly as the passage writes it>","type":"<entity type>"}}],"relations":[{{"source":"<entity name>","predicate":"<relation type>","target":"<entity name>","quote":"<the sentence of the passage that states it, copied word for word>"}}]}}

Entity types: {types}.
Relation types, each written source -> target: {rels}.

Rules: "context" is one sentence saying what this passage is about, in the document's own terms. Entities are the specific things the passage names; "type" is one of: {names}. "predicate" is one of: {rnames}; "source" is an entity of the relation's first type and "target" one of its second type, in that direction; both are names from your "entities" list, never a type name. "quote" is the sentence of the passage that states the relation and names both entities, copied word for word. Only facts stated in the passage; skip a fact no relation type fits. At most 10 entities and 10 relations."#
        )
    }

    /// FR-K86: the JSON Schema a constrained engine decodes under. Type names (and with relation types, predicate
    /// names) are enums; otherwise the Phase 39 schema.
    pub fn constrained_schema(&self) -> Value {
        let type_field = if self.mode() == OntoMode::Strict {
            json!({ "type": "string", "enum": self.types.iter().map(|t| t.name.clone()).collect::<Vec<_>>() })
        } else {
            json!({ "type": "string", "maxLength": 40 })
        };
        let pred_field = if self.relations.is_empty() {
            json!({ "type": "string", "minLength": 1, "maxLength": 60 })
        } else {
            json!({ "type": "string", "enum": self.relations.iter().map(|r| r.name.clone()).collect::<Vec<_>>() })
        };
        json!({
            "type": "object",
            "properties": {
                "context": { "type": "string", "maxLength": 300 },
                "entities": { "type": "array", "maxItems": 10, "items": {
                    "type": "object",
                    "properties": { "name": { "type": "string", "minLength": 1, "maxLength": 80 }, "type": type_field },
                    "required": ["name", "type"], "additionalProperties": false } },
                "relations": { "type": "array", "maxItems": 10, "items": {
                    "type": "object",
                    "properties": { "source": { "type": "string", "minLength": 1, "maxLength": 80 }, "predicate": pred_field,
                                    "target": { "type": "string", "minLength": 1, "maxLength": 80 }, "quote": { "type": "string", "maxLength": 400 } },
                    "required": ["source", "predicate", "target", "quote"], "additionalProperties": false } }
            },
            "required": ["context", "entities", "relations"],
            "additionalProperties": false
        })
    }

    /// The type of a relation's end fits the declared one (`*` fits anything).
    pub fn fits(declared: &str, actual: &str) -> bool {
        declared == "*" || declared == actual
    }

    /// FR-K83, FR-K84: an ontology from a request body: version 1 or 2 of ours, or the `entity_types` /
    /// `relation_types` schema of Ontology Anything and auto-ontology-mcp. Returns the ontology (not yet validated)
    /// and notes on what was converted or ignored.
    pub fn from_any(v: &Value) -> Result<(Ontology, Vec<String>), String> {
        if v.get("entity_types").is_none() {
            let o: Ontology = serde_json::from_value(v.clone())
                .map_err(|e| format!("the ontology could not be read: {e}"))?;
            return Ok((o, Vec::new()));
        }
        let mut notes = Vec::new();
        let cut = |s: &str| -> String { s.trim().chars().take(200).collect() };
        let mut types = Vec::new();
        for t in v["entity_types"].as_array().into_iter().flatten() {
            let raw = t["name"].as_str().unwrap_or("");
            let name = snake(raw);
            let mut def = cut(t["description"].as_str().unwrap_or(""));
            if def.is_empty() {
                def = format!("a {}", name.replace('_', " "));
            }
            let mut properties = BTreeMap::new();
            for (pn, pd) in t["properties"].as_object().into_iter().flatten() {
                let pname = snake(pn);
                if pname == "name" {
                    continue;
                }
                let kind = match pd["type"].as_str().unwrap_or("string") {
                    "integer" | "int" => "integer",
                    "number" | "float" => "number",
                    "boolean" | "bool" => "boolean",
                    "date" | "datetime" => "date",
                    _ => "string",
                };
                let values = pd["enum_values"]
                    .as_array()
                    .or_else(|| pd["enum"].as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                if properties.len() < 12 {
                    properties.insert(
                        pname,
                        OntoProperty {
                            kind: kind.into(),
                            values,
                        },
                    );
                }
            }
            let synonyms = t["synonyms"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .take(8)
                        .collect()
                })
                .unwrap_or_default();
            if raw != name {
                notes.push(format!("type {raw} is named {name}"));
            }
            types.push(OntoType {
                name,
                definition: def,
                synonyms,
                properties,
            });
        }
        let mut relations = Vec::new();
        for r in v["relation_types"].as_array().into_iter().flatten() {
            let raw = r["name"].as_str().unwrap_or("");
            let name = snake(raw);
            let end = |k: &str| {
                let s = r[k].as_str().unwrap_or("*");
                if s == "*" {
                    "*".to_string()
                } else {
                    snake(s)
                }
            };
            let mut def = cut(r["description"].as_str().unwrap_or(""));
            if def.is_empty() {
                def = name.replace('_', " ");
            }
            let cardinality = match r["cardinality"].as_str().unwrap_or("") {
                "n:1" | "1:1" | "N:1" | "many_to_one" | "one_to_one" | "one" => "one",
                _ => "many",
            };
            if raw != name {
                notes.push(format!("relation {raw} is named {name}"));
            }
            relations.push(OntoRelation {
                name,
                definition: def,
                source: end("source"),
                target: end("target"),
                synonyms: Vec::new(),
                cardinality: cardinality.into(),
            });
        }
        if v.get("constraints")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
        {
            notes.push("constraints are not used (only relation cardinality)".into());
        }
        let mode = match v["mode"].as_str() {
            Some("open") | Some("hybrid") | Some("auto") => Some(OntoMode::Open),
            Some("strict") => Some(OntoMode::Strict),
            _ => None,
        };
        Ok((
            Ontology {
                version: Some(2),
                mode,
                types,
                relations,
            },
            notes,
        ))
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn papers() -> Ontology {
        let (o, notes) = Ontology::from_any(&json!({
            "entity_types": [
                {"name": "Paper", "description": "A research paper", "properties": {"name": {"type": "string"}, "year": {"type": "integer"}}},
                {"name": "Author", "description": "A person who wrote a paper"},
                {"name": "ActionItem", "description": "A task"}],
            "relation_types": [
                {"name": "AUTHORED", "description": "Author wrote Paper", "source": "Author", "target": "Paper"},
                {"name": "CITES", "description": "Paper cites Paper", "source": "Paper", "target": "Paper", "cardinality": "*:*"},
                {"name": "PRIMARY_AUTHOR", "description": "one", "source": "Paper", "target": "Author", "cardinality": "n:1"}]
        }))
        .unwrap();
        assert!(notes.iter().any(|n| n.contains("action_item")));
        o
    }

    #[test]
    fn version_one_is_read_and_keeps_its_hash_and_prompt() {
        let o: Ontology =
            serde_json::from_value(json!({"types": [{"name": "ship", "definition": "a vessel"}]}))
                .unwrap();
        assert_eq!(o.mode(), OntoMode::Open);
        assert!(o.validate().is_ok());
        assert_eq!(
            serde_json::to_value(&o).unwrap(),
            json!({"types": [{"name": "ship", "definition": "a vessel"}]})
        );
        // The Phase 21 hash: sha256("ship=a vessel")[..16].
        assert_eq!(
            o.hash(),
            hex(&Sha256::digest(b"ship=a vessel"))[..16].to_string()
        );
        assert!(o
            .extraction_prompt()
            .contains("Example passage: \"The Rust compiler"));
    }

    #[test]
    fn imports_an_ontology_anything_schema() {
        let o = papers();
        assert!(o.validate().is_ok(), "{:?}", o.validate());
        assert_eq!(o.types[2].name, "action_item");
        assert_eq!(o.relations[0].name, "authored");
        assert_eq!(o.relations[0].source, "author");
        assert_eq!(o.relations[2].cardinality, "one");
        assert_eq!(o.types[0].properties["year"].kind, "integer");
        assert!(!o.types[0].properties.contains_key("name"));
        assert_eq!(o.mode(), OntoMode::Strict);
        assert!(o
            .extraction_prompt()
            .contains("authored (author -> paper): Author wrote Paper"));
        let s = o.constrained_schema();
        assert_eq!(
            s["properties"]["relations"]["items"]["properties"]["predicate"]["enum"][0],
            "authored"
        );
    }

    #[test]
    fn types_and_relations_map_by_name_synonym_and_fold() {
        let mut o = papers();
        o.types[1].synonyms = vec!["researcher".into()];
        assert_eq!(o.map_type("ActionItem").as_deref(), Some("action_item"));
        assert_eq!(o.map_type("Researcher").as_deref(), Some("author"));
        assert_eq!(o.map_type("ship"), None);
        // The built-in table maps only onto declared types.
        assert_eq!(
            Ontology::default().map_type("algorithm").as_deref(),
            Some("method")
        );
        assert_eq!(o.map_type("algorithm"), None);
        let m = o.map_relation("Authored").unwrap();
        assert_eq!((m.relation.name.as_str(), m.passive), ("authored", false));
        let m = o.map_relation("authored by").unwrap();
        assert!(m.passive);
        assert!(o.map_relation("wrote").is_none());
        assert_eq!(
            o.map_relation("primary author").unwrap().relation.name,
            "primary_author"
        );
    }

    #[test]
    fn validation_catches_bad_relations() {
        let mut o = papers();
        o.relations[0].target = "venue".into();
        assert!(o.validate().unwrap_err().contains("venue"));
        let mut o = papers();
        o.relations[0].name = "paper".into();
        assert!(o.validate().is_err());
        let mut o = papers();
        o.relations[0].cardinality = "two".into();
        assert!(o.validate().is_err());
    }

    #[test]
    fn snake_case_names() {
        assert_eq!(snake("ActionItem"), "action_item");
        assert_eq!(snake("AFFILIATED_WITH"), "affiliated_with");
        assert_eq!(snake("Two Words"), "two_words");
        assert_eq!(snake("HTTPServer"), "http_server");
        assert_eq!(snake("Paper"), "paper");
    }
}
