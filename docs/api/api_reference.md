# Nafs-Aql API reference (v1.13.0)

Generated from `api/openapi.yaml` by `scripts/gen_api_reference.py`; do not edit by hand.

External API of the Nafs-Aql Rust gateway (crate `nafs-gateway`). Every reply exposes the
reasoning mode that produced it (`fast` or `slow`), the assurance level, and the controller
decision identifier. Streaming uses Server-Sent Events (SSE); chat rooms use WebSocket.
Requirement IDs (IF-001..IF-010, FR-002, FR-006) refer to the Nafs-Aql Technical Specification.
Version 1.1 adds conversation management, the verifier playground, system/backend control, dataset browsing, run cancellation and calibration fitting, as implemented by nafs-gateway 0.1 (Phase 1).
Version 1.2 (Phase 2) adds the rubric judge, the audit stream and self-model (Prop. 5), gate modes (fixed, calibrated, budget), recalibration from the ledger with held-out promotion, measured gate parameters (Beta-fit caps, budget curve), verifier-rate measurement, new evaluation systems (nafs_blind, slow_conditioned, slow_b<N>), request bounds enforced with HTTP 400, and same-origin enforcement (HTTP 403 for foreign Origin or Host).
Version 1.3 (Phases 3-4) adds human feedback, review and opt-out (Tazkiya), Both-trial preferences, the gates dashboard, drift monitoring, the load-test protocol, McNemar/Bonferroni statistics and report export.
Version 1.4 (Phase 5) adds alerts with a drill, lab insights, resumable evaluation runs, retrieval memory (retrieve / retrieved) and the security posture in /v1/system.

Version 1.9 (Phase 40) adds the personal harness (after HyperHarness): /v1/persona, /v1/persona/build, /v1/persona/try, /v1/persona/generator and the evaluation routes /v1/persona/bench/{construct,context,answer}; a chat reply that used it carries a "persona" source row.
Version 1.6 (Phase 39) adds the Peregrine engine, per-role engine selection on /v1/system/backend and the engine comparison POST /v1/bench/engines.
Version 1.5 (Phase 7) adds per-stage latency in usage.stages (queue, prefill, decode and KV-cache reuse for model stages) and GET /v1/perf/stages, the latency breakdown by stage.

Authentication: send `Authorization: Bearer <token>` when the gateway runs with `NAFS_AUTH_TOKENS`. Browser requests must be same-origin (cross-origin requests get 403).

## arc

### `GET /v1/arc`

The reasoning cache's settings, counts by status (trusted, candidate, quarantined), entries and build queue

Responses: `200`, `403`.

### `POST /v1/arc/build`

Queue (or, with wait, run now) a build of one entry from a question and System 2's answer, or from a stored reply

Request body: `question`, `answer`, `reasoning`, `expected`, `domain`, `reply_id`, `wait` (* = required).

Responses: `200`, `400`, `403`.

### `POST /v1/arc/compile`

Compile trusted entries (all with all=true) into one standard-library Python module that answers template matches with no model

Request body: `all` (* = required).

Responses: `200`, `400`, `403`.

### `POST /v1/arc/try`

Answer a question from the cache alone (trust ignored, no fallback to the models)

Request body: `question`*, `floor` (* = required).

Responses: `200`, `400`, `403`.

### `DELETE /v1/arc/{id}`

Delete one entry

Parameters: `id` (path, required).

Responses: `200`, `403`, `404`.

### `GET /v1/arc/{id}`

One entry with its template, parameters, code, narration, statistics and similarity floor

Parameters: `id` (path, required).

Responses: `200`, `403`, `404`.

### `POST /v1/arc/{id}/status`

Set an entry's status after review (trusted answers, candidate runs beside the models, quarantined never runs)

Parameters: `id` (path, required).

Request body: `status`* (* = required).

Responses: `200`, `403`, `404`.

## bench

### `POST /v1/bench/engines`

Phase 39: compare the inference engines (Smiley Core, Peregrine, ...) on System 1 and System 2 directly, interleaved per round; time to first token, prefill and decode tokens/s, wall time, correctness, paired sign test

Request body: `engines`, `roles`, `rounds`, `s1_max_tokens`, `s2_max_tokens`, `s2_thinking_budget` (* = required).

Responses: `202`.

### `GET /v1/bench/prompt-sets`

Built-in prompt sets for load tests

Responses: `200`, `403`.

### `POST /v1/bench/protocol`

Recorded load-test protocol at 1, 2 and 4 sessions with p50/p95/p99 and the NFR-007 verdict (ER-007)

Request body: `prompt_set`, `mode`, `levels`, `requests_per_session`, `max_tokens` (* = required).

Responses: `202`, `400`, `403`.

### `GET /v1/bench/runs`

List performance-test runs

Responses: `200`, `403`.

### `POST /v1/bench/runs`

Start a load test (FR-052)

Request body: `BenchRunRequest` (* = required).

Responses: `202`, `403`.

### `GET /v1/bench/runs/{run_id}`

Fetch a performance-test run with latency quantiles

Parameters: `run_id` (path, required).

Responses: `200`, `404`, `403`.

### `POST /v1/bench/runs/{run_id}/cancel`

Cancel an active run after in-flight items finish

Parameters: `run_id` (path, required).

Responses: `202`, `404`, `403`.

## chat

### `POST /v1/chat`

Complete one chat turn (non-streaming)

Request body: `ChatRequest` (* = required).

Responses: `200`, `400`, `401`, `429`, `503`, `403`.

### `POST /v1/chat/stream`

Complete one chat turn as an SSE stream of tokens and controller events

Request body: `ChatRequest` (* = required).

Responses: `200`, `400`, `401`, `429`, `403`.

### `GET /v1/conversations`

List persisted conversations (pinned first, then most recent first)

Parameters: `q` (query).

Responses: `200`, `403`.

### `DELETE /v1/conversations/{conversation_id}`

Delete a conversation and its messages

Parameters: `conversation_id` (path, required).

Responses: `204`, `404`, `403`.

### `GET /v1/conversations/{conversation_id}`

Fetch a conversation with per-message reasoning mode and assurance

Parameters: `conversation_id` (path, required).

Responses: `200`, `404`, `403`.

### `PATCH /v1/conversations/{conversation_id}`

Rename a conversation, set its training opt-out (SR-004) and/or pin it

Parameters: `conversation_id` (path, required).

Request body: `title`, `training_opt_out`, `pinned` (* = required).

Responses: `204`, `404`, `403`.

### `POST /v1/decide`

Questions about one text, answered with the probability of each option; nothing is generated or kept (FR-E30)

Request body: `DecideRequest` (* = required).

Responses: `200`, `400`, `403`.

### `GET /v1/decisions/{decision_id}`

Fetch the controller decision record for a reply

Parameters: `decision_id` (path, required).

Responses: `200`, `404`, `403`.

### `DELETE /v1/memory`

Forget everything remembered from earlier conversations (the conversations themselves are kept)

Responses: `200`, `403`.

### `GET /v1/memory`

What is remembered from earlier conversations, newest first

Parameters: `limit` (query), `offset` (query).

Responses: `200`, `403`.

### `POST /v1/memory`

Keep a note a person wrote; it belongs to no conversation and is never removed by the size limit

Request body: `text`* (* = required).

Responses: `201`, `400`, `403`.

### `POST /v1/memory/tidy`

Merge notes that say the same thing (same words, same numbers); no model call

Responses: `200`, `403`.

### `DELETE /v1/memory/{memory_id}`

Forget one note

Parameters: `memory_id` (path, required).

Responses: `204`, `404`, `403`.

### `POST /v1/replies/{reply_id}/feedback`

Human rating of a reply (+1 / -1): a soft signal shown in the ledger, never a calibration label

Parameters: `reply_id` (path, required).

Request body: `rating`*, `note` (* = required).

Responses: `204`, `400`, `404`, `403`.

## eval

### `GET /v1/eval/datasets`

Evaluation datasets with task counts, domains and licences

Responses: `200`, `403`.

### `GET /v1/eval/datasets/{name}`

First tasks of a dataset

Parameters: `name` (path, required), `limit` (query).

Responses: `200`, `404`, `403`.

### `GET /v1/eval/runs`

List evaluation runs

Responses: `200`, `403`.

### `POST /v1/eval/runs`

Start an evaluation run (FR-050)

Request body: `EvalRunRequest` (* = required).

Responses: `202`, `403`.

### `GET /v1/eval/runs/{run_id}`

Fetch an evaluation run with metrics and paired statistics

Parameters: `run_id` (path, required).

Responses: `200`, `404`, `403`.

### `POST /v1/eval/runs/{run_id}/calibrate`

Fit the e1_hat calibration from a run (k-fold held-out ECE); promoted only if NFR-020 holds (FR-015)

Parameters: `run_id` (path, required).

Request body: `include_ledger` (* = required).

Responses: `200`, `400`, `404`, `403`.

### `POST /v1/eval/runs/{run_id}/cancel`

Cancel an active run after in-flight items finish

Parameters: `run_id` (path, required).

Responses: `202`, `404`, `403`.

### `GET /v1/eval/runs/{run_id}/export`

Report export: Markdown summary, item CSV or full JSON (P4-T01)

Parameters: `run_id` (path, required), `format` (query).

Responses: `200`, `404`, `403`.

### `POST /v1/eval/runs/{run_id}/resume`

Resume an interrupted or cancelled evaluation run, keeping completed items (runs interrupted by a restart resume automatically)

Parameters: `run_id` (path, required).

Responses: `202`, `400`, `404`, `403`.

## files

### `POST /v1/compile`

Render a knowledge base as a wiki, a graph or a report (Markdown files), with no model call

Request body: `from`*, `to`* (* = required).

Responses: `200`, `400`, `403`.

### `POST /v1/fs/assemble`

A budgeted context block: every hit at its summary first, the best in full

Request body: `query`*, `scope`, `chars` (* = required).

Responses: `200`, `400`, `403`.

### `POST /v1/fs/find`

Run a question within a scope (a base, a document, a memory kind, skills); no model call

Request body: `query`*, `scope`, `k` (* = required).

Responses: `200`, `400`, `403`.

### `GET /v1/fs/glob`

URIs matching a pattern (* within a segment, ** across)

Parameters: `pattern` (query, required).

Responses: `200`, `400`, `403`.

### `POST /v1/fs/grep`

Lines matching a literal or regular expression within a scope

Request body: `pattern`*, `scope`, `regex`, `limit` (* = required).

Responses: `200`, `400`, `403`.

### `GET /v1/fs/ls`

Children of a folder in the context filesystem, each with its one-line summary (L0)

Parameters: `uri` (query), `layers` (query).

Responses: `200`, `400`, `403`.

### `GET /v1/fs/read`

Read an item at a level: 0 summary, 1 overview, 2 full

Parameters: `uri` (query), `level` (query).

Responses: `200`, `400`, `403`.

### `DELETE /v1/fs/rm`

Remove a memory file, a skill or a saved session

Parameters: `uri` (query, required).

Responses: `200`, `400`, `403`.

### `POST /v1/fs/search`

A planned search: the scopes are chosen by rule from the question and the conversation

Request body: `query`*, `conversation`, `k` (* = required).

Responses: `200`, `400`, `403`.

### `GET /v1/fs/stat`

An item's kind, layer sizes and parent

Parameters: `uri` (query).

Responses: `200`, `400`, `403`.

### `GET /v1/fs/tree`

A folder's subtree with summaries

Parameters: `uri` (query), `depth` (query).

Responses: `200`, `400`, `403`.

### `PUT /v1/fs/write`

Write a memory file or a skill

Parameters: `uri` (query, required).

Request body: `content`* (* = required).

Responses: `200`, `400`, `403`.

### `GET /v1/memory/diff`

Every change to the memory files, newest first

Parameters: `limit` (query).

Responses: `200`, `400`, `403`.

### `POST /v1/memory/diff/{change_id}/undo`

Put a memory file back as it was before one change

Parameters: `change_id` (path, required).

Responses: `200`, `400`, `403`.

### `POST /v1/sessions/{conversation_id}/commit`

Save a conversation as a file and keep what it said about the person as memory files

Parameters: `conversation_id` (path, required).

Responses: `200`, `400`, `403`.

## gate

### `GET /v1/gate`

Gate mode, promotion verdict, calibration and parameter provenance

Responses: `200`, `403`.

### `POST /v1/gate`

Set the gate mode (FR-014 budget mode) and escalation budget at runtime

Request body: `mode`, `escalation_budget` (* = required).

Responses: `200`, `400`, `403`.

### `POST /v1/gate/derive`

Derive e2_hat, delta_c, Beta-fit caps (Prop. 3) and b* (Prop. 9) from evaluation runs; apply = true installs them (FR-011, FR-021)

Request body: `run_ids`, `min_n`, `apply` (* = required).

Responses: `200`, `400`, `404`, `403`.

### `GET /v1/gate/labels`

The label stream (Phase 23) and the labelled gate samples the ledger holds, with the calibration's certified bins

Responses: `200`.

### `DELETE /v1/gate/params`

Discard measured parameters and use the configuration placeholders

Responses: `200`, `403`.

### `GET /v1/gate/params`

Measured parameters and their provenance

Responses: `200`, `403`.

### `POST /v1/gate/recalibrate`

Refit e1_hat from the ledger (verified drafts and exact-labelled audits) plus optional eval runs; promote only if NFR-020 holds (FR-015)

Request body: `run_ids`, `min_n`, `apply` (* = required).

Responses: `200`, `400`, `403`.

## harness

### `GET /v1/harness`

The integrated math and code harness on this server (Lean, repair search, code agent) and its sources

Responses: `200`, `403`.

### `POST /v1/harness/code`

Run the code agent (FR-093): the model patches and runs a small workspace in the sandbox until the hidden tests pass or the step budget is spent

Request body: `CodeAgentRequest` (* = required).

Responses: `200`, `400`, `403`.

### `GET /v1/harness/ext`

Phase 47: the `[harness.ext]` settings in force (project instructions, plan, ladder, checkpoints, permissions, cycle guard, miss hint, memory)

Responses: `200`, `403`.

### `POST /v1/harness/permissions/check`

Phase 47: what the permission rules say about one action on a resource, or about a command line judged part by part

Request body: `action`*, `resource`, `command`, `rules` (* = required).

Responses: `200`, `400`, `403`.

### `GET /v1/harness/runs`

The newest code-agent runs, without their files, and whether one is going now

Responses: `200`, `403`.

### `POST /v1/harness/runs`

Start a code-agent run that can be watched and stopped; answers at once with the run's id (the body is that of /v1/harness/code)

Request body: `CodeAgentRequest` (* = required).

Responses: `202`, `400`, `403`, `409`.

### `GET /v1/harness/runs/{run_id}`

One code-agent run with its status (running, verified, exhausted, stopped, failed, interrupted), the steps so far and, when it has ended, its result

Parameters: `run_id` (path, required).

Responses: `200`, `403`, `404`.

### `POST /v1/harness/runs/{run_id}/resume`

Phase 47: start a new run that continues this one, from the files it left, with what it already tried listed in the guidance

Parameters: `run_id` (path, required).

Responses: `202`, `400`, `409`, `403`, `404`.

### `GET /v1/harness/runs/{run_id}/rollout`

Phase 47: the run's record, one item per event (meta, request, output, step, end), written as the run went

Parameters: `run_id` (path, required).

Responses: `200`, `403`, `404`.

### `POST /v1/harness/runs/{run_id}/stop`

Stop a run that is going; the model call in progress is ended and no partial edit is applied

Parameters: `run_id` (path, required).

Responses: `200`, `403`, `404`.

### `GET /v1/harness/runs/{run_id}/undo`

Phase 47: the files as they were before the run, the names it changed, and the diff that takes its result back to them (nothing is restored by the server)

Parameters: `run_id` (path, required).

Responses: `200`, `400`, `403`, `404`.

## knowledge

### `POST /v1/export`

Save Markdown as a file (md, txt, html, docx, pptx, xlsx, csv, tex, pdf), made on this machine by a fixed converter; no model is called

Request body: `markdown`*, `format`*, `title` (* = required).

Responses: `200`, `400`, `403`.

### `GET /v1/export/formats`

The formats /v1/export writes, each with its label, extension and media type

Responses: `200`, `403`.

### `GET /v1/kb`

Knowledge bases with document, passage and character counts (FR-K01)

Responses: `200`, `403`, `503`.

### `POST /v1/kb`

Create a knowledge base (FR-K01)

Request body: `name`*, `description` (* = required).

Responses: `201`, `400`, `409`, `403`, `503`.

### `GET /v1/kb/status`

Whether the knowledge store is enabled and reachable, its version, limits and ingestion queue

Responses: `200`, `403`.

### `DELETE /v1/kb/{kb}`

Delete a knowledge base with its documents, passages and stored files

Parameters: `kb` (path, required).

Responses: `200`, `404`, `403`, `503`.

### `GET /v1/kb/{kb}`

One knowledge base with its counts

Parameters: `kb` (path, required).

Responses: `200`, `404`, `403`, `503`.

### `PATCH /v1/kb/{kb}`

Rename or describe a knowledge base

Parameters: `kb` (path, required).

Request body: `name`, `description` (* = required).

Responses: `200`, `400`, `404`, `409`, `403`, `503`.

### `GET /v1/kb/{kb}/criteria`

What belongs in this pack (FR-P03)

Parameters: `kb` (path, required).

Responses: `200`, `403`, `404`, `503`.

### `PUT /v1/kb/{kb}/criteria`

Set what belongs in this pack; it applies to pages read from now on

Parameters: `kb` (path, required).

Request body: `PackCriteria` (* = required).

Responses: `200`, `400`, `403`, `404`, `503`.

### `GET /v1/kb/{kb}/documents`

Documents of a knowledge base, newest first, with their reading state (FR-K05)

Parameters: `kb` (path, required).

Responses: `200`, `404`, `403`, `503`.

### `POST /v1/kb/{kb}/documents`

Upload files as multipart parts named file (PDF, DOCX, PPTX, TEX, HTML, Markdown, text); each is read in the background (FR-K02..K04)

Parameters: `kb` (path, required).

Responses: `202`, `400`, `404`, `413`, `422`, `403`, `503`.

### `DELETE /v1/kb/{kb}/documents/{doc}`

Delete a document with its passages and stored file

Parameters: `kb` (path, required), `doc` (path, required).

Responses: `200`, `404`, `403`, `503`.

### `GET /v1/kb/{kb}/documents/{doc}`

One document and its reading state

Parameters: `kb` (path, required), `doc` (path, required).

Responses: `200`, `404`, `403`, `503`.

### `GET /v1/kb/{kb}/documents/{doc}/chunks`

A document's passages in order, with heading path and page (FR-K06)

Parameters: `kb` (path, required), `doc` (path, required), `offset` (query), `limit` (query).

Responses: `200`, `404`, `403`, `503`.

### `POST /v1/kb/{kb}/documents/{doc}/reingest`

Read a document again from its stored original

Parameters: `kb` (path, required), `doc` (path, required).

Responses: `202`, `404`, `409`, `403`, `503`.

### `GET /v1/kb/{kb}/graph`

The most mentioned things and their relations, or the two-hop neighbourhood of one (FR-K34), with counts and build progress

Parameters: `kb` (path, required), `entity` (query), `depth` (query), `limit` (query).

Responses: `200`, `403`, `404`, `503`.

### `POST /v1/kb/{kb}/graph/build`

Read the passages for the knowledge graph in the background (FR-K30); fresh=true starts over

Parameters: `kb` (path, required), `fresh` (query).

Responses: `202`, `403`, `404`, `503`.

### `GET /v1/kb/{kb}/graph/conflicts`

Where the sources of a pack give different values for something that has one

Parameters: `kb` (path, required).

Responses: `200`, `403`, `404`, `503`.

### `GET /v1/kb/{kb}/graph/entities`

Things in the graph whose names match the words

Parameters: `kb` (path, required), `q` (query).

Responses: `200`, `403`, `404`, `503`.

### `GET /v1/kb/{kb}/graph/entities/{entity}`

One thing's relations and the passage that states each

Parameters: `kb` (path, required), `entity` (path, required).

Responses: `200`, `403`, `404`, `503`.

### `GET /v1/kb/{kb}/graph/export`

The model-built graph as a download (FR-K95) - JSON, Turtle (RDF with the ontology as OWL classes and properties), JSON-LD, GraphML, Mermaid, or Neo4j import CSV; at most 20,000 entities

Parameters: `kb` (path, required), `format` (query).

Responses: `200`, `400`, `403`, `404`.

### `GET /v1/kb/{kb}/graph/held`

Facts the graph build read but did not store, newest first, each with its reason (evidence_not_found, weak_evidence, type_conflict, conflict, reply_invalid), detail and quote (FR-K91)

Parameters: `kb` (path, required), `reason` (query), `limit` (query).

Responses: `200`, `403`, `404`.

### `GET /v1/kb/{kb}/graph/themes`

Themes of a knowledge base, found from its text without a model

Parameters: `kb` (path, required), `max` (query).

Responses: `200`.

### `GET /v1/kb/{kb}/memory/runs`

Memorilla training runs of a knowledge base (state, loss curve, seconds per question) and its active module (FR-K42)

Parameters: `kb` (path, required).

Responses: `200`, `403`, `404`, `503`.

### `POST /v1/kb/{kb}/memory/runs`

Build the dataset (reconstruction and graph claims) and start training (from scratch) or fine-tuning (from the active module) in a separate process

Parameters: `kb` (path, required).

Request body: `kind`, `epochs`, `max_examples`, `lr` (* = required).

Responses: `202`, `400`, `409`, `403`, `404`, `503`.

### `POST /v1/kb/{kb}/memory/runs/{run}/activate`

Make a run's best checkpoint the module chat's memory mode uses for this knowledge base

Parameters: `kb` (path, required), `run` (path, required).

Responses: `200`, `400`, `403`, `404`, `503`.

### `POST /v1/kb/{kb}/memory/runs/{run}/stop`

End a run after its current step (what it learned is saved)

Parameters: `kb` (path, required), `run` (path, required).

Responses: `200`, `403`, `404`, `503`.

### `GET /v1/kb/{kb}/ontology`

The ontology the base's graph is built under (FR-K54, FR-K83) - entity types, relation types with their source and target types, the mode, and the hash recorded on every extracted fact

Parameters: `kb` (path, required).

Responses: `200`, `403`, `404`.

### `PUT /v1/kb/{kb}/ontology`

Replace the ontology (no types restores the default). Accepts our version 1 or 2, or an Ontology Anything / auto-ontology-mcp schema (entity_types, relation_types), converted to snake_case names (FR-K84). Passages read from now on use it; rebuild the graph with fresh=true to re-read the rest

Parameters: `kb` (path, required).

Request body: `object` (* = required).

Responses: `200`, `400`, `403`, `404`.

### `POST /v1/kb/{kb}/reindex`

Give vectors to the passages that lack them (stored before the embedder ran, or while it was down)

Parameters: `kb` (path, required), `fresh` (query).

Responses: `202`, `404`, `403`, `503`.

### `POST /v1/kb/{kb}/search`

Search passages by words (BM25), meaning (vectors) or both fused (FR-K07)

Parameters: `kb` (path, required).

Request body: `query`*, `k`, `units`, `mode` (* = required).

Responses: `200`, `400`, `404`, `403`, `503`.

### `GET /v1/kb/{kb}/units`

The sources of a pack: web addresses that were read, and uploaded files

Parameters: `kb` (path, required).

Responses: `200`, `403`, `404`, `503`.

### `POST /v1/kb/{kb}/units`

Read a web address into the pack (in the background)

Parameters: `kb` (path, required).

Request body: `NewPackUnit` (* = required).

Responses: `202`, `400`, `403`, `404`, `409`, `503`.

### `POST /v1/kb/{kb}/units/preview`

What a web address is and what is worth taking, before anything is stored

Parameters: `kb` (path, required).

Request body: `url`*, `ai` (* = required).

Responses: `200`, `400`, `403`, `404`, `503`.

### `DELETE /v1/kb/{kb}/units/{unit}`

Delete a source with its pages, passages and the facts only they state

Parameters: `kb` (path, required), `unit` (path, required).

Responses: `200`, `403`, `404`, `503`.

### `GET /v1/kb/{kb}/units/{unit}`

One source and its pages

Parameters: `kb` (path, required), `unit` (path, required).

Responses: `200`, `403`, `404`, `503`.

### `PATCH /v1/kb/{kb}/units/{unit}`

Rename a source, or change its schedule and its limit

Parameters: `kb` (path, required), `unit` (path, required).

Request body: `title`, `summary`, `refresh`, `max_pages`, `graph` (* = required).

Responses: `200`, `400`, `403`, `404`, `503`.

### `POST /v1/kb/{kb}/units/{unit}/questions`

Questions about a source, each with an answer quoted from it word for word

Parameters: `kb` (path, required), `unit` (path, required).

Request body: `n`, `start` (* = required).

Responses: `200`, `400`, `403`, `404`, `503`.

### `POST /v1/kb/{kb}/units/{unit}/refresh`

Check a source for changes and take them (in the background)

Parameters: `kb` (path, required), `unit` (path, required).

Responses: `202`, `400`, `403`, `404`, `409`, `503`.

### `POST /v1/kb/{kb}/units/{unit}/stop`

Stop reading a source; the pages read so far are kept

Parameters: `kb` (path, required), `unit` (path, required).

Responses: `200`, `403`, `404`, `503`.

### `GET /v1/kb/{kb}/units/{unit}/study`

Outline and key terms of a source (no model)

Parameters: `kb` (path, required), `unit` (path, required).

Responses: `200`, `403`, `404`, `503`.

### `POST /v1/parse`

Read one file (PDF, Word, PowerPoint, Excel, CSV, LaTeX, HTML, Markdown, text) and return its text as Markdown, without storing it; used to attach a file to one question

Responses: `200`, `400`, `403`.

## lab

### `GET /v1/lab/insights`

Pooled policy map: best System 1 / System 2 policy per domain and price of latency (Prop. 2), value of deliberation, human preferences

Parameters: `lambda` (query).

Responses: `200`, `403`.

### `GET /v1/preferences`

Value of deliberation per domain from Both trials (share preferring System 2, Clopper-Pearson CI)

Responses: `200`, `403`.

### `POST /v1/preferences`

Record a Both trial: the same prompt answered by System 1 and System 2 and the person's choice

Request body: `prompt`*, `domain`, `fast_reply_id`*, `slow_reply_id`*, `preferred`*, `note` (* = required).

Responses: `201`, `400`, `404`, `403`.

## learn

### `GET /v1/learn/course`

The Learn course (schema nafs-learn/1) with an index of every lesson's title, minutes, blurb and track

Responses: `200`, `404`.

### `GET /v1/learn/glossary`

The Learn glossary (terms and their short definitions)

Responses: `200`, `404`.

### `GET /v1/learn/lessons/{id}`

One lesson (text, figures, exercises, quiz, readings); docs/spec/learn_schema.md

Parameters: `id` (path, required).

Responses: `200`, `400`, `404`.

### `GET /v1/learn/progress`

Progress on every lesson started (seen, exercise and quiz answers, done)

Responses: `200`.

### `PUT /v1/learn/progress/{id}`

Store the progress on one lesson (replaces it)

Parameters: `id` (path, required).

Request body: `object` (* = required).

Responses: `204`, `400`.

## ledger

### `GET /v1/audits`

Audit stream records and counts (FR-040)

Parameters: `limit` (query).

Responses: `200`, `403`.

### `POST /v1/audits/run-next`

Run the oldest pending audit now (normally done by the idle worker)

Responses: `200`, `503`, `403`.

## models

### `GET /v1/models/catalog`

The models Nafs-Aql suggests for System 1 and System 2, with what is installed and what each engine can run

Responses: `200`, `400`.

### `POST /v1/models/download`

Download one model file from Hugging Face (resumable, one at a time, verified against the published SHA-256)

Request body: `object` (* = required).

Responses: `200`, `400`.

### `GET /v1/models/downloads`

Downloads in progress and recently finished

Responses: `200`, `400`.

### `DELETE /v1/models/downloads/{id}`

Cancel a running download (the part is kept for resuming)

Parameters: `id` (path, required).

Responses: `200`, `400`.

### `DELETE /v1/models/files/{file}`

Remove a downloaded model file that no role uses

Parameters: `file` (path, required).

Responses: `200`, `400`.

### `GET /v1/models/installed`

Model files in the models folder, each read from its GGUF header, and the file each role uses

Responses: `200`, `400`.

### `GET /v1/models/repo`

The single-file GGUF models in one Hugging Face repository, with sizes, quantisations and engine verdicts

Parameters: `repo` (query, required).

Responses: `200`, `400`.

### `GET /v1/models/search`

Search Hugging Face for GGUF text models a CPU can run (Smiley Core or Peregrine)

Parameters: `q` (query, required), `role` (query).

Responses: `200`, `400`.

### `PUT /v1/models/selection`

Choose the file System 1 or System 2 loads at the next start (the file is inspected first)

Request body: `object` (* = required).

Responses: `200`, `400`.

### `GET /v1/models/updates`

Whether Hugging Face has a newer file for each installed model

Responses: `200`, `400`.

## persona

### `DELETE /v1/persona`

Delete the stored program (it is written again from the memory at the next idle moment)

Responses: `200`, `403`.

### `GET /v1/persona`

The stored program with its build record and check report, the digest summary, whether a build is due, and the generator in force

Responses: `200`, `403`.

### `POST /v1/persona/bench/answer`

One quick-model answer with an arm's personal context where the memory goes (evaluation traffic, not stored)

Request body: `history`*, `request`*, `arm`*, `question`, `max_tokens`, `program` (* = required).

Responses: `200`, `400`, `403`.

### `POST /v1/persona/bench/construct`

Digest, rules program and check report for a supplied history; with constructor=model also the thorough model's program (evaluation; reads no stored data)

Request body: `history`*, `constructor`, `generator` (* = required).

Responses: `200`, `400`, `403`.

### `POST /v1/persona/bench/context`

The context an arm (shared, rules or a given program) assembles for one request over a supplied history

Request body: `history`*, `request`*, `arm`*, `program`, `generator` (* = required).

Responses: `200`, `400`, `403`.

### `POST /v1/persona/build`

Write the program now, by rule (milliseconds, no model) or with the thorough model after the rules program (minutes; stored only after the host check)

Request body: `constructor` (* = required).

Responses: `200`, `400`, `403`.

### `GET /v1/persona/generator`

The frozen generator in force, its hash, the initial generator's hash and the host limits

Responses: `200`, `403`.

### `POST /v1/persona/try`

What the stored program would give a question (plan, records, guidance) beside the shared workflow; no model, nothing stored

Request body: `question`* (* = required).

Responses: `200`, `400`, `403`.

## phase4

### `GET /v1/drift`

CUSUM drift charts of calibration error and fast-path accuracy per domain with a shuffled negative control (FR-042)

Parameters: `k` (query), `h` (query), `reference` (query).

Responses: `200`, `403`.

### `GET /v1/gates`

Roadmap gates G0-G4: go/no-go per criterion from stored runs, acceptance results, H7, the model registry and protocol runs (FR-053)

Responses: `200`, `403`.

## phase5

### `GET /v1/alerts`

Alert rules over the recent window: fast-path latency, error rate, escalation rate, verifier acceptance, calibration drift (OR-004)

Responses: `200`, `403`.

### `POST /v1/alerts/drill`

Alert drill: every rule reports firing for the given seconds (10..3600, default 120)

Request body: `seconds` (* = required).

Responses: `200`, `403`.

## phase7

### `GET /v1/perf/stages`

Latency breakdown by stage and engine speed (prefill, decode, cache reuse) over recent replies (NFR-030, P7-T01)

Parameters: `hours` (query), `lab` (query).

Responses: `200`, `403`.

## rooms

### `GET /v1/rooms`

List chat rooms, most recently active first

Responses: `200`, `403`.

### `POST /v1/rooms`

Create a chat room

Request body: `name`*, `profile` (* = required).

Responses: `201`, `400`, `409`, `403`.

### `DELETE /v1/rooms/{room_id}`

Delete a room and everything stored from it

Responses: `200`, `404`, `403`.

### `GET /v1/rooms/{room_id}`

One room

Responses: `200`, `404`, `403`.

### `PATCH /v1/rooms/{room_id}`

Rename a room

Request body: `name`* (* = required).

Responses: `200`, `400`, `404`, `409`, `403`.

### `GET /ws/rooms/{room_id}`

WebSocket upgrade for a chat room (frames are `RoomFrame` JSON objects)

Parameters: `room_id` (path, required), `user` (query).

Responses: `101`, `400`, `404`, `403`.

## system

### `GET /healthz`

Liveness and backend readiness

Responses: `200`, `403`.

### `GET /livez`

Liveness only (the process answers); no backend is contacted

Responses: `200`.

### `GET /metrics`

Prometheus metrics (NFR-021)

Responses: `200`, `403`.

### `GET /openapi.json`

This document (IF-001)

Responses: `200`, `403`.

### `GET /readyz`

Readiness (200 when a model backend answers and the gateway is not shutting down, else 503)

Responses: `200`, `503`.

### `DELETE /v1/cache/disk`

Delete the conversation caches the engines keep on disk (FR-E42); the chats themselves stay

Responses: `200`, `403`.

### `GET /v1/self-model`

Per-domain capability table with the audit-weighted estimator (FR-041, Prop. 5); unmeasured below 30 audits

Responses: `200`, `403`.

### `GET /v1/system`

Backends (live health), gate, deliberation caps, calibration, host

Responses: `200`, `403`.

### `GET /v1/system/activity`

Most recent replies (mode, assurance, latency) for dashboards

Responses: `200`, `403`.

### `POST /v1/system/backend`

Switch the active backend set at runtime (smiley | peregrine | llama | vllm), for both roles or per role (Phase 39). Refused with 503 when a target server is not reachable, unless force is true.

Request body: `name`, `system1`, `system2`, `force` (* = required).

Responses: `200`, `400`, `403`, `503`.

### `GET /v1/system/speed`

What the models run on here (FR-E70): processor, kernels, threads, guessing ahead, saved conversations and the last calibration, per model

Responses: `200`, `403`.

### `POST /v1/system/speed`

Turn guessing ahead (speculation) on or off; the answers are the same either way (FR-E22)

Request body: `speculate`*, `role` (* = required).

Responses: `200`, `400`, `403`.

### `GET /v1/system/speed/calibrate`

How far a calibration is, and what the last one found; the same report as GET /v1/system/speed

Responses: `200`, `403`.

### `POST /v1/system/speed/calibrate`

Time the installed models with other settings, one model after the other (FR-E50); a setting is kept only when it is more than 3 % faster

Responses: `200`, `400`, `403`, `409`.

### `POST /v1/system/speed/calibrate/stop`

Stop a running calibration and put the settings back as they were

Responses: `200`, `403`.

### `POST /v1/verify`

Run the exact verifiers on an answer (verifier playground, FR-030)

Request body: `VerifyRequest` (* = required).

Responses: `200`, `400`, `403`.

## tazkiya

### `GET /v1/tazkiya`

Training-data readiness per domain, opt-outs, feedback, reviews and the model registry (Phase 3)

Responses: `200`, `403`.

### `GET /v1/tazkiya/review`

Consensus answers awaiting human review before they may enter training (FR-033)

Parameters: `limit` (query).

Responses: `200`, `403`.

### `POST /v1/tazkiya/review/{reply_id}`

Approve or reject a consensus answer for the distillation set (FR-033)

Parameters: `reply_id` (path, required).

Request body: `approved`*, `reviewer`, `note` (* = required).

Responses: `204`, `403`.

## verifiers

### `POST /v1/judge`

Score an answer with the rubric judge (FR-034): pass iff h, a, u >= 0.5 and V >= 0.7

Request body: `question`*, `answer`* (* = required).

Responses: `200`, `400`, `503`, `403`.

### `GET /v1/verifiers`

Published (r, phi) per verifier (FR-032)

Responses: `200`, `403`.

### `GET /v1/verifiers/runs`

Verifier measurement runs

Responses: `200`, `403`.

### `POST /v1/verifiers/runs`

Mutation-test the exact verifiers (and optionally the judge) and publish (r, phi) (ER-003)

Request body: `items_per_dataset`, `include_judge`, `concurrency`, `code_datasets`, `judge_only` (* = required).

Responses: `202`, `403`.

### `GET /v1/verifiers/runs/{run_id}`

One measurement run

Parameters: `run_id` (path, required).

Responses: `200`, `404`, `403`.

### `POST /v1/verifiers/runs/{run_id}/cancel`

Cancel a measurement run

Parameters: `run_id` (path, required).

Responses: `202`, `404`, `403`.

## Schemas

- `SpeedReport`: What the engines report about this computer (Phase 49)
- `DecideRequest`
- `Decision`
- `PackCriteria`
- `UnitPlan`
- `NewPackUnit`
- `PackUnit`
- `UnitPreview`
- `KbSummary`
- `OntoType`
- `OntoRelation`
- `Ontology`
- `KbDocument`
- `KbHit`
- `Error`
- `ModelProfile`: Model profile (MR-001)
- `ReasoningMode`: Path that produced the reply (IF-003)
- `Assurance`: FR-031
- `Domain`
- `ChatRequest`
- `Message`
- `Usage`
- `ChatReply`
- `VerifierResult`
- `DecisionRecord`
- `StreamEvent`: SSE frame payload; the SSE event name equals `event`. Discriminated by `event`.
- `Conversation`
- `Room`
- `RoomFrame`: A WebSocket text frame. `welcome` (to the new member only, always first): `{you, room, users, assistant, limits, cursor, pending}`. `presence`: `{joined, members, users}` with the member in `user`. `user_message`: `{content, id, ts}` with the sender in `user`. `assistant_event`: `{reply_to, event}` where `event` is a stream event (`{event, data}`) for the question with id `reply_to`. `queue`: `{busy, working_for, queued}`. `typing`: the typist in `user`. `room_renamed`: `{name}`. `room_deleted`: the socket closes with code 4004 right after. `heartbeat` every 25 s; `pong` answers a client `ping`. `error`: `{code, message}` to one member (`E_RATE_LIMITED`, `E_QUEUE_FULL`, `E_TOO_LONG`, `E_ROOM_FULL`). `resync`: `{missed}` frames were skipped; reconnect.
- `BenchRunRequest`
- `BenchRun`
- `Quantiles`
- `EvalRunRequest`
- `EvalRun`
- `SelfModel`
- `TraceState`: Automaton states: draft, flagged, deliberate, accepted, abstain, and C for an answer from the reasoning cache (Phase 38)
- `ConversationSummary`
- `Dataset`
- `Calibration`
- `LeanTask`: FR-090: a frozen Lean 4 statement (a whole file whose theorem is proved by `sorry`). The answer must keep the statement byte for byte and prove it; textual rules refuse `sorry`, `axiom`, `native_decide` and commands that run code, and Lean decides (Open Math Harness verify protocol). Needs `verifiers.lean` on the server.
- `CodeAgentRequest`
- `CodeAgentUsage`: One model call as the server reported it (Phase 11)
- `CodeAgentStep`
- `CodeAgentReply`
- `HarnessInfo`
- `VerifyRequest`
- `SystemInfo`: Backends with live health, gate and deliberation configuration, calibration, host facts
- `Rates`: Mutation-measured verifier quality (FR-032)
- `CalibrationResult`
- `GateState`
- `StageTiming`: One stage of a request (NFR-030). Model stages carry the server timings.
