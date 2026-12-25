# Terminal client (`nafs`): specification

Phase 47 · Dirac R&D Team · crate `rust/crates/nafs-tui`, binary `nafs`

Nafs-Aql has a Web app and a desktop app. This document specifies the third client: a keyboard-first terminal
program that talks to the gateway over its HTTP API. It states what version 1 does, what it leaves out, and how it
behaves in every state. `docs/operations/tui.md` is the user's guide; `docs/shared/tui/` holds every screen as text.

## 1. Goals

| Id | Requirement |
|---|---|
| TUI-01 | Chat with streaming replies. It is always visible which system is answering (System 1, quick; System 2, thorough), for how long, and at how many tokens per second. |
| TUI-02 | An answer can be stopped with Esc or Ctrl-C. Ctrl-C twice within two seconds quits. |
| TUI-03 | A composer with several lines, the usual editing keys, paste, and the questions sent earlier in the session. |
| TUI-04 | Replies are rendered from Markdown: headings, lists, quotes, rules, code in a box, inline code, bold, italic, links, tables. Nothing is ever drawn past the right edge; wide (CJK, emoji) characters count as two columns. |
| TUI-05 | Scrollback with PgUp/PgDn and the mouse wheel. |
| TUI-06 | Chats: list, open, new, rename, pin, delete (after a confirmation), search. |
| TUI-07 | Slash commands with a completion list: `/new /chats /rename /kb /memory /files /status /model /mode /theme /retry /details /copy /help /quit`. |
| TUI-08 | A status line: gateway reachable, engine in use, whether each model server runs, answers in progress. |
| TUI-09 | A help overlay (`?` or F1). |
| TUI-10 | Themes dark, light and none. `NO_COLOR` selects none unless `--theme` names one. |
| TUI-11 | The window can be resized at any time, down to 24x8; smaller shows a one-line message. |
| TUI-12 | The terminal is restored on exit and on a panic (raw mode off, alternate screen left, mouse and paste modes off, cursor shown). |
| TUI-13 | Configuration by flag or environment: `--url` / `NAFS_GATEWAY_URL`, `--token` / `NAFS_TOKEN`, `--theme`, `--no-mouse`. |
| TUI-14 | `nafs ask "question"` answers on standard output for scripts and pipes; `--json` prints the events. `nafs status` reports health. |
| TUI-15 | Model output and file contents never reach the terminal as control sequences: control characters are removed before drawing. |

Non-goals of version 1 are listed in section 9.

## 2. Architecture

```
keys, mouse, paste ─┐                       ┌─ Command::StartStream ─► reqwest ─► POST /v1/chat/stream
gateway answers ────┼─► Event ─► App::update ─► Vec<Command> ─► runtime ─► tokio tasks ─► Net events ─┐
120 ms tick ────────┘            (pure state)                                                          │
        ▲                              │                                                               │
        └──────────────────────────────┼───────────────────────────────────────────────────────────────┘
                                       ▼
                              ui::draw(frame, &mut App)  ──►  ratatui (crossterm, or TestBackend in tests)
```

| Module | Role | IO |
|---|---|---|
| `app` | State, `App::update(Event) -> Vec<Command>`. Time is a value set by the caller. | none |
| `ui` | Draws an `App` into a ratatui frame. | none |
| `markdown`, `text`, `composer`, `commands`, `theme` | Rendering and editing building blocks. | none |
| `sse` | Incremental Server-Sent Events parser and the typed events. | none |
| `api` | HTTP client for the gateway (reqwest). | network |
| `runtime` | Terminal set-up and restore, the event loop, running commands as tokio tasks. | terminal, network |
| `ask` | `nafs ask` and `nafs status`. | network, stdout |
| `tour` | Scripted scenes drawn to text files (`nafs --tour <dir>`). | files |

Because `app` and `ui` do no IO, the tests drive the same code paths as a session: events in, commands and cells out.

Dependencies beyond the workspace table: `ratatui 0.30` (crossterm backend only), `crossterm 0.29` (event stream),
`unicode-width 0.2`, `unicode-segmentation 1.13`. Markdown is rendered by a small line-based renderer written for
this crate, because a reply arrives a few characters at a time and must draw correctly while incomplete (an open
code fence runs to the end of what has arrived).

## 3. Gateway API used

Authentication: `Authorization: Bearer <token>` on every request when a token is configured. HTTP 401 puts the
client in the "access token needed" state.

| Use | Request |
|---|---|
| Status line, Status and Models screens | `GET /v1/system` (every 5 s; every 2 s while unreachable) |
| Answer | `POST /v1/chat/stream` |
| Chats | `GET /v1/conversations?limit=200[&q=…]`, `GET /v1/conversations/{id}`, `PATCH` (`title`, `pinned`), `DELETE` |
| Knowledge | `GET /v1/kb`, `POST /v1/kb/{kb}/search` (`query`, `k`) |
| Memory | `GET /v1/memory?limit=100`, `POST /v1/memory` (`text`), `DELETE /v1/memory/{id}` |
| Files | `GET /v1/fs/ls?uri=…`, `GET /v1/fs/read?uri=…` |
| Models | `GET /v1/models/installed`, `POST /v1/system/backend` (`name`) |

### 3.1 The chat request

```json
{"conversation_id": "…", "messages": [{"role": "user", "content": "…"}], "show_reasoning": true,
 "force_mode": "fast" | "slow", "knowledge": {"kb": "<id>", "mode": "auto"}, "rewind_to": 2, "ephemeral": true}
```

Only `messages` and `show_reasoning` are always sent. `conversation_id` is absent for the first question of a chat;
the `start` event returns the id. `force_mode` is sent for `/mode quick` or `thorough`. `rewind_to` is sent when a
question is asked again (Ctrl-R): the stored conversation goes back to that many messages first, so the new answer
replaces the old one. `ephemeral` is sent by `nafs ask` without `--save`.

### 3.2 The event stream

Each event is `event: <name>` and one `data:` line of JSON that repeats the name and nests the fields:

```
event: token
data: {"event":"token","data":{"text":"Hi","mode":"fast","reasoning":false,"round":0}}
```

A comment line (`:`) arrives every 10 s of silence and is ignored. Events:

| Event | Fields used | Effect |
|---|---|---|
| `start` | `conversation_id`, `domain`, `backend` | The chat gets its id. |
| `phase` | `state` (`A` draft, `L` flagged, `M` thinking, `T` accepted, `X` abstain, `C` reused), `label` | The label is shown beside the spinner. |
| `token` | `text`, `mode` (`fast`, `slow`), `reasoning` | `fast` text is the draft; `slow` text with `reasoning` is thinking; `slow` text without is System 2's answer. |
| `decision` | `escalate`, `explanation` | When true the draft is set aside and the header changes to System 2. |
| `verification` | `result.verifier`, `result.passed`, `result.exact` | Recorded as a step. |
| `retry` | `round`, `of`, `evidence` | System 2's text so far is discarded; a step is recorded. |
| `degraded` | `reason` | Shown as a warning under the answer. |
| `done` | the whole reply: `reasoning_mode`, `assurance`, `message.content`, `usage`, `verifier`, `sources`, `uncertainty_notice` | The answer is final. |
| `error` | `code`, `message` | The answer failed; Ctrl-R asks again. |

The connection closing without `done` or `error` is a failure ("The answer stopped early."). Stopping an answer is
done by closing the connection. An event name the client does not know is skipped.

## 4. Screens

The window is a header line, a body and a status line. In the chat the body is the transcript and the composer.

| Screen | Opened by | Contents |
|---|---|---|
| Chat | start, Esc from any other screen | Transcript, composer, completion list |
| Chats | Ctrl-O, F2, `/chats [words]` | Chats, pinned first; search field; snippet of a search match |
| Knowledge | F3, `/kb` | Knowledge bases with document counts; the one in use is marked |
| Knowledge search | `/` on a base, `/kb <name> <question>` | Passages found, and the selected passage in full |
| Memory | `/memory` | What is remembered, newest first; the selected item in full |
| Files | F4, `/files [nafs://…]` | One folder of `nafs://`; Enter opens a folder or reads a file (rendered as Markdown) |
| Status | F5, `/status` | Gateway address, state, version, machine, engine, each model server, warnings |
| Models | `/model` | Engines with the state of their two servers; model files on disk |
| Help | `?` (empty composer or any list), F1, `/help` | Keys, commands, what the labels on an answer mean |
| Confirm | deleting a chat, forgetting a memory, switching the engine | `y` confirms; `n` or Esc cancels; Enter does nothing |
| Input | rename, add a note, search a knowledge base | One line; Enter confirms, Esc cancels |

### 4.1 An answer on screen

```
› A train leaves at 3:40 pm and arrives at 6:05 pm the same day. How many minutes is the trip?

◆ System 2 · thorough
  The trip takes 145 minutes.
  …
  ✓ Checked · 14.2 s · 96 tokens · 30.0 tok/s
```

| Part | Rule |
|---|---|
| Header | `● System 1 · quick`, `◆ System 2 · thorough`, or `↻ Reused method` (the reasoning cache answered). While live, a spinner, the gateway's phase label, the seconds so far and the tokens per second follow. |
| Text | The final text when there is one; otherwise System 2's text once it took over (even while empty); otherwise the draft. The draft is never shown as the answer after an escalation. |
| Thinking | While System 2 thinks and has not started its answer, the last three lines of its thinking are shown dimmed. They disappear when the answer starts. |
| Footer | The assurance in the Web app's words (`✓ Checked`, `≈ Cross-checked`, `· Not checked`, `! Not sure`), the time, the tokens, tokens per second; a failed exact check is named. |
| Under it | The uncertainty notice, a reduced-service warning, and up to four sources, when the reply has them. |
| Steps (Ctrl-T) | Routing decision, each check, each retry, the routing's reason, token counts and the kind of question. |

Tokens per second: after `done`, `(completion + reasoning tokens) / (wall time − time to first token)` from the
reply's usage. While live, token events received after the first, over the time since the first.

## 5. States

| State | How it is entered | What the person sees | Way out |
|---|---|---|---|
| Connecting | start | Status line `◌ connecting to <host>` | first answer from `/v1/system` |
| Online | `/v1/system` answered | `● online · engine … · S1 ● · S2 ● · load n · <model>` | |
| Gateway unreachable | a request got no answer | `○ gateway not reachable … · retrying`; the empty chat explains what to do | retried every 2 s; "The gateway is back." and the lists reload |
| Token needed | HTTP 401 | `○ access token needed (set NAFS_TOKEN)` | restart with a token |
| Engine down | online, but the server of System 1 or 2 is not ok | `S2 ○ down` in the status line; a warning in the composer's rule | the next poll |
| Waiting | question sent, nothing back yet | spinner, "waiting for the first words" | first event |
| Streaming | tokens arrive | header with who answers, time, tok/s; the rule says "Esc stops the answer" | `done`, `error`, Esc, Ctrl-C |
| Escalated | `decision.escalate` or a `slow` token | header changes to System 2; "The quick draft was set aside…"; thinking tail | `done`, `error` |
| Verified / unverified | `done` | footer badge by `assurance` | |
| Stopped | Esc or Ctrl-C while streaming | what had arrived stays, with "■ Stopped after n s. Ctrl-R asks again." | Ctrl-R |
| Failed | `error`, a broken or refused connection, a stream that ends early | `✗ <sentence>` and "Ctrl-R asks again." | Ctrl-R |
| Quit armed | Ctrl-C | "Press Ctrl-C again to quit." for 2 s | second Ctrl-C quits; any other key disarms |

Events that belong to an answer that was stopped or replaced are ignored (each answer has a generation number).
Sending a question while an answer is being written is refused with a notice and the text stays in the composer;
slash commands still run.

Errors are sentences. Known gateway codes are translated (`E_BACKEND_UNAVAILABLE`: "The model server is not
running. Start it, then press Ctrl-R to ask again."); otherwise the gateway's own message is shown on one line.

## 6. Keys

| Where | Key | Action |
|---|---|---|
| Anywhere | Ctrl-C | Stop the answer, or clear the composer; twice within 2 s quits |
| | F1 | Help |
| | Ctrl-N | New chat |
| | Ctrl-O, F2 | Chats |
| | F3 / F4 / F5 | Knowledge / Files / Status |
| | Ctrl-L | Redraw |
| Chat | Enter | Send, or run the command |
| | Alt+Enter, Shift+Enter, Ctrl-J | New line (Shift+Enter where the terminal reports it) |
| | Esc | Stop the answer; else close the completion list; else return to the newest text |
| | Up, Down | Move in the text; with an empty composer, earlier questions; in the completion list, choose |
| | Tab | Complete the command or its argument |
| | PgUp, PgDn, wheel | Scroll the transcript; Ctrl-Home and Ctrl-End jump to its ends; Shift/Ctrl+Up/Down one line |
| | Ctrl-R | Ask the last question again |
| | Ctrl-T | Show or hide the steps |
| | `?` | Help, when the composer is empty |
| | Ctrl-D | Quit, when the composer is empty |
| | Ctrl-A/E, Home/End, Ctrl-W, Ctrl-U, Ctrl-K, Alt-B/F, Ctrl/Alt+Left/Right | Editing |
| Lists | Up/Down or k/j, PgUp/PgDn, Home/End or g/G | Move |
| | Esc or q | Back |
| | `?` | Help |
| Chats | Enter, n, r, p, d, `/` | Open, new, rename, pin or unpin, delete, search |
| Knowledge | Enter, `/` or s, o, r | Use for this chat (again: stop using), search, use none, reload |
| Memory | a, d, r | Add a note, forget, reload |
| Files | Enter or Right, Left or Backspace, r | Open, up, reload |
| Models | Enter, r | Switch to the engine (asks first), reload |

## 7. Commands

| Command | Effect |
|---|---|
| `/new` | New chat (stops an answer in progress). |
| `/chats [words]` | The Chats screen; with words, searched. |
| `/rename [title]` | Rename this chat; without a title, asks for one. |
| `/kb` | The Knowledge screen. |
| `/kb <name>` | Answers in this chat use that knowledge base. The name or id may be abbreviated when unambiguous. |
| `/kb <name> <question>` | Search that knowledge base. |
| `/kb off` | Stop using a knowledge base. |
| `/memory` | The Memory screen. `/memory add <note>` keeps a note. |
| `/files [uri]` | Browse `nafs://`. |
| `/status` | The Status screen. |
| `/model [engine]` | The Models screen; with a name, switch the engine after a confirmation. |
| `/mode [auto\|quick\|thorough]` | Who answers. Without a word, the next of the three. |
| `/theme [dark\|light\|none]` | Colours. Without a word, the next of the three. |
| `/retry` | Same as Ctrl-R. |
| `/details` | Same as Ctrl-T. |
| `/copy` | Copy the last answer to the clipboard (OSC 52; the terminal must allow it). |
| `/help`, `/quit` | |

A line is a command when it starts with `/` followed by a word without another `/`, and has no line break; so
`/etc/hosts is empty, why?` is a question. A mistyped command gets a suggestion ("Did you mean /status?").

## 8. Non-interactive mode

`nafs ask [OPTIONS] [QUESTION]`: the question is the argument, or standard input when the argument is `-` or absent.

| Output | Rule |
|---|---|
| stdout, text | The answer and a final newline, nothing else. To a terminal, or with `--stream`, words are written as they arrive; if System 2 takes over, a blank line separates the draft from its answer. To a pipe, only the final answer is written, once. |
| stdout, `--json` | One line per event: `{"event": "...", "data": {...}}`, as it happens; the last line is `done` or `error`. |
| stderr | Notes: that System 2 took over, retries, and a last line `System 2 · checked · 14.2 s`. `--quiet` removes them. Errors start with `nafs:`. |
| Exit code | 0 answered · 1 refused or failed · 2 gateway unreachable |

Options: `--mode auto|quick|thorough`, `--kb <name or id>`, `--conversation <id>`, `--save` (keep it as a chat; by
default a one-off question is not stored), `--stream`, `--json`, `--quiet`.

`nafs status [--json]` prints the gateway, engine and both model servers; exit code 0 when both run, 1 when one
does not, 2 when the gateway is unreachable.

## 9. In version 1, and not

| Area | Version 1 | Not in version 1 |
|---|---|---|
| Chat | Streaming, stop, retry, modes, a knowledge base per chat, steps, copy | Editing an earlier message; a queue of questions typed while an answer is written; file attachments; verification inputs (tests, expected answer, schema); feedback (thumbs); "compare answers" trials; rooms |
| Composer | Several lines, paste, session history | History kept between sessions; an external editor |
| Markdown | See TUI-04 | Syntax colouring in code; maths typesetting; diagrams; images |
| Chats | List, open, new, rename, pin, delete, search | Export; training opt-out |
| Knowledge | List, choose, search with preview | Creating a base, uploading documents, the graph and ontology views, Memorilla training |
| Memory | List, add a note, forget one | Tidy; the diff and undo of memory files |
| Files | Browse and read | Write, remove, grep, glob, semantic search |
| System | Status, engines, switching the engine, model files | Downloading models, choosing model files, gate settings, benchmarks, evaluation, alerts |
| Code agent | | A run view for `/v1/harness/code` |
| Learn | | The course |
| Transport | HTTP | HTTPS directly (the workspace builds reqwest without TLS; use a local tunnel or the proxy's HTTP side) |

## 10. Parity with the Web app

| Web page | Terminal | Notes |
|---|---|---|
| Chat | Chat | Same stream, same assurance words. No attachments, checks panel, edit, feedback or compare. |
| Chat list (sidebar) | Chats screen | Same search, pin, rename, delete. |
| Knowledge | Knowledge screen | Read-only: choose and search. Managing bases stays in the Web or desktop app. |
| Knowledge graph, ontology | none | |
| Memory | Memory screen | Notes and forgetting; no tidy, no persona pages. |
| Files | Files screen | Read-only. |
| System | Status and Models screens | Engine switch included; model downloads not. |
| Settings | `/theme`, `/mode`, flags | Server-side settings are not editable here. |
| Lab (evaluation, benchmarks, gate, verifiers) | none | |
| Agent (code) | none | Planned after version 1. |
| Learn | none | |
| Rooms | none | |

## 11. Tests

| Kind | Where | What |
|---|---|---|
| Update logic | `src/app_tests.rs` | Streaming, escalation, stop, Ctrl-C twice, errors and retry with `rewind_to`, commands, completion, history, several lines and paste, chats, knowledge base choice and search, polling and recovery, confirmations |
| SSE | `src/sse.rs` | Every split of the byte stream gives the same events; keep-alives; an unterminated last event; every event shape |
| Markdown | `src/markdown.rs` | Wrapping, CJK and emoji widths, lists, code boxes, open fences, tables and their fallback, no line wider than the window at any width from 1 to 59 |
| Composer, commands, text, theme | their modules | Cursor movement over wide and combined characters, layout, history, parsing, completion, truncation, `NO_COLOR` |
| Screens | `src/ui_tests.rs` | Every scene drawn into a `TestBackend` at 80x24, 40x12 and seven other sizes in two themes: no panic, every row exactly as wide as the window; expected words present; the plain theme sets no colour; the files in `docs/shared/tui` match what is drawn today |
| `nafs ask`, `nafs status` | `tests/ask.rs` | The binary against a mock gateway (axum on `127.0.0.1:0`) that streams a scripted reply in 23-byte pieces: text, `--stream`, `--json`, options, token, failures and exit codes |

## 12. Sources of ideas

The terminal clients of Codex CLI (`codex-rs/tui`, revision f8cc658, Apache-2.0) and OpenCode (revision 3ddd1982,
MIT) were looked at for conventions: one column with the composer at the bottom, a completion list for slash
commands, a footer that says "press again to quit" for two seconds, a status line. No code was copied or adapted
from either; every file in this crate was written for it.
