# Vector and graph retrieval: the state of the art and where Nafs-Aql stands (Phase 47)

2026-12-25. Research for [`rag_sota_upgrade_spec.md`](../spec/rag_sota_upgrade_spec.md). It continues
[`knowledge_sota_2026.md`](knowledge_sota_2026.md) (Phase 25) and [`sota_phase44.md`](sota_phase44.md); what those
notes settled is cited, not repeated. Marking: **M** measured on this machine in this phase (files in
`benchmarks/phase47_rag/`), **Mp** measured here in an earlier phase, **V** source page opened for an earlier note,
**S** a web search summary read in this phase (the page itself was not opened), **R** recalled and not re-checked.
Nothing marked S or R should be quoted as a verified figure.

**Setting.** A 4-core Intel i3-8100 (AVX2 and FMA, no AVX-512), no GPU, shared with other heavy jobs: the load
average was between 26 and 515 while this phase was measured (four cores), so every time below is **SHARED MACHINE**.
Model tokens are the scarce resource: one chat call is seconds, so a retrieval method that needs a model call per
query or per passage is out unless it replaces something more expensive. Real bases here hold hundreds to a few
thousand passages of 1,024 dimensions.

## 1. The pipeline as it stood, and where its time goes

Parse → 1,200-character passages with a heading path → SurrealDB as the source of truth → an in-process index per
base (BM25F inverted index, unit vectors scanned exactly with an AVX2/FMA dot product, sentence-window vectors, a
passage-and-term graph built from the text with no model) → reciprocal-rank fusion (vector weight 0.1) → optional
Personalized PageRank arm → sentence packer. A model-built, ontology-governed graph (typed relations with quotes) sits
beside it for people to read.

Profile of one search on the 847-passage paper base (M, `eval_zvazrb.json`; medians per call **at load 370 to 430**,
so the absolute values are several times what an idle machine gives; the proportions are what to read):

| Stage | Time |
|---|---|
| Embedding a new question (the embedding server; Mp, Phase 25, not re-measured) | 146 ms idle, 779 ms under load |
| Analysing the question into terms | 11 µs |
| Words: full BM25F search, k 8 | 84 µs |
| Vectors: exact scan of 847 × 1,024 | 206 µs |
| Hybrid search, k 8 (both arms, fusion, hits) | 395 µs |
| Hybrid + Personalized PageRank (20 rounds) | 1,020 µs |

Two facts follow. The question's embedding is more than 99 % of a hybrid search, and it is already cached per
question text (FR-K69) and served with a kept prefix (Phase 25): a faster scan cannot be felt at this size. And the
vector index is an exact scan whose kernel already runs eight FMA chains over 64 floats a step: at a few megabytes it
is bound by the processor, above the cache size by memory bandwidth. Section 3 measures where that changes.

## 2. Vector side: what the literature offers and what it is worth here

| Method | Source | What it gives | Here |
|---|---|---|---|
| HNSW, DiskANN/Vamana graphs | Malkov and Yashunin 2018; Subramanya et al. 2019 (R) | sub-linear search at millions of vectors, 95 to 99 % recall, a build cost and an index that must follow every update | **Rejected again.** An exact scan of 100,000 vectors is tens of milliseconds here (M, §3) against a 146 ms embedding; a graph index would add recall loss and an update path for no felt gain below about a million vectors. SurrealDB's HNSW stays as the path for a base too large for memory. |
| Scalar (one byte) quantisation with exact rescoring | Hugging Face 2024 (V in Phase 25); a 2026 study over 33 models reports −0.09 nDCG@10 points with rescoring (S) | a quarter of the memory traffic | **Built, measured, off by default** (§3): it is the right first pass once vectors no longer fit the cache, and it is not exact. |
| Binary (one bit) quantisation with rescoring | same; −0.93 points with rescoring (S); "about 96 % retained" (V) | a thirty-second of the memory | **Built, measured, off**: recall depends on the model and needs a large candidate list at 1,024 dimensions (§3). |
| Matryoshka truncation, two-stage | Kusupati et al. 2022 (R); Qwen3-Embedding is trained for it (model card, R) | a first pass over the first 256 dimensions | **Not built.** It competes with the byte code for the same job (4× less to read) and the byte code keeps every dimension; one of the two is enough. |
| Product quantisation, IVF | Jégou et al. 2011 (R) | 16 to 64× compression with a trained codebook | **Rejected**: a training step and a recall loss, for a memory saving that is not the constraint at this scale. |
| Late interaction (ColBERT, PLAID) and MUVERA | Khattab and Zaharia 2020 (R); MUVERA: within 0.4 % of PLAID's recall on MS MARCO, about 90 % lower latency (S, authors' figures) | token-level matching; MUVERA turns it into one long vector (10,240 dimensions) | **Rejected**: needs a multi-vector model that is not installed (a download the owner has not approved), and tens of vectors per passage on a machine where one embedding pass per document is already the slow step. The sentence-window vectors (Phase 28) are the cheap relative already in use. |
| Learned sparse (SPLADE) | Formal et al. 2021 (R); SciFact nDCG@10 0.714 against 0.679 for BM25 (V in Phase 25) | lexical matching with learned expansion | **Rejected**: another model per passage and per query; BM25F with stems, identifiers and typo correction is the model-free arm. |
| Contextual retrieval | Anthropic 2024 (V in Phase 25) | a context line per passage in both arms | **In use** since Phase 21 (FR-K51/K53). |
| Late chunking, proposition chunking, RAPTOR | Günther et al. 2024; Chen et al. 2023; Sarthi et al. 2024 (V/R) | context in vectors; atomic facts; summary trees | **Rejected again**: unvalidated for last-token pooling, or a model call per passage or per tree node (Phase 25 note §5). |
| HyDE, query rewriting, multi-query | Gao et al. 2022 (R) | a generated passage or rewrites as the query | **Rejected again**: one generation per query; measured here in Phase 23 with no gain. |
| Fusion: RRF, convex combination, per-question weight | Cormack et al. 2009; Bruch et al. 2022; Hsu and Tzeng 2025 (V) | — | RRF at 0.1 stays. Convex (Phase 25) and adaptive (Phase 44) did not hold on held-out questions. Not re-opened. |
| Cross-encoder reranker | Qwen3-Reranker-0.6B: +4.0 points over its first stage (V) | the largest single gain available | **Still deferred**: seconds for 20 candidates on this CPU and a download. It remains the known answer to the reworded-question gap. |
| **Term proximity (BM25TP)** | Rasolofo and Savoy 2003; Büttcher, Clarke and Lushman 2006: GOV2 P@10 0.529 → 0.600, no gain on TREC45 (S) | words that stand together count for more; no model | **Built and measured here** (§4). Never tried in earlier phases. |
| **Pseudo-relevance feedback seeded by the meaning arm** (bridge terms) | RM3 (Lavrenko and Croft 2001, R); Phase 25 measured RM3 seeded by the words and rejected it | terms of the passages nearest in meaning join the query | **Built and measured here, rejected** (§4). New reason to try: the seed is the other arm. |
| **Vector feedback (Rocchio in embedding space)** | Li et al. 2021 (R) | the query vector moves toward its neighbours | **Built and measured here, rejected** (§4). |
| **Near-duplicate collapse / MMR** | Carbonell and Goldstein 1998 (R) | no two of the first passages say the same thing | **Built and measured here** (§4). New reason: the Phase 44 sentence filter failed because two copies split differently; comparing passage vectors does not depend on the split. |
| Query-embedding cache | — | a repeated question embeds once | **In use** (FR-K69, 256 questions). |

## 3. Scan speed and scaling (measured)

See the specification §5.1 for the tables (`vscan_*.json`). In short: the heap replaces a score array and a
selection and returns the same rows and the same bits; threads and byte codes start to pay when the vectors are
larger than the cache; none of it is felt at the size of today's bases.

## 4. Search steps without a model (measured)

See the specification §5.2. On the base the settings were chosen on, proximity gains a little on every question set
held out in turn (pooled MRR 0.532 → 0.543 over 386 questions, 49 questions better and 37 worse, not significant). On
a second base it was never fitted on, the chosen weight is level (0.540 → 0.538) and loses on one set (0 questions
better, 5 worse). That is not a held-out gain, so proximity ships off. Bridge terms and vector feedback lose on quoted
and reworded questions alike. Collapsing repeats moves almost nothing: the fused first eight hold a repeat for at
most 2 questions in 100 on these bases.

## 5. Graph side

| Method | Source | What it does | Here |
|---|---|---|---|
| Microsoft GraphRAG (local, global, DRIFT) | Edge et al. 2024 (V in Phase 25) | model-extracted entities, Leiden communities, a model-written summary per community; global search map-reduces over the summaries | **Rejected again**: 39,000 to 331,000 prompt tokens per query (V); an index-time call per passage and per community. |
| LazyGraphRAG | Microsoft Research 2024: noun-phrase co-occurrence graph and communities with no model at index time, cost moved to a budget of relevance tests at query time; indexing cost equal to vector RAG and 0.1 % of GraphRAG's (S) | the same idea as this project's text-built graph | **Partly taken**: the index side is what `FastGraph` already is (Phase 25); this phase adds the communities (`themes`). The query side (100 to 1,500 model relevance tests per question) is rejected: hours on four cores. |
| LightRAG | Guo et al. 2024 (R); 100,832 prompt tokens per query in GraphRAG-Bench (V) | dual-level keyword and graph retrieval with model-written keys | **Rejected**: model calls at index and query time. |
| HippoRAG 2 | Gutiérrez et al. 2025: recall@5 74.7 / 90.4 / 96.3 on MuSiQue, 2Wiki, HotpotQA with a 7B embedder; removing passage nodes costs 6.1 points, the query-time model filter 0.7 (V) | Personalized PageRank over passages and entities | **In use, model-free** (FR-K72): passage-and-term graph, seeds from the fused search and the terms the question names. Off in the default order: it changes nothing in the first 8 here (Mp, and again M this phase). |
| LinearRAG, KET-RAG | Zhuang et al. 2025; Huang et al. 2025 (V) | graphs with no model tokens | The design this project follows. |
| Entity resolution | — | one node per thing | **In use**: folded keys, short forms and honorifics within a document (Phase 41). Acronym-to-expansion merging (Schwartz and Hearst 2003, R) was considered and not built: the reworded questions here do not differ from the text by acronyms. |
| Ontology-guided extraction, domain and range | Ontology Anything (Phase 41) | types, relation types, direction and type checks, held-back facts | **In use**: entity F1 0.18 → 0.68, unsupported facts 7.6 → 1.5 % (Mp). |
| SHACL-style validation | W3C SHACL (R) | a report of which nodes break which constraint | **Added** (`GraphDump::validate`): the checks ran only at extraction time, so an ontology edited later left old facts unchecked. |
| schema.org, SKOS, PROV-O alignment | W3C (R) | a graph other tools can read | **Added** to the Turtle and JSON-LD exports: aliases as `skos:altLabel`, evidence as `prov:wasDerivedFrom`, well-known type names as subclasses of schema.org classes. |
| Leiden communities | Traag et al. 2019 (R) | Louvain with a refinement that guarantees connected communities | **Not taken**: Louvain is in use; the refinement matters for very large graphs with badly connected communities and nothing here measures the difference. |
| Temporal edges | Graphiti/Zep (R) | validity intervals on facts | **Not taken**: no document set here carries changing facts to measure it on. Provenance (document, passage, quote span, the step that accepted it, the ontology hash) is already stored per relation. |

## 6. Comparison

No public retrieval benchmark was run in this phase either (downloads need the owner's approval), so no row below
compares systems on the same data. The table says what each system *does* and what it *costs*; the only numbers
measured here are in the Nafs-Aql column.

| | Nafs-Aql (this phase) | Microsoft GraphRAG | LightRAG | HippoRAG 2 | A plain vector store (LanceDB, Qdrant) |
|---|---|---|---|---|---|
| Index-time model calls | 1 embedding pass (plus 1 for sentence windows); the typed graph is optional | per passage and per community (V) | per passage (R) | per passage (triples) (V) | 1 embedding pass |
| Query-time model calls | 1 embedding | many: 38,707 prompt tokens local, 331,375 global (V) | 100,832 prompt tokens (V) | 1 embedding + 1 filter call; 1,008 prompt tokens (V) | 1 embedding |
| Vector index | exact scan, AVX2/FMA; optional byte-code first pass | external store | external store | external store | IVF-PQ / HNSW with scalar, product or binary quantisation |
| Vector search time | see spec §5.1 (M, shared machine) | — | — | — | not measured here; their own benchmarks are on other hardware |
| Lexical arm | BM25F, stems, identifiers, typo correction, proximity (M) | none | keywords by model | none | optional BM25 / sparse vectors |
| Graph | passage-and-term graph from text, PageRank arm, communities as themes; typed, quoted graph under an ontology with validation | model-built, Leiden, summaries | model-built, dual level | model-built triples, PageRank | none |
| Multi-hop recall@5 on public sets | **not measured** | 42.93 answer score on GraphRAG-Bench multi-hop (V) | — | 74.7 / 90.4 / 96.3 (V) | 69.7 / 76.5 / 94.5 with a 7B embedder (V) |
| Own question sets, answering passage within 8 (M) | quoted 1.00, typed-with-slips 1.00, two-passage 0.83, reworded 0.24 | not run | not run | not run | vector arm alone here: 0.57, 0.50, 0.29, 0.14 |

**What may be claimed.** A hybrid search that costs one embedding and under a millisecond of search, with a graph
built at no model cost; each change of this phase against the setting it replaced. **What may not:** "state of the
art" in vector or graph retrieval. The reworded-question gap is open: on 146 reworded questions the answering passage
is first for 12 % and within 20 for a third, and nothing model-free tried in four phases (fusion weights, feedback by
words, by meaning and in vector space, PageRank, proximity) closes it. The measured facts point at the embedder
(alone it finds 14 % within 8) and so at a reranker or a stronger embedder, which is a download and a latency
decision for the owner.

## Sources

Büttcher, Clarke, Lushman, "Term proximity scoring for ad-hoc retrieval on very large text collections", SIGIR 2006 ·
Rasolofo and Savoy, "Term proximity scoring for keyword-based retrieval systems", ECIR 2003 · Carbonell and Goldstein,
"The use of MMR", SIGIR 1998 · Li et al., "Pseudo relevance feedback with deep language models and dense retrievers",
2021 · Kusupati et al., "Matryoshka representation learning", 2022 · Dhulipala et al., "MUVERA", NeurIPS 2024,
arXiv:2405.19504 · Microsoft Research, "LazyGraphRAG: setting a new standard for quality and cost", 2024,
<https://www.microsoft.com/en-us/research/blog/lazygraphrag-setting-a-new-standard-for-quality-and-cost/> · Hugging
Face, "Binary and scalar embedding quantization", 2024, <https://huggingface.co/blog/embedding-quantization> · Edge et
al., GraphRAG, arXiv:2404.16130 · Guo et al., LightRAG, arXiv:2410.05779 · Gutiérrez et al., HippoRAG 2,
arXiv:2502.14802 · Zhuang et al., LinearRAG, arXiv:2510.10114 · Traag et al., Leiden, 2019 · W3C SHACL, SKOS, PROV-O ·
and the sources of the Phase 25 note.
