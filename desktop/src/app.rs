//! The window's workspace: the navy rail (as in the Web UI), the current page, the command
//! palette, toasts, zoom and theme. Pages are entities created on first visit and kept.

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, FontWeight, KeyBinding, SharedString,
    Subscription, Window, actions, div, prelude::*, px,
};

use crate::chat::{ChatEvent, ChatPage, shortcut};
use crate::input::{InputEvent, TextInput};
use crate::learn::LearnPage;
use crate::pages::{
    code::CodePage,
    decide::DecidePage,
    files::FilesPage,
    knowledge::{KnowledgeEvent, KnowledgePage},
    rooms::RoomsPage,
    settings::SettingsPage,
    speed::SpeedPage,
    status::StatusPage,
};
use crate::prefs::Prefs;
use crate::theme::{Theme, ThemePref, alpha, theme};
use crate::ui::{self, icon};

actions!(
    nafs,
    [
        NewChat,
        CommandPalette,
        FindChats,
        OpenSettings,
        GoChat,
        GoRooms,
        GoKnowledge,
        GoCode,
        GoFiles,
        GoLearn,
        GoStatus,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        PrevChat,
        NextChat,
        Quit,
        StopAnswer,
        ToggleTheme,
        FocusComposer,
        Shortcuts,
        Dismiss,
        FocusNext,
        FocusPrev,
        CloseWindow,
        Minimize,
        ZoomWindow,
        About,
        Hide,
        HideOthers,
        ShowAll,
        Reconnect
    ]
);

/// What a palette entry does when chosen.
type PaletteRun = Box<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Chat,
    Rooms,
    Knowledge,
    Code,
    Files,
    Learn,
    Decide,
    Speed,
    Status,
    Settings,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Chat => "Chat",
            Page::Rooms => "Rooms",
            Page::Knowledge => "Knowledge",
            Page::Code => "Code",
            Page::Files => "Files",
            Page::Learn => "Learn",
            Page::Decide => "Decide",
            Page::Speed => "Speed",
            Page::Status => "Status",
            Page::Settings => "Settings",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Page::Chat => "r_chat",
            Page::Rooms => "r_rooms",
            Page::Knowledge => "r_knowledge",
            Page::Code => "r_code",
            Page::Files => "r_files",
            Page::Learn => "learn",
            Page::Decide => "r_decide",
            Page::Speed => "r_bench",
            Page::Status => "r_system",
            Page::Settings => "settings",
        }
    }
    /// Shown in the rail only when Advanced is on, as in the Web app.
    fn advanced(self) -> bool {
        matches!(self, Page::Decide | Page::Speed | Page::Status)
    }
    pub fn all() -> [Page; 9] {
        [
            Page::Chat,
            Page::Rooms,
            Page::Knowledge,
            Page::Code,
            Page::Files,
            Page::Learn,
            Page::Decide,
            Page::Speed,
            Page::Status,
        ]
    }
}

pub struct Workspace {
    pub page: Page,
    pub prefs: Prefs,
    focus: FocusHandle,
    pub chat: Entity<ChatPage>,
    rooms: Option<Entity<RoomsPage>>,
    knowledge: Option<Entity<KnowledgePage>>,
    code: Option<Entity<CodePage>>,
    files: Option<Entity<FilesPage>>,
    learn: Option<Entity<LearnPage>>,
    decide: Option<Entity<DecidePage>>,
    speed: Option<Entity<SpeedPage>>,
    status: Option<Entity<StatusPage>>,
    settings: Option<Entity<SettingsPage>>,
    palette: Option<Entity<TextInput>>,
    palette_sel: usize,
    health: Option<bool>,
    /// The list of keyboard shortcuts is open.
    shortcuts: bool,
    /// Writes the window's place to the settings file a moment after the last move or resize.
    bounds_save: Option<gpui::Task<()>>,
    _subs: Vec<Subscription>,
}

/// One palette entry: label, group, what it does.
struct Cmd {
    label: String,
    group: &'static str,
    run: PaletteRun,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, prefs: Prefs) -> Self {
        let chat = cx.new(|cx| {
            let mut c = ChatPage::new(window, cx, prefs.mode, prefs.last_conv.clone());
            c.show_reasoning = prefs.show_reasoning;
            c.notify = prefs.notify;
            c.paced = prefs.paced;
            c.advanced = prefs.advanced;
            c
        });
        let subs = vec![
            cx.subscribe(&chat, |this, _, e: &ChatEvent, cx| {
                match e {
                    ChatEvent::Opened(id) => this.prefs.last_conv = id.clone(),
                    ChatEvent::ModeChanged(m) => this.prefs.mode = *m,
                }
                this.prefs.save();
                this.sync_settings(cx);
            }),
            // "System" follows the system while the app runs, not only at start.
            cx.observe_window_appearance(window, |this, window, cx| {
                if this.prefs.theme == ThemePref::System {
                    this.refresh_theme(window, cx);
                }
            }),
            // The window reopens where it was left.
            cx.observe_window_bounds(window, |this, window, cx| this.remember_bounds(window, cx)),
        ];
        let me = Workspace {
            page: Page::Chat,
            prefs,
            focus: cx.focus_handle(),
            chat,
            rooms: None,
            knowledge: None,
            code: None,
            files: None,
            learn: None,
            decide: None,
            speed: None,
            status: None,
            settings: None,
            palette: None,
            palette_sel: 0,
            health: None,
            shortcuts: false,
            bounds_save: None,
            _subs: subs,
        };
        let c = me.chat.read(cx).composer.clone();
        crate::input::focus(&c, window, cx);
        me.check_health(cx);
        me
    }

    /// Ask the gateway whether it is there, now and then for as long as the window lives: every 3 s while it
    /// is not (so the app comes to life as soon as it starts), every 15 s while it is.
    fn check_health(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(f) = this.update(cx, |_, cx| crate::net::ping(cx)) else {
                    return;
                };
                let ok = f.await;
                if this.update(cx, |this, cx| this.set_health(ok, cx)).is_err() {
                    return;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(if ok { 15 } else { 3 }))
                    .await;
            }
        })
        .detach();
    }

    /// The Settings page keeps its own copy of the settings and sends the whole copy back when a switch is
    /// flipped. Hand it every change made elsewhere (a mode pill, a zoom key, the chat that is open), or its
    /// next save would quietly undo that change.
    fn sync_settings(&self, cx: &mut Context<Self>) {
        if let Some(s) = &self.settings {
            let p = self.prefs.clone();
            s.update(cx, |s, cx| s.sync(p, cx));
        }
    }

    /// One look at the gateway, at once (the "Try again" button, a changed address).
    fn check_now(&mut self, cx: &mut Context<Self>) {
        let f = crate::net::ping(cx);
        cx.spawn(async move |this, cx| {
            let ok = f.await;
            let _ = this.update(cx, |this, cx| {
                if !ok && this.health == Some(false) {
                    ui::toast_err(cx, "Still no answer from Nafs-Aql.");
                }
                this.set_health(ok, cx)
            });
        })
        .detach();
    }

    fn set_health(&mut self, ok: bool, cx: &mut Context<Self>) {
        let before = self.health.replace(ok);
        if before == Some(ok) {
            return;
        }
        // The gateway came back (or was slow to start): load what could not be loaded, without a restart.
        if ok && before == Some(false) {
            self.reload_pages(cx);
        }
        cx.notify();
    }

    /// Load every open page again.
    fn reload_pages(&mut self, cx: &mut Context<Self>) {
        self.chat.update(cx, |c, cx| c.reload(cx));
        if let Some(p) = &self.rooms {
            p.update(cx, |p, cx| p.load(cx));
        }
        if let Some(p) = &self.knowledge {
            p.update(cx, |p, cx| p.load(cx));
        }
        if let Some(p) = &self.code {
            p.update(cx, |p, cx| p.load_runs(cx));
        }
        if let Some(p) = &self.files {
            p.update(cx, |p, cx| p.reload(cx));
        }
        if let Some(p) = &self.learn {
            p.update(cx, |p, cx| p.reload(cx));
        }
        if let Some(p) = &self.status {
            p.update(cx, |p, cx| p.reload(cx));
        }
        if let Some(p) = &self.settings {
            p.update(cx, |p, cx| p.reload_models(cx));
        }
    }

    /// Keep the window's place (the size it returns to, when it is full-screen or zoomed) and write it a moment
    /// later, off the window's thread, so dragging an edge does not write a file per frame.
    fn remember_bounds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::env::var_os("NAFS_DESKTOP_TOUR").is_some() {
            return;
        }
        let b = match window.window_bounds() {
            gpui::WindowBounds::Windowed(b)
            | gpui::WindowBounds::Maximized(b)
            | gpui::WindowBounds::Fullscreen(b) => b,
        };
        let now = [
            f32::from(b.origin.x),
            f32::from(b.origin.y),
            f32::from(b.size.width),
            f32::from(b.size.height),
        ];
        if self.prefs.window == Some(now) {
            return;
        }
        self.prefs.window = Some(now);
        self.sync_settings(cx);
        let prefs = self.prefs.clone();
        self.bounds_save = Some(cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(600))
                .await;
            cx.background_executor()
                .spawn(async move { prefs.save() })
                .await;
        }));
    }

    pub fn go(&mut self, p: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = p;
        if let Some(s) = self.speed.as_ref().filter(|_| p != Page::Speed) {
            s.update(cx, |s, _| s.rest());
        }
        match p {
            Page::Chat => {
                let c = self.chat.read(cx).composer.clone();
                crate::input::focus(&c, window, cx)
            }
            Page::Rooms if self.rooms.is_none() => {
                self.rooms = Some(cx.new(|cx| RoomsPage::new(window, cx)))
            }
            Page::Knowledge if self.knowledge.is_none() => {
                let page = cx.new(|cx| KnowledgePage::new(window, cx));
                // "Ask" on the page: Chat opens with the pack and the chosen sources.
                self._subs.push(cx.subscribe_in(
                    &page,
                    window,
                    |this, _, e: &KnowledgeEvent, window, cx| {
                        let KnowledgeEvent::Ask { kb, units, draft } = e;
                        this.go(Page::Chat, window, cx);
                        this.chat.update(cx, |c, cx| {
                            c.ask_pack(kb.clone(), units.clone(), draft.clone(), cx);
                            c.focus_composer(window, cx);
                        });
                    },
                ));
                self.knowledge = Some(page)
            }
            Page::Code if self.code.is_none() => {
                self.code = Some(cx.new(|cx| CodePage::new(window, cx)))
            }
            Page::Files if self.files.is_none() => {
                self.files = Some(cx.new(|cx| FilesPage::new(window, cx)))
            }
            Page::Learn if self.learn.is_none() => {
                self.learn = Some(cx.new(|cx| LearnPage::new(window, cx)))
            }
            Page::Decide if self.decide.is_none() => self.decide = Some(cx.new(DecidePage::new)),
            Page::Speed => {
                if let Some(s) = &self.speed {
                    s.update(cx, |s, cx| s.reload(cx));
                } else {
                    self.speed = Some(cx.new(SpeedPage::new));
                }
            }
            Page::Status => {
                if let Some(s) = &self.status {
                    s.update(cx, |s, cx| s.reload(cx));
                } else {
                    self.status = Some(cx.new(StatusPage::new));
                }
            }
            Page::Settings if self.settings.is_none() => {
                let ws = cx.entity().downgrade();
                let prefs = self.prefs.clone();
                self.settings = Some(cx.new(|cx| SettingsPage::new(window, cx, prefs, ws)));
            }
            _ => {}
        }
        cx.notify();
    }

    /// Settings changed something: apply and save it.
    pub fn apply_prefs(&mut self, p: Prefs, window: &mut Window, cx: &mut Context<Self>) {
        let reconnect = p.conn != self.prefs.conn;
        if reconnect {
            cx.global::<crate::net::Net>().set_conn(p.conn.clone());
        }
        // The window's place is this page's to keep: Settings holds an older copy.
        let window_at = self.prefs.window;
        self.prefs = p;
        self.prefs.window = window_at;
        if reconnect {
            self.health = None;
            self.reload_pages(cx);
            self.check_now(cx);
        }
        self.chat.update(cx, |c, _| {
            c.mode = self.prefs.mode;
            c.show_reasoning = self.prefs.show_reasoning;
            c.notify = self.prefs.notify;
            c.paced = self.prefs.paced;
            c.advanced = self.prefs.advanced;
        });
        self.refresh_theme(window, cx);
        self.prefs.save();
        cx.notify();
    }

    pub fn refresh_theme(&self, window: &mut Window, cx: &mut App) {
        let mut th = Theme::for_pref(self.prefs.theme, Some(window));
        th.zoom = self.prefs.zoom;
        cx.set_global(th);
        window.set_rem_size(px(16. * self.prefs.zoom));
        cx.refresh_windows();
    }

    fn zoom(&mut self, by: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.prefs.zoom = if by == 0. {
            1.0
        } else {
            (self.prefs.zoom + by).clamp(0.9, 2.0)
        };
        self.prefs.save();
        self.sync_settings(cx);
        self.refresh_theme(window, cx);
        ui::toast(cx, format!("Text size {:.0} %", self.prefs.zoom * 100.));
    }

    fn commands(&self, cx: &App) -> Vec<Cmd> {
        let mut v: Vec<Cmd> = vec![Cmd {
            label: "New chat".into(),
            group: "Do",
            run: Box::new(|w, win, cx| {
                w.go(Page::Chat, win, cx);
                w.chat.update(cx, |c, cx| c.new_chat(win, cx));
            }),
        }];
        for p in Page::all().into_iter().chain([Page::Settings]) {
            v.push(Cmd {
                label: format!("Go to {}", p.title()),
                group: "Pages",
                run: Box::new(move |w, win, cx| w.go(p, win, cx)),
            });
        }
        v.push(Cmd {
            label: "Switch light / dark".into(),
            group: "Do",
            run: Box::new(|w, win, cx| w.toggle_theme(win, cx)),
        });
        v.push(Cmd {
            label: "Show the keyboard shortcuts".into(),
            group: "Do",
            run: Box::new(|w, _, cx| {
                w.shortcuts = true;
                cx.notify()
            }),
        });
        if self.chat.read(cx).answering() {
            v.push(Cmd {
                label: "Stop the answer".into(),
                group: "Do",
                run: Box::new(|w, _, cx| w.chat.update(cx, |c, cx| c.stop(cx))),
            });
        }
        v.push(Cmd {
            label: "Answer quickly from now on".into(),
            group: "Do",
            run: Box::new(|w, _, cx| {
                w.chat.update(cx, |c, cx| {
                    c.mode = crate::prefs::Mode::Fast;
                    // "From now on": the choice is saved, as when a mode pill is pressed.
                    cx.emit(ChatEvent::ModeChanged(c.mode));
                    cx.notify()
                })
            }),
        });
        v.push(Cmd {
            label: "Think longer from now on".into(),
            group: "Do",
            run: Box::new(|w, _, cx| {
                w.chat.update(cx, |c, cx| {
                    c.mode = crate::prefs::Mode::Slow;
                    // "From now on": the choice is saved, as when a mode pill is pressed.
                    cx.emit(ChatEvent::ModeChanged(c.mode));
                    cx.notify()
                })
            }),
        });
        v.push(Cmd {
            label: "Let Nafs-Aql decide when to think longer".into(),
            group: "Do",
            run: Box::new(|w, _, cx| {
                w.chat.update(cx, |c, cx| {
                    c.mode = crate::prefs::Mode::Auto;
                    // "From now on": the choice is saved, as when a mode pill is pressed.
                    cx.emit(ChatEvent::ModeChanged(c.mode));
                    cx.notify()
                })
            }),
        });
        for c in self.chat.read(cx).convs().iter().take(30) {
            let id = c.id.clone();
            v.push(Cmd {
                label: c.title.clone(),
                group: "Chats",
                run: Box::new(move |w, win, cx| {
                    w.go(Page::Chat, win, cx);
                    w.chat.update(cx, |ch, cx| ch.open(id.clone(), cx));
                }),
            });
        }
        for (id, name) in self.chat.read(cx).bases().iter() {
            let (id, n2) = (id.clone(), name.clone());
            v.push(Cmd {
                label: format!("Ask “{name}”"),
                group: "Knowledge",
                run: Box::new(move |w, win, cx| {
                    w.go(Page::Chat, win, cx);
                    let at = format!("@{} ", n2.replace(' ', "-"));
                    let _ = &id;
                    w.chat.update(cx, |ch, cx| {
                        ch.composer.update(cx, |c, cx| c.set_text(at, cx))
                    });
                }),
            });
        }
        v
    }

    fn filtered(&self, cx: &App) -> Vec<Cmd> {
        let q = self
            .palette
            .as_ref()
            .map(|p| p.read(cx).text().to_lowercase())
            .unwrap_or_default();
        let words: Vec<&str> = q.split_whitespace().collect();
        self.commands(cx)
            .into_iter()
            .filter(|c| {
                let l = c.label.to_lowercase();
                words.iter().all(|w| l.contains(w))
            })
            .take(12)
            .collect()
    }

    /// Close the palette and give the keyboard back to the page.
    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            if self.page == Page::Chat {
                let c = self.chat.read(cx).composer.clone();
                crate::input::focus(&c, window, cx);
            } else {
                self.focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    /// Esc: close what is open on top, innermost first.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcuts {
            self.shortcuts = false;
            cx.notify();
        } else if self.palette.is_some() {
            self.close_palette(window, cx);
        } else if !self.chat.update(cx, |c, cx| c.close_menus(cx)) && self.page == Page::Chat {
            self.chat.update(cx, |c, cx| c.stop(cx));
        }
    }

    fn about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            gpui::PromptLevel::Info,
            &format!("Nafs-Aql Desktop {}", env!("CARGO_PKG_VERSION")),
            Some(
                "A quick model and a thorough model that checks its work, on this computer: no cloud model, \
                 no account, no telemetry.\n\nDirac R&D Team · Apache-2.0 · drawn with GPUI (Zed Industries).",
            ),
            &["OK"],
            cx,
        );
        // Nothing depends on the answer; the dialog is only kept open until it is given.
        window
            .spawn(cx, async move |_| {
                let _ = answer.await;
            })
            .detach();
    }

    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
            return;
        }
        self.shortcuts = false;
        let input = cx.new(|cx| {
            TextInput::new(cx, "Type a command, a page, a chat or a knowledge pack")
                .single_line()
                .list_nav()
        });
        cx.subscribe_in(
            &input,
            window,
            |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::Submit => {
                    let cmds = this.filtered(cx);
                    let sel = this.palette_sel.min(cmds.len().saturating_sub(1));
                    this.close_palette(window, cx);
                    if let Some(c) = cmds.into_iter().nth(sel) {
                        (c.run)(this, window, cx);
                    }
                    cx.notify();
                }
                InputEvent::Escape => this.close_palette(window, cx),
                InputEvent::UpAtTop => {
                    this.palette_sel = this.palette_sel.saturating_sub(1);
                    cx.notify();
                }
                InputEvent::DownAtBottom => {
                    let n = this.filtered(cx).len();
                    this.palette_sel = (this.palette_sel + 1).min(n.saturating_sub(1));
                    cx.notify();
                }
                InputEvent::Changed => {
                    this.palette_sel = 0;
                    cx.notify();
                }
            },
        )
        .detach();
        crate::input::focus(&input, window, cx);
        self.palette = Some(input);
        self.palette_sel = 0;
        cx.notify();
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dark = theme(cx).dark;
        self.prefs.theme = if dark {
            ThemePref::Light
        } else {
            ThemePref::Dark
        };
        self.prefs.save();
        self.refresh_theme(window, cx);
        self.sync_settings(cx);
    }

    fn render_rail(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let item = |p: Page, cx: &mut Context<Self>| {
            let active = self.page == p;
            ui::reach(
                div().id(SharedString::from(format!("rail-{}", p.title()))),
                p.title(),
                t,
            )
            .flex()
            .flex_col()
            .items_center()
            .gap(px(3.))
            .py(px(8.))
            .rounded(px(10.))
            .cursor_pointer()
            // Linux falls back to wider fonts, and "Knowledge" must stay on one line.
            .text_size(px(if cfg!(target_os = "linux") { 10. } else { 11. }))
            .text_color(if active {
                gpui::white().into()
            } else {
                t.rail_text
            })
            .when(active, |d| d.bg(gpui::rgba(0x5FD0D42E)))
            .hover(|s| s.bg(gpui::rgba(0xFFFFFF14)))
            .on_click(cx.listener(move |this, _, w, cx| this.go(p, w, cx)))
            .child(icon(
                p.icon(),
                21.,
                if active {
                    gpui::white()
                } else {
                    t.rail_text.into()
                },
            ))
            .child(div().whitespace_nowrap().child(p.title()))
        };
        let health = self.health;
        div()
            .w(px(76.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .pt(px(if cfg!(target_os = "macos") { 34. } else { 12. }))
            .pb_3()
            .bg(t.navy)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_0p5()
                    .mb_3()
                    .text_color(gpui::white())
                    .text_size(px(10.))
                    .font_weight(FontWeight::BOLD)
                    .child(icon("logo", 30., gpui::rgb(0x5FD0D4)))
                    .child("Nafs-Aql"),
            )
            .children(
                Page::all()
                    .into_iter()
                    .filter(|p| !p.advanced() || self.prefs.advanced)
                    .map(|p| item(p, cx)),
            )
            .child(div().flex_1().min_w_0())
            .child(
                div()
                    .id("health")
                    .flex()
                    .justify_center()
                    .py_1()
                    .tooltip(move |_, cx| {
                        cx.new(|_| {
                            ui::Tip(match health {
                                Some(true) => "Nafs-Aql is running",
                                Some(false) => "Nafs-Aql is not running",
                                None => "Checking…",
                            })
                        })
                        .into()
                    })
                    .child(div().size(px(9.)).rounded_full().bg(match health {
                        Some(true) => gpui::rgb(0x5CC27A),
                        Some(false) => gpui::rgb(0xF06C82),
                        None => gpui::rgb(0x8794A2),
                    })),
            )
            .child(item(Page::Settings, cx))
    }

    fn render_palette(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let input = self.palette.clone()?;
        let cmds = self.filtered(cx);
        let sel = self.palette_sel.min(cmds.len().saturating_sub(1));
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .pt(px(90.))
                .bg(alpha(gpui::rgb(0x000000), 0.25))
                .id("palette-scrim")
                .on_click(cx.listener(|this, _, w, cx| this.close_palette(w, cx)))
                .child(
                    div()
                        .id("palette")
                        .w(px(560.))
                        .max_h(px(460.))
                        .flex()
                        .flex_col()
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.border)
                        .rounded(px(14.))
                        .shadow_lg()
                        .overflow_hidden()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .px_4()
                                .py_3()
                                .border_b_1()
                                .border_color(t.border)
                                .child(icon("search", 16., t.muted))
                                .child(div().flex_1().min_w_0().text_size(px(15.)).child(input)),
                        )
                        .child(div().p_1p5().flex().flex_col().children(
                            cmds.into_iter().enumerate().map(|(i, c)| {
                                div()
                                    .id(("cmd", i))
                                    .flex()
                                    .justify_between()
                                    .px_3()
                                    .py_2()
                                    .rounded(px(8.))
                                    .cursor_pointer()
                                    .text_size(px(13.5))
                                    .when(i == sel, |d| d.bg(t.surface2))
                                    .hover(|s| s.bg(t.surface2))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        let cmds = this.filtered(cx);
                                        this.close_palette(w, cx);
                                        if let Some(c) = cmds.into_iter().nth(i) {
                                            (c.run)(this, w, cx);
                                        }
                                        cx.notify();
                                    }))
                                    .child(div().truncate().child(c.label))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(t.muted)
                                            .child(c.group),
                                    )
                            }),
                        ))
                        .child(
                            div()
                                .px_4()
                                .py_2()
                                .border_t_1()
                                .border_color(t.border)
                                .text_size(px(11.5))
                                .text_color(t.muted)
                                .child(format!(
                                    "↑ ↓ choose · Enter runs · Esc closes · {} opens",
                                    shortcut("K")
                                )),
                        ),
                )
                .into_any_element(),
        )
    }
}

impl Workspace {
    /// The strip that says the gateway is away, with the two ways out.
    fn render_banner(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.health != Some(false) {
            return None;
        }
        let text = offline_text(crate::local::starting(), &self.prefs.conn.base);
        Some(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_3()
                .pl_5()
                .pr_3()
                .py_2()
                .bg(t.warn_bg)
                .border_b_1()
                .border_color(t.border)
                .text_size(px(13.))
                .text_color(t.warn)
                .child(icon("alert", 15., t.warn))
                .child(div().flex_1().min_w_0().child(text))
                .child(
                    ui::button("offline-retry", "Try again", ui::Kind::Plain, t)
                        .h(px(26.))
                        .on_click(cx.listener(|this, _, _, cx| this.check_now(cx))),
                )
                .when(self.page != Page::Settings, |d| {
                    d.child(
                        ui::button("offline-settings", "Settings", ui::Kind::Ghost, t)
                            .h(px(26.))
                            .on_click(cx.listener(|this, _, w, cx| this.go(Page::Settings, w, cx))),
                    )
                })
                .into_any_element(),
        )
    }

    /// Every keyboard shortcut, on one sheet.
    fn render_shortcuts(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.shortcuts {
            return None;
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_center()
                .bg(alpha(gpui::rgb(0x000000), 0.25))
                .id("shortcuts-scrim")
                .occlude()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.shortcuts = false;
                    cx.notify()
                }))
                .child(
                    div()
                        .id("shortcuts")
                        .w(px(460.))
                        .max_h(px(560.))
                        .flex()
                        .flex_col()
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.border)
                        .rounded(px(14.))
                        .shadow_lg()
                        .overflow_hidden()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .px_5()
                                .py_3()
                                .border_b_1()
                                .border_color(t.border)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Keyboard shortcuts"),
                        )
                        .child(
                            div()
                                .id("shortcuts-list")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .px_5()
                                .py_2()
                                .children(shortcut_list().into_iter().map(|(k, what)| {
                                    div()
                                        .flex()
                                        .justify_between()
                                        .gap_4()
                                        .py_1p5()
                                        .text_size(px(13.))
                                        .child(div().child(what))
                                        .child(
                                            div()
                                                .px_2()
                                                .rounded(px(6.))
                                                .bg(t.surface2)
                                                .font_family(crate::markdown::mono_family())
                                                .text_size(px(12.))
                                                .child(k),
                                        )
                                })),
                        )
                        .child(
                            div()
                                .px_5()
                                .py_2()
                                .border_t_1()
                                .border_color(t.border)
                                .text_size(px(11.5))
                                .text_color(t.muted)
                                .child("Esc closes · the same list is in Settings"),
                        ),
                )
                .into_any_element(),
        )
    }
}

/// What the strip at the top says while the gateway does not answer.
pub fn offline_text(starting: bool, base: &str) -> String {
    if starting {
        "Nafs-Aql is starting on this computer. Loading the models can take a minute or two.".into()
    } else if crate::local::local_port(base).is_some() {
        format!(
            "Nafs-Aql is not running on this computer ({base}). Start it, and this window picks it up by itself."
        )
    } else {
        format!(
            "Nothing answers at {base}. Check the address in Settings, or that the other computer is on."
        )
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let page: AnyElement = match self.page {
            Page::Chat => self.chat.clone().into_any_element(),
            Page::Rooms => self
                .rooms
                .clone()
                .map(|e| e.into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            Page::Knowledge => self
                .knowledge
                .clone()
                .map(|e| e.into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            Page::Code => self
                .code
                .clone()
                .map(|e| e.into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            Page::Files => self
                .files
                .clone()
                .map(|e| e.into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            Page::Learn => self
                .learn
                .clone()
                .map(|e| e.into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            Page::Decide => self
                .decide
                .clone()
                .map(|e| e.into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            Page::Speed => self
                .speed
                .clone()
                .map(|e| e.into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            Page::Status => self
                .status
                .clone()
                .map(|e| e.into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            Page::Settings => self
                .settings
                .clone()
                .map(|e| e.into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
        };
        let palette = self.render_palette(&t, cx);
        let shortcuts = self.render_shortcuts(&t, cx);
        // With the gateway away, say so on every page and offer the way back; with it there, the page has the
        // whole area as before.
        let main = match self.render_banner(&t, cx) {
            None => div().flex_1().min_w_0().h_full().child(page),
            Some(b) => div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .child(b)
                .child(div().flex_1().min_h_0().w_full().child(page)),
        };
        let toasts = ui::render_toasts(window, cx);
        div()
            .id("workspace")
            .key_context("Workspace")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .flex()
            .bg(t.bg)
            .text_color(t.text)
            .text_size(px(14.))
            .font_family(if cfg!(target_os = "windows") {
                "Segoe UI"
            } else {
                ".SystemUIFont"
            })
            .on_action(cx.listener(|this, _: &NewChat, w, cx| {
                this.go(Page::Chat, w, cx);
                this.chat.update(cx, |c, cx| c.new_chat(w, cx));
            }))
            .on_action(cx.listener(|this, _: &CommandPalette, w, cx| this.open_palette(w, cx)))
            .on_action(cx.listener(|this, _: &FindChats, w, cx| {
                this.go(Page::Chat, w, cx);
                let s = this.chat.read(cx).search_input();
                crate::input::focus(&s, w, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, w, cx| this.go(Page::Settings, w, cx)))
            .on_action(cx.listener(|this, _: &GoChat, w, cx| this.go(Page::Chat, w, cx)))
            .on_action(cx.listener(|this, _: &GoRooms, w, cx| this.go(Page::Rooms, w, cx)))
            .on_action(cx.listener(|this, _: &GoKnowledge, w, cx| this.go(Page::Knowledge, w, cx)))
            .on_action(cx.listener(|this, _: &GoCode, w, cx| this.go(Page::Code, w, cx)))
            .on_action(cx.listener(|this, _: &GoFiles, w, cx| this.go(Page::Files, w, cx)))
            .on_action(cx.listener(|this, _: &GoLearn, w, cx| this.go(Page::Learn, w, cx)))
            .on_action(cx.listener(|this, _: &GoStatus, w, cx| this.go(Page::Status, w, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, w, cx| this.zoom(0.1, w, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, w, cx| this.zoom(-0.1, w, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, w, cx| this.zoom(0., w, cx)))
            .on_action(cx.listener(|this, _: &ToggleTheme, w, cx| this.toggle_theme(w, cx)))
            .on_action(
                cx.listener(|this, _: &StopAnswer, _, cx| this.chat.update(cx, |c, cx| c.stop(cx))),
            )
            .on_action(cx.listener(|this, a: &PrevChat, _, cx| this.step_chat(a, -1, cx)))
            .on_action(cx.listener(|this, a: &NextChat, _, cx| this.step_chat(a, 1, cx)))
            .on_action(cx.listener(|this, _: &FocusComposer, w, cx| this.go(Page::Chat, w, cx)))
            .on_action(cx.listener(|this, _: &Shortcuts, _, cx| {
                this.shortcuts = !this.shortcuts;
                this.palette = None;
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &Dismiss, w, cx| this.dismiss(w, cx)))
            .on_action(cx.listener(|_, _: &FocusNext, w, cx| w.focus_next(cx)))
            .on_action(cx.listener(|_, _: &FocusPrev, w, cx| w.focus_prev(cx)))
            .on_action(cx.listener(|_, _: &CloseWindow, w, _| w.remove_window()))
            .on_action(cx.listener(|_, _: &Minimize, w, _| w.minimize_window()))
            .on_action(cx.listener(|_, _: &ZoomWindow, w, _| w.zoom_window()))
            .on_action(cx.listener(|this, _: &About, w, cx| this.about(w, cx)))
            .on_action(cx.listener(|this, _: &Reconnect, _, cx| this.check_now(cx)))
            .child(self.render_rail(&t, cx))
            .child(main)
            .when_some(palette, |d, p| d.child(p))
            .when_some(shortcuts, |d, p| d.child(p))
            .when_some(toasts, |d, t| d.child(t))
    }
}

impl Workspace {
    fn step_chat<A>(&mut self, _: &A, dir: i32, cx: &mut Context<Self>) {
        self.chat.update(cx, |c, cx| {
            let rows: Vec<String> = c.convs().iter().map(|r| r.id.clone()).collect();
            if rows.is_empty() {
                return;
            }
            let cur = self
                .prefs
                .last_conv
                .as_ref()
                .and_then(|id| rows.iter().position(|r| r == id));
            let next = match cur {
                Some(i) => (i as i32 + dir).clamp(0, rows.len() as i32 - 1) as usize,
                None => 0,
            };
            c.open(rows[next].clone(), cx);
        });
    }
}

pub fn bindings() -> Vec<KeyBinding> {
    let w = Some("Workspace");
    let mut v = vec![
        KeyBinding::new(crate::input::ks("secondary-n"), NewChat, w),
        KeyBinding::new(crate::input::ks("secondary-shift-o"), NewChat, w),
        KeyBinding::new(crate::input::ks("secondary-k"), CommandPalette, w),
        KeyBinding::new(crate::input::ks("secondary-f"), FindChats, w),
        KeyBinding::new(crate::input::ks("secondary-,"), OpenSettings, w),
        KeyBinding::new(crate::input::ks("secondary-1"), GoChat, w),
        KeyBinding::new(crate::input::ks("secondary-2"), GoRooms, w),
        KeyBinding::new(crate::input::ks("secondary-3"), GoKnowledge, w),
        KeyBinding::new(crate::input::ks("secondary-4"), GoCode, w),
        KeyBinding::new(crate::input::ks("secondary-5"), GoFiles, w),
        KeyBinding::new(crate::input::ks("secondary-6"), GoLearn, w),
        KeyBinding::new(crate::input::ks("secondary-7"), GoStatus, w),
        KeyBinding::new(crate::input::ks("secondary-="), ZoomIn, w),
        KeyBinding::new(crate::input::ks("secondary-+"), ZoomIn, w),
        KeyBinding::new(crate::input::ks("secondary--"), ZoomOut, w),
        KeyBinding::new(crate::input::ks("secondary-0"), ZoomReset, w),
        KeyBinding::new(crate::input::ks("secondary-["), PrevChat, w),
        KeyBinding::new(crate::input::ks("secondary-]"), NextChat, w),
        KeyBinding::new(crate::input::ks("secondary-shift-l"), ToggleTheme, w),
        KeyBinding::new(crate::input::ks("secondary-."), StopAnswer, w),
        KeyBinding::new(crate::input::ks("secondary-q"), Quit, None),
        KeyBinding::new(crate::input::ks("secondary-l"), FocusComposer, w),
        KeyBinding::new(crate::input::ks("secondary-/"), Shortcuts, w),
        KeyBinding::new("escape", Dismiss, w),
        KeyBinding::new("tab", FocusNext, w),
        KeyBinding::new("shift-tab", FocusPrev, w),
    ];
    // What every Mac app answers to; Windows has its own keys for these (Alt+F4, Win+Down).
    if cfg!(target_os = "macos") {
        v.extend([
            KeyBinding::new("cmd-w", CloseWindow, w),
            KeyBinding::new("cmd-m", Minimize, w),
            KeyBinding::new("cmd-h", Hide, None),
            KeyBinding::new("alt-cmd-h", HideOthers, None),
        ]);
    }
    v
}

/// The shortcuts shown in Settings (the same registry the bindings come from).
pub fn shortcut_list() -> Vec<(String, &'static str)> {
    vec![
        (shortcut("K"), "Command palette"),
        (shortcut("N"), "New chat"),
        (shortcut("F"), "Search chats"),
        (shortcut("L"), "Go to the message box"),
        (shortcut(","), "Settings"),
        (shortcut("/"), "Show this list"),
        (shortcut("1–7"), "Go to a page"),
        (shortcut("[ / ]"), "Previous / next chat"),
        (shortcut("+ / − / 0"), "Zoom in / out / reset"),
        (shortcut("Shift+L"), "Light / dark"),
        (shortcut("."), "Stop the answer"),
        ("Enter".into(), "Send"),
        ("Shift+Enter".into(), "New line"),
        ("↑ in an empty box".into(), "Edit your last message"),
        (
            "↑ ↓ then Enter".into(),
            "Choose from a list (commands, / and @)",
        ),
        (
            "Tab / Shift+Tab".into(),
            "Move between buttons; Enter or Space presses",
        ),
        (shortcut("Z"), "Undo typing (with Shift: redo)"),
        ("Esc".into(), "Close what is open, or stop the answer"),
    ]
}

/// Handles for the scripted tour (`--features tour`, `tour.rs`); not built into releases.
#[cfg(feature = "tour")]
impl Workspace {
    pub fn tour_learn(&self) -> Option<Entity<LearnPage>> {
        self.learn.clone()
    }
    pub fn tour_code(&self) -> Option<Entity<CodePage>> {
        self.code.clone()
    }
    pub fn tour_rooms(&self) -> Option<Entity<RoomsPage>> {
        self.rooms.clone()
    }
    pub fn tour_knowledge(&self) -> Option<Entity<KnowledgePage>> {
        self.knowledge.clone()
    }
    pub fn tour_settings(&self) -> Option<Entity<SettingsPage>> {
        self.settings.clone()
    }
    pub fn tour_speed(&self) -> Option<Entity<SpeedPage>> {
        self.speed.clone()
    }
    pub fn tour_decide(&self) -> Option<Entity<DecidePage>> {
        self.decide.clone()
    }
    pub fn tour_files(&self) -> Option<Entity<FilesPage>> {
        self.files.clone()
    }
    pub fn tour_palette(&mut self, q: &str, window: &mut Window, cx: &mut Context<Self>) -> usize {
        self.open_palette(window, cx);
        if let Some(p) = &self.palette {
            p.update(cx, |i, cx| i.set_text(q.to_string(), cx));
        }
        cx.notify();
        self.commands(cx).len()
    }
    pub fn tour_palette_close(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        cx.notify();
    }
    pub fn tour_health(&self) -> Option<bool> {
        self.health
    }
    pub fn tour_toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_theme(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offline_strip_says_what_to_do() {
        let local = offline_text(false, "http://127.0.0.1:8080");
        assert!(local.contains("not running on this computer") && local.contains("picks it up"));
        let far = offline_text(false, "http://10.0.0.5:8080");
        assert!(far.contains("Check the address in Settings"));
        assert!(offline_text(true, "http://127.0.0.1:8080").contains("starting"));
    }

    #[test]
    fn every_shortcut_in_the_list_is_bound() {
        // The list people read and the keys the app answers to come apart easily: each ⌘/Ctrl row names a key
        // some binding uses.
        let keys: Vec<String> = bindings()
            .iter()
            .flat_map(|b| b.keystrokes().iter().map(|k| k.key().to_string()))
            .collect();
        for k in [
            "k", "n", "f", "l", ",", "/", "[", "]", ".", "1", "7", "0", "tab", "escape",
        ] {
            assert!(keys.iter().any(|x| x == k), "no binding uses the key {k}");
        }
        assert!(shortcut_list().len() >= 14);
    }
}
