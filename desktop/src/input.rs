//! A multi-line text input. GPUI has no ready-made editor, so this is built on
//! `EntityInputHandler` (which gives IME, dead keys and the emoji picker) and a custom element
//! that wraps, paints the caret and selection, and grows to `max_lines` before it scrolls.

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, Style,
    TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill, point,
    prelude::*, px, relative, size,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::{alpha, theme};

actions!(
    text_input,
    [
        Backspace,
        Delete,
        DeleteWordLeft,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectAll,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        Home,
        End,
        DocStart,
        DocEnd,
        Paste,
        Cut,
        Copy,
        Undo,
        Redo,
        Indent,
        DeleteToLineStart,
        SelectHome,
        SelectEnd,
        Newline,
        Submit,
        Escape
    ]
);

pub enum InputEvent {
    Changed,
    Submit,
    Escape,
    /// Up arrow on the first line (the chat uses it to edit the last message), or any Up arrow while `list_nav`
    /// is on (a list under the box is being walked).
    UpAtTop,
    /// Down arrow on the last line, or any Down arrow while `list_nav` is on.
    DownAtBottom,
}

pub struct TextInput {
    focus: FocusHandle,
    text: String,
    pub placeholder: SharedString,
    sel: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    layout: Option<Laid>,
    selecting: bool,
    pub max_lines: usize,
    /// Enter submits (chat) or inserts a newline (editors).
    pub enter_submits: bool,
    pub single_line: bool,
    undo: Vec<(String, Range<usize>)>,
    redo: Vec<(String, Range<usize>)>,
    /// The arrows walk a list the owner shows under the box (command palette, `/` and `@` suggestions).
    pub list_nav: bool,
    /// Show dots instead of the text while the box is not being edited (sign-in tokens).
    pub secret: bool,
}

/// The shaped text of the last paint: one wrapped line per paragraph, with its byte start and y.
struct Laid {
    lines: Vec<(usize, WrappedLine, Pixels)>,
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    scroll: Pixels,
}

impl EventEmitter<InputEvent> for TextInput {}
impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextInput {
    pub fn new(cx: &mut Context<Self>, placeholder: impl Into<SharedString>) -> Self {
        TextInput {
            focus: cx.focus_handle(),
            text: String::new(),
            placeholder: placeholder.into(),
            sel: 0..0,
            reversed: false,
            marked: None,
            layout: None,
            selecting: false,
            max_lines: 10,
            enter_submits: true,
            single_line: false,
            undo: vec![],
            redo: vec![],
            list_nav: false,
            secret: false,
        }
    }
    pub fn list_nav(mut self) -> Self {
        self.list_nav = true;
        self
    }
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }
    pub fn single_line(mut self) -> Self {
        self.single_line = true;
        self.max_lines = 1;
        self
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    pub fn set_text(&mut self, t: impl Into<String>, cx: &mut Context<Self>) {
        self.text = t.into();
        if self.single_line {
            self.text = self.text.replace('\n', " ");
        }
        let n = self.text.len();
        self.sel = n..n;
        self.marked = None;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
    }
}

/// Focus an input held in an entity (reading it and focusing need separate borrows).
pub fn focus(e: &Entity<TextInput>, window: &mut Window, cx: &mut App) {
    let h = e.read(cx).focus.clone();
    h.focus(window, cx);
}

impl TextInput {
    fn cursor(&self) -> usize {
        if self.reversed {
            self.sel.start
        } else {
            self.sel.end
        }
    }
    fn edit(&mut self, range: Range<usize>, new: &str, cx: &mut Context<Self>) {
        if self.undo.last().is_none_or(|(t, _)| t != &self.text) {
            self.undo.push((self.text.clone(), self.sel.clone()));
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        let new = if self.single_line {
            new.replace('\n', " ")
        } else {
            new.to_string()
        };
        self.text.replace_range(range.clone(), &new);
        let c = range.start + new.len();
        self.sel = c..c;
        self.reversed = false;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }
    fn move_to(&mut self, off: usize, cx: &mut Context<Self>) {
        self.sel = off..off;
        self.reversed = false;
        cx.notify();
    }
    fn select_to(&mut self, off: usize, cx: &mut Context<Self>) {
        if self.reversed {
            self.sel.start = off
        } else {
            self.sel.end = off
        }
        if self.sel.end < self.sel.start {
            self.reversed = !self.reversed;
            self.sel = self.sel.end..self.sel.start;
        }
        cx.notify();
    }
    fn prev_boundary(&self, off: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .rev()
            .find_map(|(i, _)| (i < off).then_some(i))
            .unwrap_or(0)
    }
    fn next_boundary(&self, off: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .find_map(|(i, _)| (i > off).then_some(i))
            .unwrap_or(self.text.len())
    }
    fn word_left_of(&self, off: usize) -> usize {
        word_left(&self.text, off)
    }
    fn word_right_of(&self, off: usize) -> usize {
        word_right(&self.text, off)
    }
    fn line_start(&self, off: usize) -> usize {
        self.text[..off].rfind('\n').map_or(0, |i| i + 1)
    }
    fn line_end(&self, off: usize) -> usize {
        self.text[off..]
            .find('\n')
            .map_or(self.text.len(), |i| off + i)
    }

    // ---- positions (need the last layout) ----
    fn point_for(&self, off: usize) -> Option<Point<Pixels>> {
        let l = self.layout.as_ref()?;
        for (start, line, y) in &l.lines {
            if off >= *start && off <= start + line.len() {
                let p = line.position_for_index(off - start, l.line_height)?;
                return Some(point(p.x, *y + p.y));
            }
        }
        None
    }
    fn index_for(&self, p: Point<Pixels>) -> usize {
        let Some(l) = self.layout.as_ref() else {
            return self.text.len();
        };
        let local = point(p.x - l.bounds.left(), p.y - l.bounds.top() + l.scroll);
        let mut best = self.text.len();
        for (start, line, y) in &l.lines {
            let h = line.size(l.line_height).height.max(l.line_height);
            if local.y < *y + h || std::ptr::eq(line, &l.lines.last().unwrap().1) {
                let i = match line
                    .closest_index_for_position(point(local.x, local.y - *y), l.line_height)
                {
                    Ok(i) | Err(i) => i,
                };
                best = start + i.min(line.len());
                break;
            }
        }
        best
    }
    fn vertical(&self, down: bool) -> Option<usize> {
        let l = self.layout.as_ref()?;
        let p = self.point_for(self.cursor())?;
        let y = if down {
            p.y + l.line_height * 1.5
        } else {
            p.y - l.line_height * 0.5
        };
        if y < px(0.) {
            return None;
        }
        let total: Pixels = l
            .lines
            .last()
            .map(|(_, ln, y)| *y + ln.size(l.line_height).height)
            .unwrap_or(px(0.));
        if y >= total.max(l.line_height) {
            return None;
        }
        Some(self.index_for(point(l.bounds.left() + p.x, l.bounds.top() + y - l.scroll)))
    }

    // ---- actions ----
    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            let p = self.prev_boundary(self.cursor());
            self.sel = p..self.sel.end;
        }
        self.edit(self.sel.clone(), "", cx)
    }
    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            let n = self.next_boundary(self.cursor());
            self.sel = self.sel.start..n;
        }
        self.edit(self.sel.clone(), "", cx)
    }
    fn delete_word_left(&mut self, _: &DeleteWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            let p = self.word_left_of(self.cursor());
            self.sel = p..self.sel.end;
        }
        self.edit(self.sel.clone(), "", cx)
    }
    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        let t = if self.sel.is_empty() {
            self.prev_boundary(self.cursor())
        } else {
            self.sel.start
        };
        self.move_to(t, cx)
    }
    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        let t = if self.sel.is_empty() {
            self.next_boundary(self.cursor())
        } else {
            self.sel.end
        };
        self.move_to(t, cx)
    }
    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        if self.list_nav {
            return cx.emit(InputEvent::UpAtTop);
        }
        match self.vertical(false) {
            Some(i) => self.move_to(i, cx),
            None if self.cursor() == 0 || self.text.is_empty() => cx.emit(InputEvent::UpAtTop),
            None => self.move_to(0, cx),
        }
    }
    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        if self.list_nav {
            return cx.emit(InputEvent::DownAtBottom);
        }
        match self.vertical(true) {
            Some(i) => self.move_to(i, cx),
            None if self.cursor() == self.text.len() => cx.emit(InputEvent::DownAtBottom),
            None => self.move_to(self.text.len(), cx),
        }
    }
    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.prev_boundary(self.cursor()), cx)
    }
    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor()), cx)
    }
    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.vertical(false).unwrap_or(0), cx)
    }
    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.vertical(true).unwrap_or(self.text.len()), cx)
    }
    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.sel = 0..self.text.len();
        self.reversed = false;
        cx.notify()
    }
    fn word_left_a(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_left_of(self.cursor()), cx)
    }
    fn word_right_a(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_right_of(self.cursor()), cx)
    }
    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.word_left_of(self.cursor()), cx)
    }
    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.word_right_of(self.cursor()), cx)
    }
    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_start(self.cursor()), cx)
    }
    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_end(self.cursor()), cx)
    }
    fn doc_start(&mut self, _: &DocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx)
    }
    fn doc_end(&mut self, _: &DocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.text.len(), cx)
    }
    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = cx.read_from_clipboard().and_then(|i| i.text()) {
            let r = self.marked.clone().unwrap_or(self.sel.clone());
            self.marked = None;
            self.edit(r, &t, cx);
        }
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.sel.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.text[self.sel.clone()].to_string(),
            ));
        }
    }
    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if !self.sel.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.text[self.sel.clone()].to_string(),
            ));
            self.edit(self.sel.clone(), "", cx)
        }
    }
    fn undo_a(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if step_history(
            &mut self.undo,
            &mut self.redo,
            &mut self.text,
            &mut self.sel,
        ) {
            self.reversed = false;
            self.marked = None;
            cx.emit(InputEvent::Changed);
            cx.notify();
        }
    }
    fn redo_a(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if step_history(
            &mut self.redo,
            &mut self.undo,
            &mut self.text,
            &mut self.sel,
        ) {
            self.reversed = false;
            self.marked = None;
            cx.emit(InputEvent::Changed);
            cx.notify();
        }
    }
    fn delete_to_line_start(
        &mut self,
        _: &DeleteToLineStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sel.is_empty() {
            let p = self.line_start(self.cursor());
            self.sel = p..self.sel.end;
        }
        self.edit(self.sel.clone(), "", cx)
    }
    /// Tab: four spaces in an editor (code, tests); in any other box it moves on to the next control.
    fn indent(&mut self, _: &Indent, window: &mut Window, cx: &mut Context<Self>) {
        if self.single_line || self.enter_submits {
            window.focus_next(cx)
        } else {
            self.edit(self.sel.clone(), "    ", cx)
        }
    }
    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_start(self.cursor()), cx)
    }
    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_end(self.cursor()), cx)
    }
    fn newline(&mut self, _: &Newline, _: &mut Window, cx: &mut Context<Self>) {
        if !self.single_line {
            self.edit(self.sel.clone(), "\n", cx)
        }
    }
    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        if self.enter_submits || self.single_line {
            cx.emit(InputEvent::Submit)
        } else {
            self.edit(self.sel.clone(), "\n", cx)
        }
    }
    fn escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InputEvent::Escape)
    }
    fn mouse_down(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        // A hidden value is laid out as dots: its positions are not the text's, so the first click only reveals it.
        let was_hidden = self.secret && !self.text.is_empty() && !self.focus.is_focused(w);
        self.focus.focus(w, cx);
        if was_hidden {
            self.selecting = false;
            return self.move_to(self.text.len(), cx);
        }
        self.selecting = true;
        let i = self.index_for(e.position);
        if e.click_count >= 3 {
            // Three clicks take the whole line, as text fields do everywhere.
            self.sel = self.line_start(i)..self.line_end(i);
            self.reversed = false;
            cx.notify();
        } else if e.click_count == 2 {
            self.sel = self.word_left_of(i.min(self.next_boundary(i)))..self.word_right_of(i);
            self.reversed = false;
            cx.notify();
        } else if e.modifiers.shift {
            self.select_to(i, cx)
        } else {
            self.move_to(i, cx)
        }
    }
    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }
    fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            self.select_to(self.index_for(e.position), cx)
        }
    }

    // ---- utf-16 bridging for the platform input handler ----
    fn from16(&self, o: usize) -> usize {
        let (mut u8o, mut u16o) = (0, 0);
        for ch in self.text.chars() {
            if u16o >= o {
                break;
            }
            u16o += ch.len_utf16();
            u8o += ch.len_utf8();
        }
        u8o
    }
    fn to16(&self, o: usize) -> usize {
        self.text[..o.min(self.text.len())].encode_utf16().count()
    }
    fn r16(&self, r: &Range<usize>) -> Range<usize> {
        self.to16(r.start)..self.to16(r.end)
    }
    fn rfrom16(&self, r: &Range<usize>) -> Range<usize> {
        self.from16(r.start)..self.from16(r.end)
    }
}

/// One step of undo or redo: the present goes on `to`, the newest state of `from` becomes the present.
pub fn step_history(
    from: &mut Vec<(String, Range<usize>)>,
    to: &mut Vec<(String, Range<usize>)>,
    text: &mut String,
    sel: &mut Range<usize>,
) -> bool {
    let Some((t, s)) = from.pop() else {
        return false;
    };
    to.push((std::mem::replace(text, t), sel.clone()));
    *sel = s.start.min(text.len())..s.end.min(text.len());
    true
}

/// Dots for a hidden value, one per character.
pub fn dots(text: &str) -> String {
    "•".repeat(text.graphemes(true).count())
}

/// Start of the word before `off` (skips spaces, then word characters).
pub fn word_left(t: &str, off: usize) -> usize {
    let s = &t[..off];
    let trimmed = s.trim_end();
    let mut i = trimmed.len();
    for (j, c) in trimmed.char_indices().rev() {
        if c.is_whitespace() || (!c.is_alphanumeric() && c != '_') {
            if j + c.len_utf8() == trimmed.len() {
                i = j;
            }
            break;
        }
        i = j;
    }
    i
}
/// End of the word after `off`.
pub fn word_right(t: &str, off: usize) -> usize {
    let rest = &t[off..];
    let lead = rest.len() - rest.trim_start().len();
    let mut i = off + lead;
    let mut first = true;
    for (j, c) in t[off + lead..].char_indices() {
        if c.is_whitespace() || (!c.is_alphanumeric() && c != '_') {
            if first {
                i = off + lead + j + c.len_utf8();
            }
            break;
        }
        first = false;
        i = off + lead + j + c.len_utf8();
    }
    i
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = self.rfrom16(&r);
        actual.replace(self.r16(&r));
        Some(self.text[r].to_string())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.r16(&self.sel),
            reversed: self.reversed,
        })
    }
    fn set_selected_text_range(&mut self, r: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        self.sel = self.rfrom16(&r);
        self.reversed = false;
        cx.notify();
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.r16(r))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        new: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = r
            .map(|r| self.rfrom16(&r))
            .or(self.marked.clone())
            .unwrap_or(self.sel.clone());
        self.marked = None;
        self.edit(r, new, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        new: &str,
        new_sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = r
            .map(|r| self.rfrom16(&r))
            .or(self.marked.clone())
            .unwrap_or(self.sel.clone());
        self.text.replace_range(r.clone(), new);
        self.marked = (!new.is_empty()).then(|| r.start..r.start + new.len());
        let s16 = self.to16(r.start);
        let n16 = new.encode_utf16().count();
        self.sel = new_sel
            .map(|s| self.rfrom16(&(s16 + s.start.min(n16)..s16 + s.end.min(n16))))
            .unwrap_or(r.start + new.len()..r.start + new.len());
        self.reversed = false;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let r = self.rfrom16(&r);
        let l = self.layout.as_ref()?;
        let a = self.point_for(r.start)?;
        let b = self.point_for(r.end)?;
        let o = point(l.bounds.left(), l.bounds.top() - l.scroll);
        Some(Bounds::from_corners(
            o + a,
            o + point(b.x.max(a.x + px(1.)), b.y + l.line_height),
        ))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.to16(self.index_for(p)))
    }
}

/// The painted text area of a `TextInput`.
struct TextArea {
    input: Entity<TextInput>,
}

struct Prepaint {
    lines: Vec<(usize, WrappedLine, Pixels)>,
    cursor: Option<Bounds<Pixels>>,
    selection: Vec<Bounds<Pixels>>,
    scroll: Pixels,
}

fn runs_for(
    text: &str,
    marked: Option<&Range<usize>>,
    window: &Window,
    color: gpui::Hsla,
) -> Vec<TextRun> {
    let style = window.text_style();
    let run = TextRun {
        len: text.len(),
        font: style.font(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    match marked {
        Some(m) if m.end <= text.len() => [
            TextRun {
                len: m.start,
                ..run.clone()
            },
            TextRun {
                len: m.end - m.start,
                underline: Some(UnderlineStyle {
                    color: Some(color),
                    thickness: px(1.),
                    wavy: false,
                }),
                ..run.clone()
            },
            TextRun {
                len: text.len() - m.end,
                ..run
            },
        ]
        .into_iter()
        .filter(|r| r.len > 0)
        .collect(),
        _ => vec![run],
    }
}

/// Shape each paragraph with wrapping; returns (byte start, line, y) and the total height.
fn shape(
    text: &str,
    marked: Option<&Range<usize>>,
    width: Pixels,
    window: &mut Window,
    color: gpui::Hsla,
) -> (Vec<(usize, WrappedLine, Pixels)>, Pixels) {
    let font_size = window.text_style().font_size.to_pixels(window.rem_size());
    let lh = window.line_height();
    let mut out = vec![];
    let mut y = px(0.);
    let mut start = 0;
    for para in text.split('\n') {
        let m = marked.and_then(|m| {
            (m.start >= start && m.end <= start + para.len())
                .then(|| m.start - start..m.end - start)
        });
        let runs = runs_for(para, m.as_ref(), window, color);
        let shaped = window
            .text_system()
            .shape_text(
                SharedString::from(para.to_string()),
                font_size,
                &runs,
                Some(width),
                None,
            )
            .ok()
            .and_then(|mut v| (!v.is_empty()).then(|| v.remove(0)))
            .unwrap_or_default();
        let h = shaped.size(lh).height.max(lh);
        out.push((start, shaped, y));
        y += h;
        start += para.len() + 1;
    }
    (out, y)
}

impl Element for TextArea {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let inp = self.input.read(cx);
        let text = if inp.text.is_empty() {
            inp.placeholder.to_string()
        } else if inp.secret && !inp.focus.is_focused(window) {
            dots(&inp.text)
        } else {
            inp.text.clone()
        };
        let max = inp.max_lines.max(1);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let id = window.request_measured_layout(style, move |known, avail, window, _cx| {
            let w = known.width.unwrap_or(match avail.width {
                gpui::AvailableSpace::Definite(w) => w,
                _ => px(600.),
            });
            let lh = window.line_height();
            let (_, h) = shape(&text, None, w, window, gpui::black());
            size(w, h.max(lh).min(lh * max as f32))
        });
        (id, ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepaint {
        let t = theme(cx);
        let inp = self.input.read(cx);
        let empty = inp.text.is_empty();
        // A hidden value is drawn as dots, with no caret or selection, until the box is clicked.
        let hidden = inp.secret && !empty && !inp.focus.is_focused(window);
        let (text, color) = if empty {
            (inp.placeholder.to_string(), t.muted.into())
        } else if hidden {
            (dots(&inp.text), window.text_style().color)
        } else {
            (inp.text.clone(), window.text_style().color)
        };
        let marked = inp.marked.clone();
        let sel = inp.sel.clone();
        let cur = inp.cursor();
        let old_scroll = inp.layout.as_ref().map_or(px(0.), |l| l.scroll);
        let lh = window.line_height();
        let (lines, total) = shape(
            &text,
            if empty || hidden {
                None
            } else {
                marked.as_ref()
            },
            bounds.size.width,
            window,
            color,
        );
        let pos = |off: usize| -> Point<Pixels> {
            for (s, l, y) in &lines {
                if off >= *s
                    && off <= s + l.len()
                    && let Some(p) = l.position_for_index(off - s, lh)
                {
                    return point(p.x, *y + p.y);
                }
            }
            point(px(0.), px(0.))
        };
        let c = if empty || hidden {
            point(px(0.), px(0.))
        } else {
            pos(cur)
        };
        // Keep the caret in view when the text is taller than the box.
        let mut scroll = old_scroll.min((total - bounds.size.height).max(px(0.)));
        if c.y < scroll {
            scroll = c.y;
        } else if c.y + lh > scroll + bounds.size.height {
            scroll = c.y + lh - bounds.size.height;
        }
        let o = point(bounds.left(), bounds.top() - scroll);
        let mut selection = vec![];
        if !sel.is_empty() && !empty && !hidden {
            let (a, b) = (pos(sel.start), pos(sel.end));
            if a.y == b.y {
                selection.push(Bounds::from_corners(o + a, o + point(b.x, b.y + lh)));
            } else {
                selection.push(Bounds::from_corners(
                    o + a,
                    o + point(bounds.size.width, a.y + lh),
                ));
                if b.y > a.y + lh {
                    selection.push(Bounds::from_corners(
                        o + point(px(0.), a.y + lh),
                        o + point(bounds.size.width, b.y),
                    ));
                }
                selection.push(Bounds::from_corners(
                    o + point(px(0.), b.y),
                    o + point(b.x, b.y + lh),
                ));
            }
        }
        let cursor = sel
            .is_empty()
            .then(|| Bounds::new(o + c, size(px(1.5), lh)));
        Prepaint {
            lines,
            cursor,
            selection,
            scroll,
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        p: &mut Prepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let t = theme(cx);
        let focus = self.input.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        let lh = window.line_height();
        let scroll = p.scroll;
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for s in p.selection.drain(..) {
                window.paint_quad(fill(s, alpha(t.focus, 0.25)));
            }
            for (_, line, y) in &p.lines {
                let _ = line.paint(
                    point(bounds.left(), bounds.top() + *y - scroll),
                    lh,
                    gpui::TextAlign::Left,
                    Some(bounds),
                    window,
                    cx,
                );
            }
            if focus.is_focused(window)
                && let Some(c) = p.cursor.take()
            {
                window.paint_quad(fill(c, t.accent));
            }
        });
        let lines = std::mem::take(&mut p.lines);
        self.input.update(cx, |inp, _| {
            inp.layout = Some(Laid {
                lines,
                bounds,
                line_height: lh,
                scroll,
            });
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let el = div()
            .w_full()
            .key_context("TextInput")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::word_left_a))
            .on_action(cx.listener(Self::word_right_a))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::doc_start))
            .on_action(cx.listener(Self::doc_end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::undo_a))
            .on_action(cx.listener(Self::redo_a))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::delete_to_line_start))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::escape))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move));
        el.child(TextArea { input: cx.entity() })
    }
}

/// A keystroke with `secondary-` resolved for this platform: Cmd on macOS, Ctrl elsewhere.
/// (`KeyBinding::new` parses without an OS, so it refuses `secondary-` itself.) The bindings are built once at
/// start, so the few strings are leaked to give them the `'static` lifetime `KeyBinding::new` asks for.
pub fn ks(source: &'static str) -> &'static str {
    let lead = if cfg!(target_os = "macos") {
        "cmd-"
    } else {
        "ctrl-"
    };
    match source.strip_prefix("secondary-") {
        Some(rest) => Box::leak(format!("{lead}{rest}").into_boxed_str()),
        None => source,
    }
}

/// Key bindings for every `TextInput` (Cmd on macOS, Ctrl elsewhere via `secondary`).
pub fn bindings() -> Vec<gpui::KeyBinding> {
    use gpui::KeyBinding as K;
    let c = Some("TextInput");
    vec![
        K::new("backspace", Backspace, c),
        K::new("delete", Delete, c),
        K::new("alt-backspace", DeleteWordLeft, c),
        K::new("ctrl-backspace", DeleteWordLeft, c),
        K::new("left", Left, c),
        K::new("right", Right, c),
        K::new("up", Up, c),
        K::new("down", Down, c),
        K::new("shift-left", SelectLeft, c),
        K::new("shift-right", SelectRight, c),
        K::new("shift-up", SelectUp, c),
        K::new("shift-down", SelectDown, c),
        K::new(ks("secondary-a"), SelectAll, c),
        K::new("alt-left", WordLeft, c),
        K::new("alt-right", WordRight, c),
        K::new("ctrl-left", WordLeft, c),
        K::new("ctrl-right", WordRight, c),
        K::new("alt-shift-left", SelectWordLeft, c),
        K::new("alt-shift-right", SelectWordRight, c),
        K::new("home", Home, c),
        K::new("end", End, c),
        K::new(ks("secondary-left"), Home, c),
        K::new(ks("secondary-right"), End, c),
        K::new(ks("secondary-up"), DocStart, c),
        K::new(ks("secondary-down"), DocEnd, c),
        K::new(ks("secondary-v"), Paste, c),
        K::new(ks("secondary-c"), Copy, c),
        K::new(ks("secondary-x"), Cut, c),
        K::new(ks("secondary-z"), Undo, c),
        K::new(ks("secondary-shift-z"), Redo, c),
        K::new("ctrl-y", Redo, c),
        K::new("tab", Indent, c),
        K::new("shift-home", SelectHome, c),
        K::new("shift-end", SelectEnd, c),
        K::new(ks("secondary-shift-left"), SelectHome, c),
        K::new(ks("secondary-shift-right"), SelectEnd, c),
        K::new("cmd-backspace", DeleteToLineStart, c),
        K::new("enter", Submit, c),
        K::new("shift-enter", Newline, c),
        K::new("alt-enter", Newline, c),
        K::new("escape", Escape, c),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_binding_parses() {
        for b in [
            "secondary-a",
            "secondary-shift-o",
            "secondary--",
            "secondary-,",
            "ctrl-left",
        ] {
            gpui::Keystroke::parse(ks(b)).unwrap();
        }
        // `KeyBinding::new` panics on a keystroke it cannot parse: build every binding the app installs.
        assert!(bindings().len() > 20);
        assert!(crate::app::bindings().len() > 15);
    }

    #[test]
    fn words_are_found_like_a_text_editor() {
        let t = "hello brave  new_world!";
        assert_eq!(word_left(t, t.len()), t.len() - 1);
        assert_eq!(word_left(t, t.len() - 1), 13);
        assert_eq!(word_left(t, 13), 6);
        assert_eq!(word_right(t, 0), 5);
        assert_eq!(word_right(t, 5), 11);
        assert_eq!(word_left("", 0), 0);
        assert_eq!(word_right("abc", 3), 3);
    }

    #[test]
    fn undo_and_redo_swap_states() {
        let (mut undo, mut redo) = (vec![("a".to_string(), 1..1)], vec![]);
        let (mut text, mut sel) = ("ab".to_string(), 2..2);
        assert!(step_history(&mut undo, &mut redo, &mut text, &mut sel));
        assert_eq!((text.as_str(), sel.clone()), ("a", 1..1));
        assert!(!step_history(&mut undo, &mut redo, &mut text, &mut sel));
        assert!(step_history(&mut redo, &mut undo, &mut text, &mut sel));
        assert_eq!((text.as_str(), sel.clone()), ("ab", 2..2));
        // A selection kept from a longer text is cut to the text it lands in.
        let mut undo = vec![("x".to_string(), 0..9)];
        assert!(step_history(&mut undo, &mut redo, &mut text, &mut sel));
        assert_eq!(sel, 0..1);
        assert_eq!(dots("héllo"), "•••••");
    }

    #[gpui::test]
    fn typing_editing_and_undo(cx: &mut gpui::TestAppContext) {
        let input = cx.new(|cx| TextInput::new(cx, "Ask"));
        input.update(cx, |i, cx| {
            i.edit(0..0, "héllo", cx);
            i.edit(i.sel.clone(), " world", cx);
            assert_eq!(i.text(), "héllo world");
            assert_eq!(i.from16(2), 3);
            assert_eq!(i.to16(3), 2);
            i.sel = 0..6;
            i.edit(i.sel.clone(), "", cx);
            assert_eq!(i.text(), " world");
        });
        input.update(cx, |i, cx| {
            let (t, s) = i.undo.pop().unwrap();
            i.text = t;
            i.sel = s;
            cx.notify();
            assert_eq!(i.text(), "héllo world");
            assert_eq!(i.line_start(8), 0);
        });
    }
}
