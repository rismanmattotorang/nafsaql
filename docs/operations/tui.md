# Nafs-Aql in the terminal (`nafs`)

`nafs` is the terminal client of Nafs-Aql: the same chat as the Web app, driven from the keyboard, plus a one-line
mode for scripts. It talks to a running gateway over HTTP; it does not start the gateway or the models.

Specification: `docs/spec/tui_spec.md`. Every screen as text: `docs/shared/tui/` (`INDEX.txt` lists them).

## Install

```sh
cd rust
cargo build --release -p nafs-tui        # the binary is rust/target/release/nafs
cargo install --path crates/nafs-tui     # or: put `nafs` on your PATH
```

Start the gateway first (`make up`, or `scripts/gateway.sh start`), then:

```sh
nafs                         # full-screen chat, gateway at http://127.0.0.1:8080
nafs --url http://host:8080  # another gateway
nafs ask "What is a gate?"   # one question, the answer on standard output
nafs status                  # is the gateway there, are the models running
```

## Settings

| Flag | Environment | Default | Meaning |
|---|---|---|---|
| `--url <URL>` | `NAFS_GATEWAY_URL` | `http://127.0.0.1:8080` | Address of the gateway |
| `--token <TOKEN>` | `NAFS_TOKEN` | none | Access token, needed only when the gateway was started with `NAFS_AUTH_TOKENS` |
| `--theme dark\|light\|none` | `NO_COLOR` (any value) selects `none` | `dark` | Colours; a flag wins over `NO_COLOR` |
| `--no-mouse` | | mouse on | Leave the mouse to the terminal |

Prefer `NAFS_TOKEN` to `--token`: a flag is visible to other users of the machine in the process list.

With the mouse on, the wheel scrolls the conversation, and selecting text needs Shift held (Option in iTerm2 and
Terminal.app). With `--no-mouse` the terminal selects text as usual and scrolling is by PgUp and PgDn.

Only `http://` addresses work: this build has no TLS. To reach a gateway behind an HTTPS proxy, use an SSH tunnel
to its HTTP port.

## The chat

Type a question and press Enter. The line above each answer says who is writing it:

| Label | Meaning |
|---|---|
| `● System 1 · quick` | The quick model. It answers first. |
| `◆ System 2 · thorough` | The thorough model took over: the question was judged hard, or the quick draft failed a check. The draft is set aside. |
| `↻ Reused method` | A method worked out earlier ran again with this question's values; no model had to think. |

While an answer is written you see the step in progress, the seconds so far and the tokens per second. Under a
finished answer:

| Label | Meaning |
|---|---|
| `✓ Checked` | It passed an exact check: tests, an expected answer, or a required format. |
| `≈ Cross-checked` | Several attempts agree, or a review found it sound. A good sign, not a proof. |
| `· Not checked` | There is no exact way to check this kind of answer. Read it with care. |
| `! Not sure` | No answer passed the checks in the time allowed. |

If something fails, the answer ends with a line that says what happened; Ctrl-R asks the same question again.

## Keys

| Key | Action |
|---|---|
| Enter | Send |
| Alt+Enter, Ctrl-J (Shift+Enter in terminals that report it) | New line |
| Esc | Stop the answer being written; in other screens, go back |
| Ctrl-C | Stop the answer or clear the box; twice within two seconds quits |
| Ctrl-D | Quit, when the box is empty |
| Ctrl-R | Ask the last question again |
| Ctrl-T | Show or hide the steps behind each answer (routing, checks, retries) |
| PgUp, PgDn, mouse wheel | Scroll the conversation |
| Ctrl-Home, Ctrl-End | Top, newest |
| Up, Down | Move in the text; in an empty box, earlier questions |
| Tab | Complete a command |
| Ctrl-N | New chat |
| Ctrl-O or F2 | Chats |
| F3, F4, F5 | Knowledge, Files, Status |
| `?` (empty box) or F1 | Help |
| Ctrl-L | Redraw the screen |
| Ctrl-A, Ctrl-E, Ctrl-W, Ctrl-U, Ctrl-K, Alt-B, Alt-F | Line start, line end, delete word, delete to start, delete to end, word left, word right |

In the lists: Up and Down (or k and j) move, Esc or q goes back, and the last line of the screen names the other
keys. Deleting a chat, forgetting a memory and switching the engine ask first; only `y` confirms.

## Commands

Type `/` to see them; keep typing to narrow the list, Tab to complete, Enter to run.

| Command | What it does |
|---|---|
| `/new` | Start a new chat |
| `/chats [words]` | Open, rename, pin or delete chats; with words, search titles and messages |
| `/rename [title]` | Rename this chat |
| `/kb` | List the knowledge bases |
| `/kb <name>` | Answer from that knowledge base in this chat (`/kb off` to stop) |
| `/kb <name> <question>` | Search that knowledge base and read the passages found |
| `/memory` | See what is remembered; `/memory add <note>` keeps a note |
| `/files [nafs://…]` | Browse the context files |
| `/status` | Gateway, engine and model servers |
| `/model [engine]` | Engines and model files; with a name, switch the engine |
| `/mode [auto\|quick\|thorough]` | Who answers: routed (default), System 1 only, System 2 only |
| `/theme [dark\|light\|none]` | Colours |
| `/retry` | Ask the last question again |
| `/details` | Show or hide the steps behind each answer |
| `/copy` | Copy the last answer to the clipboard |
| `/help` | Keys and commands |
| `/quit` | Leave |

`/copy` uses the terminal's clipboard sequence (OSC 52). iTerm2, kitty, WezTerm, Alacritty, Ghostty and Windows
Terminal support it (iTerm2 after allowing it in Settings › General › Selection); Terminal.app does not, and tmux
needs `set -g set-clipboard on`.

## Scripts and pipes

```sh
nafs ask "Summarise the release notes in three bullets"
echo "What is 17 * 23?" | nafs ask --mode thorough
(echo "Write a commit message for this diff:"; git diff) | nafs ask -
nafs ask --kb Papers "When does the gate escalate?" > answer.md
nafs ask --json "2 + 2?" | jq -r 'select(.event == "done") | .data.assurance'
```

The question is the argument; with `-` or no argument it is read from standard input (the whole input is the
question; an argument and piped input are not combined).

| Option | Meaning |
|---|---|
| `--mode auto\|quick\|thorough` | Who answers |
| `--kb <name or id>` | Answer from a knowledge base |
| `--conversation <id>` | Continue a chat |
| `--save` | Keep the question and answer as a chat (by default a one-off question is not stored) |
| `--stream` | Write the words as they arrive even when the output is a pipe |
| `--json` | One JSON object per line for every step: `{"event": "token", "data": {…}}`; the last is `done` or `error` |
| `-q`, `--quiet` | No notes on standard error |

Standard output carries the answer only. To a terminal the words appear as they are written; to a pipe the final
answer is written once, so that a draft System 2 replaced never reaches the next program. Notes ("System 2 ·
checked · 14.2 s") go to standard error.

Exit codes: `0` answered, `1` the gateway refused or the answer failed, `2` the gateway could not be reached.
`nafs status` exits `0` when both model servers run, `1` when one does not, `2` when the gateway is unreachable;
`nafs status --json` prints the same as JSON.

## When something is wrong

| You see | Cause | Do |
|---|---|---|
| `○ gateway not reachable … · retrying` | The gateway is not running, or the address is wrong | Start it (`make up`); check `--url`. The screen reconnects by itself. |
| `○ access token needed` | The gateway has `NAFS_AUTH_TOKENS` set | `export NAFS_TOKEN=…` and start `nafs` again |
| `S2 ○ down` in the status line | A model server is stopped | `/status` shows which one and why; start the engine (`make up`) |
| `✗ The model server is not running…` | The same, found while answering | Start it, then Ctrl-R |
| `✗ The answer stopped early.` | The connection closed before the answer finished | Ctrl-R |
| Boxes or symbols look wrong | The terminal's font lacks box-drawing or braille characters | Use a font with them; `--theme none` removes colours, not symbols |
| The screen is garbled after another program wrote to it | | Ctrl-L |
| "nafs needs a terminal to draw in" | Standard input or output is not a terminal | Use `nafs ask` in scripts |

If `nafs` is ever killed without the chance to clean up (`kill -9`), run `reset` to put the terminal back.

## For maintainers

```sh
cd rust
cargo test -p nafs-tui                                   # logic, parser, rendering, screens, and `nafs ask` against a mock gateway
cargo clippy -p nafs-tui --all-targets -- -D warnings
scripts/tui_tour.sh                                      # redraw docs/shared/tui after a deliberate change to a screen
cat docs/shared/tui/04-checked-answer.ans                # a screen with its colours
```

The test `the_documented_screens_are_current` fails when a screen changed and `docs/shared/tui` was not redrawn.
