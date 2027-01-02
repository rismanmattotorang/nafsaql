# The four agent harness features that 0.4.0 left off, measured on real models

Features: `miss_hint` (FR-478), `prune_ladder` (FR-473), `cycle_guard` (FR-477), `plan` (FR-472), all in `[harness.ext]`.
Script: `scripts/harness_ext_ab.py`; tasks: `scripts/harness_ext_tasks.py` and the 18 short ones of `scripts/harness_ab.py`.

## The rule, written before the full runs

Each feature is compared with the production configuration on the same tasks and the same seeds. It is recommended **on**
only if all of these hold:

1. It acted in at least 10 runs.
2. It did not solve fewer tasks than the configuration without it.
3. It solved more tasks, or ended with a better score in more runs than a worse one, with p < 0.05 on a two-sided sign
   test; or the results are equal and it needed at least 10 % fewer written tokens.

Otherwise it stays **off**, and the result says whether it did harm, did nothing, or acted too seldom to tell.
