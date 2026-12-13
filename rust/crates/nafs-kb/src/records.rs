//! Tables read without the model (Phase 41, FR-K94). CSV, TSV and XLSX reach the knowledge base as Markdown tables;
//! a table whose headers match the ontology becomes entities, relations and properties by rule, each grounded to its
//! row line.
//!
//! The header-to-schema matching follows `record_table.rs` of Ontology Anything (github.com/gogoymh/ontology-anything
//! @ e8d4632, Apache-2.0); the code is our own and smaller (Markdown only, no pivot tables).

use std::collections::{BTreeMap, HashSet};

use serde_json::Value;

use crate::graph::{entity_key, ExtractedEntity, ExtractedRelation, Extraction};
use crate::ontology::{fold, Ontology};

/// What the table reader found in one passage.
#[derive(Debug, Default)]
pub struct TableRead {
    pub extraction: Extraction,
    /// Entities plus relations read from tables.
    pub facts: usize,
    /// Characters of the passage outside its tables and headings: the part only the model can read.
    pub rest_chars: usize,
}

/// At most this many rows are read per passage.
pub const MAX_ROWS: usize = 200;

fn cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    t.split('|').map(|c| c.trim().to_string()).collect()
}

fn is_separator_row(line: &str) -> bool {
    let c = cells(line);
    !c.is_empty()
        && c.iter().all(|x| {
            let x = x.trim_matches(':');
            !x.is_empty() && x.chars().all(|ch| ch == '-')
        })
}

/// A header as compared: a bracketed unit dropped ("Unit price (USD)"), then folded.
fn header_fold(h: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in h.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    fold(&out)
}

/// The type a header names: a type's name or synonym, optionally followed by `name`, `title` or `id`.
fn header_type(h: &str, o: &Ontology) -> Option<String> {
    let f = header_fold(h);
    let names = |t: &crate::ontology::OntoType| {
        std::iter::once(fold(&t.name))
            .chain(t.synonyms.iter().map(|s| fold(s)))
            .collect::<Vec<_>>()
    };
    for t in &o.types {
        for n in names(t) {
            if n.is_empty() {
                continue;
            }
            if f == n
                || ["name", "title", "id"]
                    .iter()
                    .any(|s| f == format!("{n}{s}"))
            {
                return Some(t.name.clone());
            }
        }
    }
    None
}

fn common_prefix(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count()
}

/// What one column of a table holds.
#[derive(Debug, Clone, PartialEq)]
enum Col {
    /// The row's own entity.
    Row,
    /// An entity of this type, joined to the row's entity by this relation (`forward`: row is the source).
    Linked {
        kind: String,
        relation: Option<(String, bool)>,
    },
    Prop(String),
    Skip,
}

/// The only relation type declared between two types (either direction), as (name, row-is-source).
fn only_relation(o: &Ontology, row: &str, other: &str) -> Option<(String, bool)> {
    let c: Vec<(String, bool)> = o
        .relations
        .iter()
        .filter_map(|r| {
            if r.source == row && r.target == other {
                Some((r.name.clone(), true))
            } else if r.source == other && r.target == row {
                Some((r.name.clone(), false))
            } else {
                None
            }
        })
        .collect();
    (c.len() == 1).then(|| c[0].clone())
}

/// The columns of a table under an ontology, or `None` when its headers do not describe records the ontology knows.
fn map_columns(headers: &[String], o: &Ontology) -> Option<(String, Vec<Col>)> {
    let types: Vec<Option<String>> = headers.iter().map(|h| header_type(h, o)).collect();
    let (row_col, row_type) = match types.iter().position(Option::is_some) {
        Some(i) => (i, types[i].clone()?),
        None => {
            // A `name` or `title` column, typed by the type whose properties match the most other headers.
            let i = headers
                .iter()
                .position(|h| matches!(header_fold(h).as_str(), "name" | "title"))?;
            let best = o
                .types
                .iter()
                .map(|t| {
                    let n = headers
                        .iter()
                        .filter(|h| t.properties.keys().any(|p| fold(p) == header_fold(h)))
                        .count();
                    (n, t.name.clone())
                })
                .filter(|(n, _)| *n >= 1)
                .max_by_key(|(n, _)| *n)?;
            (i, best.1)
        }
    };
    let props = o
        .types
        .iter()
        .find(|t| t.name == row_type)
        .map(|t| t.properties.keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    let mut cols = Vec::with_capacity(headers.len());
    for (i, h) in headers.iter().enumerate() {
        let f = header_fold(h);
        let col = if i == row_col {
            Col::Row
        } else if let Some(k) = &types[i] {
            Col::Linked {
                kind: k.clone(),
                relation: only_relation(o, &row_type, k),
            }
        } else if let Some(p) = props
            .iter()
            .find(|p| fold(p) == f || fold(&format!("{row_type}{p}")) == f)
        {
            Col::Prop(p.clone())
        } else if f.len() >= 5 {
            // A header that names a relation of the row's type ("Affiliation" for affiliated_with): the cell is the
            // other end, of the relation's other type.
            let c: Vec<_> = o
                .relations
                .iter()
                .filter(|r| r.source == row_type || r.target == row_type)
                .filter(|r| {
                    let w = fold(r.name.split('_').next().unwrap_or(""));
                    common_prefix(&f, &w) >= 6
                })
                .collect();
            match c[..] {
                [r] => {
                    let forward = r.source == row_type;
                    let other = if forward { &r.target } else { &r.source };
                    if other == "*" {
                        Col::Skip
                    } else {
                        Col::Linked {
                            kind: other.clone(),
                            relation: Some((r.name.clone(), forward)),
                        }
                    }
                }
                _ => Col::Skip,
            }
        } else {
            Col::Skip
        };
        cols.push(col);
    }
    Some((row_type, cols))
}

fn value_of(cell: &str, kind: &str) -> Value {
    if matches!(kind, "integer" | "number") {
        let digits: String = cell
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
            .collect();
        if let Ok(x) = digits.parse::<f64>() {
            if kind == "integer" && x.fract() == 0.0 {
                return Value::from(x as i64);
            }
            return serde_json::Number::from_f64(x)
                .map(Value::Number)
                .unwrap_or(Value::Null);
        }
    }
    Value::String(cell.to_string())
}

/// FR-K94: read the Markdown tables of a passage under an ontology.
pub fn read_tables(passage: &str, o: &Ontology) -> TableRead {
    let lines: Vec<&str> = passage.lines().collect();
    let mut out = TableRead::default();
    let mut in_table = vec![false; lines.len()];
    let mut keys: HashSet<String> = HashSet::new();
    let mut rel_seen: HashSet<(String, String, String)> = HashSet::new();
    // Char offset of each line in the passage.
    let mut offsets = Vec::with_capacity(lines.len());
    let mut pos = 0usize;
    for l in &lines {
        offsets.push(pos);
        pos += l.chars().count() + 1;
    }
    let mut rows_read = 0;
    let mut i = 0;
    while i + 1 < lines.len() {
        if !(lines[i].trim_start().starts_with('|') && is_separator_row(lines[i + 1])) {
            i += 1;
            continue;
        }
        let headers = cells(lines[i]);
        let mut j = i + 2;
        while j < lines.len() && lines[j].trim_start().starts_with('|') {
            j += 1;
        }
        for flag in in_table.iter_mut().take(j).skip(i) {
            *flag = true;
        }
        if let Some((row_type, cols)) = map_columns(&headers, o) {
            let prop_kind = |p: &str| {
                o.types
                    .iter()
                    .find(|t| t.name == row_type)
                    .and_then(|t| t.properties.get(p))
                    .map(|x| x.kind.clone())
                    .unwrap_or_default()
            };
            for r in i + 2..j {
                if rows_read >= MAX_ROWS {
                    break;
                }
                let row = cells(lines[r]);
                let Some(name) = cols
                    .iter()
                    .position(|c| *c == Col::Row)
                    .and_then(|k| row.get(k))
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                let low = name.to_lowercase();
                if low.starts_with("total") || low.starts_with("subtotal") {
                    continue;
                }
                rows_read += 1;
                let quote: String = lines[r].split_whitespace().collect::<Vec<_>>().join(" ");
                let span = (offsets[r], offsets[r] + lines[r].chars().count());
                let row_key = entity_key(&name);
                if row_key.is_empty() {
                    continue;
                }
                let mut props = BTreeMap::new();
                for (k, c) in cols.iter().enumerate() {
                    let Some(cell) = row.get(k).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    match c {
                        Col::Prop(p) => {
                            props.insert(p.clone(), value_of(cell, &prop_kind(p)));
                        }
                        Col::Linked { kind, relation } => {
                            let key = entity_key(cell);
                            if key.is_empty() || key == row_key {
                                continue;
                            }
                            if keys.insert(key.clone()) {
                                out.extraction.entities.push(ExtractedEntity {
                                    name: cell.to_string(),
                                    kind: kind.clone(),
                                    key: key.clone(),
                                    aliases: Vec::new(),
                                    props: BTreeMap::new(),
                                });
                            }
                            if let Some((rel, forward)) = relation {
                                let (s, t) = if *forward {
                                    (row_key.clone(), key)
                                } else {
                                    (key, row_key.clone())
                                };
                                if rel_seen.insert((s.clone(), rel.clone(), t.clone())) {
                                    out.extraction.relations.push(ExtractedRelation {
                                        source: s,
                                        predicate: rel.clone(),
                                        target: t,
                                        quote: quote.chars().take(400).collect(),
                                        span: Some(span),
                                        accepted_by: "table".into(),
                                    });
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if keys.insert(row_key.clone()) {
                    out.extraction.entities.push(ExtractedEntity {
                        name,
                        kind: row_type.clone(),
                        key: row_key,
                        aliases: Vec::new(),
                        props,
                    });
                } else if let Some(e) = out
                    .extraction
                    .entities
                    .iter_mut()
                    .find(|e| e.key == row_key)
                {
                    e.kind = row_type.clone();
                    for (k, v) in props {
                        e.props.entry(k).or_insert(v);
                    }
                }
            }
        }
        i = j;
    }
    out.facts = out.extraction.entities.len() + out.extraction.relations.len();
    out.rest_chars = lines
        .iter()
        .zip(&in_table)
        .filter(|(l, t)| !**t && !l.trim_start().starts_with('#'))
        .map(|(l, _)| l.trim().chars().count())
        .sum();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn orders() -> Ontology {
        Ontology::from_any(&json!({
            "entity_types": [
                {"name": "Customer", "description": "a customer"},
                {"name": "Supplier", "description": "a supplier"},
                {"name": "Product", "description": "a product", "properties": {"sku": {"type": "string"}, "unit_price": {"type": "number"}}},
                {"name": "Order", "description": "an order", "properties": {"status": {"type": "string"}}},
                {"name": "Warehouse", "description": "a warehouse"},
                {"name": "Author", "description": "an author"},
                {"name": "Institution", "description": "an institution"}],
            "relation_types": [
                {"name": "PLACED", "source": "Customer", "target": "Order"},
                {"name": "SUPPLIED_BY", "source": "Product", "target": "Supplier"},
                {"name": "FULFILLED_FROM", "source": "Order", "target": "Warehouse"},
                {"name": "STOCKED_AT", "source": "Product", "target": "Warehouse"},
                {"name": "AFFILIATED_WITH", "source": "Author", "target": "Institution"}]
        }))
        .unwrap()
        .0
    }

    #[test]
    fn a_record_table_becomes_entities_and_relations() {
        let p = "Open orders:\n\n| Order | Customer | Warehouse | Status |\n|---|---|---|---|\n| SO-1180 | Marigold Hotels | Columbus DC | shipped |\n| SO-1184 | Juniper Clinics | Columbus DC | open |\n| Total | | | |\n";
        let t = read_tables(p, &orders());
        let x = &t.extraction;
        let names: Vec<(&str, &str)> = x
            .entities
            .iter()
            .map(|e| (e.name.as_str(), e.kind.as_str()))
            .collect();
        assert!(names.contains(&("SO-1180", "order")), "{names:?}");
        assert!(names.contains(&("Columbus DC", "warehouse")));
        assert_eq!(names.iter().filter(|n| n.0 == "Columbus DC").count(), 1);
        let so = x.entities.iter().find(|e| e.name == "SO-1180").unwrap();
        assert_eq!(so.props["status"], "shipped");
        let rels: Vec<(&str, &str, &str)> = x
            .relations
            .iter()
            .map(|r| (r.source.as_str(), r.predicate.as_str(), r.target.as_str()))
            .collect();
        assert!(
            rels.contains(&("marigold hotels", "placed", "so 1180")),
            "{rels:?}"
        );
        assert!(rels.contains(&("so 1180", "fulfilled_from", "columbus dc")));
        assert_eq!(rels.len(), 4);
        let r = &x.relations[0];
        assert_eq!(r.accepted_by, "table");
        let (a, b) = r.span.unwrap();
        assert_eq!(
            p.chars().skip(a).take(b - a).collect::<String>().trim(),
            "| SO-1180 | Marigold Hotels | Columbus DC | shipped |"
        );
        assert_eq!(t.rest_chars, "Open orders:".len());
    }

    #[test]
    fn units_are_dropped_and_relation_headers_are_read() {
        let p = "| Product | Supplier | Unit price (GBP) |\n|---|---|---|\n| Tidepool Mug | Saltmarsh Ceramics Ltd | 6.20 |\n\n| Author | Affiliation |\n|---|---|\n| Elena Marchetti | Verdana University |";
        let x = read_tables(p, &orders()).extraction;
        let mug = x
            .entities
            .iter()
            .find(|e| e.name == "Tidepool Mug")
            .unwrap();
        assert_eq!(mug.props["unit_price"], json!(6.2));
        let rels: Vec<&str> = x.relations.iter().map(|r| r.predicate.as_str()).collect();
        assert_eq!(rels, ["supplied_by", "affiliated_with"]);
        let inst = x
            .entities
            .iter()
            .find(|e| e.name == "Verdana University")
            .unwrap();
        assert_eq!(inst.kind, "institution");
    }

    #[test]
    fn tables_the_ontology_does_not_know_are_left_to_the_model() {
        let p = "| Field | Value |\n|---|---|\n| Landlord | Kestrel Yard |\n";
        let t = read_tables(p, &orders());
        assert_eq!(t.facts, 0);
        assert!(crate::graph::needs_model(p, &orders()));
        assert_eq!(read_tables("no table here", &Ontology::default()).facts, 0);
    }
}
