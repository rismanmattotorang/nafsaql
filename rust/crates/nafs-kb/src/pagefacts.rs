//! What a web page states without a model (FR-P24): the rows of its infobox, and its links to other pages of the pack.
//! Each fact points at the passage that holds its row or sentence, so it is cited, checked and pruned like the facts
//! the quick model reads.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use nafs_crawl::{urls, Fact, Link, LinkRole};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::graph::{entity_id, entity_key, relation_id};
use crate::ontology::{snake, OntoMode, Ontology};
use crate::store::{Document, StoredChunk};
use crate::{Kb, KbError};

/// How a fact of this kind is marked (`related.accepted_by`).
pub const BY: &str = "page";
/// Links between pages that are kept for one page; an encyclopedia article can have a thousand.
const MAX_LINKS: usize = 60;

/// Kept beside the stored text, so that a page read again from disk has them too.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Sidecar {
    pub url: String,
    pub title: String,
    pub subject_type: String,
    pub facts: Vec<Fact>,
    pub links: Vec<Link>,
}

pub fn sidecar(path: &str) -> PathBuf {
    Path::new(path).with_extension("page.json")
}

pub async fn read_sidecar(path: &str) -> Option<Sidecar> {
    serde_json::from_slice(&tokio::fs::read(sidecar(path)).await.ok()?).ok()
}

/// One relation to store, with the passage that states it.
#[derive(Debug, Clone, PartialEq)]
struct Stated {
    chunk: String,
    source: (String, String),
    target: (String, String),
    predicate: String,
    quote: String,
}

fn type_of(o: &Ontology, written: &str) -> String {
    o.map_type(written).unwrap_or_else(|| o.catch_all())
}

/// "Mercury (planet)" is called Mercury, and stays apart from "Mercury (element)" in the key.
fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The infobox as relations (a value that is a link names something) and properties (any other value).
fn from_infobox(
    s: &Sidecar,
    title: &str,
    chunks: &[StoredChunk],
    o: &Ontology,
) -> (Vec<Stated>, BTreeMap<String, String>) {
    let (mut rels, mut props) = (Vec::new(), BTreeMap::new());
    let subject = (title.to_string(), type_of(o, &s.subject_type));
    for f in &s.facts {
        let row = format!("{}: {}", f.label, f.value);
        let Some(c) = chunks.iter().find(|c| c.text.contains(&row)) else {
            continue;
        };
        let predicate = snake(&f.label);
        if predicate.is_empty() {
            continue;
        }
        if f.links.is_empty() {
            props.entry(predicate).or_insert_with(|| f.value.clone());
            continue;
        }
        let declared = o.map_relation(&predicate);
        if declared.is_none() && o.mode() == OntoMode::Strict {
            continue;
        }
        for l in &f.links {
            if entity_key(l).is_empty() || entity_key(l) == entity_key(title) {
                continue;
            }
            let (name, passive, kind) = match &declared {
                Some(m) => (
                    m.relation.name.clone(),
                    m.passive,
                    if m.passive {
                        &m.relation.source
                    } else {
                        &m.relation.target
                    },
                ),
                None => (predicate.clone(), false, &String::new()),
            };
            let other = (l.clone(), type_of(o, if kind == "*" { "" } else { kind }));
            let (source, target) = if passive {
                (other, subject.clone())
            } else {
                (subject.clone(), other)
            };
            rels.push(Stated {
                chunk: c.id.clone(),
                source,
                target,
                predicate: name,
                quote: row.clone(),
            });
        }
    }
    (rels, props)
}

/// Sentences of this page that link to another page of the pack.
fn from_links(
    s: &Sidecar,
    title: &str,
    chunks: &[StoredChunk],
    pages: &HashMap<String, String>,
    o: &Ontology,
) -> Vec<Stated> {
    if o.mode() == OntoMode::Strict && o.map_relation("refers_to").is_none() {
        return vec![];
    }
    let flat: Vec<(&str, String)> = chunks
        .iter()
        .map(|c| (c.id.as_str(), squash(&c.text)))
        .collect();
    let mut out: Vec<Stated> = Vec::new();
    for l in s
        .links
        .iter()
        .filter(|l| l.role == LinkRole::Text && !l.context.is_empty())
    {
        let Some(other) = url::Url::parse(&l.url)
            .ok()
            .and_then(|u| pages.get(&urls::key(&u)))
        else {
            continue;
        };
        if entity_key(other) == entity_key(title) || out.iter().any(|x| x.target.0 == *other) {
            continue;
        }
        let quote = squash(l.context.trim_end_matches('…'));
        let Some((id, _)) = flat.iter().find(|(_, t)| t.contains(&quote)) else {
            continue;
        };
        out.push(Stated {
            chunk: id.to_string(),
            source: (title.to_string(), type_of(o, &s.subject_type)),
            target: (other.clone(), o.catch_all()),
            predicate: "refers_to".into(),
            quote,
        });
        if out.len() >= MAX_LINKS {
            break;
        }
    }
    out
}

/// What a page is about: the passage that says so, its name and type, and its properties.
type Subject = (String, (String, String), BTreeMap<String, String>);

impl Kb {
    async fn chunks_of(&self, kb: &str, doc: &str) -> Result<Vec<StoredChunk>, KbError> {
        let mut out = Vec::new();
        loop {
            let (mut c, total) = self.store().list_chunks(kb, doc, out.len(), 500).await?;
            if c.is_empty() {
                return Ok(out);
            }
            out.append(&mut c);
            if out.len() as u64 >= total {
                return Ok(out);
            }
        }
    }

    /// Store what a page's infobox states. Safe to repeat.
    pub(crate) async fn apply_page_facts(
        &self,
        kb: &str,
        d: &Document,
        title: &str,
    ) -> Result<usize, KbError> {
        if d.url.is_none() {
            return Ok(0);
        }
        let Some(s) = read_sidecar(&d.path).await.filter(|s| !s.facts.is_empty()) else {
            return Ok(0);
        };
        let o = self.store().get_ontology(kb).await?.unwrap_or_default();
        let chunks = self.chunks_of(kb, &d.id).await?;
        let (rels, props) = from_infobox(&s, title, &chunks, &o);
        let subject = (title.to_string(), type_of(&o, &s.subject_type));
        // The subject is mentioned by its first passage even when every value is plain text.
        let at = chunks.first().map(|c| c.id.clone());
        self.store_stated(kb, &rels, at.map(|c| (c, subject, props)), &o)
            .await?;
        Ok(rels.len())
    }

    /// Relate pages of the pack that link to each other. Done after a crawl, when every page is there.
    pub(crate) async fn apply_page_links(&self, kb: &str) -> Result<usize, KbError> {
        let docs: Vec<Document> = self
            .store()
            .list_documents(kb)
            .await?
            .into_iter()
            .filter(|d| d.url.is_some())
            .collect();
        let pages: HashMap<String, String> = docs
            .iter()
            .filter_map(|d| {
                Some((
                    urls::key(&url::Url::parse(d.url.as_deref()?).ok()?),
                    d.title.clone(),
                ))
            })
            .collect();
        if pages.len() < 2 {
            return Ok(0);
        }
        let o = self.store().get_ontology(kb).await?.unwrap_or_default();
        let mut n = 0;
        for d in &docs {
            let Some(s) = read_sidecar(&d.path).await else {
                continue;
            };
            // Most pages of a large pack link to few others: their passages are read only when one does.
            if !s
                .links
                .iter()
                .any(|l| url::Url::parse(&l.url).is_ok_and(|u| pages.contains_key(&urls::key(&u))))
            {
                continue;
            }
            let chunks = self.chunks_of(kb, &d.id).await?;
            let rels = from_links(&s, &d.title, &chunks, &pages, &o);
            self.store_stated(kb, &rels, None, &o).await?;
            n += rels.len();
        }
        Ok(n)
    }

    /// Every page fact of a pack again, after its graph was cleared.
    pub(crate) async fn apply_all_page_facts(&self, kb: &str) -> Result<(), KbError> {
        for d in self.store().list_documents(kb).await? {
            self.apply_page_facts(kb, &d, &d.title).await?;
        }
        self.apply_page_links(kb).await?;
        self.recompute_communities(kb).await.map(|_| ())
    }

    async fn store_stated(
        &self,
        kb: &str,
        rels: &[Stated],
        subject: Option<Subject>,
        o: &Ontology,
    ) -> Result<(), KbError> {
        let mut ents: HashMap<String, Value> = HashMap::new();
        let mut seen: Vec<Value> = Vec::new();
        let mut entity = |(name, kind): &(String, String),
                          chunk: &str,
                          props: Option<&BTreeMap<String, String>>| {
            let key = entity_key(name);
            let id = entity_id(kb, &key);
            let e = ents
                .entry(id.clone())
                .or_insert_with(|| json!({ "id": id, "key": key, "name": name, "type": kind }));
            if let Some(p) = props.filter(|p| !p.is_empty()) {
                e["props"] = json!(serde_json::to_string(p).unwrap_or_default());
            }
            let m = json!({ "c": chunk, "e": id });
            if !seen.contains(&m) {
                seen.push(m);
            }
            id
        };
        if let Some((chunk, s, props)) = &subject {
            entity(s, chunk, Some(props));
        }
        let onto = o.hash();
        let rows: Vec<Value> = rels
            .iter()
            .map(|r| {
                let (s, t) = (entity(&r.source, &r.chunk, None), entity(&r.target, &r.chunk, None));
                json!({ "id": relation_id(kb, &s, &r.predicate, &t), "s": s, "t": t, "p": r.predicate, "quote": r.quote, "c": r.chunk })
            })
            .collect();
        if ents.is_empty() {
            return Ok(());
        }
        let ents: Vec<Value> = ents.into_values().collect();
        self.store()
            .query(
                "LET $k = type::record('kb', $kb); \
                 FOR $e IN $ents { \
                   UPSERT type::record('entity', $e.id) SET kb = $k, key = key ?? $e.key, name = name ?? $e.name, \
                     type = type ?? $e.type, props = $e.props ?? props, onto = onto ?? $onto; \
                 }; \
                 FOR $m IN $seen { \
                   LET $c = type::record('chunk', $m.c); LET $e = type::record('entity', $m.e); \
                   IF array::len($c->mentions[WHERE out = $e]) = 0 { \
                     RELATE $c->mentions->$e SET kb = $k; UPDATE $e SET mentions += 1; \
                   }; \
                 }; \
                 FOR $r IN $rels { \
                   LET $c = type::record('chunk', $r.c); LET $id = type::record('related', $r.id); \
                   IF record::exists($id) { \
                     IF $c NOT IN $id.evidence { UPDATE $id SET weight += 1, evidence += [$c]; }; \
                   } ELSE { \
                     INSERT RELATION INTO related { id: $id, in: type::record('entity', $r.s), out: type::record('entity', $r.t), \
                       kb: $k, predicate: $r.p, weight: 1, evidence: [$c], quote: $r.quote, accepted_by: $by, onto: $onto }; \
                   }; \
                 };",
                json!({ "kb": kb, "ents": ents, "seen": seen, "rels": rows, "by": BY, "onto": onto }),
            )
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(id: &str, text: &str) -> StoredChunk {
        StoredChunk {
            id: id.into(),
            ord: 0,
            text: text.into(),
            heading: String::new(),
            page: None,
            chars: 0,
        }
    }

    #[test]
    fn rows_become_relations_or_properties_with_their_passage() {
        let s = Sidecar {
            subject_type: "person".into(),
            facts: vec![
                Fact {
                    label: "Born".into(),
                    value: "1867 in Warsaw".into(),
                    links: vec!["Warsaw".into()],
                },
                Fact {
                    label: "Height".into(),
                    value: "1.6 m".into(),
                    links: vec![],
                },
                Fact {
                    label: "Not on the page".into(),
                    value: "x".into(),
                    links: vec!["X".into()],
                },
            ],
            ..Default::default()
        };
        let chunks = [
            chunk("a", "intro"),
            chunk("b", "- Born: 1867 in Warsaw\n- Height: 1.6 m"),
        ];
        let (r, p) = from_infobox(&s, "Ada Example", &chunks, &Ontology::default());
        assert_eq!(r.len(), 1);
        assert_eq!(
            (
                r[0].chunk.as_str(),
                r[0].source.1.as_str(),
                r[0].predicate.as_str(),
                r[0].target.0.as_str()
            ),
            ("b", "person", "born", "Warsaw")
        );
        assert_eq!(p["height"], "1.6 m");
    }

    #[test]
    fn links_between_pages_of_the_pack_keep_their_sentence() {
        let link = |u: &str, c: &str| Link {
            url: u.into(),
            text: "x".into(),
            context: c.into(),
            mentions: 1,
            role: LinkRole::Text,
            next: false,
        };
        let s = Sidecar {
            links: vec![
                link("https://w.org/Vole", "Owls eat voles."),
                link("https://w.org/Other", "Owls eat voles."),
                link("http://www.w.org/Vole/", "Again."),
            ],
            ..Default::default()
        };
        let pages = HashMap::from([("w.org/Vole".to_string(), "Vole".to_string())]);
        let r = from_links(
            &s,
            "Owl",
            &[chunk("a", "Birds.\n\nOwls eat\nvoles. And more.")],
            &pages,
            &Ontology::default(),
        );
        assert_eq!(r.len(), 1);
        assert_eq!(
            (
                r[0].target.0.as_str(),
                r[0].quote.as_str(),
                r[0].chunk.as_str()
            ),
            ("Vole", "Owls eat voles.", "a")
        );
    }
}
