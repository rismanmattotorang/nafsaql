# Vector and graph retrieval upgrade (Phase 47)

2026-12-25. Research and the pipeline profile: [`rag_sota_assessment.md`](../research/rag_sota_assessment.md).
Results: `benchmarks/phase47_rag/`. Every timing was taken on a shared 4-core i3-8100 under heavy load from other
jobs (load average 26 to 515), so read the proportions, not the absolute values.

## 1. Requirements

| ID | Requirement | Default |
|---|---|---|
| FR-481 | The best `k` of a vector scan are kept in a bounded heap; rows and scores equal a full sort, lower row first on a tie | on |
| FR-482 | A scan of 64 MB or more is split over at most 4 threads; the answer is the same on any number | on |
| FR-483 | A base can keep one signed byte per dimension and search in two passes, exact rescoring second | off (`bytes_from = 0`) |
| FR-484 | Every fast kernel is chosen at run time and tested against the scalar path on random and edge inputs | on |
| FR-485 | Near-duplicate passages can be collapsed by vector cosine | off |
| FR-486 | Question words that stand close together can add to a passage's score | off |
| FR-487 | Terms of the passages nearest in meaning can join the question's words | off |
| FR-488 | The question's vector can move toward its nearest passages | off |
| FR-489 | Turtle and JSON-LD exports also use SKOS labels, PROV-O sources and schema.org classes for well-known type names | on |
| FR-490 | The stored graph can be checked against its ontology (export format `validation`) | on demand |
| FR-491 | Themes of a base, found without a model (`GET /v1/kb/{kb}/graph/themes`) | on demand |

## 2. Rule for adoption

A speed change is on by default only if the results are identical to the exact search and it won in every round.
A quality change is on by default only if it holds on question sets it was not chosen on, including a base it was
never fitted on.

## 3. Test criteria

- `cargo test -p nafs-kb`: fast kernels against the scalar path (empty rows, lengths not divisible by 8, zero and
  NaN values), thread count does not change the answer, each search step alone, each validation constraint.
- `cargo run --release -p nafs-kb --example vscan_bench`: speed and recall against the exact scan.
- `scripts/kb_p47_fit.py`: leave-one-set-out and transfer for the search steps.

## 4. Not built

HNSW or DiskANN, product quantisation, late interaction, learned sparse, model-written graph summaries, LightRAG,
HyDE and query rewriting, a cross-encoder reranker (needs a download the owner has not approved), Matryoshka
truncation, Leiden refinement, temporal edges. Reasons: assessment §2 and §5.

## 5. Results

### 5.1 Scan speed (`vscan_synthetic.json`, 1,024 dimensions, k = 10, synthetic clustered vectors, 7 rounds)

Median milliseconds per query. "Times" is the speed-up over the previous scan (score array and selection).

| Vectors | Method | ms | Times | Recall@10 |
|---|---|---|---|---|
| 2,250 (8 MB) | previous | 0.633 | 1.0 | 1.00 |
| | heap, 1 thread (what runs by default) | 0.658 | 0.96 | 1.00 |
| 10,000 (39 MB) | previous | 2.98 | 1.0 | 1.00 |
| | heap, 1 thread (default) | 3.05 | 1.02 | 1.00 |
| | byte codes, 10x (off) | 0.86 | 3.4 | 1.00 |
| 100,000 (390 MB) | previous | 105.7 | 1.0 | 1.00 |
| | exact, 4 threads (default) | 13.5 | 7.6 | 1.00 |
| | byte codes, 10x, 4 threads (off) | 3.95 | 25 | 1.00 |
| | one bit per dimension, 40x, 4 threads (off) | 1.24 | 74 | 1.00 |

- Below 64 MB nothing changes in practice: the default path is one thread and the heap is level with what it
  replaced. No speed-up is claimed for bases of today's size.
- At 100,000 vectors the threaded exact scan won in every round (worst 5.7 times). A gain above the core count comes
  from the load on the machine while measuring, so do not expect 7.6 times on an idle one.
- One bit with only 10 times oversampling lost answers (recall 0.80). The byte and bit codes are exact here on
  synthetic vectors only, so both stay off until they are measured on real embeddings of that size.

### 5.2 Search steps (386 questions in 6 sets; base A chose the settings, base B took no part)

| Step | Base A, leave one set out (pooled MRR) | Base B | Verdict |
|---|---|---|---|
| Term proximity | 0.532 to 0.543 (49 better, 37 worse; not significant) | level; one set worse (0 better, 5 worse) | off: no held-out gain |
| Repeats collapsed, with proximity | 0.532 to 0.535 | mixed | off |
| Bridge terms | 0.532 to 0.538 | level | off |
| Vector feedback | 0.532 to 0.519 | unchanged (baseline chosen) | rejected |

The reworded-question gap stays open: on 146 reworded questions the answering passage is first for about 12 % and
within 8 for about a quarter.
