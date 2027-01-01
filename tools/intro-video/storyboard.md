# Storyboard: the Nafs-Aql introduction film

80 seconds, 1920x1080, 30 frames a second, silent, captioned. The words on screen carry the story.
Times are in seconds; they are the `T`, `E_SUB` and `F_SUB` tables in `film.js`.

The craft it is held to is written down in `docs/research/website_assessment.md` (section "The film"): one
idea per shot, type that arrives and stays still, one easing family, product pictures cropped to the one
thing the shot is about, two colours that keep their meaning (teal is System 1, amber is System 2).

| # | Time | Scene | On screen | Motion | Source of every number |
|---|---|---|---|---|---|
| A | 0.0 to 7.6 | **Hook.** A question answered at once | A prompt bar. "Name the capital of France in one word." is typed. The bar rises; "● System 1 · quick"; "Paris." at 230 px. Caption: "Ask a simple question. System 1 answers at once." Small print: "Typical quick answer on the reference machine: 0.49 s" | Typing at 20 characters a second, a blinking caret, the bar eases up, the answer rises 46 px | 0.49 s: engine comparison, "0.49 s against 0.53 s for a typical answer" (README, site evidence page) |
| B | 7.6 to 23.2 | **The turn.** A hard question; the draft fails; System 2 takes over; the answer is checked | Left: the train question typed; "System 1 · quick draft"; "135 minutes", struck through in red when the check fails; "◆ System 2 · thorough"; three lines of reasoning typed; "145 minutes"; "✓ Checked". Right: the route as five boxes (System 1, Check, System 2, Check, Answer) that light in order. Captions change with each step | The connecting lines fill downward as the question moves on; boxes take the colour of their result | The question and its working are the terminal client's scripted example (`docs/shared/tui/03-…`, `04-…`). No timing is shown |
| C | 23.2 to 32.0 | **The line, and one number** | "Fast when it can." (teal rule) "Careful when it must." (amber rule). Then "36 %" at 420 px, "of the cost of always reasoning, at the same accuracy." and its conditions | Lines rise one after the other, leave together; the number rises 60 px | 36 %, 6 mixed tasks, 6 of 6 right each way (README "Proof") |
| D | 32.0 to 41.0 | **Where it runs** | Four squares for four cores. "Four CPU cores." "No GPU." "No API key." "Nothing leaves the machine." Small print: the reference machine and the two models | The squares arrive one by one and their brightness varies slowly, as load does | 4-core Intel i3-8100, 32 GB; Qwen3-1.7B and Qwen3-4B-Thinking (README, llms.txt) |
| E0 | 41.0 to 43.6 | **Four ways in** (title) | "One assistant. Four ways in." Web · Desktop · Terminal · MCP | Words arrive in turn | |
| E1 | 43.6 to 48.3 | Web | `chat.png` in a frame; beside it "01 / 04 Web" and one sentence on the four labels | The camera moves from the whole window to the answer and its sources | |
| E2 | 48.3 to 52.9 | Desktop | `desktop_chat.png`; "02 / 04 Desktop"; "37 of 37" | The camera ends on the answer labelled Checked | 37 of 37 steps on both apps (README, release 0.3.0) |
| E3 | 52.9 to 57.3 | Terminal | The screen `04-checked-answer.ans` as coloured text; "03 / 04 Terminal"; small print says it is a scripted example and its timings are not measurements | A slow push in from the top left | |
| E4 | 57.3 to 61.5 | MCP | "An MCP server." What a client can do; "23 tools · stdio and Streamable HTTP · read-only unless you allow writes"; the 23 tool names, the five write tools in amber | Tool names arrive in order, 70 ms apart | 23 tools, transports, `--allow-write` (docs/operations/mcp.md) |
| F1 | 61.5 to 66.6 | **Knowledge**: sources | `knowledge_chat.png`; "Sources"; "18 of 20" | The camera ends on the numbered passages | 18 of 20 against 2 of 20 (README "Proof") |
| F2 | 66.6 to 72.0 | Knowledge: graph | `knowledge_graph.png`; "Graph"; "7.6 → 1.5 %" | The camera moves into the graph | 7.6 % to 1.5 %, 30 documents, five schemas (decision 031) |
| G | 72.0 to 80.0 | **Call to action** | The two rings draw themselves and link. "Nafs-Aql". "Open source, under the Apache-2.0 licence." `github.com/rismanmattotorang/nafsaql`. The three commands. "Version 0.4.0 · A research preview · Dirac R&D Team · dirac.id" | Rings draw in 0.9 s each; lines rise in turn; a hold of four seconds | Commands as in the README quick start |

Rules kept: no number that is not in the repository's documents; no customer, quote or comparison with another
product; the scripted terminal example is called scripted on screen; small samples are called small.
