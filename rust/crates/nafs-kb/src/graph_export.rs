//! The model graph written out (Phase 41, FR-K95): JSON, Turtle, JSON-LD, GraphML, Mermaid, and Neo4j import CSV;
//! and (Phase 47) the report of checking it against its ontology.
//! Pure functions of one [`GraphDump`]; the store reads it, the gateway serves it.
//!
//! The set of formats and their shapes (relations reified as `rdf:Statement` with their evidence, Neo4j headers)
//! follow the serializers of Ontology Anything (github.com/gogoymh/ontology-anything @ e8d4632, Apache-2.0,
//! `src/serializer/`); the code is our own.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ontology::Ontology;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DumpEntity {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub mentions: i64,
    #[serde(default)]
    pub props: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DumpRelation {
    pub id: String,
    pub source: String,
    pub target: String,
    pub predicate: String,
    #[serde(default)]
    pub weight: i64,
    #[serde(default)]
    pub quote: String,
    #[serde(default)]
    pub span: Option<Vec<i64>>,
    #[serde(default)]
    pub accepted_by: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

/// One knowledge base's model graph, as exported.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GraphDump {
    pub kb: String,
    pub ontology: Option<Ontology>,
    pub entities: Vec<DumpEntity>,
    pub relations: Vec<DumpRelation>,
}

/// Phase 47 (FR-489): a declared type whose name is a well-known class is also stated as a subclass of it, so a
/// consumer that knows schema.org or SKOS can read the graph without knowing this base's ontology. Only exact,
/// unambiguous names are aligned; everything else stays a class of the base alone.
pub fn standard_class(type_name: &str) -> Option<&'static str> {
    Some(match crate::ontology::fold(type_name).as_str() {
        "person" | "author" | "researcher" => "schema:Person",
        "organization" | "organisation" | "company" | "institution" => "schema:Organization",
        "place" | "location" => "schema:Place",
        "event" | "meeting" => "schema:Event",
        "product" => "schema:Product",
        "dataset" => "schema:Dataset",
        "paper" | "article" => "schema:ScholarlyArticle",
        "software" | "system" => "schema:SoftwareApplication",
        "document" => "schema:CreativeWork",
        "concept" => "skos:Concept",
        _ => return None,
    })
}

/// One finding of [`GraphDump::validate`]: which constraint, on which entity or relation, and why in plain words.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Violation {
    /// `undeclared_type`, `undeclared_relation`, `domain`, `range`, `cardinality`, `dangling` or `self_relation`.
    pub constraint: &'static str,
    /// The id of the entity or relation the finding is about.
    pub focus: String,
    pub message: String,
}

/// The export formats, with their content type and file extension.
pub const FORMATS: [(&str, &str, &str); 8] = [
    ("json", "application/json", "json"),
    ("turtle", "text/turtle; charset=utf-8", "ttl"),
    ("jsonld", "application/ld+json", "jsonld"),
    ("graphml", "application/graphml+xml", "graphml"),
    ("mermaid", "text/plain; charset=utf-8", "mmd"),
    ("nodes_csv", "text/csv; charset=utf-8", "nodes.csv"),
    ("relations_csv", "text/csv; charset=utf-8", "relations.csv"),
    // Phase 47: not the graph but the report of checking it against its ontology (`GraphDump::validation_report`).
    ("validation", "application/json", "validation.json"),
];

/// A name safe as the local part of an IRI and as a Neo4j label: letters, digits and `_`.
fn local(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if t.is_empty() || t.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{t}")
    } else {
        t
    }
}

fn ttl_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            _ => o.push(c),
        }
    }
    o.push('"');
    o
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn csv(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

impl GraphDump {
    fn base(&self) -> String {
        format!("urn:nafs:kb:{}/", local(&self.kb))
    }

    /// Write the graph in one of [`FORMATS`]; `None` for an unknown format.
    pub fn write(&self, format: &str) -> Option<String> {
        Some(match format {
            "json" => serde_json::to_string_pretty(&self.json()).unwrap_or_default(),
            "turtle" => self.turtle(),
            "jsonld" => serde_json::to_string_pretty(&self.json_ld()).unwrap_or_default(),
            "graphml" => self.graphml(),
            "mermaid" => self.mermaid(300),
            "nodes_csv" => self.nodes_csv(),
            "relations_csv" => self.relations_csv(),
            "validation" => {
                serde_json::to_string_pretty(&self.validation_report()).unwrap_or_default()
            }
            _ => return None,
        })
    }

    /// Phase 47 (FR-490): check the stored graph against the ontology it is exported with, the way a SHACL
    /// validation report would: every finding names a constraint and the entity or relation it is about. A graph
    /// built under the ontology passes; findings appear when the ontology was edited after the build, or the graph
    /// was built in open mode. Nothing is changed.
    ///
    /// - `dangling`: a relation's end is not an entity of the graph;
    /// - `self_relation`: a relation from an entity to itself;
    /// - `undeclared_type`: an entity's type is not declared;
    /// - `undeclared_relation`: with relation types declared, a predicate is not one of them (a finding in strict
    ///   mode only: open mode keeps free predicates by design);
    /// - `domain`, `range`: the source's or target's type is not the declared one;
    /// - `cardinality`: a source has more than one target under a relation declared `one`.
    pub fn validate(&self) -> Vec<Violation> {
        use std::collections::HashMap;
        let mut out = Vec::new();
        let Some(o) = &self.ontology else {
            return out;
        };
        let strict = o.mode() == crate::ontology::OntoMode::Strict;
        let kind: HashMap<&str, &DumpEntity> =
            self.entities.iter().map(|e| (e.id.as_str(), e)).collect();
        for e in &self.entities {
            if !e.kind.is_empty() && !o.has(&e.kind) {
                out.push(Violation {
                    constraint: "undeclared_type",
                    focus: e.id.clone(),
                    message: format!(
                        "\"{}\" has the type \"{}\", which the ontology does not declare",
                        e.name, e.kind
                    ),
                });
            }
        }
        let mut targets: HashMap<(&str, &str), Vec<&str>> = HashMap::new();
        for r in &self.relations {
            let (Some(s), Some(t)) = (kind.get(r.source.as_str()), kind.get(r.target.as_str()))
            else {
                out.push(Violation {
                    constraint: "dangling",
                    focus: r.id.clone(),
                    message: format!(
                        "\"{}\" links an entity the graph does not hold",
                        r.predicate
                    ),
                });
                continue;
            };
            if r.source == r.target {
                out.push(Violation {
                    constraint: "self_relation",
                    focus: r.id.clone(),
                    message: format!("\"{}\" {} itself", s.name, r.predicate),
                });
            }
            let Some(decl) = o.relations.iter().find(|d| d.name == r.predicate) else {
                if strict && !o.relations.is_empty() {
                    out.push(Violation {
                        constraint: "undeclared_relation",
                        focus: r.id.clone(),
                        message: format!("the relation \"{}\" is not declared", r.predicate),
                    });
                }
                continue;
            };
            if !Ontology::fits(&decl.source, &s.kind) {
                out.push(Violation {
                    constraint: "domain",
                    focus: r.id.clone(),
                    message: format!(
                        "\"{}\" starts at \"{}\" ({}), but is declared from {}",
                        r.predicate, s.name, s.kind, decl.source
                    ),
                });
            }
            if !Ontology::fits(&decl.target, &t.kind) {
                out.push(Violation {
                    constraint: "range",
                    focus: r.id.clone(),
                    message: format!(
                        "\"{}\" ends at \"{}\" ({}), but is declared to {}",
                        r.predicate, t.name, t.kind, decl.target
                    ),
                });
            }
            if decl.cardinality == "one" {
                let seen = targets
                    .entry((r.source.as_str(), r.predicate.as_str()))
                    .or_default();
                if !seen.contains(&r.target.as_str()) {
                    seen.push(r.target.as_str());
                    if seen.len() == 2 {
                        out.push(Violation {
                            constraint: "cardinality",
                            focus: r.id.clone(),
                            message: format!(
                                "\"{}\" has more than one \"{}\", which is declared to have one",
                                s.name, r.predicate
                            ),
                        });
                    }
                }
            }
        }
        out
    }

    /// The validation as a report: whether the graph conforms, a count per constraint, and the findings.
    pub fn validation_report(&self) -> Value {
        let found = self.validate();
        let mut counts = std::collections::BTreeMap::new();
        for v in &found {
            *counts.entry(v.constraint).or_insert(0usize) += 1;
        }
        json!({
            "conforms": found.is_empty(),
            "ontology_hash": self.ontology.as_ref().map(Ontology::hash),
            "entities": self.entities.len(),
            "relations": self.relations.len(),
            "counts": counts,
            "violations": found,
        })
    }

    pub fn json(&self) -> Value {
        json!({
            "meta": { "kb": self.kb, "format": "nafs-aql graph", "version": 1,
                      "ontology_hash": self.ontology.as_ref().map(Ontology::hash) },
            "ontology": self.ontology,
            "entities": self.entities,
            "relations": self.relations,
        })
    }

    pub fn turtle(&self) -> String {
        let mut t = String::new();
        t.push_str(&format!("@prefix nafs: <{}> .\n", self.base()));
        t.push_str("@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .\n");
        t.push_str("@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n");
        t.push_str("@prefix owl: <http://www.w3.org/2002/07/owl#> .\n");
        t.push_str("@prefix skos: <http://www.w3.org/2004/02/skos/core#> .\n");
        t.push_str("@prefix prov: <http://www.w3.org/ns/prov#> .\n");
        t.push_str("@prefix schema: <https://schema.org/> .\n\n");
        if let Some(o) = &self.ontology {
            for ty in &o.types {
                if let Some(class) = standard_class(&ty.name) {
                    t.push_str(&format!(
                        "nafs:{} rdfs:subClassOf {class} .\n",
                        local(&ty.name)
                    ));
                }
                t.push_str(&format!(
                    "nafs:{} a owl:Class ; rdfs:label {} ; rdfs:comment {} .\n",
                    local(&ty.name),
                    ttl_str(&ty.name),
                    ttl_str(&ty.definition)
                ));
            }
            for r in &o.relations {
                t.push_str(&format!(
                    "nafs:{} a owl:ObjectProperty ; rdfs:label {} ; rdfs:comment {}",
                    local(&r.name),
                    ttl_str(&r.name),
                    ttl_str(&r.definition)
                ));
                if r.source != "*" {
                    t.push_str(&format!(" ; rdfs:domain nafs:{}", local(&r.source)));
                }
                if r.target != "*" {
                    t.push_str(&format!(" ; rdfs:range nafs:{}", local(&r.target)));
                }
                if r.cardinality == "one" {
                    t.push_str(" ; a owl:FunctionalProperty");
                }
                t.push_str(" .\n");
            }
            t.push('\n');
        }
        for e in &self.entities {
            t.push_str(&format!(
                "nafs:e_{} a nafs:{} ; rdfs:label {}",
                local(&e.id),
                local(&e.kind),
                ttl_str(&e.name)
            ));
            t.push_str(&format!(" ; skos:prefLabel {}", ttl_str(&e.name)));
            for a in &e.aliases {
                t.push_str(&format!(
                    " ; nafs:alias {} ; skos:altLabel {}",
                    ttl_str(a),
                    ttl_str(a)
                ));
            }
            t.push_str(" .\n");
        }
        t.push('\n');
        for r in &self.relations {
            let (s, p, o) = (
                format!("nafs:e_{}", local(&r.source)),
                format!("nafs:{}", local(&r.predicate)),
                format!("nafs:e_{}", local(&r.target)),
            );
            t.push_str(&format!("{s} {p} {o} .\n"));
            t.push_str(&format!(
                "nafs:r_{} a rdf:Statement ; rdf:subject {s} ; rdf:predicate {p} ; rdf:object {o} ; nafs:weight {} ; nafs:quote {} ; nafs:acceptedBy {}",
                local(&r.id),
                r.weight,
                ttl_str(&r.quote),
                ttl_str(&r.accepted_by)
            ));
            // PROV-O: the statement comes from the passages that hold its quote.
            for e in &r.evidence {
                t.push_str(&format!(" ; prov:wasDerivedFrom nafs:p_{}", local(e)));
            }
            t.push_str(" .\n");
        }
        t
    }

    pub fn json_ld(&self) -> Value {
        let base = self.base();
        let mut graph: Vec<Value> = Vec::new();
        if let Some(o) = &self.ontology {
            for ty in &o.types {
                let mut v = json!({"@id": format!("nafs:{}", local(&ty.name)), "@type": "owl:Class",
                                  "rdfs:label": ty.name, "rdfs:comment": ty.definition});
                if let Some(class) = standard_class(&ty.name) {
                    v["rdfs:subClassOf"] = json!({"@id": class});
                }
                graph.push(v);
            }
            for r in &o.relations {
                let mut v = json!({"@id": format!("nafs:{}", local(&r.name)), "@type": "owl:ObjectProperty",
                                   "rdfs:label": r.name, "rdfs:comment": r.definition});
                if r.source != "*" {
                    v["rdfs:domain"] = json!({"@id": format!("nafs:{}", local(&r.source))});
                }
                if r.target != "*" {
                    v["rdfs:range"] = json!({"@id": format!("nafs:{}", local(&r.target))});
                }
                graph.push(v);
            }
        }
        // Relations by source, so each entity's edges are found without a scan of every relation (NFR-K19).
        let mut by_source: std::collections::HashMap<&str, Vec<&DumpRelation>> =
            std::collections::HashMap::new();
        for r in &self.relations {
            by_source.entry(r.source.as_str()).or_default().push(r);
        }
        for e in &self.entities {
            let mut v = json!({"@id": format!("nafs:e_{}", local(&e.id)), "@type": format!("nafs:{}", local(&e.kind)),
                               "rdfs:label": e.name});
            for r in by_source.get(e.id.as_str()).into_iter().flatten() {
                let k = format!("nafs:{}", local(&r.predicate));
                let target = json!({"@id": format!("nafs:e_{}", local(&r.target))});
                match v.get_mut(&k) {
                    Some(Value::Array(a)) => a.push(target),
                    _ => v[k] = json!([target]),
                }
            }
            v["skos:prefLabel"] = json!(e.name);
            if !e.aliases.is_empty() {
                v["nafs:alias"] = json!(e.aliases);
                v["skos:altLabel"] = json!(e.aliases);
            }
            graph.push(v);
        }
        for r in &self.relations {
            let mut v = json!({"@id": format!("nafs:r_{}", local(&r.id)), "@type": "rdf:Statement",
                "rdf:subject": {"@id": format!("nafs:e_{}", local(&r.source))},
                "rdf:predicate": {"@id": format!("nafs:{}", local(&r.predicate))},
                "rdf:object": {"@id": format!("nafs:e_{}", local(&r.target))},
                "nafs:weight": r.weight, "nafs:quote": r.quote, "nafs:acceptedBy": r.accepted_by});
            if !r.evidence.is_empty() {
                v["prov:wasDerivedFrom"] = r
                    .evidence
                    .iter()
                    .map(|e| json!({"@id": format!("nafs:p_{}", local(e))}))
                    .collect();
            }
            graph.push(v);
        }
        json!({
            "@context": {"nafs": base, "rdf": "http://www.w3.org/1999/02/22-rdf-syntax-ns#",
                         "rdfs": "http://www.w3.org/2000/01/rdf-schema#", "owl": "http://www.w3.org/2002/07/owl#",
                         "skos": "http://www.w3.org/2004/02/skos/core#", "prov": "http://www.w3.org/ns/prov#",
                         "schema": "https://schema.org/"},
            "@graph": graph
        })
    }

    pub fn graphml(&self) -> String {
        let mut g = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<graphml xmlns=\"http://graphml.graphdrawing.org/xmlns\">\n\
             <key id=\"name\" for=\"node\" attr.name=\"name\" attr.type=\"string\"/>\n\
             <key id=\"type\" for=\"node\" attr.name=\"type\" attr.type=\"string\"/>\n\
             <key id=\"mentions\" for=\"node\" attr.name=\"mentions\" attr.type=\"long\"/>\n\
             <key id=\"predicate\" for=\"edge\" attr.name=\"predicate\" attr.type=\"string\"/>\n\
             <key id=\"weight\" for=\"edge\" attr.name=\"weight\" attr.type=\"long\"/>\n\
             <key id=\"quote\" for=\"edge\" attr.name=\"quote\" attr.type=\"string\"/>\n\
             <graph id=\"G\" edgedefault=\"directed\">\n",
        );
        for e in &self.entities {
            g.push_str(&format!(
                "<node id=\"{}\"><data key=\"name\">{}</data><data key=\"type\">{}</data><data key=\"mentions\">{}</data></node>\n",
                xml(&e.id),
                xml(&e.name),
                xml(&e.kind),
                e.mentions
            ));
        }
        for r in &self.relations {
            g.push_str(&format!(
                "<edge id=\"{}\" source=\"{}\" target=\"{}\"><data key=\"predicate\">{}</data><data key=\"weight\">{}</data><data key=\"quote\">{}</data></edge>\n",
                xml(&r.id),
                xml(&r.source),
                xml(&r.target),
                xml(&r.predicate),
                r.weight,
                xml(&r.quote)
            ));
        }
        g.push_str("</graph>\n</graphml>\n");
        g
    }

    /// `graph LR` with at most `max_edges` edges, the heaviest first.
    pub fn mermaid(&self, max_edges: usize) -> String {
        let label = |s: &str| s.replace(['"', '[', ']', '|', '\n'], " ");
        let mut rels: Vec<&DumpRelation> = self.relations.iter().collect();
        rels.sort_by(|a, b| b.weight.cmp(&a.weight).then(a.id.cmp(&b.id)));
        rels.truncate(max_edges);
        let mut used: Vec<&str> = rels
            .iter()
            .flat_map(|r| [r.source.as_str(), r.target.as_str()])
            .collect();
        used.sort_unstable();
        used.dedup();
        let mut m = format!("%% knowledge base {}\ngraph LR\n", self.kb);
        for e in self
            .entities
            .iter()
            .filter(|e| used.binary_search(&e.id.as_str()).is_ok())
        {
            m.push_str(&format!(
                "  n_{}[\"{} ({})\"]\n",
                local(&e.id),
                label(&e.name),
                label(&e.kind)
            ));
        }
        for r in rels {
            m.push_str(&format!(
                "  n_{} -->|{}| n_{}\n",
                local(&r.source),
                label(&r.predicate),
                local(&r.target)
            ));
        }
        m
    }

    pub fn nodes_csv(&self) -> String {
        let mut c = String::from("id:ID,name,:LABEL,aliases:string[],mentions:long\n");
        for e in &self.entities {
            c.push_str(&format!(
                "{},{},{},{},{}\n",
                csv(&e.id),
                csv(&e.name),
                csv(&local(&e.kind)),
                csv(&e.aliases.join(";")),
                e.mentions
            ));
        }
        c
    }

    pub fn relations_csv(&self) -> String {
        let mut c = String::from(":START_ID,:END_ID,:TYPE,weight:long,quote,accepted_by\n");
        for r in &self.relations {
            c.push_str(&format!(
                "{},{},{},{},{},{}\n",
                csv(&r.source),
                csv(&r.target),
                csv(&local(&r.predicate).to_uppercase()),
                r.weight,
                csv(&r.quote),
                csv(&r.accepted_by)
            ));
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump() -> GraphDump {
        let o = Ontology::from_any(&json!({"entity_types": [{"name": "Author", "description": "a person"}, {"name": "Paper", "description": "a paper"}],
            "relation_types": [{"name": "AUTHORED", "description": "wrote", "source": "Author", "target": "Paper"}]}))
        .unwrap()
        .0;
        GraphDump {
            kb: "kb1".into(),
            ontology: Some(o),
            entities: vec![
                DumpEntity {
                    id: "e1".into(),
                    name: "Ada \"A\" Lee".into(),
                    kind: "author".into(),
                    aliases: vec!["Lee".into()],
                    mentions: 2,
                    props: Value::Null,
                },
                DumpEntity {
                    id: "e2".into(),
                    name: "On <Engines>".into(),
                    kind: "paper".into(),
                    ..Default::default()
                },
            ],
            relations: vec![DumpRelation {
                id: "r1".into(),
                source: "e1".into(),
                target: "e2".into(),
                predicate: "authored".into(),
                weight: 1,
                quote: "Ada \"A\" Lee wrote On <Engines>, too.".into(),
                accepted_by: "quote".into(),
                ..Default::default()
            }],
        }
    }

    #[test]
    fn every_format_writes_and_escapes() {
        let d = dump();
        for (f, _, _) in FORMATS {
            assert!(d.write(f).is_some_and(|s| !s.is_empty()), "{f}");
        }
        assert!(d.write("xml").is_none());
        let t = d.turtle();
        assert!(t.contains("nafs:authored a owl:ObjectProperty"));
        assert!(t.contains("rdfs:domain nafs:author ; rdfs:range nafs:paper"));
        assert!(t.contains("nafs:e_e1 nafs:authored nafs:e_e2 ."));
        assert!(t.contains("rdfs:label \"Ada \\\"A\\\" Lee\""));
        assert!(d.graphml().contains("On &lt;Engines&gt;"));
        assert!(d.mermaid(10).contains("n_e1 -->|authored| n_e2"));
        assert!(d
            .nodes_csv()
            .contains("e1,\"Ada \"\"A\"\" Lee\",author,Lee,2"));
        assert!(d.relations_csv().contains("e1,e2,AUTHORED,1,"));
        let ld = d.json_ld();
        assert_eq!(ld["@graph"][3]["nafs:authored"][0]["@id"], "nafs:e_e2");
        let j: Value = serde_json::from_str(&d.write("json").unwrap()).unwrap();
        assert_eq!(j["relations"][0]["predicate"], "authored");
    }

    /// Phase 47: aliases are also SKOS labels, evidence is PROV-O, a well-known type name is aligned to schema.org.
    #[test]
    fn standard_vocabularies_are_written_beside_the_base_ones() {
        let mut d = dump();
        d.relations[0].evidence = vec!["chunk:abc".into()];
        if let Some(o) = d.ontology.as_mut() {
            o.types.push(crate::ontology::OntoType {
                name: "person".into(),
                definition: "a named person".into(),
                ..Default::default()
            });
        }
        let t = d.turtle();
        assert!(
            t.contains("@prefix skos:")
                && t.contains("@prefix prov:")
                && t.contains("@prefix schema:")
        );
        assert!(t.contains("nafs:person rdfs:subClassOf schema:Person ."));
        assert!(t.contains("skos:altLabel \"Lee\""));
        assert!(
            t.contains("nafs:alias \"Lee\""),
            "the base's own property stays"
        );
        assert!(t.contains("prov:wasDerivedFrom nafs:p_chunk_abc ."));
        let ld = d.json_ld();
        assert_eq!(ld["@context"]["prov"], "http://www.w3.org/ns/prov#");
        let text = ld.to_string();
        assert!(text.contains("\"skos:altLabel\":[\"Lee\"]"));
        assert!(text.contains("\"prov:wasDerivedFrom\":[{\"@id\":\"nafs:p_chunk_abc\"}]"));
        assert!(text.contains("\"rdfs:subClassOf\":{\"@id\":\"schema:Person\"}"));
        assert_eq!(standard_class("Organisation"), Some("schema:Organization"));
        assert_eq!(standard_class("ship"), None);
    }

    /// Phase 47: a graph built under its ontology conforms; each kind of break is found and named.
    #[test]
    fn validation_reports_each_broken_constraint() {
        let d = dump();
        assert!(d.validate().is_empty(), "{:?}", d.validate());
        assert_eq!(d.validation_report()["conforms"], true);

        let mut bad = dump();
        if let Some(o) = bad.ontology.as_mut() {
            o.relations[0].cardinality = "one".into();
        }
        let ent = |id: &str, name: &str, kind: &str| DumpEntity {
            id: id.into(),
            name: name.into(),
            kind: kind.into(),
            ..Default::default()
        };
        bad.entities.push(ent("e3", "Second Paper", "paper"));
        bad.entities.push(ent("e4", "A Ship", "ship"));
        let rel = |id: &str, s: &str, p: &str, t: &str| DumpRelation {
            id: id.into(),
            source: s.into(),
            target: t.into(),
            predicate: p.into(),
            ..Default::default()
        };
        bad.relations.push(rel("r2", "e1", "authored", "e3")); // a second target under `one`
        bad.relations.push(rel("r3", "e2", "authored", "e1")); // reversed: domain and range
        bad.relations.push(rel("r4", "e1", "authored", "e9")); // dangling
        bad.relations.push(rel("r5", "e1", "sailed", "e2")); // undeclared (strict)
        bad.relations.push(rel("r6", "e2", "cites", "e2")); // to itself (and undeclared)
        let found = bad.validate();
        let has =
            |c: &str, focus: &str| found.iter().any(|v| v.constraint == c && v.focus == focus);
        assert!(has("undeclared_type", "e4"));
        assert!(has("cardinality", "r2"));
        assert!(has("domain", "r3") && has("range", "r3"));
        assert!(has("dangling", "r4"));
        assert!(has("undeclared_relation", "r5"));
        assert!(has("self_relation", "r6"));
        let report = bad.validation_report();
        assert_eq!(report["conforms"], false);
        assert_eq!(report["counts"]["cardinality"], 1);
        // Without an ontology there is nothing to check against.
        bad.ontology = None;
        assert!(bad.validate().is_empty());
    }
}
