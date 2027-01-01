# Desktop app UI/UX audit (Phase 47)

Scope: the GPUI desktop app in `desktop/` (about 15,000 lines), read against the native apps people already use for
local and hosted models (LM Studio, Jan, Zed's assistant panel, the Claude and ChatGPT desktop apps) and against the
macOS Human Interface Guidelines (Windows conventions where the code targets Windows).

How to read this: each finding names its root cause, not its symptom, and says where it is in the code as it was
before the change. "Fixed" means the code changed in this phase; the last column says how the fix was checked.
Line numbers in the "Fix" column are in the code after the change.

What was and was not checked is at the end. In short: everything here compiles and the testable logic has unit
tests; the app was started with no gateway and ran without a fault, but nobody looked at it: the tour that takes its
pictures needs a gateway, none was running on the machine, and the rules of the phase forbid starting one.

## 1. Findings

Severity: **S1** loses or corrupts the person's work, or destroys data without asking. **S2** blocks a common task
or a whole class of people (keyboard-only, screen reader). **S3** a platform convention broken, or a dead end with a
workaround. **S4** polish.

| ID | Sev | Finding | Root cause | Where (before) | Fix | Status |
|---|---|---|---|---|---|---|
| D-01 | S1 | An answer still being written was drawn into whichever chat was on screen. Open another chat (or press New chat) while an answer streams, and its text landed in a turn of the new chat with the same position; a new chat also took the old answer's conversation id. | The stream task addressed its turn by position (`turns[ix]`) in a list that `open` and `new_chat` replace; nothing tied the stream to the chat it started in. | `chat.rs` `send` (stream loop), `finished`, `stop` | The chat view has a counter (`view_epoch`) that `open` and `new_chat` advance; a stream keeps the number it started under and writes nothing when the numbers differ (`chat.rs:1408`). It still watches for the end, then reloads the list, shows the finished answer if the person is back in that chat, or says "The answer in your other chat is ready." (`chat.rs:1515`). The sidebar dot follows the stream's own chat. | Fixed. Compiled; not exercised against a gateway. |
| D-02 | S1 | Deleting a knowledge base, deleting a shared room and removing a downloaded model (several GB) happened on one click, with no question and no undo. | Each button called the `DELETE` request directly; only chat deletion had a guard (6 s Undo). | `pages/knowledge.rs` `delete_base`; `pages/rooms.rs` `delete`; `pages/models.rs` "Remove" | A shared `ui::confirm` (`ui.rs:63`) asks in the system's own dialog, names what is lost, and runs only on the confirming button. Used by all three (`knowledge.rs:174`, `rooms.rs:278`, `models.rs:833`). | Fixed. Compiled. |
| D-03 | S2 | No control could be reached with the keyboard: no Tab order, no focus ring, no Enter/Space on buttons. A screen reader saw unnamed boxes. | Every button is a bare `div().on_click(..)`; nothing set a tab stop, a focus style, a role or a label, and no Tab binding existed. GPUI supports all four. | `ui.rs` `button`, `icon_button`; every page's hand-made clickable `div` | `ui::reach` (`ui.rs:52`) makes an element a tab stop with a 2 px ring (shown only for keyboard focus), the Button role and a spoken label; a mouse click still leaves the caret in the message box. `button` and `icon_button` use it, so every page gets it; also the rail, chat rows and their menus, mode pills, chips, welcome cards, code "Copy", Settings switches and segments, toast actions. Tab and Shift+Tab are bound (`app.rs:1111`). | Fixed for shared buttons and Chat/Settings/rail. **Partial**: hand-made clickable rows in Learn, Knowledge (base list), Files (tree), Rooms (room list) and Models are still mouse-only. |
| D-04 | S2 | The command palette could not be walked with the arrow keys: Up existed, Down did nothing, so only the first match could be run from the keyboard. The `/` and `@` lists in the message box had no keyboard selection at all, and Enter on `/qu` was an error. | The input emitted `UpAtTop` only; there was no Down event, and a single-line input swallowed Down as "go to the end". | `input.rs` `down`; `app.rs` `open_palette`; `chat.rs` composer subscription | New `InputEvent::DownAtBottom` and a `list_nav` switch that hands both arrows to the owner. The palette uses it (`app.rs:586`); the message box turns it on while its list shows, highlights a row, and Enter takes it unless a whole command is already typed (`chat::pick_suggestion`, `chat.rs:100`, unit-tested). | Fixed. Logic unit-tested. |
| D-05 | S2 | When the gateway was not running, the app looked empty but normal: "Your chats appear here" turned into one grey line, the welcome screen invited questions, and the only sign was a 9 px dot with a tooltip. When the gateway came up later (always the case when the app starts its own), nothing loaded until the app was restarted or each page revisited. | Health was a dot, polled every 15 s, with no consequence: no page listened to it. Each page loaded once, at creation. | `app.rs` `check_health`, `render_rail`; every page's `load` | A strip across the top of every page says what is wrong in plain words and what to do, with **Try again** and **Settings** (`app.rs:799`); the words differ for "starting", "not running here" and "nothing answers at that address" (`app::offline_text`, unit-tested). Health is checked every 3 s while away and every 15 s while there (`app.rs:195`), and on the change from away to there every open page reloads (`set_health`, `app.rs:238`). | Fixed. Text unit-tested; behaviour compiled only. |
| D-06 | S2 | A request to a gateway that accepted the connection and then hung never ended: the page waited for ever, with no message. | The HTTP client had a connect timeout (5 s) and no overall one. | `net.rs` `Net::new`, `call`, `get_bytes` | Every JSON request has a limit (60 s to read, 300 s for work the models do), the health check 4 s (`net.rs:157`, `net.rs:165`); the timeout message says what probably happened. Answer streams and uploads keep no limit: the person stops them. | Fixed. Unit test on the limits. |
| D-07 | S3 | No Edit menu: Cut/Copy/Paste/Undo/Select All were not in the menu bar (macOS shows them greyed or missing, and the system's own Edit items such as dictation and emoji had nowhere to live). No Window menu, no Help menu, no About, no Hide / Hide Others / Services. Cmd+W, Cmd+M and Cmd+H did nothing. | `main.rs` declared four menus by hand and never the standard ones. | `main.rs` `set_menus` | The standard macOS set: app menu (About, Settings…, Services, Hide, Hide Others, Show All, Quit), File (with Close Window), Edit (wired to the text box's actions with their OS roles), View, Go, Window (Minimize, Zoom), Help (Keyboard Shortcuts) (`main.rs:54`). Cmd+W/M/H are bound on macOS only. | Fixed. Compiled; not looked at on screen. |
| D-08 | S3 | "System" theme followed the system only at start: switching macOS to dark while the app ran did nothing until the theme setting was touched. | The theme was computed from the window's appearance in `refresh_theme`, which ran on start and on a settings change; nothing observed the appearance. | `app.rs` `refresh_theme`; `theme.rs` `for_pref` | `observe_window_appearance` re-applies the theme when the setting is System (`app.rs:160`). | Fixed. Compiled. |
| D-09 | S3 | The window always opened 1280 x 820 in the centre of the main screen, whatever the person had arranged. | Size and place were constants; nothing was saved. | `lib.rs` `window_options` | The place is saved 0.6 s after the last move or resize, off the window's thread (`app.rs:278`), and restored if its title strip is still on a screen; a size is brought back into range, and a monitor that is gone means "open centred" (`prefs::restore_bounds`, `prefs.rs:111`, unit-tested). The tour ignores it, so its pictures stay comparable. | Fixed. Logic unit-tested. |
| D-10 | S3 | Toasts never went away in an idle window, and could not be dismissed. | Expiry was checked only when something else redrew the window; no timer existed. | `ui.rs` `push_toast`, `render_toasts` | A timer redraws when a toast's time is up (`ui.rs:305`); a click puts it away; long text wraps at 460 px. | Fixed. Compiled. |
| D-11 | S3 | No Redo. No triple-click. Cmd+Backspace, Shift+Home/End and Cmd+Shift+arrows did nothing. Tab in the code and test editors did nothing. | The hand-built text input implements each editing command itself and these were not written. | `input.rs` | Redo (Cmd+Shift+Z, Ctrl+Y) with the usual rule that typing clears it (`step_history`, `input.rs:535`, unit-tested); triple-click takes the line; delete to line start; select to line start/end; Tab indents four spaces in an editor and moves to the next control elsewhere (`input.rs:449`). | Fixed. |
| D-12 | S3 | The sign-in token was shown in clear text in Settings. | The field was an ordinary text input. | `pages/settings.rs` | The field shows dots until it is clicked (`TextInput::secret`, `settings.rs:40`); the first click only reveals, so a position measured on the dots is never used on the text. | Fixed. Compiled. |
| D-13 | S3 | Dead ends: a failed load showed a red line and no way to retry (Knowledge, Files, Status, chat list); opening a chat showed a blank area until its messages arrived; "Save as Markdown" failed in silence when the gateway was away; "Save and reconnect" said "Saved" whether or not the new address answered. | No shared "failed, try again" pattern; each page printed its error string. | `pages/*.rs` `notice(..)`; `chat.rs` `render`, `export`; `settings.rs` `save_conn` | `ui::notice_retry` (`ui.rs:223`) on Knowledge, Files, Status; a **Try again** under the chat list (`chat.rs:1714`); "Opening the chat…" (`chat.rs:2673`); the export says why it failed and writes the file off the window's thread (`chat.rs:1043`); Settings reports whether the address answers (`settings.rs:115`). | Fixed. Compiled. |
| D-14 | S3 | Menus did not behave like menus: the knowledge-base menu stayed open when clicking elsewhere; Esc closed nothing unless the message box had the caret; clicking a menu's own button to close it reopened it; closing the palette left the keyboard nowhere. | Each popup kept its own boolean and its own, different, closing rules; the press that closed a menu was followed by a click that toggled it open again. | `chat.rs` `render` (mouse-down handler), `kb-chip`, `conv-more`; `app.rs` `open_palette` | One Esc rule for the window, innermost first: shortcut sheet, palette, menus, then stop the answer (`app.rs:527`). A press outside closes both menus and remembers which, so the click that follows does not reopen it (`chat.rs:702`). Closing the palette returns the caret to the message box (`app.rs:514`). | Fixed. Compiled. |
| D-15 | S3 | `/compare` sent while an answer was being written cut that answer off without a word. | `send` replaced the running stream task; only ordinary questions were queued. | `chat.rs` `submit` | It is refused with the reason and the text is put back (`chat.rs:1164`). | Fixed. |
| D-16 | S3 | On Windows, starting the bundled gateway and model servers would open black console windows. | `Command::spawn` without `CREATE_NO_WINDOW`. | `local.rs` `spawn` | The flag is set under `cfg(windows)` (`local.rs:68`). | Fixed. Not built on Windows here. |
| D-17 | S3 | The "Checked" badge and other green text on the light theme read 3.8:1 on their background (4.5:1 is the floor for small text). | The desktop's light `ok` green (`#2F8A47`) had drifted from the Web's (`#237A3B`). | `theme.rs:63` | Same green as the Web; a unit test now holds every text colour to 4.5:1 on its background in both themes, and the focus ring to 3:1. | Fixed. Unit-tested. |
| D-18 | S4 | Copy referred to "Ctrl/Cmd" on both platforms; the code "Copy" button gave no sign that it worked; questions waiting in the queue could not be withdrawn; a table with many columns squeezed each cell to a few letters; the chat's menu button was invisible until hovered even on the open chat. | Small omissions. | `chat.rs` `render_welcome`, composer; `settings.rs`; `markdown.rs` | The platform's own key name; "Code copied"; the waiting chip removes the queue on a click (`chat.rs:2419`); tables over five columns keep 130 px columns and scroll sideways (`markdown.rs:564`); the open chat's row always shows its menu button. | Fixed. |
| D-19 | S4 | A poisoned lock on the connection settings would have taken the app down. | `RwLock::read().unwrap()`. | `net.rs:87` | Reads through the poison (`net.rs:88`). The other `unwrap`/`expect` calls on the app's paths are on constants (regexes, the runtime at start) or guarded by construction; none is on network or file data. | Fixed. |
| D-25 | S2 | Settings quietly undid choices made elsewhere. Pick Thorough with the mode pill, or zoom with Cmd +, then flip any switch in Settings: the mode and the zoom went back to what they were when Settings was first opened. "Answer quickly from now on" in the palette was forgotten at the next start. | Two copies of the settings: the Settings page kept the copy it was created with and sent the whole copy back on every change; changes made through the chat, the zoom keys or the palette never reached it, and the palette changed the mode without saving it. | `app.rs` `apply_prefs`, `zoom`, chat subscription, palette commands; `settings.rs` `commit` | Every change made outside Settings is handed to the Settings page (`Workspace::sync_settings`); the palette's mode commands save like the pills; the window's place is kept by the workspace whatever Settings sends. | Fixed. Compiled. |
| D-20 | S2 | Text in an answer cannot be selected: only the whole answer or a whole code block can be copied. | GPUI's text elements have no selection; the app would need its own selectable text element (as it has its own input). | `markdown.rs` `styled`/`inline_el` | Not done: a selectable, wrapping, styled text element with drag selection across blocks is several days of work and belongs in its own phase. Copy answer and Copy code cover the common cases. | **Open.** |
| D-21 | S3 | No caret blink; drag-selecting text stops at the edge of the box; no right-click menu anywhere (Copy, Paste, Rename…). | Not written in the hand-built input; GPUI has no ready-made context menu. | `input.rs` `mouse_move`, paint | Not done. | **Open.** |
| D-22 | S3 | A chat the person returns to while its answer is still being written shows the stored messages without the answer in progress; the answer appears when it is finished. | The gateway has no way to rejoin a stream in progress; the desktop reloads at the end (see D-01). | `chat.rs` `open` | Needs a gateway change (below). | **Open** (gateway). |
| D-23 | S4 | Settings saves are written on the window's thread (a small JSON file); the Code page polls a run every 2 s for ever if the run's request keeps failing; the app stops the processes it started with a hard kill. | Simple first versions. | `prefs.rs` `save`; `pages/code.rs` `watch`; `local.rs` `stop_all` | Not done; none is visible in normal use. Window-place saves, the frequent ones, are off-thread (D-09). | **Open.** |
| D-24 | S4 | Spacing and type sizes are literals in each page (11.5, 12, 12.5, 13, 13.5, 14, 14.5 px all occur) rather than a scale. | No type or spacing tokens in `theme.rs`; colours are tokens, sizes are not. | all pages | Not done: a rename across 14,700 lines with no test to catch a visual slip, without being able to look at the result in this phase. | **Open.** |

Checked and found sound, so not in the table: nothing blocking runs in `render`; HTTP runs on its own runtime and
comes back over channels; Learn figures are decoded on the background executor; file picking uses the system's
dialogs; chat deletion has a 6 s Undo; drafts are kept per chat and pages keep their state when another page is
shown; scrolling follows the tail of a streaming answer and stops following when the person scrolls up; the window
has a minimum size; the starting gateway is not launched when one already answers.

## 2. Against the best native apps

"Have" means present and working as far as the code and tests show; "partial" is explained; "missing" is missing.

| Capability | LM Studio | Jan | Zed assistant | Claude / ChatGPT desktop | Nafs-Aql desktop, after this phase |
|---|---|---|---|---|---|
| Streamed answers with stop | have | have | have | have | **have** (Stop button, Esc, Cmd+.) |
| Edit and resend, regenerate | have | have | have | have | **have** (last message only: **partial** against apps that edit any turn) |
| Select and copy any text in an answer | have | have | have (it is an editor) | have | **missing** (D-20): whole answer or code block only |
| Markdown, code blocks with copy, tables | have, with syntax colours | have, with syntax colours | have | have, with syntax colours | **partial**: no syntax colouring; maths as Unicode text |
| Full keyboard use, visible focus | partial | partial | have | have | **partial** (D-03): shared buttons, Chat, Settings, rail; lists on four pages are mouse-only |
| Command palette | missing | missing | have | have (Cmd+K) | **have**, arrows and Enter |
| Shortcut list in the app | have | have | have (keymap editor) | have | **have** (Cmd+/, Help menu, Settings); not editable |
| Standard macOS menus and window keys | have | have | have | have | **have** as of this phase (not yet looked at on screen) |
| Window place remembered | have | have | have | have | **have** |
| Follows system light/dark while running | have | have | have | have | **have** |
| Clear state when the engine is not running, and recovery without restart | have (server status, load progress bar) | have | n/a | have (offline banner) | **have**: strip with reason and Try again, pages reload by themselves; **no progress bar** for model loading |
| Model download and choice inside the app | have (best in class: search, quantisation advice, load settings) | have | n/a (provider settings) | n/a | **partial**: Hugging Face search, download with progress, choose per role; a restart is needed to load a chosen model |
| Confirmation before destroying data | have | have | have | have | **have** as of this phase |
| Screen-reader names and roles | partial | partial | partial | have | **partial**: roles and labels on controls through `reach`; text of answers is plain text nodes, untested with VoiceOver |
| Right-click menus | have | have | have | have | **missing** (D-21) |
| Several windows, or a chat in its own window | have | missing | have | have (pop-out, quick-ask window) | **missing**: one window |
| Global quick-ask hotkey, menu-bar item | missing | missing | missing | have | **missing** |
| Drag a file onto the window to attach | have | have | have | have | **missing**: picker only |
| Attach images to a question | have (vision models) | have | have | have | **missing** (text files only; the models are text models) |
| Things the others do not have | | | | | Quick/thorough routing shown per answer; "Checked" answers against a test, an expected answer or a JSON format; compare quick and thorough side by side; `@base` one-off knowledge questions; a built-in course with animated scenes |

Honest summary: before this phase the app was a faithful port of the Web UI's features with a native shell that
ignored most of what makes an app feel native: keyboard reach, menus, window memory, system theme, an honest offline
state, guarded deletion. Those are now in place in code. It is still behind the four named apps in three ways a
daily user will meet: text in answers cannot be selected, there are no right-click menus, and there is one window.
It is ahead of them only in what the engine underneath offers, not in the craft of the shell.

## 3. What the gateway would have to change

None of the fixes above needed a gateway change. These would let the open items close:

1. **Rejoin an answer in progress** (D-22): `GET /v1/conversations/{id}/stream` that replays the events of a
   running answer from its start (or from an event id), so a chat reopened mid-answer shows it live. The Web UI
   has the same gap.
2. **Model load progress** for the offline strip: `/healthz` (or `/v1/system`) reporting, per role,
   `starting | loading (percent) | ready | failed (reason)`, so "starting" can be a progress bar and a failed
   model load can be said in words instead of "not answering".
3. **Switch models without a restart**: an endpoint that reloads a role's model, so "Chosen. Restart the app to
   load it." in Settings can go.
4. **A lighter health check with identity**: `/healthz` returning the product name and version, so the app can tell
   "another program is on port 8080" from "Nafs-Aql is running".

For the Web UI (owned elsewhere in this phase): its `--ok` green is already the accessible one; no change needed.

## 4. What was verified, and how

- `cargo check --all-targets`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` in
  `desktop/`: results are in the phase report.
- New unit tests: `chat::tests::enter_takes_the_highlighted_suggestion_unless_a_command_is_complete`,
  `input::tests::undo_and_redo_swap_states`, `prefs::tests::the_window_reopens_where_it_was_if_that_is_still_on_a_screen`,
  `net::tests::requests_have_a_time_limit`, `app::tests::the_offline_strip_says_what_to_do`,
  `app::tests::every_shortcut_in_the_list_is_bound`, `theme::tests::text_is_readable_on_its_background_in_both_themes`.
- The built app was started twice with no gateway (`NAFS_DESKTOP_NO_LAUNCH=1`, its own settings folder), left for
  about 14 s and closed: no panic, nothing on stderr, and the settings file it wrote held the window's place
  (`"window": [384, 136, 1280, 820]`), so D-09's save path runs in the real app. That is all the launch shows.
- **Not verified**: how any of it looks. The tour (`--features tour`) needs a gateway on `127.0.0.1:8080`; none was
  running and this phase may not start one. The tour's step names were not changed, and no element the tour drives
  was renamed, but the tour itself was not run. The first thing to do with a gateway up is to run it and
  `scripts/ui_parity_check.py`, then walk the keyboard path by hand: Tab through Chat, open and close each menu with
  Esc, resize and reopen, switch the system theme, stop the gateway and start it again.
