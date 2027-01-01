# OpenBot (CopilotKit): chat and desktop UI assessment for Nafs-Aql

Date 2026-12-20. Source: `third_party/openbot`, github.com/CopilotKit/OpenBot at commit `7395217` (package
version 1.3.1). Code was read only; nothing was installed or run. Nafs-Aql references are to
`rust/crates/nafs-web/assets/app.js` (2889 lines), `render.js`, `app.css` and the gateway routes in
`rust/crates/nafs-gateway/src`.

## 1. What OpenBot is

OpenBot is CopilotKit's "workspace for AI coworkers": a multi-user, multi-agent chat product with Bots that browse,
use tools (MCP, Composio, Arcade), ask for approval, run routines, remember, and draw interactive results. It ships as
a web app, a Tauri desktop app (Mac, Windows), an Expo mobile app, a browser extension, and Slack/Teams frontends,
all talking to one backend.

### 1.1 Repository layout

| Folder | What it is |
|---|---|
| `app/` | The web app: React 19 + Vite, TanStack Router/Query, Tailwind 4, shadcn-style primitives on Base UI, Hugeicons. 1032 `.tsx` files. Chat lives in `app/src/components/channels/` (`channel-chat.tsx` 5206 lines, `chat-transcript.tsx` 5027 lines, `composer/composer.tsx` 3022 lines). |
| `app/src/lib/copilot/` | The CopilotKit client wiring: `provider.tsx` mounts `CopilotKitProvider` (`@copilotkit/react-core/v2`) and registers frontend tools (approvals, plan, memory, artifacts, coding, computer, handoff, generative UI). |
| `app/src/skins/` | Three alternative app frames (`opendots`, `openduet`, `openfuse`) over the same screens, chosen in a skin picker. |
| `api/` | OpenAPI 3.1 (`api/openapi/*.yaml`, bundled to `api/openapi.yaml`) and AsyncAPI (`asyncapi.yaml`) descriptions; clients are generated with orval into `app/src/lib/api/generated`. |
| `agent-*/` (15 folders) | One AG-UI Bot harness per framework: ADK, AG2, Agno, Antigravity, Claude Agent SDK, CrewAI, LangGraph (Python AG-UI and TypeScript), Langroid, LlamaIndex, Mastra, Microsoft Agent Framework, Pydantic AI, Strands (two). Each is a Docker image exposing an AG-UI endpoint. |
| `desktop/` | Tauri 2 shell. `desktop/src/` is a small React app of setup screens (provider picker, local Intelligence, updates); `desktop/src-tauri/src/main.rs` (33 149 lines) installs and supervises the local backend (Podman or Docker, a local CopilotKit Intelligence on k3d), then shows the OpenBot web app in the system webview. |
| `shared/` | TypeScript (and a little Python) shared by every frontend: prompts, attachment rules, approval words, AI provider list, plan schema. |
| `tokens/` | Design-token generator: `tokens/src/scheme.ts` is the single source of colours; `bun run tokens:generate` writes them into `app/src/theme.css` and the mobile theme. |
| `mobile/`, `extension/`, `management-agent/` | Expo app, browser extension (content/offscreen/main-world scripts), and the admin agent. |

The **server is not in this checkout**. `backend-images.env` pins `OPENBOT_BACKEND_TAG=v1.2.25`, and every way of
running from source pulls the prebuilt `ghcr.io/copilotkit/openbot` image (server and per-Bot computer). The docs
describe it as a Hono API server with PostgreSQL, object storage, a computer supervisor and the CopilotKit runtime at
`/api/copilotkit` (`docs/architecture.md`).

### 1.2 How the chat UI talks to agents

AG-UI, through CopilotKit (`app/package.json`: `@ag-ui/client` and `@ag-ui/core` 1.0.5, `@copilotkit/react-core`
1.92.0). The flow in `docs/architecture.md`, "Runtime flow":

1. The app opens a channel or a direct Bot session and posts the turn to the CopilotKit runtime on the server
   (relative URL, session cookie, no API key in the browser: `app/src/lib/copilot/provider.tsx`).
2. The runtime forwards the turn to the Bot's AG-UI endpoint (a built-in Bot in the server, or any external agent).
3. The browser registers frontend tools for the run (`useFrontendTool`, `useHumanInTheLoop` in
   `lib/copilot/bot-tools.tsx`, `approval-tools.tsx`): approvals, questions to the person, plan checklists, generative
   UI components (A2UI: charts, tables, breakdowns, media in `lib/copilot/a2ui-*.tsx`).
4. Run events are written to a CopilotKit Intelligence thread and reach the app over Intelligence's realtime gateway
   socket; a run in progress is replayed from its start, so a reload or second tab shows all of it
   (`lib/copilot/reconnecting.ts`, `live-thread-updates.ts`, `replay-rebuilds.ts`).

The rule in `AGENTS.md` that "every Bot gets what a built-in Bot gets" means all UI affordances (tools, approvals,
asking, generative UI) are expressed as AG-UI tool calls, never as private channels.

### 1.3 Licence and what it means for porting

`LICENSE` is **MIT** (Copyright 2026 CopilotKit). Code from this repository can be copied, adapted and relicensed
inside Nafs-Aql, provided the copyright and permission notice travel with any substantial portion. Two limits:

- **CopilotKit Intelligence is separately licensed** (README, "Open source, local operation, and licensing"): free
  local licence for personal use, trial or paid for Kubernetes. Threads, memory and Learning live there. Nothing that
  depends on Intelligence can be ported; we port the UI behaviour and build it on Nafs-Aql's own store.
- **Practical portability is low for code, high for behaviour.** The app is React/TSX on CopilotKit hooks; Nafs-Aql's
  Web UI is vanilla JS and the desktop client is GPUI. What transfers is algorithms and UX rules (paced reveal, follow
  intent, queue semantics, hotkey registry, zoom levels) and the design tokens. The one block of directly reusable
  Rust is `desktop/src-tauri/src/speech.rs` + `speech/macos.rs` + `speech/sapi.rs` (on-device dictation, ~1650 lines,
  `objc2-speech`, `windows` crates). If any of it is copied verbatim, add the MIT notice to a `THIRD_PARTY_NOTICES`
  entry and keep the file header attribution.

Cloud dependence: model access is through provider keys (OpenAI, Anthropic, Gemini, OpenRouter, or an
OpenAI-compatible endpoint, `shared/ai-providers.ts`); voice calls need OpenAI Realtime or Grok Voice
(`app/src/lib/voice/session.ts`); connectors (Composio, Arcade) are hosted services. Those are skipped below.

## 2. Inventory of chat and desktop features

Paths are relative to `third_party/openbot`.

| # | Feature | What OpenBot does | Where |
|---|---|---|---|
| 1 | Thread list | Sidebar roster of conversations, virtualised, paged; unread shown bold; per-row right-click menu Pin, Rename, Move to..., Delete; compact or detailed list (preference) | `app/src/components/app-sidebar/channel.tsx`, `conversations-panel.tsx`, `virtual-roster.tsx`, `components/settings/message-list-preference.tsx` |
| 2 | Pin conversation | Pin/Unpin in row menu and in the conversation's side panel | `components/channels/conversation-actions.tsx`, `lib/channels/mutations.ts` |
| 3 | Rename, delete, move | Dialogs with confirmation; delete names the conversation | `components/channels/rename-conversation-dialog.tsx`, `delete-conversation-dialog.tsx`, `move-conversation-dialog.tsx` |
| 4 | Conversation search | Server search of names and recent messages, paged, from two characters, debounced | `components/navigation/command-menu.tsx` (`channelSearchInfiniteQueryOptions`) |
| 5 | Command palette | Cmd/Ctrl+K; pages, Bots and conversations; navigation only, never an action with side effects | `components/navigation/command-menu.tsx` (579 lines) |
| 6 | Streaming rendering | Paced reveal: words released at a steady pace a little behind arrival, with a floor and a catch-up budget, last word held until the stream pauses | `components/channels/paced-reveal.ts`, `lib/typed-reveal.ts` |
| 7 | Follow intent | Auto-follow stops on any upward wheel/key/touch/scrollbar or text selection; resumes near the end, on a button, or on send; content growth never counts as the person | `components/channels/follow-intent.tsx`, `components/ui/message-scroller.tsx` |
| 8 | Markdown, code, maths | Streamdown 2 with Shiki loaded lazily at the first code block; KaTeX; Mermaid; fenced diffs drawn as diffs; tables with Copy and Download | `lib/markdown.tsx`, `lib/markdown-table.tsx`, `lib/math-plugin.ts`, `components/channels/diff-view.tsx`, `bot-markdown.css`, `typeset.css` |
| 9 | Message actions | Copy on replies (always on the newest, on hover for earlier ones) and on the person's own message (hover). No regenerate, no edit, no branch, no thumbs on chat replies | `components/channels/chat-transcript.tsx` (around lines 1842-2146), `components/copy-button.tsx` |
| 10 | Thinking and run status | "Thinking" shimmer inline in the last step; "Retrying in 8s, attempt 2/10"; model fallback note; parts-not-loaded note | `components/channels/run-status.tsx`, `lib/copilot/reconnecting.ts`, `model-fallback.ts` |
| 11 | Tool-call cards | A "Worked for ..." fold per turn listing tool rows; coding cards (diffs, commands); browser activity; subtasks; generated images | `components/channels/tool-activity.tsx` (2358 lines), `tool-line.tsx`, `turn-steps.tsx`, `coding-tool-cards.tsx`, `subtask-step.tsx`, `browser-activity.tsx` |
| 12 | Plan checklist | `update_plan` drawn as one checklist per turn, filling in place, folded when the answer is in | `lib/copilot/plan-tool.tsx`, `components/channels/plan-turns.ts` |
| 13 | Generative UI | A2UI surfaces (chart, table, BI breakdown, markdown, media, text field) drawn in the chat or in a canvas | `lib/copilot/a2ui*.tsx`, `generative-ui.ts`, `sandboxed-frame.tsx` |
| 14 | Canvas | Rich answers in a panel beside the chat; opens itself, compact entry in chat, updated in place by follow-ups, full screen on phones | `components/channels/canvas.tsx`, `canvas-panel.tsx` |
| 15 | Artifacts | Versioned documents/pages with viewer, sharing, comments, presence, exports, print | `components/artifacts/`, `lib/artifacts/` |
| 16 | Approvals and questions | Human-in-the-loop cards for actions; questionnaire drawer; "Needs you" board | `lib/copilot/approval-tools.tsx`, `components/ui/questionnaire.tsx`, `components/approvals/`, `components/needs-you/` |
| 17 | Composer | Prompt-area editor with `@` mentions (Bots, people) and `/` commands (skills as chips); Enter sends, Stop while running; auto-collapse | `components/channels/composer/composer.tsx`, `triggers.tsx`, `draft.ts`, `collapse.tsx` |
| 18 | Queue while busy | Messages typed during a turn are parked and sent as one follow-up turn when the run settles (success or Stop); per conversation, survives reload; restored if the drain fails | `composer/queue.ts`, `queue-store.ts` |
| 19 | Saved drafts | Unsent words and staged files kept per conversation across switches and reloads | `composer/saved-draft.ts`, `kept-first-message.ts` |
| 20 | Attachments | Pick, paste, drop; long pasted text becomes a file; rejection reasons; strip with previews; PDF viewer; per-conversation Files and links panel | `composer/attachment-strip.tsx`, `pasted-text.ts`, `rejected-files.tsx`, `channels/file-viewer.tsx`, `pdf-pages.tsx`, `conversation-files.tsx` |
| 21 | Model picker | Combobox of connected providers and models with effort level and "thinks" marks; simple variant | `composer/model-picker.tsx`, `model-picker-simple.tsx`, `lib/models/` |
| 22 | Agent picker | Bot switcher in the composer; Bot roster; templates | `composer/bot-switcher.tsx`, `components/bots/` |
| 23 | Dictation | With a server transcription provider, recorded and sent; without one, on-device: Web Speech API in browsers, the desktop shell's recogniser in OpenBot Desktop; live waveform | `lib/dictation/live.ts`, `composer/dictation-controls.tsx`, `components/ui/live-waveform.tsx`, `desktop/src-tauri/src/speech.rs` |
| 24 | Voice calls | Realtime voice over WebRTC/WebSocket to OpenAI Realtime or Grok Voice | `lib/voice/`, `components/channels/voice-call-widget.tsx` |
| 25 | Keyboard shortcuts | One registry (`HOTKEYS`) with Mac variants and desktop-only extra combos; listed in Settings; `aria-keyshortcuts`; mouse back/forward buttons in Desktop | `lib/hotkeys/hotkeys.ts`, `app-hotkeys.tsx`, `use-hotkey.ts`, `type-to-focus.ts`, `components/settings/keyboard-shortcuts.tsx` |
| 26 | Settings | Personal and admin areas: providers, memory, skills, notifications, sessions/devices, usage, appearance | `app/src/routes/_authed/settings/`, `components/settings/` |
| 27 | Theming | Light/dark/system in this browser; tokens generated from one scheme; skins | `components/theme-provider.tsx`, `components/settings/theme-row.tsx`, `tokens/src/scheme.ts`, `app/src/skins/` |
| 28 | Onboarding | Multi-step setup (about, apps, preferences, first task), starter tour, starter suggestions | `components/onboarding/`, `components/starter-tour/` |
| 29 | Empty states | `Empty` primitive over a dot-matrix pattern (`--empty-pattern`) | `components/ui/empty.tsx`, `app/src/assets/patterns/` |
| 30 | Notifications | Web push and OS notifications when a Bot replies while the app is out of sight; offer row to turn them on | `lib/notifications/reply-notice.ts`, `components/notifications/notify-prompt.tsx`, `lib/web-push/`, Tauri `tauri-plugin-notification` |
| 31 | Turn rail | A mark per turn in the right margin; hover previews the turn; click jumps (wide panes only, three turns or more) | `components/channels/transcript-rail.tsx` |
| 32 | Connection and version banners | Reconnecting, new version, update ready, licence | `components/layout/connection-banner.tsx`, `new-version-banner.tsx`, `update-banner.tsx` |
| 33 | System tray | Orb icon; Show Window, Status..., Settings..., About, Quit, plus Sign Out and Open Log Folder when connected | `desktop/src-tauri/src/tray.rs`, `main.rs` (line ~16195 `tray_entries`) |
| 34 | Native menus | File > New Conversation, OpenBot > Settings..., View > zoom; quit shortcut | `desktop/src-tauri/src/page_menu.rs`, `quit-shortcut.js` |
| 35 | Zoom | Persisted levels 90, 100, 110, 125, 150, 175, 200 % for every window | `desktop/src-tauri/src/zoom.rs`, `zoom-shortcut.js` |
| 36 | Single instance, deep links, window state | `openbot://` scheme; second launch focuses the window; size and position kept | `tauri.conf.json` (`schemes`), Cargo deps `tauri-plugin-single-instance`, `-deep-link`, `-window-state` |
| 37 | Auto-update | Tauri updater with signed artifacts; in-app offer | `tauri-plugin-updater`, `desktop/src/UpdateOffer.tsx`, `CheckForUpdates.tsx`, `docs/desktop-updates.md` |
| 38 | Global hotkey | None (no global-shortcut plugin) | - |
| 39 | MCP and tools | Connections to MCP servers, Composio, Arcade; per-Bot grants; policy (Cedar) and audit | `routes/_authed/_app/connections.*`, `admin/plugins/`, `docs/architecture.md` |
| 40 | Memory | Memories list, sources, import; Bots call `manage_memory`; stored in Intelligence | `components/memory/`, `routes/_authed/_app/memory.tsx`, `lib/copilot/memory-tool.tsx` |
| 41 | Sharing and export | Shared conversations, group chats with people, artifact sharing and exports | `lib/shared-conversations/`, `components/channels/group-chat.tsx`, `lib/artifacts/exports.ts` |
| 42 | i18n | None: English strings inline, no i18n library | - |
| 43 | Accessibility | `aria-live` in 32 files, `aria-keyshortcuts`, focus moves on route change, reduced motion via Motion config | `lib/hotkeys/hotkeys.ts` (`hotkeyAriaShortcuts`), `components/settings/ai-connection-chooser.tsx` |

## 3. Scoring

Columns: **In Nafs-Aql?** is evidence from `app.js` (line numbers). **Verdict**: KEEP (Nafs already has it, no
change), PORT (take the behaviour as is), ADAPT (take it, reshape for local S1/S2), SKIP. **Cloud?** is whether
OpenBot's version needs a cloud key or hosted service.

| Feature | In Nafs-Aql? | Verdict | Pri | Cloud? | Reason |
|---|---|---|---|---|---|
| Thread list, day groups | Yes: `#convList` with Today/Yesterday groups (1418-1426) | KEEP | - | No | Already grouped and keyboard reachable |
| Rename | Yes: thread menu `tbRename` (1438-1442), `PATCH /v1/conversations/{id}` | KEEP | - | No | |
| Delete with undo | Yes: `deleteConvSoon` 6.5 s undo toast (1212-1216) | KEEP | - | No | Better than OpenBot (no undo there) |
| Pin conversation | No | PORT | P0 | No | Needs `pinned` on the conversation row |
| Row context menu | No (open, download, delete buttons only, 1422) | PORT | P1 | No | Right-click and a "..." on each row |
| Search messages, not only titles | Partial: client filter of titles (1419) | ADAPT | P0 | No | Server search over messages; list is capped at 200 (`list_conversations(200)`) |
| Command palette | Yes: pages and actions (643-672) | ADAPT | P1 | No | Add conversations, knowledge bases, files |
| Paced streaming reveal | No: tokens drawn as they arrive with a caret (1052) | PORT | P0 | No | CPU decoding is bursty; pacing reads as writing |
| Follow intent | Partial: follows if within 160 px (1315), Latest button (1329-1330) | ADAPT | P0 | No | Stop following on scroll-up or selection |
| Markdown, code copy, maths, diagrams, charts | Yes: `render.js` (code `copy` 646-652, MathML, Mermaid subset, Nivo charts with Save CSV/SVG/PNG) | KEEP | - | No | Nafs is ahead on charts |
| Copy reply | Yes: `data-a="copy"` (966) | KEEP | - | No | |
| Regenerate | Yes: `nafs-regen` (1411) | KEEP | - | No | OpenBot lacks it |
| Edit and resend | Yes: `editUser` + `rewind_to` (1399-1409, 1474) | KEEP | - | No | OpenBot lacks it |
| Branch conversation | No | SKIP | P2 | No | Neither has it; rewind covers the need |
| Feedback thumbs | Yes: `/v1/replies/{id}/feedback` (998-1001) | KEEP | - | No | |
| Thinking fold | Yes: `fold reason` (1044-1045) | KEEP | - | No | |
| Run status wording (retry, fallback) | Partial: `retry` and `degraded` logged (1013-1014), badge "Quick only" (1033) | ADAPT | P1 | No | Say it in the line under the answer while it runs |
| Tool/step activity fold | Partial: Routing toolcard (64), journey in Advanced (1333) | ADAPT | P1 | No | Plain-mode "Worked for" line over phases, checks, retrieval |
| Plan checklist | No (code harness shows run status, 757) | ADAPT | P2 | No | For `/v1/harness/runs/{id}` steps |
| Generative UI (A2UI) | Partial: chart JSON blocks drawn by `render.js` (535-585) | SKIP | - | No | Fenced chart specs already cover the local models' needs |
| Canvas side panel | No (figures Expand in place, 385-388) | ADAPT | P2 | No | Long code, charts, exported docs beside the chat |
| Artifacts with sharing/comments | No | SKIP | - | Server | Multi-user cloud workspace feature |
| Approvals, questions | No | ADAPT | P2 | No | Only for code harness and memory writes |
| `@` and `/` triggers in composer | No (`/` only focuses the box, 1521) | ADAPT | P1 | No | `/quick`, `/thorough`, `/check`, `/kb`, skills |
| Queue while busy | No: send refused with a toast (1455-1456) | PORT | P0 | No | Slow S2 makes this matter more than in OpenBot |
| Saved drafts per conversation | No: one global `chatDraft` hand-off (1189, 1529) | PORT | P1 | No | |
| Attachments pick/paste/drop | Yes: `attachFiles`, drop zone, paste (1341-1371), `/v1/parse` | KEEP | - | No | |
| Long paste becomes a file | No | PORT | P2 | No | Keeps the box usable |
| Files and links panel | No | ADAPT | P2 | No | Uploads, cited KB passages, exports |
| Model picker | Yes, as answer modes: Auto/Quick/Thorough/Compare (1245) and KB chip (1247) | KEEP | - | Yes in OpenBot | Provider keys are cloud; Nafs modes are the right abstraction |
| Agent/Bot picker | No | SKIP | - | Server | One assistant; Rooms cover multi-person |
| Dictation, on-device | No | PORT | P2 | No (on-device path) | Web Speech API in browser; port `speech.rs` to GPUI |
| Voice calls | No | SKIP | - | Yes | OpenAI Realtime / Grok Voice |
| Keyboard shortcuts | Partial: hard-coded `?` table (1522), Cmd+K, Cmd+Shift+O, Esc, `/` | ADAPT | P1 | No | One registry, platform keys, shown in Settings |
| Settings dialog with search | Yes: `openSettings` with `stFind` (487-500) | KEEP | - | No | |
| Theme light/dark/system | Yes: `setTheme` (466-468), Settings | KEEP | - | No | |
| Skins | No | SKIP | - | No | Low value for one product |
| Onboarding, starters | Partial: welcome with 4 starters (1331-1336) | KEEP | - | Yes in OpenBot | OpenBot's onboarding asks for provider keys |
| Empty states | Yes: `.empty` copy throughout (e.g. 1424) | KEEP | - | No | |
| Skeleton loading | Yes (689-690) | KEEP | - | No | |
| OS notification on reply | No: in-app toast only (1483) | PORT | P0 | No | |
| Turn rail | No | PORT | P2 | No | Long chats |
| Connection banner | Partial: status poll (630-633) | KEEP | - | No | |
| System tray | Desktop not built | PORT (desktop) | P1 | No | Show, New chat, Status, Quit |
| Native menus, zoom levels | Desktop not built | PORT (desktop) | P1 | No | Copy the zoom ladder |
| Single instance, deep link `nafs://` | Desktop not built | PORT (desktop) | P2 | No | `nafs://` already names files (Phase 29) |
| Auto-update | Desktop not built | ADAPT (desktop) | P2 | Network | Offline-first: check only when asked |
| Global hotkey | OpenBot has none | ADAPT (desktop) | P2 | No | GPUI can add a quick-ask window later |
| MCP connectors | No | SKIP | - | Mostly | Hosted connectors; local MCP is a separate decision |
| Memory page | Yes: `openMemory` (568-581), Files page with undo (`/v1/memory/diff/{id}/undo`) | KEEP | - | Intelligence | Nafs's is local and undoable |
| Shared conversations | Yes: Rooms over WebSocket (1573 on) | KEEP | - | Server | |
| Export | Yes: JSON (1416), Save as Word/PDF/... via `/v1/export` (1437) | KEEP | - | No | |
| i18n | No (`<html lang="en">`) | SKIP for now | P2 | No | Neither has it |
| Accessibility | Yes: route announce (686-688), `aria-live` chat status (1312-1313), reduced motion (`app.css` 105) | KEEP | - | No | Add `aria-keyshortcuts` with the registry |

Summary: of 54 rows, 21 are KEEP (Nafs-Aql already has them, and is ahead of OpenBot on regenerate, edit-and-resend,
feedback, delete-undo, charts and verification), 12 PORT (pin, paced reveal, queue, drafts, OS notification,
long-paste file, dictation, turn rail, and the desktop tray, menus/zoom and single-instance), 13 ADAPT, and 8 SKIP.
Of the SKIPs, artifacts, agent picker, voice calls and MCP connectors are cloud or multi-tenant; branching, A2UI
generative UI, skins and i18n are skipped on value (rewind, fenced chart specs and one look already cover them).

## 4. UI/UX quality notes for a GPUI theme

OpenBot's look is disciplined and written down (`docs/app-guidelines.md`, "The look"; `docs/design-system.md`).
Values worth copying:

**Type.** Inter Variable at a **15 px base**, Tailwind's scale times 15/16: xs 11.25, sm 13.125, base 15, lg 16.875,
xl 18.75, 2xl 22.5 (page titles), 3xl 28.125, 4xl 33.75 px (`app/src/theme.css`). Conversation text 15 px at line
height 1.5 (`--text-conversation`). Controls, rows, navigation are `sm`; labels, times and counts `xs`; button labels
semibold. Markdown headings in replies are 1.75/1.25/1.125/1/0.875 em with line heights 1.3-1.5 (`typeset.css`).
Nafs-Aql's body is 14 px (`app.css` 26); 15 px for the transcript would read better on desktop.

**Corners.** One base, `--radius: 12px`: controls 9.6 px (`md`), cards and panels 12 px (`lg`), menus, tooltips,
dialogs and the message box 16.8 px (`xl`), pills full. Nafs uses 12/8/9/14 px ad hoc; a GPUI theme should derive all
from one base.

**Lines.** Borders are the text colour at 10 % (light) or 12 % (dark) alpha, so the step is the same on any surface;
hairline 0.5 px on 2x screens. Cards carry a lit top edge (`--border-lit` 6 % light, 20 % dark).

**Shadows.** Only three: none in the page; `shadow-xs` for a pressed control; `shadow-lg` + border for popovers,
menus, toasts; `shadow-2xl` + border for dialogs, the command palette, sheets.

**Palette** (oklch in source; sRGB approximations computed for GPUI):

| Token | Light | Dark |
|---|---|---|
| background | `#FAFAFA` | `#101011` |
| foreground / primary | `#101116` | `#F2F2F4` |
| card / popover | `#FFFFFF` | `#161618` |
| secondary / accent | `#F1F3F7` | `#202022` |
| muted | `#E9EAEE` | `#333335` |
| muted-foreground | `#56585D` | `#A4A4A5` |
| sidebar | `#E0E1E6` | `#09090A` |
| ring (focus, composer glow) | `#5E6AD2` | `#6A77E0` |
| destructive | `#A31526` | `#FF8F8D` |
| success | `#01654C` | `#45D3B0` |
| warning | `#9B3900` | `#FF9E40` |
| in-progress | `#0B49BB` | `#A5C5FF` |

The primary is near-black (light) or near-white (dark), not a brand colour; colour is reserved for state. Nafs-Aql
should keep its teal accent (`--accent:#157378` / `#3DB6BB`) and its fast/slow pair (teal/violet), which carry
meaning (S1/S2), and borrow the neutral ladder and the alpha borders.

**Layout.** Sidebar 16 rem (256 px), icon rail 3.5 rem, 18 rem on phones (`components/ui/sidebar.tsx`). Transcript
column **768 px** (`max-w-3xl`), composer column 672 px plus padding, 16 px side padding
(`components/channels/conversation-columns.tsx`). The person's message is a quiet bubble, max 80 % width, 12 px x 8 px
padding, `rounded-xl`; the assistant's reply is plain text with no bubble (`components/ui/bubble.tsx`). Rows are at
least 60 px with a description, padded 16 px, icons as 16 px glyphs on 32 px tiles. Nafs's column is 860 px
(`app.css` 118); 768 px is a better reading measure for 15 px text.

**Motion.** One strong ease-out `cubic-bezier(0.23, 1, 0.32, 1)`, entrances 200 ms, slides as a spring of 250 ms with no
bounce (`app/src/lib/motion.ts`); history rows never animate as if new (`tool-line.tsx`). Reduced motion respected.

**The composer is the only control that glows** (ring colour while typing); at rest it is a flat card. This is a
good single rule for the GPUI composer.

**Copy style.** Short, plain sentences; errors say what happened and what to do; the same "Copy only on the newest
reply, others on hover" rule keeps long chats calm. Nafs-Aql's copy-lint already enforces a similar plain style.

## 5. Top 12 features to implement in the Web UI and the Desktop UI

Ranked by value to a local, CPU-bound S1/S2 product and by cost. Gateway endpoints are those in
`rust/crates/nafs-gateway/src` (`api.rs` router, `fs.rs`, `kb.rs`, `rooms.rs`). Stream events from
`/v1/chat/stream` are `start`, `phase`, `token`, `decision`, `verification`, `retry`, `degraded`, `done`, `error`
(`nafs-types/src/lib.rs` `StreamEvent::name`).

**1. Paced streaming reveal with follow intent (P0, PORT).** Smiley Core and Peregrine deliver tokens in bursts on 4
cores, and S2 sends nothing during thinking and then a run of text. Keep the `token` events as they are and change
only the drawing: buffer `this.fast`/`this.slow` in `Turn.on` (app.js 1010) and release words on a
`requestAnimationFrame` clock at a floor rate with a catch-up budget, holding back the last partial word until the
stream pauses (OpenBot `paced-reveal.ts`). Replace the 160 px "near" rule (1315) with input-driven following: wheel up,
PageUp, touch drag, or a text selection inside `#msgs` stops following; reaching the end, pressing Latest, or sending
resumes. In GPUI the same state machine drives a `ListState`/scroll handle; the reveal clock is a 16 ms timer on the
view.

**2. Queue follow-ups while an answer is written (P0, PORT).** Today `send()` refuses with a toast while `busy`
(1455-1456); a thorough answer can take minutes. Park messages typed during a run in a per-conversation queue
(localStorage in Web, a file under the app data dir in Desktop), show them as pending chips above the composer with
remove buttons, and when the run's `done` or `error` arrives (or Stop aborts it) send them as **one** turn to
`POST /v1/chat/stream` with the same `conversation_id`. If that send fails, put the messages back. Esc then becomes
"steer": park a correction, press Stop, the correction runs next.

**3. Notify when an answer finishes out of sight (P0, PORT).** The in-app toast for "the answer in your other chat is
ready" (1483) misses the common case of the window being in the background during a long S2 answer. Web: on `done`
while `document.hidden`, show a `Notification` (permission asked from a Settings row, never on load) whose click
focuses the tab and calls `openConv(L.convId)`. Desktop: a native notification from GPUI's platform layer with the
same action, plus a dock/taskbar badge. No server change; the `done` event carries `reply_id`, `reasoning_mode` and
`assurance` for the body ("Thorough answer ready, Checked").

**4. Thread list: pin, context menu and message search (P0, PORT/ADAPT).** Add `pinned: Option<bool>` to the
`Rename` body of `PATCH /v1/conversations/{id}` (api.rs 595-620) and to the stored conversation, return it from
`GET /v1/conversations`, and draw a Pinned group above the day groups (1423). Add a right-click and "..." menu per row
with Pin, Rename, Save as..., Download JSON, Delete (reuse `deleteConvSoon`). For search, add `q` to
`GET /v1/conversations` (search titles and message text in the store, paged) instead of filtering 200 cached titles in
the browser (1419); show the matching line under each result. Desktop reuses the same endpoints.

**5. Composer triggers: `/` commands and `@` sources (P1, ADAPT).** OpenBot's `/` inserts skill chips and `@` names
Bots. Nafs-Aql's equivalents already exist as controls: `/quick`, `/thorough`, `/compare` set `force_mode`;
`/check` opens the verification panel; `/kb <name>` and `@<knowledge base>` set `knowledge` from `GET /v1/kb`;
`/remember <text>` writes a memory file through `POST /v1/fs/write`; skills listed by `GET /v1/fs/ls` on
`nafs://skills` become `/skill-name` chips. Draw a small popup list under the caret (reuse the palette's listbox
code, 643-672). The chips map onto the existing request body (1469-1474), so no gateway change.

**6. Command palette over conversations, knowledge and files (P1, ADAPT).** The palette lists pages and actions only
(643-660). Add sections: recent conversations (5, from `GET /v1/conversations`; from two characters, the `q` search
from item 4), knowledge bases (`GET /v1/kb`, opens `#/knowledge`), and files (`POST /v1/fs/find` or `/v1/fs/search`
over `nafs://`). Debounce 200 ms, keep "navigation only" as OpenBot does: no item deletes or sends. Desktop: the same
palette as a GPUI modal on Cmd/Ctrl+K.

**7. Activity line and run status in plain mode (P1, ADAPT).** Nafs's routing card and station journey are Advanced
only (64, 1333). Give every answer one muted line while it runs and after it ends: "Answered quickly", "Thought it
through for 1 min 40 s", "Checked against your tests", with a fold listing the steps from `phase` (A/L/M/T/X/C),
`decision`, `verification` (each attempt) and knowledge retrieval sources. Put `retry` and `degraded` in that line as
OpenBot's `run-status.tsx` does ("Trying again with the check's feedback, attempt 2", "Careful answers are busy, so
this is a quick answer"). For code runs, render `GET /v1/harness/runs/{id}` steps as a plan checklist.

**8. Saved drafts per conversation (P1, PORT).** Replace the single `chatDraft` hand-off (1189) with a draft store keyed
by conversation id (or `new`): the words, the verification panel contents, the chosen KB and the parsed attachments
(already text after `POST /v1/parse`, so they can be kept). Restore on `openConv`, clear on send. Desktop persists the
same map to disk so a restart keeps it.

**9. One hotkey registry, shown in Settings (P1, ADAPT).** Move the shortcuts now spread over the chat page and the
`?` table (1516-1522) into one list of `{id, label, combo, mac, desktopCombos}` as OpenBot's `lib/hotkeys/hotkeys.ts`,
render the Settings list and the `?` dialog from it, and set `aria-keyshortcuts` on the buttons. Desktop adds platform
keys a browser reserves: Cmd/Ctrl+N new chat, Cmd/Ctrl+, Settings, Cmd+[ / Cmd+] back and forward, mouse buttons 4/5,
and Cmd/Ctrl +/-/0 with OpenBot's zoom ladder (90-200 %, persisted).

**10. Conversation files and links panel (P2, ADAPT).** A side panel listing what a chat used and made: uploads
(from the `splitAttached` blocks in user messages), knowledge passages cited (reply `sources`), answers saved with
"Save as" (`POST /v1/export`), the committed session (`POST /v1/sessions/{id}/commit`, then `nafs://sessions/...`
via `POST /v1/fs/read`), and links in replies. Each item has "Show in chat". Reads `GET /v1/conversations/{id}`; the
Inspector column (`#insp`, 1250) is the natural host in Web, a right split in Desktop.

**11. Canvas beside the chat (P2, ADAPT).** For long code, charts, diagrams and generated documents, draw a compact
entry in the transcript and the full figure in a resizable side panel that follow-ups update in place. Reuse
`render.js` figures (chart, diagram, code) and the existing Save CSV/SVG/PNG and Save as (`/v1/export/formats`,
`/v1/export`). In GPUI this is the right pane of a split, hosting the same chart and diagram renderers the desktop
client needs anyway.

**12. On-device dictation (P2, PORT).** Web: a microphone button only where `SpeechRecognition` or
`webkitSpeechRecognition` exists, words streamed into the box, nothing sent to the gateway (Chrome's recogniser may
use a Google service, so label it and default it off). Desktop: port `desktop/src-tauri/src/speech.rs` and
`speech/macos.rs` (MIT, keep the notice) to the GPUI client: `SFSpeechRecognizer` with `requiresOnDeviceRecognition`
on macOS, SAPI on Windows; check `supportsOnDeviceRecognition` at run time, since the reference Intel i3 Mac may not
offer it for every language, and hide the button when it is false. No cloud key in either path.

### Not recommended

Voice calls (OpenAI Realtime/Grok), provider model pickers, Composio/Arcade connectors, artifacts sharing and
comments, skins, and anything stored in CopilotKit Intelligence. An AG-UI adapter over `/v1/chat/stream` (mapping
`start`/`token`/`phase`/`done` to RUN_STARTED, TEXT_MESSAGE_CONTENT, STEP_STARTED/FINISHED, RUN_FINISHED) would let
OpenBot or any CopilotKit frontend use Nafs-Aql as a Bot, but it serves interoperability, not our own clients; keep it
as a P2 idea.
