# Web UI audit (Phase 47)

Scope: the Web UI in `rust/crates/nafs-web/assets/` (`index.html`, `app.js`, `app.css`, `render.js`, `learn.js`, `learn.css`). It is plain HTML, CSS and JavaScript, has no build step and makes no request to another host; both rules are kept.

Method: the code was read end to end, then measured in a headless Chrome with `scripts/web_a11y_check.py` (written for this audit) before and after the fixes. The script serves the assets itself with canned API answers, so it needs no gateway and no model. Standards used: WCAG 2.2 level AA (1.4.3 contrast, 2.1.2 no keyboard trap, 2.4.3 focus order, 2.5.3 label in name, 2.5.8 target size, 4.1.2 name, role, value).

Line numbers are those of the files after the fixes.

## Result in one table

| | Before | After |
|---|---|---|
| `scripts/web_a11y_check.py` | 43 of 72 checks passed (29 failed) | 81 of 81 checks passed (the script gained 9 checks on the way: label-in-name, the chat menu, drawing during an answer, the service going away, script errors) |
| `scripts/render_test.mjs` | 222 passed | 240 passed |

## Findings

Severity: **High** stops a person from doing something or loses their work; **Medium** makes it hard or fails a WCAG AA rule; **Low** is polish or hardening.

| Id | Sev. | Finding | Root cause | Where | Fix | State |
|---|---|---|---|---|---|---|
| W-01 | High | Escape pressed in a dialog (Settings, a confirmation) also stopped the answer being written behind it. | The Chat page's key handler acted on every Escape; nothing knew what was open on top. | `app.js:792` (`overlayOpen`, `overlayAtKey`), `app.js:1804` | One place records what is on top when a key goes down; page keys do nothing while a dialog, the palette, a menu, a larger figure or a phone drawer is open. | Fixed |
| W-02 | High | On a 360 px phone the bottom bar was 408 px wide: the last link (Learn) was off the screen and could not be reached. | Rail links had a fixed minimum width. | `app.css` Phase 47 block (line 954 on) | Links share the width (`flex:1 1 0; min-width:0`), labels shorten with an ellipsis. | Fixed |
| W-03 | High | When the service was away, each page failed in its own way and nothing said what to do; Files and Learn had no way to try again; a failed question had no retry. | No shared idea of "the service is away"; three copies of `fetch` with their own error text; no time limit on any request. | `app.js:230` (`api.send`), `app.js:755` (`NET`, `netBanner`), `app.js:1277`, `learn.js:66`, `index.html` (`#netBar`) | One request path (access key, time limit, one more try for a read, errors as sentences) used by every call, upload and download; a banner under the top bar for "cannot reach the service" and "no model is ready" with *Try now* and *Choose or download models*; faster checks while away; a page that failed loads again by itself on reconnect; *Try again* beside a failed answer and on Files and Learn. | Fixed |
| W-04 | Medium | Thumbs up/down, the send button and the palette box had no accessible name (a `title` only). | Names were left to tooltips. | `app.js:839`, `1464`, answer actions in `Turn` | `aria-label` on each; the thumbs also say whether they are pressed (`aria-pressed`). | Fixed |
| W-05 | Medium | Light theme: green "Checked" text was 3.81:1 on its tint and 4.33:1 on white. | `--ok` too light. | `app.css` `:root` | `--ok` is `#237A3B`. | Fixed |
| W-06 | Medium | The row of actions under an answer was 3.09:1. | The row was drawn at 75 % opacity until pointed at. | `app.css` `.actions` | Opacity removed. | Fixed |
| W-07 | Medium | Dark theme: every placeholder was 3.69:1. | Browser default placeholder colour. | `app.css` `::placeholder` | Placeholders use the `--faint` token at full opacity. | Fixed |
| W-08 | Medium | Learn: track and lesson letters were 1.92 to 3.80:1. | Text used the figure palette, which is chosen for fills. | `learn.css` `.l-track-ix`, `.l-card-ix` | Colour mixed with the text colour; the palette itself is unchanged because the figures use it. | Fixed |
| W-09 | Medium | Dark theme: small grey text on a selected row was 4.32:1. | `--faint` is tuned for the plain surface, not the tinted one. | `app.css` (last rule) | Selected rows use `--muted` for small text. | Fixed |
| W-10 | Medium | The `?` shortcut sheet opened only on Chat; the palette's "Keyboard shortcuts" entry went to Chat and sent a made-up key press. | The sheet lived inside the Chat page. | `app.js:796` (`openShortcuts`) | One global sheet and one global `?` key, on every page; the sheet says what Escape does. | Fixed |
| W-11 | Medium | Nine kinds of control were under 24 by 24 px (code *Copy*, icon buttons, knowledge-base picker, privacy button, toast buttons, toggles, a 13 px checkbox). | No shared minimum. | `app.css` Phase 47 block | A 24 px minimum on each. Numbered source marks inside a sentence stay small, under the inline exception of 2.5.8. | Fixed |
| W-12 | Medium | The status pill and the brand were `div`s made clickable. | Not real buttons. | `index.html`, `app.js` (pill and brand handlers) | Both are `button`s; the pill's name starts "Service status:". | Fixed |
| W-13 | Medium | Menus (the chat's three dots, the room menu) did not close on Escape, did not take the focus when opened and had no arrow keys. | Each menu wired by hand. | `app.js` after `openShortcuts` | One handler: focus moves in, Escape closes and returns the focus, Up/Down/Home/End move, a click elsewhere closes. | Fixed |
| W-14 | Medium | While an answer was written, the whole answer was parsed and its HTML replaced about seven times a second: a selection was lost, an opened table or a chart was rebuilt, and the cost grew with the length of the answer. | `Turn.render` set `innerHTML` of the whole answer on each tick. | `app.js:1260`, `render.js:701` (`stableCut`) | The answer is drawn in two parts: blocks that are finished (drawn once, left alone) and the block in progress (the only part redrawn). The finished answer is drawn whole once at the end. | Fixed |
| W-15 | Medium | A stray U+0000 in an answer or a document crashed the renderer (`TypeError`), so the answer did not show. | The renderer uses U+0000 to U+0002 as its own markers and did not remove them from what came in. | `render.js:719`, `749` | Removed on the way in; an unknown marker is skipped. | Fixed |
| W-16 | Medium | `\not` in a formula produced a broken tag that swallowed what followed. | A malformed `<mo>` in the output. | `render.js:121` | The named sign where there is one (≠, ∉, ...), a combining slash otherwise. | Fixed |
| W-17 | Medium | A flowchart written `A-->B` (no spaces, as models often write it) lost its arrow and showed one box. | The id pattern took the dashes of the arrow. | `render.js` (id pattern of the flowchart reader) | A dash belongs to an id only when a letter or digit follows. | Fixed |
| W-18 | Low | Two diagrams in a page shared the ids `mm-arrow`, `mm-cross`, `mm-dot`, `mm-open`. | Fixed marker ids. | `render.js:591` (`ownIds`) | Ids carry a hash of the diagram's text. Two identical diagrams still share ids; they are the same markers, so nothing is drawn wrongly. | Fixed, with that remainder |
| W-19 | Low | Decorative icons were read by screen readers as unnamed graphics. | No `aria-hidden` on SVGs. | `app.js:43`, `index.html` | Every icon is hidden; the two data charts of Insights have a role and a label. | Fixed |
| W-20 | Low | Form controls and scrollbars stayed light in the dark theme. | `color-scheme` not declared. | `app.css`, `index.html` | Declared for both themes. | Fixed |
| W-21 | Low | Table buttons were named differently from the words they show ("Copy table" named "Copy the table, to paste..."), which breaks voice control (2.5.3). | `aria-label` replaced the visible words. | `render.js` (table bar) | The longer sentence is a tooltip; the name is the words shown. | Fixed |
| W-22 | Low | A click on the dimmed page behind a dialog did nothing. | Not handled. | `app.js:209` | Closes the dialog (asking first if something typed would be lost); the press must start on the dimmed page, so selecting text does not close it. | Fixed |
| W-23 | Low | Two values from the service went into attributes unescaped (`x.op` in a class, `d.percent` in a style). Not exploitable today: both come from the gateway's own enums and numbers. | Missing `esc` / number coercion. | `app.js:641`, `1055` | Escaped and clamped; the download bar is now a `progressbar` with a value. | Fixed |
| W-24 | Low | The "Check" chip and the phone drawer button did not say whether their panel was open. | No `aria-expanded`. | `app.js:1467` and the drawer toggle | Added, kept true by an observer. | Fixed |
| W-25 | Low | Menus do not have full `menu` / `menuitem` roles with roving `tabindex`. | Menus are plain groups of buttons. | `app.js` | Not done: arrow keys, Escape and focus return now work; changing roles would change how every item is announced and needs a screen-reader test this audit could not run. | Not fixed |
| W-26 | Low | A question that failed because the service was away is shown with *Try again*, but it is not stored: leaving Chat and coming back removes it. | The gateway stores a turn only when it receives it. | `app.js` (`LIVE`) | Not done: needs either a small "unsent" store in the browser or a gateway change. The typed draft itself is kept. | Not fixed |
| W-27 | Low | Several observers watch the whole document for new figures and code blocks. | Each feature added its own. | `app.js:218`, `362`, `365` | Not done: measured cost is small now that an answer is no longer rebuilt on every tick (W-14); merging them risks the chart and copy features. | Not fixed |
| W-28 | Low | While an answer is written, a footnote mark shows as `[^1]` until its note arrives, and a list with blank lines between items is drawn as separate lists. Both are right once the answer ends. | The price of W-14: finished blocks are drawn without what follows them. | `app.js:1260` | Accepted. | By design |
| W-29 | Low | No Content-Security-Policy on the UI. The renderer escapes everything (tested), so this is a second lock, not a hole. | Headers are set by the gateway. | gateway | Needs a gateway change (below). | Needs gateway |
| W-30 | Low | The room connection passes the access key in the address (`?token=`), where it can reach logs. | WebSocket from a browser cannot set headers. | `app.js:2040`, gateway | Needs a gateway change (below). | Needs gateway |

Counts: 3 high, 14 medium, 13 low. Fixed in the assets: 3 high, 14 medium, 7 low (24). Not fixed: 3 low (W-25, W-26, W-27). By design: 1 (W-28). Need a gateway change: 2 (W-29, W-30).

### Looked at and found sound

- **Injection.** Every place where model or document text reaches `innerHTML` in `render.js` and `app.js` was traced. `render.js` escapes before it adds markup, takes link addresses only as `http(s)`, takes colours only through `safeColour`, and builds citations from numbers. A new test writes six hostile strings into 24 places (paragraph, table cell, code language, link address, formula, flowchart label, chart title and so on) and reads the output tag by tag; nothing live comes out.
- **Dialogs.** The single `modal()` helper already used the native `<dialog>`, so focus stays inside, Escape closes and the focus returns. Measured for Settings, the palette, the shortcut sheet, the status dialog and a confirmation opened over Settings.
- **Reduced motion.** No animation runs for ever when the system asks for less motion.
- **Streaming basics.** The answer has `aria-busy`, a polite live region announces it, the page does not pull the reader down while they scroll up, and Stop says the answer was stopped.
- **Ids.** No duplicate id on any of the six pages.

## Gateway changes this UI would use (not made here)

1. Send `Content-Security-Policy` for the UI (for example `default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; connect-src 'self' ws: wss:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'`), with `X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`. The UI has no inline script; it does use inline styles.
2. Accept the room WebSocket's access key somewhere other than the query string (the `Sec-WebSocket-Protocol` header, or a short-lived ticket from a POST).
3. Optional: `/healthz` could say that models are still loading, so the banner can say "loading" instead of "no model is ready".

## Compared with other chat front ends

From use and documentation of each product; the other products were not re-tested for this audit, so treat their column as a fair summary, not a measurement.

| Capability | Nafs-Aql web | Open WebUI | LibreChat | LM Studio | Jan | AnythingLLM | Claude / ChatGPT web |
|---|---|---|---|---|---|---|---|
| Streaming with stop, regenerate, edit and resend | Have | Have | Have | Have | Have | Have | Have |
| Says how an answer was made and whether it was checked (badges, exact checks) | Have | Missing | Missing | Missing | Missing | Missing | Missing |
| Tables, maths, diagrams and charts with no external request | Have (own renderer) | Have (bundled libraries) | Have | Partial | Partial | Partial | Have |
| Command palette and a shortcut sheet on every page | Have | Have | Partial | Partial | Partial | Missing | Have |
| Clear state when the engine is away, with a way to recover | Have (this phase) | Partial | Partial | Have | Have | Partial | Have |
| Conversation search, rename, delete with undo | Have | Have | Have | Have | Have | Partial | Have |
| Conversation folders, tags, pinning, archive | Missing | Have | Have | Have (folders) | Partial | Have (workspaces) | Partial (projects) |
| Branching: keep several versions of an answer and move between them | Partial (Compare; a regenerated answer replaces the old one) | Have | Have | Have | Missing | Missing | Have |
| Several models side by side in one chat | Partial (Compare) | Have | Have | Partial | Missing | Missing | Missing |
| Model download and choice in the UI | Have | Have (through Ollama) | Missing | Have (best of the group) | Have | Have | Not applicable |
| Documents with sources shown on the answer | Have (with a graph) | Have | Have | Partial | Partial | Have | Have |
| Voice in, read aloud | Missing | Have | Have | Missing | Missing | Have | Have |
| Image input, image generation | Missing | Have | Have | Have (input) | Partial | Partial | Have |
| Accounts, roles, sharing a chat by link | Partial (one access key, shared rooms) | Have | Have | Missing | Missing | Have | Have |
| Translated interface, right-to-left | Missing | Have | Have | Partial | Partial | Have | Have |
| Installable (PWA) and usable offline | Partial (works offline against a local gateway; no manifest) | Have | Partial | Not applicable (desktop) | Not applicable | Not applicable | Partial |
| Plug-ins, tools, MCP in the UI | Partial (Code page) | Have | Have | Have | Have | Have | Have |
| Accessibility measured by a script in the repository | Have (this phase) | Not known | Not known | Not known | Not known | Not known | Not known |

Honest reading: Nafs-Aql is ahead where its engine is different (it shows how an answer was made and checks what can be checked, and it draws rich answers with no outside request). It is level on the basics of a chat page. It is behind the larger projects on breadth: folders and tags, answer branching, voice, images, accounts, translations. Those are features, not defects, and were out of scope for a pass limited to the assets.

## Checks

Run from the repository root:

```
node --check rust/crates/nafs-web/assets/app.js      (and render.js, learn.js, nivo.js)
node scripts/render_test.mjs
python3 scripts/web_a11y_check.py [--out DIR --shots] [--only pages,dialogs,menus,escape,stream,service,narrow,motion]
```

`web_a11y_check.py` checks, on Chat, Rooms, Knowledge, Code, Files and Learn in both themes: accessible names, label-in-name, duplicate ids, contrast of every visible piece of text and of the text tokens against the surface tokens, five dialogs (focus stays in, Escape closes, focus returns), the chat menu, Escape during an answer, drawing during an answer, the service going away and coming back, 360 px (no sideways scroll, 24 px targets, names), reduced motion and the dark setting of the computer.

Not verified here: `scripts/web_tour.py` and `scripts/ui_parity_check.py` need a running gateway with models, and none was running; the ids and classes they select on were kept. No screen reader (VoiceOver, NVDA) was used; names, roles and states were checked from the accessibility properties only. Safari and Firefox were not run.
