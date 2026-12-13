//! The model graph written out (Phase 41, FR-K95): JSON, Turtle, JSON-LD, GraphML, Mermaid, and Neo4j import CSV.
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

/// The export formats, with their content type and file extension.
pub const FORMATS: [(&str, &str, &str); 7] = [
    ("json", "application/json", "json"),
    ("turtle", "text/turtle; charset=utf-8", "ttl"),
    ("jsonld", "application/ld+json", "jsonld"),
    ("graphml", "application/graphml+xml", "graphml"),
    ("mermaid", "text/plain; charset=utf-8", "mmd"),
    ("nodes_csv", "text/csv; charset=utf-8", "nodes.csv"),
    ("relations_csv", "text/csv; charset=utf-8", "relations.csv"),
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
            _ => return None,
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
        t.push_str("@prefix owl: <http://www.w3.org/2002/07/owl#> .\n\n");
        if let Some(o) = &self.ontology {
            for ty in &o.types {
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
            for a in &e.aliases {
                t.push_str(&format!(" ; nafs:alias {}", ttl_str(a)));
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
                "nafs:r_{} a rdf:Statement ; rdf:subject {s} ; rdf:predicate {p} ; rdf:object {o} ; nafs:weight {} ; nafs:quote {} ; nafs:acceptedBy {} .\n",
                local(&r.id),
                r.weight,
                ttl_str(&r.quote),
                ttl_str(&r.accepted_by)
            ));
        }
        t
    }

    pub fn json_ld(&self) -> Value {
        let base = self.base();
        let mut graph: Vec<Value> = Vec::new();
        if let Some(o) = &self.ontology {
            for ty in &o.types {
                graph.push(
                    json!({"@id": format!("nafs:{}", local(&ty.name)), "@type": "owl:Class",
                                  "rdfs:label": ty.name, "rdfs:comment": ty.definition}),
                );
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
            if !e.aliases.is_empty() {
                v["nafs:alias"] = json!(e.aliases);
            }
            graph.push(v);
        }
        for r in &self.relations {
            graph.push(
                json!({"@id": format!("nafs:r_{}", local(&r.id)), "@type": "rdf:Statement",
                "rdf:subject": {"@id": format!("nafs:e_{}", local(&r.source))},
                "rdf:predicate": {"@id": format!("nafs:{}", local(&r.predicate))},
                "rdf:object": {"@id": format!("nafs:e_{}", local(&r.target))},
                "nafs:weight": r.weight, "nafs:quote": r.quote, "nafs:acceptedBy": r.accepted_by}),
            );
        }
        json!({
            "@context": {"nafs": base, "rdf": "http://www.w3.org/1999/02/22-rdf-syntax-ns#",
                         "rdfs": "http://www.w3.org/2000/01/rdf-schema#", "owl": "http://www.w3.org/2002/07/owl#"},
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
}
