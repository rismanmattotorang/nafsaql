# Decision 036: GPU scale-out and Memorilla pre-training are out of scope

Date 2027-01-02. Status: **decided by the owner.** Reason: Nafs-Aql is designed to serve on a CPU only.

| Dropped | Where it was listed | What it means |
|---|---|---|
| GPU scale-out (P5-T03): a vLLM CUDA profile with both models on the card | roadmap Phase 5, a "Could" item | not built and not planned. The roadmap already allowed dropping it without affecting the release |
| Memorilla pre-training, Stages 1 and 2 | `docs/roadmap/machine_bound_plan.md` section 3, FR-K43 | not run. It needs a GPU: the recipe estimates 4 to 10 years on the reference CPU |

## What stays as it is

- No code is removed, and no gate or threshold changes. Neither item was needed for a gate.
- The recipe in `training/memorilla/GPU_RECIPE.md` stays as a reference, so FR-K43 remains delivered.
- The `memory` and `hybrid` modes stay experimental and off by default. Without a pre-trained module they showed no benefit
  (`docs/roadmap/machine_bound_plan.md`, section 3), and no such benefit is claimed.
- NFR-007 stays as restated in decision 002: 2 sessions. Its remark that 4 sessions are a target for a GPU profile no longer
  describes planned work.
- Training the first adapter (gate G3) is a separate question, with its own decision (035).
