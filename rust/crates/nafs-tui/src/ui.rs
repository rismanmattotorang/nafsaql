//! Drawing. Every screen is drawn from the [`App`] alone, through ratatui, so a test can draw into a
//! `TestBackend` and read the cells back.

use crate::app::{Answer, AnswerState, App, Conn, Mode, NoticeKind, Overlay, Turn, View, Who};
use crate::commands::COMMANDS;
use crate::markdown::{self, wrap, wrap_plain};
use crate::text::{fit, one_line, seconds, truncate, width};
use crate::theme::Theme;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use ratatui::Frame;

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// The smallest window the screens are laid out for.
pub const MIN_WIDTH: u16 = 24;
pub const MIN_HEIGHT: u16 = 8;

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    f.render_widget(Clear, area);
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        let msg = wrap_plain(
            "The window is too small. Make it larger to use Nafs-Aql.",
            area.width.max(1) as usize,
            app.theme.warn,
        );
        f.render_widget(Paragraph::new(msg), area);
        return;
    }
    let header = Rect::new(area.x, area.y, area.width, 1);
    let status = Rect::new(area.x, area.y + area.height - 1, area.width, 1);
    let body = Rect::new(area.x, area.y + 1, area.width, area.height - 2);
    draw_header(f, header, app);
    draw_status(f, status, app);
    match app.view {
        View::Chat => draw_chat(f, body, app),
        View::Chats => draw_chats(f, body, app),
        View::Knowledge => draw_knowledge(f, body, app),
        View::Memory => draw_memory(f, body, app),
        View::Files => draw_files(f, body, app),
        View::Status => draw_status_view(f, body, app),
        View::Models => draw_models(f, body, app),
    }
    match app.overlay.clone() {
        Some(Overlay::Help { scroll }) => {
            let shown = draw_help(f, area, app, scroll);
            if let Some(Overlay::Help { scroll }) = &mut app.overlay {
                *scroll = shown;
            }
        }
        Some(Overlay::Confirm {
            question,
            detail,
            verb,
            ..
        }) => draw_confirm(f, area, app, &question, &detail, &verb),
        Some(Overlay::Input { title, input, .. }) => draw_input(f, area, app, &title, &input),
        None => {}
    }
}

fn para(f: &mut Frame, rect: Rect, lines: Vec<Line<'static>>) {
    if rect.width > 0 && rect.height > 0 {
        f.render_widget(Paragraph::new(lines), rect);
    }
}

/// A full-width line: `left`, a gap, `right`. The right part is dropped first, then the left is cut.
fn spread(
    left: Vec<Span<'static>>,
    right: Vec<Span<'static>>,
    w: usize,
    fill: Style,
) -> Line<'static> {
    let lw: usize = left.iter().map(|s| width(&s.content)).sum();
    let rw: usize = right.iter().map(|s| width(&s.content)).sum();
    let mut spans = Vec::new();
    if lw + rw < w {
        spans.extend(left);
        spans.push(Span::styled(" ".repeat(w - lw - rw), fill));
        spans.extend(right);
    } else {
        let mut used = 0;
        for s in left {
            let room = w.saturating_sub(used);
            if room == 0 {
                break;
            }
            let t = truncate(&s.content, room);
            used += width(&t);
            spans.push(Span::styled(t, s.style));
        }
        spans.push(Span::styled(" ".repeat(w.saturating_sub(used)), fill));
    }
    Line::from(spans)
}

/// The line as a highlighted row exactly `w` wide.
fn selected_row(line: Line<'static>, w: usize, style: Style, mark: bool) -> Line<'static> {
    let mut used = 0;
    let mut spans = Vec::new();
    for (i, mut s) in line.spans.into_iter().enumerate() {
        // A bar in the first column marks the row where reverse video or a background cannot (plain text, some
        // terminals), when the row starts with a space to put it in.
        if i == 0 && mark && s.content.starts_with(' ') {
            s.content = format!("▌{}", &s.content[1..]).into();
        }
        let room = w.saturating_sub(used);
        if room == 0 {
            break;
        }
        let t = truncate(&s.content, room);
        used += width(&t);
        spans.push(Span::styled(t, s.style.patch(style)));
    }
    spans.push(Span::styled(" ".repeat(w.saturating_sub(used)), style));
    Line::from(spans)
}

// ---------------------------------------------------------------------------------------------- header and status

fn view_name(v: View) -> &'static str {
    match v {
        View::Chat => "Chat",
        View::Chats => "Chats",
        View::Knowledge => "Knowledge",
        View::Memory => "Memory",
        View::Files => "Files",
        View::Status => "Status",
        View::Models => "Models",
    }
}

fn draw_header(f: &mut Frame, rect: Rect, app: &App) {
    let t = &app.theme;
    let bar = t.bar;
    let title = match app.view {
        View::Chat if app.chat_title.is_empty() => "New chat".to_string(),
        View::Chat => one_line(&app.chat_title),
        v => view_name(v).to_string(),
    };
    let left = vec![
        Span::styled(" Nafs-Aql ", bar.add_modifier(Modifier::BOLD)),
        Span::styled("│ ", bar),
        Span::styled(title, bar),
    ];
    let mut right = Vec::new();
    if let Some((_, name)) = &app.kb {
        right.push(Span::styled(
            format!("knowledge: {} ", truncate(name, 24)),
            bar,
        ));
    }
    f.render_widget(
        Paragraph::new(spread(left, right, rect.width as usize, bar)),
        rect,
    );
}

fn short_model(name: &str) -> String {
    truncate(name.rsplit('/').next().unwrap_or(name), 28)
}

fn draw_status(f: &mut Frame, rect: Rect, app: &App) {
    let t = &app.theme;
    let bar = t.bar;
    let on = |mut s: Style| {
        s.bg = None;
        bar.patch(s)
    };
    let host = app
        .base_url
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .to_string();
    let mut left: Vec<Span<'static>> = Vec::new();
    match app.conn {
        Conn::Connecting => left.push(Span::styled(format!(" ◌ connecting to {host}"), bar)),
        Conn::Offline => left.push(Span::styled(
            format!(" ○ gateway not reachable at {host} · retrying"),
            on(t.err),
        )),
        Conn::Unauthorized => left.push(Span::styled(
            " ○ access token needed (set NAFS_TOKEN)",
            on(t.err),
        )),
        Conn::Online => {
            left.push(Span::styled(" ● online", on(t.ok)));
            if let Some(sys) = &app.system {
                left.push(Span::styled(
                    format!(" · engine {}", sys.engine_label()),
                    bar,
                ));
                for (label, role) in [("S1", sys.system1()), ("S2", sys.system2())] {
                    match role {
                        Some(r) if r.ok => {
                            left.push(Span::styled(format!(" · {label} ●"), on(t.ok)))
                        }
                        Some(_) => left.push(Span::styled(format!(" · {label} ○ down"), on(t.err))),
                        None => {}
                    }
                }
                left.push(Span::styled(format!(" · load {}", sys.inflight), bar));
                if let Some(m) = sys.system1().filter(|r| !r.model.is_empty()) {
                    left.push(Span::styled(format!(" · {}", short_model(&m.model)), bar));
                }
            }
        }
    }
    let mut right = Vec::new();
    if app.mode != Mode::Auto {
        right.push(Span::styled(format!("mode {} · ", app.mode.as_str()), bar));
    }
    right.push(Span::styled("? help ", bar));
    f.render_widget(
        Paragraph::new(spread(left, right, rect.width as usize, bar)),
        rect,
    );
}

// ---------------------------------------------------------------------------------------------- chat

fn who_label(who: Who, theme: &Theme) -> Span<'static> {
    match who {
        Who::System1 => Span::styled("● System 1 · quick", theme.s1),
        Who::System2 => Span::styled("◆ System 2 · thorough", theme.s2),
        Who::Reused => Span::styled("↻ Reused method", theme.s1),
    }
}

/// How sure the answer is, in the words the Web app uses.
pub fn assurance_label(assurance: &str, theme: &Theme) -> Span<'static> {
    match assurance {
        "verified" => Span::styled("✓ Checked", theme.ok),
        "consensus" => Span::styled("≈ Cross-checked", theme.warn),
        "abstained" => Span::styled("! Not sure", theme.err),
        _ => Span::styled("· Not checked", theme.dim),
    }
}

fn indent(lines: Vec<Line<'static>>, by: &'static str) -> impl Iterator<Item = Line<'static>> {
    lines.into_iter().map(move |mut l| {
        l.spans.insert(0, Span::raw(by));
        l
    })
}

fn answer_lines(
    a: &Answer,
    w: usize,
    app_now: std::time::Duration,
    frame: u64,
    details: bool,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let inner = w.saturating_sub(2).max(1);
    let dim = theme.dim;
    let mut out = Vec::new();
    let who = a.who();
    let mut head = vec![who_label(who, theme)];
    if a.live() {
        let spin = SPINNER[(frame as usize) % SPINNER.len()];
        let doing = match (
            &a.state,
            a.phase
                .as_ref()
                .map(|p| p.1.as_str())
                .filter(|l| !l.is_empty()),
        ) {
            (_, Some(label)) => one_line(label),
            (AnswerState::Waiting, None) => "waiting for the first words".into(),
            _ if who == Who::System2 && a.slow.is_empty() => "thinking".into(),
            _ => "writing".into(),
        };
        let mut tail = format!("  {spin} {doing} · {}", seconds(a.elapsed_ms(app_now)));
        if let Some(r) = a.tokens_per_s(app_now) {
            tail.push_str(&format!(" · {r:.1} tok/s"));
        }
        head.push(Span::styled(tail, dim));
    }
    out.push(spread(head, vec![], w, Style::new()));

    if a.escalated && (a.live() || details) && !a.fast.is_empty() {
        let note = if a.live() {
            "↑ The quick draft was set aside; System 2 is working on a fuller answer."
        } else {
            "↑ System 2 replaced the quick draft."
        };
        out.extend(indent(
            wrap_plain(note, inner, theme.s2.remove_modifier(Modifier::BOLD)),
            "  ",
        ));
    }
    // While System 2 thinks and has not started the answer, the last lines of its thinking show that it is alive.
    if a.live() && who == Who::System2 && a.slow.is_empty() && !a.reasoning.is_empty() {
        let thought = wrap_plain(a.reasoning.trim_end(), inner.saturating_sub(2).max(1), dim);
        let from = thought.len().saturating_sub(3);
        for mut l in thought.into_iter().skip(from) {
            l.spans.insert(0, Span::styled("  ┊ ", theme.border));
            out.push(l);
        }
    }

    let text = a.text();
    if !text.trim().is_empty() {
        out.extend(indent(markdown::render(text, inner, theme), "  "));
    }

    match &a.state {
        AnswerState::Waiting | AnswerState::Writing => {}
        AnswerState::Done => {
            let mut foot: Vec<(String, Style)> = Vec::new();
            let sep = |f: &mut Vec<(String, Style)>| f.push((" · ".into(), dim));
            if let Some(r) = &a.reply {
                let badge = assurance_label(&r.assurance, theme);
                foot.push((badge.content.into_owned(), badge.style));
                if r.wall_ms > 0 {
                    sep(&mut foot);
                    foot.push((seconds(r.wall_ms), dim));
                }
                if r.completion_tokens > 0 {
                    sep(&mut foot);
                    foot.push((format!("{} tokens", r.completion_tokens), dim));
                }
                if let Some(rate) = r.tokens_per_s() {
                    sep(&mut foot);
                    foot.push((format!("{rate:.1} tok/s"), dim));
                }
                if let Some(c) = r.verifier.as_ref().filter(|c| c.exact && !c.passed) {
                    sep(&mut foot);
                    foot.push((format!("check “{}” failed", c.verifier), theme.warn));
                }
            } else if a.finished.is_some_and(|f| f > a.started) {
                foot.push((seconds(a.elapsed_ms(app_now)), dim));
            }
            if !foot.is_empty() {
                out.extend(wrap(&foot, inner, &[Span::raw("  ")], &[Span::raw("  ")]));
            }
            if let Some(r) = &a.reply {
                if let Some(n) = &r.uncertainty_notice {
                    out.extend(indent(
                        wrap_plain(&format!("! {}", one_line(n)), inner, theme.warn),
                        "  ",
                    ));
                }
                if r.degraded && a.degraded.is_none() {
                    out.extend(indent(wrap_plain("! Answered with reduced service: part of the platform was not available.", inner, theme.warn), "  "));
                }
                if !r.sources.is_empty() {
                    let shown: Vec<String> = r
                        .sources
                        .iter()
                        .take(4)
                        .enumerate()
                        .map(|(i, s)| format!("[{}] {}", i + 1, truncate(s, 40)))
                        .collect();
                    let more = if r.sources.len() > 4 {
                        format!(" and {} more", r.sources.len() - 4)
                    } else {
                        String::new()
                    };
                    out.extend(indent(
                        wrap_plain(&format!("Sources: {}{more}", shown.join("  ")), inner, dim),
                        "  ",
                    ));
                }
            }
        }
        AnswerState::Stopped => {
            out.extend(indent(
                wrap_plain(
                    &format!(
                        "■ Stopped after {}. Ctrl-R asks again.",
                        seconds(a.elapsed_ms(app_now))
                    ),
                    inner,
                    dim,
                ),
                "  ",
            ));
        }
        AnswerState::Failed(msg) => {
            out.extend(indent(
                wrap_plain(&format!("✗ {msg}"), inner, theme.err),
                "  ",
            ));
            if !msg.contains("Ctrl-R") {
                out.extend(indent(wrap_plain("Ctrl-R asks again.", inner, dim), "  "));
            }
        }
    }
    if let Some(d) = &a.degraded {
        out.extend(indent(
            wrap_plain(
                &format!("! Reduced service: {}", one_line(d)),
                inner,
                theme.warn,
            ),
            "  ",
        ));
    }
    if details {
        for s in &a.steps {
            out.extend(indent(wrap_plain(&format!("· {s}"), inner, dim), "  "));
        }
        if let Some(e) = a.escalation.as_ref().filter(|e| !e.is_empty()) {
            out.extend(indent(
                wrap_plain(&format!("· Why System 2: {}", one_line(e)), inner, dim),
                "  ",
            ));
        }
        if let Some(r) = &a.reply {
            if r.reasoning_tokens > 0 || r.prompt_tokens > 0 {
                out.extend(indent(
                    wrap_plain(
                        &format!(
                            "· Read {} tokens, thought for {} tokens, kind of question: {}.",
                            r.prompt_tokens,
                            r.reasoning_tokens,
                            if r.domain.is_empty() {
                                "other"
                            } else {
                                &r.domain
                            }
                        ),
                        inner,
                        dim,
                    ),
                    "  ",
                ));
            }
        }
    }
    out
}

fn welcome(app: &App, w: usize) -> Vec<Line<'static>> {
    let t = &app.theme;
    let mut out = vec![
        Line::default(),
        Line::from(Span::styled("  Nafs-Aql", t.heading)),
    ];
    let mut say = |text: &str, style: Style| {
        out.extend(indent(
            wrap_plain(text, w.saturating_sub(4).max(1), style),
            "  ",
        ));
    };
    say("Two models answer here. System 1 is quick and answers first. When a question is hard, System 2 takes over, thinks longer and checks its answer.", t.text);
    say("", t.text);
    match app.conn {
        Conn::Offline => {
            say(
                &format!("The gateway at {} is not answering.", app.base_url),
                t.err,
            );
            say("Start the gateway, or run nafs --url <address> to use another one. This screen reconnects by itself.", t.dim);
        }
        Conn::Unauthorized => {
            say("The gateway needs an access token.", t.err);
            say(
                "Set NAFS_TOKEN (or pass --token) and start nafs again.",
                t.dim,
            );
        }
        Conn::Connecting => say("Connecting to the gateway…", t.dim),
        Conn::Online => {
            if app.engine_down() {
                say(
                    "A model server is not running, so answers may fail. /status shows which one.",
                    t.warn,
                );
            }
            say("Type a question and press Enter.", t.dim);
            say(
                "Alt+Enter starts a new line · / lists the commands · ? shows the keys",
                t.dim,
            );
        }
    }
    out
}

/// The whole conversation as lines `w` wide.
pub fn transcript(app: &mut App, w: usize) -> Vec<Line<'static>> {
    if app.turns.is_empty() {
        return welcome(app, w);
    }
    let theme = app.theme;
    let (now, frame, details) = (app.now(), app.frame, app.details);
    let mut out: Vec<Line<'static>> = Vec::new();
    for turn in &mut app.turns {
        if !out.is_empty() {
            out.push(Line::default());
        }
        match turn {
            Turn::User(text) => {
                let first = [Span::styled("› ", theme.user)];
                let rest = [Span::raw("  ")];
                for (i, l) in crate::text::clean(text).lines().enumerate() {
                    out.extend(wrap(
                        &[(l.to_string(), theme.user)],
                        w,
                        if i == 0 { &first } else { &rest },
                        &rest,
                    ));
                }
            }
            Turn::Note(text) => out.extend(wrap_plain(text, w, theme.dim)),
            Turn::Assistant(a) => {
                let key = (w as u16, details);
                match &a.cache {
                    Some((cw, cd, lines)) if (*cw, *cd) == key && !a.live() => {
                        out.extend(lines.iter().cloned())
                    }
                    _ => {
                        let lines = answer_lines(a, w, now, frame, details, &theme);
                        if !a.live() {
                            a.cache = Some((key.0, key.1, lines.clone()));
                        }
                        out.extend(lines);
                    }
                }
            }
        }
    }
    out
}

fn draw_chat(f: &mut Frame, body: Rect, app: &mut App) {
    let t = app.theme;
    let w = body.width as usize;
    // Composer: a rule with hints, then the text. It grows with what is typed, up to a third of the window.
    let text_w = w.saturating_sub(3).max(2);
    let (rows, cursor) = app.composer.layout(text_w);
    let max_rows = (body.height as usize / 3).clamp(1, 8);
    let shown = rows.len().min(max_rows);
    let comp_h = shown as u16 + 1;
    let tr = Rect::new(
        body.x,
        body.y,
        body.width,
        body.height.saturating_sub(comp_h),
    );
    let rule = Rect::new(body.x, tr.y + tr.height, body.width, 1);
    let comp = Rect::new(body.x, rule.y + 1, body.width, shown as u16);

    // Transcript, pinned to its end unless scrolled.
    let lines = transcript(app, w);
    let h = tr.height as usize;
    app.page = h.max(1);
    app.max_scroll = lines.len().saturating_sub(h);
    app.scroll = app.scroll.min(app.max_scroll);
    let start = lines.len().saturating_sub(h + app.scroll);
    let visible: Vec<Line<'static>> = lines.into_iter().skip(start).take(h).collect();
    para(f, tr, visible);

    // The rule: a notice or the hints on the left, the scroll position on the right.
    let label: Span<'static> = if let Some(n) = &app.notice {
        let style = match n.kind {
            NoticeKind::Info => t.accent,
            NoticeKind::Good => t.ok,
            NoticeKind::Bad => t.err,
        };
        Span::styled(n.text.clone(), style)
    } else if app.scroll > 0 {
        Span::styled(
            format!("↓ {} more lines · PgDn, or Esc for the newest", app.scroll),
            t.accent,
        )
    } else if app.is_streaming() {
        Span::styled("Esc stops the answer", t.dim)
    } else if app.engine_down() {
        Span::styled("A model server is down · /status", t.warn)
    } else {
        Span::styled("Enter send · Alt+Enter new line · / commands", t.dim)
    };
    let label = Span::styled(truncate(&label.content, w.saturating_sub(5)), label.style);
    let used = 4 + width(&label.content);
    let rule_line = Line::from(vec![
        Span::styled("── ", t.border),
        label,
        Span::styled(format!(" {}", "─".repeat(w.saturating_sub(used))), t.border),
    ]);
    para(f, rule, vec![rule_line]);

    // The text, windowed around the cursor when it is taller than its box.
    let first = if cursor.0 >= shown {
        cursor.0 + 1 - shown
    } else {
        0
    };
    let mut comp_lines = Vec::new();
    if app.composer.is_empty() {
        comp_lines.push(Line::from(vec![
            Span::styled("› ", t.accent),
            Span::styled(
                truncate("Ask anything, or type / for commands", text_w),
                t.dim,
            ),
        ]));
    } else {
        for (i, row) in rows.iter().enumerate().skip(first).take(shown) {
            let lead = if i == 0 {
                Span::styled("› ", t.accent)
            } else {
                Span::raw("  ")
            };
            comp_lines.push(Line::from(vec![lead, Span::raw(row.clone())]));
        }
    }
    para(f, comp, comp_lines);
    if app.overlay.is_none() {
        let x = comp.x + 2 + cursor.1.min(text_w) as u16;
        let y = comp.y + (cursor.0 - first).min(shown.saturating_sub(1)) as u16;
        f.set_cursor_position(Position::new(
            x.min(comp.x + comp.width.saturating_sub(1)),
            y,
        ));
    }

    // Completion list, over the end of the transcript.
    let completions = app.completions();
    if !completions.is_empty() && tr.height > 0 {
        let n = completions.len().min(8).min(tr.height as usize);
        let sel = app.popup_selected.min(completions.len() - 1);
        let top = if sel >= n { sel + 1 - n } else { 0 };
        let rect = Rect::new(tr.x, tr.y + tr.height - n as u16, tr.width, n as u16);
        let label_w = completions
            .iter()
            .map(|c| width(&c.label))
            .max()
            .unwrap_or(0)
            .min(w / 2)
            .max(4);
        let rows: Vec<Line<'static>> = completions
            .iter()
            .enumerate()
            .skip(top)
            .take(n)
            .map(|(i, c)| {
                let line = Line::from(vec![
                    Span::raw(" "),
                    Span::styled(fit(&c.label, label_w), t.accent),
                    Span::raw("  "),
                    Span::styled(c.help.clone(), t.dim),
                ]);
                if i == sel {
                    selected_row(line, w, t.selected, true)
                } else {
                    selected_row(line, w, Style::new(), false)
                }
            })
            .collect();
        f.render_widget(Clear, rect);
        para(f, rect, rows);
    }
}

// ---------------------------------------------------------------------------------------------- list screens

/// A screen with a title, rows of which one is selected, an optional preview under them, and a line of keys.
struct ListScreen {
    title: Vec<Span<'static>>,
    rows: Vec<Line<'static>>,
    selected: usize,
    /// Shown instead of rows when there are none.
    empty: String,
    error: Option<String>,
    loading: bool,
    preview: Vec<Line<'static>>,
    keys: &'static str,
}

fn draw_list(f: &mut Frame, body: Rect, theme: &Theme, s: ListScreen) {
    let w = body.width as usize;
    let mut y = body.y;
    let bottom = body.y + body.height;
    let mut title = s.title;
    if s.loading {
        title.push(Span::styled("  loading…", theme.dim));
    }
    para(
        f,
        Rect::new(body.x, y, body.width, 1),
        vec![spread(title, vec![], w, Style::new())],
    );
    y += 1;
    let keys_h = 1u16;
    let avail = bottom.saturating_sub(y + keys_h);
    let preview_h = if s.preview.is_empty() {
        0
    } else {
        (s.preview.len() as u16 + 1).min(avail / 2)
    };
    let list_h = avail.saturating_sub(preview_h);
    let list = Rect::new(body.x, y, body.width, list_h);
    if let Some(e) = &s.error {
        para(
            f,
            list,
            indent(wrap_plain(e, w.saturating_sub(2).max(1), theme.err), " ").collect(),
        );
    } else if s.rows.is_empty() {
        let text = if s.loading { "" } else { s.empty.as_str() };
        para(
            f,
            list,
            indent(wrap_plain(text, w.saturating_sub(2).max(1), theme.dim), " ").collect(),
        );
    } else {
        let h = list_h as usize;
        let sel = s.selected.min(s.rows.len() - 1);
        let top = if h > 0 && sel >= h { sel + 1 - h } else { 0 };
        let rows: Vec<Line<'static>> = s
            .rows
            .into_iter()
            .enumerate()
            .skip(top)
            .take(h)
            .map(|(i, l)| {
                if i == sel {
                    selected_row(l, w, theme.selected, true)
                } else {
                    l
                }
            })
            .collect();
        para(f, list, rows);
    }
    if preview_h > 0 {
        let py = y + list_h;
        para(
            f,
            Rect::new(body.x, py, body.width, 1),
            vec![Line::from(Span::styled("─".repeat(w), theme.border))],
        );
        para(
            f,
            Rect::new(body.x, py + 1, body.width, preview_h - 1),
            s.preview,
        );
    }
    para(
        f,
        Rect::new(body.x, bottom - 1, body.width, 1),
        vec![Line::from(Span::styled(truncate(s.keys, w), theme.dim))],
    );
}

fn date(rfc3339: &str) -> String {
    rfc3339.chars().take(10).collect()
}

fn draw_chats(f: &mut Frame, body: Rect, app: &App) {
    let t = &app.theme;
    let w = body.width as usize;
    let c = &app.chats;
    let mut title = vec![Span::styled(" Chats", t.heading)];
    if c.searching || !c.query.is_empty() {
        title.push(Span::styled("  search: ", t.dim));
        title.push(Span::styled(c.query.clone(), t.accent));
        if c.searching {
            title.push(Span::styled("▏", t.accent));
        }
    } else {
        title.push(Span::styled(format!("  {}", c.items.len()), t.dim));
    }
    let wide = w >= 56;
    let rows = c
        .items
        .iter()
        .map(|i| {
            let here = app.chat_id.as_deref() == Some(i.id.as_str());
            let mark = if i.pinned {
                "★ "
            } else if here {
                "› "
            } else {
                "  "
            };
            let name = if i.title.trim().is_empty() {
                "Untitled".to_string()
            } else {
                one_line(&i.title)
            };
            if wide {
                let right = format!("{:>4} messages  {}", i.messages, date(&i.updated_at));
                let name_w = w.saturating_sub(3 + width(&right) + 2);
                Line::from(vec![
                    Span::styled(format!(" {mark}"), t.accent),
                    Span::raw(fit(&name, name_w)),
                    Span::raw("  "),
                    Span::styled(right, t.dim),
                ])
            } else {
                Line::from(vec![
                    Span::styled(format!(" {mark}"), t.accent),
                    Span::raw(truncate(&name, w.saturating_sub(3))),
                ])
            }
        })
        .collect();
    let preview = c
        .items
        .get(c.selected)
        .and_then(|i| i.snippet.as_ref())
        .map(|s| {
            wrap_plain(
                &format!(" Found: {}", one_line(s)),
                w.saturating_sub(1).max(1),
                t.dim,
            )
        })
        .unwrap_or_default();
    let keys = if c.searching {
        " Type to search · Enter keep · Esc clear"
    } else {
        " Enter open · n new · r rename · p pin · d delete · / search · Esc back"
    };
    let empty = if c.query.is_empty() {
        "No chats yet. Press n to start one."
    } else {
        "No chat matches those words."
    };
    draw_list(
        f,
        body,
        t,
        ListScreen {
            title,
            rows,
            selected: c.selected,
            empty: empty.into(),
            error: c.error.clone(),
            loading: c.loading,
            preview,
            keys,
        },
    );
}

fn draw_knowledge(f: &mut Frame, body: Rect, app: &App) {
    let t = &app.theme;
    let w = body.width as usize;
    let k = &app.knowledge;
    if let Some(h) = &k.hits {
        let title = vec![
            Span::styled(" Search", t.heading),
            Span::styled(
                format!(
                    "  “{}” in ",
                    truncate(
                        &h.query,
                        w.saturating_sub(16 + width(&truncate(&h.kb_name, w / 4)))
                    )
                ),
                t.dim,
            ),
            Span::styled(truncate(&h.kb_name, w / 4), t.accent),
        ];
        let rows = h
            .items
            .iter()
            .enumerate()
            .map(|(i, hit)| {
                let mut place = one_line(&hit.title);
                if !hit.heading.trim().is_empty() {
                    place.push_str(&format!(" › {}", one_line(&hit.heading)));
                }
                let page = hit.page.map(|p| format!("  p.{p}")).unwrap_or_default();
                Line::from(vec![
                    Span::styled(format!(" {:>2}. ", i + 1), t.dim),
                    Span::raw(truncate(&place, w.saturating_sub(6 + width(&page)))),
                    Span::styled(page, t.dim),
                ])
            })
            .collect();
        let preview = h
            .items
            .get(h.selected)
            .map(|hit| {
                let all: Vec<Line<'static>> = indent(
                    markdown::render(&hit.text, w.saturating_sub(2).max(1), t),
                    " ",
                )
                .collect();
                let skip = h.scroll.min(all.len().saturating_sub(1));
                all.into_iter().skip(skip).collect()
            })
            .unwrap_or_default();
        let s = ListScreen {
            title,
            rows,
            selected: h.selected,
            empty: "Nothing in this knowledge base matches. Try other words.".into(),
            error: h.error.clone(),
            loading: h.loading,
            preview,
            keys: " ↑↓ choose · PgUp/PgDn read · / search again · Esc back",
        };
        return draw_list(f, body, t, s);
    }
    let title = vec![
        Span::styled(" Knowledge bases", t.heading),
        Span::styled(format!("  {}", k.bases.len()), t.dim),
    ];
    let rows = k
        .bases
        .iter()
        .map(|b| {
            let used = app.kb.as_ref().is_some_and(|c| c.0 == b.id);
            let mark = if used { "● " } else { "  " };
            let name_w = (w / 3).clamp(8, 28);
            let mut spans = vec![
                Span::styled(format!(" {mark}"), t.ok),
                Span::raw(fit(&b.name, name_w)),
                Span::styled(format!("  {} documents", b.documents), t.dim),
            ];
            if !b.description.trim().is_empty() {
                spans.push(Span::styled(
                    format!("  {}", one_line(&b.description)),
                    t.dim,
                ));
            }
            Line::from(spans)
        })
        .collect();
    let preview = match &app.kb {
        Some((_, name)) => wrap_plain(
            &format!(
                " Answers in this chat use “{name}”. Enter on it again, or o, turns that off."
            ),
            w.saturating_sub(1).max(1),
            t.dim,
        ),
        None => Vec::new(),
    };
    let s = ListScreen {
        title,
        rows,
        selected: k.selected,
        empty: "There are no knowledge bases yet. Add documents in the Web app (Knowledge page)."
            .into(),
        error: k.error.clone(),
        loading: k.loading,
        preview,
        keys: " Enter use in this chat · / search it · o use none · r reload · Esc back",
    };
    draw_list(f, body, t, s);
}

fn draw_memory(f: &mut Frame, body: Rect, app: &App) {
    let t = &app.theme;
    let w = body.width as usize;
    let m = &app.memory;
    let mut title = vec![Span::styled(" Memory", t.heading)];
    if m.list.max > 0 {
        title.push(Span::styled(
            format!("  {} of {} kept", m.list.count, m.list.max),
            t.dim,
        ));
    }
    if !m.list.enabled && !m.loading && m.error.is_none() {
        title.push(Span::styled(
            "  recall is turned off in the gateway's settings",
            t.warn,
        ));
    }
    let rows = m
        .list
        .items
        .iter()
        .map(|i| {
            let kind = match i.kind.as_str() {
                "note" => "note",
                "window" => "summary",
                _ => "chat",
            };
            Line::from(vec![
                Span::styled(format!(" {} ", fit(kind, 7)), t.accent),
                Span::styled(format!("{}  ", date(&i.created_at)), t.dim),
                Span::raw(truncate(&one_line(&i.text), w.saturating_sub(22))),
            ])
        })
        .collect();
    let preview = m
        .list
        .items
        .get(m.selected)
        .map(|i| {
            indent(wrap_plain(&i.text, w.saturating_sub(2).max(1), t.text), " ")
                .take(6)
                .collect()
        })
        .unwrap_or_default();
    let s = ListScreen {
        title,
        rows,
        selected: m.selected,
        empty: "Nothing is remembered yet. Press a to add a note; answers that pass their checks are kept too.".into(),
        error: m.error.clone(),
        loading: m.loading,
        preview,
        keys: " a add a note · d forget · r reload · Esc back",
    };
    draw_list(f, body, t, s);
}

fn draw_files(f: &mut Frame, body: Rect, app: &mut App) {
    let t = app.theme;
    let w = body.width as usize;
    let opened = app.files.file.as_ref().map(|file| {
        let lines: Vec<Line<'static>> = if file.content.trim().is_empty() {
            wrap_plain(" This file is empty.", w, t.dim)
        } else {
            indent(
                markdown::render(&file.content, w.saturating_sub(2).max(1), &t),
                " ",
            )
            .collect()
        };
        (file.uri.clone(), lines)
    });
    if let Some((uri, lines)) = opened {
        let title = vec![
            Span::styled(" File", t.heading),
            Span::styled(format!("  {}", truncate(&uri, w.saturating_sub(8))), t.dim),
        ];
        para(
            f,
            Rect::new(body.x, body.y, body.width, 1),
            vec![spread(title, vec![], w, Style::new())],
        );
        let h = body.height.saturating_sub(2) as usize;
        let max = lines.len().saturating_sub(h);
        let scroll = app.files.file_scroll.min(max);
        app.files.file_scroll = scroll;
        let total = lines.len();
        para(
            f,
            Rect::new(body.x, body.y + 1, body.width, h as u16),
            lines.into_iter().skip(scroll).take(h).collect(),
        );
        let pos = if total > h {
            format!(
                " lines {}–{} of {total} ·",
                scroll + 1,
                (scroll + h).min(total)
            )
        } else {
            String::new()
        };
        let keys = format!("{pos} ↑↓ PgUp/PgDn read · Esc back to the list");
        para(
            f,
            Rect::new(body.x, body.y + body.height - 1, body.width, 1),
            vec![Line::from(Span::styled(truncate(&keys, w), t.dim))],
        );
        return;
    }
    let fl = &app.files;
    let title = vec![
        Span::styled(" Files", t.heading),
        Span::styled(
            format!("  {}", truncate(&fl.uri, w.saturating_sub(9))),
            t.accent,
        ),
    ];
    let name_w = (w / 3).clamp(8, 32);
    let rows = fl
        .items
        .iter()
        .map(|i| {
            let (mark, name) = if i.dir {
                ("▸ ", format!("{}/", i.name))
            } else {
                ("  ", i.name.clone())
            };
            let mut spans = vec![
                Span::styled(format!(" {mark}"), t.accent),
                Span::raw(fit(&name, name_w)),
            ];
            if let Some(a) = &i.about {
                spans.push(Span::styled(format!("  {}", one_line(a)), t.dim));
            }
            Line::from(spans)
        })
        .collect();
    let s = ListScreen {
        title,
        rows,
        selected: fl.selected,
        empty: "This folder is empty.".into(),
        error: fl.error.clone(),
        loading: fl.loading,
        preview: Vec::new(),
        keys: " Enter open · ← or Backspace up · r reload · Esc back",
    };
    draw_list(f, body, &t, s);
}

fn uptime(s: u64) -> String {
    match s {
        0..=119 => format!("{s} s"),
        120..=7199 => format!("{} min", s / 60),
        _ => format!("{} h {} min", s / 3600, (s % 3600) / 60),
    }
}

fn status_lines(app: &App, w: usize) -> Vec<Line<'static>> {
    let t = &app.theme;
    let mut out: Vec<Line<'static>> = Vec::new();
    let label_w = 12.min(w / 3);
    let mut row = |label: &str, value: String, style: Style| {
        let first = [Span::styled(format!(" {} ", fit(label, label_w)), t.dim)];
        let rest = [Span::raw(" ".repeat(label_w + 2))];
        out.extend(wrap(&[(value, style)], w, &first, &rest));
    };
    let state = match app.conn {
        Conn::Connecting => ("connecting…".to_string(), t.dim),
        Conn::Online => ("online".to_string(), t.ok),
        Conn::Offline => (
            "not reachable; trying again every 2 seconds".to_string(),
            t.err,
        ),
        Conn::Unauthorized => (
            "an access token is needed (set NAFS_TOKEN or pass --token)".to_string(),
            t.err,
        ),
    };
    row("Gateway", app.base_url.clone(), t.text);
    row("State", state.0, state.1);
    let Some(sys) = &app.system else {
        return out;
    };
    row(
        "Version",
        format!(
            "{} · up {} · {}",
            sys.version,
            uptime(sys.uptime_s),
            if sys.auth_enabled {
                "access token required"
            } else {
                "no access token (local use)"
            }
        ),
        t.text,
    );
    row(
        "Machine",
        format!(
            "{} {} · {} CPU cores · {} answers in progress",
            sys.os, sys.arch, sys.cpus, sys.inflight
        ),
        t.text,
    );
    row("Engine", sys.engine_label(), t.accent);
    for (label, role) in [("System 1", sys.system1()), ("System 2", sys.system2())] {
        match role {
            Some(r) => {
                let health = if r.ok {
                    format!(
                        "running{}",
                        r.latency_ms
                            .map(|l| format!(" · answers in {l} ms"))
                            .unwrap_or_default()
                    )
                } else {
                    format!(
                        "not running{}",
                        r.error
                            .as_ref()
                            .map(|e| format!(" ({})", one_line(e)))
                            .unwrap_or_default()
                    )
                };
                row(
                    label,
                    if r.model.is_empty() {
                        "model not named".into()
                    } else {
                        r.model.clone()
                    },
                    t.text,
                );
                let busy = if r.max_in_flight > 0 {
                    format!(" · busy {}/{}", r.in_flight, r.max_in_flight)
                } else {
                    String::new()
                };
                row(
                    "",
                    format!("{health}{busy}"),
                    if r.ok { t.ok } else { t.err },
                );
            }
            None => row(label, "not known".into(), t.dim),
        }
    }
    row(
        "Knowledge",
        if sys.knowledge_enabled {
            "on".into()
        } else {
            "off".into()
        },
        t.text,
    );
    row(
        "This chat",
        format!(
            "mode {} · knowledge base: {}",
            app.mode.as_str(),
            app.kb.as_ref().map(|k| k.1.as_str()).unwrap_or("none")
        ),
        t.text,
    );
    for wng in &sys.warnings {
        row("Warning", one_line(wng), t.warn);
    }
    out
}

fn draw_status_view(f: &mut Frame, body: Rect, app: &mut App) {
    let t = app.theme;
    let w = body.width as usize;
    para(
        f,
        Rect::new(body.x, body.y, body.width, 1),
        vec![Line::from(Span::styled(" Status", t.heading))],
    );
    let lines = status_lines(app, w);
    let h = body.height.saturating_sub(2) as usize;
    app.status_scroll = app.status_scroll.min(lines.len().saturating_sub(h));
    para(
        f,
        Rect::new(body.x, body.y + 1, body.width, h as u16),
        lines.into_iter().skip(app.status_scroll).take(h).collect(),
    );
    para(
        f,
        Rect::new(body.x, body.y + body.height - 1, body.width, 1),
        vec![Line::from(Span::styled(
            truncate(" r reload · ↑↓ scroll · Esc back", w),
            t.dim,
        ))],
    );
}

fn size(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / 1e6)
    }
}

fn draw_models(f: &mut Frame, body: Rect, app: &App) {
    let t = &app.theme;
    let w = body.width as usize;
    let engines = app
        .system
        .as_ref()
        .map(|s| s.engines.as_slice())
        .unwrap_or(&[]);
    let title = vec![Span::styled(" Engines and models", t.heading)];
    let rows = engines
        .iter()
        .map(|e| {
            let used = match (e.serves_system1 || e.active, e.serves_system2 || e.active) {
                (true, true) => "in use",
                (true, false) => "System 1",
                (false, true) => "System 2",
                _ => "",
            };
            let mark = if used.is_empty() { "  " } else { "● " };
            let ok = |r: &crate::api::RoleHealth, n: &str| {
                Span::styled(
                    format!("  {n} {}", if r.ok { "running" } else { "stopped" }),
                    if r.ok { t.ok } else { t.err },
                )
            };
            Line::from(vec![
                Span::styled(format!(" {mark}"), t.ok),
                Span::raw(fit(
                    if e.label.is_empty() {
                        &e.name
                    } else {
                        &e.label
                    },
                    (w / 3).clamp(8, 22),
                )),
                ok(&e.system1, "S1"),
                ok(&e.system2, "S2"),
                Span::styled(format!("  {used}"), t.accent),
            ])
        })
        .collect();
    let mut preview: Vec<Line<'static>> = Vec::new();
    if let Some(e) = engines.get(app.models.selected.min(engines.len().saturating_sub(1))) {
        for (n, r) in [("System 1", &e.system1), ("System 2", &e.system2)] {
            if !r.model.is_empty() {
                preview.push(Line::from(vec![
                    Span::styled(format!(" {n}  "), t.dim),
                    Span::raw(truncate(&r.model, w.saturating_sub(12))),
                ]));
            }
        }
    }
    if let Some(e) = &app.models.error {
        preview.extend(wrap_plain(
            &format!(" Model files: {e}"),
            w.saturating_sub(1).max(1),
            t.err,
        ));
    } else if !app.models.files.is_empty() {
        preview.push(Line::from(Span::styled(
            " Model files on this machine",
            t.dim,
        )));
        for m in &app.models.files {
            let role = match (m.system1, m.system2) {
                (true, true) => "System 1 and 2",
                (true, false) => "System 1",
                (false, true) => "System 2",
                _ => "",
            };
            preview.push(Line::from(vec![
                Span::raw(format!("  {}", fit(&m.file, w.saturating_sub(28).max(8)))),
                Span::styled(format!(" {:>8}  ", size(m.bytes)), t.dim),
                Span::styled(role.to_string(), t.accent),
            ]));
        }
    }
    let s = ListScreen {
        title,
        rows,
        selected: app.models.selected,
        empty: "The gateway has not reported its engines yet.".into(),
        error: None,
        loading: app.models.loading && engines.is_empty(),
        preview,
        keys: " Enter switch to this engine · r reload · Esc back",
    };
    draw_list(f, body, t, s);
}

// ---------------------------------------------------------------------------------------------- overlays

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

fn boxed(f: &mut Frame, rect: Rect, title: &str, theme: &Theme) -> Rect {
    f.render_widget(Clear, rect);
    let block = Block::bordered()
        .border_style(theme.border)
        .title(Span::styled(
            format!(
                " {} ",
                truncate(title, rect.width.saturating_sub(4) as usize)
            ),
            theme.heading,
        ));
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    Rect::new(
        inner.x + inner.width.min(1),
        inner.y,
        inner.width.saturating_sub(2),
        inner.height,
    )
}

/// The help text: keys, commands and what the labels on an answer mean.
pub fn help_lines(theme: &Theme, w: usize) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    let key_w = 16.min(w / 2);
    let section = |name: &str, rows: &[(&str, &str)], out: &mut Vec<Line<'static>>| {
        if !out.is_empty() {
            out.push(Line::default());
        }
        out.push(Line::from(Span::styled(name.to_string(), theme.heading)));
        for (k, v) in rows {
            let first = [Span::styled(fit(k, key_w), theme.accent), Span::raw(" ")];
            let rest = [Span::raw(" ".repeat(key_w + 1))];
            out.extend(wrap(&[(v.to_string(), theme.text)], w, &first, &rest));
        }
    };
    section(
        "Writing",
        &[
            ("Enter", "Send the question"),
            ("Alt+Enter", "New line (also Shift+Enter or Ctrl-J)"),
            ("↑ ↓", "Earlier questions, when the box is empty"),
            ("/", "Commands; Tab completes, Enter runs"),
            (
                "Ctrl-W Ctrl-U",
                "Delete a word, or to the start of the line",
            ),
        ],
        &mut out,
    );
    section(
        "Answers",
        &[
            ("Esc", "Stop the answer being written"),
            ("Ctrl-C", "Stop; press twice to quit"),
            ("Ctrl-R", "Ask the last question again"),
            ("Ctrl-T", "Show or hide the steps behind each answer"),
            ("PgUp PgDn", "Scroll; the mouse wheel works too"),
            ("Ctrl-End", "Jump back to the newest text"),
        ],
        &mut out,
    );
    section(
        "Screens",
        &[
            ("Ctrl-N", "New chat"),
            ("Ctrl-O  F2", "Chats: open, rename, pin, delete, search"),
            ("F3", "Knowledge bases"),
            ("F4", "Files (nafs://)"),
            ("F5", "Status"),
            ("?  F1", "This help"),
            ("Esc", "Back to the chat"),
        ],
        &mut out,
    );
    let cmds: Vec<(String, &str)> = COMMANDS
        .iter()
        .map(|c| (format!("/{}", c.name), c.help))
        .collect();
    let cmd_rows: Vec<(&str, &str)> = cmds.iter().map(|(a, b)| (a.as_str(), *b)).collect();
    section("Commands", &cmd_rows, &mut out);
    section(
        "On each answer",
        &[
            ("● System 1", "The quick model wrote it"),
            ("◆ System 2", "The thorough model took over and wrote it"),
            (
                "✓ Checked",
                "It passed an exact check: tests, an expected answer or a required format",
            ),
            (
                "≈ Cross-checked",
                "Several attempts agree, or a review found it sound; a good sign, not a proof",
            ),
            (
                "· Not checked",
                "There is no exact way to check this kind of answer",
            ),
            (
                "! Not sure",
                "No answer passed the checks in the time allowed",
            ),
        ],
        &mut out,
    );
    out
}

/// Draws the help and returns the scroll position actually used (clamped to the text).
fn draw_help(f: &mut Frame, area: Rect, app: &App, scroll: usize) -> usize {
    let rect = centered(
        area,
        area.width.saturating_sub(4).min(78),
        area.height.saturating_sub(2),
    );
    let inner = boxed(f, rect, "Help · ↑↓ scroll · Esc closes", &app.theme);
    let lines = help_lines(&app.theme, inner.width as usize);
    let h = inner.height as usize;
    let scroll = scroll.min(lines.len().saturating_sub(h));
    para(f, inner, lines.into_iter().skip(scroll).take(h).collect());
    scroll
}

fn draw_confirm(f: &mut Frame, area: Rect, app: &App, question: &str, detail: &str, verb: &str) {
    let t = &app.theme;
    let w = area.width.saturating_sub(4).min(60);
    let inner_w = w.saturating_sub(4).max(1) as usize;
    let mut lines = wrap_plain(question, inner_w, t.text.add_modifier(Modifier::BOLD));
    lines.extend(wrap_plain(detail, inner_w, t.dim));
    lines.push(Line::default());
    lines.push(Line::from(vec![
        Span::styled("y", t.accent),
        Span::raw(format!(" {verb}    ")),
        Span::styled("n", t.accent),
        Span::raw(" or Esc cancel"),
    ]));
    let rect = centered(area, w, lines.len() as u16 + 2);
    let inner = boxed(f, rect, "Please confirm", t);
    let skip = lines.len().saturating_sub(inner.height as usize);
    para(f, inner, lines.into_iter().skip(skip).collect());
}

fn draw_input(
    f: &mut Frame,
    area: Rect,
    app: &App,
    title: &str,
    input: &crate::composer::Composer,
) {
    let t = &app.theme;
    let w = area.width.saturating_sub(4).min(64);
    let rect = centered(area, w, 4);
    let inner = boxed(f, rect, title, t);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    // One line, scrolled sideways so that the cursor stays in view.
    let before = &input.text()[..input.cursor()];
    let room = inner.width.saturating_sub(1) as usize;
    let mut start = 0;
    while width(&before[start..]) > room {
        start += before[start..]
            .chars()
            .next()
            .map(char::len_utf8)
            .unwrap_or(1);
    }
    let shown = truncate_plain(&input.text()[start..], inner.width as usize);
    para(
        f,
        Rect::new(inner.x, inner.y, inner.width, 1),
        vec![Line::from(Span::raw(shown))],
    );
    if inner.height > 1 {
        para(
            f,
            Rect::new(inner.x, inner.y + 1, inner.width, 1),
            vec![Line::from(Span::styled(
                truncate("Enter confirm · Esc cancel", inner.width as usize),
                t.dim,
            ))],
        );
    }
    f.set_cursor_position(Position::new(
        inner.x + width(&before[start..]) as u16,
        inner.y,
    ));
}

/// At most `max` columns, cut without an ellipsis (for text being edited).
fn truncate_plain(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut w = 0;
    for (g, gw) in crate::text::cells(s) {
        if w + gw > max {
            break;
        }
        out.push_str(g);
        w += gw;
    }
    out
}
