//! Every screen, drawn from scripted state into text files (`nafs --tour <dir>`).
//!
//! The documentation shows the terminal without a live gateway or a real terminal: each scene builds an [`App`]
//! by feeding it the same events a session would, draws it into ratatui's `TestBackend`, and writes the cells as
//! plain text (`.txt`) and with colours as ANSI escapes (`.ans`, view with `cat`). The tests draw the same scenes.

use crate::api::{
    Chat, ChatSummary, Engine, FsFile, FsItem, FsListing, Hit, KnowledgeBase, MemoryItem,
    MemoryList, ModelFile, RoleHealth, StoredMessage, SystemInfo,
};
use crate::app::{App, Event, Net};
use crate::sse::{Check, Reply, StreamEvent};
use crate::theme::ThemeName;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;
use std::path::Path;
use std::time::Duration;

pub struct Scene {
    pub name: &'static str,
    pub about: &'static str,
    pub app: App,
}

/// The size the documentation's screens are drawn at.
pub const TOUR_SIZE: (u16, u16) = (100, 30);

pub fn key(app: &mut App, code: KeyCode) {
    app.update(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

pub fn ctrl(app: &mut App, c: char) {
    app.update(Event::Key(KeyEvent::new(
        KeyCode::Char(c),
        KeyModifiers::CONTROL,
    )));
}

pub fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        key(app, KeyCode::Char(c));
    }
}

fn token(app: &mut App, text: &str, slow: bool, reasoning: bool) {
    // Tokens arrive a word at a time, 80 ms apart.
    for piece in text.split_inclusive(' ') {
        app.set_now(app.now() + Duration::from_millis(80));
        app.update(Event::Net(Net::Stream(
            current(app),
            StreamEvent::Token {
                text: piece.to_string(),
                slow,
                reasoning,
                round: 0,
            },
        )));
    }
}

fn current(app: &App) -> u64 {
    app.stream_generation().unwrap_or(0)
}

fn stream(app: &mut App, ev: StreamEvent) {
    app.update(Event::Net(Net::Stream(current(app), ev)));
}

pub fn sample_system(system2_ok: bool) -> SystemInfo {
    let role = |ok: bool, model: &str, url: &str| RoleHealth {
        ok,
        model: model.into(),
        url: url.into(),
        latency_ms: ok.then_some(4),
        error: (!ok).then(|| "connection refused".to_string()),
        in_flight: 0,
        max_in_flight: 1,
    };
    SystemInfo {
        version: "0.3.0".into(),
        active_backend: "smiley".into(),
        engine_system1: "smiley".into(),
        engine_system2: "smiley".into(),
        auth_enabled: false,
        uptime_s: 5400,
        inflight: 0,
        cpus: 4,
        os: "macos".into(),
        arch: "x86_64".into(),
        knowledge_enabled: true,
        warnings: Vec::new(),
        engines: vec![
            Engine {
                name: "smiley".into(),
                label: "Smiley Core".into(),
                kind: "smiley".into(),
                active: true,
                serves_system1: true,
                serves_system2: true,
                system1: role(true, "Qwen/Qwen3-1.7B", "http://127.0.0.1:8201/v1"),
                system2: role(
                    system2_ok,
                    "Qwen/Qwen3-4B-Thinking-2507",
                    "http://127.0.0.1:8202/v1",
                ),
            },
            Engine {
                name: "peregrine".into(),
                label: "Peregrine".into(),
                kind: "peregrine".into(),
                active: false,
                serves_system1: false,
                serves_system2: false,
                system1: role(false, "Qwen/Qwen3-1.7B", "http://127.0.0.1:8211/v1"),
                system2: role(
                    false,
                    "Qwen/Qwen3-4B-Thinking-2507",
                    "http://127.0.0.1:8212/v1",
                ),
            },
        ],
    }
}

pub fn sample_chats() -> Vec<ChatSummary> {
    let c = |id: &str, title: &str, date: &str, messages: u64, pinned: bool| ChatSummary {
        id: id.into(),
        title: title.into(),
        updated_at: format!("{date}T09:30:00Z"),
        messages,
        pinned,
        snippet: None,
    };
    vec![
        c("c-1", "Release checklist", "2026-12-24", 12, true),
        c("c-2", "How long is the train trip?", "2026-12-25", 2, false),
        c("c-3", "Median of two sorted lists", "2026-12-23", 6, false),
        c(
            "c-4",
            "Summary of the Phase 41 ontology paper",
            "2026-12-20",
            8,
            false,
        ),
        c(
            "c-5",
            "日本語の質問: 京都の見どころ",
            "2026-12-18",
            4,
            false,
        ),
    ]
}

pub fn sample_bases() -> Vec<KnowledgeBase> {
    vec![
        KnowledgeBase {
            id: "papers".into(),
            name: "Papers".into(),
            description: "Technical reports and the design package".into(),
            documents: 14,
            passages: 517,
        },
        KnowledgeBase {
            id: "product_notes".into(),
            name: "Product notes".into(),
            description: "Release notes and decisions".into(),
            documents: 6,
            passages: 88,
        },
    ]
}

/// A terminal that is connected, with its lists loaded.
pub fn online(theme: ThemeName) -> App {
    let mut app = App::new("http://127.0.0.1:8080", theme);
    app.start();
    app.update(Event::Net(Net::System(Ok(sample_system(true)))));
    app.update(Event::Net(Net::Chats(Ok(sample_chats()))));
    app.update(Event::Net(Net::KnowledgeBases(Ok(sample_bases()))));
    app.set_now(Duration::from_secs(1));
    app
}

fn ask(app: &mut App, question: &str) {
    type_text(app, question);
    key(app, KeyCode::Enter);
    stream(
        app,
        StreamEvent::Start {
            request_id: "r".into(),
            conversation_id: Some("c-2".into()),
            domain: "math".into(),
            backend: "smiley".into(),
        },
    );
}

fn reply(
    text: &str,
    slow: bool,
    assurance: &str,
    wall_ms: u64,
    tokens: u64,
    check: Option<(&str, bool)>,
) -> Reply {
    Reply {
        reply_id: "p".into(),
        conversation_id: Some("c-2".into()),
        slow,
        assurance: assurance.into(),
        trace_state: "T".into(),
        text: text.into(),
        verifier: check.map(|(v, passed)| Check {
            verifier: v.into(),
            passed,
            exact: true,
            evidence: None,
        }),
        completion_tokens: tokens,
        reasoning_tokens: if slow { tokens * 3 } else { 0 },
        prompt_tokens: 412,
        wall_ms,
        ttft_ms: Some(wall_ms / 10),
        domain: "math".into(),
        ..Default::default()
    }
}

const QUESTION: &str =
    "A train leaves at 3:40 pm and arrives at 6:05 pm the same day. How many minutes is the trip?";
const DRAFT: &str =
    "From 3:40 pm to 6:05 pm is 2 hours and 15 minutes, so the trip takes **135 minutes**.";
const ANSWER: &str = "The trip takes **145 minutes**.\n\n1. From 3:40 pm to 5:40 pm is 2 hours, which is 120 minutes.\n2. From 5:40 pm to 6:05 pm is 25 more minutes.\n3. 120 + 25 = 145.\n\n```python\nfrom datetime import datetime\nstart = datetime(2026, 1, 1, 15, 40)\nend = datetime(2026, 1, 1, 18, 5)\nprint((end - start).seconds // 60)  # 145\n```";

fn escalate(app: &mut App) {
    ask(app, QUESTION);
    stream(
        app,
        StreamEvent::Phase {
            state: "A".into(),
            label: "Drafting".into(),
        },
    );
    token(app, DRAFT, false, false);
    stream(
        app,
        StreamEvent::Verification {
            round: 0,
            check: Check {
                verifier: "exact_match".into(),
                passed: false,
                exact: true,
                evidence: None,
            },
        },
    );
    stream(
        app,
        StreamEvent::Decision {
            escalate: true,
            rule: "forced_failed_verification".into(),
            explanation: "the draft failed its exact check".into(),
        },
    );
    stream(
        app,
        StreamEvent::Phase {
            state: "M".into(),
            label: "Thinking".into(),
        },
    );
}

pub fn scenes(theme: ThemeName) -> Vec<Scene> {
    let mut out = Vec::new();
    let mut add =
        |name: &'static str, about: &'static str, app: App| out.push(Scene { name, about, app });

    add(
        "01-welcome",
        "A new chat, connected to the gateway.",
        online(theme),
    );

    let mut app = online(theme);
    ask(
        &mut app,
        "What is the capital of Australia, and why is it not Sydney?",
    );
    stream(
        &mut app,
        StreamEvent::Phase {
            state: "A".into(),
            label: "Drafting".into(),
        },
    );
    token(&mut app, "The capital is **Canberra**. When the colonies joined in 1901, Sydney and Melbourne both wanted the title, so a new city was built between", false, false);
    add(
        "02-streaming",
        "System 1 is writing: who answers, the time so far and the tokens per second.",
        app,
    );

    let mut app = online(theme);
    escalate(&mut app);
    token(&mut app, "The draft says 135 minutes. Check: 3:40 to 5:40 is exactly two hours, 120 minutes. Then 5:40 to 6:05 is 25 minutes, not 15. So the total is 145, and the draft is wrong.", true, true);
    add(
        "03-system2-thinking",
        "The quick draft failed its check, so System 2 took over and is thinking.",
        app,
    );

    let mut app = online(theme);
    escalate(&mut app);
    token(&mut app, ANSWER, true, false);
    app.set_now(app.now() + Duration::from_secs(9));
    stream(
        &mut app,
        StreamEvent::Verification {
            round: 1,
            check: Check {
                verifier: "exact_match".into(),
                passed: true,
                exact: true,
                evidence: None,
            },
        },
    );
    stream(
        &mut app,
        StreamEvent::Done(Box::new(reply(
            ANSWER,
            true,
            "verified",
            14_200,
            96,
            Some(("exact_match", true)),
        ))),
    );
    app.update(Event::Net(Net::Chats(Ok(sample_chats()))));
    add(
        "04-checked-answer",
        "A finished System 2 answer that passed its check, with Markdown and a code block.",
        app,
    );

    let mut app = online(theme);
    escalate(&mut app);
    token(&mut app, ANSWER, true, false);
    stream(
        &mut app,
        StreamEvent::Done(Box::new(reply(
            ANSWER,
            true,
            "verified",
            14_200,
            96,
            Some(("exact_match", true)),
        ))),
    );
    ctrl(&mut app, 't');
    app.set_now(app.now() + Duration::from_secs(10));
    app.update(Event::Tick);
    add(
        "05-steps",
        "The same answer with its steps shown (Ctrl-T).",
        app,
    );

    let mut app = online(theme);
    ask(&mut app, "Compare the two systems in a table.");
    let table = "| | System 1 | System 2 |\n|---|---|---|\n| Model | Qwen3 1.7B | Qwen3 4B Thinking |\n| Speed | quick | slower |\n| Checks its answer | no | yes |\n\n> Not every answer can be checked. *Not checked* means read it with care.";
    token(&mut app, table, false, false);
    stream(
        &mut app,
        StreamEvent::Decision {
            escalate: false,
            rule: "fixed".into(),
            explanation: "the samples agree".into(),
        },
    );
    stream(
        &mut app,
        StreamEvent::Done(Box::new(reply(table, false, "unverified", 3_100, 58, None))),
    );
    add(
        "06-table",
        "A quick answer that was kept, with a table and a quote.",
        app,
    );

    let mut app = online(theme);
    app.update(Event::Net(Net::System(Ok(sample_system(false)))));
    ask(&mut app, "Prove that the sum of two odd numbers is even.");
    stream(
        &mut app,
        StreamEvent::Error {
            code: "E_BACKEND_UNAVAILABLE".into(),
            message: "system2 at http://127.0.0.1:8202/v1 is not reachable".into(),
        },
    );
    add(
        "07-error",
        "A model server is down: the answer failed and can be asked again.",
        app,
    );

    let mut app = App::new("http://127.0.0.1:8080", theme);
    app.start();
    app.update(Event::Net(Net::System(Err(
        crate::api::ApiError::Unreachable("connection refused".into()),
    ))));
    add(
        "08-gateway-down",
        "The gateway is not running; the terminal keeps trying.",
        app,
    );

    let mut app = online(theme);
    type_text(&mut app, "/m");
    add(
        "09-commands",
        "Typing / lists the commands; Tab completes.",
        app,
    );

    let mut app = online(theme);
    ctrl(&mut app, 'o');
    app.update(Event::Net(Net::Chats(Ok(sample_chats()))));
    key(&mut app, KeyCode::Down);
    add("10-chats", "The list of chats.", app);

    let mut app = online(theme);
    ctrl(&mut app, 'o');
    app.update(Event::Net(Net::Chats(Ok(sample_chats()))));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char('d'));
    add("11-delete-confirm", "Deleting a chat asks first.", app);

    let mut app = online(theme);
    type_text(&mut app, "/kb");
    key(&mut app, KeyCode::Enter);
    app.update(Event::Net(Net::KnowledgeBases(Ok(sample_bases()))));
    add(
        "12-knowledge",
        "Knowledge bases: use one for the chat, or search it.",
        app,
    );

    let mut app = online(theme);
    type_text(&mut app, "/kb papers when does the gate escalate");
    key(&mut app, KeyCode::Enter);
    app.update(Event::Net(Net::Hits(Ok(vec![
        Hit { title: "Nafs-Aql design report".into(), heading: "4.2 The gate".into(), page: Some(18), text: "The gate escalates when the expected loss of keeping the draft exceeds the price of deliberation: e1 > e2 + λ·Δc. With no calibrated estimate, a fixed rule applies: escalate when the samples disagree or an exact check fails.".into(), score: 0.82 },
        Hit { title: "Nafs-Aql design report".into(), heading: "4.3 Calibration".into(), page: Some(21), text: "The estimate of e1 is calibrated on audited traffic.".into(), score: 0.61 },
        Hit { title: "Phase 23 results".into(), heading: "Gate rules compared".into(), page: Some(3), text: "At n = 203 the fixed rule matched or beat the calibrated rule.".into(), score: 0.55 },
    ]))));
    add(
        "13-knowledge-search",
        "Searching a knowledge base, with the passage that was found.",
        app,
    );

    let mut app = online(theme);
    type_text(&mut app, "/memory");
    key(&mut app, KeyCode::Enter);
    let item = |id: &str, kind: &str, date: &str, text: &str| MemoryItem {
        id: id.into(),
        kind: kind.into(),
        created_at: format!("{date}T10:00:00Z"),
        text: text.into(),
    };
    app.update(Event::Net(Net::Memory(Ok(MemoryList {
        enabled: true,
        count: 3,
        max: 2000,
        items: vec![
            item(
                "m1",
                "note",
                "2026-12-25",
                "Prefers short answers with the result first.",
            ),
            item(
                "m2",
                "turn",
                "2026-12-24",
                "Q: How long is the train trip? A: 145 minutes (checked).",
            ),
            item(
                "m3",
                "window",
                "2026-12-20",
                "Discussed the release checklist: tests, screenshots, paper, tag.",
            ),
        ],
    }))));
    add(
        "14-memory",
        "What is remembered; notes can be added and forgotten.",
        app,
    );

    let mut app = online(theme);
    type_text(&mut app, "/files");
    key(&mut app, KeyCode::Enter);
    let dir = |name: &str, about: &str| FsItem {
        uri: format!("nafs://{name}"),
        name: name.into(),
        dir: true,
        about: Some(about.into()),
    };
    app.update(Event::Net(Net::FsListing(Ok(FsListing {
        uri: "nafs://".into(),
        parent: None,
        items: vec![
            dir("kb", "Knowledge bases and their documents"),
            dir("memory", "What is remembered about you and earlier chats"),
            dir("sessions", "Chats, one folder each"),
        ],
    }))));
    add("15-files", "The context files (nafs://).", app);

    let mut app = online(theme);
    type_text(&mut app, "/files nafs://memory");
    key(&mut app, KeyCode::Enter);
    app.update(Event::Net(Net::FsFile(Ok(FsFile {
        uri: "nafs://memory/profile.md".into(),
        kind: "memory".into(),
        content: "# Profile\n\n- Prefers short answers with the result first.\n- Works on a 4-core Intel Mac without a GPU.\n\n## Recent topics\n\n1. Release checklist\n2. Gate calibration".into(),
    }))));
    add("16-file", "Reading a file.", app);

    let mut app = online(theme);
    type_text(&mut app, "/status");
    key(&mut app, KeyCode::Enter);
    add("17-status", "Gateway, engine and model servers.", app);

    let mut app = online(theme);
    type_text(&mut app, "/model");
    key(&mut app, KeyCode::Enter);
    app.update(Event::Net(Net::ModelFiles(Ok(vec![
        ModelFile {
            file: "Qwen3-1.7B-Q4_K_M.gguf".into(),
            bytes: 1_280_000_000,
            system1: true,
            system2: false,
        },
        ModelFile {
            file: "Qwen3-4B-Thinking-2507-Q4_K_M.gguf".into(),
            bytes: 2_500_000_000,
            system1: false,
            system2: true,
        },
    ]))));
    add("18-models", "Engines and model files.", app);

    let mut app = online(theme);
    key(&mut app, KeyCode::F(1));
    add("19-help", "Keys and commands (? or F1).", app);

    let mut app = online(theme);
    app.update(Event::Net(Net::ChatOpened(Ok(Chat {
        id: "c-5".into(),
        title: "日本語の質問: 京都の見どころ".into(),
        messages: vec![
            StoredMessage { role: "user".into(), content: "京都でおすすめの場所を三つ教えてください。".into(), reply: None },
            StoredMessage {
                role: "assistant".into(),
                content: "京都のおすすめは次の三つです 🎌\n\n- **清水寺**: 舞台からの眺めが有名です。\n- **伏見稲荷大社**: 千本鳥居を歩けます。\n- **嵐山**: 竹林の小径と渡月橋。".into(),
                reply: Some(reply("", false, "unverified", 4_000, 70, None)),
            },
        ],
    }))));
    add(
        "20-wide-characters",
        "A stored chat with CJK text and emoji.",
        app,
    );

    out
}

/// Draws the app into a buffer of the given size.
pub fn draw(app: &mut App, w: u16, h: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("a test backend cannot fail");
    terminal
        .draw(|f| crate::ui::draw(f, app))
        .expect("a test backend cannot fail");
    terminal.backend().buffer().clone()
}

/// The rows of the buffer as text. A wide character fills two cells; the second is skipped.
pub fn rows(buf: &Buffer) -> Vec<String> {
    let a = buf.area;
    (a.y..a.y + a.height)
        .map(|y| {
            let mut row = String::new();
            let mut skip = 0usize;
            for x in a.x..a.x + a.width {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                let sym = buf[(x, y)].symbol();
                row.push_str(sym);
                skip = crate::text::width(sym).saturating_sub(1);
            }
            row
        })
        .collect()
}

pub fn to_text(buf: &Buffer) -> String {
    let mut out = String::new();
    for row in rows(buf) {
        out.push_str(row.trim_end());
        out.push('\n');
    }
    out
}

fn sgr(fg: Color, bg: Color, m: Modifier) -> String {
    let mut codes: Vec<String> = vec!["0".into()];
    for (flag, code) in [
        (Modifier::BOLD, "1"),
        (Modifier::DIM, "2"),
        (Modifier::ITALIC, "3"),
        (Modifier::UNDERLINED, "4"),
        (Modifier::REVERSED, "7"),
        (Modifier::CROSSED_OUT, "9"),
    ] {
        if m.contains(flag) {
            codes.push(code.into());
        }
    }
    if let Color::Indexed(n) = fg {
        codes.push(format!("38;5;{n}"));
    }
    if let Color::Indexed(n) = bg {
        codes.push(format!("48;5;{n}"));
    }
    format!("\x1b[{}m", codes.join(";"))
}

/// The buffer with its colours, as ANSI escapes (the themes use indexed colours only).
pub fn to_ansi(buf: &Buffer) -> String {
    let a = buf.area;
    let mut out = String::new();
    for y in a.y..a.y + a.height {
        let mut last = None;
        let mut skip = 0usize;
        for x in a.x..a.x + a.width {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            let cell = &buf[(x, y)];
            let style = (cell.fg, cell.bg, cell.modifier);
            if last != Some(style) {
                out.push_str(&sgr(cell.fg, cell.bg, cell.modifier));
                last = Some(style);
            }
            out.push_str(cell.symbol());
            skip = crate::text::width(cell.symbol()).saturating_sub(1);
        }
        out.push_str("\x1b[0m\n");
    }
    out
}

/// Writes every scene to `dir` as `<name>.txt` and `<name>.ans`, plus an index. Returns the number of scenes.
pub fn write(dir: &Path) -> std::io::Result<usize> {
    std::fs::create_dir_all(dir)?;
    let mut index = String::from("Nafs-Aql terminal: every screen, drawn from scripted examples by `nafs --tour`.\nThe .txt files are plain text; the .ans files carry colours (view with `cat`).\n\n");
    let plain = scenes(ThemeName::None);
    let dark = scenes(ThemeName::Dark);
    let n = plain.len();
    for (mut p, mut d) in plain.into_iter().zip(dark) {
        std::fs::write(
            dir.join(format!("{}.txt", p.name)),
            to_text(&draw(&mut p.app, TOUR_SIZE.0, TOUR_SIZE.1)),
        )?;
        std::fs::write(
            dir.join(format!("{}.ans", d.name)),
            to_ansi(&draw(&mut d.app, TOUR_SIZE.0, TOUR_SIZE.1)),
        )?;
        index.push_str(&format!("{}  {}\n", p.name, p.about));
    }
    std::fs::write(dir.join("INDEX.txt"), index)?;
    Ok(n)
}
