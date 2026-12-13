# Ontology Anything and the Nafs-Aql knowledge graph (Phase 41)

Assessment written on 2026-12-13 for the owner's request to study `third_party/ontology-anything`, find the gaps in
Nafs-Aql's knowledge graph and ontology, and reuse what fits. The specification is
[`ontology_upgrade_spec.md`](../spec/ontology_upgrade_spec.md); the decision is
[`031-ontology-phase41.md`](../decisions/031-ontology-phase41.md); measurements are in section 7 and
`benchmarks/ontology_phase41/`.

## 1. What Ontology Anything is

`github.com/gogoymh/ontology-anything`, read at `e8d4632` (2026-12-12), Apache-2.0, about 88,000 lines of Rust
(chapter I of the author's "Ontology Trilogy"). One stateless service (CLI, HTTP, gRPC) turns text, office documents,
images, audio and video into a schema-grounded graph of entities and relations, with the source of every fact. Its
claims rest on four ideas:

1. **Schema first.** An `OntologySchema` declares entity types (description, typed properties, keys, synonyms,
   `subclass_of`), relation types with a source and a target type (domain and range), cardinality, and constraints
   (unique, required, enum, range, pattern, irreflexive, relation count). Three modes: `strict` keeps only declared
   types, `hybrid` keeps declared types and lists new ones as proposed extensions, `auto` induces a schema with one
   model call.
2. **Proof before output.** A model's fact survives only when Rust finds its evidence in the cited source. A relation's
   quote must be in the source *and name both ends*; a quote that misses an end is widened to its sentence, or to
   the sentences around it when it refers to an end by a pronoun. Everything that fails lands in `held` with a reason
   (`evidence_not_found`, `type_conflict`, `schema_violation`, `conflict`, `chunk_failed`, ...), never silently.
3. **Rules before models.** Tables (CSV, TSV, JSON, YAML, XML, Markdown) become entities and relations by matching
   their headers against the schema, with zero model calls.
4. **Swappable outputs.** One intermediate form (`OntologyIR`) is written as a property graph, JSON-LD, Turtle,
   GraphML, Mermaid or Neo4j CSV.

What we did **not** find worth taking: the benchmark strategies `grounded_v14`..`v17` (two or three prompted "views"
per document, fused by agreement and scored by a hosted decision model; about 20 calls per document, built around a
hosted Gemini model), and `grounded_v3/symbolic.rs` (hand-written English sentence rules, some of which name phrases
of the project's own gold documents). Neither runs on a 1.7B CPU model, and the second is fitted to its test data.

## 2. Nafs-Aql's graph before Phase 41

Built in Phase 3 (FR-K30..K34) and extended in Phases 21, 25 and 39. Per passage, System 1 (Qwen3-1.7B) writes one
JSON object with a context line, at most 10 entities `{name, type}` and 10 relations `{source, predicate, target,
quote}`. Rust checks it against a JSON Schema, keeps entities whose words occur in the passage, keeps a relation only
when its quote occurs verbatim after whitespace is collapsed, merges entities by a lower-case key and then by name
vector (same type, cosine >= 0.92), and stores them in SurrealDB. Retrieval walks two hops from the entities nearest
the question and fuses the cited passages with the search order (RRF). A model-free passage-and-term graph with
Personalized PageRank serves when no model graph exists.

## 3. Gaps, each checked in the code

| # | Gap | Where | Ontology Anything's answer |
|---|---|---|---|
| G1 | **A custom ontology loses its own types.** `kind_of` maps any type the model writes onto the 8 default names, anything else onto `concept`; a base whose ontology lacks `concept` then gets its *last* type. A base declaring `ship` and `port` sees every `ship` stored as `port`. | `graph.rs` `kind_of`, `parse_extraction_under` | types and synonyms looked up in the schema itself (`SchemaIndex`) |
| G2 | **No relation types.** The ontology is a list of entity types; predicates are free text ("is part of", "part of", "belongs to" are three edges). FR-K54 promised relation types in Phase 21; they were not built. | `graph.rs` `Ontology` | `RelationTypeDef {name, description, source, target, cardinality}` |
| G3 | **No domain and range check.** Nothing checks that `works_at` joins a person to an organization; an edge written backwards is stored backwards. | none | `validator.rs`, `enforce_relations`: swap a reversed edge, hold a misfit as `type_conflict` |
| G4 | **Quote check is brittle and too lenient at once.** Exact substring after whitespace only: a curly quote, a trailing full stop added by the model or a case change loses a true relation; but any real sentence of the passage passes, even one that names neither end. | `graph.rs` `verified_quote` | `locate_quote` (trim, typographic plain forms) and the grounding ladder (quote, sentence, pronoun window must name both ends) |
| G5 | **Rejected facts vanish.** A reply that fails the schema marks its passage done with nothing stored; a dropped relation is a number in a log line. The spec's FR-K55 says "recorded on the document"; it is not. | `lib.rs` `graph_document` | `HeldFact {kind, name, reason, detail, provenance}` kept beside the graph |
| G6 | **No offsets, no record of the check.** A relation keeps one quote, no character span, no note of which check accepted it, and no ontology hash, although `Ontology::hash` says it is "recorded with every extraction". | `store.rs` `related` | `Provenance {char_start, char_end, verified}`, `FactLineage.accepted_by` |
| G7 | **Short names split entities.** "Okonjo" after "Mireille Okonjo", "TideNet" after "TideNet: Lightweight Segmentation ..." become separate nodes unless the embedder happens to put them above 0.92. No aliases are stored. | `lib.rs` resolution | `resolve`: short-form join with a uniqueness test, aliases kept |
| G8 | **Tables go through the model.** CSV and XLSX become Markdown tables and are read by the 1.7B model like prose, about 20 s per passage, with no use of the header. | `parse.rs`, `graph_document` | `record_table.rs`: header matched to the schema, zero model calls |
| G9 | **No way out.** The model graph cannot be exported; `/v1/compile` writes only the model-free text graph as Markdown. | `nafs-context` `compile` | Turtle, JSON-LD, GraphML, Mermaid, Neo4j CSV serializers |
| G10 | **No quality measure.** `graph_bench` reports parse rate and counts; there is no precision, recall or unsupported-fact rate against a gold graph (NFR-K12 was deferred). | `examples/graph_bench.rs` | `bench/accuracy.rs`: entity and relation P/R/F1 and the unsupported fact rate (UFR) on gold with evidence spans |
| G11 | **The ontology cannot be edited in the product.** The API has GET/PUT; the web UI has no editor. | `app.js` | n/a (CLI and schema files) |

## 4. What we reuse, and how

Ontology Anything is Apache-2.0, so code may be adapted with attribution (`NOTICE`, and a header on each file that
carries adapted code). We adapted, rather than copied whole, because its types (`OntologyIR`, `MultimodalChunk`,
`PipelineContext`) do not exist here and Nafs-Aql's names and limits differ.

| Reused | From | Into | Kind |
|---|---|---|---|
| Normaliser with an origin map (NFC, case fold, separator punctuation, digit grouping), ASCII word boundaries (its bounded fuzzy match was left out: a misspelt name or quote is held, not guessed) | `pipeline/grounded_v2/verify.rs` | `nafs-kb/src/ground.rs` | adapted code |
| `locate_quote` (trim, typographic plain forms), the relation grounding ladder (`names_one_of`, `sentences_around`, pronoun window, elided or missing quote read from the sentence naming both ends), `short_forms`, `strip_honorific` | `pipeline/schema_driven/mod.rs` | `ground.rs` | adapted code |
| Relation types with source and target, synonyms, typed properties, keys, cardinality, `irreflexive`; strict / hybrid modes | `schema/mod.rs` | `graph.rs` `Ontology` (version 2, still accepts version 1 JSON) | design |
| Swap a reversed edge, hold a misfit, hold competing single-valued edges as a conflict | `schema_driven::enforce_relations` | `ontology.rs` `enforce` | design, re-written |
| Held facts with reasons | `ir/mod.rs` `HeldFact`, `HeldReason` | `graph.rs` `Held`, SurrealDB table `held` | design |
| Short-form entity join with a uniqueness test | `schema_driven::resolve` | `ground.rs` `short_form_of` | design, re-written |
| Header-to-schema table reading | `schema_driven/record_table.rs` `map_columns` | `nafs-kb/src/records.rs` (Markdown tables, since CSV and XLSX already arrive as Markdown) | design, re-written smaller |
| Turtle, JSON-LD, GraphML, Mermaid, Neo4j CSV writers | `serializer/*.rs` | `nafs-kb/src/graph_export.rs` | design |
| Entity and relation P/R/F1 and UFR | `bench/accuracy.rs` | `examples/ontology_eval.rs` | design |
| The domain benchmark (5 user schemas, 30 self-authored documents, 370 entities, 434 relations) | `datasets/domains` | `benchmarks/ontology_phase41/domains/` | data, copied with attribution |

Not reused: the multi-view strategies and the hosted calibration model (cost and lock-in, section 1); the symbolic
English rules (fitted to their gold); schema induction from a model call (a 1.7B model writes poor schemas; a person
editing the ontology in the UI is cheaper and better); the blind direction re-read (doubles the extraction cost; the
reversed-edge swap covers the common case for free); the per-document "glean" call (doubles the cost; noted as future
work in section 8); OWL/Turtle import (a 740-line parser for a format few users bring; JSON in their schema format is
accepted instead).

## 5. Why each choice fits a CPU-only 1.7B extractor

- The checks are pure Rust and cost microseconds per relation; the model call (about 20 s per passage on this Mac)
  dominates, so every precision gain from checking is free.
- Relation types and domain/range move work from the model to the code: the 1.7B model only has to pick a name from a
  short list, and Rust repairs direction and refuses misfits.
- The table reader removes model calls entirely for the passages where the model is weakest (wide rows of numbers).

## 6. Risks

- **Stricter grounding drops true relations** whose quote names an end only by a word the model did not list ("the
  company"). Mitigation: those land in `held` as `weak_evidence` with the quote, so the person sees them; the measure
  in section 7 reports recall as well as precision.
- **Typed relations reduce recall on an open ontology.** The default ontology keeps open mode: free predicates stay
  allowed when no relation type is declared, so existing bases build as before.
- **Version 1 ontologies** (types only) must keep working: they parse unchanged and build in open mode.

## 7. Measured

On Ontology Anything's domain benchmark (5 schemas, 30 documents, System 1, 72 passages per arm; details in
`benchmarks/ontology_phase41/README.md` and decision 031): entity F1 0.183 (Phase 40) to 0.676, typed relation F1
0.060 to 0.327, unsupported fact rate 7.6 % to 1.5 %. On Phase 40's own replies the Phase 41 checks alone give entity
F1 0.594 (G1 was most of the gap) and halve unsupported facts, at a cost of 5 of 80 true relations (ends only).
Relation recall stays low (0.21): System 1 states about a fifth of the gold relations, which makes the glean pass the
first item below. Checks take 1.44 ms per passage; every export format writes 20,000 entities and 40,000 relations in
under 1 s.

## 8. Future work

- A second "relation review" call per passage (Ontology Anything's glean pass) for passages with two or more entities
  and few relations: measure its recall gain against its doubled cost.
- Cardinality across documents (today it is enforced within a passage).
- Property extraction by the model (today properties come from tables only).
