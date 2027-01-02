# Phase 49: graph extraction with the reply held to its schema (FR-E60)

The quick model (Qwen3-1.7B Q4_K_M) read the 59 passages of 24 documents twice on the same engine: free, and held to the
extraction's JSON Schema. Documents, gold and scoring are those of `../ontology_phase41`; its fifth domain, papers, is not in
the repository and was left out, so these totals cannot be compared with the scores there. Measured on a cloud machine.

| | free | held |
|---|---|---|
| Entities: precision, recall, F1 | 0.783, 0.654, 0.713 | 0.704, 0.671, 0.687 |
| Relations: precision, recall, F1 | 0.829, 0.251, 0.386 | 0.833, 0.275, 0.413 |
| Mean F1 | 0.550 | 0.550 |
| Replies that do not parse | 3 (1 cut at the limit) | 4 (all cut at the limit) |
| Tokens written | 17,424 | 22,748 |

Holding the reply removes malformed JSON and finds a few more relations, at the price of less exact entities and 31 % more
tokens, which is also why more replies meet the limit of 700. Mean F1 is the same. The setting (`graph_constrain`) stays on,
as decided in Phase 39; on this evidence turning it off is as good and faster.

    ontology_eval record --domains benchmarks/ontology_phase41/domains --onto v2 --url http://127.0.0.1:8201/v1 --max-tokens 700 [--constrain] --out FILE
