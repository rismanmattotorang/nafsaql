//! The interactive program: owns the terminal, turns key presses and gateway answers into [`Event`]s, and
//! carries out the [`Command`]s the [`App`] returns.

use crate::api::{ApiError, ChatRequest, Client};
use crate::app::{Action, App, Command, Event, Net};
use crate::sse::{SseParser, StreamEvent};
use crate::theme::ThemeName;
use crate::ui;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event as TermEvent, EventStream, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use futures::StreamExt;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::io::{self, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use tokio::task::JoinHandle;

pub struct Options {
    pub url: String,
    pub token: Option<String>,
    pub theme: ThemeName,
    pub mouse: bool,
}

static MOUSE: AtomicBool = AtomicBool::new(false);
static KEYS: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Puts the terminal back as it was. Safe to call more than once, and from a panic.
pub fn restore_terminal() {
    if !ACTIVE.swap(false, Ordering::SeqCst) {
        return;
    }
    let mut out = io::stdout();
    if KEYS.swap(false, Ordering::SeqCst) {
        let _ = crossterm::execute!(out, PopKeyboardEnhancementFlags);
    }
    if MOUSE.swap(false, Ordering::SeqCst) {
        let _ = crossterm::execute!(out, DisableMouseCapture);
    }
    let _ = crossterm::execute!(
        out,
        DisableBracketedPaste,
        LeaveAlternateScreen,
        crossterm::cursor::Show
    );
    let _ = disable_raw_mode();
}

struct TerminalGuard;

impl TerminalGuard {
    fn enter(mouse: bool) -> io::Result<TerminalGuard> {
        // A panic must not leave the shell in raw mode on the alternate screen: restore first, then report.
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore_terminal();
            previous(info);
        }));
        enable_raw_mode()?;
        ACTIVE.store(true, Ordering::SeqCst);
        let guard = TerminalGuard;
        let mut out = io::stdout();
        crossterm::execute!(out, EnterAlternateScreen, EnableBracketedPaste)?;
        if mouse {
            crossterm::execute!(out, EnableMouseCapture)?;
            MOUSE.store(true, Ordering::SeqCst);
        }
        // Where the terminal can tell Shift+Enter from Enter, ask it to.
        if crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false) {
            crossterm::execute!(
                out,
                PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
            )?;
            KEYS.store(true, Ordering::SeqCst);
        }
        Ok(guard)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

async fn stream(client: Client, tx: UnboundedSender<Net>, generation: u64, request: ChatRequest) {
    let resp = match client.chat_stream(&request).await {
        Ok(r) => r,
        Err(e) => {
            let _ = tx.send(Net::StreamEnded(generation, Some(e)));
            return;
        }
    };
    let mut parser = SseParser::new();
    let mut body = resp.bytes_stream();
    while let Some(chunk) = body.next().await {
        match chunk {
            Ok(bytes) => {
                for raw in parser.push(&bytes) {
                    if tx
                        .send(Net::Stream(generation, StreamEvent::parse(&raw)))
                        .is_err()
                    {
                        return;
                    }
                }
            }
            Err(e) => {
                let _ = tx.send(Net::StreamEnded(
                    generation,
                    Some(ApiError::Unreachable(e.to_string())),
                ));
                return;
            }
        }
    }
    if let Some(raw) = parser.finish() {
        let _ = tx.send(Net::Stream(generation, StreamEvent::parse(&raw)));
    }
    let _ = tx.send(Net::StreamEnded(generation, None));
}

/// Carries out one command against the gateway, in the background; the answer comes back as a [`Net`] event.
fn spawn(client: &Client, tx: &UnboundedSender<Net>, cmd: Command) -> Option<JoinHandle<()>> {
    let (c, tx) = (client.clone(), tx.clone());
    macro_rules! go {
        ($body:expr) => {{
            tokio::spawn(async move {
                let _ = tx.send($body);
            });
            None
        }};
    }
    match cmd {
        Command::FetchSystem => go!(Net::System(c.system().await)),
        Command::FetchChats(q) => go!(Net::Chats(c.chats(q.as_deref()).await)),
        Command::OpenChat(id) => go!(Net::ChatOpened(c.chat(&id).await)),
        Command::StartStream {
            generation,
            request,
        } => Some(tokio::spawn(stream(c, tx, generation, request))),
        Command::RenameChat { id, title } => go!(Net::Done(
            Action::RenameChat,
            c.rename_chat(&id, &title).await
        )),
        Command::PinChat { id, pinned } => {
            go!(Net::Done(Action::PinChat, c.pin_chat(&id, pinned).await))
        }
        Command::DeleteChat(id) => go!(Net::Done(
            Action::DeleteChat(id.clone()),
            c.delete_chat(&id).await
        )),
        Command::FetchKnowledgeBases => go!(Net::KnowledgeBases(c.knowledge_bases().await)),
        Command::SearchKnowledge { kb, query } => {
            go!(Net::Hits(c.search_knowledge(&kb, &query).await))
        }
        Command::FetchMemory => go!(Net::Memory(c.memory().await)),
        Command::AddMemory(text) => go!(Net::Done(Action::AddMemory, c.add_memory(&text).await)),
        Command::ForgetMemory(id) => {
            go!(Net::Done(Action::ForgetMemory, c.forget_memory(&id).await))
        }
        Command::FsList(uri) => go!(Net::FsListing(c.fs_list(&uri).await)),
        Command::FsRead(uri) => go!(Net::FsFile(c.fs_read(&uri).await)),
        Command::FetchModelFiles => go!(Net::ModelFiles(c.model_files().await)),
        Command::SetEngine(name) => go!(Net::Done(
            Action::SetEngine(name.clone()),
            c.set_engine(&name).await
        )),
        Command::StopStream | Command::Copy(_) | Command::Redraw | Command::Quit => None,
    }
}

/// Runs the terminal until the person leaves.
pub async fn run(opts: Options) -> anyhow::Result<()> {
    if !io::stdout().is_terminal() || !io::stdin().is_terminal() {
        anyhow::bail!("nafs needs a terminal to draw in. In a script or a pipe, use: nafs ask \"your question\"");
    }
    let client = Client::new(&opts.url, opts.token);
    let mut app = App::new(client.base(), opts.theme);
    let _guard = TerminalGuard::enter(opts.mouse)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;

    let (tx, mut rx) = unbounded_channel::<Net>();
    let mut answer: Option<JoinHandle<()>> = None;
    let mut keys = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(120));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let started = Instant::now();
    let mut commands = app.start();
    let mut dirty = true;

    loop {
        for cmd in commands.drain(..) {
            match cmd {
                Command::Quit => {
                    if let Some(h) = answer.take() {
                        h.abort();
                    }
                    return Ok(());
                }
                Command::StopStream => {
                    // Dropping the connection is how the gateway is told to stop working on the answer.
                    if let Some(h) = answer.take() {
                        h.abort();
                    }
                }
                Command::Redraw => {
                    // Clears and draws everything again. `Terminal::clear` is not used: it first asks the terminal
                    // where the cursor is, and fails when the answer is slow (over SSH, in some multiplexers).
                    let size = terminal.size()?;
                    terminal.resize(ratatui::layout::Rect::new(0, 0, size.width, size.height))?;
                }
                Command::Copy(text) => {
                    let mut out = io::stdout();
                    write!(
                        out,
                        "\x1b]52;c;{}\x07",
                        crate::text::base64(text.as_bytes())
                    )?;
                    out.flush()?;
                }
                other => {
                    if let Some(h) = spawn(&client, &tx, other) {
                        if let Some(old) = answer.replace(h) {
                            old.abort();
                        }
                    }
                }
            }
        }
        if dirty {
            terminal.draw(|f| ui::draw(f, &mut app))?;
            dirty = false;
        }
        let event = tokio::select! {
            e = keys.next() => match e {
                Some(Ok(TermEvent::Key(k))) => Event::Key(k),
                Some(Ok(TermEvent::Mouse(m))) => Event::Mouse(m),
                Some(Ok(TermEvent::Paste(s))) => Event::Paste(s),
                Some(Ok(TermEvent::Resize(..))) => Event::Resize,
                Some(Ok(_)) => continue,
                // The terminal went away (the window was closed): leave quietly.
                Some(Err(_)) | None => return Ok(()),
            },
            Some(n) = rx.recv() => Event::Net(n),
            _ = tick.tick() => Event::Tick,
        };
        app.set_now(started.elapsed());
        let is_tick = matches!(event, Event::Tick);
        let notice_before = app.notice.clone();
        commands = app.update(event);
        // Tokens arrive faster than a frame is worth drawing: take all that are waiting, then draw once.
        while let Ok(n) = rx.try_recv() {
            commands.extend(app.update(Event::Net(n)));
            dirty = true;
        }
        // A tick only needs a new frame when something on screen moves with time.
        dirty |=
            !is_tick || app.is_streaming() || app.notice != notice_before || !commands.is_empty();
    }
}
