# Nafs-Aql Desktop (GPUI): technical specification

Phase 42. Status: implemented in `desktop/` (binary `nafs-aql-desktop`, version 0.3.0).
Inputs: `docs/research/gpui_assessment.md` (GPUI at b3503fc), `docs/research/openbot_assessment.md`
(OpenBot at 7395217), the Web UI (`rust/crates/nafs-web/assets/app.js`) and the gateway API
(`api/openapi.yaml`). Parity with the Web UI is tracked in `docs/spec/ui_parity.md`.

## 1. Goals and non-goals

- A native client for the local Semantic Duo: the quick model (System 1) answers, the calibrated
  gate decides whether the thorough model (System 2) is needed. No cloud model, no provider key,
  no telemetry. The app talks only to a Nafs-Aql gateway on this machine (default
  `http://127.0.0.1:8080`) or one the person names in Settings.
- Same features as the Web UI, so a person can switch between them without relearning. The
  gateway owns all state (chats, pins, knowledge, files, Learn progress); the app keeps only its
  own window state and preferences.
- Not a webview. Tauri (OpenBot's shell) embeds the system webview; Nafs-Aql's desktop app draws
  every pixel with GPUI (Metal on macOS, Direct3D 11 on Windows).

## 2. Architecture

```
desktop/ (own Cargo workspace, edition 2024, Rust 1.100; GPUI is a git dependency pinned by rev)
  src/main.rs      bootstrap: Application, menus, key bindings, window, quit
  src/theme.rs     Theme global: light/dark palettes taken from app.css tokens, type scale, radii
  src/net.rs       Net global: a one-thread tokio runtime + reqwest; JSON calls and the SSE reader
  src/api.rs       typed gateway calls (conversations, chat stream, kb, fs, rooms, harness, learn, system)
  src/input.rs     TextInput: multi-line editor (IME via EntityInputHandler, caret, selection,
                   word moves, clipboard, undo of the last edit, placeholder, submit/newline)
  src/markdown.rs  Markdown subset to GPUI elements (headings, lists, quotes, code blocks with copy,
                   tables, inline code/bold/italic/links, maths shown as Unicode text)
  src/app.rs       Workspace: rail, page switch, command palette, toasts, notifications
  src/chat.rs      Chat page (section 4)
  src/pages/*.rs   Knowledge, Files, Rooms, Code, Status, Settings
  src/learn.rs     Learn page: course map, lesson reader, scene player, frame player, quiz, exercises
  tests/           #[gpui::test] view tests + headless screenshot capture (feature `shots`)
```

Threads: GPUI owns the main thread. Network futures run on the tokio runtime held in the `Net`
global; results come back over `futures::channel::mpsc` and are applied in `cx.spawn` tasks on
the UI thread. Dropping a page's task drops the receiver, which ends the HTTP request (Stop).

Shaders: macOS builds enable `gpui_platform/runtime_shaders` (no Xcode needed; the OS compiles
the Metal source at window creation). Windows builds use Direct3D 11 with no extra feature.

## 3. Gateway connection

- Base URL and token: Settings → Connection (stored in `~/Library/Application Support/Nafs-Aql/desktop.json`
  on macOS, `%APPDATA%\Nafs-Aql\desktop.json` on Windows); `NAFS_GATEWAY` / `NAFS_TOKEN` override.
- On start the app calls `/healthz`. If nothing answers and a `nafs-gateway` binary ships beside
  the app (installer layout, section 8), the app offers to start it with the shipped config and
  waits for `/healthz`. It never stops a gateway it did not start.
- Every request sends `Authorization: Bearer <token>` when a token is set, and no `Origin`
  header (the gateway refuses cross-origin browsers, not local clients).

## 4. Chat page

| Element | Behaviour | Gateway |
|---|---|---|
| Conversation list | pinned first, then grouped Today / Yesterday / This week / Older; live answer dot | `GET /v1/conversations` |
| Search | title and message search with snippets, 250 ms debounce | `GET /v1/conversations?q=` |
| Row menu | Pin/Unpin, Rename (inline), Export (Markdown file), Delete with 6 s Undo | `PATCH`, `DELETE /v1/conversations/{id}` |
| Transcript | `list` + `ListState`, follow-tail unless the person scrolled up; "Latest" button | `GET /v1/conversations/{id}` |
| Streaming | SSE events `start, phase, token, decision, verification, retry, degraded, done, error` | `POST /v1/chat/stream` |
| Paced reveal | tokens are released at a steady pace (min 60 chars/s, catching up when behind) | client |
| Activity line | plain words from `phase`/`decision`/`verification`: "Answering quickly", "Checking the answer", "Thinking it through" | client |
| Answer card | quick/thorough badge, time, Markdown, thinking fold, copy, regenerate, rate up/down | `POST /v1/replies/{id}/feedback` |
| Composer | multi-line, Enter sends, Shift+Enter newline, Stop while answering, queue while busy | client |
| `/` commands | `/quick`, `/thorough`, `/compare`, `/check`, `/kb <name>`, `/remember <text>`, `/clear` | `/v1/fs/write` for remember |
| `@` sources | `@<knowledge base>` attaches that base to the question | `GET /v1/kb` |
| Drafts | each chat keeps its unsent text | client |
| Notification | an answer that finishes while the window is not active raises an OS notification | client |

## 5. Other pages

- **Knowledge:** list bases with status, create, rename, delete; upload files (native file picker,
  multipart `POST /v1/kb/{id}/documents`); documents and their state; "Ask this base" opens Chat with `@base`.
- **Files:** the `nafs://` tree (`/v1/fs/ls`), read at level 0/1/2 (`/v1/fs/read`), search (`/v1/fs/search`).
- **Rooms:** list, create, open, post (`/v1/rooms`, `/v1/rooms/{id}`), streamed answers.
- **Code:** harness runs list and a new run with live steps (`/v1/harness/runs`).
- **Learn:** section 6.
- **Status (Advanced):** health, engines, models and queue (`/v1/system`, `/healthz`).
- **Settings:** connection, theme (system/light/dark), answer defaults (auto/quick/thorough, show
  thinking), keyboard shortcuts list, Advanced mode, About (version, licences).

## 6. Learn page

Reads the course from the gateway (`/v1/learn/course`, `/v1/learn/lessons/{id}`,
`/v1/learn/glossary`), stores progress through `/v1/learn/progress/{id}`. The schema is
`docs/spec/learn_schema.md`. Scenes are drawn with GPUI primitives (`div` boxes, text, paths for
arrows) and tweened with `with_animation`-style frame requests; captured figures are WebP frames
loaded from `/learn/figures/...` with the same transport (play/pause, step, scrub, captions).

## 7. Look and keyboard

- Theme values come from the Web UI tokens so both apps look alike: teal for quick answers, violet
  for thorough ones; 15 px body text, 12 px radius, a 768 px transcript column, a 260 px list.
  Motion uses ease-out (0.23, 1, 0.32, 1), 200 ms entrances (OpenBot's values).
- Shortcuts (Cmd on macOS, Ctrl on Windows): K palette, N new chat, Shift+O new chat (Web alias),
  F search chats, Comma settings, 1-6 pages, Enter send, Shift+Enter newline, Escape stop/close,
  `[`/`]` previous/next chat, Plus/Minus/0 zoom 90-200 %, Q quit.

## 8. Packaging

- macOS: `scripts/package_desktop_macos.sh` builds the release binary, writes
  `Nafs-Aql.app` (Info.plist with version, icon, `LSMinimumSystemVersion` 12), copies the
  gateway, Smiley server, config and `learn/` into `Contents/Resources`, and makes
  `dist/Nafs-Aql-<version>-macos-<arch>.dmg` with `hdiutil`. Not notarised (no Apple ID here).
- Windows: GitHub Actions job on `windows-latest` builds the desktop and gateway and an NSIS
  installer `Nafs-Aql-<version>-windows-x64-setup.exe` (uploaded as a workflow artifact).
- Models are not bundled (several GB): first run points to `scripts/fetch_models.sh` /
  Settings → Models.

## 9. Tests

- `cargo test` in `desktop/`: pure logic (SSE parsing, paced reveal, markdown blocks, slash
  commands, day grouping, scene tweening, input editing) and `#[gpui::test]` view tests.
- `cargo run --example shots`: headless capture of each page against a live gateway into
  `docs/shared/screenshots/desktop_*.png`.
- Live check: stream an answer against the running gateway and assert `done` arrives.
