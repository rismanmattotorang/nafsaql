//! Markdown for answers and lessons: the subset the models write (headings, paragraphs, lists,
//! quotes, fenced code, tables, rules; bold, italic, inline code, links). Maths is shown as its
//! source text in a mono span. Parsing is pure and tested; rendering builds GPUI elements.

use gpui::{
    AnyElement, App, ClipboardItem, FontStyle, FontWeight, HighlightStyle, InteractiveText,
    SharedString, StyledText, Window, div, prelude::*, px,
};
use std::ops::Range;
use std::rc::Rc;

/// What a click on a link does. The default opens http(s) links in the browser.
pub type LinkFn = Rc<dyn Fn(&str, &mut Window, &mut App)>;

fn open_web(url: &str, _: &mut Window, cx: &mut App) {
    if url.starts_with("http://") || url.starts_with("https://") {
        cx.open_url(url);
    }
}

/// Inline text as an element: plain when it has no links, clickable ranges when it has.
fn inline_el(inl: &Inline, t: &Theme, id: String, on_link: &LinkFn) -> AnyElement {
    let st = styled(inl, t);
    if inl.links.is_empty() {
        return st.into_any_element();
    }
    let ranges: Vec<Range<usize>> = inl.links.iter().map(|(r, _)| r.clone()).collect();
    let urls: Vec<String> = inl.links.iter().map(|(_, u)| u.clone()).collect();
    let f = on_link.clone();
    InteractiveText::new(SharedString::from(id), st)
        .on_click(ranges, move |ix, w, cx| {
            if let Some(u) = urls.get(ix) {
                f(u, w, cx)
            }
        })
        .into_any_element()
}

use crate::theme::{Theme, alpha};

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Heading(u8, Inline),
    Para(Inline),
    List {
        ordered: bool,
        items: Vec<Inline>,
    },
    Code {
        lang: String,
        text: String,
    },
    Quote(Inline),
    Table {
        head: Vec<Inline>,
        rows: Vec<Vec<Inline>>,
    },
    Rule,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Span {
    Bold,
    Italic,
    Code,
    Link,
    Math,
}

/// Plain text plus styled ranges (byte offsets into `text`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Inline {
    pub text: String,
    pub spans: Vec<(Range<usize>, Span)>,
    pub links: Vec<(Range<usize>, String)>,
}

pub fn parse_inline(s: &str) -> Inline {
    let mut out = Inline::default();
    let b = s.as_bytes();
    let mut i = 0;
    let mut bold: Option<usize> = None;
    let mut ital: Option<usize> = None;
    while i < b.len() {
        let rest = &s[i..];
        if rest.starts_with('`')
            && let Some(end) = rest[1..].find('`')
        {
            let st = out.text.len();
            out.text.push_str(&rest[1..1 + end]);
            out.spans.push((st..out.text.len(), Span::Code));
            i += end + 2;
            continue;
        }
        if rest.starts_with('$')
            && !rest.starts_with("$$")
            && let Some(end) = rest[1..].find('$')
        {
            let inner = &rest[1..1 + end];
            if !inner.is_empty()
                && !inner.starts_with(' ')
                && !inner
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
            {
                let st = out.text.len();
                out.text.push_str(&math_text(inner));
                out.spans.push((st..out.text.len(), Span::Math));
                i += end + 2;
                continue;
            }
        }
        if rest.starts_with("**") || rest.starts_with("__") {
            match bold.take() {
                Some(st) => out.spans.push((st..out.text.len(), Span::Bold)),
                None => bold = Some(out.text.len()),
            }
            i += 2;
            continue;
        }
        if (rest.starts_with('*') || rest.starts_with('_'))
            && (ital.is_some() || rest[1..].starts_with(|c: char| !c.is_whitespace()))
            && !(rest.starts_with('_') && i > 0 && b[i - 1].is_ascii_alphanumeric())
        {
            match ital.take() {
                Some(st) => out.spans.push((st..out.text.len(), Span::Italic)),
                None => ital = Some(out.text.len()),
            }
            i += 1;
            continue;
        }
        if rest.starts_with('[')
            && let Some(close) = rest.find("](")
            && let Some(end) = rest[close + 2..].find(')')
        {
            let label = &rest[1..close];
            let url = &rest[close + 2..close + 2 + end];
            let st = out.text.len();
            out.text.push_str(label);
            out.spans.push((st..out.text.len(), Span::Link));
            out.links.push((st..out.text.len(), url.to_string()));
            i += close + 3 + end;
            continue;
        }
        let ch = rest.chars().next().unwrap();
        out.text.push(ch);
        i += ch.len_utf8();
    }
    // Unclosed markers are kept as text was already consumed; drop their open state.
    out.spans.retain(|(r, _)| r.start < r.end);
    out
}

/// A few TeX commands as Unicode, so `$\alpha^2$` reads as α².
fn math_text(s: &str) -> String {
    let mut t = s.to_string();
    for (a, b) in [
        ("\\alpha", "α"),
        ("\\beta", "β"),
        ("\\gamma", "γ"),
        ("\\delta", "δ"),
        ("\\epsilon", "ε"),
        ("\\theta", "θ"),
        ("\\lambda", "λ"),
        ("\\mu", "μ"),
        ("\\pi", "π"),
        ("\\sigma", "σ"),
        ("\\tau", "τ"),
        ("\\phi", "φ"),
        ("\\Delta", "Δ"),
        ("\\sum", "Σ"),
        ("\\prod", "Π"),
        ("\\infty", "∞"),
        ("\\approx", "≈"),
        ("\\le", "≤"),
        ("\\ge", "≥"),
        ("\\neq", "≠"),
        ("\\times", "×"),
        ("\\cdot", "·"),
        ("\\to", "→"),
        ("\\rightarrow", "→"),
        ("\\sqrt", "√"),
        ("\\in", "∈"),
        ("\\log", "log"),
        ("\\exp", "exp"),
        ("\\max", "max"),
        ("\\min", "min"),
        ("\\frac", ""),
        ("\\left", ""),
        ("\\right", ""),
        ("^2", "²"),
        ("^3", "³"),
        ("_1", "₁"),
        ("_2", "₂"),
        ("\\,", " "),
        ("{", ""),
        ("}", ""),
    ] {
        t = t.replace(a, b);
    }
    t
}

fn table_cells(line: &str) -> Vec<String> {
    let l = line.trim().trim_start_matches('|').trim_end_matches('|');
    l.split('|').map(|c| c.trim().to_string()).collect()
}

pub fn parse(md: &str) -> Vec<Block> {
    let lines: Vec<&str> = md.lines().collect();
    let mut out = vec![];
    let mut i = 0;
    let mut para: Vec<&str> = vec![];
    let flush = |para: &mut Vec<&str>, out: &mut Vec<Block>| {
        if !para.is_empty() {
            out.push(Block::Para(parse_inline(&para.join(" "))));
            para.clear();
        }
    };
    while i < lines.len() {
        let line = lines[i];
        let t = line.trim_start();
        if let Some(fence) = ["```", "~~~"].into_iter().find(|f| t.starts_with(f)) {
            flush(&mut para, &mut out);
            let lang = t[3..].trim().to_string();
            let mut body = vec![];
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with(fence) {
                body.push(lines[i]);
                i += 1;
            }
            out.push(Block::Code {
                lang,
                text: body.join("\n"),
            });
            i += 1;
            continue;
        }
        if t.starts_with("$$") {
            flush(&mut para, &mut out);
            let mut body = vec![t.trim_start_matches("$$").to_string()];
            if !(t.len() > 2 && t.trim_end().ends_with("$$")) {
                i += 1;
                while i < lines.len() && !lines[i].contains("$$") {
                    body.push(lines[i].to_string());
                    i += 1;
                }
                if i < lines.len() {
                    body.push(lines[i].replace("$$", ""));
                }
            }
            let tex = body.join(" ").replace("$$", "");
            out.push(Block::Para(Inline {
                text: math_text(tex.trim()),
                spans: vec![(0..math_text(tex.trim()).len(), Span::Math)],
                links: vec![],
            }));
            i += 1;
            continue;
        }
        if t.is_empty() {
            flush(&mut para, &mut out);
            i += 1;
            continue;
        }
        if let Some(h) = t.strip_prefix('#') {
            let level = 1 + h.chars().take_while(|c| *c == '#').count();
            if h.trim_start_matches('#').starts_with(' ') && level <= 6 {
                flush(&mut para, &mut out);
                out.push(Block::Heading(
                    level as u8,
                    parse_inline(h.trim_start_matches('#').trim()),
                ));
                i += 1;
                continue;
            }
        }
        if t == "---" || t == "***" || t == "___" {
            flush(&mut para, &mut out);
            out.push(Block::Rule);
            i += 1;
            continue;
        }
        if t.starts_with('|')
            && i + 1 < lines.len()
            && lines[i + 1].trim_start().starts_with('|')
            && lines[i + 1].contains("--")
        {
            flush(&mut para, &mut out);
            let head = table_cells(t).iter().map(|c| parse_inline(c)).collect();
            i += 2;
            let mut rows = vec![];
            while i < lines.len() && lines[i].trim_start().starts_with('|') {
                rows.push(
                    table_cells(lines[i])
                        .iter()
                        .map(|c| parse_inline(c))
                        .collect(),
                );
                i += 1;
            }
            out.push(Block::Table { head, rows });
            continue;
        }
        if let Some(q) = t.strip_prefix('>') {
            flush(&mut para, &mut out);
            let mut body = vec![q.trim().to_string()];
            i += 1;
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                body.push(lines[i].trim_start()[1..].trim().to_string());
                i += 1;
            }
            out.push(Block::Quote(parse_inline(&body.join(" "))));
            continue;
        }
        let bullet = |s: &str| -> Option<(bool, String)> {
            if let Some(r) = s
                .strip_prefix("- ")
                .or_else(|| s.strip_prefix("* "))
                .or_else(|| s.strip_prefix("+ "))
            {
                return Some((false, r.to_string()));
            }
            let d = s.chars().take_while(|c| c.is_ascii_digit()).count();
            if d > 0 && d < 4 && (s[d..].starts_with(". ") || s[d..].starts_with(") ")) {
                return Some((true, s[d + 2..].to_string()));
            }
            None
        };
        if let Some((ordered, first)) = bullet(t) {
            flush(&mut para, &mut out);
            let mut items = vec![first];
            i += 1;
            while i < lines.len() {
                let l = lines[i];
                let lt = l.trim_start();
                if let Some((o, txt)) = bullet(lt) {
                    if o == ordered || l.len() - lt.len() >= 2 {
                        items.push(if l.len() - lt.len() >= 2 {
                            format!("  {txt}")
                        } else {
                            txt
                        });
                        i += 1;
                        continue;
                    }
                    break;
                }
                if !lt.is_empty() && l.starts_with("  ") {
                    let last = items.last_mut().unwrap();
                    last.push(' ');
                    last.push_str(lt);
                    i += 1;
                    continue;
                }
                break;
            }
            out.push(Block::List {
                ordered,
                items: items.iter().map(|s| parse_inline(s)).collect(),
            });
            continue;
        }
        para.push(t);
        i += 1;
    }
    flush(&mut para, &mut out);
    out
}

pub fn mono_family() -> SharedString {
    if cfg!(target_os = "windows") {
        "Consolas".into()
    } else {
        "Menlo".into()
    }
}

fn styled(inl: &Inline, t: &Theme) -> StyledText {
    let hl: Vec<(Range<usize>, HighlightStyle)> = inl
        .spans
        .iter()
        .filter(|(r, _)| {
            r.end <= inl.text.len()
                && inl.text.is_char_boundary(r.start)
                && inl.text.is_char_boundary(r.end)
        })
        .map(|(r, s)| {
            let st = match s {
                Span::Bold => HighlightStyle {
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..Default::default()
                },
                Span::Italic => HighlightStyle {
                    font_style: Some(FontStyle::Italic),
                    ..Default::default()
                },
                Span::Code | Span::Math => HighlightStyle {
                    background_color: Some(alpha(t.muted, 0.15)),
                    color: Some(if matches!(s, Span::Math) {
                        t.slow.into()
                    } else {
                        t.text.into()
                    }),
                    ..Default::default()
                },
                Span::Link => HighlightStyle {
                    color: Some(t.accent.into()),
                    underline: Some(gpui::UnderlineStyle {
                        thickness: px(1.),
                        color: Some(t.accent.into()),
                        wavy: false,
                    }),
                    ..Default::default()
                },
            };
            (r.clone(), st)
        })
        .collect();
    let mut sorted = hl;
    sorted.sort_by_key(|(r, _)| r.start);
    // Highlights must not overlap: keep the first of overlapping ranges.
    let mut clean: Vec<(Range<usize>, HighlightStyle)> = vec![];
    for (r, s) in sorted {
        if clean.last().is_none_or(|(p, _)| p.end <= r.start) {
            clean.push((r, s));
        }
    }
    StyledText::new(SharedString::from(inl.text.clone())).with_highlights(clean)
}

/// Render Markdown blocks. `id` keeps element ids unique when several answers are on screen.
pub fn render(md: &str, id: &str, t: &Theme, cx: &App) -> AnyElement {
    render_with(md, id, t, cx, Rc::new(open_web))
}

/// As `render`, with a handler for link clicks (Learn uses it for glossary and lesson links).
pub fn render_with(md: &str, id: &str, t: &Theme, _cx: &App, on_link: LinkFn) -> AnyElement {
    let blocks = parse(md);
    let mut col = div().flex().flex_col().gap_2().w_full();
    for (bi, b) in blocks.into_iter().enumerate() {
        let el: AnyElement = match b {
            Block::Heading(l, inl) => div()
                .pt(px(if bi == 0 { 0. } else { 6. }))
                .text_size(px(match l {
                    1 => 20.,
                    2 => 17.5,
                    3 => 15.5,
                    _ => 14.5,
                }))
                .font_weight(FontWeight::SEMIBOLD)
                .child(inline_el(&inl, t, format!("{id}-h{bi}"), &on_link))
                .into_any_element(),
            Block::Para(inl) => div()
                .child(inline_el(&inl, t, format!("{id}-p{bi}"), &on_link))
                .into_any_element(),
            Block::Quote(inl) => div()
                .border_l_2()
                .border_color(t.border)
                .pl_3()
                .text_color(t.muted)
                .child(inline_el(&inl, t, format!("{id}-q{bi}"), &on_link))
                .into_any_element(),
            Block::Rule => div().h(px(1.)).w_full().bg(t.border).into_any_element(),
            Block::List { ordered, items } => div()
                .flex()
                .flex_col()
                .gap_1()
                .children(items.iter().enumerate().map(|(n, it)| {
                    let nested = it.text.starts_with("  ");
                    let mark = if ordered {
                        format!("{}.", n + 1)
                    } else if nested {
                        "◦".into()
                    } else {
                        "•".into()
                    };
                    let mut inl = it.clone();
                    if nested {
                        let d = inl.text.len() - inl.text.trim_start().len();
                        inl.text = inl.text[d..].to_string();
                        for s in inl.spans.iter_mut() {
                            s.0 = s.0.start.saturating_sub(d)..s.0.end.saturating_sub(d);
                        }
                    }
                    div()
                        .flex()
                        .gap_2()
                        .pl(px(if nested { 22. } else { 4. }))
                        .child(div().min_w(px(16.)).text_color(t.muted).child(mark))
                        .child(div().flex_1().min_w_0().child(inline_el(
                            &inl,
                            t,
                            format!("{id}-l{bi}-{n}"),
                            &on_link,
                        )))
                }))
                .into_any_element(),
            Block::Code { lang, text } => {
                let copy = text.clone();
                div()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface2)
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .px_3()
                            .py_1()
                            .border_b_1()
                            .border_color(t.border)
                            .text_xs()
                            .text_color(t.muted)
                            .child(if lang.is_empty() {
                                "code".to_string()
                            } else {
                                lang
                            })
                            .child(
                                crate::ui::reach(
                                    div().id(SharedString::from(format!("{id}-copy-{bi}"))),
                                    "Copy this code",
                                    t,
                                )
                                .cursor_pointer()
                                .px_2()
                                .rounded(px(6.))
                                .hover(|s| s.bg(t.surface3))
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                    // Say that it worked: nothing else on screen changes.
                                    crate::ui::toast(cx, "Code copied");
                                })
                                .child("Copy"),
                            ),
                    )
                    .child(
                        div()
                            .p_3()
                            .font_family(mono_family())
                            .text_size(px(12.5))
                            .child(text),
                    )
                    .into_any_element()
            }
            Block::Table { head, rows } => {
                let ncol = head.len().max(1);
                let cell = |inl: &Inline, bold: bool| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .min_w(px(60.))
                        .px_2()
                        .py_1()
                        .when(bold, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child(styled(inl, t))
                };
                // A table with many columns keeps a readable column width and scrolls sideways, instead of
                // squeezing every cell to a few letters a line.
                let wide = ncol > 5;
                let table = div()
                    .when(wide, |d| d.min_w(px(ncol as f32 * 130.)))
                    .child(
                        div()
                            .flex()
                            .bg(t.surface2)
                            .children(head.iter().map(|h| cell(h, true))),
                    )
                    .children(rows.iter().map(|r| {
                        div().flex().border_t_1().border_color(t.border).children(
                            (0..ncol).map(|c| cell(r.get(c).unwrap_or(&Inline::default()), false)),
                        )
                    }));
                div()
                    .id(SharedString::from(format!("{id}-table-{bi}")))
                    .border_1()
                    .border_color(t.border)
                    .rounded(px(8.))
                    .overflow_hidden()
                    .when(wide, |d| d.overflow_x_scroll())
                    .text_size(px(13.))
                    .child(table)
                    .into_any_element()
            }
        };
        col = col.child(el);
    }
    col.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_recognised() {
        let md = "# Title\n\nSome **bold** and *it* text\nwraps here.\n\n- one\n- two\n  - nested\n\n1. first\n2. second\n\n```rust\nfn x() {}\n```\n\n> quoted\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---";
        let b = parse(md);
        assert!(matches!(&b[0], Block::Heading(1, i) if i.text == "Title"));
        match &b[1] {
            Block::Para(i) => {
                assert_eq!(i.text, "Some bold and it text wraps here.");
                assert_eq!(i.spans[0], (5..9, Span::Bold));
                assert_eq!(i.spans[1], (14..16, Span::Italic));
            }
            x => panic!("{x:?}"),
        }
        assert!(matches!(&b[2], Block::List { ordered: false, items } if items.len() == 3));
        assert!(matches!(&b[3], Block::List { ordered: true, items } if items.len() == 2));
        assert!(
            matches!(&b[4], Block::Code { lang, text } if lang == "rust" && text == "fn x() {}")
        );
        assert!(matches!(&b[5], Block::Quote(i) if i.text == "quoted"));
        assert!(
            matches!(&b[6], Block::Table { head, rows } if head.len() == 2 && rows[0][1].text == "2")
        );
        assert_eq!(b[7], Block::Rule);
    }

    #[test]
    fn inline_code_links_and_maths() {
        let i = parse_inline("use `x_y` see [docs](https://a.b) and $\\alpha^2$ costs $5");
        assert_eq!(i.text, "use x_y see docs and α² costs $5");
        assert!(i.spans.contains(&(4..7, Span::Code)));
        assert_eq!(i.links[0].1, "https://a.b");
        assert!(i.spans.iter().any(|(_, s)| *s == Span::Math));
        // snake_case words are not italics
        assert!(parse_inline("a snake_case_name here").spans.is_empty());
    }

    #[test]
    fn a_streaming_answer_with_an_open_fence_still_parses() {
        let b = parse("Here:\n```py\nprint(1)");
        assert!(matches!(&b[1], Block::Code { text, .. } if text == "print(1)"));
    }
}
