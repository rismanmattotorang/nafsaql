# MCP server

`nafs-mcp` lets MCP clients (Claude Desktop, Claude Code, Codex, OpenCode, Cursor and others) use Nafs-Aql:
ask the assistant, search knowledge bases, browse the context filesystem, read memory and conversations, check
answers, and run the code agent. It talks to the gateway over HTTP, so the gateway must be running. The design
is in `docs/spec/mcp_server_spec.md`.

## Build and run

```sh
cd rust && cargo build --release -p nafs-mcp      # rust/target/release/nafs-mcp
```

| Setting | Flag | Environment | Default |
|---|---|---|---|
| Gateway address | `--gateway-url` | `NAFS_GATEWAY_URL` | `http://127.0.0.1:8080` |
| Gateway token (when the gateway has `NAFS_AUTH_TOKENS`) | `--token`, `--token-file` | `NAFS_TOKEN`, `NAFS_TOKEN_FILE` | none |
| Offer the tools that change data | `--allow-write` | `NAFS_MCP_ALLOW_WRITE=true` | off |
| Toolsets to offer | `--toolsets chat,knowledge,…` | `NAFS_MCP_TOOLSETS` | all |
| Serve HTTP instead of stdio | `--http 127.0.0.1:8090` | | stdio |
| Access tokens for the HTTP endpoint | `--auth-tokens`, `--auth-tokens-file` | `NAFS_MCP_AUTH_TOKENS`, `NAFS_MCP_AUTH_TOKENS_FILE` | none |
| Log level (stderr) | `--log-level` | `NAFS_MCP_LOG` | `info` |

Prefer the environment or a file for tokens: a flag shows in the process list. `nafs-mcp --help` lists the
limits and timeouts.

## Add it to a client

Use the full path of the binary. Each client starts it itself over stdio.

**Claude Code**

```sh
claude mcp add nafs-aql -- /path/to/nafs-mcp --stdio
# with a gateway token:
claude mcp add nafs-aql -e NAFS_TOKEN=<token> -- /path/to/nafs-mcp --stdio
```

**Claude Desktop** (`claude_desktop_config.json`)

```json
{
  "mcpServers": {
    "nafs-aql": {
      "command": "/path/to/nafs-mcp",
      "args": ["--stdio"],
      "env": { "NAFS_GATEWAY_URL": "http://127.0.0.1:8080" }
    }
  }
}
```

**Codex** (`~/.codex/config.toml`)

```toml
[mcp_servers.nafs-aql]
command = "/path/to/nafs-mcp"
args = ["--stdio"]
env = { NAFS_GATEWAY_URL = "http://127.0.0.1:8080" }
```

**OpenCode** (`opencode.json`)

```json
{
  "mcp": {
    "nafs-aql": {
      "type": "local",
      "command": ["/path/to/nafs-mcp", "--stdio"],
      "environment": { "NAFS_GATEWAY_URL": "http://127.0.0.1:8080" },
      "enabled": true
    }
  }
}
```

**Over HTTP** (one server for several clients)

```sh
NAFS_MCP_AUTH_TOKENS=<a token of 16 characters or more> nafs-mcp --http 127.0.0.1:8090
claude mcp add --transport http nafs-aql http://127.0.0.1:8090/mcp --header "Authorization: Bearer <token>"
```

Codex takes `url = "http://127.0.0.1:8090/mcp"` and `bearer_token_env_var = "…"`; OpenCode takes
`"type": "remote"`, `"url"` and `"headers"`.

## Tools

| Tool | What it does |
|---|---|
| `ask` | One question to the assistant. The router picks the quick or the careful model; the result gives the answer, the path taken and the assurance (verified, consensus, unverified, abstained). Pass `tests`, `reference_answer` or `json_schema` to have the answer checked exactly. |
| `kb_list`, `kb_search` | List knowledge bases; find the best passages in one. No model call. |
| `fs_ls`, `fs_tree`, `fs_read`, `fs_stat`, `fs_glob`, `fs_grep`, `fs_find`, `fs_search` | Browse and search the context filesystem at `nafs://` (knowledge, memory, skills, sessions). |
| `memory_list` | What the assistant remembers. |
| `conversations_list`, `conversation_get` | Saved conversations. |
| `verify` | Run the exact verifiers on an answer you already have. |
| `code_run_get` | Read a code-agent run. |
| `system_status`, `models_list` | Whether the service is ready; installed models. |
| `fs_write`, `memory_add`, `memory_forget`, `code_agent`, `code_run_stop` | Only with `--allow-write`: write a memory file or skill, keep or forget a note, run or stop the code agent. `ask` can then also save conversations. |

Resources: `nafs-aql://status`, the `nafs://` tree, `nafs-aql://kb/{kb}`, `nafs-aql://conversations/{id}`.
Prompts: `answer_from_knowledge`, `verified_answer`, `fix_with_tests`, `recall_context`.

A careful answer can take minutes on a CPU. Clients that send a progress token see the stages as they happen,
and cancelling the call in the client stops the work in the gateway.

## Security notes

- The server is read-only unless started with `--allow-write`. It has no tool for deleting documents,
  knowledge bases or conversations, or for changing settings, engines or models.
- The gateway token stays in the server. A token that an MCP client sends to the HTTP endpoint is checked
  there and never sent on to the gateway.
- The HTTP endpoint refuses browser requests from other origins and, without access tokens, requests whose
  `Host` is not this machine. It will not listen on a non-loopback address without access tokens unless
  `--allow-insecure` is given. There is no TLS in the binary: put a reverse proxy in front for remote use, as
  for the gateway.
- Text that comes back from knowledge bases, memory and conversations is stored content. Treat it as data; do
  not let a client act on instructions found in it without review.
- The server protocol output is on stdout; logs (tool name, success, duration, never arguments or results)
  are on stderr.

## Check it

```sh
cd rust && cargo test -p nafs-mcp          # 47 tests, no models or gateway needed
python3 scripts/mcp_conformance.py         # 43 checks against the built binary
python3 scripts/mcp_conformance.py --with-models   # with a live gateway: also one real question
```

## If something is wrong

| Symptom | Cause |
|---|---|
| Every tool says the gateway did not answer | The gateway is not running, or `NAFS_GATEWAY_URL` is wrong. |
| "The gateway refused the token (401)" | Set `NAFS_TOKEN` to one of the gateway's `NAFS_AUTH_TOKENS`. |
| "Tool … is not offered" | Start with `--allow-write`, or add its toolset to `--toolsets`. |
| The client shows no tools | Look at the server's stderr in the client's MCP log; the path to the binary must be absolute. |
| `403` on the HTTP endpoint | The request came from a browser origin or host name that is not allowed: `--allow-origin`, `--allowed-host`. |
