//! Colours. Three themes: dark, light and none (no colour at all, for `NO_COLOR` and plain terminals).

use ratatui::style::{Color, Modifier, Style};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeName {
    Dark,
    Light,
    None,
}

impl ThemeName {
    pub const ALL: [ThemeName; 3] = [ThemeName::Dark, ThemeName::Light, ThemeName::None];

    pub fn as_str(self) -> &'static str {
        match self {
            ThemeName::Dark => "dark",
            ThemeName::Light => "light",
            ThemeName::None => "none",
        }
    }

    pub fn parse(s: &str) -> Option<ThemeName> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(ThemeName::Dark),
            "light" => Some(ThemeName::Light),
            "none" | "no-color" | "nocolor" | "mono" | "plain" => Some(ThemeName::None),
            _ => None,
        }
    }

    pub fn next(self) -> ThemeName {
        match self {
            ThemeName::Dark => ThemeName::Light,
            ThemeName::Light => ThemeName::None,
            ThemeName::None => ThemeName::Dark,
        }
    }

    /// The theme to start with: an explicit choice wins, then `NO_COLOR` (any non-empty value, per no-color.org),
    /// then dark.
    pub fn resolve(explicit: Option<&str>, no_color: Option<&str>) -> ThemeName {
        if let Some(t) = explicit.and_then(ThemeName::parse) {
            return t;
        }
        if no_color.is_some_and(|v| !v.is_empty()) {
            return ThemeName::None;
        }
        ThemeName::Dark
    }
}

/// Every style the screens use. With `ThemeName::None` no style sets a colour: emphasis is bold, dim, underline
/// or reverse video only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub name: ThemeName,
    pub text: Style,
    pub dim: Style,
    pub accent: Style,
    /// System 1, the quick model.
    pub s1: Style,
    /// System 2, the thorough model.
    pub s2: Style,
    pub ok: Style,
    pub warn: Style,
    pub err: Style,
    pub user: Style,
    pub heading: Style,
    pub code: Style,
    pub border: Style,
    pub link: Style,
    pub bar: Style,
    pub selected: Style,
}

impl Theme {
    pub fn new(name: ThemeName) -> Theme {
        let b = Modifier::BOLD;
        match name {
            ThemeName::Dark => Theme {
                name,
                text: Style::new(),
                dim: Style::new().fg(Color::Indexed(245)),
                accent: Style::new().fg(Color::Indexed(80)),
                s1: Style::new().fg(Color::Indexed(80)).add_modifier(b),
                s2: Style::new().fg(Color::Indexed(177)).add_modifier(b),
                ok: Style::new().fg(Color::Indexed(114)),
                warn: Style::new().fg(Color::Indexed(179)),
                err: Style::new().fg(Color::Indexed(203)),
                user: Style::new().fg(Color::Indexed(153)).add_modifier(b),
                heading: Style::new().fg(Color::Indexed(80)).add_modifier(b),
                code: Style::new().fg(Color::Indexed(180)),
                border: Style::new().fg(Color::Indexed(240)),
                link: Style::new()
                    .fg(Color::Indexed(111))
                    .add_modifier(Modifier::UNDERLINED),
                bar: Style::new().fg(Color::Indexed(250)).bg(Color::Indexed(236)),
                selected: Style::new().bg(Color::Indexed(238)).add_modifier(b),
            },
            ThemeName::Light => Theme {
                name,
                text: Style::new(),
                dim: Style::new().fg(Color::Indexed(243)),
                accent: Style::new().fg(Color::Indexed(30)),
                s1: Style::new().fg(Color::Indexed(30)).add_modifier(b),
                s2: Style::new().fg(Color::Indexed(91)).add_modifier(b),
                ok: Style::new().fg(Color::Indexed(28)),
                warn: Style::new().fg(Color::Indexed(130)),
                err: Style::new().fg(Color::Indexed(160)),
                user: Style::new().fg(Color::Indexed(25)).add_modifier(b),
                heading: Style::new().fg(Color::Indexed(30)).add_modifier(b),
                code: Style::new().fg(Color::Indexed(94)),
                border: Style::new().fg(Color::Indexed(248)),
                link: Style::new()
                    .fg(Color::Indexed(26))
                    .add_modifier(Modifier::UNDERLINED),
                bar: Style::new().fg(Color::Indexed(238)).bg(Color::Indexed(253)),
                selected: Style::new().bg(Color::Indexed(252)).add_modifier(b),
            },
            ThemeName::None => Theme {
                name,
                text: Style::new(),
                dim: Style::new().add_modifier(Modifier::DIM),
                accent: Style::new().add_modifier(b),
                s1: Style::new().add_modifier(b),
                s2: Style::new().add_modifier(b),
                ok: Style::new(),
                warn: Style::new().add_modifier(b),
                err: Style::new().add_modifier(b),
                user: Style::new().add_modifier(b),
                heading: Style::new().add_modifier(b),
                code: Style::new(),
                border: Style::new().add_modifier(Modifier::DIM),
                link: Style::new().add_modifier(Modifier::UNDERLINED),
                bar: Style::new().add_modifier(Modifier::REVERSED),
                selected: Style::new().add_modifier(Modifier::REVERSED),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_color_wins_unless_a_theme_is_named() {
        assert_eq!(ThemeName::resolve(None, None), ThemeName::Dark);
        assert_eq!(ThemeName::resolve(None, Some("1")), ThemeName::None);
        assert_eq!(ThemeName::resolve(None, Some("")), ThemeName::Dark);
        assert_eq!(
            ThemeName::resolve(Some("light"), Some("1")),
            ThemeName::Light
        );
        assert_eq!(ThemeName::resolve(Some("bogus"), None), ThemeName::Dark);
    }

    #[test]
    fn the_plain_theme_sets_no_colour() {
        let t = Theme::new(ThemeName::None);
        for s in [
            t.text, t.dim, t.accent, t.s1, t.s2, t.ok, t.warn, t.err, t.user, t.heading, t.code,
            t.border, t.link, t.bar, t.selected,
        ] {
            assert_eq!(s.fg, None);
            assert_eq!(s.bg, None);
        }
    }

    #[test]
    fn names_round_trip() {
        for n in ThemeName::ALL {
            assert_eq!(ThemeName::parse(n.as_str()), Some(n));
        }
        assert_eq!(ThemeName::Dark.next().next().next(), ThemeName::Dark);
    }
}
