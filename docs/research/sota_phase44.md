# Phase 44: engine, Graph+Vector RAG and harness, what the 2024-2026 literature still offers

2026-12-20. Research for Phase 44 of [`DESKTOP_LEARN_ENGINE_RELEASE_PROMPT.md`](../prompts/DESKTOP_LEARN_ENGINE_RELEASE_PROMPT.md).
Nothing was built, benchmarked or served for this note (the machine is shared and loaded). It reads decisions 001-031,
`docs/roadmap/STATUS.md`, the earlier surveys ([`speed_sota_2026.md`](speed_sota_2026.md),
[`knowledge_sota_2026.md`](knowledge_sota_2026.md), [`smiley_engine_perf.md`](smiley_engine_perf.md),
[`parallel_inference.md`](parallel_inference.md), [`peregrine_assessment.md`](peregrine_assessment.md)) and the code.
Marking as in the earlier notes: **S** = search snippet checked for this note, **R** = recalled, not re-checked;
**M** = a number measured on this machine in an earlier phase (file given). All paths are under `rust/crates/` unless
stated.

## 0. Where the time and the errors are (from earlier measurements)

- A knowledge answer on System 1: search 0.2 ms, question embedding ~150 ms, **prompt reading ~14-22 s**, writing
  ~4 s (M, `speed_sota_2026.md` §1, decision 020). Prefill is 75-85 % of the request; decode is bandwidth-bound and
  already at 60-95 % of DDR4 bandwidth (`smiley_engine_perf.md` §1).
- Retrieval: quoted questions find their passage first ~88-92 %, reworded ones ~12-20 % (M, decisions 018, 019, 021).
  The reworded gap is the open problem; the remedies that need a model download (reranker, stronger embedder) wait
  for the owner (decision 019, "What stays open").
- Every vector-arm weight trades one question kind for another (M, `benchmarks/kb_phase25/eval_sweep.json`,
  MRR, quoted / reworded / two-passage): words only 0.926 / 0.112 / 0.497; RRF w=0.1 (default) 0.882 / 0.160 / 0.460;
  w=0.3 0.806 / 0.173 / 0.440. No single weight is best for all three sets.

## 1. Techniques, sources, expected gain, cost here, and whether Nafs-Aql has them

### 1a. CPU decode and prefill speed

| Technique | Source | Expected gain (source's claim) | Cost on 4 AVX2 cores | In Nafs-Aql? |
|---|---|---|---|---|
| Prompt-lookup (n-gram) speculative decoding | Saxena 2023, `prompt-lookup-decoding` (R); llama.cpp `--spec-type ngram-*` | 2-4x on input-grounded output (R); ceiling here ~2.4x because a verify row costs 0.42 of a step (`smiley-core/src/session.rs:171-178`) | microseconds per draft; one wider pass per verify (compute-bound) | **Library only.** `smiley-core/src/suffix.rs:1`, `Session::suffix_draft` `session.rs:665`, `choose_k` `session.rs:241`. The serving engine has **no speculation** (`smiley-core/src/serve.rs:27`), and the server's `--speculate` flag is parsed but never read (`nafs-smiley-server/src/main.rs:74-76`). llama.cpp n-gram measured 0.84-1.12x (M, `parallel_inference.md:55-64`) |
| SuffixDecoding (longest suffix, multiple occurrences, adaptive length, **cross-request corpus**) | Oliaro et al., NeurIPS 2025, arXiv 2411.04975 (R) | up to 3.9x on SWE-bench agent traces (authors', as recorded in `smiley_engine_perf.md:50`) | as above; a global index costs a few bytes per stored token | Per-conversation part built (`suffix.rs`: hashed orders 2-12, 4-way vote, learned confidence). **Cross-request corpus not built.** Not wired into `serve::Engine` |
| Position-keyed sampling (lossless speculation at T>0) | uzu (R) | turns any exact-match draft into lossless speculative sampling | none | **Have**: `smiley-core/src/sample.rs:38`, used by the engine at `serve.rs:715` |
| Lookahead (Jacobi) decoding | Fu et al. 2024, arXiv 2402.02057 (R) | 1.5-2.3x on GPU (R) | needs spare FLOPs per step; here verification is compute-bound (ROW_COST 0.42) | Not built; poor fit |
| Self-speculative / layer skip | LayerSkip, arXiv 2404.16710 (needs early-exit training); SWIFT, arXiv 2410.06916 (training-free) (R) | 1.3-1.8x on GPU (R) | draft still reads a fraction of the same weights over the same bus | Not built. Related draft-head methods measured no gain: EAGLE-3 0.86-1.04x (M, STATUS.md:221), DSpark skipped (decision 004) |
| KV-cache quantisation | KIVI, arXiv 2402.02750 (R) | memory 2-3x less; speed only at long context | quantise per write | **Have, off**: `KvPrec::I8` `smiley-core/src/kv.rs:39`, `--kv` `main.rs:68`. No gain measured: KV is <12 % of bytes at 2k tokens (M, `smiley_engine_perf.md` §4; decision 007) |
| Attention sinks / sparse attention | StreamingLLM, arXiv 2309.17453 (R) | constant memory past the window | - | Not built; prompts here are 0.5-2k tokens and attention is 1-3 % of decode (M). Not useful |
| Repacked interleaved weights (8 rows per tile) for prompt GEMM | llama.cpp PR #8713 (Q4_0 8x8 AVX2), PR #12332 (Q4_K block interleaving, AVX2) (S); llamafile PR #394 (S) | ARM Q4_K repack 1.79x pp256 (S, PR #17494); **1.3x prompt reading measured here** for Peregrine's repack vs Smiley Core on System 1 (M, `peregrine_assessment.md` §3: 88 vs 67 tok/s) but not on System 2 (21 vs 23) | load-time repack; +1 resident copy of the weights if decode keeps the file bytes | **Not in Smiley Core** (row-at-a-time `wide_q4_k` `smiley-core/src/simd.rs:645`, `dot_batch` `simd.rs:790`, called from `Model::matmul_group` `model.rs:980`). Peregrine has it: `third_party/peregrine/crates/peregrine-kernels/src/kq.rs:442` (`repack_q4k8`), `kqsimd.rs:764` (`q4k8_group`), Apache-2.0 |
| Row-split tensor parallelism over threads | ggml / every CPU engine | scales prefill with cores | - | **Have**: `pool::Claims` `smiley-core/src/pool.rs:411`; 4 prefill threads, 3 decode (decision 020, +23 % prefill) |
| Chunked prefill | Sarathi-Serve, arXiv 2403.02310 (R) | bounded stalls for other users | - | **Have**: `PREFILL_CHUNK = 64` `serve.rs:39`; smaller chunk and cache blocking measured ±3 % (decision 020) |
| Prefix (radix) cache, cross-model shadow | SGLang RadixAttention (R); ShadowPrefill arXiv 2611.13176 | switch 36.6 s -> 2.0 s (M, decision 023) | host memory | **Have**: `prefix::CacheStore` `smiley-core/src/prefix.rs:163`; shadows `nafs-core/src/backend.rs:887` |
| Precomputed per-passage KV (TurboRAG, CacheBlend) | arXiv 2410.07590 (R) | 2-8x TTFT | inexact | **Rejected** (`speed_sota_2026.md:47-48`) |
| Speculative prefill (small model picks the tokens the big one reads) | Liu, Chen, Zhang, ICML 2025, arXiv 2502.02789 (S); cross-family follow-up arXiv 2603.02631 (S) | up to 7x QPS at <5 % accuracy loss on 70B/405B (S) | System 1 already reads the prompt; System 2 would read a subset | Not built. Inexact and engine work; gains are reported for 70B+ targets. Not shortlisted |
| Fused first token, read-ahead, block claims | FreeToken (decision 026) | - | - | **Have** (decision 026) |

### 1b. Graph+Vector RAG accuracy

| Technique | Source | Expected gain (source's claim) | Cost on 4 cores | In Nafs-Aql? |
|---|---|---|---|---|
| Reciprocal-rank fusion | Cormack, Clarke, Büttcher, SIGIR 2009 (R) | robust default fusion | 0 | **Have**: `nafs-kb/src/index.rs:1288` (`fuse`), vector weight 0.1 (`index.rs:111`) |
| BM25(F) + dense hybrid, in process | BM25S, arXiv 2407.03618 (V in `knowledge_sota_2026.md`) | ms searches | 0.1 ms here | **Have**: `Bm25` `index.rs:35`, `lexical_scores` `index.rs:895` (decision 018) |
| Convex (min-max) fusion | Bruch et al., arXiv 2210.11934 | +1-2 nDCG over RRF on BEIR | 0 | **Built, not adopted**: `Fusion::Convex` `index.rs:56` (pooled MRR 0.387 vs 0.388, decision 018) |
| **Per-query fusion weight** | DAT, Hsu and Tzeng 2025, arXiv 2503.23013 (S): an LLM scores each arm's top-1 and sets alpha per query | +2-3 P@1 over the best fixed hybrid on SQuAD (S) | the paper's judge is an LLM call (seconds here); a **model-free** signal costs microseconds | **Not built**. The sweep above shows the ceiling: quoted 0.882 -> 0.926, two-passage 0.460 -> 0.497 if each question got its best weight |
| Cross-encoder rerank | Qwen3-Reranker-0.6B, bge-reranker-v2-m3 (V in earlier notes) | +4.0 MTEB-R over first stage | one forward per candidate: seconds for 20 | Not built: needs a download the owner has not approved (decisions 018, 019); Peregrine has `/v1/rerank` ready (`peregrine_assessment.md` §6) |
| LLM listwise rerank | RankGPT, arXiv 2304.09542 (R) | strong on BEIR (R) | 20 passages x 300 tokens = 6k prompt tokens, ~100 s on System 1 | Not built; too slow |
| HyDE / query rewriting | Gao et al., arXiv 2212.10496 (R) | recall on zero-shot sets | one generation per query | **Measured, no gain** (`benchmarks/kb_expansion_hyde_*.json`, `knowledge_sota_2026.md` §3) |
| Multi-query / RAG-Fusion | Rackauckas, arXiv 2402.03367 (R) | recall | one generation + N searches | Not built; same cost class as HyDE |
| Model-free PRF (RM3) | Li et al., arXiv 2108.11044 | recall@1000 +5 | 0 | **Measured, rejected**: quoted R@1 0.883 -> 0.750 (decision 018); `Prf` `index.rs:66` |
| Personalized PageRank over passage+term graph | HippoRAG arXiv 2405.14831, HippoRAG 2 arXiv 2502.14802, LinearRAG arXiv 2510.10114 | multi-hop recall@5 +5-15 | <1 ms | **Built, off by default**: `FastGraph::ppr` `index.rs:702`, `with_graph` `index.rs:1167`; changes nothing in the first 8 passages (decision 018:18). Used by `graph` mode (`nafs-kb/src/lib.rs:1111`) |
| LightRAG / GraphRAG global | arXiv 2410.05779 (R) | holistic questions | 40k-330k prompt tokens a query | **Rejected** (`knowledge_sota_2026.md` §4-5) |
| Late chunking | Günther et al., arXiv 2409.04701 | +1.8 nDCG on mean-pooled models, collapses on others | re-embed per document | **Not adopted** (untested for last-token pooling) |
| Contextual retrieval (context prefix per chunk) | Anthropic 2024 | top-20 failures 5.7 % -> 2.9 % | free with the graph call | **Have**: `passage_text` `nafs-kb/src/embed.rs:146` (title, heading path, context line); the context line exists only after the graph pass |
| Small-to-big / sentence windows | semtools (decision 021) | quoted MRR 0.870 -> 0.922 (M) | one more embedding pass | **Have**: `similarities_mixed` `index.rs:955` |
| Query instruction for the embedder | Qwen3-Embedding card | +1-5 % retrieval (R) | 0 | **Have**: `QUERY_INSTRUCTION` `nafs-kb/src/embed.rs:12` |
| MMR / redundancy-aware selection | Carbonell and Goldstein, SIGIR 1998 (R) | fewer duplicate facts in the context | O(units²) word sets, sub-ms | **Not built**: the packer `pack_units_sized` (`nafs-core/src/knowledge.rs:248`) scores relevance and rank only; chunks overlap by 150 characters (`nafs-kb/src/chunk.rs:30`), so the overlap sentence can be packed twice |
| Evidence order (best first and last) | Liu et al., arXiv 2307.03172 | U-shaped use of context | 0 | Not built; 4 passages ~1k tokens, small expected effect |
| Follow-up and typo handling without a model | Semantic Router (decision 019) | follow-ups first 0.025 -> 0.250 (M) | 0 | **Have**: `continuity::search_text` `nafs-core/src/continuity.rs:82`; fuzzy terms `index.rs:1029` |

### 1c. Harness

| Technique | Source | Expected gain | Cost here | In Nafs-Aql? |
|---|---|---|---|---|
| Self-consistency (sample n, vote) | Wang et al., arXiv 2203.11171 (R) | +5-18 pts on reasoning sets (R) | n x decode; shared prefill | **Have**: n-choice rescue `rescue_samples` `nafs-core/src/config.rs:965`, cascade `config.rs:325`, shared prefill (decision 007) |
| Adaptive-Consistency (stop sampling when the vote is settled) | Aggarwal et al., arXiv 2305.11860 (R) | same accuracy, 2-7x fewer samples (R) | 0 | **Have**: `nafs-core/src/sequential.rs:10`, `majority_probability` `sequential.rs:122`, `adaptive_exit` `config.rs:1070` |
| Verifier-guided retry / reflection | Reflexion arXiv 2303.11366; CodeT (R) | pass@1 up | sandbox run per try | **Have**: verifier exit and fitted retry guard (decision 003), cascade judged by the verifier |
| Plan-then-act | Plan-and-Solve arXiv 2305.04091; ReAct arXiv 2210.03629 (R) | multi-step tasks | an extra planning turn = tens of seconds | **Have in reasoning**: the agent grammar is `think action` (`nafs-harness/src/agent.rs:2172-2175`); a ReAct search loop was rejected for knowledge (decision 021, item 5) |

**Reading.** The harness column is done. The RAG column has one cheap, untested idea that targets the measured
trade-off directly (a per-query fusion weight) and one cheap untested hygiene fix (redundancy in the packer). The
engine column has one built-but-unwired feature (suffix speculation in the serving engine) and one ported-elsewhere
kernel (repacked prompt GEMM). Prefill dominates, and only the repack and an idle-time prefill attack it.

## 2. Ranked shortlist (not done, not rejected)

Ranked by expected value per hour of this machine. Every A/B is interleaved and records the host load (rule A-027).

### #1 Per-query fusion weight, model-free (DAT without the judge)

**Why.** The sweep shows the default weight 0.1 loses 0.044 MRR on quoted and 0.037 on two-passage questions against
words alone, and wins 0.048 on reworded ones. A question whose words the best lexical passage already holds is a
quoted question; one whose words it misses is reworded. Deciding the weight per question keeps both.

**Where.** `nafs-kb/src/index.rs`: a variant in `enum Fusion` (line 56), the call `fuse(&lex_top, &vec_top, p.fusion)`
in `Base::search_in` (line 1094, the `match (mode, sim.is_some())` block), and the parser for `fusion = "adaptive"` in
`nafs-core/src/config.rs:152`.

```rust
// index.rs
pub enum Fusion { Rrf { vector_weight: f64 }, Convex { alpha: f64 },
                  Adaptive { low: f64, high: f64, cover: f32 } }   // e.g. 0.0, 0.3, 0.8

// in search_in, before fusing
let terms = self.weighted_terms(an, query, p);                    // already computed for `lex`
let fusion = match p.fusion {
    Fusion::Adaptive { low, high, cover } => {
        // share of the question's term weight that the best lexical passage contains
        let c = lex_top.first().map_or(0.0, |&(g, _)| self.term_cover(g, &terms));
        Fusion::Rrf { vector_weight: if c >= cover { low } else { high } }
    }
    f => f,
};
let fused = fuse(&lex_top, &vec_top, fusion);

// new: reads the same postings lexical_scores (line 895) reads
fn term_cover(&self, g: u32, terms: &[(String, f32)]) -> f32 {
    let total: f32 = terms.iter().map(|t| t.1).sum();
    let hit: f32 = terms.iter().filter(|(t, _)| self.passage_has(g, t)).map(|t| t.1).sum();
    if total > 0.0 { hit / total } else { 0.0 }
}
```

Alternative signals to sweep in the same run: lex/vector top-5 overlap (agreement means either arm is fine), and the
ratio of the first to the second lexical score.

**A/B.** `nafs-kb/examples/kb_eval.rs` (add variants next to the RRF ones at line 243-260) with
`--set quoted=scripts/kb_p25_quoted.json --set para=scripts/kb_p25_para.json --set multihop=scripts/kb_p25_multihop.json`
plus `scripts/kb_paper_questions_para.json` and `scripts/kb_p26_followup.json`. Vectors are cached, so a grid of
`cover` in {0.6, 0.7, 0.8, 0.9, 1.0} x `high` in {0.2, 0.3, 0.5} x `low` in {0, 0.05, 0.1} costs minutes. Fit on two
sets and report the third (leave-one-set-out), as the 256-question rule of decision 018 requires.

**Success.** Pooled MRR above the current 0.388 with no set worse by more than one question; the ceiling from the
sweep is quoted 0.926 / reworded 0.173 / two-passage 0.497. Then `scripts/rag_budget_ab.py` (answers through System 1)
must show no loss in right answers (exact McNemar).

### #2 Suffix speculation in the serving engine, when one user is served

**Why.** The drafting, the verify-cost model and lossless position-keyed sampling are already written for `Session`;
the server runs `serve::Engine`, which never speculates, and its `--speculate` flag is dead. Knowledge answers quote
their passages, code edits copy the file, JSON extraction copies names and quotes: all are in the prompt the suffix
index reads. Peregrine's engine already does exactly this single-slot step (`third_party/peregrine/crates/peregrine-core/src/serve.rs:1638-1660`
admission rule, `verify_step` at `:3188`), a reference to follow. Extension (SuffixDecoding's main idea): an
engine-wide index over the last N finished answers, so a regenerated or repeated answer drafts from history.

**Where.** `smiley-core/src/serve.rs`: `Engine::decode` (line 766) gains a branch; `Slot` gains a `SuffixIndex`;
`VerifyCost` and `choose_k` move from `session.rs` (lines 180-260) to `pub(crate)`; `SlotCfg` gets `speculate`;
`nafs-smiley-server/src/main.rs:76` passes `args.speculate` into every `SlotCfg`.

```rust
// serve.rs, Engine::decode
let alone = self.slots.len() == 1 && self.slots[0].cfg.speculate && !self.slots[0].cfg.shadow;
if alone { return self.verify_step(0); }

fn verify_step(&mut self, i: usize) -> Vec<Emission> {
    let s = &mut self.slots[i];
    let ctx: Vec<u32> = s.prompt.iter().chain(&s.fed_back).copied().collect(); // prompt + answer so far
    s.suffix.sync(&ctx, MIN_ORDER);
    let d = s.suffix.propose(&ctx, s.next, DRAFT_LEN, MIN_ORDER);
    let conf: Vec<f32> = d.cells.iter().map(|&c| s.suffix.conf(c)).collect();
    let k = choose_k(&conf, |w| self.vcost.cost(w)).min(MAX_BATCH - 1);
    if k == 0 { return self.decode_plain(); }                       // today's path
    let toks: Vec<u32> = std::iter::once(s.next).chain(d.toks[..k].iter().copied()).collect();
    let want: Vec<usize> = (0..=k).collect();
    let (pos, t0) = (s.pos, Instant::now());
    self.model.forward(&mut self.state, &mut self.slots[i].kv, &self.pool, &toks, pos, &want, &mut self.stats)?;
    self.vcost.observe(k + 1, t0.elapsed().as_secs_f64());
    let mut out = Vec::new();
    for j in 0..=k {                                                // emit() samples with position_key(seed, 0, pos+1)
        let em = self.emit(i, j, toks[j], share);
        let stop = em.finish.is_some() || (j < k && self.slots[i].next != toks[j + 1]);
        out.push(em);
        if stop { break; }
    }
    let accepted = out.len() - 1;
    self.slots[i].suffix.observe(&d.cells[..k], accepted);
    self.slots[i].kv.truncate(pos + 1 + accepted);                  // kv.rs:286
    out                                                              // + finish/keep_prefix handling as in decode()
}
```

The check of a cut run against `fed_back`/`pos` bookkeeping in `emit` (line 705) is the part to test: the stop token
must not enter the cache (Peregrine's `commit_cut`).

**A/B.** Copy `scripts/prefill_threads_ab.py` (it starts two engine servers that differ by flags) to a speculation
A/B whose arm B adds `--speculate`; prompts: passages + question from `scripts/kb_paper_questions_50.json`, the
code-repair and JSON kinds of `scripts/ngram_ab.py`, and open questions; production temperature with a fixed seed.
Report decode tok/s, drafted and accepted tokens, and the SHA-256 of every answer (must be equal across arms, as
`switch_cost.py --verify` did for the prefix store).

**Success.** Identical outputs in every pair; decode >= 1.15x on knowledge and code prompts; >= 0.98x on open prompts
(the price model should refuse doubtful drafts). Expected end-to-end effect on a knowledge answer is small (decode is
~20 % of it); on code-agent edits and graph extraction run one at a time it is larger.

### #3 Redundancy-aware packing (MMR-lite) in the sentence packer

**Why.** Adjacent chunks share 150 characters, so the overlap sentence is a separate unit in each passage and can be
packed twice; a passage unit also charges for sentences another passage already supplied. Every duplicate sentence is
~25 prompt tokens, about 0.4 s of prefill, and budget that a different fact could use.

**Where.** `nafs-core/src/knowledge.rs`, `pack_units_sized` (line 248), inside the fill loop.

```rust
let mut kept_words: Vec<&Vec<String>> = Vec::new();                 // content words of taken sentences
let dup = |w: &Vec<String>, kept: &[&Vec<String>]| kept.iter().any(|k| jaccard(w, k) >= DUP_JACCARD); // 0.8
for (score, pi, si, chars) in units {
    match si {
        Some(si) => {
            let w = &sent_words[flat_index(pi, si)];
            if taken[pi][si] || dup(w, &kept_words) { continue; }  // MMR with lambda -> 1 for near-duplicates
            /* existing budget check */ kept_words.push(w);
        }
        None => {
            // count only the sentences that are neither taken nor duplicates; mark the duplicates taken
            let left: usize = sents[pi].iter().enumerate()
                .filter(|(j, _)| !taken[pi][*j] && !dup(&sent_words[flat_index(pi, *j)], &kept_words))
                .map(|(_, s)| s.chars().count()).sum();
            /* existing budget check, then push each new sentence's words */
        }
    }
}
```

A soft variant to sweep: `score - lambda * max_jaccard` with lambda in {0.5, 1, 2}.

**A/B.** `nafs-kb/examples/rag_budget.rs` (answer phrase in the packed prompt and characters read, sets quoted, para,
paper50), first counting how many packed blocks hold a duplicate sentence today (if almost none, stop here). Then
`scripts/rag_budget_ab.py --a 4,4800,0 --b <same with dedup>` for right answers and time to first token.

**Success.** "Answer in the prompt" >= today's count (177 of 306 in Phase 27) at the same budget, or the same count
with fewer characters; no loss of right answers through System 1.

### #4 Prefill while the person types (idle-time ShadowPrefill of the passages)

**Why.** A person types a question for several seconds; the machine is idle and the 14-22 s of prompt reading starts
only after Send. With the stable layout the user turn is `{passages}\n\nQuestion: {text}` (`nafs-core/src/orchestrator.rs:1373-1385`),
so if retrieval on the partly typed text returns the same passages, the system prompt, history and passage block can
be in the cache before Send and only the question is read afterwards. This is ShadowPrefill's idle harvest
(arXiv 2611.13176 §3.2) applied to time the paper does not see; no published source for typing-time prefill was found,
so the claim rests on measurement only.

**Where.** New `Orchestrator::prefetch` in `nafs-core/src/orchestrator.rs`, sharing the prompt assembly of
`handle_with_cancel` (line 891) up to the stable layout and calling `BackendClient::shadow` (`nafs-core/src/backend.rs:887`)
on System 1; a route `POST /v1/chat/prefetch` in `nafs-gateway/src/api.rs`; a debounced call from the web page (and
the desktop client of Phase 42) after 600 ms of no typing and at least four words.

```rust
pub async fn prefetch(&self, req: ChatRequest) -> Result<()> {
    if !cfg.shadow.typing || self.busy() { return Ok(()); }         // never competes with a real request
    let found = retriever.retrieve(&kb, &req.draft_text, k, "rag").await?;
    let block = knowledge::prompt_block_for(&found, &req.draft_text, cfg.knowledge.rag_max_chars);
    self.typed.insert(req.conversation, Typed { ids: found.ids(), block: block.clone(), at: now() });
    let user = format!("{block}\n\nQuestion: ");                    // the final prompt continues this text
    self.active().s1.shadow(&messages_with(history, user), false, cfg.shadow.duty).await.map(|_| ())
}
// in handle_with_cancel, after retrieve(): freeze the block when the passages did not change
if let Some(t) = self.typed.take(conv).filter(|t| t.fresh() && t.ids == found.ids() && cfg.shadow.typing_freeze) {
    block = t.block;                                                // same bytes -> prefix-store hit
}
```

`typing_freeze` is the accuracy question: the frozen block was packed for the partial question. The exact arm (no
freeze) reuses only the prefix up to the first differing sentence.

**A/B.** Adapt `scripts/stable_prefix_ab.py` (same gateway, `scripts/kb_paper_questions_50.json`): arm A sends the
question; arms B (exact) and C (freeze) first send the prefetch with the first 60 % and 80 % of the words, wait 8 s
(typing), then send the question. Record time to first token, positions read after Send, how often the passages
matched, and right answers.

**Success.** Median time to first token at least halved on the questions whose passages matched, matched in at least
half of the questions; right answers not worse (exact McNemar); no change for requests without a prefetch.

### #5 Repacked 8-row k-quant tiles for prompt reading (port from Peregrine)

**Why.** Prompt reading is most of every knowledge request. Smiley Core's `wide_q4_k` decodes one weight row and runs
it against every activation, ending with a horizontal sum per (row, activation) pair; Peregrine's tiles put eight rows
side by side so each accumulator lane is a different output and the fold happens once per super-block. On this machine
Peregrine reads System 1 prompts 1.3x faster (88 vs 67 tok/s) while Smiley Core writes faster; on System 2 it does not
(21 vs 23), which is why this is gated on a kernel benchmark first.

**Where.** New `smiley-core/src/kq.rs` (load-time repack, after `third_party/peregrine/crates/peregrine-core/src/kq.rs`
and `peregrine-kernels/src/kq.rs:442` `repack_q4k8`, `:588` `repack_q6k8`) and AVX2 kernels in `smiley-core/src/simd.rs`
(after `peregrine-kernels/src/kqsimd.rs`, `q4k8_group` `:764`); used from `Model::matmul_group` (`smiley-core/src/model.rs:980`)
when `nb > TILE` and the matrix has tiles. Decode keeps the file bytes and today's kernels (faster here). Apache-2.0:
record in `NOTICE`.

```rust
// model.rs, matmul_group, inside claims.drain(wk, |lo, hi| ...)
if nb > simd::TILE {
    if let Some(t) = self.kq.tiles(j.w) {                           // repacked at load, groups of 8 rows
        let (g0, g1) = (a_rel / 8, z_rel / 8);                      // claims aligned to 8 rows (claim_rows)
        for g in g0..g1 {
            kq::gemm_q4k8(t.group(g), acts, &mut tmp8[..8 * nb]);   // 8 rows x nb acts, one pass over the group
            for r in 0..8 { for b in 0..nb { unsafe { j.out.set(b * rows + g * 8 + r, tmp8[r * nb + b]) } } }
        }
        /* rows past the last whole group: existing dot_batch */
        continue;
    }
}
```

**A/B.** Step 0, one hour: extend `smiley-core/examples/kbench.rs` with the Peregrine kernel on the real shapes of
Qwen3-1.7B and Qwen3-4B (attn_q, ffn_up, ffn_down at batch 64 and 128), interleaved against `wide_q4_k`/`wide_q6_k`.
Port only if the kernel is >= 1.25x. Then `smiley-core/examples/prefill_bench.rs` and `scripts/prefill_threads_ab.py`
(two servers, `--repack` on/off) for tokens/s and time to first token; `smiley-core/tests/oracle.rs` and greedy answer
hashes for exactness (Peregrine's header claims batch-invariant results; Smiley Core's own outputs must match
within the existing oracle tolerance).

**Success.** System 1 prompt reading >= +20 %, System 2 no regression, resident memory increase stated (about one
more copy of the repacked matrices: ~1.1 GB System 1, ~2.5 GB System 2, on a 32 GB host shared with other servers).
This is the largest potential speed gain and the most engine work; the kernel benchmark decides before any port.

### Considered and not shortlisted

- Speculative prefill (System 1 chooses the tokens System 2 reads): inexact, reported for 70B+ targets, and a change
  to the engine's attention bookkeeping. Revisit if System 2 prefill becomes the bottleneck after #4 and #5.
- PPR on by default: measured to change nothing in the first 8 passages (decision 018); it waits for a reranker.
- A reranker (cross-encoder or System 1 as judge): the cross-encoder needs the owner's approval of a download
  (Peregrine's `/v1/rerank` is ready when it comes); System 1 as a listwise judge costs ~100 s a question here.
- Lookahead and layer-skip decoding: verification is compute-bound on this CPU (ROW_COST 0.42), and every draft-head
  method measured here lost or broke even.

## Sources

Oliaro et al. 2024/2025, SuffixDecoding, arXiv 2411.04975 · Saxena 2023, prompt-lookup-decoding (GitHub) · Fu et al.
2024, lookahead decoding, arXiv 2402.02057 · Elhoushi et al. 2024, LayerSkip, arXiv 2404.16710 · Xia et al. 2024,
SWIFT, arXiv 2410.06916 · Liu et al. 2024, KIVI, arXiv 2402.02750 · Xiao et al. 2023, StreamingLLM, arXiv 2309.17453 ·
llama.cpp PR #8713 (AVX2 Q4_0 8x8 GEMM/GEMV), PR #12332 (Q4_K block interleaving for AVX2), PR #17494 (ARM Q4_K
repack), <https://github.com/ggml-org/llama.cpp/pull/12332>, <https://github.com/ggml-org/llama.cpp/pull/17494> ·
llamafile PR #394 (AVX2 k-quant prompt processing) · Agrawal et al. 2024, Sarathi-Serve, arXiv 2403.02310 · Liu, Chen,
Zhang 2025, Speculative Prefill, arXiv 2502.02789, <https://arxiv.org/abs/2502.02789>; cross-family follow-up arXiv
2603.02631 · Qiu et al. 2026, ShadowPrefill, arXiv 2611.13176 · Cormack, Clarke, Büttcher 2009, reciprocal rank fusion
(SIGIR) · Bruch et al. 2022, arXiv 2210.11934 · Hsu and Tzeng 2025, DAT, arXiv 2503.23013,
<https://arxiv.org/abs/2503.23013> · Lù 2024, BM25S, arXiv 2407.03618 · Gao et al. 2022, HyDE, arXiv 2212.10496 ·
Rackauckas 2024, RAG-Fusion, arXiv 2402.03367 · Sun et al. 2023, RankGPT, arXiv 2304.09542 · Li et al. 2021 (PRF),
arXiv 2108.11044 · Gutiérrez et al. 2024/2025, HippoRAG and HippoRAG 2, arXiv 2405.14831, 2502.14802 · Zhuang et al.
2025, LinearRAG, arXiv 2510.10114 · Guo et al. 2024, LightRAG, arXiv 2410.05779 · Günther et al. 2024, late chunking,
arXiv 2409.04701 · Anthropic 2024, contextual retrieval · Carbonell and Goldstein 1998, MMR (SIGIR) · Liu et al. 2023,
lost in the middle, arXiv 2307.03172 · Wang et al. 2022, self-consistency, arXiv 2203.11171 · Aggarwal et al. 2023,
Adaptive-Consistency, arXiv 2305.11860 · Shinn et al. 2023, Reflexion, arXiv 2303.11366 · Wang et al. 2023,
Plan-and-Solve, arXiv 2305.04091 · Yao et al. 2022, ReAct, arXiv 2210.03629.
