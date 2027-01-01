# Phase 41: the knowledge graph under an ontology

Measures [decision 031](../../docs/decisions/031-ontology-phase41.md): what an ontology with relation types, the
grounding ladder, short-form aliases and table reading change in the graph System 1 builds from a person's documents.

## Data

`domains/` is Ontology Anything's domain benchmark (github.com/gogoymh/ontology-anything @ e8d4632, Apache-2.0, see
`domains/LICENSE`): 5 user schemas (contracts, medical, meetings, orders, papers), 30 short English documents
(about 1.3 KB each, Markdown and plain text, some with tables) and their gold graphs: 370 entities, 434 relations.
All 30 are test documents; there is no other split. The v2 prompt was revised once after reading System 1's replies to
one of them (`papers_01`): relation ends must be names from the entity list, never a type name (A-213).

## Arms

| Arm | Code | Ontology given to the model | Replies |
|---|---|---|---|
| **A** | Phase 40 (4013c8e, a worktree with a two-function shim) | version 1: each schema's entity types and their descriptions | `replies_v1.json` |
| **B** | Phase 41 | version 2: the whole schema (types with properties, relation types with source and target) | `replies_v2.json` |
| **C** | Phase 41 | version 1, as A | A's replies, so C isolates the checks |

System 1 (Qwen3-1.7B Q4_K_M on Smiley Core, greedy, at most 700 tokens a reply, at most 10 entities and 10 relations),
the Phase 21 chunker (1,200 characters, 150 overlap): 72 passages, 72 model calls in each arm (every passage had
enough prose to go to the model, so table reading saved no call here; it added 14 facts in B).

Scoring (`examples/ontology_eval.rs score`): an entity is right when its type matches and a normalised name or alias
matches the gold; a relation when its type matches and both ends match in direction; *untyped* relations need only
the ends. The unsupported fact rate counts extra entities whose name is not in the document and extra relations whose
ends are not named within two sentences of each other, over all predicted facts.

## Results

| | A: Phase 40 | C: Phase 41 checks, same replies | **B: Phase 41** |
|---|---|---|---|
| Entity precision · recall · **F1** | 0.191 · 0.176 · **0.183** | 0.619 · 0.570 · **0.594** | 0.760 · 0.608 · **0.676** |
| Relation precision · recall · **F1** | 0.096 · 0.044 · **0.060** | 0.120 · 0.046 · **0.067** | 0.776 · 0.207 · **0.327** |
| Untyped relation precision · recall · F1 | 0.426 · 0.190 · 0.262 | 0.466 · 0.178 · 0.257 | 0.793 · 0.218 · 0.342 |
| Unsupported fact rate | 7.6 % (41 facts) | 3.9 % (20) | **1.5 %** (6) |
| Mean of entity and relation F1 | 0.122 | 0.331 | **0.502** |
| Facts held back, with a reason | 0 (dropped silently) | 61 | 93 |
| Replies that were not valid JSON | 6 | 6 | 4 |
| Relations accepted by quote · sentence · window · table | 197 by exact quote | 138 · 18 · 11 · 0 | 89 · 6 · 7 · 14 |
| Checks per passage (shared machine) | 2.27 ms | 0.58 ms | 1.44 ms |

Mean of entity and relation F1 per domain:

| Domain | A | C | B |
|---|---|---|---|
| contracts | 0.194 | 0.355 | 0.597 |
| medical | 0.065 | 0.242 | 0.421 |
| meetings | 0.060 | 0.338 | 0.372 |
| orders | 0.107 | 0.397 | 0.742 |
| papers | 0.184 | 0.309 | 0.329 |

## Reading

- **The type mapping fix alone** (A to C, same replies) triples entity F1, 0.183 to 0.594: Phase 40 mapped the
  schema's own types (`party`, `medication`, `participant`) onto its default names, so a correctly typed entity was
  scored, and stored, under the wrong type.
- **The checks halve unsupported facts** on the same replies (41 to 20) and cost 5 true untyped relations (80 to 75);
  untyped precision rises 0.426 to 0.466.
- **Relation types make relations usable** (C to B): with free predicates only 20 relations of 434 carry the schema's
  type; with relation types in the prompt and mapped in code, 90 do, at precision 0.78.
- **Recall is the open problem**: System 1 states about a fifth of the gold relations. The second "glean" pass that
  Ontology Anything uses is the next thing to measure (spec section 9).
- These numbers compare arms on the same documents. They are not comparable with Ontology Anything's published scores,
  which come from hosted models making about 20 calls per document.

## Other measurements

- Export of a graph with 20,000 entities and 40,000 relations (release build, shared machine): JSON 281 ms, Turtle
  156 ms, JSON-LD 901 ms (20 s before a fix found by this measurement: each entity scanned every relation), GraphML
  298 ms, Mermaid 36 ms (capped edges), Neo4j nodes 43 ms and relations 105 ms. NFR-K19 (under 5 s) holds.
- Recording took 5,149 s for A's replies and 5,127 s for B's, both arms at once on the shared 4-core machine at load
  averages between 50 and 770 (other people's processes); model time is not compared.

## Reproduce

```bash
cd rust
cargo build --release -p nafs-kb --example ontology_eval
E=target/release/examples/ontology_eval; D=../benchmarks/ontology_phase41
$E record --domains $D/domains --onto v2 --url http://127.0.0.1:8201/v1 --max-tokens 700 --out $D/replies_v2.json
$E record --domains $D/domains --onto v1 --all-passages --url http://127.0.0.1:8201/v1 --max-tokens 700 --out $D/replies_v1.json
$E score --domains $D/domains --onto v2 --replies $D/replies_v2.json > $D/score_B.json
$E score --domains $D/domains --onto v1 --replies $D/replies_v1.json > $D/score_C.json
```

Arm A builds the same example in a worktree of 4013c8e with `read_passage` = `parse_extraction_under` and
`needs_model` = true appended to its `graph.rs`.
