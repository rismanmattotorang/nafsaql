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

## State: paused on 2 January 2027, partial, no conclusion yet

`runs.jsonl` holds the finished runs of the quick model (Qwen3-1.7B) on the first modules. They are too few to decide
any default. Nothing has been run yet on the default setup (quick model first, then Qwen3-4B-Thinking).

Machine: a 4-core cloud virtual machine (Xeon, 2.1 GHz), 4 runs at once; not comparable in time with the reference
machine. Engine server: built from PR 22 at `0c54b77` (AVX-512, 3 threads, `--prefix-cache-mb 4000`), because it read prompts
faster here; gateway and harness: `main` at `64461a1`.

To resume: download the models, build `nafs-gateway` from this branch and `nafs-smiley-server` from PR 22, start both
engines, then run the same command; finished runs are skipped.

    python3 -I scripts/harness_ext_ab.py run --model system1 --workers 4
    python3 -I scripts/harness_ext_ab.py run --model system2 --workers 4 --limit 12
    python3 -I scripts/harness_ext_ab.py report --summary benchmarks/harness_ext/summary.json

Seen so far, outside the four features: the quick model often sends a patch that changes nothing, and the harness answers
"Success. Updated the following files" before it says that the files are identical.
