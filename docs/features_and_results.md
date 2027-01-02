# Features and measured results

Everything the project has built and measured, phase by phase, with the evidence for each number. The [README](../README.md) is the short version.

## What is inside

| | |
|---|---|
| 🧠 **Aql Gate** | A threshold rule derived from a decision-theoretic model, with a fixed-rule mode, a held-out *calibrated* mode (promoted only if ECE ≤ 0.05) and a *budget* mode with a target escalation rate. Early escalation stops a doomed draft after 32 tokens. |
| ✅ **Verifier Hub** | Numeric and SymPy math, code tests in an OS sandbox (macOS `sandbox-exec`, Linux namespaces plus seccomp), JSON Schema. True- and false-accept rates are *measured* with a mutation harness and shown on every verdict. |
| ⏱ **Adaptive reasoning exit** | System 2's reasoning is probed for its answer at reflection points; on verifiable tasks the exact checker decides whether to stop. The final answer is still generated after the reasoning, as on the standard path. |
| 🔬 **Research lab in the browser** | Paired experiments with bootstrap CIs, exact McNemar tests and Bonferroni correction; a pooled *policy map* of the best System 1 / System 2 policy per domain and price of latency; human *Both* trials; resumable runs. |
| 📈 **Latency attribution** | Every reply records where its time went: queue, prefill, decode and KV-cache reuse per model stage, straight from llama-server's timings. |
| 🛡 **Operations built in** | Drift monitor (CUSUM with a shuffled negative control), alerts with a drill mode, Prometheus metrics, audit stream, retention purge, secure-by-default bind, token auth, TLS recipes. |
| 🔁 **Distillation loop (Tazkiya)** | Verified System 2 traces become System 1 training data under a promotion gate with one-command rollback. The GPU training run itself is deferred. |
| 👥 **Rooms** | Shared chats over WebSocket: everyone sees each question and the assistant's answer as it is written. Create, rename, search, share a link, export, and delete for good (the room, its messages and every ledger row made from it, in one transaction). Presence, typing, a queue of assistant turns, unique display names, automatic reconnection, and a join snapshot that delivers every turn exactly once however late you arrive. |
| 🧭 **Sequential evidence (Phase 8)** | The rules that read a *stream* of evidence come from sequential analysis and decision neuroscience: a lowest-window confidence signal whose early crossing *is* the full-draft decision (a running minimum), a posterior stopping rule with a collapsing bound for the adaptive exit, Wald's bound on what an early escalation can promise, and the optimal probe interval. A review of quantum theories of consciousness is included as a negative result, with the test each idea failed. |
| 🧮 **Math and code harness (Phase 10)** | Mechanisms taken from two open agent harnesses, as pure Rust in `nafs-harness`. From [Open Math Harness](https://github.com/openmathmodel/open-math-harness): **Lean 4 as an exact verifier** under its frozen-statement protocol (no `sorry`, no axioms, the elaborated type must match), and **best-first repair** over a tree of candidates scored by the verifier, with per-assert credit on code. From [OpenAI Codex](https://github.com/openai/codex): **`apply_patch` repairs** with its fuzzy matcher, head-and-tail evidence, and a **code agent** (`POST /v1/harness/code`) that patches and runs its workspace in the sandbox and stops only when the hidden tests pass. |
| 🤖 **Codex-style agent harness (Phase 11)** | The code agent's loop rebuilt on the mechanisms of Codex's agent core, adapted to a 1.7B/4B model on four CPU cores: an **append-only transcript** so llama-server's prompt cache reuses every earlier exchange (a cold 1,969-token prompt prefilled in 64 s, the same prompt plus one exchange in 3 s), harness-written **compaction**, Codex's `apply_patch` grammar as a **per-step GBNF grammar** that keeps the reasoning span free and stops decoding at the end of the action, a **whole-file edit policy** for short files, budget reminders, the run's cap enforced inside a model call, and the run's net diff. |
| ⚡ **Parallel inference on four cores (Phase 13)** | Measured first, then built where it pays: llama-server batches 4 streams at **2.3–2.7×** the tokens per second at short context but only **1.5×** at the 1,600 tokens of a repair prompt. So the cores are used *before* the expensive model: agreement samples share the draft's batch (**−24 %** time to the gate's decision), a failed draft gets 4 concurrent System 1 samples, each verified as it finishes, before System 2 is used, and rounds go out as one request with `n` choices so the prompt is prefilled once. Hedged candidates on System 2 are implemented and **off**: they did not pay. System 2 has 4 slots. |
| 🪜 **Engine knobs, the model switch, a cascade in the harness (Phase 14)** | Measured on the reference machine: the engine's own flags (flash attention, micro-batch, threads, polling) were **inconclusive on a shared host** and stay unchanged; co-scheduling the two servers showed **nothing to arbitrate** on four cores (the pair writes 7.1–7.8 tokens/s in every variant); the switch from System 1 to System 2 inside a request costs **about 1.5 s** and no System 1 slot survives the decision. Built: a **cascade in the code agent** (four System 1 candidates in one request, each judged by the exact verifier; System 2 only when none passes: **−26 % wall time**, six of ten tasks never reach System 2), **retries with Codex's backoff**, and a **warm-first backend switch** (the new pair is primed before the atomic swap). |
| 🦀 **Smiley Core, the Rust engine, as the default backend (Phase 15)** | The owner's Rust CPU engine is vendored into the workspace and served behind the gateway as a third backend. Measured against llama.cpp: **1.13× decode** on both models alone and **131 s vs 303 s** for twelve checked prompts through the whole gateway (9/9 on both, faster in 10 of 12), so it is the **default** (`make up`); llama.cpp stays one command away (`make up-llama`) for several concurrent users, since Smiley Core decodes one stream per model. A hardening fix came out of it: the code agent now accepts a patch that omits its `*** Begin Patch` line. |
| 🧭 **The code agent against modern harnesses (Phase 16)** | Research on SWE-agent, Agentless, observation masking, Anthropic's context engineering, Gemini CLI, Claude Code and DeepSeek-V3.2 against the agent's loop. Built what mattered on four CPU cores: a **compile check before the verifier** (an edit that does not compile is refused, with the error and the lines around it, and costs no verifier run), **rollback to the best version**, a **stall guard** that nudges on the second identical failure and ends the run as `stuck` on the fourth, and **caller guidelines** (the AGENTS.md / CLAUDE.md / GEMINI.md role). Measured interleaved over ten tasks on both models: **no change in verified count, calls or time** (the check costs 37 ms per edit); the guards are justified by the research and by a 900 s run lost to repeated `IndentationError`s, and the A/B found and fixed a stall-guard blind spot. Not closed, with reasons: self-generated tests, reasoning persistence, sub-agents. |
| ⚙️ **Smiley Core's speed, the model switch, the harness's cost (Phase 17)** | The engine is within **60-95 % of the machine's memory bandwidth** (measured ceiling 19.5 GB/s), so the gains were in repeated work, not in more parallelism. **Three decode threads beat four** on this shared host (+4 % / +8 %; six of six interleaved pairs). A **prefix store** keeps finished conversations' caches and restores the longest shared beginning: switching between chat, agent and arithmetic prompts fell from **5.8 s (System 1) and 14 s (System 2) of prefill to 0.1 s and 0.2 s**, equal to llama.cpp's slots, with **byte-identical** answers. The reasoning budget's continuation had been **re-prefilling the reasoning it had just computed** (a stray newline broke the cache match): now 5 tokens, 0.2 s; cold prefill per escalated request −70 %, mean request time 182 s → 133 s. The System 1 → System 2 handoff is 0.08 s of gate time and 0.4-1.4 s to the first reasoning token, with nothing to freeze. The harness's guards cost nothing (compile check 37 ms). |
| 👥 **Smiley Core serves several users at once (Phase 18)** | vLLM's serving design read from source, then built in Rust where it pays on four cores: the forward pass now takes **a position and a cache per row**, so several users share one read of the weights; a scheduler with slots, **chunked prefill** and a **prefix store shared by every slot**; the server owns one engine thread instead of a session behind a mutex. Measured alone on the machine: **14.2 / 20.2 / 24.9 tok/s at 1 / 2 / 4 users** (it had no concurrency at all before), against llama.cpp's 14.4 / 14.4 / 32.4 — level at one, **1.40× at two**, behind at four. **Every user's text was identical to what they would have been told alone, at every concurrency**; llama.cpp's was not at four. The gateway still sends one request at a time: it reads `max_in_flight` as the `n`-choice width too, and this server refuses `n > 1`, so that is the next small step. Not claimed: parity with vLLM, which does not run on this machine. |
| 🔄 **Smiley Core updated, LittleBit integrated (Phase 19)** | The owner's new engine (06c2b88: grouped attention, rotated int8 KV, position-keyed sampling) is merged into the vendored copy with every Nafs-Aql addition re-applied; **370 tests pass in release mode** and every live suite passes again (contract, security 26/26, Rooms 59/59, end-to-end 65/65, harness 53/53, acceptance 9/9). **LittleBit** (1-bit-class weights, `--littlebit`) is integrated and measured honestly: Qwen3-1.7B at 0.98 bits per weight (4.9× smaller) answers **0 of 12** exact-answer prompts against **9** for the dense model, so it is **off by default** until trained factors exist; the weights in use are shown on the Status page. The integration also exposed and fixed a **fourfold decode slowdown** (4.5 → 19 tok/s) that came from the compiler no longer inlining `array::from_fn` in an unchanged kernel; old and new engine now decode alike (18.7 vs 19.2 tok/s) and answer alike. |
| 📚 **Knowledge Base (Phase 20, in progress)** | Upload PDF, Word, PowerPoint, LaTeX, web pages, Markdown and text; Nafs-Aql reads them into passages in **SurrealDB** with full-text and vector indexes (Qwen3-Embedding-0.6B on Smiley Core), searches them by words, meaning or both, and answers chat questions from them with numbered sources. A knowledge graph (entities and relations read by the quick model, grounded in the passages) adds GraphRAG to chat and a browsable graph to the page. Next: **Memorilla** memory tokens. Pure-Rust parsers, a CBOR client, one document read at a time. Plan and specification: `docs/prompts/MEMORILLA_KB_PROMPT.md`, `docs/spec/knowledge_base_spec.md`. |
| 🕸 **Retrieval and graph upgrade after OntoSmith (Phase 21)** | OntoSmith read in full against our knowledge base. Built: the graph as a **rank-fused arm** rather than a sort (which explained a measured regression of our own), contextual BM25 with a context line that costs no extra model call, a **sentence packer** that fills the prompt with whole sentences, the ontology as editable data, **verified quotes** (a relation is kept only with the sentence that states it, found in the passage word for word), a **two-hop walk** with a path score, and named arms on every reply. Swept live on the project's own paper (PDF, LaTeX and Markdown), which found and fixed PDF ligatures, LaTeX escapes in the extraction and a stalled ingestion queue. See `docs/research/ontosmith_comparison.md`. |
| 🛡 **Hardened knowledge base and retrieval at scale (Phase 23)** | Uploads are streamed, capped and gated; a hostile zip, web page or PDF ends as a document error; deleting a base stops its training, forgets its caches and removes its passages from the stored replies (a 36-check security sweep passes). A base of 1,000 documents and 50,000 passages stays usable: search by meaning takes **0.37 s** through the store's index (22 ms from an optional in-memory copy), listing and counting take under half a second, and a words search takes a few seconds under load. Retrieval was tuned on 70 questions: the meaning arm is weighted 0.1 in the fusion, strong word matches are kept, common words are left out of a words search; model-written query expansion, near-duplicate removal and a reranker were measured and not adopted. The label stream collects verified drafts while the machine is idle, toward the 2,900 the calibrated gate needs. |
| 📊 **Measured against Semantic Router and DeepSeek Harness (Phase 24)** | Their own benchmarks, run beside ours on the same loaded 4-core machine: a per-request routing signal costs 2.2 µs against 198 µs, cutting a 16K-token text to a budget takes 9 ms against 50 ms, the agent loop's host overhead is 1.75 ms against a 900 ms budget, and their hand-written AVX2 dot product is still 1.3 to 1.5x faster than ours (at most 0.2 % of a vector query). The gaps that were real were closed (a faster packer, an AVX2 kernel); a stronger embedder, trained jailbreak classifiers and an Envoy filter were measured or weighed and not adopted. |
| 🚦 **The gate and the harness against vLLM Semantic Router and DeepSeek Harness (Phase 22)** | Both read in full. We were already ahead on what decides correctness (an expected-loss gate with a priced λ, exact verifiers, rollback, a stall guard, a sandbox); we copied the pure mechanisms: **certified per-bin risk** (a draft is kept only in a calibration bin whose Clopper–Pearson error bound is within `max_risk`), **a declared unknown policy** when a feature is missing, **reask** detection, a **polarity guard** on retrieval memory, and in the harness an **anchored token meter**, **prune-then-compact**, **no edit from a reply cut at the budget**, and a **repeat notice**. See `docs/research/router_harness_comparison.md` and decision 015. |
| ⚙️ **CPU engine upgrade (Phase 49)** | Replies held to a JSON Schema, a list of choices or a pattern, token by token; `POST /v1/decide` answers questions about a text with fitted probabilities and writes nothing; conversations are kept on disk over a restart (ready again in 2 to 14 % of the time it takes to read them); guessing ahead that pauses itself; kernels for AVX-512 and ARM; calibration of your computer with before and after. On a cloud machine with AVX-512, prompts are read in about 20 % less time than by the 0.4.0 engine, and writing takes the same time. The reference machine has not been measured yet. `benchmarks/engine_phase49/` |
| 🔌 **Three serving profiles** | llama.cpp on bare metal (the reference), vLLM's CPU backend in Docker, and **Smiley Core**, the project owner's own Rust CPU engine (vendored in `rust/crates/smiley-core`, served by `nafs-smiley-server`), behind one OpenAI-compatible gateway; the switch between them is warm-first. |

<table>
<tr>
<td width="50%"><img src="shared/screenshots/lab_insights.png" alt="Lab: the policy map answering when System 2 should be consulted"><br><sub><b>Lab.</b> Which policy wins, per domain and price of latency.</sub></td>
<td width="50%"><img src="shared/screenshots/performance_stages.png" alt="Performance: where the time goes, per stage"><br><sub><b>Performance.</b> Where every second goes, with prefill, decode and cache reuse.</sub></td>
</tr>
<tr>
<td width="50%"><img src="shared/screenshots/muhasaba_drift_alerts.png" alt="The Quality page: drift monitor and alerts"><br><sub><b>Quality.</b> Drift per domain, alert rules over live traffic.</sub></td>
<td width="50%"><img src="shared/screenshots/lab_gates.png" alt="Roadmap gates computed from stored evidence"><br><sub><b>Gates.</b> Go / no-go computed from stored runs, never typed in by hand.</sub></td>
</tr>
<tr>
<td width="50%"><img src="shared/screenshots/rooms.png" alt="Rooms: three people in a shared chat with the assistant's answers"><br><sub><b>Rooms.</b> Presence, per-person bubbles, live answers, search and unread markers.</sub></td>
<td width="50%"><img src="shared/screenshots/rooms_delete.png" alt="Rooms: confirmation before deleting a room for everyone"><br><sub><b>Delete.</b> A room can be deleted for good; the dialog says what is lost.</sub></td>
</tr>
</table>

## Measured results

> **Read this first.** All numbers come from one Intel Core i3-8100 (4 cores, AVX2, 32 GB) that was *shared* with other workloads (load average 5–40), with tens of items per comparison. They show direction, not release-grade statistics; absolute speeds are lower bounds. Each figure is generated from stored runs (`benchmarks/`, `docs/publication/`), and the release gates need 700–6,200 paired items.

**What worked**

| Change | Effect | Evidence |
|---|---|---|
| Gate with the exact verifier visible, vs always deliberating | Same accuracy (6/6 each) at **36 % of the cost** | Lab run on 6 mixed tasks |
| Adaptive reasoning exit (System 2) | **−52 % reasoning tokens, −44 % mean time**, 11/11 correct in both arms | paired run, 12 GSM8K items |
| Cheap samples only when the draft is uncertain | Factual fast path **12.6 s → 4.3 s** median; first token 1.37 s → 0.14 s | `benchmarks/samples_ab_factual.json` |
| Skip samples when an exact verifier decides | Draft median **13.4 s → 7.9 s** | `benchmarks/reference-machine/samples_skip_ab_SHARED_MACHINE.txt` |
| Early escalation of unconfident drafts | 100 % agreement with full-draft decisions on 40 prompts; ~116 tokens saved per early escalation | `benchmarks/early_escalation_study.json` |
| Prompt-cache and verifier warm-up | First token 9.8 s → ~1 s; first verification 0.45 s → 3 ms | `docs/roadmap/STATUS.md` |
| Agreement samples on unverified math drafts (Phase 8) | wrong drafts flagged with AUROC **0.76** (token confidence 0.56–0.65); "any disagreement" catches **8 of 12** wrong drafts at 25 % escalation, expected accuracy **0.80 → 0.91–0.93** | `benchmarks/confidence_signal_study.json` (60 drafts with samples) |
| Agreement samples drawn **with** the draft, not after it (Phase 13) | time to the gate's decision **23.1 s → 17.9 s (−24 %)**, faster in 23 of 28 pairs (p = 0.0005); escalation 7 vs 5 of 28 (noise) | `benchmarks/fuse_ab.json` |
| Four System 1 samples verified before a failed draft is escalated (Phase 13) | 22 → 20 escalations over 40 items (3 avoided, 1 the other way); **+14.5 s median** when it runs, break-even 106 s against 250–580 s per escalation; 6 of 32 failed drafts rescued offline | `benchmarks/rescue_ab.json`, `s1_rescue.json` |
| One request with `n` choices instead of `n` requests (Phase 13) | 703-token prompt: **39.1 s vs 124.5 s** for four candidates (the prompt is prefilled once) | `benchmarks/prefill_share.json` |
| A cascade in the code agent: four System 1 candidates judged first, System 2 only when none passes (Phase 14) | 10 tasks interleaved: 10/10 verified in both arms, **1,467 s vs 1,987 s (−26 %)**, faster in 7 of 10 pairs (p = 0.17), 6 of 10 verified by System 1 alone (median 34 s vs 85 s) | `benchmarks/harness_ab_cascade.json` |
| The switch inside a request, System 1 to System 2 (Phase 14) | decision to System 2's first token **1.1–4.7 s** (median 1.5 s); gate 0.8–0.9 s without the rescue; no System 1 slot busy after the decision | `benchmarks/handoff_latency.json` |
| Engine flags and co-scheduling (Phase 14) | flag matrix inconclusive on a shared host (per-round ratios 0.07×–3.8×); both servers decoding keep 47–65 % each and write 7.1–7.8 tokens/s together in every variant | `benchmarks/engine_tuning.json`, `cosched_ab.json` |
| Smiley Core vs llama.cpp, engine alone and through the gateway (Phase 15) | decode 14.3 vs 12.6 (System 1) and 7.4 vs 6.6 (System 2) tokens/s; 12 prompts 131 s vs 303 s, 9/9 checked on both, Smiley Core faster in 10 of 12 pairs (p = 0.02, median 1.59×); shared host | `benchmarks/smiley_ab.json`, `benchmarks/backend_ab.json` |
| The code agent's new guards, off against on (Phase 16) | 10 tasks interleaved: System 2 **10/10 vs 10/10** (747 s vs 772 s), System 1 **4/10 vs 4/10** and **5/10 vs 5/10** in two rounds (307 s vs 297 s, 350 s vs 347 s); the compile check costs **37 ms** per edit; the guards fired once in 60 runs | `benchmarks/harness_ab_p16*.json` |
| Switching between kinds of request, before and after the prefix store (Phase 17) | agent prompt after a chat prompt: **266 tokens, 5.8 s → 1 token, 0.1 s** (System 1); **262 tokens, 14.1 s → 1 token, 0.2 s** (System 2); llama.cpp's slots 0.1-0.2 s; answers byte-identical with the store on and off | `benchmarks/switch_cost.json` |
| Decode threads and the engine's phase split (Phase 17) | 3 threads beat 4 in 6 of 6 pairs (System 1 11.3 vs 10.8, System 2 5.0 vs 4.6 tok/s); memory ceiling 12.9 / 17.2 / 18.4 / 19.5 GB/s at 1-4 threads; matmul + head 86-97 % of decode, sampling 0.1-0.3 % | `benchmarks/engine_profile.json`, `scripts/membw.c` |
| The reasoning continuation, before and after the exact prefix (Phase 17) | six escalated requests: cold prefill **700-1,160 → 350-390 tokens** (45-78 s → 22-24 s); mean request **182 s → 133 s** | `benchmarks/handoff_latency_smiley*.json` |
| Concurrent users, Smiley Core against llama.cpp (Phase 18) | each engine alone, 2 rounds, long answers: **14.2 / 20.2 / 24.9** vs **14.4 / 14.4 / 32.4** tok/s at 1 / 2 / 4 users; answers identical to solo **4/4** vs **0/4** at four users; engine primitive 1.56× / 2.57× / 2.27× at 2 / 4 / 8 rows | `benchmarks/concurrency_ab.json`, `examples/batch_bench.rs` |
| The engine update and LittleBit (Phase 19) | decode 18.7 (previous) vs 19.2 (new) tok/s, median of five interleaved rounds; exact-answer prompts 9/12 on both; LittleBit at 0.98 bpw 0/12 vs dense 9/12, 20.1 tok/s; Q4_K kernel 679 → 96 ns per row after the inlining fix | `benchmarks/engine_update_ab.json`, `benchmarks/littlebit_ab.json`, `examples/kbench.rs` |

**Verifier quality** (true-accept *r*, false-accept φ with 95 % upper bound)

| Verifier | Correct / mutants | r | φ (upper) |
|---|---|---|---|
| Math (numeric + SymPy) | 2,000 / 2,800 | 1.000 | 0.000 (≤ 0.001) |
| JSON Schema | 24 / 53 | 1.000 | 0.000 (≤ 0.067) |
| Code tests, EvalPlus | 364 / 676 | 0.995 | 0.009 (≤ 0.019)¹ |
| Rubric judge (System 2) | 23 / 22 | 1.000 | 0.045 (≤ 0.23) |

<sub>¹ Without 78 mutants that no generated input told apart from the right answer. Two of them are really wrong; counting those gives 0.012 (≤ 0.023). Counting all 78 as wrong gives 0.109.</sub>

**What we tried and did *not* adopt** (kept in the repo, because a negative result is a result)

| Idea | Measured | Verdict |
|---|---|---|
| EAGLE-3 speculative heads (both models) | 1.04× / 0.99× decode at ~50 % acceptance; 8 draft tokens slower | verifying drafts costs real compute on 4 cores; opt-in only |
| Draft-model and n-gram speculative decoding | 6.5 vs 7.3 tok/s | not adopted |
| Flash attention, q8_0 KV cache, thread polling | no difference once runs were interleaved | a sequential run had shown a fake 30 % gain |
| Q4_0 / IQ4_NL repacked weights | 17–18 vs 18.8 tok/s | Q4_K_M stays |
| System 1 as the rubric judge | false-accept 0.27 vs 0.045 | a judge that accepts a quarter of wrong answers is not a verifier |
| Qwen3.5-2B as System 1 | **+17 points** accuracy (95 % CI +7 to +30, n = 30) but **3.7× slower** | adoption rule allows ≤ 1.3×; revisit on a faster host |
| Token-confidence escalation on unverified math (Phase 8) | best signal (lowest token) AUROC 0.65, lowest-window 0.58 on 150 drafts with exact labels; precision ≤ 0.47 against the 0.65 the gate's theorem needs at the default price | mechanism kept (exact, tested), threshold off; the study also showed the mean-log-prob rule escalates **0 of 31** wrong math drafts |
| Posterior exit rule for non-verifiable deliberation (Phase 8) | same answers on 6 factual prompts, **382 vs 357** reasoning tokens (more cautious when probes disagree first) | an option, not the default: `benchmarks/exit_rule_run.json` |
| A sequential test on the mean-log-prob early escalation | Wald's bound: ≥ 260 tokens to separate the threshold from its 0.04 margin at 5 % error; drafts are 47–291 tokens | kept as a measured heuristic, never made more aggressive |
| Quantum-consciousness mechanisms (Orch OR and descendants) | decoherence 10⁻¹³ s against 10⁻³ s dynamics; a CPU can follow at most ~30 two-level systems | nothing transfers as an algorithm; negative result, `docs/research/quantum_neuro_review.md` |
| Concurrent hedged candidates on System 2 (Phase 13) | batched decode gain falls from **2.7× to 1.5×** between short context and 1,600 tokens, so a round of four costs 2.2–3.4 single attempts; 8 hard code items: 4/8 and 3/8 verified by the sequential loop (two runs) against 4/8 hedged, no faster on failing items | implemented and tested, **off by default** (`deliberation.parallel`): `benchmarks/parallel_ab.json`, `batch_scaling_system2_depth*.json` |
| Reordering found passages by the quick model's yes/no decision (Phase 49, `[knowledge] rerank_n`) | the right passage first in **89 %** of 131 searches against 79 %, for about 7 s a question | too slow for its 3 s budget; **off**, and yours to turn on: `benchmarks/decide/rerank.json` |
| n-gram self-speculation (llama.cpp `ngram-simple`, `-map-k`, `-mod`) | best **1.12×** (code repair, 71 % of drafts accepted), worst **0.84×** (JSON) | llama.cpp's version not adopted: `benchmarks/ngram_ab_system1.json`. Our own engine's version pauses itself when it does not pay, and is on (next table row) |
| Guessing ahead from the text already in the conversation, Smiley Core (Phase 49; a 4-core cloud Xeon, not the reference machine) | quick model **1.78×** on code edits, 1.26× extraction, 1.15× answers from passages, 1.05× new text; careful model 1.04×, 1.19×, 1.15×, 1.01×; all 58 replies the same as without it | **on by default**: `benchmarks/engine_phase49/` |
| Deciding with the quick model instead of today's signals (Phase 49) | made-up answers: AUC 0.881 against 0.902 today; routing 0.824 against 0.809 after the draft, within chance | not adopted: `benchmarks/decide/` |
| q8_0 KV cache with flash attention, for batched decode | 6.36 vs 6.14 tok/s at 1,600 tokens; worse at 800 | f16 cache stays: `benchmarks/batch_scaling_system2_kvq8_*.json` |

**Quality of the build** (final validation run, 31 October 2026, one quiet host; `benchmarks/harness_sweep.json`, `benchmarks/e2e_sweep.json`):

| Suite | Result |
|---|---|
| Rust unit and integration tests (nine crates, real Lean 4.35.0 included) | **206 / 206** |
| 9 Python tests, `clippy -D warnings`, `rustfmt` | clean |
| Security probes (`scripts/security_tests.py`; one real sandbox escape found and fixed earlier) | **26 / 26**, 0 open high findings |
| End-to-end sweep over every endpoint and UI page, incl. phone-width layout (`scripts/e2e_sweep.py`) | **65 / 65** |
| Rooms with simulated members (`scripts/rooms_test.py`) | **59 / 59** |
| Math and code harness sweep: real Lean, 6 attacks, code credit, validation, code agent, rescue, parallel settings (`scripts/harness_sweep.py`) | **50 / 50** |
| MVP acceptance A1–A9 (`scripts/mvp_acceptance.py`) | **9 / 9** (slow path 49 s against the 240 s target; A5's call bound includes the rescue samples) |

The sweep found and fixed three defects in the Lean integration (an inconsistent 400 between `/v1/chat` and `/v1/verify`, Lean tasks classified as open questions with no retries, and a prompt that did not say Mathlib is absent). **One honest limit it exposed:** Qwen3-4B-Thinking (4-bit, CPU) cannot yet write valid Lean 4, even for `n + 0 = n`, so Lean tasks end in a labelled *abstain* unless a stronger prover is used. The Lean verifier itself is exact: it accepts real proofs and rejects a hidden `sorryAx`, a user axiom, `native_decide`, `#eval`, a changed statement and a shadowed `HAdd` instance.

## Phase 25: the Knowledge module's search path (2026-11-10)

Specification [`knowledge_sota_spec.md`](spec/knowledge_sota_spec.md), research [`knowledge_sota_2026.md`](research/knowledge_sota_2026.md),
decision [018](decisions/018-knowledge-index-phase25.md). SHARED MACHINE, load 6 to 8; 847-passage base; files in `benchmarks/kb_phase25/`.

| Change | Effect | Evidence |
|---|---|---|
| Search from an in-process index instead of round trips to the store | words **177 ms → 0.086 ms**; hybrid **740 ms → 152 ms** (the store path took 5.3 s under load 24 to 129) | `eval_store_latency.json`, `eval_latency_prefix.json`, 40 questions interleaved |
| The embedder keeps the cache rows a text shares with the previous one | question embedding **297 ms → 146 ms**, identical vectors | 30 questions interleaved against the old server |
| A graph of every base from its text, no model call | 1,306 terms and 5,975 links in **under 1 ms** (the model-built graph: 17 to 28 s a passage) | `eval_sweep.json` |
| A re-read keeps the vectors of unchanged passages | no embedding call for an unchanged document | `tests/index_it.rs` |
| BM25 length normalisation 0.5 | answer first for 53 of 60 quoted questions against 50 | `eval_sweep.json` |
| 256 questions in three sets (60 quoted, 146 reworded, 50 two-passage) | one answer is 0.007 of the reworded set (was 0.05) | `scripts/kb_p25_*.json` |

**Accuracy is unchanged within what the sets resolve** (pooled hybrid MRR 0.388 through the index, 0.379 through the store).
**Measured and not adopted:** convex-combination fusion (pooled 0.387 against 0.388), BM25F field weights (no effect),
feedback terms (quoted R@1 0.883 → 0.750), the PageRank arm in the default search (first 8 passages unchanged; reworded
R@20 0.329 → up to 0.377). **Open:** a reworded question finds its passage first 12 % of the time and in the first 8
24 % of the time.

## Phase 26: routing, knowledge and memory against vLLM Semantic Router and Memorilla (2026-11-11)

Research [`router_memory_gaps.md`](research/router_memory_gaps.md), decision [019](decisions/019-routing-knowledge-memory-phase26.md).
SHARED MACHINE (another build used the same four cores; load 20 to 150); 847-passage base; files in `benchmarks/kb_phase26/`
and `benchmarks/router_phase26/`. Nothing here adds a model: rules, word statistics and the embedder already running.

| Change | Effect | Evidence |
|---|---|---|
| A mistyped question word is matched to the nearest word the base holds | answer within 8 passages for **0.967 → 1.000** of 60 mistyped questions; no word of the questions as written is changed | `retrieval.json` |
| A follow-up question is searched together with the previous turn | answer first for **0.025 → 0.250** of 40 follow-ups, within 8 for 0.225 → 0.375; the rule fires on 1 of 256 self-contained questions | `retrieval.json`, `scripts/kb_p26_followup.json` |
| Every answer from documents says which of its sentences are in its passages (words and numbers, no model) | **41 of 42** right answers from passages have every sentence supported; **38 of 44** answers made up without passages are flagged (AUC 0.90); a wrong number taken from the right passage is not caught (3 of 5) | `support.json`, `scripts/support_study.py` |
| A memory of earlier conversations, read only when a question is in the first person or points back | live check **14 of 14**: recalled across conversations by words and by meaning, not read by impersonal or private requests, gone when forgotten or when the conversation is deleted; 0.13 to 0.58 s when read, nothing otherwise | `recall_check.json` |
| The Memorilla trainer on the reference recipe, with a test for a memory that ignores the question | the Phase 20 module is recognised as one (cosine 0.999998 between questions) and not used; chat answers from passages and says why | unit and parity tests; no retrain |
| A base records the embedding model that made its vectors | a base made by another model is searched by words until rebuilt, instead of comparing vectors of two models | unit test |

**Measured and not adopted:** a difficulty signal from the question alone (AUC for a wrong draft 0.615 by nearest
labelled questions and 0.573 by prototype banks, against 0.682 for the draft's own features and 0.690 together, over
810 labelled drafts); cutting the passages of a prompt at the largest drop in similarity (a tenth of a passage saved, one
answer lost); reading every question with the previous turn (the rule gives 0.250 against 0.275 and leaves
self-contained questions alone). **Open:** reworded questions (unchanged); a retrain of the memory module; recall
quality over a long history.

## Phase 27: where the time goes, and what made it shorter (2026-11-11)

Research [`speed_sota_2026.md`](research/speed_sota_2026.md), decision [020](decisions/020-speed-phase27.md).
SHARED MACHINE (load 4 to 8); files in `benchmarks/engine_phase27/` and `benchmarks/kb_phase27/`.

| Change | Effect | Evidence |
|---|---|---|
| The engines read prompts with all four cores and write tokens with three | prompt reading **+23 %** on both models (49.7 → 61.0 and 18.5 → 22.7 tokens/s), decode unchanged, time to the last token **−16 %** | `prefill_threads.json`, `prefill_threads_system2.json` (7 of 8 and 6 of 6 interleaved pairs) |
| The embedding server on four threads | a question in **252 ms** against 293 ms, a passage in **1.08 s** against 1.27 s | `embed_threads.json` (24 of 24 pairs each) |
| A faster knowledge prompt (six passages packed into a 2,400-character block, headers counted, titles once), **off by default** | prompts **25 % shorter**, answers **20 to 26 % sooner**; 39 of 50 right against 42 | `rag_budget_ab.json`, `rag_budget_sized.json` |

**Measured and not adopted:** cache-blocking the prompt products and a smaller prompt chunk (within ±3 %); searching
eight passages for 1,800 characters of text (45 of 50 right against 42, no time saved: a third of the block was
headers). **Assessed and not built:** cached attention state per passage (TurboRAG, CacheBlend: not the same
computation, 34 MB a passage), a trained pruner, int8 or truncated vectors (the scan is 0.1 % of a search here),
PageRank-ordered graph extraction, a 4-bit embedding model. **Where the time is:** four fifths of an answer from
documents is the model reading the passages, at 50 to 60 tokens a second.

## Phase 38: a reasoning cache, after CPU-ARC (2026-11-23)

System 2's checked maths answers become parameterised Python semantic functions, built while the machine is idle and
checked in the sandbox; a later question is found by template, shape or meaning and answered by running the code.
Measured on 12 problems and 64 variants (`benchmarks/arc_phase38/`):

| | Result |
|---|---|
| Entries built | 12 of 12 (7 in one round, 5 in two); 461 s each, 7.2x the original answer |
| Same words, other numbers | 24 of 24 right, template, 95 ms, no model; in chat 0.1 s against 20.8 s (usual path) and 85.5 s (System 2) |
| Other words | 13 of 14 right; 6.9 to 10.9 s from the cache |
| Both changed | 4 of 12 right; the rest go to the models |
| Near misses answered | 6 of 14 (all wrong) before the contrast words and the direct System 1 question; 0 of 14 after |
| Compiled module | 12 entries in one 28 KB standard-library file; 36 of 36 template-matching questions answered right with no model (78 ms per run as a new process); same answer as the runtime on 76 of 76 |

Details: [assessment](research/reasoning_cache.md), [specification](spec/reasoning_cache_spec.md),
[decision 028](decisions/028-reasoning-cache-phase38.md).

## Phase 39: two inference engines, and faster graph construction (2026-11-27)

Nafs-Aql runs on ParagonCorp's **Smiley Core** (default) or RantAI's **Peregrine**, chosen per model (System page, `[backend] system1/system2`, `POST /v1/system/backend`). Measured on the shared reference machine, arms interleaved (`benchmarks/engines_phase39/`):

| | Smiley Core | Peregrine |
|---|---|---|
| System 1 typical answer (12 pairs) | 0.49 s | 0.53 s (ratio 0.97, p = 0.77) |
| System 1 reading / writing | 67 / 17.0 tok/s | 88 / 14.9 tok/s |
| System 2 typical answer (9 pairs) | 51.2 s | 62.7 s (Smiley faster 9/9, p = 0.004) |
| 4 users, System 1, total | 31.6 tok/s | 39.4 tok/s |
| Embeddings | 1x | 1.41x, cosine >= 0.9996 to Smiley's |
| Graph, 4 passages at once (+ schema on Peregrine) | 1.63x the old setting, identical graph | 2.5x the old setting, 12/12 replies parsed |

Correctness: 42 of 42 engine-level answers right on both. End to end through the gateway (8 questions in Auto mode, 3 selections, rotating order): 7 of 7 checkable answers checked on all three; Smiley Core 52 s in total with no escalation, Peregrine 179 s and the mixed pair 254 s, each with 2 escalations (a single small run: the gap is whose quick draft happened to pass). Details: [assessment](research/peregrine_assessment.md), [decision 029](decisions/029-two-engines-phase39.md).

## Phase 40: a personal harness, after HyperHarness (2026-11-29)

Each person's history of conversations becomes a small rule program (`route`, `keep`, `guidance`) written by a frozen
generator, after HyperHarness (Tan et al., Notre Dame, UCSB and Microsoft, arXiv 2611.29062). No model on the request
path; a host check refuses a program whose words are not in the person's history. The generator was selected on 40
generated TRAIN users and measured on 40 held-out users per split (`benchmarks/persona_phase40/`):

| | One rule for everyone | Own rules |
|---|---|---|
| Context right, TEST (disjoint values and wording) | 41.5 % | 100 % (40/40 users better) |
| Context right, hard split (words the history never used, distractors) | 13.5 % | 40.0 % |
| Plain tasks left without memory (TEST) | 57.5 % | 100 % |
| Forgotten subjects kept out (TEST) | 0 % | 100 % |
| Personal context per request (TEST) | 65 chars | 95 chars |
| Answers, System 1, 60 multiple-choice requests (12 TEST users) | 44 right | 53 right (12 gained, 3 lost, p = 0.035) |
| Model constructor (System 2), 3 TEST users | - | 3/3 accepted after at most one refusal; 29/30 against the rules programs' 30/30; 3 to 21 min |
| Writing a program / assembling a request | - | 26 ms / 0.28 ms (0.11 ms shared) |

Selection: five rounds by the paper's rule (strictly higher equal-user mean; a tie keeps the incumbent), the last a
pair of changes. Ablations on TEST: guidance -30 points, stale filter -10, forget filter -10, restraint -8.5. Not
adopted: free Python programs, an LLM optimiser, programs for rooms. Details: [assessment](research/hyperharness_assessment.md),
[specification](spec/personal_harness_spec.md), [decision 030](decisions/030-personal-harness-phase40.md).

## Phase 41: an ontology that governs the knowledge graph, after Ontology Anything (2026-12-13)

A base's ontology gains relation types (source, target, synonyms, cardinality), synonyms and properties; relations are
mapped and checked for direction in code; every fact passes a grounding ladder (quote, its sentence, a pronoun window)
and records its span and the step that accepted it; what fails is held with a reason; short names join their full
name within a document; tables are read by header without the model; the graph exports in seven formats. Fixed: a
custom ontology's own types were mapped away. Measured on Ontology Anything's domain benchmark (5 schemas, 30
documents, 370 gold entities, 434 gold relations; System 1, 72 passages per arm; `benchmarks/ontology_phase41/`):

| | Phase 40 | Phase 41 checks, same replies | Phase 41 |
|---|---|---|---|
| Entity F1 | 0.183 | 0.594 | 0.676 |
| Relation F1 (type and direction) | 0.060 | 0.067 | 0.327 |
| Unsupported fact rate | 7.6 % | 3.9 % | 1.5 % |
| Facts held back with a reason | 0 | 61 | 93 |
| Checks per passage | 2.27 ms | 0.58 ms | 1.44 ms |

Relation recall stays 0.21. Export of 20,000 entities and 40,000 relations: under 1 s in every format. Not adopted:
Ontology Anything's hosted multi-view strategies, its symbolic extractor, schema induction and fuzzy matching.
Details: [assessment](research/ontology_anything_assessment.md), [specification](spec/ontology_upgrade_spec.md),
[decision 031](decisions/031-ontology-phase41.md).

## Phase 48: knowledge packs from web addresses (2027-01-02)

A web address or files become a pack that can be questioned, studied and kept up to date (`nafs-crawl`, `nafs-kb`). The
page is read by rules and shown before it is added; the crawler obeys robots.txt and refuses private addresses on every
redirect; a changed page keeps the index and graph facts of its unchanged passages; questions can be limited to chosen
sources; two sources that disagree are shown side by side. Measured on 22 real pages (Wikipedia, the Rust book, a
paper; `benchmarks/packs_phase48/`):

| What | Result |
|---|---|
| The right passage is among the first four, 36 questions with known answers | 30; 31 in the first eight |
| The quick model's answers to the same 36 questions | 31 right, about 11 s each (32 in the two runs before it) |
| Questions the pack does not cover | 4 of 4 declined |
| Passages that keep their index after a sentence is added to a page, 13 pages | 96.7 % |
| Text of 12 Wikipedia pages found in the stored pages, against the encyclopedia's own plain text | at least 98.5 % on every page |

Hardware: a four-core cloud machine (Intel Xeon, 15 GB), except the page text, measured on the reference iMac. An answer is
judged by a pattern written before the run. Before two fixes the same questions gave 32 of 36 and none of the four
uncovered questions declined.

Not built: pages that need scripts, pages behind a sign-in, OCR. Details: [specification](../SPECS.md),
[decision 033](decisions/033-knowledge-packs-phase48.md),
[assessment](research/open_ontologies_auto_ontology_assessment.md).

## The numbers at a glance (moved from the README, Phase 25)

Measured on one 4-core Intel i3-8100 with no GPU, shared with other work, so absolute speeds are lower bounds. Every figure comes from a stored run in [`benchmarks/`](../benchmarks/).

| | |
|---|---|
| Hard questions: same accuracy at **36 %** of the cost of always thinking | gate with a visible checker, 6 mixed tasks |
| Reasoning that stops when the checker is satisfied | **−52 %** reasoning tokens, **−44 %** time |
| The built-in engine against llama.cpp | **131 s vs 303 s** for twelve checked prompts, same accuracy |
| Several people at once | **14 → 25 tokens/s** from 1 to 4 users, each answer identical to what they would get alone |
| Passage retrieval with the right context | closed-book answers **2 of 20** held-out questions; with passages, **18 of 20** |
| Your documents at scale | 1,000 documents / 50,000 passages: search by meaning in **0.4 s**, listing under **0.3 s**; a security sweep of uploads and deletion passes **36/36** |
| Security and quality | **507** Rust tests, **26/26** security probes, **69/69** end-to-end checks |

We also publish what did not work: speculative decoding with a second model, 1-bit weights, concurrent hedging, a larger embedding model and more. See [features and measured results](features_and_results.md).

## How it compares

We read the source of two well-known projects and measured them against ours: [vLLM Semantic Router](https://github.com/vllm-project/semantic-router) (routes requests across models) and [DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness) (a coding agent loop). The full note is [here](research/semantic_router_deepseek_h2h.md); the short version:

| | Semantic Router | DeepSeek Harness | Nafs-Aql |
|---|---|---|---|
| Who decides an answer is right | model confidence or self-rating | the model says it is done | **an exact checker** (maths, tests, schema, proof) |
| Acceptance of a quick answer | calibrated bins with a certified error bound | none | **the same certified bound**, plus an idle-time practice stream that fills its ledger |
| Needs | Envoy or Kubernetes, 0.3B+ classifiers, often a GPU | a hosted model | **4 CPU cores, no GPU, nothing leaves the machine** |
| Cost of its per-request signal (2 KB prompt) | 198 µs (30 keyword rules) | n/a | **2.2 µs** |
| Cutting a long text to a budget (16K tokens) | 50 ms | n/a | **9 ms** |
| Vector dot product (1,024 floats, AVX2) | **135 ns** | n/a | 199 ns |
| Agent harness overhead (100 turns, 800 reads) | n/a | budget 900 ms | **1.75 ms** |

Measured on a shared, loaded 4-core machine; the same-work rows are interleaved runs of their own benchmarks beside ours, and the dot product is the one place they are ahead. Where they are ahead and we have chosen not to follow: Envoy and Kubernetes integration, around twenty signal types with trained jailbreak and PII classifiers, a dashboard, byte-exact prompt replay, subagents at scale, and browser control. Reproduce with `ROUNDS=5 benchmarks/headtohead/run.sh`.

<p align="center"><img src="shared/screenshots/muhasaba.png" alt="The Quality page: how Auto decides, and the practice stream that collects checked answers" width="760"><br><sub><b>Quality.</b> How Auto decides, how well it predicts its own mistakes, and the practice it does while nobody is using the app.</sub></p>
