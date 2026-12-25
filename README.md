<div align="center">

# Nafs-Aql

### Fast when it can. Careful when it must.

**An AI assistant that runs on four CPU cores, answers from your own documents, and tells you when it is not sure.**

**A product of [Dirac.id](https://dirac.id)**, built by the Dirac R&D Team.
Runs on two CPU inference engines: **Smiley Core** by ParagonCorp and **Peregrine** by [RantAI](https://rantai.dev).

[![CI](https://github.com/rismanmattotorang/nafsaql/actions/workflows/ci.yml/badge.svg)](https://github.com/rismanmattotorang/nafsaql/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Runs on CPU](https://img.shields.io/badge/runs%20on-CPU-teal.svg)](docs/features_and_results.md)
[![Rust](https://img.shields.io/badge/built%20with-Rust-b7410e.svg)](rust/)
[![Release](https://img.shields.io/badge/release-0.4.0-0f766e.svg)](docs/release/RELEASE-0.4.0.md)

[**Website**](https://rismanmattotorang.github.io/nafsaql/) · [Quick start](#quick-start) · [Desktop app](#new-in-030-a-desktop-app-and-a-course) · [The product](#the-product) · [Proof](#proof) · [How it works](#how-it-works) · [Use cases](#who-it-is-for) · [Paper](docs/report/nafs_aql_report.pdf) · [Docs](docs/index.md)

<br>

<img src="docs/shared/screenshots/chat.png" alt="Nafs-Aql answering a question and showing how the answer was checked" width="920">

</div>

---

## The problem

Small models are fast and wrong too often. Large models are careful and need a GPU or someone else's servers.
Neither tells you which of its answers to trust.

## The product

**01 — Checked, or "Not sure".** A small model answers at once. A reasoning model steps in only when the question is worth the wait. Where an answer can be checked (maths, code against tests, data against a schema), a checker decides, not the model. Every answer is labelled *Checked*, *Cross-checked* or *Not checked*.

**02 — Your documents, with sources.** Drop in PDF, Word, PowerPoint, Excel, CSV, LaTeX, web pages or notes, into a library or beside one question. Ask in plain language. Every claim points at the passage that states it, the answer says which of its sentences are *not* in those passages, and a map shows what your documents talk about.

**03 — It remembers, and shows what it remembers.** Tell it something in one chat and ask in another. What you say about yourself ("call me …", "I prefer …", "my manager is …", "remember that …") becomes a memory file you can read, edit and delete, every change is logged and can be undone, and your preferences apply to every answer. Private chats and rooms are never remembered. And it learns *when* to use its memory: one rule for everyone ("look when the question says *my*") misses "any ideas for dinner tonight?" from someone who said they are vegetarian, and reads old notes for "explain how my laptop battery works". While the machine is idle, the assistant writes a small rule program for you from your own words: when your earlier chats are read and with which words, which notes stay out because you changed your mind or asked to forget them, and a one-line reminder of your likes and limits for a request they bear on. It calls no model, runs in a third of a millisecond, and you can read it, try a question against it and delete it under Memory. After HyperHarness (Notre Dame, UC Santa Barbara and Microsoft); [how it works](docs/research/hyperharness_assessment.md).

**04 — Everything in one place.** Documents, memories, skills and saved chats live in one tree with an address for each (`nafs://…`). Every folder and document has a one-line summary and an overview made without a model, a search can stay inside one folder, and a library can be compiled into a wiki, a map of its terms or a report.

**05 — Both models are ready when you ask.** While you read an answer, the models read the conversation, so the next answer starts sooner: 0.7 s instead of 4.3 s to the first word of a quick answer, 2.4 s instead of 18.6 s for a reasoned one, and about 2 s instead of 37 s when the careful model takes over a chat the quick one was answering. Sending a message stops the reading at once; Settings → Speed turns it off.

**06 — Answers you can use.** Tables sort and export, code has line numbers and a save button, charts, diagrams and formulas save as pictures, and an answer or a whole chat is saved as Word, PDF, PowerPoint, Excel, CSV, LaTeX, a web page, Markdown or plain text, made on your machine. Ask again in place, or edit an earlier question and send it again.

**07 — Code that passed its tests.** Describe a small Python function and the tests it must pass. It is written, run in a sandbox with no network, and shown step by step; the run ends when the tests pass, and you can stop it.

**08 — Worked out once, reused.** When the careful model works a maths problem out, its working is turned into a small program while the machine is idle. The same problem asked again with other numbers is answered by running that program in about a tenth of a second, with no model; in other words, after the quick model checks it is the same question. A stored method answers only after it has agreed with the models on real questions, and you can read, stop or delete every one. After NVIDIA's CPU-ARC; [how it works](docs/research/reasoning_cache.md).

**09 — Two engines, your choice.** The quick and the reasoning model each run on the engine you pick: Smiley Core (ParagonCorp, the default) or Peregrine (RantAI), and the Speed page compares them on the same questions, taking turns.

**10 — On the Web or on your desktop.** A native app for macOS and Windows, drawn by GPUI, with the same features as the Web app, tested side by side. Your chats, documents and progress live in the gateway, so either app picks up where the other left off.

**11 — Learn how it works.** Seventy-five lessons in eleven tracks, from a dot product to the gate that decides when the careful model is worth the wait, with 101 figures you can step through, exercises and a quiz in each lesson.

**12 — Four CPU cores.** No GPU. No API key. Nothing leaves your machine.

## Proof

Measured on one shared 4-core Intel i3-8100. Every figure comes from a stored run in [`benchmarks/`](benchmarks/).

| | |
|---|---|
| **36 %** | of the cost of always reasoning, at the same accuracy on hard questions |
| **0.15 s** | to search 847 passages by words and meaning together; the search itself takes 0.2 ms, the rest is reading the question |
| **18 of 20** | held-out questions answered with passages, against 2 of 20 without |
| **38 of 44** | answers made up without reading are flagged by the check against the passages; it flags 1 of 42 right ones, and it cannot catch a wrong number taken from the right passage |
| **+23 %** | faster reading of a prompt, by reading with all four cores and writing with three; an answer from documents arrives 16 % sooner |
| **10×** | as often does a follow-up question ("and how fast is it?") find its passage first, when it is read with the question before it |
| **14 of 14** | live checks of the memory pass: a fact is found from another chat by its words or its meaning, and is gone when you forget it |
| **0.7 s** | to the first word of a later turn in a quick conversation, where it was 4.3 s; 2.4 s where it was 18.6 s when the reasoning model answers (median of 9 and of 6 turns) |
| **0.1 s** | to answer a maths problem asked again with other numbers, from working kept as code (24 of 24 right, no model); 20.8 s on the usual path and 85.5 s from the reasoning model. Near-miss questions such as an area asked where a perimeter was kept: 0 of 14 answered |
| **41.5 → 100 %** | of requests get the right notes from memory, and nothing they must not hold, with each person's own rules instead of one rule for everyone (40 held-out practice users, 400 requests; 13.5 → 40 % when requests use words the history never did) |
| **12 of 12** | small Python functions pass their tests on the code agent's first step, where 1 of 12 did before a change to its instructions (median 7.9 s a step) |

The rest, including what did not work, is in [features and measured results](docs/features_and_results.md).

## Quick start

You need Rust 1.96+, Python 3.10+ and about 4 GB of disk.

```bash
git clone https://github.com/rismanmattotorang/nafsaql.git && cd nafsaql
```

```bash
make models
```

```bash
make up
```

Open **http://127.0.0.1:8080**, or the desktop app: `cd desktop && cargo run --release` (Rust 1.100, which `desktop/rust-toolchain.toml` selects), or the installer for macOS (`.dmg`) or Windows from the [releases](https://github.com/rismanmattotorang/nafsaql/releases). `make down` stops everything. Other ways to serve it: [serving and operations](docs/serving_and_operations.md).

## How it works

```mermaid
flowchart LR
  Q["Your question"] --> S1["Small model<br/>answers at once"]
  S1 --> C{"Checker"}
  C -->|"passes"| A["Answer<br/>checked"]
  C -->|"fails, or the gate is unsure"| S2["Reasoning model<br/>thinks it through"]
  S2 --> C2{"Checker or judge"}
  C2 -->|"passes"| A
  C2 -->|"nothing earned acceptance"| X["Says it is not sure"]
  K[("Your documents")] -.->|"passages and graph"| S1
```

The gate escalates only when the error it expects to save is worth the waiting time. Where a checker exists its verdict is final; agreement between samples is a hint, never proof.

## New in 0.4.0: a terminal client, an MCP server, and a harder gateway

```
$ nafs                                   # the terminal client: chats, knowledge, memory, files, status
$ nafs ask "What is 17 * 23?"            # one answer, for scripts and pipes
$ claude mcp add nafs-aql -- "$PWD/rust/target/release/nafs-mcp" --stdio
```

Build both with `cargo build --release -p nafs-tui -p nafs-mcp` in `rust/`.

- **A terminal client.** Streaming answers that show which system is writing, stop and ask again, a multi-line composer, Markdown, and slash commands. [Keys and commands](docs/operations/tui.md) · [Every screen as text](docs/shared/tui/INDEX.txt)
- **An MCP server.** Claude, Codex, OpenCode and other MCP clients can ask the pair, search your documents, read the context files, check an answer or run the code agent: 23 tools over stdio or HTTP. Read-only unless you start it with `--allow-write`. [Set-up](docs/operations/mcp.md) · [Specification](docs/spec/mcp_server_spec.md)
- **The harness, after Codex CLI and OpenCode.** `AGENTS.md` as guidance, checkpoints and undo, allow/ask/deny rules, runs that can be continued, and pasted keys masked before a turn is remembered. What would change a prompt is built but off until it is measured. [What was taken and what was not](docs/research/opencode_codex_assessment.md)
- **A gateway that refuses, drains and reports.** A limit on requests in flight with `Retry-After`, a bounded shutdown, token-bucket rate limits, `/livez` and `/readyz`, and an engine that stops reading when the caller leaves. [Findings and fixes](docs/spec/nonfunctional_spec.md)
- **Retrieval.** Large vector sets are scanned on up to four threads with the same results as before (13.5 ms against 106 ms at 100,000 synthetic vectors, on a loaded machine; bases of today's size are unchanged). Themes of a base without a model, a check of the graph against its ontology, and exports that use SKOS, PROV-O and schema.org. Four new ranking steps were built and left off, because none held on questions it was not tuned on. [Numbers](docs/spec/rag_sota_upgrade_spec.md) · [Assessment](docs/research/rag_sota_assessment.md)
- **Interface fixes from an audit of each app.** 24 on the Web and 20 on the desktop. [Web](docs/research/uiux_audit_web.md) · [Desktop](docs/research/uiux_audit_desktop.md)

[Release notes](docs/release/RELEASE-0.4.0.md).

## New in 0.3.0: a desktop app, and a course

<table>
<tr>
<td width="50%"><img src="docs/shared/screenshots/desktop_chat.png" alt="The Nafs-Aql desktop app: a chat with a checked answer" width="100%"><br><sub><b>The desktop app.</b> Native, drawn by GPUI. The same chat, queue, slash commands, checks and labels as the Web app.</sub></td>
<td width="50%"><img src="docs/shared/screenshots/desktop_learn.png" alt="A Learn lesson in the desktop app with a figure that steps through a prefix cache" width="100%"><br><sub><b>Learn.</b> A lesson on the cache that keeps the careful model warm, with a figure you can step through.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/shared/screenshots/web_models.png" alt="Settings, Models: suggested reasoning models, each with the engines that can run it" width="100%"><br><sub><b>Models from Hugging Face.</b> Settings lists suggested models for the quick and the reasoning model, searches Hugging Face, downloads one with a progress bar and a checksum, and says which engine (Smiley Core or Peregrine) can run it. The same panel is in the desktop app.</sub></td>
<td width="50%"><img src="docs/shared/screenshots/desktop_learn_layout.png" alt="A lesson's takeaways box and problem set in the desktop app" width="100%"><br><sub><b>Lessons that fit their boxes.</b> Takeaways, problems and figures wrap inside their cards on both apps; a tour checks the Web page element by element.</sub></td>
</tr>
</table>

- **A desktop app on GPUI, not a webview.** The Rust UI framework of the Zed editor, drawing on the GPU (Metal on macOS, Direct3D 11 on Windows). It talks only to the gateway on your machine, and starts one if none is running. [Specification](docs/spec/desktop_gpui_spec.md) · [Why GPUI](docs/research/gpui_assessment.md).
- **OpenBot's chat ideas, on the local Semantic Duo.** One question at a time from a queue while an answer streams, slash commands and `@` for a knowledge base, files attached to one question, a check you set (a value, tests or a format), pinned and searchable chats, a command palette. Its cloud bots and provider keys were left out. [Assessment](docs/research/openbot_assessment.md).
- **The same features on both, tested.** Two tours drive the real Web and desktop apps through the same steps against a live gateway, and the results are compared side by side. [Parity matrix](docs/spec/ui_parity.md) · [Latest run](docs/research/ui_parity_run.md).
- **Learn.** 75 lessons, 78 figures of captured frames and 23 scenes drawn live, 157 glossary terms, exercises, quizzes and progress that follows you between the apps. Every scene is checked to agree between the two apps at 2,013 instants. [Course schema](docs/spec/learn_schema.md) · [After Smiley Learn](docs/research/smiley_learn_assessment.md).
- **Models from Hugging Face, in Settings.** Suggested files for the quick model (System 1) and the reasoning model (System 2), a search of Hugging Face, resumable downloads checked against the published SHA-256, and a verdict per engine read from the file's own header (which architectures and weight formats Smiley Core and Peregrine can run). Only models a processor can carry are offered; choosing one is a click and takes effect at the next start. Same panel, same routes in the Web and desktop apps. [Catalogue](config/models.catalog.json).
- **Installers** for macOS (`.dmg`) and Windows (NSIS), built by CI. [Release notes](docs/release/RELEASE-0.3.0.md).

## New: an ontology for the knowledge graph

After [Ontology Anything](https://github.com/gogoymh/ontology-anything) (Apache-2.0): the graph the quick model reads from your documents now follows the kinds of things *you* say they contain. In the Graph view, *Kinds of things* takes the kinds (supplier, product, order) and, if you like, the relations between them (*supplier ships product*), from a template or your own; Ontology Anything's schema files load as they are. A relation of a declared kind is checked for direction and turned round when the model wrote it backwards. Every fact is checked against its passage, by its quote, the sentence around it, or the sentences beside it when it says "she" or "it", and keeps its place in the text and the check that accepted it. What fails is not dropped silently: *Held back* lists it with the reason. A short name ("Okonjo") joins the full one ("Mireille Okonjo") within a document. Tables whose header names a kind are read row by row with no model. *Export* saves the graph as JSON, Turtle, JSON-LD, GraphML, Mermaid or Neo4j CSV.

It also fixes a bug: with your own kinds, an entity the model typed correctly (`ship`) was stored under a default kind or under the last one in your list. Measured on Ontology Anything's 30 documents under five schemas (contracts, medical notes, meetings, orders, papers), each arm reading the same 72 passages with the quick model:

| | Before | Same replies, new checks | **Now** |
|---|---|---|---|
| Things found with the right kind (F1) | 0.18 | 0.59 | **0.68** |
| Relations found with the right kind and direction (F1) | 0.06 | 0.07 | **0.33** |
| Facts the document does not support | 7.6 % | 3.9 % | **1.5 %** |
| Facts held back with a reason | 0 (dropped silently) | 61 | 93 |

The checks take 1.4 ms per passage, and exporting 20,000 things and 40,000 relations takes under a second in every format. The quick model still states only about a fifth of the relations a person would; a second reading of each passage is the next thing to measure. The 30 documents are short and are the only ones with a gold graph, and the prompt was revised once after reading one of them. [Assessment](docs/research/ontology_anything_assessment.md) · [Specification](docs/spec/ontology_upgrade_spec.md) · [Decision 031](docs/decisions/031-ontology-phase41.md) · [Measurements](benchmarks/ontology_phase41/).

## New: a personal harness for the memory

After HyperHarness (Tan et al., University of Notre Dame, UC Santa Barbara and Microsoft, [arXiv 2611.29062](https://arxiv.org/abs/2611.29062)): instead of one memory procedure for everyone, each person gets a small program written from their own history. It decides, for each request, whether earlier conversations are read, with which queries and how deep (`route`); which records stay out (`keep`: statements the person later reversed, things they asked to forget); and what short guidance goes to the model (`guidance`: their stated likes, limits and facts, in their own words). The program is JSON run by a fixed Rust interpreter under a step budget, with no model call on the request path. It is written in milliseconds by rule, or improved by the reasoning model while the machine is idle; either way a host check refuses it unless every word of its guidance comes from the person's history and nothing in it addresses the assistant's rules. Any deletion in the memory deletes the program, which is then written again from what remains.

The procedure that writes everyone's programs (the *generator*) was chosen once with HyperHarness's rule, a change kept only when the average over 40 practice users rises, and then frozen. On 40 held-out users whose names, tastes and wording share nothing with the practice users:

| Requests whose prompt got the right notes (%) | One rule for everyone | Own rules |
|---|---|---|
| A stated fact ("what's my dog called?") | 100 | 100 |
| The newer of two statements ("which city do I live in?") | 50 | 100 |
| A stated limit or like, for a request for a suggestion ("any ideas for dinner tonight?", "suggest something for the weekend") | 25 | 100 |
| Nothing for a plain task ("explain how my laptop battery works") | 57.5 | 100 |
| Nothing the person asked to forget | 0 | 100 |
| **All requests** | **41.5** | **100** |

With the right notes the quick model also answers better: asked to pick one of three options for 12 of these users, it was right 53 times in 60 with each person's rules against 44 without (12 requests right only with the rules, 3 only without); its remaining misses are a soy allergy answered with tofu or edamame, the limit in the prompt but not connected to the ingredient. On a plain task it now reads no notes, and its first word came after 0.42 s instead of 1.52 s (median, busy machine).

On a harder set (requests in words the history never used, statements about other people mixed in) it is 40 % against 13.5 %: a request that shares no word with what the person said is missed by both. The frozen generator opens the memory for a request that asks for a suggestion or says "my", not for any mention of a subject ("what would be a nice dinner tonight?" reads nothing): routing by subject never raised the practice users' average, so the rule left it out. The practice users were written for this test. [Assessment](docs/research/hyperharness_assessment.md) · [Specification](docs/spec/personal_harness_spec.md) · [Decision 030](docs/decisions/030-personal-harness-phase40.md) · [Measurements](benchmarks/persona_phase40/).

## New: two inference engines, chosen per model

Nafs-Aql now runs on either of two Rust CPU engines, and each model can run on its own engine. **Smiley Core**, by ParagonCorp, is the default. **[Peregrine](https://github.com/RantAI-dev/peregrine)**, by [RantAI](https://rantai.dev), answers several people in one pass over the weights. Pick them on the System page, with `make up-peregrine` (`ROLE=system1` for the quick model only), or with `POST /v1/system/backend {"system1": "peregrine", "system2": "smiley"}`. *Speed → Compare engines* sends the same questions to both engines, taking turns, and reports first-word time, reading and writing speed, answer time, correctness and a paired sign test. Measured on the shared 4-core reference machine (all answers right on both engines):

| | Smiley Core | Peregrine |
|---|---|---|
| Quick model: typical answer · reading · writing | 0.49 s · 67 tok/s · 17.0 tok/s | 0.53 s · **88 tok/s** · 14.9 tok/s (equal overall, p = 0.77) |
| Reasoning model: typical answer | **51.2 s** (faster in 9 of 9 pairs) | 62.7 s |
| Four people at once, quick model | 31.6 tok/s in total | **39.4 tok/s** (1.25×) |
| Embedding documents for search | 1× | **1.41×**, same vectors (cosine ≥ 0.9996) |
| Building the knowledge graph, 4 passages at once | **1.63×** the old one-at-a-time speed | **2.5×**, every reply valid with the JSON schema |

So Smiley Core stays the default, and Peregrine is the choice for several users and for indexing. The knowledge graph is now built four passages at a time, giving the same graph faster on either engine. Where the engine supports it, each extraction is constrained to its JSON schema, so no passage is skipped for a malformed reply. [Assessment](docs/research/peregrine_assessment.md) · [Decision 029](docs/decisions/029-two-engines-phase39.md) · [Measurements](benchmarks/engines_phase39/).

## New since 0.2.0: a reasoning cache

The careful model's checked maths answers become parameterised Python programs ("semantic functions" that call one another by description), built while the machine is idle and checked in the sandbox. A later question is matched by its template, by its shape with the numbers masked, or by meaning; on the last, the quick model first confirms it is the same question and then reads the values. The program runs on the CPU in about 0.1 s; a miss, an error or a failed check goes to the models as before. Entries answer only after agreeing with the models twice, and the whole cache compiles into one Python file that answers template matches with no model. Measured on 12 problems and 64 variants: 12 of 12 built (7.2x the time of the original answer), re-numbered questions 24 of 24 right in 95 ms, reworded 13 of 14, near misses answered 0 of 14. [Assessment](docs/research/reasoning_cache.md) · [Specification](docs/spec/reasoning_cache_spec.md) · [Decision 028](docs/decisions/028-reasoning-cache-phase38.md).

## New in 0.2.0

- **A faster engine, from five ideas.** The reasoning of FreeToken (arXiv 2608.16157) applied to a dense model on a CPU: a continued conversation takes its kept state without a copy (457 ms saved at 2,048 tokens on the reasoning model), the first word comes with the last piece of the prompt (1,075 ms to 568 ms), idle threads take work nobody has started (19 to 33 % faster on four threads), the model file is read while the first request is (14.6 s to 9.2 s), and both models read the conversation between turns. [Assessment and results](docs/research/freetoken_assessment.md).
- **Documents in and out.** Excel and CSV join the readers; a file can be attached to one question; answers and chats are saved in nine formats.
- **A product pass over every form.** Settings in plain language with presets and a search box; labels, hints and errors on every control; a configuration file that names a misspelt key at start instead of ignoring it.
- **A Code page**, and an agent whose first step now writes the program. [What changed and why](docs/decisions/027-product-quality-phase35.md) · [Release notes](docs/release/RELEASE-0.2.0.md).

## Who it is for

People whose documents cannot leave the building, and who need to know which answers were checked: a law firm's matter file, a hospital's policies, an audit team's control library, a school's maths and programming practice, a plant with no outside network, a newsroom's source documents. The [website](https://rismanmattotorang.github.io/nafsaql/use-cases.html) sets out sixteen such cases, each with the evidence for the need and the limit to know first. No deployment is claimed for any of them.

## Ask your documents

<table>
<tr>
<td width="50%"><img src="docs/shared/screenshots/knowledge.png" alt="The Knowledge page: documents, passages and search"><br><sub><b>Your library.</b> Searchable by its words seconds after upload, by meaning soon after.</sub></td>
<td width="50%"><img src="docs/shared/screenshots/knowledge_chat.png" alt="A chat answer with numbered sources"><br><sub><b>Answers with sources.</b> Click a number to read the passage.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/shared/screenshots/files.png" alt="The Files page at a document's overview"><br><sub><b>One place for everything.</b> A document opens at its overview: sections, tables, key terms.</sub></td>
<td width="50%"><img src="docs/shared/screenshots/files_memory.png" alt="Memory files and their change log"><br><sub><b>Memory you can edit.</b> Every change is listed with its reason, and can be undone.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/shared/screenshots/files_search.png" alt="A search across documents, memory and skills"><br><sub><b>Search everything, or one folder.</b> Documents, memories and skills in one result list.</sub></td>
<td width="50%"><img src="docs/shared/screenshots/settings_speed.png" alt="Settings, Speed"><br><sub><b>Ready when you need it.</b> The careful model reads the conversation while you read the answer.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/shared/screenshots/welcome.png" alt="The welcome screen of a new chat"><br><sub><b>A clear start.</b> One question, four examples, and a hint that Ctrl/Cmd+K jumps anywhere.</sub></td>
<td width="50%"><img src="docs/shared/screenshots/palette.png" alt="The command palette"><br><sub><b>Jump anywhere.</b> Ctrl/Cmd+K lists pages and actions; type to narrow, Enter to choose.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/shared/screenshots/attach.png" alt="A CSV file attached to a question"><br><sub><b>A file beside one question.</b> PDF, Word, PowerPoint, Excel, CSV and more are read on your machine; the chip says how much of the file fits.</sub></td>
<td width="50%"><img src="docs/shared/screenshots/save_as.png" alt="The Save as dialog with nine formats"><br><sub><b>Take the answer with you.</b> Nine formats, written on your machine; the table formats appear when the text has a table.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/shared/screenshots/code.png" alt="The Code page after a run"><br><sub><b>Code that passed its tests.</b> Each step shows which model took it and what the tests said.</sub></td>
<td width="50%"><img src="docs/shared/screenshots/settings.png" alt="Settings"><br><sub><b>Settings you can read.</b> Three presets, a hint under every row, a search box, and one button to put everything back.</sub></td>
</tr>
<tr>
<td colspan="2"><img src="docs/shared/screenshots/rich_answer.png" alt="An answer with a table, a callout, a flowchart and formulas" width="100%"><br><sub><b>Answers drawn as you read them.</b> Tables, formulas, diagrams and code are rendered, with copy buttons; unfinished ones stay plain text until they close. The same sample in the <a href="docs/shared/screenshots/rich_answer_dark.png">dark theme</a>. A real streamed answer, a phone-width page and both themes were checked.</sub></td>
</tr>
<tr>
<td colspan="2"><img src="docs/shared/screenshots/charts.png" alt="Charts drawn with Nivo: bar, line, donut, radar, heat map, treemap, sankey" width="100%"><br><sub><b>Charts that look like charts.</b> Ask for a bar, line, pie, donut, radar, scatter, heat map, treemap, funnel or sankey chart and the answer is drawn with <a href="https://nivo.rocks">Nivo</a>; save it as PNG, SVG or CSV, or expand it. The <a href="docs/shared/screenshots/charts_dark.png">dark theme</a> follows the page. Diagrams (flowchart, sequence, state, pie) and formulas have the same save buttons.</sub></td>
</tr>
<tr>
<td colspan="2"><img src="docs/shared/screenshots/knowledge_graph.png" alt="The map of a set of documents" width="100%"><br><sub><b>A map of your documents.</b> Drawn from the text the moment a file is read; a deeper pass adds relations, each with the sentence that states it.</sub></td>
</tr>
</table>

PDFs are read by their layout, not line by line: two-column papers come out in reading order, section titles become headings that every passage carries, tables stay as rows, and running headers and page numbers are dropped, with no model and no extra download (166 of 173 section titles found, against 11 before; 15 ms a page). Each passage is also searched by its sentences, so a question about one fact finds the passage that states it (answer first for 88 % of quoted questions, against 77 % before). Search runs in memory, beside the store that keeps your files, so it does not slow down when the machine is busy. A typing slip in a question is matched to the nearest word your documents contain, and a follow-up such as "and how fast is it?" is searched together with the question before it. Reading a file again only re-reads what changed. Uploads are capped and checked, and deleting a library removes what was derived from it. Details: [Knowledge specification](docs/spec/knowledge_base_spec.md), its [search update](docs/spec/knowledge_sota_spec.md), [how it compares with vLLM Semantic Router and Memorilla](docs/research/router_memory_gaps.md), [what was taken from LiteParse and semtools](docs/research/liteparse_semtools_gaps.md), and [the context filesystem, after OpenViking](docs/spec/context_fs_spec.md).

## Status

A research preview, built in the open, running end to end on a CPU today. Current release: **0.4.0** ([notes](docs/release/RELEASE-0.4.0.md)); before it, [0.3.0](docs/release/RELEASE-0.3.0.md), [0.2.0](docs/release/RELEASE-0.2.0.md) and [0.1.0](docs/release/RELEASE-0.1.0.md).

- **Open:** questions worded differently from the document are found in the first eight passages only a quarter of the time. A problem that is both reworded and re-numbered is recognised by the reasoning cache only 4 times in 12; the rest go to the models. The remedies need larger models than this release ships.
- **Not done:** the release-scale evaluation, the first distillation cycle and the pre-training of the memory-token module need a faster machine. The learned gate waits for its ledger: 1,294 of the 2,900 checked answers it asks for.
- **Did not work, and published:** speculative decoding, 1-bit weights, concurrent hedging, a larger embedding model, score-based fusion, a graph arm in everyday search, guessing a question's difficulty before answering it, cache-blocking the engine's prompt reading, a summaries-first knowledge prompt (it lost answers at the same size), guessing which document a question is about, warming the careful model while the quick one drafts (every quick answer 75 % slower). A shorter knowledge prompt is 20 to 26 % faster and is left off: it cost 3 right answers in 50.

Current state: [docs/roadmap/STATUS.md](docs/roadmap/STATUS.md).

## Documentation

| | |
|---|---|
| [Website](https://rismanmattotorang.github.io/nafsaql/) | the product, how it works, sixteen use cases, the evidence |
| [User guide](docs/user_guide.md) | the app, rooms, the lab, your documents |
| [Paper](docs/report/nafs_aql_report.pdf) | the formal model and its proofs, the architecture, every measurement |
| [Features and measured results](docs/features_and_results.md) | everything built, with evidence, and how it compares |
| [Answer rendering](docs/decisions/024-rich-answers-and-graph-phase31.md) | tables, maths, diagrams and code, and the knowledge graph |
| [Reasoning cache, after CPU-ARC](docs/research/reasoning_cache.md) · [Specification](docs/spec/reasoning_cache_spec.md) | answers worked out once, kept as code and run again |
| [Terminal client](docs/operations/tui.md) · [MCP server](docs/operations/mcp.md) · [Harness and memory](docs/spec/harness_memory_upgrade_spec.md) · [Non-functional work](docs/spec/nonfunctional_spec.md) | what 0.4.0 added |
| [Desktop app](docs/spec/desktop_gpui_spec.md) · [Web and desktop parity](docs/spec/ui_parity.md) · [Learn schema](docs/spec/learn_schema.md) | what 0.3.0 added, and how parity and the animations are tested |
| [Engine: FreeToken's ideas on a CPU](docs/research/freetoken_assessment.md) · [Product pass](docs/decisions/027-product-quality-phase35.md) | what 0.2.0 changed, with its measurements |
| [Ontology for the graph, after Ontology Anything](docs/research/ontology_anything_assessment.md) · [Specification](docs/spec/ontology_upgrade_spec.md) | your own kinds of things and relations, checked facts, held-back facts, export |
| [Context filesystem](docs/spec/context_fs_spec.md) · [ShadowPrefill](docs/spec/shadow_prefill_spec.md) | one place for documents, memory, skills and chats; keeping the careful model warm |
| [Serving](docs/serving_and_operations.md) · [Runbook](docs/operations/operator_runbook.md) · [API](docs/api/api_reference.md) | running it |
| [All documents](docs/index.md) | specifications, research notes, decisions |

## Contributing

Issues and pull requests are welcome. Run `make test`, keep `cargo fmt` and `cargo clippy -D warnings` clean, back a performance claim with an interleaved comparison, and record a judgement call in `ASSUMPTIONS.md`.

## Cite

```bibtex
@techreport{nafsaql2026,
  title       = {Nafs-Aql: A Verifier-Gated Dual-Process Architecture on Small Qwen Models for CPU-Only Deployment},
  author      = {{Dirac R\&D Team}},
  institution = {Dirac},
  year        = {2026},
  url         = {https://github.com/rismanmattotorang/nafsaql}
}
```

## Credits

- **Smiley Core**, the default inference engine, is ParagonCorp's Rust CPU engine. It is built into this repository (`rust/crates/smiley-core`).
- **Peregrine**, the second inference engine, is [RantAI](https://rantai.dev)'s CPU engine ([RantAI-dev/peregrine](https://github.com/RantAI-dev/peregrine), Apache-2.0). It is built from `third_party/peregrine`.
- **Ontology Anything** ([gogoymh/ontology-anything](https://github.com/gogoymh/ontology-anything), Apache-2.0): its evidence checks are adapted in `rust/crates/nafs-kb/src/ground.rs`, and its domain benchmark is in `benchmarks/ontology_phase41/`.
- Qwen3 models by the Qwen team; llama.cpp, vLLM, SurrealDB and the other components listed in [NOTICE](NOTICE).

## License

[Apache License 2.0](LICENSE). Qwen3 model weights, Peregrine, llama.cpp, vLLM and the evaluation datasets keep their own licences; see [NOTICE](NOTICE).

---

<div align="center">

**Nafs-Aql is a product of [Dirac.id](https://dirac.id).** Dirac is an Indonesian deep-tech startup focused on quantum computing.

Inference engines: Smiley Core by ParagonCorp · Peregrine by [RantAI](https://rantai.dev)

</div>
