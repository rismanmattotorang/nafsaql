# Phase 49: a faster, more accurate, more portable CPU engine for both systems

Revised from the owner's request of 2027-01-01. The original named the two reference projects, the goal and the closing
tasks. This version adds what the code does today, a "done when" check for each step, and rules for honest measurement.

## Where the code stands (read on 2027-01-01, 0.4.0)

- `smiley-core` (default engine) has fast paths for **x86 AVX2 only**. On Apple Silicon and ARM Linux it runs the scalar
  code while reporting "neon". It does not use AVX-VNNI or AVX-512.
- The Smiley server refuses `grammar` and has **no constrained decoding**. Knowledge-graph extraction and rubric
  grading send a JSON schema to the engine, so on the default engine a valid reply depends on the model alone.
- Speculation from repeated text exists, and is off: a single shared-machine run measured x1.29 on copy-heavy prompts,
  with no protection on text where it does not pay.
- The prefix store lives in memory. After a restart, every conversation and system prompt is read again.
- Threads and other speed settings are fixed by a script written for one Mac.
- There is no way to ask a model a yes/no or multiple-choice question without generating and parsing text.

## Goal

Make Nafs-Aql the best engine available for its own job: two cooperating models (System 1 and System 2) with an
ontology-governed knowledge graph and cited retrieval, **on a CPU**. Take the best ideas from
[Strata](https://github.com/Niko1221/Strata) (MIT) and
[LiteRT-LM](https://github.com/google-ai-edge/LiteRT-LM) (Apache-2.0), and no others.

"State of the art" and "superior" are goals, not wording. Each is claimed only for a measured case, and the cases where
Nafs-Aql is behind are published beside it.

## Ground rules

1. **CPU first.** A GPU-only idea is recorded and skipped.
2. **Same answers, or a measured reason.** A speed change must give the same tokens, or show its accuracy on the
   existing question sets.
3. **Measure, then claim.** Before and after run interleaved, on the same machine and load, with the load recorded. A
   feature with no gain stays off and is written down.
4. **Hardware nobody here owns is tested in CI** (ARM runners), and a speed is quoted only for a machine it ran on.
5. **Web and Desktop together**, over one API.
6. **Licences.** Ideas are re-implemented. Any copied code goes in `NOTICE`. Clones stay in `vendors/`, outside git.
7. **Two phases at once.** Knowledge packs (0.5.0) is being built by another thread. This work is the release after it,
   and never touches that thread's files, processes or unreleased changes.

## Steps

1. **Research.** Record both revisions. Read the source, not just the READMEs. For each mechanism: what it does, its
   file, whether Nafs-Aql has it, and adopt / adapt / skip with the reason.
   *Done when* each adopted idea names a reference file and a requirement.
2. **Gaps.** Compare the three projects on speed, accuracy and hardware. Run LiteRT-LM on this machine with a model as
   close as possible to ours. Strata needs a graphics card, so compare its design and say that it was not run.
3. **Specification and roadmap.** Extend `SPECS.md`: requirements with identifiers, algorithms, API, limits, failure
   behaviour, test plan, phases.
4. **Engine**, in this order, each phase committed when its tests pass:
   a. ARM (NEON, dot-product) and x86 (AVX-VNNI, AVX-512 VNNI) kernels, chosen at start and checked against the scalar
      code;
   b. constrained decoding: JSON schema, choice and pattern, which still allows a reasoning span first;
   c. speculation that switches itself off when its measured cost per token exceeds plain decoding;
   d. decisions: typed yes/no, choice and score questions answered from one pass with probabilities, used by routing,
      passage reranking and support checks where the measurements favour it;
   e. conversations kept on disk, so a restart does not read them again;
   f. calibration: measure this computer's best settings and keep a change only when it is clearly faster.
5. **Retrieval.** Use (b) and (d) in graph extraction, reranking and citation checks. Compare accuracy with today's.
6. **Web and Desktop.** Speed page with the detected hardware, calibration, speculation, saved conversations and the
   decision tool. The side-by-side tour passes on both.
7. **Sweep and review.** All tests, live end-to-end run on the real models, security suite, code review and refactoring
   of the change, and knowledge packs at scale (search time and memory as a pack grows).
8. **Publish.** Technical paper with the new methods and results, including negative ones; README, website,
   screenshots, release notes; Mac and Linux installers checked by installing them; push to `main`; tag and GitHub
   release for Web and Desktop; CI green.
