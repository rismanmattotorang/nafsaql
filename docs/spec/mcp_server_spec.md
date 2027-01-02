# MCP server specification (Phase 47)

Author: Dirac R&D Team. Status: implemented in `rust/crates/nafs-mcp` (binary `nafs-mcp`).

This document says what the Model Context Protocol (MCP) server of Nafs-Aql does, which parts of the MCP
specification it adopts and which it leaves out, and why. Operating instructions are in
`docs/operations/mcp.md`.

## 1. Purpose and shape

MCP clients (Claude Desktop, Claude Code, Codex, OpenCode, Cursor and others) can use Nafs-Aql through one
server: ask the dual-process assistant a question, search knowledge bases, browse the context filesystem
(`nafs://`), read memory and conversations, run the exact verifiers, and run the code agent.

The server is a **client of the gateway's HTTP API**. It holds no model, store or index. It needs a base URL
(`NAFS_GATEWAY_URL`, default `http://127.0.0.1:8080`) and, when the gateway has authentication on, one of the
gateway's tokens (`NAFS_TOKEN`). Because it only speaks HTTP to the gateway it needs no gateway internals and
can run on another machine.

```
MCP client --stdio or POST /mcp--> nafs-mcp --HTTP + bearer token--> nafs-gateway --> models, stores
```

## 2. Sources read

| Source | Revision | Used for |
|---|---|---|
| MCP specification, `docs/specification/{2024-11-05 … 2025-11-25, 2026-07-28}` | commit `1840cf5` (2026-12-24) | Every protocol rule below |
| Official Rust SDK `rmcp` | 3.17.0, commit `19201ed` | Reuse decision (§15); cross-check of the 2026-07-28 reading (`crates/rmcp/src/model.rs`) |
| Codex (`codex-rs`) and OpenCode documentation | commits `f8cc658`, `3ddd1982` | Client configuration in `docs/operations/mcp.md` |
| `github/github-mcp-server`, `modelcontextprotocol/servers` (filesystem, memory, everything) | not cloned; described from prior knowledge of those repositories | Benchmark for tool design (§14.2) |

No code was copied from any of them. The benchmark servers were not re-read in this session, so the file
names given for them in §14.2 are from memory and should be checked before they are cited elsewhere.

## 3. Protocol

### 3.1 Revisions

| Revision | Era | Served |
|---|---|---|
| `2026-07-28` | modern: no handshake, per-request metadata | yes |
| `2025-11-25`, `2025-06-18`, `2025-03-26`, `2024-11-05` | legacy: `initialize` handshake | yes |

Revision 2026-07-28 removed the handshake, sessions, `ping`, `logging/setLevel` and the HTTP GET stream, and
added `server/discover`, `resultType` on every result, caching hints and mirrored HTTP headers
(`2026-07-28/changelog.mdx`). Clients in the field still speak the handshake revisions, so the server is
**dual-era** (`2026-07-28/basic/versioning.mdx`, "Backward Compatibility"): both eras are served on the same
process and the same endpoint.

### 3.2 Which era a request belongs to

Decided per request, in this order (`server.rs`, `McpServer::era`):

1. `params._meta["io.modelcontextprotocol/protocolVersion"]` is present: the request is **modern**.
   - The value is not `2026-07-28`: error `-32022` (`UnsupportedProtocolVersion`) with
     `data.supported` (all five revisions) and `data.requested`. HTTP status 400.
   - `io.modelcontextprotocol/clientCapabilities` is missing: error `-32602`. HTTP status 400.
2. The method is `server/discover` without that metadata: error `-32602` (a dual-era client then falls back to
   `initialize`, which works).
3. Otherwise the request is **legacy**. On stdio it must follow an `initialize` on the same connection
   (`ping` excepted); if not, error `-32600` that names both ways in. On HTTP the revision is the
   `MCP-Protocol-Version` header (absent means `2025-03-26`, as the specification allows).

`initialize` echoes the client's version when it is one of the four legacy revisions and otherwise offers
`2025-11-25`.

### 3.3 Results and errors

- A modern result carries `resultType: "complete"` and `_meta["io.modelcontextprotocol/serverInfo"]`
  (`{name: "nafs-aql", title, version}`). A legacy result carries neither.
- Cacheable modern results carry `ttlMs` and `cacheScope` (§10).
- Error codes: `-32700` parse error (no `id`), `-32600` invalid request, `-32601` method not found, `-32602`
  invalid params, `-32603` internal error, `-32020` header mismatch, `-32022` unsupported version. A missing
  resource is `-32002` for a legacy client and `-32602` for a modern one (SEP-2164). No code is invented in the
  reserved range.
- JSON-RPC batches are refused with `-32600` in every revision (they existed only in 2025-03-26).
- Request ids are strings or integers; `null` and fractions are refused.

### 3.4 Methods

| Method | Legacy | Modern |
|---|---|---|
| `initialize`, `ping` | yes | `-32601` (removed) |
| `server/discover` | `-32602` | yes |
| `tools/list`, `tools/call` | yes | yes |
| `resources/list`, `resources/templates/list`, `resources/read` | yes | yes |
| `prompts/list`, `prompts/get` | yes | yes |
| `completion/complete` | yes | yes |
| `notifications/initialized` | accepted | ignored |
| `notifications/cancelled` | stdio: cancels | stdio: cancels |
| anything else | `-32601` | `-32601` (HTTP 404) |

## 4. Transports

### 4.1 stdio (default)

One JSON-RPC message per line each way (`stdio.rs`). Only protocol messages are written to stdout; logs go to
stderr. Requests run side by side (at most 64 in flight per connection; an id still in use is refused). A line
longer than the message limit (4 MiB by default) is skipped and answered with `-32600`. When stdin closes,
requests get 3 seconds to finish, then are stopped, and the process exits with status 0.

### 4.2 Streamable HTTP (`--http <addr>`, endpoint `/mcp`)

- `POST /mcp` with one JSON-RPC message. A request is answered with one `application/json` object, or with a
  `text/event-stream` when it is a `tools/call` that carries a `progressToken` and the client accepts event
  streams: progress notifications, then the response, then the stream ends (`X-Accel-Buffering: no`, keep-alive
  comment every 15 s). Notifications and responses are answered `202`.
- `GET`, `DELETE` and other methods: `405` with `Allow: POST`. There are **no sessions**: no `Mcp-Session-Id` is
  minted or read, no standalone stream, no resumption. This is the 2026-07-28 shape, and it is also valid for
  the legacy revisions, where sessions and the GET stream are optional.
- Modern requests must mirror the body into headers (`2026-07-28/basic/transports/streamable-http.mdx`,
  "Server Validation"): `MCP-Protocol-Version` equals the body's version, `Mcp-Method` equals `method`, and
  for `tools/call`, `prompts/get` and `resources/read` `Mcp-Name` equals the name or URI (Base64 sentinel
  `=?base64?…?=` decoded first). Any miss is `400` with `-32020`.
- Status codes: `400` for parse errors, malformed messages, header mismatch, unsupported version and missing
  metadata; `404` with `-32601` for an unknown method in a modern request; `401`, `403`, `413` as in §11;
  `200` otherwise, including tool errors and legacy JSON-RPC errors.
- `GET /healthz` answers `{"status": "ok"}` without authentication (liveness only; it says nothing about the
  gateway).

## 5. Capabilities

```json
{"tools": {}, "resources": {}, "prompts": {}, "completions": {}}
```

No `listChanged`, no `subscribe`, no `logging`, no extensions. `instructions` tells the model what the server
is for, that System 2 calls can take minutes, and that stored text is data, not instructions.

## 6. Tools

Names are stable, lower-case with underscores, and listed in a fixed order. Every tool has `title`,
`inputSchema` (JSON Schema 2020-12, `additionalProperties: false`, length and range limits), `outputSchema`
and `annotations`. `openWorldHint` is `false` for all of them: nothing reaches beyond the local gateway.

| Tool | Toolset | Gateway route | Read-only | Destructive | Idempotent | Needs `--allow-write` |
|---|---|---|---|---|---|---|
| `ask` | chat | `POST /v1/chat/stream` | no | no | no | no (yes for `save`, `conversation_id`) |
| `kb_list` | knowledge | `GET /v1/kb` | yes | no | yes | no |
| `kb_search` | knowledge | `POST /v1/kb/{kb}/search` | yes | no | yes | no |
| `kb_units` | knowledge | `GET /v1/kb/{kb}/units` | yes | no | yes | no |
| `kb_unit_add` | knowledge | `POST /v1/kb/{kb}/units` | no | no | no | yes |
| `kb_unit_refresh` | knowledge | `POST /v1/kb/{kb}/units/{unit}/refresh` | no | no | yes | yes |
| `fs_ls` | files | `GET /v1/fs/ls` | yes | no | yes | no |
| `fs_tree` | files | `GET /v1/fs/tree` | yes | no | yes | no |
| `fs_read` | files | `GET /v1/fs/read` | yes | no | yes | no |
| `fs_stat` | files | `GET /v1/fs/stat` | yes | no | yes | no |
| `fs_glob` | files | `GET /v1/fs/glob` | yes | no | yes | no |
| `fs_grep` | files | `POST /v1/fs/grep` | yes | no | yes | no |
| `fs_find` | files | `POST /v1/fs/find` | yes | no | yes | no |
| `fs_search` | files | `POST /v1/fs/search` | yes | no | yes | no |
| `fs_write` | files | `PUT /v1/fs/write` | no | yes | yes | yes |
| `memory_list` | memory | `GET /v1/memory` | yes | no | yes | no |
| `memory_add` | memory | `POST /v1/memory` | no | no | no | yes |
| `memory_forget` | memory | `DELETE /v1/memory/{id}` | no | yes | yes | yes |
| `conversations_list` | conversations | `GET /v1/conversations` | yes | no | yes | no |
| `conversation_get` | conversations | `GET /v1/conversations/{id}` | yes | no | yes | no |
| `verify` | verify | `POST /v1/verify` | yes | no | yes | no |
| `code_agent` | code | `POST /v1/harness/runs`, then `GET /v1/harness/runs/{id}` | no | no | no | yes |
| `code_run_get` | code | `GET /v1/harness/runs/{id}` | yes | no | yes | no |
| `code_run_stop` | code | `POST /v1/harness/runs/{id}/stop` | no | no | yes | yes |
| `system_status` | system | `GET /healthz`, `GET /v1/system` | yes | no | yes | no |
| `models_list` | system | `GET /v1/models/installed` | yes | no | yes | no |

19 tools are offered by default and 26 with `--allow-write`. `--toolsets a,b` narrows the list to the named
toolsets.

Notes on single tools:

- **`ask`**: input `question` (required, at most 32,000 characters), `system`, `mode` (`auto`, `fast`, `slow`),
  `domain`, `knowledge_base`, `knowledge_mode`, `max_tokens`, `thinking_budget`, the verifier inputs (`tests`,
  `test_code`, `entry_point`, `code_prefix`, `reference_answer`, `json_schema`), `conversation_id`, `save`.
  Output `answer`, `reasoning_mode`, `assurance` (required) and `domain`, `degraded`, `uncertainty_notice`,
  `verifier`, `sources`, `reply_id`, `decision_id`, `conversation_id`, `usage`. The turn is sent with
  `ephemeral: true` unless `save` or `conversation_id` is given. It is not marked read-only: it spends model
  time and the gateway records the routing decision. The gateway's decision record, draft and stage timings
  are left out of the result to keep it small.
- **`fs_read`**: `offset` and `max_chars` (default 20,000) cut long text into pieces; the result says
  `total_chars`, `truncated` and `next_offset`. Offsets count characters.
- **`verify`**: at least one check is required. It runs code only inside the gateway's sandbox.
- **`code_agent`**: with `wait: true` (default) the call polls the run every 2 seconds, reports each finished
  step as progress, and returns `{run_id, status, done, run}` when the run ends. If the call is cancelled, or
  the long timeout passes, the run is stopped (`POST …/stop`). With `wait: false` it returns the `run_id` at
  once; `code_run_get` and `code_run_stop` take that id. This is the explicit-handle pattern the 2026-07-28
  specification recommends in place of sessions (`2026-07-28/server/tools.mdx`, handles).
- **`system_status`** passes on the health, version, engines and a few switches, not the whole `/v1/system`
  document (which contains the service configuration).

Results:

- Success: `structuredContent` is the result object, and `content` holds one text block with the same JSON
  (for clients that do not read `structuredContent`), `isError: false`.
- A tool that is unknown or switched off: protocol error `-32602`; for a switched-off tool the message says
  which flag offers it.
- Arguments that do not match the input schema, a gateway error (`CODE (status): message`), a gateway that is
  down, or a result over the size limit: `isError: true` with a message the model can act on, and no
  `structuredContent`.

## 7. Resources

`resources/list` (paged) returns two fixed entries, `nafs-aql://status` and `nafs://`, then the children of
`nafs://` and of `nafs://kb` as the gateway lists them. If the gateway is down the two fixed entries are still
listed.

| Template | Reads as |
|---|---|
| `nafs://{+path}` | a context node: full text for a file (`GET /v1/fs/read`, level 2), the listing as JSON for a folder |
| `nafs-aql://kb/{kb}` | one knowledge base as JSON (`GET /v1/kb/{kb}`) |
| `nafs-aql://conversations/{id}` | one conversation as JSON |

`resources/read` returns one `contents` entry with `uri`, `mimeType` and `text`. Text over the result limit is
cut at a character boundary with a line that says so. Any other scheme (`file:`, `https:`, …) is "not found";
the server never opens a file or a URL itself.

## 8. Prompts and completion

Four prompts, each one user message that tells the model which tools to call: `answer_from_knowledge`
(`question`, `kb`), `verified_answer` (`question`, optional `domain`), `fix_with_tests` (`task`, `tests`),
`recall_context` (`topic`). A missing required argument, a non-string argument, or one over 32,000 characters
is `-32602`.

`completion/complete` completes the argument `kb` from the gateway's knowledge bases and `domain` from the six
domain names, for prompts and resource templates.

## 9. Progress, cancellation, timeouts

- **Progress**: when a `tools/call` carries `_meta.progressToken`, `ask` forwards the gateway's stream events
  (start, phase labels, verification rounds, retries, degradation, and a token count at most every 2 seconds)
  and `code_agent` reports finished steps. `progress` is a counter that only goes up; there is no `total`,
  because the number of stages is not known in advance. No token, no notifications.
- **Cancellation**: on stdio `notifications/cancelled` aborts the named request and nothing more is written
  for it; unknown ids are ignored. On HTTP closing the connection or the response stream aborts it. Aborting
  `ask` closes the gateway connection, which the gateway treats as a cancelled turn; aborting `code_agent`
  stops its run.
- **Timeouts**: connect 5 s; ordinary gateway calls 120 s (`--timeout-s`); a chat turn, a verifier run or a
  code-agent wait 1,800 s (`--long-timeout-s`). The gateway's own wall-clock cap still applies.
- **Concurrency**: at most 4 tool calls run at once (`--max-concurrent`); more wait their turn. The models are
  the scarce resource, so queueing here is kinder than failing.

## 10. Pagination and caching

All four list methods are paged with an opaque cursor (Base64 of the next offset); page size 50
(`--page-size`). A cursor that is not one of the server's is `-32602`.

Caching hints on modern results (`2026-07-28/server/utilities/caching.mdx`):

| Result | `ttlMs` | `cacheScope` |
|---|---|---|
| `server/discover`, `tools/list`, `prompts/list`, `resources/templates/list` | 3,600,000 | `public` |
| `resources/list` | 30,000 | `private` |
| `resources/read` | 0 | `private` |

## 11. Security

- **Read-only by default.** Tools that change stored data or start long runs exist only with `--allow-write`
  (`NAFS_MCP_ALLOW_WRITE`). There is no tool for deleting documents, knowledge bases or conversations, for
  forgetting all memory, for changing engines, settings or models, or for downloads.
- **Gateway authentication is reused, tokens are not passed through.** The server sends its own configured
  `NAFS_TOKEN` to the gateway. A token an MCP client presents to `/mcp` is checked there and never forwarded
  (the specification forbids token passthrough). Redirects are not followed, so the token cannot travel to
  another host. The token is removed from every error message.
- **HTTP access tokens** (`NAFS_MCP_AUTH_TOKENS` or `…_FILE`): the gateway's convention, comma or line
  separated, at least 16 characters, compared in constant time. Missing or wrong: `401` with
  `WWW-Authenticate: Bearer`. The server refuses to listen on a non-loopback address without tokens unless
  `--allow-insecure` is given.
- **Origin and Host** (DNS rebinding): a present `Origin` must be a loopback origin or listed with
  `--allow-origin`, else `403`. Without access tokens the `Host` must be a loopback name or listed with
  `--allowed-host`, else `403`. Loopback is decided by parsing the address, so `127.evil.example` does not pass.
- **Input limits**: message 4 MiB (HTTP `413`, stdio `-32600`); every string, array and number in a tool's
  input schema is bounded and checked before the gateway is called; identifiers must match a pattern and are
  percent-encoded into the path.
- **Output limit**: a tool result or resource text over 512 KiB is refused or cut (§6, §7).
- **Stored text is untrusted.** Passages, memory and conversations are returned as data. The server
  instructions, the `kb_search` description and the prompts say so; the server itself never acts on them.
- **No TLS in the binary.** As with the gateway, put a reverse proxy in front for remote use. The HTTP client
  is built without TLS, so `NAFS_GATEWAY_URL` must be `http://` (see §16).

## 12. Logging

Logs are written to stderr with `tracing` (`--log-level`, `NAFS_MCP_LOG`): one line per tool call (name,
success, milliseconds), per handshake and per refused token. Arguments and results are not logged. The MCP
logging feature (`logging/setLevel`, `notifications/message`) is not implemented: 2026-07-28 deprecates it and
says to log to stderr.

## 13. Limits

| Limit | Default | Flag |
|---|---|---|
| Incoming message | 4,096 KiB | `--max-message-kb` |
| Tool result, resource text | 512 KiB | `--max-result-kb` |
| Page size | 50 | `--page-size` |
| Tool calls at once | 4 | `--max-concurrent` |
| Requests in flight per stdio connection | 64 | fixed |
| Ordinary gateway call | 120 s | `--timeout-s` |
| Chat turn, verifier run, code-agent wait | 1,800 s | `--long-timeout-s` |

## 14. Adopted and rejected

### 14.1 Against the specification

| Feature | Decision | Why | Reference |
|---|---|---|---|
| Stateless requests with `_meta` version and capabilities | adopted | Current revision | `2026-07-28/basic/index.mdx` |
| `server/discover` | adopted | Required of servers | `2026-07-28/server/discover.mdx` |
| `initialize` handshake revisions | adopted | Most clients still use them | `2026-07-28/basic/versioning.mdx` |
| `resultType`, `serverInfo` in `_meta` | adopted | Required, recommended | `2026-07-28/basic/index.mdx` |
| `ttlMs`, `cacheScope` | adopted | Required on list, read and discover results | `2026-07-28/server/utilities/caching.mdx` |
| Mirrored headers and `HeaderMismatch` | adopted | Required of servers that read the body | `2026-07-28/basic/transports/streamable-http.mdx` |
| `x-mcp-header` tool parameters | rejected | No intermediary routes on a tool argument here | same |
| Tools with `outputSchema`, `structuredContent`, annotations, `title` | adopted | Typed results, client approval prompts | `2026-07-28/server/tools.mdx` |
| Tool input errors as tool results | adopted | The model can correct itself | same, "Error Handling" |
| Resources and resource templates | adopted | `nafs://` is a tree; templates name what cannot be listed | `2026-07-28/server/resources.mdx` |
| `resources/subscribe`, `subscriptions/listen`, `listChanged` | rejected | The server cannot see gateway changes without polling; TTLs do the job | `2026-07-28/basic/patterns/subscriptions.mdx` |
| Prompts, completion | adopted | Cheap, and they teach the tool flow | `2026-07-28/server/prompts.mdx`, `utilities/completion.mdx` |
| Pagination | adopted | Lists can grow with the knowledge bases | `2026-07-28/server/utilities/pagination.mdx` |
| Progress | adopted | System 2 takes minutes | `2026-07-28/basic/patterns/progress.mdx` |
| Cancellation (notification on stdio, disconnect on HTTP) | adopted | Frees the models | `2026-07-28/basic/patterns/cancellation.mdx` |
| Tasks extension (`io.modelcontextprotocol/tasks`) | rejected | An extension few clients have; `code_agent` with `wait: false` and a run id covers the long case | `2026-07-28/changelog.mdx` item 6 |
| Multi round-trip requests, elicitation | rejected | No tool needs to ask the user; destructive tools are gated by a flag and annotated instead | `2026-07-28/basic/patterns/mrtr.mdx` |
| Sampling, roots | rejected | Deprecated in 2026-07-28; the server has its own models and needs no client directories | `2026-07-28/deprecated.mdx` |
| MCP logging | rejected | Deprecated; stderr instead | same |
| Sessions, GET stream, resumable streams | rejected | Removed in 2026-07-28 and optional before | `2026-07-28/basic/transports/streamable-http.mdx` |
| HTTP+SSE transport of 2024-11-05 | rejected | Deprecated since 2025-03-26 | `2026-07-28/deprecated.mdx` |
| JSON-RPC batches | rejected | Removed in 2025-06-18 | `2025-06-18/changelog.mdx` |
| OAuth 2.1 resource server (protected-resource metadata, client registration) | rejected for now | The gateway has static bearer tokens and no authorization server; a local server needs none. Revisit when the gateway gains user accounts | `2026-07-28/basic/authorization/index.mdx` |
| Icons | rejected | No value to a headless server yet | `2026-07-28/basic/index.mdx` |
| OpenTelemetry trace context in `_meta` | rejected for now | The gateway does not accept trace headers (§16) | same |

### 14.2 Against the benchmark servers

| Server | What it does well | Here |
|---|---|---|
| `github/github-mcp-server` | Toolsets chosen at start (`--toolsets`), a read-only switch that removes write tools from the list (`--read-only`) | Adopted: `--toolsets`, and read-only is the default rather than a switch |
| same | Annotations and a title on every tool; narrow tools with explicit pagination parameters | Adopted (`limit`/`offset`, `k`, `max_chars`/`offset`) |
| same | Dynamic tool discovery (tools that enable toolsets at run time) | Rejected: needs `listChanged`, and 26 tools fit a context window |
| same | Remote server with OAuth | Rejected for now (see above) |
| `modelcontextprotocol/servers` filesystem | Paths confined to allowed roots; text errors the model can act on; `structuredContent` with the same text | Adopted in spirit: only `nafs://` URIs are accepted and the gateway resolves them; errors and results follow the same shape |
| same | `read_text_file` with `head`/`tail` | Adopted as `offset`/`max_chars` |
| `modelcontextprotocol/servers` memory | Small verbs over a store (`create_entities`, `search_nodes`) | Adopted as `memory_list`, `memory_add`, `memory_forget` |
| `modelcontextprotocol/servers` everything | Exercises progress, cancellation, pagination and resources in one server | Used as the checklist for `scripts/mcp_conformance.py` |

## 15. Reuse decision: `rmcp` or hand-written

`rmcp` 3.17.0 would work: it requires Rust 1.88 (the workspace is on 1.96), and it knows 2026-07-28
(`crates/rmcp/src/model.rs`, `V_2026_07_28`, `server/discover`). It was **not** used, for these reasons:

1. The server's protocol surface is small (twelve methods, two notifications) and fits in about 1,500 lines
   (`protocol.rs`, `server.rs`, `stdio.rs`, `http.rs`) on crates the workspace already builds (`tokio`, `axum`, `reqwest`, `serde_json`, `jsonschema`). The only
   new direct dependency is `base64` 0.22.1, already in the lock file.
2. `rmcp` with its server and HTTP features brings `schemars`, `jiff`, `sse-stream`, `rmcp-macros`, `pastey`,
   `sha2` 0.11 and Unicode tables: a second schema stack beside `jsonschema`, and a long cold build on the
   4-core machine.
3. The parts where a mistake would matter most here are the dual-era dispatch, the Origin and Host checks,
   the token handling and the HTTP status codes. Written directly they are short and each has a test.

The cost is that protocol upkeep is ours. The transport and protocol layers (`protocol.rs`, `stdio.rs`,
`http.rs`) are separate from the tools (`tools.rs`), so replacing them with `rmcp` later would not touch the
tool code. This goes against the brief's stated preference for `rmcp`; it is a judgement call and can be
reversed.

## 16. What the gateway lacks

Nothing below blocked the work; each would make the MCP server better.

1. A cancel endpoint for a chat turn by request id. Today the MCP server relies on the gateway noticing a
   closed stream (`Emitter::is_closed` in `nafs-core`); this was tested against the stand-in gateway only.
2. Progress in `/v1/harness/code` (the blocking route). The MCP server uses `/v1/harness/runs` and polls.
3. Pagination (`limit`, `offset` or a cursor) on `/v1/kb`, `/v1/fs/ls` and `/v1/conversations`.
4. TLS in the shared `reqwest` build (`rust/Cargo.toml` enables no TLS feature), so `NAFS_GATEWAY_URL` cannot
   be `https://`.
5. Trace context: the gateway reads no `traceparent` header.
6. `security::is_loopback` in the gateway accepts any host that starts with `127.` (for example
   `127.evil.example`). It is used for the bind address only, so the risk is low; the MCP server parses the
   address instead.

## 17. Tests

`cargo test -p nafs-mcp` needs no model and no gateway: a stand-in gateway (`tests/common/mod.rs`, axum on
`127.0.0.1:0`) answers the routes the server calls.

| Suite | Tests | Covers |
|---|---|---|
| unit tests in `src/` | 8 | cursors, paging, message classification, percent-encoding, token parsing, host parsing, tool table, schemas |
| `tests/protocol.rs` | 28 | negotiation in both eras, tools (list, call, errors, write switch, toolsets), `ask`, progress, piecewise reads, size limit, code agent and its cancellation, resources, prompts, completion, the stdio line protocol, oversized and malformed input, cancellation, end of input |
| `tests/http.rs` | 9 | legacy and modern requests over sockets, 405, Origin and Host, access tokens and no passthrough, header mismatch, status codes, body limits, the progress stream, cancellation by disconnect |
| `tests/stdio_e2e.rs` | 2 | the built binary over real pipes; refusal to listen openly without tokens |

`scripts/mcp_conformance.py` (standard library only) runs 43 checks against `nafs-mcp --stdio`, with a live
gateway on `127.0.0.1:8080` if one answers, or with its own stand-in gateway.

## 18. Not done

- Not run against a live gateway with models, nor from Claude Desktop, Claude Code, Codex or OpenCode.
- Not run against the official MCP conformance suite or the MCP Inspector.
- OAuth, subscriptions, tasks, elicitation (see §14.1).
- No rate limit of its own on `/mcp` beyond the concurrency cap; the gateway's per-token limit applies to the
  single gateway token.
