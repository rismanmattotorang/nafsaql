# Phase 47 retrieval measurements

Intel i3-8100, 4 cores, shared machine under heavy load. Read proportions, not absolute times. Specification and
tables: `docs/spec/rag_sota_upgrade_spec.md`.

| File | What | Made by |
|---|---|---|
| `vscan_synthetic.json` | scan speed and recall at 2,250, 10,000 and 100,000 synthetic vectors | `cargo run --release -p nafs-kb --example vscan_bench` |
| `eval_zvazrb.json`, `eval_pir9.json` | rank of the answering passage per question and variant, two bases | `cargo run --release -p nafs-kb --example kb_p47` |
| `fit_*.json` | leave-one-set-out and transfer for each search step | `scripts/kb_p47_fit.py` |

`fit_proximity_zvazrb.json` and `fit_proximity.json` are the same fit, the second including the transfer base.
