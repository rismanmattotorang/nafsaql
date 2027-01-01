//! State and update logic. Nothing here touches the terminal or the network: an [`Event`] comes in, the state
//! changes, and a list of [`Command`]s comes out for the runtime to carry out. Time is a number the runtime (or
//! a test) sets with [`App::set_now`].

use crate::api::{
    ApiError, Chat, ChatRequest, ChatSummary, FsFile, FsItem, FsListing, Hit, KnowledgeBase,
    MemoryList, ModelFile, SystemInfo,
};
use crate::commands::{self, Completion, Slash};
use crate::composer::{Composer, History};
use crate::sse::{Check, Reply, StreamEvent};
use crate::theme::{Theme, ThemeName};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::text::Line;
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum Event {
    Key(KeyEvent),
    Mouse(MouseEvent),
    Paste(String),
    Resize,
    Tick,
    Net(Net),
}

/// Something the gateway answered.
#[derive(Debug, Clone)]
pub enum Net {
    System(Result<SystemInfo, ApiError>),
    Chats(Result<Vec<ChatSummary>, ApiError>),
    ChatOpened(Result<Chat, ApiError>),
    Stream(u64, StreamEvent),
    /// The answer's connection closed; with an error when it could not be opened or broke.
    StreamEnded(u64, Option<ApiError>),
    KnowledgeBases(Result<Vec<KnowledgeBase>, ApiError>),
    Hits(Result<Vec<Hit>, ApiError>),
    Memory(Result<MemoryList, ApiError>),
    FsListing(Result<FsListing, ApiError>),
    FsFile(Result<FsFile, ApiError>),
    ModelFiles(Result<Vec<ModelFile>, ApiError>),
    Done(Action, Result<(), ApiError>),
}

/// A change that was asked of the gateway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    RenameChat,
    PinChat,
    DeleteChat(String),
    AddMemory,
    ForgetMemory,
    SetEngine(String),
}

/// What the runtime must do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    FetchSystem,
    FetchChats(Option<String>),
    OpenChat(String),
    StartStream {
        generation: u64,
        request: ChatRequest,
    },
    StopStream,
    RenameChat {
        id: String,
        title: String,
    },
    PinChat {
        id: String,
        pinned: bool,
    },
    DeleteChat(String),
    FetchKnowledgeBases,
    SearchKnowledge {
        kb: String,
        query: String,
    },
    FetchMemory,
    AddMemory(String),
    ForgetMemory(String),
    FsList(String),
    FsRead(String),
    FetchModelFiles,
    SetEngine(String),
    /// Put text on the clipboard (OSC 52).
    Copy(String),
    Redraw,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conn {
    Connecting,
    Online,
    /// The gateway does not answer.
    Offline,
    /// The gateway wants a token.
    Unauthorized,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Chat,
    Chats,
    Knowledge,
    Memory,
    Files,
    Status,
    Models,
}

/// Who answers: the gateway's routing, System 1 only, or System 2 only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Auto,
    Quick,
    Thorough,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Auto => "auto",
            Mode::Quick => "quick",
            Mode::Thorough => "thorough",
        }
    }
    fn parse(s: &str) -> Option<Mode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" | "routed" => Some(Mode::Auto),
            "quick" | "fast" | "1" | "system1" => Some(Mode::Quick),
            "thorough" | "slow" | "2" | "system2" => Some(Mode::Thorough),
            _ => None,
        }
    }
    fn next(self) -> Mode {
        match self {
            Mode::Auto => Mode::Quick,
            Mode::Quick => Mode::Thorough,
            Mode::Thorough => Mode::Auto,
        }
    }
}

/// Which part of the platform wrote (or is writing) an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    System1,
    System2,
    /// The reasoning cache: a method worked out earlier ran again; no model wrote.
    Reused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerState {
    /// Sent; nothing has come back yet.
    Waiting,
    Writing,
    Done,
    Stopped,
    Failed(String),
}

/// One answer, while it is written and after.
#[derive(Debug, Clone)]
pub struct Answer {
    pub fast: String,
    pub slow: String,
    pub reasoning: String,
    pub escalated: bool,
    /// The routing's own words for why System 2 took over (shown with the details).
    pub escalation: Option<String>,
    /// The step in progress, as the gateway names it.
    pub phase: Option<(String, String)>,
    /// What happened, in order: routing, checks, retries, warnings.
    pub steps: Vec<String>,
    pub checks: Vec<Check>,
    pub degraded: Option<String>,
    pub started: Duration,
    pub first_token: Option<Duration>,
    pub finished: Option<Duration>,
    /// Tokens received (thinking included); the live tokens-per-second figure is this over time.
    pub tokens: u64,
    pub state: AnswerState,
    pub reply: Option<Reply>,
    pub(crate) cache: Option<(u16, bool, Vec<Line<'static>>)>,
}

impl Answer {
    pub fn new(now: Duration) -> Answer {
        Answer {
            fast: String::new(),
            slow: String::new(),
            reasoning: String::new(),
            escalated: false,
            escalation: None,
            phase: None,
            steps: Vec::new(),
            checks: Vec::new(),
            degraded: None,
            started: now,
            first_token: None,
            finished: None,
            tokens: 0,
            state: AnswerState::Waiting,
            reply: None,
            cache: None,
        }
    }

    /// An answer read back from a stored conversation.
    pub fn stored(content: String, reply: Option<Reply>) -> Answer {
        let mut a = Answer::new(Duration::ZERO);
        a.state = AnswerState::Done;
        a.finished = Some(Duration::ZERO);
        match &reply {
            Some(r) if r.slow => a.slow = content,
            _ => a.fast = content,
        }
        a.escalated = reply.as_ref().is_some_and(|r| r.slow);
        a.reply = reply;
        a
    }

    pub fn live(&self) -> bool {
        matches!(self.state, AnswerState::Waiting | AnswerState::Writing)
    }

    pub fn who(&self) -> Who {
        if let Some(r) = &self.reply {
            return if r.trace_state == "C" {
                Who::Reused
            } else if r.slow {
                Who::System2
            } else {
                Who::System1
            };
        }
        match self.phase.as_ref().map(|p| p.0.as_str()) {
            Some("C") => Who::Reused,
            Some("M") => Who::System2,
            _ if self.escalated || !self.slow.is_empty() || !self.reasoning.is_empty() => {
                Who::System2
            }
            _ => Who::System1,
        }
    }

    /// The answer as it stands: the final text, else System 2's once it took over, else the quick draft.
    pub fn text(&self) -> &str {
        match &self.reply {
            Some(r) if !r.text.is_empty() => &r.text,
            _ if self.escalated || !self.slow.is_empty() => &self.slow,
            _ => &self.fast,
        }
    }

    pub fn elapsed_ms(&self, now: Duration) -> u64 {
        if let Some(r) = &self.reply {
            if r.wall_ms > 0 {
                return r.wall_ms;
            }
        }
        self.finished
            .unwrap_or(now)
            .saturating_sub(self.started)
            .as_millis() as u64
    }

    pub fn tokens_per_s(&self, now: Duration) -> Option<f64> {
        if let Some(r) = self.reply.as_ref().and_then(Reply::tokens_per_s) {
            return Some(r);
        }
        let first = self.first_token?;
        let ms = self
            .finished
            .unwrap_or(now)
            .saturating_sub(first)
            .as_millis() as f64;
        (self.tokens >= 2 && ms >= 200.0).then(|| (self.tokens - 1) as f64 * 1000.0 / ms)
    }
}

#[derive(Debug, Clone)]
pub enum Turn {
    User(String),
    Assistant(Box<Answer>),
    /// A line from the terminal itself (a command's result).
    Note(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Good,
    Bad,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub kind: NoticeKind,
    until: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirm {
    DeleteChat(String),
    ForgetMemory(String),
    SetEngine(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputAction {
    RenameChat(String),
    AddMemory,
    SearchKnowledge(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overlay {
    Help {
        scroll: usize,
    },
    Confirm {
        question: String,
        detail: String,
        verb: String,
        action: Confirm,
    },
    Input {
        title: String,
        input: Composer,
        action: InputAction,
    },
}

#[derive(Debug, Clone, Default)]
pub struct ChatsView {
    pub items: Vec<ChatSummary>,
    pub selected: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub query: String,
    pub searching: bool,
}

#[derive(Debug, Clone, Default)]
pub struct HitsView {
    pub kb: String,
    pub kb_name: String,
    pub query: String,
    pub items: Vec<Hit>,
    pub selected: usize,
    pub scroll: usize,
    pub loading: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct KnowledgeView {
    pub bases: Vec<KnowledgeBase>,
    pub selected: usize,
    pub loading: bool,
    pub loaded: bool,
    pub error: Option<String>,
    pub hits: Option<HitsView>,
}

#[derive(Debug, Clone, Default)]
pub struct MemoryView {
    pub list: MemoryList,
    pub selected: usize,
    pub loading: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct FilesView {
    pub uri: String,
    pub parent: Option<String>,
    pub items: Vec<FsItem>,
    pub selected: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub file: Option<FsFile>,
    pub file_scroll: usize,
}

#[derive(Debug, Clone, Default)]
pub struct ModelsView {
    pub files: Vec<ModelFile>,
    pub selected: usize,
    pub loading: bool,
    pub error: Option<String>,
}

pub struct App {
    pub theme: Theme,
    pub base_url: String,
    now: Duration,
    pub conn: Conn,
    pub system: Option<SystemInfo>,
    system_asked: Option<Duration>,
    system_pending: bool,
    pub view: View,
    pub overlay: Option<Overlay>,
    pub chat_id: Option<String>,
    pub chat_title: String,
    pub turns: Vec<Turn>,
    /// Generation of the answer being written, if one is.
    streaming: Option<u64>,
    generation: u64,
    pub composer: Composer,
    pub history: History,
    pub popup_selected: usize,
    /// Lines the transcript is scrolled up from its end (0 follows new text).
    pub scroll: usize,
    /// Set by the drawing code: how far the transcript can scroll and how tall a page is.
    pub max_scroll: usize,
    pub page: usize,
    pub details: bool,
    pub kb: Option<(String, String)>,
    pub mode: Mode,
    pub chats: ChatsView,
    pub knowledge: KnowledgeView,
    pub memory: MemoryView,
    pub files: FilesView,
    pub models: ModelsView,
    pub status_scroll: usize,
    pub notice: Option<Notice>,
    quit_armed: Option<Duration>,
    pub frame: u64,
}

const QUIT_WINDOW: Duration = Duration::from_secs(2);

fn step(selected: &mut usize, len: usize, delta: isize) {
    if len == 0 {
        *selected = 0;
        return;
    }
    *selected = (*selected as isize + delta).clamp(0, len as isize - 1) as usize;
}

/// Moves a list selection for the keys every list shares. True when the key was one of them.
fn list_key(key: &KeyEvent, selected: &mut usize, len: usize) -> bool {
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => step(selected, len, -1),
        KeyCode::Down | KeyCode::Char('j') => step(selected, len, 1),
        KeyCode::PageUp => step(selected, len, -10),
        KeyCode::PageDown => step(selected, len, 10),
        KeyCode::Home | KeyCode::Char('g') => step(selected, len, isize::MIN / 2),
        KeyCode::End | KeyCode::Char('G') => step(selected, len, isize::MAX / 2),
        _ => return false,
    }
    true
}

impl App {
    pub fn new(base_url: &str, theme: ThemeName) -> App {
        App {
            theme: Theme::new(theme),
            base_url: base_url.to_string(),
            now: Duration::ZERO,
            conn: Conn::Connecting,
            system: None,
            system_asked: None,
            system_pending: false,
            view: View::Chat,
            overlay: None,
            chat_id: None,
            chat_title: String::new(),
            turns: Vec::new(),
            streaming: None,
            generation: 0,
            composer: Composer::default(),
            history: History::default(),
            popup_selected: 0,
            scroll: 0,
            max_scroll: 0,
            page: 10,
            details: false,
            kb: None,
            mode: Mode::Auto,
            chats: ChatsView::default(),
            knowledge: KnowledgeView::default(),
            memory: MemoryView::default(),
            files: FilesView {
                uri: "nafs://".into(),
                ..Default::default()
            },
            models: ModelsView::default(),
            status_scroll: 0,
            notice: None,
            quit_armed: None,
            frame: 0,
        }
    }

    /// What to ask the gateway for when the terminal opens.
    pub fn start(&mut self) -> Vec<Command> {
        self.system_pending = true;
        self.system_asked = Some(self.now);
        vec![
            Command::FetchSystem,
            Command::FetchChats(None),
            Command::FetchKnowledgeBases,
        ]
    }

    pub fn now(&self) -> Duration {
        self.now
    }
    pub fn set_now(&mut self, now: Duration) {
        self.now = now;
    }
    pub fn is_streaming(&self) -> bool {
        self.streaming.is_some()
    }
    /// The number that tags the events of the answer being written.
    pub fn stream_generation(&self) -> Option<u64> {
        self.streaming
    }
    pub fn set_theme(&mut self, name: ThemeName) {
        self.theme = Theme::new(name);
        self.invalidate();
    }

    fn invalidate(&mut self) {
        for t in &mut self.turns {
            if let Turn::Assistant(a) = t {
                a.cache = None;
            }
        }
    }

    pub fn say(&mut self, text: impl Into<String>, kind: NoticeKind) {
        let secs = if kind == NoticeKind::Bad { 8 } else { 4 };
        self.notice = Some(Notice {
            text: text.into(),
            kind,
            until: self.now + Duration::from_secs(secs),
        });
    }

    fn live_answer(&mut self) -> Option<&mut Answer> {
        self.streaming?;
        match self.turns.last_mut() {
            Some(Turn::Assistant(a)) => Some(a),
            _ => None,
        }
    }

    pub fn last_answer(&self) -> Option<&Answer> {
        self.turns.iter().rev().find_map(|t| match t {
            Turn::Assistant(a) => Some(a.as_ref()),
            _ => None,
        })
    }

    /// The completion list for what is typed, when the composer holds the start of a command.
    pub fn completions(&self) -> Vec<Completion> {
        if self.view != View::Chat || self.overlay.is_some() {
            return Vec::new();
        }
        let kbs: Vec<String> = self
            .knowledge
            .bases
            .iter()
            .map(|k| k.name.clone())
            .collect();
        let engines: Vec<String> = self
            .system
            .as_ref()
            .map(|s| s.engines.iter().map(|e| e.name.clone()).collect())
            .unwrap_or_default();
        commands::complete(
            self.composer.text(),
            commands::Context {
                knowledge_bases: &kbs,
                engines: &engines,
            },
        )
    }

    /// True when the engine that would answer is known to be down.
    pub fn engine_down(&self) -> bool {
        self.conn == Conn::Online
            && self.system.as_ref().is_some_and(|s| {
                !(s.engines.is_empty()
                    || s.system1().is_some_and(|r| r.ok) && s.system2().is_some_and(|r| r.ok))
            })
    }

    pub fn update(&mut self, event: Event) -> Vec<Command> {
        let mut out = Vec::new();
        match event {
            Event::Key(k) if k.kind != KeyEventKind::Release => self.on_key(k, &mut out),
            Event::Key(_) => {}
            Event::Mouse(m) => self.on_mouse(m),
            Event::Paste(s) => self.on_paste(&s),
            Event::Resize => self.invalidate(),
            Event::Tick => self.on_tick(&mut out),
            Event::Net(n) => self.on_net(n, &mut out),
        }
        out
    }

    // ------------------------------------------------------------------------------------------ time

    fn on_tick(&mut self, out: &mut Vec<Command>) {
        self.frame = self.frame.wrapping_add(1);
        if self.notice.as_ref().is_some_and(|n| self.now >= n.until) {
            self.notice = None;
        }
        if self.quit_armed.is_some_and(|t| self.now >= t + QUIT_WINDOW) {
            self.quit_armed = None;
        }
        // The status line is kept fresh: every 5 s when all is well, every 2 s while the gateway is away.
        let every = Duration::from_secs(if self.conn == Conn::Online { 5 } else { 2 });
        let due = self.system_asked.is_none_or(|t| self.now >= t + every);
        // An unanswered request is given up on after 10 s so that polling never stops for good.
        let stuck = self
            .system_asked
            .is_some_and(|t| self.now >= t + Duration::from_secs(10));
        if due && (!self.system_pending || stuck) {
            self.system_pending = true;
            self.system_asked = Some(self.now);
            out.push(Command::FetchSystem);
        }
    }

    // ------------------------------------------------------------------------------------------ keys

    fn on_key(&mut self, key: KeyEvent, out: &mut Vec<Command>) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            return self.on_ctrl_c(out);
        }
        self.quit_armed = None;
        if self.overlay.is_some() {
            return self.on_overlay_key(key, out);
        }
        match key.code {
            KeyCode::F(1) => return self.overlay = Some(Overlay::Help { scroll: 0 }),
            KeyCode::F(2) => return self.open_view(View::Chats, out),
            KeyCode::F(3) => return self.open_view(View::Knowledge, out),
            KeyCode::F(4) => return self.open_view(View::Files, out),
            KeyCode::F(5) => return self.open_view(View::Status, out),
            KeyCode::Char('l') if ctrl => return out.push(Command::Redraw),
            KeyCode::Char('n') if ctrl => return self.new_chat(out),
            KeyCode::Char('o') if ctrl => return self.open_view(View::Chats, out),
            _ => {}
        }
        match self.view {
            View::Chat => self.on_chat_key(key, out),
            View::Chats => self.on_chats_key(key, out),
            View::Knowledge => self.on_knowledge_key(key, out),
            View::Memory => self.on_memory_key(key, out),
            View::Files => self.on_files_key(key, out),
            View::Status => self.on_status_key(key, out),
            View::Models => self.on_models_key(key, out),
        }
    }

    /// Ctrl-C: once stops the answer (or clears the box) and says how to leave; a second within two seconds leaves.
    fn on_ctrl_c(&mut self, out: &mut Vec<Command>) {
        if self.quit_armed.is_some_and(|t| self.now < t + QUIT_WINDOW) {
            out.push(Command::StopStream);
            out.push(Command::Quit);
            return;
        }
        if self.is_streaming() {
            self.stop_stream(out);
            self.say("Stopped. Press Ctrl-C again to quit.", NoticeKind::Info);
        } else {
            if self.view == View::Chat && self.overlay.is_none() && !self.composer.is_empty() {
                self.composer.take();
            }
            self.overlay = None;
            self.say("Press Ctrl-C again to quit.", NoticeKind::Info);
        }
        self.quit_armed = Some(self.now);
    }

    fn stop_stream(&mut self, out: &mut Vec<Command>) {
        let now = self.now;
        if let Some(a) = self.live_answer() {
            a.state = AnswerState::Stopped;
            a.finished = Some(now);
            a.cache = None;
        }
        if self.streaming.take().is_some() {
            out.push(Command::StopStream);
        }
    }

    fn on_chat_key(&mut self, key: KeyEvent, out: &mut Vec<Command>) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let completions = self.completions();
        let before = self.composer.text().to_string();
        match key.code {
            KeyCode::Esc => {
                if self.is_streaming() {
                    self.stop_stream(out);
                    self.say("Stopped.", NoticeKind::Info);
                } else if !completions.is_empty() {
                    self.composer.take();
                } else if self.scroll > 0 {
                    self.scroll = 0;
                }
            }
            KeyCode::Enter if alt || shift || ctrl => self.composer.insert_char('\n'),
            KeyCode::Char('j') if ctrl => self.composer.insert_char('\n'),
            KeyCode::Enter => {
                // Enter on the completion list runs the chosen command when the name is still being typed.
                if let Some(c) =
                    completions.get(self.popup_selected.min(completions.len().saturating_sub(1)))
                {
                    if !self.composer.text().contains(' ') {
                        if c.complete {
                            self.composer.set(&c.replacement);
                        } else {
                            self.composer.set(&format!("{} ", c.replacement));
                            return;
                        }
                    }
                }
                self.submit(out);
            }
            KeyCode::Tab => {
                if let Some(c) =
                    completions.get(self.popup_selected.min(completions.len().saturating_sub(1)))
                {
                    let needs_more = !c.complete || !self.composer.text().contains(' ');
                    let text = if needs_more && !c.replacement.ends_with(' ') {
                        format!("{} ", c.replacement)
                    } else {
                        c.replacement.clone()
                    };
                    self.composer.set(&text);
                }
            }
            // The arrows choose in the completion list, unless they are walking the history (an earlier command
            // recalled with Up must not trap the walk).
            KeyCode::Up if !completions.is_empty() && !self.history.browsing() => {
                step(&mut self.popup_selected, completions.len(), -1)
            }
            KeyCode::Down if !completions.is_empty() && !self.history.browsing() => {
                step(&mut self.popup_selected, completions.len(), 1)
            }
            KeyCode::Up if ctrl || shift => self.scroll_by(1),
            KeyCode::Down if ctrl || shift => self.scroll_by(-1),
            KeyCode::Up => {
                if !self.composer.up() && (self.composer.is_empty() || self.history.browsing()) {
                    if let Some(h) = self.history.earlier(&before) {
                        let h = h.to_string();
                        self.composer.set(&h);
                    }
                }
                return;
            }
            KeyCode::Down => {
                if !self.composer.down() && self.history.browsing() {
                    if let Some(h) = self.history.later() {
                        let h = h.to_string();
                        self.composer.set(&h);
                    }
                }
                return;
            }
            KeyCode::PageUp => self.scroll_by(self.page.max(2) as isize - 1),
            KeyCode::PageDown => self.scroll_by(1 - self.page.max(2) as isize),
            KeyCode::Home if ctrl => self.scroll = self.max_scroll,
            KeyCode::End if ctrl => self.scroll = 0,
            KeyCode::Char('?') if self.composer.is_empty() => {
                self.overlay = Some(Overlay::Help { scroll: 0 })
            }
            KeyCode::Char('r') if ctrl => self.retry(out),
            KeyCode::Char('t') if ctrl => self.toggle_details(),
            KeyCode::Char('d') if ctrl => {
                if self.composer.is_empty() {
                    out.push(Command::StopStream);
                    out.push(Command::Quit);
                } else {
                    self.composer.delete();
                }
            }
            _ => edit_key(&mut self.composer, &key, true),
        }
        if self.composer.text() != before {
            self.popup_selected = 0;
            self.history.reset();
        }
    }

    fn scroll_by(&mut self, lines: isize) {
        self.scroll = (self.scroll as isize + lines).clamp(0, self.max_scroll as isize) as usize;
    }

    fn toggle_details(&mut self) {
        self.details = !self.details;
        self.invalidate();
        self.say(
            if self.details {
                "Showing the steps behind each answer."
            } else {
                "Steps hidden."
            },
            NoticeKind::Info,
        );
    }

    fn on_mouse(&mut self, m: MouseEvent) {
        let delta: isize = match m.kind {
            MouseEventKind::ScrollUp => 3,
            MouseEventKind::ScrollDown => -3,
            _ => return,
        };
        if let Some(Overlay::Help { scroll }) = &mut self.overlay {
            *scroll = (*scroll as isize - delta).max(0) as usize;
            return;
        }
        if self.overlay.is_some() {
            return;
        }
        match self.view {
            View::Chat => self.scroll_by(delta),
            View::Chats => step(&mut self.chats.selected, self.chats.items.len(), -delta),
            View::Knowledge => match &mut self.knowledge.hits {
                Some(h) => step(&mut h.selected, h.items.len(), -delta.signum()),
                None => step(
                    &mut self.knowledge.selected,
                    self.knowledge.bases.len(),
                    -delta,
                ),
            },
            View::Memory => step(
                &mut self.memory.selected,
                self.memory.list.items.len(),
                -delta,
            ),
            View::Files if self.files.file.is_some() => {
                self.files.file_scroll = (self.files.file_scroll as isize - delta).max(0) as usize
            }
            View::Files => step(&mut self.files.selected, self.files.items.len(), -delta),
            View::Status => {
                self.status_scroll = (self.status_scroll as isize - delta).max(0) as usize
            }
            View::Models => {
                let n = self.system.as_ref().map(|s| s.engines.len()).unwrap_or(0);
                step(&mut self.models.selected, n, -delta.signum());
            }
        }
    }

    fn on_paste(&mut self, s: &str) {
        match &mut self.overlay {
            Some(Overlay::Input { input, .. }) => input.insert_str(&crate::text::one_line(s)),
            Some(_) => {}
            None if self.view == View::Chat => {
                self.composer.insert_str(s);
                self.popup_selected = 0;
            }
            None if self.view == View::Chats && self.chats.searching => {
                self.chats.query.push_str(&crate::text::one_line(s))
            }
            None => {}
        }
    }

    // ------------------------------------------------------------------------------------------ sending

    fn submit(&mut self, out: &mut Vec<Command>) {
        let text = self.composer.text().trim().to_string();
        if text.is_empty() {
            return;
        }
        if commands::is_command(&text) {
            self.composer.take();
            self.history.push(&text);
            match commands::parse(&text) {
                Ok(cmd) => self.run_slash(cmd, out),
                Err(e) => self.say(e, NoticeKind::Bad),
            }
            return;
        }
        if self.is_streaming() {
            // The question stays in the box.
            self.say(
                "An answer is still being written. Press Esc to stop it, or wait.",
                NoticeKind::Info,
            );
            return;
        }
        self.composer.take();
        self.history.push(&text);
        self.send(text, None, out);
    }

    fn send(&mut self, text: String, rewind_to: Option<usize>, out: &mut Vec<Command>) {
        self.generation += 1;
        self.streaming = Some(self.generation);
        self.scroll = 0;
        let request = ChatRequest {
            conversation_id: self.chat_id.clone(),
            text: text.clone(),
            force_slow: match self.mode {
                Mode::Auto => None,
                Mode::Quick => Some(false),
                Mode::Thorough => Some(true),
            },
            kb: self.kb.as_ref().map(|k| k.0.clone()),
            rewind_to,
            ephemeral: false,
        };
        self.turns.push(Turn::User(text));
        self.turns
            .push(Turn::Assistant(Box::new(Answer::new(self.now))));
        out.push(Command::StartStream {
            generation: self.generation,
            request,
        });
    }

    /// Asks the last question again. What followed it is replaced, here and in the stored conversation.
    fn retry(&mut self, out: &mut Vec<Command>) {
        if self.is_streaming() {
            return self.say(
                "An answer is still being written. Press Esc to stop it first.",
                NoticeKind::Info,
            );
        }
        let Some(idx) = self.turns.iter().rposition(|t| matches!(t, Turn::User(_))) else {
            return self.say("There is no question to ask again yet.", NoticeKind::Info);
        };
        let Turn::User(text) = self.turns[idx].clone() else {
            return;
        };
        // Stored messages before that question: each finished answer and the question it answered.
        let stored = 2 * self.turns[..idx]
            .iter()
            .filter(|t| matches!(t, Turn::Assistant(a) if a.state == AnswerState::Done))
            .count();
        self.turns.truncate(idx);
        self.send(text, Some(stored), out);
    }

    fn new_chat(&mut self, out: &mut Vec<Command>) {
        self.stop_stream(out);
        self.chat_id = None;
        self.chat_title.clear();
        self.turns.clear();
        self.scroll = 0;
        self.view = View::Chat;
    }

    fn open_view(&mut self, view: View, out: &mut Vec<Command>) {
        self.view = view;
        match view {
            View::Chat => {}
            View::Chats => {
                self.chats.loading = true;
                self.chats.searching = false;
                out.push(Command::FetchChats(
                    (!self.chats.query.is_empty()).then(|| self.chats.query.clone()),
                ));
            }
            View::Knowledge => {
                self.knowledge.loading = true;
                self.knowledge.hits = None;
                out.push(Command::FetchKnowledgeBases);
            }
            View::Memory => {
                self.memory.loading = true;
                out.push(Command::FetchMemory);
            }
            View::Files => {
                self.files.loading = true;
                self.files.file = None;
                out.push(Command::FsList(self.files.uri.clone()));
            }
            View::Status => {
                self.status_scroll = 0;
                out.push(Command::FetchSystem);
            }
            View::Models => {
                self.models.loading = true;
                out.push(Command::FetchSystem);
                out.push(Command::FetchModelFiles);
            }
        }
    }

    fn run_slash(&mut self, cmd: Slash, out: &mut Vec<Command>) {
        match cmd {
            Slash::New => self.new_chat(out),
            Slash::Chats(q) => {
                self.chats.query = q.unwrap_or_default();
                self.chats.selected = 0;
                self.open_view(View::Chats, out);
            }
            Slash::Rename(title) => match (&self.chat_id, title) {
                (None, _) => self.say("This chat has no messages yet, so there is nothing to rename.", NoticeKind::Info),
                (Some(id), Some(title)) => out.push(Command::RenameChat { id: id.clone(), title }),
                (Some(id), None) => {
                    let mut input = Composer::default();
                    input.set(&self.chat_title);
                    self.overlay = Some(Overlay::Input { title: "Rename this chat".into(), input, action: InputAction::RenameChat(id.clone()) });
                }
            },
            Slash::Kb(arg) => self.slash_kb(arg, out),
            Slash::Memory(arg) => match arg {
                None => self.open_view(View::Memory, out),
                Some(a) => match a.strip_prefix("add").map(str::trim) {
                    Some(note) if !note.is_empty() => out.push(Command::AddMemory(note.to_string())),
                    Some(_) => self.overlay = Some(Overlay::Input { title: "Note to remember".into(), input: Composer::default(), action: InputAction::AddMemory }),
                    None => self.say("Use /memory to see what is remembered, or /memory add <note> to keep a note.", NoticeKind::Info),
                },
            },
            Slash::Files(arg) => {
                if let Some(a) = arg {
                    self.files.uri = if a.starts_with("nafs://") { a } else { format!("nafs://{}", a.trim_start_matches('/')) };
                    self.files.selected = 0;
                }
                self.open_view(View::Files, out);
            }
            Slash::Status => self.open_view(View::Status, out),
            Slash::Model(arg) => match arg {
                None => self.open_view(View::Models, out),
                Some(name) => self.ask_engine(&name),
            },
            Slash::Mode(arg) => {
                let mode = match arg.as_deref() {
                    None => Some(self.mode.next()),
                    Some(a) => Mode::parse(a),
                };
                match mode {
                    Some(m) => {
                        self.mode = m;
                        self.say(
                            match m {
                                Mode::Auto => "Mode: auto. System 1 answers first; hard questions go to System 2.",
                                Mode::Quick => "Mode: quick. Only System 1 answers.",
                                Mode::Thorough => "Mode: thorough. Only System 2 answers; expect to wait longer.",
                            },
                            NoticeKind::Good,
                        );
                    }
                    None => self.say("The modes are auto, quick and thorough.", NoticeKind::Bad),
                }
            }
            Slash::Theme(arg) => {
                let name = match arg.as_deref() {
                    None => Some(self.theme.name.next()),
                    Some(a) => ThemeName::parse(a),
                };
                match name {
                    Some(n) => {
                        self.set_theme(n);
                        self.say(format!("Theme: {}.", n.as_str()), NoticeKind::Good);
                    }
                    None => self.say("The themes are dark, light and none.", NoticeKind::Bad),
                }
            }
            Slash::Retry => self.retry(out),
            Slash::Details => self.toggle_details(),
            Slash::Copy => match self.last_answer().map(|a| a.text().to_string()).filter(|t| !t.is_empty()) {
                Some(t) => {
                    out.push(Command::Copy(t));
                    self.say("Copied the last answer.", NoticeKind::Good);
                }
                None => self.say("There is no answer to copy yet.", NoticeKind::Info),
            },
            Slash::Help => self.overlay = Some(Overlay::Help { scroll: 0 }),
            Slash::Quit => {
                out.push(Command::StopStream);
                out.push(Command::Quit);
            }
        }
    }

    /// Splits `/kb <name> [question]`: the longest knowledge-base name (or id) the text starts with, then the rest.
    pub fn resolve_kb<'a>(&self, arg: &'a str) -> Option<(&KnowledgeBase, &'a str)> {
        let lower = arg.to_lowercase();
        let starts = |name: &str| {
            let n = name.to_lowercase();
            (!n.is_empty()
                && lower.starts_with(&n)
                && lower[n.len()..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace))
            .then_some(n.len())
        };
        let exact = self
            .knowledge
            .bases
            .iter()
            .filter_map(|k| {
                starts(&k.name)
                    .into_iter()
                    .chain(starts(&k.id))
                    .max()
                    .map(|n| (n, k))
            })
            .max_by_key(|(n, _)| *n);
        if let Some((n, k)) = exact {
            return Some((k, arg.get(n..).unwrap_or("").trim()));
        }
        // Otherwise the first word, when it begins exactly one name.
        let (word, rest) = arg.split_once(char::is_whitespace).unwrap_or((arg, ""));
        let w = word.to_lowercase();
        let mut found = self.knowledge.bases.iter().filter(|k| {
            k.name.to_lowercase().starts_with(&w) || k.id.to_lowercase().starts_with(&w)
        });
        match (found.next(), found.next()) {
            (Some(k), None) => Some((k, rest.trim())),
            _ => None,
        }
    }

    fn slash_kb(&mut self, arg: Option<String>, out: &mut Vec<Command>) {
        let Some(arg) = arg else {
            return self.open_view(View::Knowledge, out);
        };
        if matches!(arg.to_ascii_lowercase().as_str(), "off" | "none" | "clear") {
            self.kb = None;
            return self.say("Answering without a knowledge base.", NoticeKind::Good);
        }
        match self
            .resolve_kb(&arg)
            .map(|(k, q)| (k.id.clone(), k.name.clone(), q.to_string()))
        {
            Some((id, name, q)) if q.is_empty() => {
                self.say(
                    format!("Answers in this chat now use “{name}”. /kb off turns it off."),
                    NoticeKind::Good,
                );
                self.kb = Some((id, name));
            }
            Some((id, name, q)) => {
                self.view = View::Knowledge;
                self.knowledge.hits = Some(HitsView {
                    kb: id.clone(),
                    kb_name: name,
                    query: q.clone(),
                    loading: true,
                    ..Default::default()
                });
                out.push(Command::SearchKnowledge { kb: id, query: q });
            }
            None if !self.knowledge.loaded => {
                out.push(Command::FetchKnowledgeBases);
                self.say(
                    "The list of knowledge bases is not loaded yet. Try again in a moment.",
                    NoticeKind::Info,
                );
            }
            None => self.say(
                format!(
                    "There is no knowledge base named “{}”. /kb lists them.",
                    crate::text::truncate(&arg, 30)
                ),
                NoticeKind::Bad,
            ),
        }
    }

    fn ask_engine(&mut self, name: &str) {
        let Some(sys) = &self.system else {
            return self.say(
                "The gateway has not answered yet, so the engines are not known.",
                NoticeKind::Info,
            );
        };
        let Some(e) = sys
            .engines
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
        else {
            let names: Vec<&str> = sys.engines.iter().map(|e| e.name.as_str()).collect();
            return self.say(
                format!(
                    "There is no engine named “{name}”. Engines: {}.",
                    names.join(", ")
                ),
                NoticeKind::Bad,
            );
        };
        if sys.engine_system1 == e.name && sys.engine_system2 == e.name {
            return self.say(
                format!("{} is already the engine in use.", e.label),
                NoticeKind::Info,
            );
        }
        self.overlay = Some(Overlay::Confirm {
            question: format!(
                "Switch the engine to {}?",
                if e.label.is_empty() {
                    &e.name
                } else {
                    &e.label
                }
            ),
            detail:
                "Both systems will answer through it. The first answer after a switch is slower."
                    .into(),
            verb: "switch".into(),
            action: Confirm::SetEngine(e.name.clone()),
        });
    }

    // ------------------------------------------------------------------------------------------ overlays

    fn on_overlay_key(&mut self, key: KeyEvent, out: &mut Vec<Command>) {
        let Some(overlay) = &mut self.overlay else {
            return;
        };
        match overlay {
            Overlay::Help { scroll } => match key.code {
                KeyCode::Up | KeyCode::Char('k') => *scroll = scroll.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => *scroll += 1,
                KeyCode::PageUp => *scroll = scroll.saturating_sub(10),
                KeyCode::PageDown | KeyCode::Char(' ') => *scroll += 10,
                KeyCode::Home => *scroll = 0,
                KeyCode::Esc
                | KeyCode::Enter
                | KeyCode::Char('q')
                | KeyCode::Char('?')
                | KeyCode::F(1) => self.overlay = None,
                _ => {}
            },
            Overlay::Confirm { action, .. } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    match action.clone() {
                        Confirm::DeleteChat(id) => out.push(Command::DeleteChat(id)),
                        Confirm::ForgetMemory(id) => out.push(Command::ForgetMemory(id)),
                        Confirm::SetEngine(name) => {
                            out.push(Command::SetEngine(name));
                            self.say(
                                "Switching the engine. This can take a minute.",
                                NoticeKind::Info,
                            );
                        }
                    }
                    self.overlay = None;
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc | KeyCode::Char('q') => {
                    self.overlay = None
                }
                _ => {}
            },
            Overlay::Input { input, action, .. } => match key.code {
                KeyCode::Esc => self.overlay = None,
                KeyCode::Enter => {
                    let text = input.text().trim().to_string();
                    if text.is_empty() {
                        return;
                    }
                    match action.clone() {
                        InputAction::RenameChat(id) => {
                            out.push(Command::RenameChat { id, title: text })
                        }
                        InputAction::AddMemory => out.push(Command::AddMemory(text)),
                        InputAction::SearchKnowledge(kb) => {
                            let kb_name = self
                                .knowledge
                                .bases
                                .iter()
                                .find(|k| k.id == kb)
                                .map(|k| k.name.clone())
                                .unwrap_or_else(|| kb.clone());
                            self.knowledge.hits = Some(HitsView {
                                kb: kb.clone(),
                                kb_name,
                                query: text.clone(),
                                loading: true,
                                ..Default::default()
                            });
                            out.push(Command::SearchKnowledge { kb, query: text });
                        }
                    }
                    self.overlay = None;
                }
                _ => edit_key(input, &key, false),
            },
        }
    }

    // ------------------------------------------------------------------------------------------ list views

    fn back_to_chat(&mut self) {
        self.view = View::Chat;
    }

    fn on_chats_key(&mut self, key: KeyEvent, out: &mut Vec<Command>) {
        if self.chats.searching {
            let before = self.chats.query.clone();
            match key.code {
                KeyCode::Esc => {
                    self.chats.searching = false;
                    self.chats.query.clear();
                }
                KeyCode::Enter | KeyCode::Down | KeyCode::Up => self.chats.searching = false,
                KeyCode::Backspace => {
                    self.chats.query.pop();
                }
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    self.chats.query.push(c)
                }
                _ => {}
            }
            if self.chats.query != before {
                self.chats.selected = 0;
                self.chats.loading = true;
                out.push(Command::FetchChats(
                    (!self.chats.query.is_empty()).then(|| self.chats.query.clone()),
                ));
            }
            return;
        }
        if list_key(&key, &mut self.chats.selected, self.chats.items.len()) {
            return;
        }
        let current = self.chats.items.get(self.chats.selected).cloned();
        match (key.code, current) {
            (KeyCode::Esc, _) if !self.chats.query.is_empty() => {
                self.chats.query.clear();
                self.chats.loading = true;
                out.push(Command::FetchChats(None));
            }
            (KeyCode::Esc | KeyCode::Char('q'), _) => self.back_to_chat(),
            (KeyCode::Char('?'), _) => self.overlay = Some(Overlay::Help { scroll: 0 }),
            (KeyCode::Char('/') | KeyCode::Char('s'), _) => self.chats.searching = true,
            (KeyCode::Char('n'), _) => self.new_chat(out),
            (KeyCode::Enter, Some(c)) => {
                self.stop_stream(out);
                self.chats.loading = true;
                out.push(Command::OpenChat(c.id));
            }
            (KeyCode::Char('r'), Some(c)) => {
                let mut input = Composer::default();
                input.set(&c.title);
                self.overlay = Some(Overlay::Input {
                    title: "Rename chat".into(),
                    input,
                    action: InputAction::RenameChat(c.id),
                });
            }
            (KeyCode::Char('p'), Some(c)) => out.push(Command::PinChat {
                id: c.id,
                pinned: !c.pinned,
            }),
            (KeyCode::Char('d') | KeyCode::Delete, Some(c)) => {
                self.overlay = Some(Overlay::Confirm {
                    question: "Delete this chat?".into(),
                    detail: format!(
                        "“{}” and its {} messages will be removed for good.",
                        crate::text::truncate(&c.title, 40),
                        c.messages
                    ),
                    verb: "delete".into(),
                    action: Confirm::DeleteChat(c.id),
                });
            }
            _ => {}
        }
    }

    fn on_knowledge_key(&mut self, key: KeyEvent, out: &mut Vec<Command>) {
        if let Some(h) = &mut self.knowledge.hits {
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace | KeyCode::Left => {
                    self.knowledge.hits = None
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    step(&mut h.selected, h.items.len(), -1);
                    h.scroll = 0;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    step(&mut h.selected, h.items.len(), 1);
                    h.scroll = 0;
                }
                KeyCode::PageUp => h.scroll = h.scroll.saturating_sub(5),
                KeyCode::PageDown | KeyCode::Char(' ') => h.scroll += 5,
                KeyCode::Char('/') | KeyCode::Char('s') => {
                    let (kb, name) = (h.kb.clone(), h.kb_name.clone());
                    let mut input = Composer::default();
                    input.set(&h.query);
                    self.overlay = Some(Overlay::Input {
                        title: format!("Search “{name}”"),
                        input,
                        action: InputAction::SearchKnowledge(kb),
                    });
                }
                KeyCode::Char('?') => self.overlay = Some(Overlay::Help { scroll: 0 }),
                _ => {}
            }
            return;
        }
        if list_key(
            &key,
            &mut self.knowledge.selected,
            self.knowledge.bases.len(),
        ) {
            return;
        }
        let current = self.knowledge.bases.get(self.knowledge.selected).cloned();
        match (key.code, current) {
            (KeyCode::Esc | KeyCode::Char('q'), _) => self.back_to_chat(),
            (KeyCode::Char('?'), _) => self.overlay = Some(Overlay::Help { scroll: 0 }),
            (KeyCode::Char('r'), _) => self.open_view(View::Knowledge, out),
            (KeyCode::Char('o'), _) => {
                self.kb = None;
                self.say("Answering without a knowledge base.", NoticeKind::Good);
            }
            (KeyCode::Enter, Some(k)) => {
                if self.kb.as_ref().is_some_and(|c| c.0 == k.id) {
                    self.kb = None;
                    self.say("Answering without a knowledge base.", NoticeKind::Good);
                } else {
                    self.say(
                        format!("Answers in this chat now use “{}”.", k.name),
                        NoticeKind::Good,
                    );
                    self.kb = Some((k.id, k.name));
                    self.back_to_chat();
                }
            }
            (KeyCode::Char('/') | KeyCode::Char('s'), Some(k)) => {
                self.overlay = Some(Overlay::Input {
                    title: format!("Search “{}”", k.name),
                    input: Composer::default(),
                    action: InputAction::SearchKnowledge(k.id),
                });
            }
            _ => {}
        }
    }

    fn on_memory_key(&mut self, key: KeyEvent, out: &mut Vec<Command>) {
        if list_key(
            &key,
            &mut self.memory.selected,
            self.memory.list.items.len(),
        ) {
            return;
        }
        let current = self.memory.list.items.get(self.memory.selected).cloned();
        match (key.code, current) {
            (KeyCode::Esc | KeyCode::Char('q'), _) => self.back_to_chat(),
            (KeyCode::Char('?'), _) => self.overlay = Some(Overlay::Help { scroll: 0 }),
            (KeyCode::Char('r'), _) => self.open_view(View::Memory, out),
            (KeyCode::Char('a'), _) => {
                self.overlay = Some(Overlay::Input {
                    title: "Note to remember".into(),
                    input: Composer::default(),
                    action: InputAction::AddMemory,
                })
            }
            (KeyCode::Char('d') | KeyCode::Delete, Some(m)) => {
                self.overlay = Some(Overlay::Confirm {
                    question: "Forget this?".into(),
                    detail: format!(
                        "“{}” will no longer be recalled in answers.",
                        crate::text::truncate(&crate::text::one_line(&m.text), 60)
                    ),
                    verb: "forget".into(),
                    action: Confirm::ForgetMemory(m.id),
                });
            }
            _ => {}
        }
    }

    fn on_files_key(&mut self, key: KeyEvent, out: &mut Vec<Command>) {
        if self.files.file.is_some() {
            match key.code {
                KeyCode::Esc
                | KeyCode::Char('q')
                | KeyCode::Backspace
                | KeyCode::Left
                | KeyCode::Char('h') => self.files.file = None,
                KeyCode::Up | KeyCode::Char('k') => {
                    self.files.file_scroll = self.files.file_scroll.saturating_sub(1)
                }
                KeyCode::Down | KeyCode::Char('j') => self.files.file_scroll += 1,
                KeyCode::PageUp => {
                    self.files.file_scroll = self.files.file_scroll.saturating_sub(10)
                }
                KeyCode::PageDown | KeyCode::Char(' ') => self.files.file_scroll += 10,
                KeyCode::Home | KeyCode::Char('g') => self.files.file_scroll = 0,
                KeyCode::Char('?') => self.overlay = Some(Overlay::Help { scroll: 0 }),
                _ => {}
            }
            return;
        }
        if list_key(&key, &mut self.files.selected, self.files.items.len()) {
            return;
        }
        let current = self.files.items.get(self.files.selected).cloned();
        match (key.code, current) {
            (KeyCode::Esc | KeyCode::Char('q'), _) => self.back_to_chat(),
            (KeyCode::Char('?'), _) => self.overlay = Some(Overlay::Help { scroll: 0 }),
            (KeyCode::Char('r'), _) => self.open_view(View::Files, out),
            (KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h'), _) => {
                if let Some(p) = self.files.parent.clone() {
                    self.files.loading = true;
                    out.push(Command::FsList(p));
                }
            }
            (KeyCode::Enter | KeyCode::Right | KeyCode::Char('l'), Some(item)) => {
                self.files.loading = true;
                out.push(if item.dir {
                    Command::FsList(item.uri)
                } else {
                    Command::FsRead(item.uri)
                });
            }
            _ => {}
        }
    }

    fn on_status_key(&mut self, key: KeyEvent, out: &mut Vec<Command>) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.back_to_chat(),
            KeyCode::Char('?') => self.overlay = Some(Overlay::Help { scroll: 0 }),
            KeyCode::Char('r') => out.push(Command::FetchSystem),
            KeyCode::Up | KeyCode::Char('k') => {
                self.status_scroll = self.status_scroll.saturating_sub(1)
            }
            KeyCode::Down | KeyCode::Char('j') => self.status_scroll += 1,
            KeyCode::PageUp => self.status_scroll = self.status_scroll.saturating_sub(10),
            KeyCode::PageDown | KeyCode::Char(' ') => self.status_scroll += 10,
            KeyCode::Home => self.status_scroll = 0,
            _ => {}
        }
    }

    fn on_models_key(&mut self, key: KeyEvent, out: &mut Vec<Command>) {
        let engines = self
            .system
            .as_ref()
            .map(|s| s.engines.clone())
            .unwrap_or_default();
        if list_key(&key, &mut self.models.selected, engines.len()) {
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.back_to_chat(),
            KeyCode::Char('?') => self.overlay = Some(Overlay::Help { scroll: 0 }),
            KeyCode::Char('r') => self.open_view(View::Models, out),
            KeyCode::Enter => {
                if let Some(e) = engines.get(self.models.selected) {
                    self.ask_engine(&e.name.clone());
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------------------------------ the gateway answers

    fn on_net(&mut self, net: Net, out: &mut Vec<Command>) {
        match net {
            Net::System(r) => {
                self.system_pending = false;
                match r {
                    Ok(s) => {
                        if self.conn != Conn::Online && self.conn != Conn::Connecting {
                            self.say("The gateway is back.", NoticeKind::Good);
                            out.push(Command::FetchChats(None));
                            out.push(Command::FetchKnowledgeBases);
                        }
                        self.conn = Conn::Online;
                        self.system = Some(s);
                    }
                    Err(ApiError::Unauthorized) => self.conn = Conn::Unauthorized,
                    Err(e) if e.is_unreachable() => self.conn = Conn::Offline,
                    // The gateway answered, only not with what was asked: it is there.
                    Err(_) => self.conn = Conn::Online,
                }
            }
            Net::Chats(r) => {
                self.chats.loading = false;
                match r {
                    Ok(items) => {
                        if let Some(t) = self
                            .chat_id
                            .as_ref()
                            .and_then(|id| items.iter().find(|c| &c.id == id))
                        {
                            self.chat_title = t.title.clone();
                        }
                        self.chats.items = items;
                        self.chats.error = None;
                        step(&mut self.chats.selected, self.chats.items.len(), 0);
                    }
                    Err(e) => self.chats.error = Some(e.user_message()),
                }
            }
            Net::ChatOpened(r) => {
                self.chats.loading = false;
                match r {
                    Ok(chat) => {
                        self.chat_id = Some(chat.id);
                        self.chat_title = chat.title;
                        self.turns = chat
                            .messages
                            .into_iter()
                            .map(|m| {
                                if m.role == "user" {
                                    Turn::User(m.content)
                                } else {
                                    Turn::Assistant(Box::new(Answer::stored(m.content, m.reply)))
                                }
                            })
                            .collect();
                        self.scroll = 0;
                        self.view = View::Chat;
                    }
                    Err(e) => self.say(
                        format!("Could not open that chat. {}", e.user_message()),
                        NoticeKind::Bad,
                    ),
                }
            }
            Net::Stream(generation, ev) if self.streaming == Some(generation) => {
                self.on_stream(ev, out)
            }
            Net::Stream(..) => {}
            Net::StreamEnded(generation, err) if self.streaming == Some(generation) => {
                let now = self.now;
                if let Some(a) = self.live_answer() {
                    a.finished = Some(now);
                    a.cache = None;
                    a.state = AnswerState::Failed(match &err {
                        Some(e) => e.user_message(),
                        None => "The answer stopped early.".into(),
                    });
                }
                self.streaming = None;
                if err.as_ref().is_some_and(ApiError::is_unreachable) {
                    self.conn = Conn::Offline;
                }
                if matches!(err, Some(ApiError::Unauthorized)) {
                    self.conn = Conn::Unauthorized;
                }
            }
            Net::StreamEnded(..) => {}
            Net::KnowledgeBases(r) => {
                self.knowledge.loading = false;
                match r {
                    Ok(b) => {
                        self.knowledge.bases = b;
                        self.knowledge.loaded = true;
                        self.knowledge.error = None;
                        step(&mut self.knowledge.selected, self.knowledge.bases.len(), 0);
                    }
                    Err(e) => self.knowledge.error = Some(e.user_message()),
                }
            }
            Net::Hits(r) => {
                if let Some(h) = &mut self.knowledge.hits {
                    h.loading = false;
                    h.selected = 0;
                    h.scroll = 0;
                    match r {
                        Ok(items) => {
                            h.items = items;
                            h.error = None;
                        }
                        Err(e) => h.error = Some(e.user_message()),
                    }
                }
            }
            Net::Memory(r) => {
                self.memory.loading = false;
                match r {
                    Ok(l) => {
                        self.memory.list = l;
                        self.memory.error = None;
                        step(&mut self.memory.selected, self.memory.list.items.len(), 0);
                    }
                    Err(e) => self.memory.error = Some(e.user_message()),
                }
            }
            Net::FsListing(r) => {
                self.files.loading = false;
                match r {
                    Ok(l) => {
                        // Going up lands on the folder that was left.
                        let came_from = self.files.uri.clone();
                        self.files.selected =
                            l.items.iter().position(|i| i.uri == came_from).unwrap_or(0);
                        self.files.uri = l.uri;
                        self.files.parent = l.parent;
                        self.files.items = l.items;
                        self.files.error = None;
                        self.files.file = None;
                    }
                    Err(e) => self.files.error = Some(e.user_message()),
                }
            }
            Net::FsFile(r) => {
                self.files.loading = false;
                match r {
                    Ok(f) => {
                        self.files.file = Some(f);
                        self.files.file_scroll = 0;
                        self.files.error = None;
                    }
                    Err(e) => self.say(
                        format!("Could not read that file. {}", e.user_message()),
                        NoticeKind::Bad,
                    ),
                }
            }
            Net::ModelFiles(r) => {
                self.models.loading = false;
                match r {
                    Ok(f) => {
                        self.models.files = f;
                        self.models.error = None;
                    }
                    Err(e) => self.models.error = Some(e.user_message()),
                }
            }
            Net::Done(action, Err(e)) => {
                let what = match action {
                    Action::RenameChat => "Could not rename the chat.",
                    Action::PinChat => "Could not pin the chat.",
                    Action::DeleteChat(_) => "Could not delete the chat.",
                    Action::AddMemory => "Could not keep the note.",
                    Action::ForgetMemory => "Could not forget that.",
                    Action::SetEngine(_) => "Could not switch the engine.",
                };
                self.say(format!("{what} {}", e.user_message()), NoticeKind::Bad);
            }
            Net::Done(action, Ok(())) => match action {
                Action::RenameChat | Action::PinChat => out.push(Command::FetchChats(
                    (!self.chats.query.is_empty()).then(|| self.chats.query.clone()),
                )),
                Action::DeleteChat(id) => {
                    if self.chat_id.as_deref() == Some(id.as_str()) {
                        self.stop_stream(out);
                        self.chat_id = None;
                        self.chat_title.clear();
                        self.turns.clear();
                    }
                    self.say("Chat deleted.", NoticeKind::Good);
                    out.push(Command::FetchChats(
                        (!self.chats.query.is_empty()).then(|| self.chats.query.clone()),
                    ));
                }
                Action::AddMemory => {
                    self.say(
                        "Noted. It will be recalled when it is relevant.",
                        NoticeKind::Good,
                    );
                    out.push(Command::FetchMemory);
                }
                Action::ForgetMemory => {
                    self.say("Forgotten.", NoticeKind::Good);
                    out.push(Command::FetchMemory);
                }
                Action::SetEngine(name) => {
                    self.say(format!("The engine is now {name}."), NoticeKind::Good);
                    out.push(Command::FetchSystem);
                }
            },
        }
    }

    fn on_stream(&mut self, ev: StreamEvent, out: &mut Vec<Command>) {
        let now = self.now;
        if let StreamEvent::Start {
            conversation_id: Some(id),
            ..
        } = &ev
        {
            if self.chat_id.is_none() {
                self.chat_id = Some(id.clone());
                if let Some(Turn::User(q)) =
                    self.turns.iter().rev().find(|t| matches!(t, Turn::User(_)))
                {
                    self.chat_title = crate::text::truncate(&crate::text::one_line(q), 60);
                }
            }
        }
        let Some(a) = self.live_answer() else { return };
        a.cache = None;
        match ev {
            StreamEvent::Start { .. } | StreamEvent::Unknown(_) => {}
            StreamEvent::Phase { state, label } => a.phase = Some((state, label)),
            StreamEvent::Token {
                text,
                slow,
                reasoning,
                ..
            } => {
                a.state = AnswerState::Writing;
                a.first_token.get_or_insert(now);
                a.tokens += 1;
                if !slow {
                    a.fast.push_str(&text);
                } else if reasoning {
                    a.reasoning.push_str(&text);
                } else {
                    a.escalated = true;
                    a.slow.push_str(&text);
                }
            }
            StreamEvent::Decision {
                escalate,
                explanation,
                ..
            } => {
                a.escalated = escalate;
                if escalate {
                    a.steps.push("Sent to System 2 for a closer look.".into());
                    a.escalation = Some(explanation);
                } else {
                    a.steps.push("The quick answer was kept.".into());
                }
            }
            StreamEvent::Verification { check, .. } => {
                a.steps.push(format!(
                    "Check “{}”: {}.",
                    check.verifier,
                    if check.passed { "passed" } else { "failed" }
                ));
                a.checks.push(check);
            }
            StreamEvent::Retry {
                round,
                of,
                with_feedback,
            } => {
                a.steps.push(format!(
                    "Attempt {} of {} was rejected; trying again{}.",
                    round.max(1),
                    of.max(round).max(1),
                    if with_feedback {
                        " with the check's feedback"
                    } else {
                        ""
                    }
                ));
                a.slow.clear();
            }
            StreamEvent::Degraded { reason } => {
                a.steps.push(format!("Reduced service: {reason}"));
                a.degraded = Some(reason);
            }
            StreamEvent::Done(reply) => {
                a.state = AnswerState::Done;
                a.finished = Some(now);
                a.escalated = reply.slow;
                let id = reply.conversation_id.clone();
                a.reply = Some(*reply);
                self.streaming = None;
                if self.chat_id.is_none() {
                    self.chat_id = id;
                }
                out.push(Command::StopStream);
                out.push(Command::FetchChats(
                    (!self.chats.query.is_empty()).then(|| self.chats.query.clone()),
                ));
            }
            StreamEvent::Error { code, message } => {
                a.state = AnswerState::Failed(plain_error(&code, &message));
                a.finished = Some(now);
                self.streaming = None;
                out.push(Command::StopStream);
            }
        }
    }
}

/// The gateway's error as a sentence a person can act on.
pub fn plain_error(code: &str, message: &str) -> String {
    match code {
        "E_BACKEND_UNAVAILABLE" => {
            "The model server is not running. Start it, then press Ctrl-R to ask again.".into()
        }
        "E_BACKEND_TIMEOUT" | "E_QUEUE_TIMEOUT" => {
            "The models are busy and this took too long. Try again in a moment.".into()
        }
        "E_RATE_LIMITED" => "Too many requests at once. Wait a moment, then try again.".into(),
        "E_UNAUTHORIZED" => {
            "The gateway needs an access token. Set NAFS_TOKEN, then start again.".into()
        }
        _ if message.trim().is_empty() => "Something went wrong while answering.".into(),
        _ => crate::text::one_line(message),
    }
}

/// Editing keys shared by the composer and the one-line inputs.
fn edit_key(c: &mut Composer, key: &KeyEvent, multiline: bool) {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Char('a') if ctrl => c.home(),
        KeyCode::Char('e') if ctrl => c.end(),
        KeyCode::Char('b') if ctrl => c.left(),
        KeyCode::Char('f') if ctrl => c.right(),
        KeyCode::Char('w') if ctrl => c.delete_word_back(),
        KeyCode::Char('u') if ctrl => c.kill_to_start(),
        KeyCode::Char('k') if ctrl => c.kill_to_end(),
        KeyCode::Char('h') if ctrl => c.backspace(),
        KeyCode::Char('b') if alt => c.word_left(),
        KeyCode::Char('f') if alt => c.word_right(),
        KeyCode::Backspace if alt || ctrl => c.delete_word_back(),
        KeyCode::Left if ctrl || alt => c.word_left(),
        KeyCode::Right if ctrl || alt => c.word_right(),
        KeyCode::Left => c.left(),
        KeyCode::Right => c.right(),
        KeyCode::Home => c.home(),
        KeyCode::End => c.end(),
        KeyCode::Backspace => c.backspace(),
        KeyCode::Delete => c.delete(),
        KeyCode::Char(ch) if !ctrl && !alt => c.insert_char(ch),
        KeyCode::Char(ch) if alt && !ctrl && multiline && !ch.is_ascii() => c.insert_char(ch),
        _ => {}
    }
}
