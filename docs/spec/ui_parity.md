# Web and Desktop parity (Phases 42-48)

Nafs-Aql has two front ends over one gateway: the Web UI (`rust/crates/nafs-web/assets`, served by the gateway)
and the GPUI desktop app (`desktop/`). They must offer the same features. This table is the contract. Each row names
the feature, where each front end implements it, and what is still different. The OpenBot items (ranked in
`docs/research/openbot_assessment.md`) are marked **OB**.

| # | Feature | Web (`app.js` unless named) | Desktop (`desktop/src`) | Notes |
|---|---|---|---|---|
| 1 | Streamed answers, quick and thorough, with "Show thinking" | `Turn` | `chat.rs` `Part` | same SSE events (`/v1/chat/stream`) |
| 2 | **OB** Paced reveal while streaming, with scroll follow | `Turn.render` (Settings → While you wait → Smooth writing) | `chat::pace`, `ListState` tail follow | same rate: 60 chars/s, ×4 the backlog, off under reduced motion |
| 3 | **OB** Queue questions typed while an answer is written | `send` → `queue`, "N questions waiting" chip | `ChatPage` queue, queued count | sent in order when the answer ends; a stop keeps the queue |
| 4 | **OB** Notification when an answer finishes in the background | Web Notification API (Settings, off by default, needs permission) | `show_system_notification` when the window is inactive | |
| 5 | **OB** Pin chats; pinned first | row pin button, "Pinned" group | row menu → Pin | `PATCH /v1/conversations/{id} {pinned}` |
| 6 | **OB** Search inside messages, with snippets | `#convSearch` → `?q=` (250 ms) | sidebar search → `?q=` (250 ms) | `GET /v1/conversations?q=` searches titles and messages |
| 7 | Rename, save as Markdown/file, delete with Undo | thread menu, row buttons | row menu | 6 s Undo on both; the desktop says why a save failed |
| 8 | **OB** `/` commands: `/quick /thorough /auto /compare /kb /remember /new /help`; `/quick <question>` sets the mode and asks | `command()` + suggestion list | `parse_slash` + suggestion list (↑ ↓ choose, Enter takes the row: `chat::pick_suggestion`) | one list, one wording: a desktop test reads `COMMANDS` from app.js and compares; `/remember` writes `nafs://memory/preferences/<slug>` |
| 9 | **OB** `@base question`: one question about a knowledge pack; `@` lists the packs | `command()`, `suggest()` | `parse_at`, suggestion list | |
| 10 | **OB** Command palette finds pages, actions, chats, knowledge packs, lessons | `palette()` (Ctrl/Cmd+K) | `Workspace` palette (Cmd+K), ↑ ↓ and Enter | the desktop lists pages, actions, chats and bases; lessons are reached from Learn |
| 11 | **OB** Plain-language activity line while answering | `LIVE_LABEL`, journey (Advanced) | `live_label` | same wording |
| 12 | **OB** Per-chat drafts | `drafts` in localStorage | per-conversation draft map | |
| 13 | **OB** Keyboard shortcuts listed in Settings | Settings → Keyboard, `?` | Settings → Keyboard, and a sheet on Cmd+/ (Help menu) | `SHORTCUTS` / `shortcut_list()`; a desktop test checks each listed key is bound |
| 14 | Edit the last message (↑ in an empty box), regenerate, rate | `editUser`, followups | `rewind_to`, regenerate, rate | |
| 15 | Compare quick and thorough side by side | `trial()` (`/compare`, Compare mode) | compare mode (two ephemeral streams) | the Web records the preference vote; the desktop shows both answers only |
| 16 | Answer modes Auto / Quick / Thorough | `#modeSeg` | mode pills | same labels |
| 16a | Welcome: the same four examples; a click fills the question and its check | `EXAMPLES`, `welcome()` | `EXAMPLES`, `use_example` | a desktop test compares them with app.js |
| 16b | Assurance badges: Checked, Cross-checked, Not sure (Not checked in Advanced) | `ASSURE`, `assureBadge` | `render_part` | the same gateway field (`assurance`) |
| 16c | Why this answer took its path, in plain words, in Advanced mode | `plain()`, `.why` | `plain()` (the same rules, ported), Advanced only | |
| 17 | Knowledge pack picker for answers ("No knowledge pack") | `#kbSel` | picker chip in the composer | |
| 18 | Attach files to a question | attach button, drop, paste | attach button (native picker) | both read through `/v1/parse`, 8,000 characters per question, the same `Attached file` block |
| 19 | Add a check (expected answer, tests, JSON format) | `#verifyPanel` | check panel (`chat::verification`) | the same `verification` body |
| 20 | Rooms (live shared chat) | `routes.rooms` | `pages/rooms.rs` | same WebSocket frames |
| 21 | Knowledge packs: create, upload, status, rename, delete | `routes.knowledge` | `pages/knowledge.rs` (native file picker) | the Web also draws the knowledge graph; the desktop asks before deleting a pack, a source, a room or a model file (`ui::confirm`, the system dialog) |
| 21a | Add a web page or a site: preview (kind of page, outline, facts, proposed pages), scope, number of pages, depth, focus, chosen pages | `packs.js` Web page card | `pages/knowledge.rs` add-page form | `POST /v1/kb/{kb}/units/preview`, `/units` |
| 21b | Sources of a pack: progress, stop, check for changes, schedule (by hand, daily, weekly, monthly), rename, pages, skipped pages with the reason, delete | `packs.js` | `pages/knowledge.rs` | `/v1/kb/{kb}/units`; both follow a running crawl |
| 21c | Rules of a pack: what it is about, words to include and to leave out, fewest words, language | `packs.js` *What belongs here* dialog | `pages/knowledge.rs` rules form | `/v1/kb/{kb}/criteria` |
| 21d | Study a source: key terms, outline, facts with the page they come from, questions to practise | `packs.js` Study | `pages/knowledge.rs` Study | `/units/{id}/study`, `/questions` |
| 21e | Facts that disagree between sources | `packs.js` | `pages/knowledge.rs` | `/v1/kb/{kb}/graph/conflicts` |
| 21f | Ask one source, or several, of a pack | source picker beside `#kbSel`, *Ask about this source* | the same in the composer | `knowledge.units` in a chat, `units` in a search |
| 21g | Search the passages of a pack | search box | search box | `POST /v1/kb/{kb}/search` |
| 22 | Code harness runs | `routes.code` | `pages/code.rs` | |
| 23 | Files (`nafs://`): browse, read at three levels, search | `routes.files` | `pages/files.rs` | the Web also edits memories and skills |
| 24 | **Learn**: course map, search, paths, progress, Continue | `learn.js` | `learn/mod.rs` | `/v1/learn/course` with `index` |
| 25 | **Learn**: reader with glossary popovers and lesson links | `learn.js` | `learn/mod.rs` (`markdown::render_with` link handler) | |
| 26 | **Learn**: frame player (cross-fade 300 ms, variants, autoplay on screen) | `learn.js` | `learn/mod.rs` (`img` + opacity) | WebP frames from `/learn/figures/` |
| 27 | **Learn**: scene player (six primitives, eased tweens, variants, glide on chips) | SVG | GPUI canvas (`learn/scene.rs`) | one spec, `docs/spec/learn_schema.md` |
| 28 | **Learn**: exercises and quiz (seeded order), progress shared | `learn.js` `order`, `judge` | `learn/check.rs` | the orders are tested to be equal (`check::tests`) |
| 29 | Status (Advanced) | `routes.system` | `pages/status.rs` | the Web's other Insights pages (Quality, Learning, Experiments, Cache, Speed) are Web only |
| 30 | Settings: connection, theme, zoom, mode, thinking, notifications, Advanced | `openSettings()` | `pages/settings.rs` | the desktop also sets the gateway address; the Web has the speed and care settings |
| 31 | Light / dark / system theme | `setTheme` | `ThemePref` | same tokens (`app.css` ↔ `theme.rs`) |
| 32 | Start the local engine, and the store of the packs, when none is running | n/a (the gateway serves the page) | `local.rs` (installed app) | the store is the bundled SurrealDB, on a free local port |
| 32a | Models: search Hugging Face, download, change, delete; best fit for this computer; search model; check for updates; space used | `app.js` Models dialog | `pages/models.rs` | `/v1/models/*` |
| 33 | The gateway is away: say so, offer the way back, load again when it returns | connection banner | strip on every page with Try again and Settings (`app::offline_text`); checked every 3 s while away; open pages reload | Phase 47 |
| 34 | Native shell | n/a (the browser's) | standard macOS menus (About, Edit, Window, Help), Tab reach with a focus ring (`ui::reach`), window place remembered (`prefs::restore_bounds`), System theme followed while running | Phase 47, `docs/research/uiux_audit_desktop.md` |

**Differences kept on purpose.** The Web's Insights pages (row 29) are measurement tools for the people running the
service, so they stay in the browser. The desktop's file drop and paste (row 18) use the picker only. Everything the
OpenBot assessment ranked P0 or P1 is in both apps.

**How parity is tested.** One end-to-end run does the same steps in both apps against the same gateway and
compares the results:
- Desktop: `cd desktop && cargo build --features tour`, then `NAFS_DESKTOP_TOUR=DIR target/debug/nafs-aql-desktop`
  (`src/tour.rs`). It drives the real window and saves each step's frame and a report.
- Web: `python3 scripts/web_tour.py --out DIR` does the same steps, with the same names and questions, in a headless
  Chrome.
- `python3 scripts/ui_parity_check.py WEB_DIR DESKTOP_DIR --md docs/research/ui_parity_run.md` fails when a step is
  missing from one side or fails on either. The last run is in `docs/research/ui_parity_run.md`.
Also:
- Web: `scripts/e2e_sweep.py` and the `nafs-web` copy-lint test.
- Desktop: `cd desktop && cargo test`; it also checks that the commands and welcome examples match app.js.
- Learn: `scripts/learn_check.py` validates the course both apps read.
