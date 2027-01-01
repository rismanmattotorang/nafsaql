//! Every screen drawn into a `TestBackend`: nothing panics, nothing leaves the window, the words are there.

use crate::theme::ThemeName;
use crate::tour::{draw, online, rows, scenes, to_text, type_text, TOUR_SIZE};
use crate::{text, ui};
use crossterm::event::KeyCode;
use ratatui::style::Color;

fn screen(name: &str, w: u16, h: u16) -> String {
    let mut s = scenes(ThemeName::Dark)
        .into_iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no scene {name}"));
    to_text(&draw(&mut s.app, w, h))
}

#[track_caller]
fn has(screen: &str, words: &[&str]) {
    for w in words {
        assert!(screen.contains(w), "missing {w:?} in:\n{screen}");
    }
}

#[test]
fn every_scene_fits_every_size() {
    for (w, h) in [
        (80, 24),
        (40, 12),
        TOUR_SIZE,
        (ui::MIN_WIDTH, ui::MIN_HEIGHT),
        (200, 60),
        (12, 4),
        (1, 1),
        (30, 9),
        (53, 17),
    ] {
        for theme in [ThemeName::Dark, ThemeName::None] {
            for mut s in scenes(theme) {
                let buf = draw(&mut s.app, w, h);
                let lines = rows(&buf);
                assert_eq!(lines.len(), h as usize);
                for (y, row) in lines.iter().enumerate() {
                    assert_eq!(
                        text::width(row),
                        w as usize,
                        "{} at {w}x{h}, row {y}: {row:?}",
                        s.name
                    );
                }
            }
        }
    }
}

#[test]
fn a_window_that_is_too_small_says_so() {
    let mut app = online(ThemeName::Dark);
    let t = to_text(&draw(&mut app, 20, 5));
    let words: Vec<&str> = t.split_whitespace().collect();
    assert!(words.join(" ").contains("The window is too small"), "{t}");
}

#[test]
fn chat_screens_at_80x24() {
    let s = screen("01-welcome", 80, 24);
    has(
        &s,
        &[
            "Nafs-Aql",
            "New chat",
            "System 1 is quick",
            "Type a question",
            "● online",
            "engine smiley",
            "S1 ●",
            "S2 ●",
            "? help",
            "Ask anything",
        ],
    );

    let s = screen("02-streaming", 80, 24);
    has(
        &s,
        &[
            "› What is the capital of Australia",
            "● System 1 · quick",
            "Drafting",
            "tok/s",
            "Canberra",
            "Esc stops the answer",
        ],
    );

    let s = screen("03-system2-thinking", 80, 24);
    has(
        &s,
        &[
            "◆ System 2 · thorough",
            "Thinking",
            "The quick draft was set aside",
            "┊",
            "the draft is wrong",
        ],
    );
    assert!(
        !s.contains("135 minutes**"),
        "the draft is not shown as the answer:\n{s}"
    );

    let s = screen("04-checked-answer", 80, 24);
    has(
        &s,
        &[
            "◆ System 2 · thorough",
            "✓ Checked",
            "14.2 s",
            "96 tokens",
            "tok/s",
            "╭─ python",
            "│ print((end - start).seconds // 60)",
            "╰─",
            "1. From 3:40 pm",
        ],
    );
    assert!(
        !s.contains("**145"),
        "bold markers are rendered, not printed:\n{s}"
    );

    let s = screen("05-steps", 80, 24);
    has(
        &s,
        &[
            "Sent to System 2",
            "Why System 2: the draft failed its exact check",
            "thought for 288 tokens",
        ],
    );

    let s = screen("06-table", 80, 24);
    has(
        &s,
        &[
            "● System 1 · quick",
            "· Not checked",
            "│ System 1",
            "Model",
            "┼",
            "▎ Not every answer can be checked",
        ],
    );

    let s = screen("07-error", 80, 24);
    has(
        &s,
        &[
            "✗ The model server is not running",
            "press Ctrl-R to ask again",
            "S2 ○ down",
            "A model server is down",
        ],
    );

    let s = screen("08-gateway-down", 80, 24);
    has(
        &s,
        &[
            "○ gateway not reachable at 127.0.0.1:8080",
            "is not answering",
            "reconnects by itself",
        ],
    );

    let s = screen("09-commands", 80, 24);
    has(
        &s,
        &[
            "/memory [add <note>]",
            "/model [engine]",
            "/mode [auto|quick|thorough]",
            "› /m",
        ],
    );
}

#[test]
fn other_screens_at_80x24() {
    let s = screen("10-chats", 80, 24);
    has(
        &s,
        &[
            "Chats",
            "★ Release checklist",
            "How long is the train trip?",
            "12 messages",
            "2026-12-24",
            "Enter open",
            "京都",
        ],
    );
    let s = screen("11-delete-confirm", 80, 24);
    has(
        &s,
        &[
            "Please confirm",
            "Delete this chat?",
            "y delete",
            "n or Esc cancel",
        ],
    );
    let s = screen("12-knowledge", 80, 24);
    has(
        &s,
        &[
            "Knowledge bases",
            "Papers",
            "14 documents",
            "Product notes",
            "Enter use in this chat",
        ],
    );
    let s = screen("13-knowledge-search", 80, 24);
    has(
        &s,
        &[
            "Search",
            "when does the gate escalate",
            "1. Nafs-Aql design report › 4.2 The gate",
            "p.18",
            "The gate escalates when",
        ],
    );
    let s = screen("14-memory", 80, 24);
    has(
        &s,
        &[
            "Memory",
            "3 of 2000 kept",
            "note",
            "Prefers short answers",
            "summary",
            "a add a note",
        ],
    );
    let s = screen("15-files", 80, 24);
    has(
        &s,
        &[
            "Files",
            "nafs://",
            "▸ kb/",
            "▸ memory/",
            "Knowledge bases and their documents",
        ],
    );
    let s = screen("16-file", 80, 24);
    has(
        &s,
        &[
            "nafs://memory/profile.md",
            "Profile",
            "• Prefers short answers",
            "Esc back to the list",
        ],
    );
    let s = screen("17-status", 80, 24);
    has(
        &s,
        &[
            "Status",
            "http://127.0.0.1:8080",
            "online",
            "0.3.0 · up 90 min",
            "4 CPU cores",
            "Qwen/Qwen3-1.7B",
            "Qwen/Qwen3-4B-Thinking-2507",
            "running · answers in 4 ms",
        ],
    );
    let s = screen("18-models", 80, 24);
    has(
        &s,
        &[
            "Engines and models",
            "● Smiley Core",
            "S1 running",
            "Peregrine",
            "S1 stopped",
            "Qwen3-1.7B-Q4_K_M.gguf",
            "1.3 GB",
            "System 2",
        ],
    );
    let s = screen("19-help", 80, 24);
    has(
        &s,
        &[
            "Help · ↑↓ scroll · Esc closes",
            "Writing",
            "Enter",
            "Send the question",
            "Alt+Enter",
        ],
    );
    let s = screen("20-wide-characters", 80, 24);
    has(
        &s,
        &[
            "› 京都でおすすめの場所を三つ教えてください。",
            "• 清水寺: 舞台からの眺めが有名です。",
            "🎌",
        ],
    );
}

#[test]
fn narrow_screens_keep_the_essentials() {
    let s = screen("02-streaming", 40, 12);
    has(&s, &["● System 1 · quick", "Canberra", "● online"]);
    let s = screen("04-checked-answer", 40, 12);
    has(&s, &["✓ Checked", "╰─"]);
    let s = screen("10-chats", 40, 12);
    has(&s, &["Chats", "★ Release checklist"]);
    let s = screen("11-delete-confirm", 40, 12);
    has(&s, &["Delete this chat?", "y delete"]);
    let s = screen("17-status", 40, 12);
    has(&s, &["Status", "online"]);
    let s = screen("19-help", 40, 12);
    has(&s, &["Help", "Send the"]);
    let s = screen("06-table", 40, 12);
    // A table that does not fit becomes one record per row.
    has(&s, &["System 1: no", "· Not checked"]);
}

#[test]
fn the_plain_theme_draws_without_colour() {
    for mut s in scenes(ThemeName::None) {
        let buf = draw(&mut s.app, 80, 24);
        for cell in buf.content() {
            assert_eq!(cell.fg, Color::Reset, "{}: {:?}", s.name, cell.symbol());
            assert_eq!(cell.bg, Color::Reset, "{}: {:?}", s.name, cell.symbol());
        }
    }
    // And the dark theme does colour things.
    let mut s = scenes(ThemeName::Dark).remove(1);
    assert!(draw(&mut s.app, 80, 24)
        .content()
        .iter()
        .any(|c| c.fg != Color::Reset));
}

#[test]
fn drawing_reports_the_scroll_range_and_scrolling_moves_the_text() {
    let mut s = scenes(ThemeName::Dark)
        .into_iter()
        .find(|s| s.name == "04-checked-answer")
        .unwrap();
    let bottom = to_text(&draw(&mut s.app, 60, 12));
    assert!(s.app.max_scroll > 0);
    assert!(bottom.contains("✓ Checked") && !bottom.contains("› A train leaves"));
    crate::tour::key(&mut s.app, KeyCode::PageUp);
    crate::tour::key(&mut s.app, KeyCode::PageUp);
    crate::tour::key(&mut s.app, KeyCode::PageUp);
    let top = to_text(&draw(&mut s.app, 60, 12));
    assert!(top.contains("› A train leaves"), "{top}");
    assert!(top.contains("more lines"), "{top}");
    assert_eq!(s.app.scroll, s.app.max_scroll);
}

#[test]
fn the_composer_grows_and_shows_the_cursor_line() {
    let mut app = online(ThemeName::Dark);
    for i in 0..12 {
        type_text(&mut app, &format!("line {i}"));
        app.update(crate::app::Event::Key(crossterm::event::KeyEvent::new(
            KeyCode::Enter,
            crossterm::event::KeyModifiers::ALT,
        )));
    }
    type_text(&mut app, "the end");
    let s = to_text(&draw(&mut app, 80, 24));
    // A third of the body at most; the last lines, where the cursor is, are the ones shown.
    assert!(
        s.contains("the end") && s.contains("line 11") && !s.contains("line 2\n"),
        "{s}"
    );
    assert!(s.contains("Nafs-Aql"), "the header is still there:\n{s}");
}

/// The files under `docs/shared/tui` are what `nafs --tour` writes today. Run with `NAFS_TUI_BLESS=1` to rewrite them
/// after a deliberate change to a screen.
#[test]
fn the_documented_screens_are_current() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/shared/tui");
    if std::env::var("NAFS_TUI_BLESS").is_ok_and(|v| !v.is_empty()) {
        crate::tour::write(&dir).expect("write the tour");
    }
    if !dir.join("INDEX.txt").exists() {
        eprintln!("docs/shared/tui is not there; skipping (run scripts/tui_tour.sh)");
        return;
    }
    for mut s in scenes(ThemeName::None) {
        let want = std::fs::read_to_string(dir.join(format!("{}.txt", s.name))).unwrap_or_default();
        let got = to_text(&draw(&mut s.app, TOUR_SIZE.0, TOUR_SIZE.1));
        assert_eq!(
            got, want,
            "{} changed: run scripts/tui_tour.sh and look at the difference",
            s.name
        );
    }
}
