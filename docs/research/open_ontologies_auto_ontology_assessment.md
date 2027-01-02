# Open Ontologies and Auto Ontology: what Nafs-Aql can learn from them

Read on 2027-01-01 for Phase 48. Clones in `vendors/` (not in git).

| Project | Revision | Licence | Size | What it is |
|---|---|---|---|---|
| [Open Ontologies](https://github.com/fabio-rovai/open-ontologies) | `4be779da` | MIT | 130k lines of Rust | An RDF/OWL engine and MCP server. Its `read` command turns a folder of documents into a graph in which every fact keeps its sentence, and lists where documents disagree |
| [Auto Ontology](https://github.com/NVIDIA/auto-ontology) | `a357da47` | Apache-2.0 | 130k lines of Python | Drafts an ontology over SQL databases for text-to-SQL agents. It also ingests documents and conversations |

Neither project has a web crawler. Neither answers questions from web pages with small local models. Both had to solve
the problems that come after the fetch: keeping facts tied to text, updating a changed source, and naming one thing one
way.

This is a reading of their source and documentation. Their published scores were not reproduced here, and nothing below
compares their accuracy with ours.

## 1. Nafs-Aql before this phase

Strong: passages with sentence windows, hybrid search from an in-process index, an ontology per base, a grounding
ladder that checks each fact's sentence, held facts with reasons, aliases, table reading without a model, seven exports.

Gaps against the owner's scenarios:

| # | Gap | Where |
|---|---|---|
| G1 | No way to fetch a URL | the gateway has no crawler; HTTP is used for local services only, and `curl` for Hugging Face |
| G2 | Web pages are read with navigation, notes and edit links mixed in | `parse.rs`, `parse_html` drops only a fixed list of tags |
| G3 | A document does not know its source, so answers cannot link to it | `store.rs`, table `document` |
| G4 | An update discards every graph fact of the document | `store.rs`, `store_chunks` deletes all passages, then `prune_graph` |
| G5 | `cardinality: one` is checked inside one passage only; two sources that disagree are not noticed | `ontology.rs`, `graph.rs` |
| G6 | A question reaches a whole base or nothing | `KnowledgeRequest` has `kb`, no narrower scope |
| G7 | Link structure and infoboxes, which are facts people already wrote down, are thrown away | `parse_html` |
| G8 | The installed app has no knowledge store | `desktop/src/local.rs`, `scripts/package_desktop_macos.sh` |

## 2. Open Ontologies, mechanism by mechanism

| Mechanism | File | In Nafs-Aql? | Decision |
|---|---|---|---|
| Every fact passes gates in order; the first failed gate is the recorded reason | `src/documents/gates.rs` | Yes, `ground.rs` and `held` (Phase 41) | Keep ours. Ours accepts a neighbouring sentence and records the step |
| One strict normalisation for quotes, with a map back to the original characters | `src/documents/normalise.rs` | Yes, `normalize_with_map` | Keep ours. Theirs also rejoins a word broken at a line end; ours does that when the PDF is read |
| A document is keyed by its path, and a new hash removes only what no other document supports | `src/documents/store.rs` (`begin`, `remove`) | Half: no stable key, all facts of the document lost | **Adapt (FR-P30..P33).** Key by URL, and go further: keep each unchanged *passage* with its vector and its facts |
| Contradictions between documents, both sentences shown | `store.rs` (`conflicts`) | No | **Adopt (FR-P40).** Single-valued comes from the ontology's cardinality or a short built-in list, not from a 1.7B model's opinion |
| "Acme Ltd" and "Acme" are one entity by rule | `src/documents/names.rs` | No | **Adopt (FR-P41)** |
| The terms in use are shown to the extractor | `src/documents/extract.rs` | No | **Skip.** Phase 20 measured that our 1.7B extractor copies names from its prompt into passages that do not contain them |
| A settling request asks the model which terms mean the same, and code checks the answer | `src/documents/settle.rs` | Name vectors and aliases do this for entities | **Skip** for now: one more model pass per base, and predicates are already mapped by the ontology |
| Graph communities returned as skeletons without a model | `src/communities.rs` | Yes, Louvain and themes | Keep ours |
| Certificates, OWL reasoning, SHACL, provers | `lean/`, `reason.rs`, `tableaux.rs` | No | **Skip.** They prove what follows from axioms. Packs are read from prose and have few axioms. The Turtle export lets a person use Open Ontologies on a pack |
| Bi-temporal facts | `src/temporal.rs` | No | **Adapt, small (FR-P34).** Each page records when it was fetched and when its text last changed, and answers show it |
| MCP tools for reading documents | `src/documents/tools.rs` | `nafs-mcp` has search and ask | **Adapt (FR-P62)**: tools for packs and units |

## 3. Auto Ontology, mechanism by mechanism

| Mechanism | File | In Nafs-Aql? | Decision |
|---|---|---|---|
| Passages follow section boundaries, so an edit does not move the passages after it | `documents/chunking.py` | Our splitter also fills passages across sections | **Measure (FR-P32):** how many passages survive an edit under each, and what it does to retrieval |
| Vectors of unchanged text are copied from the version being replaced | `documents/ingest.py` (`_reuse_vectors`) | Yes (FR-K73) | Extend to graph facts |
| All or nothing: a failed update leaves the old version as it was | `documents/ingest.py` | No fetch, so no case yet | **Adopt (FR-P33)** |
| A citation carries the hash of the text it cites | `documents/evidence.py` | Passage id only | **Adapt.** A passage keeps its id while its text is unchanged, so an old citation opens the same words or says they are gone |
| Every limit in one file, each with a message a person can read | `documents/limits.py` | Yes, `Limits` | Extend to the crawl |
| Cheap arithmetic checks run before any model check | `conversations/semantic/audit.py` | Partly | **Adopt** as a rule: page kind, main text, links and facts are decided by rules, and the model is asked only for what rules cannot say |
| A model answer is kept only if each part names something that was sent | `semantic/supplements.py`, `retrieval/.../evidence_conflict.py` | Yes, for facts | **Adopt** for the crawl plan and the study questions |
| Experts certify, and a certified item survives a rebuild | `dal/*_reviews.py` | No | **Skip** for 0.5.0; the ontology is the person's control today |
| Term families, foreign keys, SQL attributes, 13 connectors | `semantic/`, `connectors/` | No | **Skip.** They describe relational databases |
| Judge the ontology by the lift in answers | README, evaluation repository | Yes, our evaluation habit | Keep |

## 4. What neither project has, and a crawler needs

1. **Focused crawling.** Links are followed best first, by how close their words are to what the person asked about.
   The local embedder scores them, so no page is fetched just because it is linked.
2. **Main text.** Wikipedia, documentation generators and plain articles each have a recognisable layout. Rules take the
   article and leave navigation, edit links, notes and reference lists.
3. **Facts already written down.** An infobox row ("Founded: 1998") and a link inside a sentence are a fact and an
   entity mention made by a person. Reading them costs no model time.
4. **Change detection on text, not on bytes.** A page's HTML changes on every request (tokens, dates, banners). The
   hash is taken over the extracted text.
5. **Safety.** A URL is attacker-controlled input: private addresses, redirects, very large bodies, endless link spaces
   and text that addresses the model.

The specification built on these decisions is [SPECS.md](../../SPECS.md).
