//! Settings: connection, look, answers, notifications, shortcuts, Advanced mode, About.

use gpui::{
    Context, Entity, FontWeight, ScrollHandle, Subscription, WeakEntity, Window, div, prelude::*,
    px,
};

use crate::app::{Workspace, shortcut_list};
use crate::input::{InputEvent, TextInput};
use crate::pages::models::ModelsPanel;
use crate::prefs::{Mode, Prefs};
use crate::theme::{ThemePref, theme};
use crate::ui::{self, Kind, button, card};

pub struct SettingsPage {
    prefs: Prefs,
    base: Entity<TextInput>,
    token: Entity<TextInput>,
    ws: WeakEntity<Workspace>,
    models: Entity<ModelsPanel>,
    scroll: ScrollHandle,
    _subs: Vec<Subscription>,
}

impl SettingsPage {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        prefs: Prefs,
        ws: WeakEntity<Workspace>,
    ) -> Self {
        let base = cx.new(|cx| {
            let mut i = TextInput::new(cx, "http://127.0.0.1:8080").single_line();
            i.set_text(prefs.conn.base.clone(), cx);
            i
        });
        let token = cx.new(|cx| {
            let mut i = TextInput::new(cx, "Only if Nafs-Aql asks for one")
                .single_line()
                .secret();
            i.set_text(prefs.conn.token.clone(), cx);
            i
        });
        let subs = vec![
            cx.subscribe_in(&base, window, |this, _, e: &InputEvent, w, cx| {
                if let InputEvent::Submit = e {
                    this.save_conn(w, cx)
                }
            }),
            cx.subscribe_in(&token, window, |this, _, e: &InputEvent, w, cx| {
                if let InputEvent::Submit = e {
                    this.save_conn(w, cx)
                }
            }),
        ];
        let models = cx.new(|cx| ModelsPanel::new(window, cx));
        SettingsPage {
            models,
            scroll: ScrollHandle::new(),
            prefs,
            base,
            token,
            ws,
            _subs: subs,
        }
    }
    /// The Models panel (the tour drives it).
    #[cfg(feature = "tour")]
    pub fn tour_models(&self) -> Entity<ModelsPanel> {
        self.models.clone()
    }
    /// Scrolls the page down by `y` pixels (the tour looks at the Models section).
    #[cfg(feature = "tour")]
    pub fn tour_scroll(&self, y: f32, cx: &mut Context<Self>) {
        self.scroll.set_offset(gpui::point(px(0.), px(-y)));
        cx.notify();
    }
    /// Ask the gateway for the models again (it came back, or the address changed).
    pub fn reload_models(&mut self, cx: &mut Context<Self>) {
        self.models.update(cx, |m, cx| m.load(cx));
    }
    pub fn sync(&mut self, p: Prefs, cx: &mut Context<Self>) {
        self.prefs = p;
        cx.notify();
    }
    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.prefs.clone();
        let _ = self.ws.update(cx, |w, cx| w.apply_prefs(p, window, cx));
        cx.notify();
    }
    fn save_conn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = self
            .base
            .read(cx)
            .text()
            .trim()
            .trim_end_matches('/')
            .to_string();
        if !(b.starts_with("http://") || b.starts_with("https://")) {
            ui::toast_err(
                cx,
                "The address starts with http:// (for example http://127.0.0.1:8080).",
            );
            return;
        }
        self.prefs.conn.base = b;
        self.prefs.conn.token = self.token.read(cx).text().trim().to_string();
        self.commit(window, cx);
        // Say whether the new address answers, not only that it was saved.
        let f = crate::net::ping(cx);
        cx.spawn(async move |_, cx| {
            let ok = f.await;
            cx.update(|cx| {
                if ok {
                    ui::toast(cx, "Saved. Nafs-Aql answers at this address.")
                } else {
                    ui::toast_err(
                        cx,
                        "Saved, but nothing answers at this address. Check it, or start Nafs-Aql.",
                    )
                }
            });
        })
        .detach();
    }
}

impl Render for SettingsPage {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let p = self.prefs.clone();
        let row = |title: &str, hint: &str| {
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(t.muted)
                        .child(hint.to_string()),
                )
        };
        let seg = |id: &'static str,
                   items: Vec<(&'static str, bool)>,
                   cx: &mut Context<Self>,
                   f: fn(&mut Prefs, usize)| {
            div()
                .flex()
                .gap_1()
                .p_0p5()
                .rounded(px(9.))
                .bg(t.surface2)
                .children(items.into_iter().enumerate().map(move |(i, (label, on))| {
                    ui::reach(div().id((id, i)), label, &t)
                        .px_3()
                        .py_1()
                        .rounded(px(7.))
                        .text_size(px(13.))
                        .cursor_pointer()
                        .when(on, |d| {
                            d.bg(t.surface).shadow_sm().font_weight(FontWeight::MEDIUM)
                        })
                        .when(!on, |d| d.text_color(t.muted))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            f(&mut this.prefs, i);
                            this.commit(w, cx)
                        }))
                        .child(label)
                }))
        };
        let toggle = |id: &'static str, on: bool, cx: &mut Context<Self>, f: fn(&mut Prefs)| {
            ui::reach(div().id(id), if on { "On" } else { "Off" }, &t)
                .role(gpui::Role::Switch)
                .aria_toggled(if on {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                })
                .w(px(40.))
                .h(px(22.))
                .rounded(px(11.))
                .p(px(3.))
                .cursor_pointer()
                .bg(if on { t.accent } else { t.surface3 })
                .flex()
                .when(on, |d| d.justify_end())
                .on_click(cx.listener(move |this, _, w, cx| {
                    f(&mut this.prefs);
                    this.commit(w, cx)
                }))
                .child(div().size(px(16.)).rounded_full().bg(gpui::white()))
        };
        let line = || {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_6()
                .py_3()
                .border_b_1()
                .border_color(t.border)
        };
        div()
            .id("settings")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .max_w(px(860.))
            .child(ui::page_header("Settings", "How this app looks and answers. Your chats, knowledge and progress stay in Nafs-Aql on this computer.", &t))
            .child(ui::section_title("CONNECTION", &t))
            .child(
                card(&t)
                    .px_4()
                    .child(line().child(row("Address", "Where Nafs-Aql runs. Press Enter to save.")).child(div().w(px(320.)).px_2().h(px(32.)).flex().items_center().rounded(px(8.)).border_1().border_color(t.border).child(self.base.clone())))
                    .child(line().child(row("Sign-in token", "Needed only when Nafs-Aql is set up to ask for one. Shown as dots until you click it.")).child(div().w(px(320.)).px_2().h(px(32.)).flex().items_center().rounded(px(8.)).border_1().border_color(t.border).child(self.token.clone())))
                    .child(div().py_3().child(button("conn-save", "Save and reconnect", Kind::Primary, &t).on_click(cx.listener(|this, _, w, cx| this.save_conn(w, cx))))),
            )
            .child(ui::section_title("LOOK", &t))
            .child(
                card(&t)
                    .px_4()
                    .child(line().child(row("Theme", "Follow the system, or choose.")).child(seg("theme", vec![("System", p.theme == ThemePref::System), ("Light", p.theme == ThemePref::Light), ("Dark", p.theme == ThemePref::Dark)], cx, |p, i| p.theme = [ThemePref::System, ThemePref::Light, ThemePref::Dark][i])))
                    .child(line().child(row("Text size", &format!("Also with {} and {}.", crate::chat::shortcut("+"), crate::chat::shortcut("−")))).child(seg("zoom", vec![("90 %", (p.zoom - 0.9).abs() < 0.05), ("100 %", (p.zoom - 1.0).abs() < 0.05), ("125 %", (p.zoom - 1.25).abs() < 0.05), ("150 %", (p.zoom - 1.5).abs() < 0.05)], cx, |p, i| p.zoom = [0.9, 1.0, 1.25, 1.5][i])))
                    .child(line().child(row("Reveal answers smoothly", "Words appear at a steady pace instead of in bursts.")).child(toggle("paced", p.paced, cx, |p| p.paced = !p.paced))),
            )
            .child(ui::section_title("ANSWERS", &t))
            .child(
                card(&t)
                    .px_4()
                    .child(line().child(row("Answer", "Automatic answers quickly and thinks longer only when a question needs it.")).child(seg("mode", vec![("Automatic", p.mode == Mode::Auto), ("Quick", p.mode == Mode::Fast), ("Thorough", p.mode == Mode::Slow)], cx, |p, i| p.mode = [Mode::Auto, Mode::Fast, Mode::Slow][i])))
                    .child(line().child(row("Show thinking", "Keep the thorough model's working with its answer.")).child(toggle("reason", p.show_reasoning, cx, |p| p.show_reasoning = !p.show_reasoning)))
                    .child(line().child(row("Tell me when an answer is ready", "A system notification when the app is in the background.")).child(toggle("notify", p.notify, cx, |p| p.notify = !p.notify)))
                    .child(line().child(row("Advanced mode", "Show the Status page and technical detail.")).child(toggle("adv", p.advanced, cx, |p| p.advanced = !p.advanced))),
            )
            .child(ui::section_title("MODELS", &t))
            .child(card(&t).child(self.models.clone()))
            .child(ui::section_title("KEYBOARD", &t))
            .child(card(&t).px_4().py_2().children(shortcut_list().into_iter().map(|(k, what)| div().flex().justify_between().py_1p5().text_size(px(13.)).child(div().child(what)).child(div().px_2().rounded(px(6.)).bg(t.surface2).font_family(crate::markdown::mono_family()).text_size(px(12.)).child(k)))))
            .child(ui::section_title("ABOUT", &t))
            .child(
                card(&t).p_4().flex().flex_col().gap_1().text_size(px(13.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("Nafs-Aql Desktop {}", env!("CARGO_PKG_VERSION"))))
                    .child(div().text_color(t.muted).child("Dirac R&D Team · Apache-2.0 · drawn with GPUI (Zed Industries, Apache-2.0)."))
                    .child(div().text_color(t.muted).child("Everything runs on this computer: no cloud model, no account, no telemetry.")),
            )
    }
}
