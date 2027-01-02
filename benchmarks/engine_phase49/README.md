# Phase 49: the engine measured on a cloud machine

Machine: a cloud virtual machine, 4 cores of an Intel Xeon with AVX-512 VNNI, Linux. Nothing else was running. Model: Qwen3-1.7B Q4_K_M.
**These are not figures of the reference machine** (the four-core Intel Mac, AVX2), so NFR-E01 and NFR-E02 stay open there.

| File | Question | Result |
|---|---|---|
| `before_cloud.json` | this engine against the one on `main` (`01f5096`), time for a token | reading 0.72 and 0.76; writing alone 1.02; four at once 1.05. **Above the 2 % limit of NFR-E01** |
| `constraint_cloud.json` | holding a reply to a pattern, time for a token | 1.00, same replies (limit 1.05) |
| `restart_cloud.json` | next turn after a restart, saved conversation against reading again | 0.14, 0.05 and 0.02 of the time at 285, 835 and 2,435 tokens. Made before the fix below, which does not change how prompts are read |
| `speculation_s1_cloud.json` | guessing ahead on against off | see the file's `summary`; all replies the same |

**Found and fixed:** with the AVX-512 tier, writing alone took 1.8 times as long as on `main` (63 against 35 ms a token), because
single rows used the wider kernels. They keep the AVX2 kernels now.

**Still open:** the remaining 5 % with four at once. It is real: the same binary against itself gave 1.00, and with the two
binaries swapped the old one was again 5 % faster (and 2 % alone). The cause is not known. Next: compare `examples/kbench` of both
builds at one and four activations, then look at what `serve.rs` does for each step.

Made with `scripts/engine_limits.py` and `scripts/spec_ab_phase44.py`.
