# Ontology upgrade specification (Phase 41)

Status: built (2026-12-13). Assessment: [`ontology_anything_assessment.md`](../research/ontology_anything_assessment.md).
Decision: [`031-ontology-phase41.md`](../decisions/031-ontology-phase41.md). Code: `rust/crates/nafs-kb/src/graph.rs`
(ontology version 2, prompt, parse), `ground.rs` (normaliser and grounding ladder, adapted from Ontology Anything,
Apache-2.0), `ontology.rs` (mapping, domain and range, conflicts, import), `records.rs` (tables), `graph_export.rs`
(Turtle, JSON-LD, GraphML, Mermaid, CSV), `store.rs` (`held` table, provenance fields), `lib.rs` (`graph_document`),
`nafs-gateway/src/kb.rs` (routes), `nafs-web/assets/app.js` (ontology editor, held list, export). Evaluation:
`examples/ontology_eval.rs`, `benchmarks/ontology_phase41/`.

Numbering continues the knowledge specs: FR-K83..K95, NFR-K17..K19, SR-K14.

## 1. Ontology version 2

**FR-K83 Form.** An ontology is JSON. Version 1 (`{"types": [...]}`) stays valid and means version 2 with no relation
types, no properties and mode `open`.

```json
{"version": 2, "mode": "strict",
 "types": [
   {"name": "author", "definition": "a named person who wrote a paper", "synonyms": ["researcher"]},
   {"name": "paper", "definition": "a research paper, named by its title",
    "properties": {"year": {"type": "integer"}, "venue": {"type": "string"}}}],
 "relations": [
   {"name": "authored", "definition": "author wrote paper", "source": "author", "target": "paper"},
   {"name": "affiliated_with", "definition": "author works at institution", "source": "author",
    "target": "institution", "cardinality": "many"}]}
```

- `types`: 1..24. `name` lower-case `[a-z][a-z0-9_-]{0,31}`, unique; `definition` 1..200 characters; `synonyms`
  0..8 words the model may write for the type (each 1..40 characters); `properties` 0..12 named
  `{type: string|integer|number|boolean|date, enum?: [...]}`. The last type is the catch-all.
- `relations`: 0..32. `name` lower-case `[a-z][a-z0-9_]{0,39}`, unique, not equal to a type name; `definition`
  1..200; `source` and `target` a declared type name or `*`; `synonyms` 0..8; `cardinality` `many` (default) or
  `one` (a source has at most one target); `irreflexive` (default true).
- `mode`: `open` or `strict`. Default `open` when `relations` is empty, else `strict`.
- `hash()` covers everything above in canonical order; a version 1 ontology keeps its old hash.

**FR-K84 Import.** `PUT /v1/kb/{kb}/ontology` also accepts the schema format of Ontology Anything and
auto-ontology-mcp (`{"entity_types": [...], "relation_types": [...]}`): `PascalCase` and `UPPER_SNAKE` names become
`snake_case`, `description` becomes `definition` (cut to 200), `source`/`target` map through the same renaming,
`cardinality` `n:1`/`1:1` becomes `one`, everything else `many`; unknown keys are ignored and listed in the reply's
`notes`. The result must pass FR-K83.

## 2. Extraction under the ontology

**FR-K85 Type mapping (fixes the custom-ontology bug).** A type the model writes is folded (lower case, letters and
digits only) and looked up, in order, among the ontology's type names, its synonyms, and the built-in synonym table
(`algorithm` -> `method`, ...) when the target of that table is declared. No match: mode `open` gives the catch-all;
mode `strict` holds the entity (`type_conflict`) and every relation that uses it.

**FR-K86 Prompt.** With no relation types the prompt is the Phase 39 prompt, byte for byte (no change for existing
bases). With relation types the prompt lists them as `name (source -> target): definition`, asks that `predicate` be
one of the names with the source and target in that direction, and asks that a relation's `quote` name both ends.
With `constrain` on, the JSON Schema sent to the engine restricts `type` and, with relation types, `predicate` to
enums of the declared names.

**FR-K87 Relation mapping and domain/range.** A predicate is folded and looked up among relation names and synonyms
(spaces and `_` are equivalent). Mapped: the stored predicate is the relation's name. Then, with `is_a` meaning equal
or `*`:
1. source and target types fit -> kept;
2. they fit the other way round -> source and target are swapped, kept (`swapped` noted);
3. an end that the model did not list as an entity (typed as the catch-all) takes the declared type of that end;
4. otherwise -> held, `type_conflict`, with the two types in `detail`.

Not mapped: mode `open` keeps the free predicate (Phase 39 behaviour); mode `strict` holds it (`type_conflict`,
"relation type not in the ontology").

**FR-K88 Single-valued relations.** For a relation with `cardinality: one`, two different targets for one source in one
passage are both held as `conflict`, each with its quote; neither is stored.

## 3. Evidence

**FR-K89 Quote location.** A relation's quote is located in the passage, in order: as written; with sentence
punctuation and quote marks trimmed from its ends; with typographic quotes and dashes made plain; all three after
whitespace is collapsed and case is folded. The match gives the character span in the passage.

**FR-K90 Grounding ladder.** A located quote supports a relation only when it names both ends. Names of an end: its
name, its aliases and its short forms (FR-K92), matched on the normalised text (NFC, case fold, separator
punctuation as space, `1,000` = `1000`) with word boundaries for ASCII letters and digits. In order:
1. the quote names both ends -> kept, `accepted_by = "quote"`;
2. the sentence holding the quote names both -> kept, the evidence becomes that sentence, `"sentence"`;
3. the quote uses a pronoun and the quote's sentence with one sentence each side names both -> kept, `"window"`;
4. one end in that window and the other anywhere in the passage -> held, `weak_evidence`;
5. otherwise -> held, `evidence_not_found` ("the quote names neither end" or "the quote is not in the passage").

A missing quote, or one elided with `...` or `…` whose parts are all in the passage, is replaced by the first sentence
of the passage that names both ends (`"sentence"`); none -> held, `evidence_not_found`. Quotes shorter than 12
characters are treated as missing.

**FR-K91 Held facts.** Everything not stored is kept in the table `held` with `kb, doc, chunk, kind`
(`entity|relation|passage`), `name` (`source -> predicate -> target` for a relation), `reason`
(`evidence_not_found|weak_evidence|type_conflict|conflict|reply_invalid`), `detail`, `quote`, `created_at`; at most 24
per passage. A reply that fails the schema is held as `reply_invalid` with the parser's reason. `GET
/v1/kb/{kb}/graph/held?reason=&limit=` lists them newest first (limit 1..500, default 100); graph stats add `held`
and a count per reason. A fresh build deletes them; deleting a document deletes its held facts.

**FR-K92 Short forms and aliases.** Short forms of a name: the label before a colon ("TideNet" of "TideNet:
Lightweight ..."), the name without a courtesy title ("Naomi Castell" of "Dr. Naomi Castell"), and the first or last
word of a multi-word name when it is capitalised, at least 4 characters, not a stop word and not all digits. Within a
passage and within a document, an entity whose name is a short form of exactly one other entity of the same type is
that entity: its relations move to it and its name is stored as an alias (`entity.aliases`).

**FR-K93 Provenance.** `related` gains `span` (the start and end character of the first evidence in its passage),
`accepted_by` (`quote|sentence|window|table`) and `onto` (the ontology hash at extraction); `entity` gains `aliases`,
`onto` and `props` (properties from tables). Existing records read as empty.

## 4. Tables without a model

**FR-K94 Record tables.** A passage holding a Markdown table (header, separator row, rows; CSV, TSV and XLSX arrive in
this form) is read by rule when its headers match the ontology:
- a header whose fold equals a type name or synonym, optionally followed by `name`, `title` or `id`, is a type column;
  the first type column is the row's entity; a header `name` or `title` with no type column names the row's entity,
  typed by the type whose properties match the most other headers (at least one);
- another type column gives an entity of that type joined to the row's entity by the only relation type declared
  between the two types (either direction, stored in the declared direction); none or several -> no relation;
- a header matching a property of the row's type (after a bracketed unit such as `(USD)` is dropped) is stored in
  `props`, as a number when the cell is one;
- empty cells and rows whose first cell starts with `total` or `subtotal` are skipped. Each fact's quote is its row
  line, `accepted_by = "table"`. At most 200 rows per passage.

When the table reader yields facts and the passage has fewer than 200 characters outside the table, the model is not
called for that passage; otherwise the model reads it too and the two results are merged by key.

## 5. Export

**FR-K95 Export.** `GET /v1/kb/{kb}/graph/export?format=` writes the model graph (at most 20,000 entities):

| format | content type | form |
|---|---|---|
| `json` | application/json | `{meta, ontology, entities[{id,name,type,aliases,mentions,props}], relations[{id,source,predicate,target,weight,quote,span,accepted_by,evidence}]}` |
| `turtle` | text/turtle | `@prefix nafs: <urn:nafs:kb:{kb}/>`; ontology as `owl:Class` and `owl:ObjectProperty` with `rdfs:domain`/`rdfs:range`; entities `nafs:e_<id> a nafs:<type>; rdfs:label`; relations as triples plus an `rdf:Statement` carrying the quote |
| `jsonld` | application/ld+json | the same graph with `@context` |
| `graphml` | application/graphml+xml | nodes with `name`, `type`, `mentions`; edges with `predicate`, `weight`, `quote` |
| `mermaid` | text/plain | `graph LR`, at most 300 edges by weight |
| `nodes_csv`, `relations_csv` | text/csv | Neo4j `neo4j-admin import` headers (`id:ID`, `:LABEL`, `:START_ID`, `:END_ID`, `:TYPE`) |

## 6. Interface

- `GET /v1/kb/{kb}/ontology` adds `version`, `mode`, `relations`.
- `PUT /v1/kb/{kb}/ontology` accepts FR-K83 and FR-K84 bodies; replies `{types, relations, mode, hash, notes}`.
  Changing it does not rebuild; the UI offers "Build again from the start".
- Web UI, Knowledge > graph card: an **Ontology** editor (the JSON with Check, Save, Restore default, and "Load a
  template" for papers, people and organisations, orders, meetings), a **Held back** list with the reason and quote,
  an **Export** menu, and the entity panel shows aliases and how each fact was accepted.

## 7. Non-functional

- **NFR-K17** The checks add at most 2 ms per passage (measured by `ontology_eval`), against about 20 s of model time.
- **NFR-K18** A version 1 ontology yields the same prompt and the same stored graph as Phase 40, except for the fixed
  type mapping (FR-K85) and the stricter evidence check (FR-K90), both measured.
- **NFR-K19** Export of a 20,000-entity graph completes in under 5 s.
- **SR-K14** Held facts and exports carry passage text; they follow the base's access rules (same auth and origin
  guard as the graph routes) and are deleted with the base or the document.

## 8. Evaluation

`cargo run --release -p nafs-kb --example ontology_eval -- record|score ...` on the domain benchmark copied from
Ontology Anything (5 user schemas, 30 documents, 370 gold entities, 434 gold relations): entity and relation
precision, recall and F1 (entity: same type and a shared normalised name or alias; relation: same type and both ends
matched, in direction), untyped relation F1 (ends only), and the unsupported fact rate (an extra entity whose name is
not in the document; an extra relation whose ends are not named within two sentences of each other). The model's
replies are recorded once per arm, so the checks can be compared on the same replies without the model.

Arms: **A** Phase 40 code with a version 1 ontology made from each schema's types; **B** Phase 41 code with the full
version 2 ontology; **C** Phase 41 checks on A's replies (the checks alone, same prompt).

## 9. Deferred

Glean call (second relation pass), cardinality across documents, property extraction by the model, OWL import,
schema induction by a model, editing entities (merge, split, rename) in the UI.
