//! Markdown to terminal lines.
//!
//! A reply arrives a few characters at a time, so this reads line by line and never needs the whole document to
//! be well formed: an open code fence simply runs to the end of what has arrived. It covers what model replies
//! use: headings, paragraphs, lists (nested, numbered, task), quotes, rules, fenced code in a box, tables, and
//! inline code, bold, italic, strike-through and links. A table too wide for the window is written as one
//! record per row. No line ever exceeds the given width, with wide (CJK, emoji) characters counted as two.

use crate::text::{cells, width};
use crate::theme::Theme;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

type Piece = (String, Style);

/// Renders `src` to lines at most `width` columns wide.
pub fn render(src: &str, width: usize, theme: &Theme) -> Vec<Line<'static>> {
    let width = width.max(1);
    let src = crate::text::clean(src);
    let lines: Vec<&str> = src.lines().collect();
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();
        if let Some((fence, lang)) = fence_open(trimmed) {
            let mut code = Vec::new();
            i += 1;
            while i < lines.len() && !fence_close(lines[i], &fence) {
                code.push(lines[i]);
                i += 1;
            }
            i += 1;
            code_block(&code, lang, width, theme, &mut out);
            continue;
        }
        if trimmed.is_empty() {
            if out.last().is_some_and(|l| !l.spans.is_empty()) {
                out.push(Line::default());
            }
            i += 1;
            continue;
        }
        if is_table_row(trimmed) && i + 1 < lines.len() && is_table_rule(lines[i + 1]) {
            let mut rows = vec![table_cells(trimmed)];
            i += 2;
            while i < lines.len() && is_table_row(lines[i].trim_start()) {
                rows.push(table_cells(lines[i].trim_start()));
                i += 1;
            }
            table(&rows, width, theme, &mut out);
            continue;
        }
        i += 1;
        if let Some((level, text)) = heading(trimmed) {
            if out.last().is_some_and(|l| !l.spans.is_empty()) {
                out.push(Line::default());
            }
            let mut style = theme.heading;
            if level == 1 {
                style = style.add_modifier(Modifier::UNDERLINED);
            }
            out.extend(wrap(&inline(text, style, theme), width, &[], &[]));
            continue;
        }
        if is_rule(trimmed) {
            out.push(Line::from(Span::styled("─".repeat(width), theme.border)));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('>') {
            let bar = [Span::styled("▎ ", theme.border)];
            out.extend(wrap(
                &inline(rest.trim_start(), theme.dim, theme),
                width,
                &bar,
                &bar,
            ));
            continue;
        }
        if let Some((marker, rest)) = list_item(trimmed) {
            let depth = (line.len() - trimmed.len()) / 2;
            let pad = "  ".repeat(depth.min(4));
            let (marker, rest) = match rest.strip_prefix("[ ] ") {
                Some(r) => ("☐ ".to_string(), r),
                None => match rest
                    .strip_prefix("[x] ")
                    .or_else(|| rest.strip_prefix("[X] "))
                {
                    Some(r) => ("☑ ".to_string(), r),
                    None => (marker, rest),
                },
            };
            let first = [
                Span::raw(pad.clone()),
                Span::styled(marker.clone(), theme.accent),
            ];
            let hang = [Span::raw(format!("{pad}{}", " ".repeat(width_of(&marker))))];
            out.extend(wrap(&inline(rest, theme.text, theme), width, &first, &hang));
            continue;
        }
        // A paragraph line. Leading spaces of a continuation inside a list keep a small indent.
        let indent =
            if line.len() - trimmed.len() >= 2 && out.last().is_some_and(|l| !l.spans.is_empty()) {
                "  "
            } else {
                ""
            };
        let lead = [Span::raw(indent)];
        out.extend(wrap(
            &inline(trimmed, theme.text, theme),
            width,
            &lead,
            &lead,
        ));
    }
    while out.last().is_some_and(|l| l.spans.is_empty()) {
        out.pop();
    }
    out
}

fn width_of(s: &str) -> usize {
    width(s)
}

fn fence_open(line: &str) -> Option<(String, &str)> {
    for mark in ['`', '~'] {
        let n = line.chars().take_while(|c| *c == mark).count();
        if n >= 3 {
            let lang = line[n..].trim();
            if mark == '`' && lang.contains('`') {
                return None;
            }
            return Some((
                mark.to_string().repeat(n),
                lang.split_whitespace().next().unwrap_or(""),
            ));
        }
    }
    None
}

fn fence_close(line: &str, fence: &str) -> bool {
    let t = line.trim();
    let mark = fence.chars().next().unwrap_or('`');
    t.len() >= fence.len() && t.chars().all(|c| c == mark)
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let n = line.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&n) && line[n..].starts_with(' ') {
        Some((n, line[n..].trim().trim_end_matches('#').trim_end()))
    } else {
        None
    }
}

fn is_rule(line: &str) -> bool {
    let t: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    t.len() >= 3
        && ["-", "*", "_"]
            .iter()
            .any(|m| t.chars().all(|c| m.starts_with(c)))
}

fn list_item(line: &str) -> Option<(String, &str)> {
    for m in ["- ", "* ", "+ "] {
        if let Some(rest) = line.strip_prefix(m) {
            return Some(("• ".to_string(), rest));
        }
    }
    let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
    if (1..=4).contains(&digits) {
        let rest = &line[digits..];
        if let Some(r) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some((format!("{}. ", &line[..digits]), r));
        }
    }
    None
}

fn is_table_row(line: &str) -> bool {
    line.starts_with('|') && line.matches('|').count() >= 2
}

fn is_table_rule(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('|') && t.contains('-') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

fn table_cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    let mut cells = vec![String::new()];
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                cells.last_mut().unwrap().push('|');
            }
            '|' => cells.push(String::new()),
            c => cells.last_mut().unwrap().push(c),
        }
    }
    cells.into_iter().map(|c| c.trim().to_string()).collect()
}

fn pieces_width(p: &[Piece]) -> usize {
    p.iter().map(|(t, _)| width(t)).sum()
}

fn table(rows: &[Vec<String>], width: usize, theme: &Theme, out: &mut Vec<Line<'static>>) {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return;
    }
    let bold = theme.text.add_modifier(Modifier::BOLD);
    let rendered: Vec<Vec<Vec<Piece>>> = rows
        .iter()
        .enumerate()
        .map(|(r, row)| {
            (0..cols)
                .map(|c| {
                    inline(
                        row.get(c).map(String::as_str).unwrap_or(""),
                        if r == 0 { bold } else { theme.text },
                        theme,
                    )
                })
                .collect()
        })
        .collect();
    let widths: Vec<usize> = (0..cols)
        .map(|c| {
            rendered
                .iter()
                .map(|r| pieces_width(&r[c]))
                .max()
                .unwrap_or(0)
                .max(1)
        })
        .collect();
    let total: usize = widths.iter().sum::<usize>() + 3 * (cols - 1);
    if total <= width {
        for (r, row) in rendered.iter().enumerate() {
            let mut spans = Vec::new();
            for (c, cell) in row.iter().enumerate() {
                if c > 0 {
                    spans.push(Span::styled(" │ ", theme.border));
                }
                let w = pieces_width(cell);
                spans.extend(cell.iter().map(|(t, s)| Span::styled(t.clone(), *s)));
                if c + 1 < cols {
                    spans.push(Span::raw(" ".repeat(widths[c] - w)));
                }
            }
            out.push(Line::from(spans));
            if r == 0 {
                let rule: Vec<String> = widths.iter().map(|w| "─".repeat(*w)).collect();
                out.push(Line::from(Span::styled(rule.join("─┼─"), theme.border)));
            }
        }
        return;
    }
    // Too wide: one record per row, each cell under its column's name.
    for (r, row) in rendered.iter().enumerate().skip(1) {
        if r > 1 {
            out.push(Line::default());
        }
        for (c, cell) in row.iter().enumerate() {
            if pieces_width(cell) == 0 {
                continue;
            }
            let mut pieces = rendered[0][c].clone();
            if pieces_width(&pieces) > 0 {
                pieces.push((": ".to_string(), theme.dim));
            }
            pieces.extend(cell.iter().cloned());
            out.extend(wrap(&pieces, width, &[], &[Span::raw("  ")]));
        }
    }
    if rendered.len() == 1 {
        let mut pieces = Vec::new();
        for (c, cell) in rendered[0].iter().enumerate() {
            if c > 0 {
                pieces.push((" · ".to_string(), theme.dim));
            }
            pieces.extend(cell.iter().cloned());
        }
        out.extend(wrap(&pieces, width, &[], &[]));
    }
}

fn code_block(
    code: &[&str],
    lang: &str,
    width: usize,
    theme: &Theme,
    out: &mut Vec<Line<'static>>,
) {
    if width < 10 {
        // No room for a box: the code alone, cut to the width.
        for l in code {
            for row in hard_wrap(l, width) {
                out.push(Line::from(Span::styled(row, theme.code)));
            }
        }
        return;
    }
    let inner_max = width - 4;
    let longest = code.iter().map(|l| width_of(l)).max().unwrap_or(0);
    let label = crate::text::truncate(lang, inner_max.saturating_sub(2));
    let inner = longest.max(width_of(&label) + 2).min(inner_max);
    let top = if label.is_empty() {
        format!("╭{}╮", "─".repeat(inner + 2))
    } else {
        format!(
            "╭─ {label} {}╮",
            "─".repeat(inner + 2 - 3 - width_of(&label))
        )
    };
    out.push(Line::from(Span::styled(top, theme.border)));
    for l in code {
        for row in hard_wrap(l, inner) {
            let pad = inner - width_of(&row);
            out.push(Line::from(vec![
                Span::styled("│ ", theme.border),
                Span::styled(row, theme.code),
                Span::styled(format!("{} │", " ".repeat(pad)), theme.border),
            ]));
        }
    }
    out.push(Line::from(Span::styled(
        format!("╰{}╯", "─".repeat(inner + 2)),
        theme.border,
    )));
}

/// Cuts a line into rows of at most `w` columns, keeping every character (code must not lose any).
pub fn hard_wrap(line: &str, w: usize) -> Vec<String> {
    let w = w.max(1);
    let mut rows = vec![String::new()];
    let mut used = 0;
    for (g, gw) in cells(line) {
        if used + gw > w && used > 0 {
            rows.push(String::new());
            used = 0;
        }
        rows.last_mut().unwrap().push_str(g);
        used += gw;
    }
    rows
}

/// Inline markup to styled pieces.
pub fn inline(src: &str, base: Style, theme: &Theme) -> Vec<Piece> {
    let chars: Vec<char> = src.chars().collect();
    let mut out: Vec<Piece> = Vec::new();
    let mut buf = String::new();
    let (mut bold, mut italic, mut strike) = (false, false, false);
    let style = |bold: bool, italic: bool, strike: bool| {
        let mut s = base;
        if bold {
            s = s.add_modifier(Modifier::BOLD);
        }
        if italic {
            s = s.add_modifier(Modifier::ITALIC);
        }
        if strike {
            s = s.add_modifier(Modifier::CROSSED_OUT);
        }
        s
    };
    let flush = |buf: &mut String, out: &mut Vec<Piece>, s: Style| {
        if !buf.is_empty() {
            out.push((std::mem::take(buf), s));
        }
    };
    let find = |from: usize, pat: &[char]| -> Option<usize> {
        (from..chars.len().saturating_sub(pat.len() - 1)).find(|&j| chars[j..j + pat.len()] == *pat)
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        let prev = if i > 0 { Some(chars[i - 1]) } else { None };
        match c {
            '\\' if next.is_some_and(|n| n.is_ascii_punctuation()) => {
                buf.push(next.unwrap());
                i += 2;
            }
            '`' => {
                let ticks = chars[i..].iter().take_while(|x| **x == '`').count();
                let pat = vec!['`'; ticks];
                match find(i + ticks, &pat) {
                    Some(end) => {
                        flush(&mut buf, &mut out, style(bold, italic, strike));
                        let code: String = chars[i + ticks..end].iter().collect();
                        out.push((
                            code.trim().to_string(),
                            theme.code.patch(
                                Style::new().add_modifier(base.add_modifier & Modifier::BOLD),
                            ),
                        ));
                        i = end + ticks;
                    }
                    None => {
                        buf.push('`');
                        i += 1;
                    }
                }
            }
            // Only `**` is bold. `__` stays as written: in replies it is far more often `__init__` than emphasis.
            '_' if next == Some('_') => {
                buf.push_str("__");
                i += 2;
            }
            '*' if next == Some('*') => {
                if bold || find(i + 2, &['*', '*']).is_some() {
                    flush(&mut buf, &mut out, style(bold, italic, strike));
                    bold = !bold;
                } else {
                    buf.push_str("**");
                }
                i += 2;
            }
            '*' | '_' => {
                let opens = !italic
                    && next.is_some_and(|n| !n.is_whitespace())
                    && (c == '*' || !prev.is_some_and(char::is_alphanumeric))
                    && find(i + 1, &[c])
                        .is_some_and(|j| !chars[j - 1].is_whitespace() && j > i + 1);
                let closes = italic
                    && prev.is_some_and(|p| !p.is_whitespace())
                    && (c == '*' || !next.is_some_and(char::is_alphanumeric));
                if opens || closes {
                    flush(&mut buf, &mut out, style(bold, italic, strike));
                    italic = !italic;
                } else {
                    buf.push(c);
                }
                i += 1;
            }
            '~' if next == Some('~') && (strike || find(i + 2, &['~', '~']).is_some()) => {
                flush(&mut buf, &mut out, style(bold, italic, strike));
                strike = !strike;
                i += 2;
            }
            '[' => {
                let link = find(i + 1, &[']', '('])
                    .and_then(|mid| find(mid + 2, &[')']).map(|end| (mid, end)));
                match link {
                    Some((mid, end)) if !chars[i + 1..mid].contains(&'[') => {
                        flush(&mut buf, &mut out, style(bold, italic, strike));
                        let label: String = chars[i + 1..mid].iter().collect();
                        let url: String = chars[mid + 2..end].iter().collect();
                        out.push((label.clone(), theme.link));
                        if !url.is_empty() && url != label && !url.starts_with('#') {
                            out.push((format!(" ({url})"), theme.dim));
                        }
                        i = end + 1;
                    }
                    _ => {
                        buf.push('[');
                        i += 1;
                    }
                }
            }
            c => {
                buf.push(c);
                i += 1;
            }
        }
    }
    flush(&mut buf, &mut out, style(bold, italic, strike));
    out
}

#[derive(Clone)]
struct Cell {
    g: String,
    w: usize,
    style: Style,
    space: bool,
}

/// Word-wraps styled pieces to `width` columns. `first` starts the first line and `rest` every later one (a
/// bullet and its hanging indent). A word longer than a line is cut; wide characters may break anywhere.
pub fn wrap(
    pieces: &[Piece],
    width: usize,
    first: &[Span<'static>],
    rest: &[Span<'static>],
) -> Vec<Line<'static>> {
    let width = width.max(1);
    let prefix_w = |p: &[Span<'static>]| {
        p.iter()
            .map(|s| crate::text::width(&s.content))
            .sum::<usize>()
    };
    // A prefix that leaves no room for text is dropped rather than pushing the text past the edge.
    let first: &[Span<'static>] = if prefix_w(first) + 2 > width {
        &[]
    } else {
        first
    };
    let rest: &[Span<'static>] = if prefix_w(rest) + 2 > width {
        &[]
    } else {
        rest
    };

    let all: Vec<Cell> = pieces
        .iter()
        .flat_map(|(t, s)| {
            cells(t)
                .map(|(g, w)| Cell {
                    g: g.to_string(),
                    w,
                    style: *s,
                    space: g == " ",
                })
                .collect::<Vec<_>>()
        })
        .collect();
    // Units: a run of spaces, one wide character, or a run of narrow characters.
    let mut units: Vec<&[Cell]> = Vec::new();
    let mut start = 0;
    for i in 1..=all.len() {
        let split = i == all.len()
            || all[i].space != all[start].space
            || all[i].w >= 2
            || all[start].w >= 2;
        if split {
            units.push(&all[start..i]);
            start = i;
        }
    }

    let mut lines: Vec<Vec<Cell>> = vec![Vec::new()];
    let mut used = prefix_w(first);
    let mut pending: &[Cell] = &[];
    let avail = |n: usize| {
        width
            .saturating_sub(prefix_w(if n == 1 { first } else { rest }))
            .max(1)
    };
    for unit in units {
        if unit[0].space {
            if !lines.last().unwrap().is_empty() {
                pending = unit;
            }
            continue;
        }
        let uw: usize = unit.iter().map(|c| c.w).sum();
        let pw: usize = pending.iter().map(|c| c.w).sum();
        let empty = lines.last().unwrap().is_empty();
        if !empty && used + pw + uw > width {
            lines.push(Vec::new());
            used = prefix_w(rest);
        } else if !empty {
            lines.last_mut().unwrap().extend_from_slice(pending);
            used += pw;
        }
        pending = &[];
        if uw <= avail(lines.len()) {
            lines.last_mut().unwrap().extend_from_slice(unit);
            used += uw;
        } else {
            // Longer than a whole line: cut it, a cell at a time.
            for c in unit {
                if used + c.w > width && !lines.last().unwrap().is_empty() {
                    lines.push(Vec::new());
                    used = prefix_w(rest);
                }
                lines.last_mut().unwrap().push(c.clone());
                used += c.w;
            }
        }
    }

    lines
        .into_iter()
        .enumerate()
        .map(|(n, cells)| {
            let mut spans: Vec<Span<'static>> = if n == 0 {
                first.to_vec()
            } else {
                rest.to_vec()
            };
            let mut cur: Option<(String, Style)> = None;
            for c in cells {
                match &mut cur {
                    Some((t, s)) if *s == c.style => t.push_str(&c.g),
                    _ => {
                        if let Some((t, s)) = cur.take() {
                            spans.push(Span::styled(t, s));
                        }
                        cur = Some((c.g, c.style));
                    }
                }
            }
            if let Some((t, s)) = cur {
                spans.push(Span::styled(t, s));
            }
            Line::from(spans)
        })
        .collect()
}

/// Plain text wrapped to `width` in one style (for notes and labels).
pub fn wrap_plain(text: &str, width: usize, style: Style) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for l in crate::text::clean(text).lines() {
        out.extend(wrap(&[(l.to_string(), style)], width, &[], &[]));
    }
    if out.is_empty() {
        out.push(Line::default());
    }
    out
}

/// The text of a line, without styles.
pub fn line_text(line: &Line<'_>) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeName;

    fn plain(src: &str, w: usize) -> Vec<String> {
        render(src, w, &Theme::new(ThemeName::Dark))
            .iter()
            .map(line_text)
            .collect()
    }

    fn assert_fits(src: &str) {
        // From two columns: a wide character cannot be drawn in one (the terminal clips it).
        for w in 2..60 {
            for (n, l) in plain(src, w).iter().enumerate() {
                assert!(
                    width(l) <= w,
                    "width {w}, line {n}: {l:?} is {} wide",
                    width(l)
                );
            }
        }
    }

    #[test]
    fn paragraphs_wrap_at_words() {
        assert_eq!(
            plain("the quick brown fox jumps", 10),
            vec!["the quick", "brown fox", "jumps"]
        );
        assert_eq!(
            plain("one\ntwo\n\n\nthree", 20),
            vec!["one", "two", "", "three"]
        );
        assert_eq!(
            plain("abcdefghijklmnop", 6),
            vec!["abcdef", "ghijkl", "mnop"]
        );
    }

    #[test]
    fn wide_characters_count_two_columns() {
        // Ten wide characters are twenty columns: they break anywhere, never in the middle of one.
        assert_eq!(
            plain("日本語のテキストです。", 8),
            vec!["日本語の", "テキスト", "です。"]
        );
        assert_eq!(
            plain("日本語のテキスト", 7),
            vec!["日本語", "のテキ", "スト"]
        );
        assert_eq!(plain("ok 👍👍👍 done", 6), vec!["ok 👍", "👍👍", "done"]);
        assert_fits("混合 mixed 文字列 with 👩‍👩‍👧 family and ❤️ heart, e\u{301}tude");
    }

    #[test]
    fn headings_lists_quotes_and_rules() {
        let t = Theme::new(ThemeName::Dark);
        let lines = render(
            "# Title\ntext\n## Sub\n- one\n- two words here\n  1. inner\n> quoted\n---",
            12,
            &t,
        );
        let text: Vec<String> = lines.iter().map(line_text).collect();
        assert_eq!(
            text,
            vec![
                "Title",
                "text",
                "",
                "Sub",
                "• one",
                "• two words",
                "  here",
                "  1. inner",
                "▎ quoted",
                "────────────"
            ]
        );
        assert!(lines[0].spans[0]
            .style
            .add_modifier
            .contains(Modifier::BOLD | Modifier::UNDERLINED));
        assert_eq!(
            plain("- [ ] open\n- [x] done", 20),
            vec!["☐ open", "☑ done"]
        );
        assert_eq!(plain("10) ten", 20), vec!["10. ten"]);
    }

    #[test]
    fn inline_styles() {
        let t = Theme::new(ThemeName::Dark);
        let p = inline(
            "a **bold** and `code` and *it* ~~no~~ [site](http://x.y) \\*raw\\*",
            t.text,
            &t,
        );
        let find = |s: &str| {
            p.iter()
                .find(|(x, _)| x == s)
                .map(|(_, st)| *st)
                .unwrap_or_else(|| panic!("no piece {s:?} in {p:?}"))
        };
        assert!(find("bold").add_modifier.contains(Modifier::BOLD));
        assert_eq!(find("code"), t.code);
        assert!(find("it").add_modifier.contains(Modifier::ITALIC));
        assert!(find("no").add_modifier.contains(Modifier::CROSSED_OUT));
        assert_eq!(find("site"), t.link);
        let text: String = p.iter().map(|(x, _)| x.as_str()).collect();
        assert_eq!(text, "a bold and code and it no site (http://x.y) *raw*");
    }

    #[test]
    fn stray_markers_stay_as_text() {
        let t = Theme::new(ThemeName::Dark);
        let text = |s: &str| {
            inline(s, t.text, &t)
                .iter()
                .map(|(x, _)| x.as_str())
                .collect::<String>()
        };
        assert_eq!(text("2 * 3 * 4"), "2 * 3 * 4");
        assert_eq!(
            text("snake_case_name and __init__"),
            "snake_case_name and __init__"
        );
        assert_eq!(text("an open `tick"), "an open `tick");
        assert_eq!(text("half **bold"), "half **bold");
        assert_eq!(text("a[0] = b[1]"), "a[0] = b[1]");
        assert_eq!(text("``a ` b``"), "a ` b");
    }

    #[test]
    fn code_blocks_get_a_border_and_keep_every_character() {
        let lines = plain("```rust\nfn main() {}\n    let x = 1;\n```\nafter", 30);
        assert_eq!(lines[0], "╭─ rust ─────────╮");
        assert_eq!(lines[1], "│ fn main() {}   │");
        assert_eq!(lines[2], "│     let x = 1; │");
        assert_eq!(lines[3], "╰────────────────╯");
        assert_eq!(lines[4], "after");
        // Long code is cut into rows inside the box, nothing is lost.
        let long = plain("```\nabcdefghijklmnopqrstuvwxyz\n```", 14);
        assert_eq!(
            long,
            vec![
                "╭────────────╮",
                "│ abcdefghij │",
                "│ klmnopqrst │",
                "│ uvwxyz     │",
                "╰────────────╯"
            ]
        );
        // Markup inside code is not read.
        assert!(plain("```\n**not bold** | # no\n```", 40)[1].contains("**not bold** | # no"));
    }

    #[test]
    fn an_open_fence_runs_to_the_end_while_streaming() {
        let lines = plain("text\n```python\nprint(1)", 30);
        assert_eq!(lines.len(), 4);
        assert!(lines[1].starts_with("╭─ python"));
        assert!(lines[3].starts_with('╰'));
    }

    #[test]
    fn tables_fit_or_become_records() {
        let src = "| Name | Speed |\n|---|---:|\n| System 1 | fast |\n| System 2 | slow |";
        assert_eq!(
            plain(src, 40),
            vec![
                "Name     │ Speed",
                "─────────┼──────",
                "System 1 │ fast",
                "System 2 │ slow"
            ]
        );
        assert_eq!(
            plain(src, 14),
            vec![
                "Name: System 1",
                "Speed: fast",
                "",
                "Name: System 2",
                "Speed: slow"
            ]
        );
        assert_fits(src);
        assert_fits("| 列 | 値 |\n|--|--|\n| 日本語 | 👍 |\n| a \\| b | `c` |");
    }

    #[test]
    fn nothing_overflows_at_any_width() {
        assert_fits(
            "# A long heading that must wrap somewhere\n\nSome **bold text** with `inline code` and a [link](https://example.org/a/very/long/path).\n\n\
             - first item with several words\n  - nested item\n1. numbered\n> a quote that is long enough to wrap\n\n```sh\ncargo build --release --workspace --all-targets\n```\n---\n",
        );
    }

    #[test]
    fn control_characters_never_reach_the_terminal() {
        let lines = plain("safe \x1b[2Jtext\x07", 40);
        assert_eq!(lines, vec!["safe [2Jtext"]);
    }

    #[test]
    fn empty_input_gives_no_lines() {
        assert!(plain("", 20).is_empty());
        assert!(plain("\n\n", 20).is_empty());
    }
}
