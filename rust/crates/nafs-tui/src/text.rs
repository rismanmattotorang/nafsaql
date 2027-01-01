//! Display width, truncation and padding for terminal cells (wide CJK characters and emoji take two).

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Columns a string takes on screen.
pub fn width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// The grapheme clusters of a string with the columns each takes. Control characters take none.
pub fn cells(s: &str) -> impl Iterator<Item = (&str, usize)> {
    s.graphemes(true).map(|g| (g, width(g)))
}

/// At most `max` columns of `s`; a cut string ends with an ellipsis.
pub fn truncate(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut w = 0;
    for (g, gw) in cells(s) {
        if w + gw > max - 1 {
            break;
        }
        out.push_str(g);
        w += gw;
    }
    out.push('…');
    out
}

/// `s` cut or padded with spaces to exactly `w` columns.
pub fn fit(s: &str, w: usize) -> String {
    let mut t = truncate(s, w);
    let tw = width(&t);
    t.extend(std::iter::repeat_n(' ', w.saturating_sub(tw)));
    t
}

/// One line of text: line breaks and tabs become spaces, other control characters are dropped.
pub fn one_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            space = !out.is_empty();
        } else if !c.is_control() {
            if space {
                out.push(' ');
                space = false;
            }
            out.push(c);
        }
    }
    out
}

/// Text that is safe to put in a terminal cell: tabs become four spaces, other control characters are dropped.
/// A reply is model output and a file is someone's document; neither may send escape sequences to the terminal.
pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\t' => out.push_str("    "),
            '\n' => out.push('\n'),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Seconds as people read them: `0.4 s`, `12.3 s`, `2 min 05 s`.
pub fn seconds(ms: u64) -> String {
    if ms < 60_000 {
        format!("{:.1} s", ms as f64 / 1000.0)
    } else {
        format!("{} min {:02} s", ms / 60_000, (ms % 60_000) / 1000)
    }
}

/// Standard base64 (for the OSC 52 clipboard sequence).
pub fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_of_wide_text() {
        assert_eq!(width("abc"), 3);
        assert_eq!(width("日本語"), 6);
        assert_eq!(width("👍"), 2);
        assert_eq!(width("e\u{301}"), 1);
    }

    #[test]
    fn truncate_never_exceeds_the_width() {
        for s in ["hello world", "日本語のテキスト", "a👍b👍c👍", ""] {
            for w in 0..12 {
                assert!(width(&truncate(s, w)) <= w, "{s:?} at {w}");
                assert_eq!(width(&fit(s, w)), w, "{s:?} at {w}");
            }
        }
        assert_eq!(truncate("hello world", 6), "hello…");
        // A wide character that does not fit is dropped whole, never cut in half.
        assert_eq!(truncate("日本語", 4), "日…");
    }

    #[test]
    fn clean_drops_escape_sequences() {
        assert_eq!(clean("a\x1b[31mb\tc\r\n"), "a[31mb    c\n");
        assert_eq!(one_line(" a\n\n b\tc "), "a b c");
    }

    #[test]
    fn base64_matches_known_values() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn seconds_are_readable() {
        assert_eq!(seconds(400), "0.4 s");
        assert_eq!(seconds(125_000), "2 min 05 s");
    }
}
