//! Small shared pieces: the icon assets, buttons, chips, cards, toasts, and day grouping.

use gpui::{
    AnyElement, App, AssetSource, BoxShadow, ClickEvent, Div, ElementId, FontWeight, Global,
    MouseButton, PromptLevel, Rgba, Role, SharedString, Stateful, Window, div, point, prelude::*,
    px, svg,
};
use std::borrow::Cow;
use std::time::{Duration, Instant};

use crate::theme::{Theme, alpha, theme};

pub struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(crate::icons::ICONS
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, b)| Cow::Borrowed(*b)))
    }
    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(crate::icons::ICONS
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}

pub fn icon(name: &str, size: f32, color: impl Into<gpui::Hsla>) -> gpui::Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .flex_none()
        .text_color(color.into())
}

/// The ring drawn round a control reached with the keyboard.
pub fn focus_ring(t: &Theme) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: t.focus.into(),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(2.),
        inset: false,
    }]
}

/// Makes a clickable element a control: Tab reaches it, Enter or Space presses it, a ring shows when it was
/// reached with the keyboard, and a screen reader hears `label`. A mouse click still leaves the caret where it
/// was (in the message box, usually), so typing carries on.
pub fn reach(d: Stateful<Div>, label: impl Into<SharedString>, t: &Theme) -> Stateful<Div> {
    let ring = focus_ring(t);
    d.tab_index(0)
        .role(Role::Button)
        .aria_label(label)
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .focus_visible(move |s| s.shadow(ring))
}

/// Ask before something that cannot be undone, in the system's own dialog. `run` is called only when the
/// person confirms; Cancel (and Esc) do nothing.
pub fn confirm(
    window: &mut Window,
    cx: &mut App,
    message: &str,
    detail: &str,
    yes: &str,
    run: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    let rx = window.prompt(
        PromptLevel::Warning,
        message,
        Some(detail),
        &[yes, "Cancel"],
        cx,
    );
    window
        .spawn(cx, async move |cx| {
            if rx.await == Ok(0) {
                let _ = cx.update(|window, cx| run(window, cx));
            }
        })
        .detach();
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Plain,
    Ghost,
    Danger,
}

/// A button with an optional icon. `on` runs on click.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: Kind,
    t: &Theme,
) -> Stateful<Div> {
    let (bg, fg, border, hover): (gpui::Hsla, Rgba, gpui::Hsla, gpui::Hsla) = match kind {
        Kind::Primary => (
            t.accent.into(),
            t.accent_ink,
            t.accent.into(),
            alpha(t.accent, 0.85),
        ),
        Kind::Plain => (t.surface.into(), t.text, t.border.into(), t.surface2.into()),
        Kind::Ghost => (
            alpha(t.surface, 0.0),
            t.text,
            alpha(t.surface, 0.0),
            t.surface2.into(),
        ),
        Kind::Danger => (t.bad_bg.into(), t.bad, t.bad_bg.into(), alpha(t.bad, 0.18)),
    };
    let label: SharedString = label.into();
    reach(div().id(id.into()), label.clone(), t)
        .flex()
        .items_center()
        .gap_1p5()
        .px_3()
        .h(px(32.))
        .rounded(px(8.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(label)
}

pub fn icon_button(
    id: impl Into<ElementId>,
    name: &str,
    tip: &'static str,
    t: &Theme,
) -> Stateful<Div> {
    let muted = t.muted;
    reach(div().id(id.into()), tip, t)
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .cursor_pointer()
        .hover(|s| s.bg(t.surface3))
        .tooltip(move |_, cx| cx.new(|_| Tip(tip)).into())
        .child(icon(name, 16., muted))
}

pub struct Tip(pub &'static str);
impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .bg(t.text)
            .text_color(t.surface)
            .text_size(px(12.))
            .child(self.0)
    }
}

/// A small rounded label (quick/thorough badges, statuses).
pub fn chip(text: impl Into<SharedString>, fg: Rgba, bg: impl Into<gpui::Hsla>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py(px(2.))
        .rounded(px(999.))
        .bg(bg.into())
        .text_color(fg)
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

pub fn card(t: &Theme) -> Div {
    div()
        .bg(t.surface)
        .border_1()
        .border_color(t.border)
        .rounded(px(12.))
}

pub fn section_title(text: impl Into<SharedString>, t: &Theme) -> Div {
    div()
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.muted)
        .child(text.into())
}

pub fn page_header(title: &str, lead: &str, t: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_color(t.muted)
                .text_size(px(13.5))
                .child(lead.to_string()),
        )
}

/// A failure with a way out: what went wrong, and a button that tries again.
pub fn notice_retry(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    t: &Theme,
    retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .child(notice(text, true, t))
        .child(button(id, "Try again", Kind::Plain, t).on_click(retry))
}

pub fn notice(text: impl Into<SharedString>, bad: bool, t: &Theme) -> Div {
    div()
        .flex()
        .gap_2()
        .items_center()
        .px_3()
        .py_2()
        .rounded(px(8.))
        .bg(if bad { t.bad_bg } else { t.warn_bg })
        .text_color(if bad { t.bad } else { t.warn })
        .text_size(px(13.))
        .child(icon("alert", 15., if bad { t.bad } else { t.warn }))
        .child(text.into())
}

// ---------------- toasts ----------------

/// What a dialog button does when pressed.
pub type DialogRun = Box<dyn Fn(&mut Window, &mut App)>;

pub struct ToastAction {
    pub label: SharedString,
    pub run: DialogRun,
}

pub struct Toast {
    pub id: u64,
    pub text: SharedString,
    pub bad: bool,
    pub until: Instant,
    pub action: Option<ToastAction>,
}

#[derive(Default)]
pub struct Toasts {
    pub list: Vec<Toast>,
    next: u64,
}
impl Global for Toasts {}

pub fn toast(cx: &mut App, text: impl Into<SharedString>) {
    push_toast(cx, text.into(), false, None, 4000);
}
pub fn toast_err(cx: &mut App, text: impl Into<SharedString>) {
    push_toast(cx, text.into(), true, None, 7000);
}
pub fn push_toast(
    cx: &mut App,
    text: SharedString,
    bad: bool,
    action: Option<ToastAction>,
    ms: u64,
) -> u64 {
    let ts = cx.default_global::<Toasts>();
    ts.next += 1;
    let id = ts.next;
    ts.list.push(Toast {
        id,
        text,
        bad,
        until: Instant::now() + Duration::from_millis(ms),
        action,
    });
    if ts.list.len() > 4 {
        ts.list.remove(0);
    }
    cx.refresh_windows();
    // Nothing else redraws an idle window, so the toast takes itself away when its time is up.
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(ms + 60))
            .await;
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
    id
}

pub fn render_toasts(_window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let now = Instant::now();
    let t = theme(cx);
    let ts = cx.default_global::<Toasts>();
    ts.list.retain(|x| x.until > now);
    if ts.list.is_empty() {
        return None;
    }
    let items: Vec<(u64, SharedString, bool, Option<SharedString>)> = ts
        .list
        .iter()
        .map(|x| {
            (
                x.id,
                x.text.clone(),
                x.bad,
                x.action.as_ref().map(|a| a.label.clone()),
            )
        })
        .collect();
    Some(
        div()
            .absolute()
            .bottom(px(20.))
            .right(px(20.))
            .flex()
            .flex_col()
            .gap_2()
            .children(items.into_iter().map(|(id, text, bad, act)| {
                div()
                    .id(("toast", id as usize))
                    .max_w(px(460.))
                    .on_click(move |_: &ClickEvent, _, cx| {
                        // A click puts a toast away early.
                        cx.default_global::<Toasts>().list.retain(|x| x.id != id);
                        cx.refresh_windows();
                    })
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_2p5()
                    .rounded(px(10.))
                    .bg(if t.dark {
                        t.surface3
                    } else {
                        gpui::rgb(0x18212B)
                    })
                    .text_color(if bad {
                        gpui::rgb(0xF6A3B0)
                    } else {
                        gpui::rgb(0xF5F6F8)
                    })
                    .text_size(px(13.))
                    .shadow_lg()
                    .child(text)
                    .when_some(act, |d, label| {
                        d.child(
                            reach(div().id(("toast-act", id as usize)), label.clone(), &t)
                                .cursor_pointer()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(gpui::rgb(0x5FD0D4))
                                .on_click(move |_: &ClickEvent, window, cx| {
                                    // The toast's own click (put it away) must not run first and drop the action.
                                    cx.stop_propagation();
                                    let act = {
                                        let ts = cx.default_global::<Toasts>();
                                        ts.list
                                            .iter_mut()
                                            .find(|x| x.id == id)
                                            .and_then(|x| x.action.take())
                                    };
                                    cx.default_global::<Toasts>().list.retain(|x| x.id != id);
                                    cx.refresh_windows();
                                    if let Some(a) = act {
                                        (a.run)(window, cx);
                                    }
                                })
                                .child(label),
                        )
                    })
            }))
            .into_any_element(),
    )
}

// ---------------- dates ----------------

/// Days since 1970-01-01 for an RFC 3339 timestamp's date part.
pub fn day_number(rfc3339: &str) -> Option<i64> {
    let d = rfc3339.get(..10)?;
    let mut p = d.split('-');
    let (y, m, dd): (i64, i64, i64) = (
        p.next()?.parse().ok()?,
        p.next()?.parse().ok()?,
        p.next()?.parse().ok()?,
    );
    // Days from civil (Howard Hinnant).
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + dd - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146097 + doe - 719468)
}

pub fn today_number() -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    secs.div_euclid(86400)
}

/// "Today", "Yesterday", "This week", "This month", "Older".
pub fn day_label(rfc3339: &str, today: i64) -> &'static str {
    match day_number(rfc3339).map(|d| today - d) {
        Some(n) if n <= 0 => "Today",
        Some(1) => "Yesterday",
        Some(n) if n < 7 => "This week",
        Some(n) if n < 31 => "This month",
        _ => "Older",
    }
}

pub fn fmt_ms(ms: f64) -> String {
    if ms < 1000. {
        format!("{ms:.0} ms")
    } else if ms < 60000. {
        format!("{:.1} s", ms / 1000.)
    } else {
        format!(
            "{:.0} min {:.0} s",
            (ms / 60000.).floor(),
            (ms % 60000.) / 1000.
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_labels() {
        assert_eq!(day_number("1970-01-02T00:00:00Z"), Some(1));
        assert_eq!(day_number("2026-12-20T10:00:00+00:00"), Some(20807));
        let today = 20807;
        assert_eq!(day_label("2026-12-20T01:00:00Z", today), "Today");
        assert_eq!(day_label("2026-12-19T23:00:00Z", today), "Yesterday");
        assert_eq!(day_label("2026-12-15T23:00:00Z", today), "This week");
        assert_eq!(day_label("2026-10-01T23:00:00Z", today), "Older");
        assert_eq!(fmt_ms(1530.), "1.5 s");
    }
}
