# Code verifier rates with the equivalent-mutant filter (A-030)

Measured on 2 January 2027 in a cloud container (4 cores, Linux), not on the reference machine. Without the filter the
counts are the ones published before: 82 of 754 accepted with the EvalPlus tests, 58 of 540 with the original tests.

Run again, from the repository root:

```bash
cargo build --release --manifest-path rust/Cargo.toml -p nafs-eval --example verifier_rates
rust/target/release/examples/verifier_rates evalplus.json 400 mbpp_plus,humaneval_plus
rust/target/release/examples/verifier_rates original_tests.json 210 mbpp,humaneval
```

Excluded means that no generated input separated the mutant from the reference, which is not a proof. Every excluded
mutant with changed code was read by hand. Two EvalPlus ones are really wrong, so the filtered phi is slightly too low:

- `mbpp_plus-129` `false_to_true`: accepts a square whose anti-diagonal alone is off
- `mbpp_plus-123` `plus_to_minus`: misses an amicable number equal to the limit or one below it

## Left to do

- state phi with those two counted as wrong, next to the filtered figure
- update A-030 in `ASSUMPTIONS.md`, the verifier table and "Known issues" in `docs/roadmap/STATUS.md`, and the table in
  `docs/features_and_results.md`; the 0.01 target is not shown to be met
- run the whole Rust test suite and lint, open the pull request, and merge after PR 24 and PR 30
