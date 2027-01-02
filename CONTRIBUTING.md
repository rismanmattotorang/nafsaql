# Contributing to Nafs-Aql

This file is the starting point for developing Nafs-Aql. The product description is in the [README](README.md); the
detail is in [docs/index.md](docs/index.md).

## 1. Set up

| You need | Version | Why |
|---|---|---|
| Rust | 1.96 or later (`rust-version` in `rust/Cargo.toml`) | the main workspace |
| Rust 1.100 | pinned in `desktop/rust-toolchain.toml` | the desktop app is a separate workspace |
| Python | 3.11 or later | scripts use `tomllib`; the CI artefact job uses 3.12 |
| Node.js | any current LTS | `node --check` on the front end and `scripts/render_test.mjs` |
| Disk | about 4 GB | models, built binaries |

```bash
git clone https://github.com/rismanmattotorang/nafsaql.git && cd nafsaql
make models     # download the model weights (see config/models.manifest.json for hashes)
make build      # cargo build --release in rust/
make up         # start the stack; open http://127.0.0.1:8080; `make down` stops it
```

The llama.cpp backend needs a local build under `third_party/`. The recipe is in
[third_party/README.md](third_party/README.md). `third_party/`, `models/`, `run/`, `logs/` and `data/runtime/`
are not in version control.

## 2. Where things are

| Path | What is there |
|---|---|
| `rust/crates/` | the workspace (17 crates). `nafs-gateway` serves the HTTP API, `nafs-core` holds the model roles, `nafs-verify` the exact checkers, `nafs-kb` the knowledge base, `nafs-web` the browser UI, `nafs-tui` the terminal client, `nafs-mcp` the MCP server, `smiley-core` the inference engine |
| `desktop/` | the desktop app (`nafs-desktop`), its own Cargo workspace |
| `api/` | OpenAPI description and JSON schemas of the API |
| `config/` | the sample and shipped TOML configurations and the model manifest |
| `scripts/` | serving scripts (`serve_*.sh`), model fetching, studies, and the checks that CI runs |
| `training/` | Tazkiya distillation. The runbook is [training/RUNBOOK.md](training/RUNBOOK.md) |
| `benchmarks/` | stored results. Every performance figure in the docs points here |
| `site/`, `learn/` | the public website and the Learn course |
| `docs/` | specifications, decisions (`docs/decisions/`), research notes, release notes, status |
| `ASSUMPTIONS.md` | the assumptions log. Record a judgement call here |

## 3. Checks before you open a pull request

Run these from the repository root:

```bash
make test                                    # cargo test --workspace --release, then the training unit tests
cd rust && cargo fmt --all -- --check        # formatting
cd rust && cargo clippy --workspace --release --locked -- -D warnings
```

CI (`.github/workflows/ci.yml`) runs the Rust checks on Ubuntu and macOS, `cargo-deny` on the dependency tree, and
the artefact checks: OpenAPI and schema validation, the configuration schema, the website and Learn checks, the
renderer test and the table generator. It does not run the Python training tests, so run `make test` yourself.

Model-dependent checks need a running stack and are not run in CI:

```bash
make up && make acceptance   # MVP acceptance against the running stack
make contract                # the API contract, including the live checks
```

## 4. Conventions

- **Judgement calls.** Put each one in `ASSUMPTIONS.md`, with its impact if wrong. A decision that changes the design
  gets the next free number in `docs/decisions/` (the last is `010`).
- **Performance claims.** Compare A and B in interleaved runs, not one after the other, and store the result under
  `benchmarks/`. Label every result with the machine it ran on. The reference machine is a shared 4-core Intel i3:
  check `uptime` first, and do not stop processes you did not start.
- **Status.** Progress goes in `docs/status/PROGRESS.md`; the roadmap status is `docs/roadmap/STATUS.md`. Items that
  need a person are listed in `docs/status/HUMAN-NEEDED.md`.
- **Versions.** The workspace version is in `rust/Cargo.toml`; release notes live in `docs/release/`.
- **Generated files.** `scripts/gen_tables.py`, `scripts/gen_config_schema.py` and
  `scripts/build_item_set.py` regenerate their outputs. Change the generator, then run it.

## 5. Licence

Apache-2.0 (see [LICENSE](LICENSE) and [NOTICE](NOTICE)). By contributing you agree that your change is released
under the same licence.
