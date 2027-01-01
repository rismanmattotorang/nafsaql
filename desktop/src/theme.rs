//! Colours and sizes shared with the Web UI (`rust/crates/nafs-web/assets/app.css` tokens), so the
//! two apps look alike: navy rail, teal for quick answers, violet for thorough ones.

use gpui::{App, Global, Hsla, Rgba, Window, WindowAppearance, rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub dark: bool,
    pub bg: Rgba,
    pub surface: Rgba,
    pub surface2: Rgba,
    pub surface3: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub accent: Rgba,
    pub accent_ink: Rgba,
    pub focus: Rgba,
    pub fast: Rgba,
    pub fast_bg: Rgba,
    pub slow: Rgba,
    pub slow_bg: Rgba,
    pub ok: Rgba,
    pub ok_bg: Rgba,
    pub warn: Rgba,
    pub warn_bg: Rgba,
    pub bad: Rgba,
    pub bad_bg: Rgba,
    pub navy: Rgba,
    pub rail_text: Rgba,
    pub amber: Rgba,
    pub zoom: f32,
}
impl Global for Theme {}

impl Theme {
    pub fn light() -> Self {
        Theme {
            dark: false,
            bg: rgb(0xF5F6F8),
            surface: rgb(0xFFFFFF),
            surface2: rgb(0xF0F2F5),
            surface3: rgb(0xE7EAEF),
            border: rgb(0xDCE1E8),
            text: rgb(0x18212B),
            muted: rgb(0x5E6B78),
            accent: rgb(0x157378),
            accent_ink: rgb(0xFFFFFF),
            focus: rgb(0x2F80ED),
            fast: rgb(0x157378),
            fast_bg: rgb(0xE3F4F4),
            slow: rgb(0x6A4C9C),
            slow_bg: rgb(0xEFEAF7),
            // As the Web UI's `--ok`: the lighter green this file had read 3.8:1 on its own background.
            ok: rgb(0x237A3B),
            ok_bg: rgb(0xE5F4E9),
            warn: rgb(0x8F5600),
            warn_bg: rgb(0xFDF2DE),
            bad: rgb(0xB3263E),
            bad_bg: rgb(0xFBE6EA),
            navy: rgb(0x1F3A5F),
            rail_text: rgb(0xC7D3E0),
            amber: rgb(0xC97D10),
            zoom: 1.0,
        }
    }
    pub fn dark() -> Self {
        Theme {
            dark: true,
            bg: rgb(0x0E141B),
            surface: rgb(0x151D26),
            surface2: rgb(0x1B2531),
            surface3: rgb(0x223040),
            border: rgb(0x2A3746),
            text: rgb(0xE6EBF0),
            muted: rgb(0x9AA7B4),
            accent: rgb(0x3DB6BB),
            accent_ink: rgb(0x0B1218),
            focus: rgb(0x2F80ED),
            fast: rgb(0x4CC3C8),
            fast_bg: rgb(0x12313A),
            slow: rgb(0xB39BE0),
            slow_bg: rgb(0x2A2340),
            ok: rgb(0x5CC27A),
            ok_bg: rgb(0x16301F),
            warn: rgb(0xF2B544),
            warn_bg: rgb(0x3A2C10),
            bad: rgb(0xF06C82),
            bad_bg: rgb(0x3A1720),
            navy: rgb(0x14263F),
            rail_text: rgb(0xC7D3E0),
            amber: rgb(0xF2B544),
            zoom: 1.0,
        }
    }
    pub fn for_pref(p: ThemePref, window: Option<&Window>) -> Self {
        let dark = match p {
            ThemePref::Light => false,
            ThemePref::Dark => true,
            ThemePref::System => window.is_some_and(|w| {
                matches!(
                    w.appearance(),
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                )
            }),
        };
        if dark { Theme::dark() } else { Theme::light() }
    }
    /// A named palette tone (Learn scenes use names, never hex values).
    pub fn tone(&self, name: &str) -> Rgba {
        match name {
            "muted" => self.muted,
            "accent" => self.accent,
            "blue" => {
                if self.dark {
                    rgb(0x6EA8FE)
                } else {
                    rgb(0x2F6FD0)
                }
            }
            "green" => self.ok,
            "red" => self.bad,
            "purple" => self.slow,
            "c6" => {
                if self.dark {
                    rgb(0xF2B544)
                } else {
                    rgb(0xC97D10)
                }
            }
            "c7" => {
                if self.dark {
                    rgb(0x4CC3C8)
                } else {
                    rgb(0x1B8A8F)
                }
            }
            "c8" => {
                if self.dark {
                    rgb(0xE58FB3)
                } else {
                    rgb(0xB04A7A)
                }
            }
            "fast" => self.fast,
            "slow" => self.slow,
            "warn" => self.warn,
            _ => self.text,
        }
    }
}

pub fn theme(cx: &App) -> Theme {
    *cx.global::<Theme>()
}

/// A colour with an alpha, for soft fills.
pub fn alpha(c: Rgba, a: f32) -> Hsla {
    let mut h: Hsla = c.into();
    h.a = a;
    h
}

/// The contrast ratio of two colours (WCAG 2: 1 to 21). Small text needs 4.5.
pub fn contrast(a: Rgba, b: Rgba) -> f32 {
    fn lum(c: Rgba) -> f32 {
        let f = |v: f32| {
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
    }
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_readable_on_its_background_in_both_themes() {
        for t in [Theme::light(), Theme::dark()] {
            let which = if t.dark { "dark" } else { "light" };
            for (name, fg, bg) in [
                ("text on the page", t.text, t.bg),
                ("muted on the page", t.muted, t.bg),
                ("muted on a card", t.muted, t.surface),
                ("muted on a field", t.muted, t.surface2),
                ("muted on a selected row", t.muted, t.surface3),
                ("the Quick badge", t.fast, t.fast_bg),
                ("the Thorough badge", t.slow, t.slow_bg),
                ("the Checked badge", t.ok, t.ok_bg),
                ("a warning", t.warn, t.warn_bg),
                ("an error", t.bad, t.bad_bg),
                ("a main button", t.accent_ink, t.accent),
                ("the rail", t.rail_text, t.navy),
            ] {
                let c = contrast(fg, bg);
                assert!(c >= 4.5, "{which}: {name} reads {c:.2}:1, under 4.5:1");
            }
            // The ring round a control reached with the keyboard is a shape, not text: 3:1.
            assert!(contrast(t.focus, t.bg) >= 3.0 && contrast(t.focus, t.surface) >= 3.0);
        }
    }
}
