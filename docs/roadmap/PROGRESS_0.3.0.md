# 0.3.0 progress (Phases 42-45): desktop app, Learn, parity, release

Updated by the assistant as work moves. ✅ done · 🔄 in progress · ⏳ waiting · ❌ problem found

Last update: 2026-12-20 (evening)

## A. Web and desktop parity (automatic end-to-end test)

- ✅ Desktop tour (`NAFS_DESKTOP_TOUR`, feature `tour`): drives the real app and writes report + screenshots
- ✅ Web tour (`scripts/web_tour.py`, headless Chrome): the same steps under the same names
- ✅ Parity table script (`scripts/ui_parity_check.py`)
- ✅ Fixed on desktop: `/quick <question>` dropped the question; startup crash on `secondary-` key bindings
- ✅ Added to desktop: attachments, answer checks (reference / tests / format), slash help, examples, KB picker,
  assurance badges, plain wording, one-at-a-time queue
- ✅ Added to desktop: Files search "This folder / Everywhere" (Web had it, desktop searched everywhere only)
- ✅ Desktop Learn tour: 10 of 10 steps once frames are forced on a covered window (scene glide, frames, exercise, quiz)
- ✅ Web tour fixes: files search picks Everywhere; the room reply was there (the check misread "Show thinking");
  `/v1/rooms` is a list (tour crash); scene end: a step chip stops at the end of its tween (889/1000 on the Web,
  8000 of 9000 ms on the desktop: the same place)
- ⏳ Web tour rerun on the rebuilt gateway (it embeds learn.js / app.js)
- ⏳ Full desktop tour rerun, then the parity table → `docs/research/ui_parity_run.md`

## B. Learn animations: quality, precision, performance (both front ends)

- ✅ Inventory: 23 declarative scenes, 78 captured-frame figures (311 frames, 9.4 MB, largest frame 69 KB)
- ✅ New check `scripts/learn_anim_check.mjs`: data rules (tween and hold lengths, unknown ids, frame sizes,
  aspect, byte budgets, dwell) all pass; Web scene frame cost median 50 µs
- ✅ Desktop frames drew blank: now decoded once in the background and painted directly (fixed, verified on screen)
- ✅ Desktop clock fixes to match the Web player: a late frame advances at most 100 ms; a figure scrolled away
  resumes when it returns; a frame figure no longer redraws the page 60 times a second while it holds a picture
- ✅ Caption timing aligned with the Web (exact step end, not +0.5 ms)
- ✅ Number-for-number comparison, Web vs desktop, 2,013 instants over 23 scenes: **23 of 23 agree** after two fixes
  - ❌→✅ Web broke the spec: a property a step adds (a colour) switched at the tween's start, not halfway (n1-lanes, n8-check)
  - ❌→✅ Desktop 6× slower per frame (264 µs): it rebuilt every earlier step each frame; now precomputed → **38.5 µs**
    median (Web 52.5 µs including its SVG)
- ✅ Web: the SVG is no longer rebuilt during holds (the picture is unchanged; only the scrub moves)
- ⏳ Frame-time step added to both tours (desktop: whole-page draw time; Web: frame intervals) — runs with the tours

## C. Dock icon

- ✅ New icon from the logo (teal and amber rings, linked), master `desktop/packaging/icon.svg`
- ✅ Exported: `AppIcon.icns` (macOS bundle), `nafs-aql.ico` (Windows, full-bleed), `assets/app-icon.png`
- ✅ Set at run time on macOS, so a bare binary shows it in the Dock instead of "exec"; tour step `dock-icon` checks it
- ✅ Embedded in Nafs-Aql.exe on Windows (taskbar, Alt-Tab) — checked by the Windows CI job

## C2. Models from Hugging Face (Settings, Web and desktop)

- ✅ Catalog `config/models.catalog.json`: 14 verified files (size and SHA-256 from Hugging Face), System 1 and System 2, one default each;
  generator `scripts/build_model_catalog.py`
- ✅ Gateway `models.rs`: catalog, search, repo files, installed, download (resumable, one at a time, SHA-256 checked), cancel,
  choose a file per role, remove; GGUF header reader gives each engine's verdict (Smiley Core / Peregrine) from the real file
- ✅ `openapi.yaml` 1.11.0 (9 routes) and the API reference regenerated
- ✅ Web Settings → Models dialog; desktop Settings → Models panel (same routes, same wording)
- ✅ `serve_smiley.sh`, `serve_peregrine.sh` and the desktop launcher read the chosen file (`models/selection.json`)
- ✅ Tour steps on both sides: models-catalog, models-search, models-progress, models-download, models-remove
- 🔄 Release build of gateway + engine server (running; the gateway code has not been compiled by cargo yet)
- ⏳ Unit tests of `models.rs`, then run both tours' model steps (downloads a 640 MB test file, then removes it)

## C3. Learn layout (Takeaways overflow, text, figures)

- ✅ Desktop: 31 flex children got `min_w_0()` (the cause of text leaving its box)
- ✅ Web `learn.css`: wrapping and shrinking rules, code and tables scroll inside their box, one rhythm for goals and takeaways
- ⏳ Look at both on screen (screenshots), then fix what is left

## D. Tests before the commit

- ✅ Desktop unit tests (29); desktop clippy `-D warnings` clean (Rust 1.100), `cargo fmt` clean on both workspaces
- ✅ Workspace clippy `-D warnings`; gateway, web, memory, kb, core and smiley-core tests (three wrong expectations in kb, memory and the speculation test were corrected)
- ✅ Web tour 37 of 37; desktop tour 38 of 38 (the frame-time step was rerun alone: median 4.5 ms, 95th percentile 5.1 ms; in the full run the Mac was loaded by other projects, load average above 100, and it showed 58 ms)
- ✅ `scripts/e2e_sweep.py` 111 of 111 on a quiet engine (render_test 222, learn_check, site_check green); failures seen on earlier runs were HTTP 503 "too many requests are waiting" while a tour or sweep from another run was still answering (the engine serves one stream at a time and queues a few). Fixed this cycle: Settings keyboard row needed a hint line, and wide tables on the Bench page scrolled the whole page on a phone
- ✅ Speculation A/B, one round: 14 of 14 identical replies, x1.29 geometric mean, still off by default (decision 032)
- ✅ macOS package: `Nafs-Aql-0.3.0-macos-x86_64.dmg` (43 MB) verifies, `--version` says 0.3.0

## E. Docs and release

- ✅ README, technical paper (Tectonic), website, STATUS.md, RELEASE-0.3.0 notes, new desktop and Web screenshots
- ⏳ Commit and push to GitHub main; check CI (no tag without asking)
