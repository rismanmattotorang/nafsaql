<div align="center">

# Nafs-Aql

### Fast when it can. Careful when it must.

A private AI assistant that runs on **four CPU cores**, answers from **your own documents**,<br>
and **tells you when it is not sure**.

[![CI](https://github.com/rismanmattotorang/nafsaql/actions/workflows/ci.yml/badge.svg)](https://github.com/rismanmattotorang/nafsaql/actions/workflows/ci.yml)
[![Version](https://img.shields.io/badge/version-0.5.0-0f766e.svg)](docs/release/RELEASE-0.5.0.md)
[![Runs on CPU](https://img.shields.io/badge/runs%20on-CPU-teal.svg)](docs/features_and_results.md)
[![Rust](https://img.shields.io/badge/built%20with-Rust-b7410e.svg)](rust/)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

[**Website**](https://rismanmattotorang.github.io/nafsaql/) &nbsp;·&nbsp;
[**Quick start**](#quick-start) &nbsp;·&nbsp;
[**Product tour**](docs/product_tour.md) &nbsp;·&nbsp;
[**Paper**](docs/report/nafs_aql_report.pdf) &nbsp;·&nbsp;
[**Docs**](docs/index.md)

<img src="docs/shared/screenshots/chat.png" alt="Nafs-Aql answering a question and showing how the answer was checked" width="880">

</div>

<br>

<table align="center">
<tr>
<td align="center" width="25%"><h2>36%</h2><sub>of the cost of always reasoning,<br>at the same accuracy on hard questions</sub></td>
<td align="center" width="25%"><h2>18 / 20</h2><sub>held-out questions answered<br>with your documents, 2 / 20 without</sub></td>
<td align="center" width="25%"><h2>0.7 s</h2><sub>to the first word of a later turn<br>in a quick chat, was 4.3 s</sub></td>
<td align="center" width="25%"><h2>0 GPUs</h2><sub>no API key, and nothing<br>leaves your machine</sub></td>
</tr>
</table>

## Why

Small models are fast and wrong too often. Large models are careful and need a GPU or someone else's servers.
Neither tells you which of its answers to trust. **Nafs-Aql runs both, locally, and makes each answer earn its label.**

| **Checked, not guessed** | **Your documents, cited** | **Yours alone** |
|---|---|---|
| Maths, code and structured data are verified by a checker, not by the model. Every answer says *Checked*, *Cross-checked* or *Not checked*. | Every claim points at the passage that states it, and sentences the passages do not support are flagged. | Runs on a four-core computer. Chats, files and memory stay on it, and you can read and delete what it remembers. |

## How an answer is earned

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/shared/diagrams/answer-dark.svg">
  <img alt="A small model drafts every question; a checker and a gate decide whether the reasoning model is worth the wait; the answer is labelled, or the assistant says it is not sure." src="docs/shared/diagrams/answer-light.svg" width="100%">
</picture>

The gate escalates only when the error it expects to save is worth the waiting time. Where a checker exists its
verdict is final; agreement between samples is a hint, never proof.

## What you get

| Capability | What it does |
|---|---|
| **Chat that shows its work** | Quick, thorough or automatic. Tables, formulas, diagrams and charts drawn as you read; save in nine formats. |
| **Knowledge packs** | Paste a web address or drop files (PDF, Word, PowerPoint, Excel, CSV, LaTeX, e-books, notes). Pages are read on your computer, kept up to date, and mapped by what they talk about. |
| **Memory you control** | Remembered across chats as files you can edit and undo, with a personal rule for when to use them. |
| **Code that passed its tests** | Describe a Python function and its tests; it is written and run in a sandbox with no network. |
| **Fast second time** | Both models read ahead while you read; a solved maths method is kept as code and reruns in 0.1 s. |
| **Use it anywhere** | Web app, native macOS and Windows app, terminal client, and an MCP server for other agents. Shared rooms. |
| **Two engines** | Smiley Core by ParagonCorp (default) or Peregrine by [RantAI](https://rantai.dev), chosen per model. |
| **Learn how it works** | 75 lessons in 11 tracks, with figures you can step through, exercises and quizzes. |

[The full product tour](docs/product_tour.md) explains each one, with its measurements.

## See it

<table>
<tr>
<td width="50%"><img src="docs/shared/screenshots/knowledge_chat.png" alt="A chat answer with numbered sources"><br><sub><b>Answers with sources.</b> Click a number to read the passage.</sub></td>
<td width="50%"><img src="docs/shared/screenshots/knowledge_graph.png" alt="The map of a set of documents"><br><sub><b>A map of your documents.</b> Each relation keeps the sentence that states it.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/shared/screenshots/desktop_chat.png" alt="The desktop app showing a checked answer"><br><sub><b>Native desktop app.</b> The same features as the Web app, tested side by side.</sub></td>
<td width="50%"><img src="docs/shared/screenshots/files_memory.png" alt="Memory files and their change log"><br><sub><b>Memory you can edit.</b> Every change has a reason and can be undone.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/shared/screenshots/pack_preview.png" alt="A web page looked at before it is added to a knowledge pack"><br><sub><b>Paste a web address.</b> See what the page is and choose how much of it to read.</sub></td>
<td width="50%"><img src="docs/shared/screenshots/pack_study.png" alt="Key terms, an outline and questions written from a source"><br><sub><b>Study a source.</b> Every answer quotes the text word for word.</sub></td>
</tr>
</table>

<details>
<summary><b>More screens</b>: library, files, code, charts, settings, lessons</summary>
<br>
<table>
<tr>
<td width="33%"><img src="docs/shared/screenshots/knowledge.png" alt="The Knowledge page"><br><sub>Knowledge packs</sub></td>
<td width="33%"><img src="docs/shared/screenshots/files.png" alt="A document overview on the Files page"><br><sub>Files</sub></td>
<td width="33%"><img src="docs/shared/screenshots/files_search.png" alt="Search across documents, memory and skills"><br><sub>Search everything</sub></td>
</tr>
<tr>
<td><img src="docs/shared/screenshots/rich_answer.png" alt="An answer with a table, flowchart and formulas"><br><sub>Rich answers (<a href="docs/shared/screenshots/rich_answer_dark.png">dark</a>)</sub></td>
<td><img src="docs/shared/screenshots/charts.png" alt="Charts in an answer"><br><sub>Charts (<a href="docs/shared/screenshots/charts_dark.png">dark</a>)</sub></td>
<td><img src="docs/shared/screenshots/code.png" alt="The Code page"><br><sub>Code</sub></td>
</tr>
<tr>
<td><img src="docs/shared/screenshots/attach.png" alt="A CSV file attached to a question"><br><sub>A file beside one question</sub></td>
<td><img src="docs/shared/screenshots/save_as.png" alt="The Save as dialog"><br><sub>Save as</sub></td>
<td><img src="docs/shared/screenshots/palette.png" alt="The command palette"><br><sub>Command palette</sub></td>
</tr>
<tr>
<td><img src="docs/shared/screenshots/welcome.png" alt="A new chat"><br><sub>A clear start</sub></td>
<td><img src="docs/shared/screenshots/settings.png" alt="Settings"><br><sub>Settings</sub></td>
<td><img src="docs/shared/screenshots/settings_speed.png" alt="Speed settings"><br><sub>Speed settings</sub></td>
</tr>
<tr>
<td><img src="docs/shared/screenshots/web_models.png" alt="Choosing models"><br><sub>Models from Hugging Face</sub></td>
<td><img src="docs/shared/screenshots/desktop_learn.png" alt="A lesson in the desktop app"><br><sub>Learn</sub></td>
<td><img src="docs/shared/screenshots/desktop_learn_layout.png" alt="A lesson's takeaways and problems"><br><sub>Takeaways and problems</sub></td>
</tr>
</table>
</details>

## Quick start

You need Rust 1.96+, Python 3.11+ and about 4 GB of disk.

```bash
git clone https://github.com/rismanmattotorang/nafsaql.git && cd nafsaql
make models   # download the models
make up       # start everything; `make down` stops it
```

Then open **http://127.0.0.1:8080**.

| Also | How |
|---|---|
| Desktop app | `cd desktop && cargo run --release` (Rust 1.100), or an installer for macOS (Apple silicon or Intel), Linux or Windows from [releases](https://github.com/rismanmattotorang/nafsaql/releases) ([first start](docs/release/RELEASE-0.4.0.md#install)) |
| Terminal client | `cargo build --release -p nafs-tui` in `rust/`, then `nafs` or `nafs ask "What is 17 * 23?"` ([guide](docs/operations/tui.md)) |
| MCP server | `cargo build --release -p nafs-mcp` in `rust/`, then, from there, `claude mcp add nafs-aql -- "$PWD/target/release/nafs-mcp" --stdio` ([guide](docs/operations/mcp.md)) |
| Other ways to serve | [Serving and operations](docs/serving_and_operations.md) |

## Architecture

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/shared/diagrams/architecture-dark.svg">
  <img alt="Web, desktop, terminal and MCP clients talk to one local gateway, which runs two models, exact checkers, a knowledge base and memory." src="docs/shared/diagrams/architecture-light.svg" width="100%">
</picture>

## From your files to a cited answer

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/shared/diagrams/documents-dark.svg">
  <img alt="Files are read by layout into passages, searched by words and meaning, answered with citations, and checked for support." src="docs/shared/diagrams/documents-light.svg" width="100%">
</picture>

PDF layout reading finds 166 of 173 section titles (11 before). Searching by sentence puts the right passage first
for 88% of quoted questions (77% before). [How search works](docs/product_tour.md#ask-your-documents).

## Proof

Measured on one shared 4-core Intel i3-8100; every figure comes from a stored run in [`benchmarks/`](benchmarks/).

| What | Result |
|---|---|
| Cost against always reasoning, same accuracy on hard questions | **36%** |
| Search 847 passages by words and meaning | **0.15 s** |
| Invented answers flagged by the check against passages | **38 of 44** (and 1 of 42 right ones) |
| A maths problem asked again with new numbers | **0.1 s**, 24 of 24 right, no model |
| Requests that get the right memory notes, own rules against one rule | **41.5% → 100%** |
| Small Python functions passing tests on the first step | **12 of 12** |

[All measurements](docs/product_tour.md#proof) · [What was built and how it compares](docs/features_and_results.md)

## Status

A research preview, built in the open, running end to end on a CPU today. Version **0.5.0**
([notes](docs/release/RELEASE-0.5.0.md)) · [status](docs/roadmap/STATUS.md)

- **Open:** a question worded differently from the document finds its passage in the first eight only a quarter of
  the time.
- **Needs a faster machine:** the release-scale evaluation, the first distillation cycle and the memory-token
  pre-training.
- **Did not work, and published:** speculative decoding with a second model, 1-bit weights and [more](docs/product_tour.md#status).

**Who it is for:** people whose documents cannot leave the building and who need to know which answers were checked.
The website sets out [sixteen use cases](https://rismanmattotorang.github.io/nafsaql/use-cases.html); no deployment
is claimed for any of them.

## Documentation

| Start here | Go deeper | Operate |
|---|---|---|
| [User guide](docs/user_guide.md) | [Paper](docs/report/nafs_aql_report.pdf) | [Serving](docs/serving_and_operations.md) |
| [Product tour](docs/product_tour.md) | [Features and results](docs/features_and_results.md) | [Runbook](docs/operations/operator_runbook.md) |
| [Website](https://rismanmattotorang.github.io/nafsaql/) | [All specifications and research](docs/index.md) | [API reference](docs/api/api_reference.md) |

## Contributing

Start with [CONTRIBUTING.md](CONTRIBUTING.md): set-up, layout and checks. Issues and pull requests are welcome. Run `make test`, keep `cargo fmt` and `cargo clippy -D warnings` clean, back a
performance claim with an interleaved comparison, and record a judgement call in `ASSUMPTIONS.md`.

<details>
<summary><b>Cite</b></summary>

```bibtex
@techreport{nafsaql2026,
  title       = {Nafs-Aql: A Verifier-Gated Dual-Process Architecture on Small Qwen Models for CPU-Only Deployment},
  author      = {{Dirac R\&D Team}},
  institution = {Dirac},
  year        = {2026},
  url         = {https://github.com/rismanmattotorang/nafsaql}
}
```

</details>

<details>
<summary><b>Credits</b></summary>

- **Smiley Core**, the default inference engine, is ParagonCorp's Rust CPU engine, built into this repository (`rust/crates/smiley-core`).
- **Peregrine**, the second engine, is [RantAI](https://rantai.dev)'s CPU engine ([RantAI-dev/peregrine](https://github.com/RantAI-dev/peregrine), Apache-2.0), built from `third_party/peregrine`.
- **Ontology Anything** ([gogoymh/ontology-anything](https://github.com/gogoymh/ontology-anything), Apache-2.0): its evidence checks are adapted in `rust/crates/nafs-kb/src/ground.rs`, and its domain benchmark is in `benchmarks/ontology_phase41/`.
- Qwen3 models by the Qwen team; llama.cpp, vLLM, SurrealDB and the other components listed in [NOTICE](NOTICE).

</details>

---

<div align="center">

**A product of [Dirac.id](https://dirac.id)**, an Indonesian deep-tech startup focused on quantum computing.<br>
Built by the Dirac R&D Team · Engines: Smiley Core by ParagonCorp and Peregrine by [RantAI](https://rantai.dev)

[Apache License 2.0](LICENSE). Model weights, Peregrine, llama.cpp, vLLM and the evaluation datasets keep their own licences; see [NOTICE](NOTICE).

</div>
