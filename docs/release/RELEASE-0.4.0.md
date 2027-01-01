# Nafs-Aql 0.4.0

Released 2026-12-25 from `main` (Phase 47). A research preview, as 0.3.0 was. This release adds a terminal client and
an MCP server, takes harness and memory ideas from the current Codex CLI and OpenCode, hardens the gateway, reworks the
knowledge base's vector and graph retrieval, and fixes the user-interface problems found by an audit of each app.

## What is new

**A terminal client.** `nafs` (`rust/crates/nafs-tui`) is a keyboard-first client for the same gateway: streaming
answers that show which system is writing, stop and ask again, a multi-line composer, Markdown with tables and code,
and screens for chats, knowledge, memory, files, status and models. `nafs ask "question"` answers in a script or a
pipe. Keys and commands: `docs/operations/tui.md`; the specification: `docs/spec/tui_spec.md`; every screen as text:
`docs/shared/tui/`.

**An MCP server.** `nafs-mcp` (`rust/crates/nafs-mcp`) offers Nafs-Aql to MCP clients over stdio or Streamable HTTP: 23
tools (ask, knowledge search, context files, memory, verification, the code agent), resources and prompts. It is
read-only unless started with `--allow-write`, which adds the five tools that change something. It speaks the stateless
revision 2026-07-28 and the four handshake revisions before it. Set-up: `docs/operations/mcp.md`; what was adopted and
rejected: `docs/spec/mcp_server_spec.md`.

**The harness and the memory, after Codex CLI and OpenCode.** Both projects were read at their current revisions, 22
gaps were ranked and 10 closed (`docs/research/opencode_codex_assessment.md`,
`docs/spec/harness_memory_upgrade_spec.md`). On by default: project instruction files (`AGENTS.md`) as guidance,
per-step checkpoints with undo of a run, allow/ask/deny rules for edits and commands, a run record that lets a stopped
run continue, and masking of pasted keys before a turn is remembered. Off by default, because their effect was not
measured on a model: the plan block, the shortening ladder, the cycle guard and the hint for a missed patch.

**A gateway that refuses, drains and reports.** 21 findings (`docs/spec/nonfunctional_spec.md`). The two serious ones:
an open socket or stream kept the process alive after a stop signal, and chat requests in flight had no limit. Requests
over the limit now get 503 with `Retry-After`, a stop signal drains requests for a bounded time, the rate limit is a
token bucket, a client that leaves stops the engine reading its prompt, model downloads are held to HTTPS and cannot
stall for ever, `/livez` and `/readyz` are new, and the access key of a room no longer travels in the URL.

**User-interface fixes, from an audit of each app.** Web: 30 findings, 24 fixed in the app
(`docs/research/uiux_audit_web.md`); one request path with time limits, retries and a banner when the service is away;
every page reachable at 360 px; contrast, names and keyboard access. Desktop: 25 findings, 20 fixed
(`docs/research/uiux_audit_desktop.md`); a streaming answer is no longer written into another chat, deleting asks
first, the standard macOS menus, an offline strip, a remembered window.

**Vector and graph retrieval.** A large base is scanned on up to four threads with results identical to the single
thread: 13.5 ms against 106 ms for 100,000 synthetic vectors of 1,024 dimensions, measured on a loaded machine; below
64 MB of vectors nothing changes. New: themes of a base found without a model (`GET /v1/kb/{kb}/graph/themes`), a
report of how the stored graph fits its ontology (export format `validation`), and SKOS, PROV-O and schema.org terms
in the Turtle and JSON-LD exports. Byte and bit codes for very large bases and four ranking steps (proximity, repeat
collapsing, bridge terms, vector feedback) are built and off: none of the ranking steps held on questions it was not
tuned on. The reworded-question gap is open, and no public benchmark was run, so no comparison with GraphRAG,
LightRAG or HippoRAG is claimed (`docs/research/rag_sota_assessment.md`).


**A new website and a film.** The site was redesigned against a written assessment, with an 80-second captioned
introduction film built from code (`tools/intro-video/`, `docs/research/website_assessment.md`).


## How it was checked

On 25 December 2026, on the four-core development machine, shared with other heavy jobs:

| Check | Result |
|---|---|
| Unit and integration tests of the changed crates | 0 failures |
| End-to-end sweep against the real models (API and Web pages) | 114 of 114 |
| MCP conformance against the live gateway | 40 passed, 0 failed, 3 skipped (they need the stand-in gateway) |
| Contract and rooms sweeps | passed |
| Harness sweep | 53 of 53 |
| Security suite | 34 of 34, no open high-severity finding |
| Gateway load test | 7 of 7 |
| Knowledge base sweep | 76 passed, 1 failed, 2 skipped: a Word file was still being indexed when the check read it |
| Acceptance tests | 8 of 9: one fast reply took 12 s on the loaded machine; the slow-path time limit failed once (245 s against 240) and passed on the rerun |

## Known limits

- Text in the desktop app's answers cannot be selected: GPUI has no selectable text element.
- The terminal client and the MCP server reach the gateway over `http://` only; put a TLS proxy or an SSH tunnel in
  between for a remote one.
- The MCP server was not run against the official conformance suite.
- The store's SQLite calls still run on the async threads, and lists are not paginated.
- The harness items that are off by default have no measurement on a model yet.
