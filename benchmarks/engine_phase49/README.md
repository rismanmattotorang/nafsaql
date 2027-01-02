# Phase 49: the engine measured on a cloud machine

Machine: a cloud virtual machine, 4 cores of an Intel Xeon with AVX-512 VNNI, Linux. Nothing else was running. Model: Qwen3-1.7B Q4_K_M unless named.
**These are not figures of the reference machine** (the four-core Intel Mac, AVX2), so NFR-E01 and NFR-E02 stay open there.

| File | Question | Result |
|---|---|---|
| `before_cloud.json` | this engine against the one on `main` (`01f5096`), time for a token, without guessing ahead | reading 0.794 and 0.8324; writing alone 0.9967; four at once 0.9987. Within the 2 % of NFR-E01 |
| `constraint_cloud.json` | holding a reply to a pattern, time for a token | 1.00, same replies (limit 1.05) |
| `restart_cloud.json` | next turn after a restart, saved conversation against reading again | 0.14, 0.05 and 0.02 of the time at 285, 835 and 2,435 tokens. Made before the fix below, which does not change how prompts are read |
| `speculation_s1_cloud.json` | guessing ahead on against off, quick model | code 1.78, extraction 1.26, answers from passages 1.15, new text 1.05 times as fast; 36 of 36 replies the same |
| `speculation_s2_cloud.json` | the same, Qwen3-4B-Thinking, its reasoning text | 1.04, 1.19, 1.15, 1.01; 22 of 22 the same |

**Found and fixed:**

- With the AVX-512 tier, writing alone took 1.8 times as long as on `main` (63 against 35 ms a token), because single rows
  used the wider kernels. They keep the AVX2 kernels now.
- With four users writing took 5 % longer (2 % alone). The arithmetic was the same; the loop around it became slower when the
  code for packed prompts was added inside it. That code is a function of its own now.

**Known, older than this phase:** when a reply reaches its thinking budget, the reported tokens per second count all tokens
but only the time after the thinking, so they are too high. That is why the careful model was measured without a budget.

Made with `scripts/engine_limits.py` and `scripts/spec_ab_phase44.py`. `constraint_cloud.json` and `restart_cloud.json` were
made before the second fix (and `restart_cloud.json` before both).
