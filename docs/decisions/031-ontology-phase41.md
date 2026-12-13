# Decision 031: An ontology that governs the knowledge graph, after Ontology Anything (Phase 41)

Date 2026-12-13. Status: **adopted, on by default** for every base; a base with the default ontology builds with the
Phase 21 prompt unchanged. Assessment [`ontology_anything_assessment.md`](../research/ontology_anything_assessment.md);
specification [`ontology_upgrade_spec.md`](../spec/ontology_upgrade_spec.md); measurements
[`benchmarks/ontology_phase41/`](../../benchmarks/ontology_phase41/).

## Context

Ontology Anything (github.com/gogoymh/ontology-anything @ e8d4632, Apache-2.0) is a Rust service that turns documents
into a graph under a user's schema, with provenance for every fact. Reading Nafs-Aql's graph code against it found
eleven gaps (G1 to G11 in the assessment). G1 was a defect: under a person's own ontology a correctly typed entity
(`ship`) was mapped onto a default name, then `concept`, then the ontology's last type. Relations had no types and no
direction check; the quote check was both brittle (a curly quote lost a true relation) and silent (a rejected fact
left no trace); short names split entities; tables went through the model; the graph could not be exported or
measured; the ontology could not be edited in the product.

## Decisions

1. **Ontology version 2** (FR-K83 to FR-K88): types with synonyms and properties; relation types with source, target,
   synonyms and cardinality; open mode without relation types (the Phase 21 prompt byte for byte), strict mode with
   them. Ontology Anything's schema files are imported as they are (`PUT /v1/kb/{kb}/ontology`).
2. **Type mapping fixed** (G1): name, then synonym, then the built-in table only where its target is declared; an
   unknown type in open mode is left untyped, in strict mode held back.
3. **Relation mapping in code, not in the model**: name or synonym, verb root, passive with the ends swapped;
   domain and range checked, a reversed edge swapped, a conflict held back.
4. **A grounding ladder** (FR-K89, FR-K90; adapted code in `nafs-kb/src/ground.rs`): quote, its sentence, a pronoun
   window, the one sentence that names both ends for a missing quote; each relation stores its span, the step that
   accepted it and the ontology hash. Ontology Anything's hosted "weak evidence" scorer and its bounded fuzzy match
   were not taken: what fails is held, not guessed.
5. **Held, never dropped** (FR-K91): a `held` table and `GET /v1/kb/{kb}/graph/held`, shown as "Held back" with a
   plain reason; deleted with its document or base (SR-K14).
6. **Short forms join their full name within a document** as aliases (FR-K92, A-216).
7. **Tables by header, without the model** (FR-K94, A-217).
8. **Export** in seven formats (FR-K95): JSON, Turtle, JSON-LD, GraphML, Mermaid, Neo4j nodes and relations CSV.
9. **Not taken**: Ontology Anything's multi-view strategies (about 20 hosted-model calls per document), its symbolic
   extractor (fitted to its own gold set), schema induction, the second "glean" pass and OWL import (deferred).

## Measured

Ontology Anything's domain benchmark: 5 schemas, 30 documents, 370 gold entities and 434 gold relations; System 1,
72 passages per arm (`benchmarks/ontology_phase41/README.md`). A = Phase 40 code with each schema's types; C = Phase
41 checks on A's replies; B = Phase 41 with the whole schema.

| | A: Phase 40 | C: checks only | **B: Phase 41** |
|---|---|---|---|
| Entity F1 (precision · recall) | 0.183 (0.19 · 0.18) | 0.594 (0.62 · 0.57) | **0.676** (0.76 · 0.61) |
| Relation F1, typed (precision · recall) | 0.060 (0.10 · 0.04) | 0.067 (0.12 · 0.05) | **0.327** (0.78 · 0.21) |
| Relation F1, ends only | 0.262 | 0.257 | 0.342 |
| Unsupported fact rate | 7.6 % | 3.9 % | **1.5 %** |
| Facts held back with a reason | 0 (dropped silently) | 61 | 93 |
| Checks per passage | 2.27 ms | 0.58 ms | 1.44 ms (NFR-K17: at most 2 ms) |
| Export, 20,000 entities and 40,000 relations | none | | every format under 1 s (NFR-K19: under 5 s) |

The type mapping fix alone triples entity F1 on the same replies. The checks halve unsupported facts and cost 5 of 80
true relations (ends only). Relation types lift typed relations from 20 to 90 of 434. Recall stays the weak point:
System 1 states about a fifth of the gold relations. The 30 documents are test documents only, and the v2 prompt was
revised once after reading the replies to one of them (A-213).

## Consequences

A base with its own ontology now keeps its own types, and every fact in its graph carries the step that accepted it.
Facts that fail are visible and explained. Existing bases are unchanged until a person saves an ontology with
relation types. Open items: the glean pass, cross-document cardinality, properties from prose.
