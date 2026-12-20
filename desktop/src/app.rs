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
    code::CodePage, files::FilesPage, knowledge::KnowledgePage, rooms::RoomsPage,
    settings::SettingsPage, status::StatusPage,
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
        ToggleTheme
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
            Page::Status => "r_system",
            Page::Settings => "settings",
        }
    }
    pub fn all() -> [Page; 7] {
        [
            Page::Chat,
            Page::Rooms,
            Page::Knowledge,
            Page::Code,
            Page::Files,
            Page::Learn,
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
    status: Option<Entity<StatusPage>>,
    settings: Option<Entity<SettingsPage>>,
    palette: Option<Entity<TextInput>>,
    palette_sel: usize,
    health: Option<bool>,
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
        let subs = vec![cx.subscribe(&chat, |this, _, e: &ChatEvent, _| match e {
            ChatEvent::Opened(id) => {
                this.prefs.last_conv = id.clone();
                this.prefs.save();
            }
            ChatEvent::ModeChanged(m) => {
                this.prefs.mode = *m;
                this.prefs.save();
            }
        })];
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
            status: None,
            settings: None,
            palette: None,
            palette_sel: 0,
            health: None,
            _subs: subs,
        };
        let c = me.chat.read(cx).composer.clone();
        crate::input::focus(&c, window, cx);
        me.check_health(cx);
        me
    }

    fn check_health(&self, cx: &mut Context<Self>) {
        let f = crate::net::get(cx, "/healthz");
        cx.spawn(async move |this, cx| {
            let ok = f.await.is_ok();
            let _ = this.update(cx, |this, cx| {
                this.health = Some(ok);
                cx.notify();
            });
            // Look again every 15 s, so the dot turns green once the gateway is up.
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(15))
                    .await;
                let Ok(f) = this.update(cx, |_, cx| crate::net::get(cx, "/healthz")) else {
                    return;
                };
                let ok = f.await.is_ok();
                if this
                    .update(cx, |this, cx| {
                        if this.health != Some(ok) {
                            this.health = Some(ok);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
    }

    pub fn go(&mut self, p: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = p;
        match p {
            Page::Chat => {
                let c = self.chat.read(cx).composer.clone();
                crate::input::focus(&c, window, cx)
            }
            Page::Rooms if self.rooms.is_none() => {
                self.rooms = Some(cx.new(|cx| RoomsPage::new(window, cx)))
            }
            Page::Knowledge if self.knowledge.is_none() => {
                self.knowledge = Some(cx.new(|cx| KnowledgePage::new(window, cx)))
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
        if p.conn != self.prefs.conn {
            cx.global::<crate::net::Net>().set_conn(p.conn.clone());
            self.chat.update(cx, |c, cx| c.load_convs(cx));
            self.check_health(cx);
        }
        self.prefs = p;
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
        self.refresh_theme(window, cx);
        ui::toast(cx, format!("Zoom {:.0} %", self.prefs.zoom * 100.));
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
            label: "Answer quickly from now on".into(),
            group: "Do",
            run: Box::new(|w, _, cx| {
                w.chat.update(cx, |c, cx| {
                    c.mode = crate::prefs::Mode::Fast;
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

    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.palette = None;
            cx.notify();
            return;
        }
        let input = cx.new(|cx| {
            TextInput::new(cx, "Type a command, a page, a chat or a knowledge base").single_line()
        });
        cx.subscribe_in(
            &input,
            window,
            |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::Submit => {
                    let cmds = this.filtered(cx);
                    let sel = this.palette_sel.min(cmds.len().saturating_sub(1));
                    this.palette = None;
                    if let Some(c) = cmds.into_iter().nth(sel) {
                        (c.run)(this, window, cx);
                    }
                    cx.notify();
                }
                InputEvent::Escape => {
                    this.palette = None;
                    cx.notify();
                }
                InputEvent::UpAtTop => {
                    this.palette_sel = this.palette_sel.saturating_sub(1);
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
        if let Some(s) = &self.settings {
            let p = self.prefs.clone();
            s.update(cx, |s, cx| s.sync(p, cx));
        }
    }

    fn render_rail(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let item = |p: Page, cx: &mut Context<Self>| {
            let active = self.page == p;
            div()
                .id(SharedString::from(format!("rail-{}", p.title())))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(3.))
                .py(px(8.))
                .rounded(px(10.))
                .cursor_pointer()
                .text_size(px(11.))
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
                .child(p.title())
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
                    .filter(|p| *p != Page::Status || self.prefs.advanced)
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
                .on_click(cx.listener(|this, _, _, cx| {
                    this.palette = None;
                    cx.notify()
                }))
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
                                        this.palette = None;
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
                                    "Enter runs · Esc closes · {} opens",
                                    shortcut("K")
                                )),
                        ),
                )
                .into_any_element(),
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
            .child(self.render_rail(&t, cx))
            .child(div().flex_1().min_w_0().h_full().child(page))
            .when_some(palette, |d, p| d.child(p))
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
    vec![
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
    ]
}

/// The shortcuts shown in Settings (the same registry the bindings come from).
pub fn shortcut_list() -> Vec<(String, &'static str)> {
    vec![
        (shortcut("K"), "Command palette"),
        (shortcut("N"), "New chat"),
        (shortcut("F"), "Search chats"),
        (shortcut(","), "Settings"),
        (shortcut("1–7"), "Go to a page"),
        (shortcut("[ / ]"), "Previous / next chat"),
        (shortcut("+ / − / 0"), "Zoom in / out / reset"),
        (shortcut("Shift+L"), "Light / dark"),
        (shortcut("."), "Stop the answer"),
        ("Enter".into(), "Send"),
        ("Shift+Enter".into(), "New line"),
        ("↑ in an empty box".into(), "Edit your last message"),
        ("Esc".into(), "Stop the answer, close a menu"),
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
