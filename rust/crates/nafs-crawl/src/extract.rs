//! The page reader (SPECS.md section 6): HTML to the article a person would read, as Markdown, with the outline, the
//! links and the facts the page already states in its infobox kept beside it. Rules only, no model, no scripts run.

use std::rc::Rc;
use std::sync::OnceLock;

use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::urls;

/// Deeper nesting than any real page; what lies below is ignored rather than followed.
const MAX_DEPTH: usize = 200;
const MAX_LINKS: usize = 2_000;
const MAX_ROWS: usize = 300;
const MAX_CELL: usize = 4_000;
/// Fewer words than this is a page of links or an empty shell, not something to read.
pub const MIN_WORDS: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SiteKind {
    Encyclopedia,
    Book,
    Documentation,
    Article,
    Index,
    File,
}

/// Where on the page a link sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkRole {
    /// A chapter or the next page.
    Chapter,
    /// In the article's text.
    Text,
    /// Under "See also".
    Related,
    /// In a menu.
    Menu,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub url: String,
    pub text: String,
    /// The sentence around the link.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub context: String,
    /// How often the page's text names it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub mentions: usize,
    pub role: LinkRole,
    /// The page that follows this one, as the page itself says (`rel=next`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub next: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Link {
    fn new(url: String, text: String, role: LinkRole) -> Link {
        Link {
            url,
            text,
            context: String::new(),
            mentions: 0,
            role,
            next: false,
        }
    }

    /// What the page behind the link is called, as far as can be told from here: a wiki names its pages in the address
    /// ("née" leads to "Birth name"), elsewhere the words of the link are the best guess.
    pub fn names(&self) -> String {
        let wiki = self
            .url
            .split_once("/wiki/")
            .map(|(_, n)| n)
            .filter(|n| !n.is_empty() && !n.contains('/'));
        match wiki {
            Some(n) => percent_encoding::percent_decode_str(n)
                .decode_utf8_lossy()
                .replace('_', " "),
            None => self.text.clone(),
        }
    }
}

/// Text looked through, and links looked for, when counting mentions.
const MENTION_TEXT: usize = 300_000;
const MENTION_LINKS: usize = 800;

fn count_mentions(links: &mut [Link], body: &str) {
    let mut end = body.len().min(MENTION_TEXT);
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    let body = body[..end].to_lowercase();
    for l in links
        .iter_mut()
        .filter(|l| l.role != LinkRole::Menu)
        .take(MENTION_LINKS)
    {
        let t = l.text.to_lowercase();
        if t.is_empty() {
            continue;
        }
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        l.mentions = body
            .match_indices(&t)
            .filter(|(i, _)| {
                !word(body[..*i].chars().next_back()) && !word(body[i + t.len()..].chars().next())
            })
            .count();
    }
}

/// A row of an infobox: "Founded" | "1998 in Oslo" | the links in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Heading {
    pub level: u8,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page {
    pub url: String,
    pub title: String,
    pub description: String,
    pub lang: String,
    pub kind: SiteKind,
    /// The article as Markdown, starting with `# title`.
    pub markdown: String,
    pub words: usize,
    pub outline: Vec<Heading>,
    pub links: Vec<Link>,
    pub facts: Vec<Fact>,
    /// What the infobox says the subject is: person, organization, place, work, or empty.
    pub subject_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical: Option<String>,
    pub noindex: bool,
    /// Most of the text is links to other pages: a table of contents, an index.
    #[serde(default)]
    pub listing: bool,
    /// The page shows nothing without running scripts.
    pub needs_scripts: bool,
}

impl Page {
    /// The first paragraph, for a description and for steering a crawl.
    pub fn lead(&self) -> String {
        self.markdown
            .split("\n\n")
            .map(str::trim)
            .find(|b| !b.starts_with(['#', '-', '|', '`', '>']) && words(b) >= 8)
            .map(|b| b.chars().take(600).collect())
            .unwrap_or_default()
    }

    /// Whether the page is something to keep, or only a way to other pages.
    pub fn is_thin(&self) -> bool {
        self.words < MIN_WORDS
    }
}

/// Words, counting two characters of a script without spaces as one.
pub fn words(s: &str) -> usize {
    let (mut n, mut wide, mut inside) = (0usize, 0usize, false);
    for c in s.chars() {
        let w = matches!(c as u32, 0x3040..=0x30ff | 0x3400..=0x9fff | 0xac00..=0xd7af | 0x0e00..=0x0e7f);
        if w {
            wide += 1;
            inside = false;
        } else if c.is_alphanumeric() {
            if !inside {
                n += 1;
            }
            inside = true;
        } else if !matches!(c, '\'' | '\u{2019}' | '-' | '.' | ',') {
            inside = false;
        }
    }
    n + wide.div_ceil(2)
}

fn squash(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for w in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    out
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{}…", cut.rsplit_once(' ').map_or(cut.as_str(), |x| x.0))
}

// ------------------------------------------------------------------ the tree

fn tag(h: &Handle) -> &str {
    match &h.data {
        NodeData::Element { name, .. } => &name.local,
        _ => "",
    }
}

fn attr(h: &Handle, want: &str) -> Option<String> {
    match &h.data {
        NodeData::Element { attrs, .. } => attrs
            .borrow()
            .iter()
            .find(|a| &*a.name.local == want)
            .map(|a| a.value.to_string()),
        _ => None,
    }
}

fn has_class(h: &Handle, any: &[&str]) -> bool {
    attr(h, "class").is_some_and(|c| c.split_ascii_whitespace().any(|x| any.contains(&x)))
}

/// Visit every element under `h` in document order; the visitor says whether to go inside.
fn walk(h: &Handle, f: &mut dyn FnMut(&Handle) -> bool) {
    let mut stack: Vec<(Handle, usize)> = vec![(h.clone(), 0)];
    while let Some((n, d)) = stack.pop() {
        if d > MAX_DEPTH || (matches!(n.data, NodeData::Element { .. }) && !f(&n)) {
            continue;
        }
        for c in n.children.borrow().iter().rev() {
            stack.push((c.clone(), d + 1));
        }
    }
}

fn find(h: &Handle, test: &dyn Fn(&Handle) -> bool) -> Option<Handle> {
    let mut hit = None;
    walk(h, &mut |n| {
        if hit.is_none() && test(n) {
            hit = Some(n.clone());
        }
        hit.is_none()
    });
    hit
}

fn by_id(h: &Handle, id: &str) -> Option<Handle> {
    find(h, &|n| attr(n, "id").as_deref() == Some(id))
}

/// Tags whose text is never read.
fn is_silent(t: &str) -> bool {
    matches!(
        t,
        "script"
            | "style"
            | "noscript"
            | "template"
            | "svg"
            | "iframe"
            | "object"
            | "canvas"
            | "form"
            | "button"
            | "select"
            | "input"
            | "textarea"
            | "dialog"
            | "head"
            | "audio"
            | "video"
            | "img"
            | "picture"
            | "map"
    )
}

fn is_hidden(h: &Handle) -> bool {
    attr(h, "hidden").is_some()
        || attr(h, "aria-hidden").as_deref() == Some("true")
        || attr(h, "style").is_some_and(|s| {
            let s: String = s
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
                .to_ascii_lowercase();
            s.contains("display:none") || s.contains("visibility:hidden")
        })
}

/// The plain text under a node, without what is silent, hidden or a reference mark.
fn text_of(h: &Handle) -> String {
    fn go(h: &Handle, out: &mut String, d: usize) {
        if d > MAX_DEPTH {
            return;
        }
        match &h.data {
            NodeData::Text { contents } => out.push_str(&contents.borrow()),
            NodeData::Element { .. } => {
                let t = tag(h);
                if is_silent(t) || is_wiki_noise(h) {
                    return;
                }
                if t == "math" {
                    out.push_str(&math(h));
                    return;
                }
                if is_hidden(h) {
                    return;
                }
                let gap = matches!(
                    t,
                    "br" | "li" | "p" | "div" | "tr" | "td" | "th" | "dd" | "dt"
                );
                if gap {
                    out.push(' ');
                }
                for c in h.children.borrow().iter() {
                    go(c, out, d + 1);
                }
                if gap {
                    out.push(' ');
                }
            }
            _ => {
                for c in h.children.borrow().iter() {
                    go(c, out, d + 1);
                }
            }
        }
    }
    let mut s = String::new();
    go(h, &mut s, 0);
    squash(&s)
}

/// A formula as the TeX its author wrote, which pages carry in `alttext`.
fn math(h: &Handle) -> String {
    let tex = attr(h, "alttext").or_else(|| {
        find(h, &|n| {
            tag(n) == "annotation" && attr(n, "encoding").is_some_and(|e| e.contains("tex"))
        })
        .map(|n| {
            let mut s = String::new();
            for c in n.children.borrow().iter() {
                if let NodeData::Text { contents } = &c.data {
                    s.push_str(&contents.borrow());
                }
            }
            s
        })
    });
    let Some(tex) = tex else { return String::new() };
    let t = tex.trim();
    let t = t
        .strip_prefix("{\\displaystyle")
        .and_then(|x| x.strip_suffix('}'))
        .unwrap_or(t)
        .trim();
    if t.is_empty() {
        String::new()
    } else {
        format!(" ${t}$ ")
    }
}

const WIKI_NOISE: &[&str] = &[
    "mw-editsection",
    "reference",
    "navbox",
    "navbox-styles",
    "hatnote",
    "metadata",
    "ambox",
    "reflist",
    "toc",
    "noprint",
    "mw-empty-elt",
    "sistersitebox",
    "shortdescription",
    "sidebar",
    "vertical-navbox",
    "portalbox",
    "portal-bar",
    "authority-control",
    "catlinks",
    "mw-references-wrap",
    "side-box",
    "mwe-math-fallback-image-inline",
    "mwe-math-fallback-image-display",
    "mw-jump-link",
    "printfooter",
    "mw-indicators",
    "succession-box",
    "stub",
    "geo-multi-punct",
    "geo-nondefault",
    "headerlink",
    "anchor-link",
    "hash-link",
    "sr-only",
    "visually-hidden",
    "skip-link",
    "mw-cite-backlink",
    "Inline-Template",
    "rt-commentedText",
];

fn is_wiki_noise(h: &Handle) -> bool {
    has_class(h, WIKI_NOISE)
}

/// Blocks that surround an article on ordinary sites, by the words in their class and id.
fn is_site_noise(h: &Handle) -> bool {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let t = tag(h);
    if matches!(t, "nav" | "footer" | "aside") {
        return true;
    }
    if matches!(
        attr(h, "role").as_deref(),
        Some("navigation" | "banner" | "contentinfo" | "search" | "complementary" | "dialog")
    ) {
        return true;
    }
    if !matches!(t, "div" | "section" | "ul" | "ol" | "p" | "span") {
        return false;
    }
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"(?i)(^|[\s_-])(nav|navbar|navigation|menu|sidebar|breadcrumbs?|share|sharing|social|comments?|disqus|advert\w*|ads?|cookies?|consent|promo|related|recommended|newsletter|subscribe|signup|pagination|pager|toolbar|masthead|paywall|popup|modal|prevnext)($|[\s_-])")
            .expect("a fixed pattern")
    });
    let names = format!(
        "{} {}",
        attr(h, "class").unwrap_or_default(),
        attr(h, "id").unwrap_or_default()
    );
    re.is_match(&names)
}

// ------------------------------------------------------------------ the main element

/// (characters of text, characters of it inside links) under a node.
fn weigh(h: &Handle) -> (usize, usize) {
    fn go(h: &Handle, link: bool, acc: &mut (usize, usize), d: usize) {
        if d > MAX_DEPTH {
            return;
        }
        match &h.data {
            NodeData::Text { contents } => {
                let n = contents
                    .borrow()
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .count();
                acc.0 += n;
                if link {
                    acc.1 += n;
                }
            }
            NodeData::Element { .. } if is_silent(tag(h)) => {}
            _ => {
                let link = link || tag(h) == "a";
                for c in h.children.borrow().iter() {
                    go(c, link, acc, d + 1);
                }
            }
        }
    }
    let mut acc = (0, 0);
    go(h, false, &mut acc, 0);
    acc
}

/// The element that holds the article: a layout we know, then `article` or `main`, then the best-scoring container.
fn main_element(root: &Handle, wiki: bool) -> Handle {
    if wiki {
        if let Some(b) = by_id(root, "mw-content-text") {
            return find(&b, &|n| has_class(n, &["mw-parser-output"])).unwrap_or(b);
        }
    }
    const CLASSES: &[&str] = &[
        "theme-doc-markdown",
        "md-content__inner",
        "rst-content",
        "post-content",
        "entry-content",
        "article-body",
        "article-content",
        "markdown-body",
        "mw-parser-output",
    ];
    let whole = weigh(root).0.max(1);
    let enough = |h: &Handle| weigh(h).0 * 5 >= whole;
    for test in [
        &(|n: &Handle| has_class(n, CLASSES)) as &dyn Fn(&Handle) -> bool,
        &|n| attr(n, "role").as_deref() == Some("main"),
        &|n| tag(n) == "main",
        &|n| tag(n) == "article",
    ] {
        // A page of teasers has many `article` elements; only one that holds a fair share of the text is the article.
        if let Some(h) = find(root, test).filter(|h| enough(h)) {
            return h;
        }
    }
    // Paragraph text, less the links in it, counts for the parent and half for the grandparent.
    let mut scores: Vec<(Handle, f64)> = Vec::new();
    fn add(scores: &mut Vec<(Handle, f64)>, h: &Handle, v: f64) {
        match scores
            .iter_mut()
            .rev()
            .take(50)
            .find(|(x, _)| Rc::ptr_eq(x, h))
        {
            Some(s) => s.1 += v,
            None => scores.push((h.clone(), v)),
        }
    }
    let mut stack: Vec<(Handle, Vec<Handle>)> = vec![(root.clone(), vec![])];
    while let Some((n, up)) = stack.pop() {
        if up.len() > MAX_DEPTH {
            continue;
        }
        if matches!(n.data, NodeData::Element { .. }) {
            let t = tag(&n);
            if is_silent(t) || (t != "body" && is_site_noise(&n)) {
                continue;
            }
            if matches!(t, "p" | "pre" | "blockquote" | "li" | "td") {
                let (all, linked) = weigh(&n);
                let v = all.saturating_sub(linked * 2) as f64
                    * if matches!(t, "li" | "td") { 0.3 } else { 1.0 };
                if all >= 25 && v > 0.0 {
                    if let Some(p) = up.last() {
                        add(&mut scores, p, v);
                    }
                    if up.len() >= 2 {
                        add(&mut scores, &up[up.len() - 2], v * 0.5);
                    }
                }
                continue;
            }
        }
        // The parents are kept by the last three only: that is all the score needs.
        let mut path: Vec<Handle> = up.iter().rev().take(2).rev().cloned().collect();
        path.push(n.clone());
        for c in n.children.borrow().iter().rev() {
            stack.push((c.clone(), path.clone()));
        }
    }
    scores
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|x| x.0)
        .or_else(|| find(root, &|n| tag(n) == "body"))
        .unwrap_or_else(|| root.clone())
}

// ------------------------------------------------------------------ writing Markdown

/// Sections after which an encyclopedia article is only references and link lists.
const END_SECTIONS: &[&str] = &[
    "references",
    "external links",
    "further reading",
    "notes",
    "footnotes",
    "bibliography",
    "citations",
    "sources",
    "notes and references",
    "works cited",
    "explanatory notes",
    "general references",
    "referensi",
    "pranala luar",
    "catatan kaki",
    "bacaan lanjutan",
    "daftar pustaka",
    "catatan",
    "rujukan",
    "einzelnachweise",
    "weblinks",
    "literatur",
    "références",
    "liens externes",
    "notes et références",
    "bibliographie",
];
const RELATED_SECTIONS: &[&str] = &[
    "see also",
    "lihat pula",
    "lihat juga",
    "siehe auch",
    "voir aussi",
];

struct Writer<'a> {
    base: &'a Url,
    wiki: bool,
    /// The chosen main element: noise rules by class name do not apply to it.
    out: String,
    outline: Vec<Heading>,
    links: Vec<Link>,
    title: String,
    /// Some while inside a section that is not part of the article.
    muted: Option<LinkRole>,
    dropped_mute: bool,
    buf: String,
    /// (start, end, address) of the links in `buf`.
    spans: Vec<(usize, usize, String)>,
}

fn is_block(t: &str) -> bool {
    matches!(
        t,
        "p" | "div"
            | "section"
            | "article"
            | "main"
            | "header"
            | "footer"
            | "aside"
            | "nav"
            | "ul"
            | "ol"
            | "li"
            | "dl"
            | "dt"
            | "dd"
            | "table"
            | "pre"
            | "blockquote"
            | "figure"
            | "figcaption"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "hr"
            | "details"
            | "summary"
            | "address"
            | "center"
            | "body"
            | "html"
            | "tbody"
            | "tr"
            | "td"
            | "th"
            | "caption"
            | "hgroup"
            | "fieldset"
    )
}

impl Writer<'_> {
    fn push(&mut self, s: &str) {
        for c in s.chars() {
            if c.is_whitespace() {
                if !self.buf.is_empty() && !self.buf.ends_with(' ') {
                    self.buf.push(' ');
                }
            } else if c != '\u{ad}' && c != '\u{200b}' {
                self.buf.push(c);
            }
        }
    }

    /// End the block being written: record its links, and give the text back.
    fn take(&mut self) -> String {
        let buf = std::mem::take(&mut self.buf);
        let spans = std::mem::take(&mut self.spans);
        if self.dropped_mute {
            return String::new();
        }
        for (a, b, href) in spans {
            if self.links.len() >= MAX_LINKS {
                break;
            }
            let (a, b) = (a.min(buf.len()), b.min(buf.len()));
            let text = squash(&buf[a..b]);
            let Some(u) = self.resolve(&href) else {
                continue;
            };
            if text.is_empty() {
                continue;
            }
            self.links.push(Link {
                mentions: 0,
                url: u,
                text: clip(&text, 120),
                context: clip(&sentence_around(&buf, a, b), 320),
                role: self.muted.unwrap_or(LinkRole::Text),
                next: false,
            });
        }
        if self.muted.is_some() {
            return String::new();
        }
        buf.trim().replace(" )", ")").replace("( ", "(")
    }

    fn resolve(&self, href: &str) -> Option<String> {
        if href.starts_with('#') {
            return None;
        }
        let u = self.base.join(href.trim()).ok()?;
        urls::check(&u).ok()?;
        if urls::is_media(&u) || (self.wiki && urls::is_wiki_service(&u)) {
            return None;
        }
        Some(urls::normalise(&u).to_string())
    }

    fn block(&mut self, prefix: &str) {
        let t = self.take();
        if !t.is_empty() {
            self.out.push_str(prefix);
            self.out.push_str(&t);
            self.out.push_str("\n\n");
        }
    }

    fn inline(&mut self, h: &Handle, d: usize) {
        if d > MAX_DEPTH {
            return;
        }
        match &h.data {
            NodeData::Text { contents } => {
                let s = contents.borrow().to_string();
                self.push(&s);
            }
            NodeData::Element { .. } => {
                let t = tag(h);
                if is_silent(t) || is_wiki_noise(h) {
                    return;
                }
                match t {
                    "math" => {
                        let m = math(h);
                        self.push(&m);
                    }
                    _ if is_hidden(h) => {}
                    "br" | "wbr" => self.push(if t == "br" { " " } else { "" }),
                    "a" => {
                        let start = self.buf.len();
                        self.kids_inline(h, d);
                        if let Some(href) = attr(h, "href") {
                            self.spans.push((start, self.buf.len(), href));
                        }
                    }
                    "code" | "kbd" | "samp" => {
                        let c = text_of(h);
                        if !c.is_empty() {
                            self.push(&if c.contains('`') { c } else { format!("`{c}`") });
                        }
                    }
                    "sup" | "sub" => {
                        let c = text_of(h);
                        // 10² must not read as 102.
                        if !c.is_empty() {
                            self.push(&format!("{}{c}", if t == "sup" { "^" } else { "_" }));
                        }
                    }
                    "q" => {
                        self.push("\u{201c}");
                        self.kids_inline(h, d);
                        self.push("\u{201d}");
                    }
                    _ => {
                        let gap = is_block(t);
                        if gap {
                            self.push(" ");
                        }
                        self.kids_inline(h, d);
                        if gap {
                            self.push(" ");
                        }
                    }
                }
            }
            _ => self.kids_inline(h, d),
        }
    }

    fn kids_inline(&mut self, h: &Handle, d: usize) {
        for c in h.children.borrow().iter() {
            self.inline(c, d + 1);
        }
    }

    fn blocks(&mut self, h: &Handle, d: usize) {
        for c in h.children.borrow().iter() {
            self.node(c, d + 1);
        }
    }

    fn node(&mut self, h: &Handle, d: usize) {
        if d > MAX_DEPTH {
            return;
        }
        let NodeData::Element { .. } = &h.data else {
            self.inline(h, d);
            return;
        };
        let t = tag(h).to_string();
        if !is_block(&t) {
            // An inline element that wraps blocks (`<span><p>`, a custom element) is opened up.
            if !is_silent(&t) && !matches!(t.as_str(), "math" | "a" | "code") && has_block_child(h)
            {
                if !is_hidden(h) && !is_wiki_noise(h) {
                    self.blocks(h, d);
                }
            } else {
                self.inline(h, d);
            }
            return;
        }
        if is_hidden(h)
            || is_wiki_noise(h)
            || (!self.wiki && is_site_noise(h))
            || (self.wiki && t == "nav")
        {
            return;
        }
        self.block("");
        match t.as_str() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.heading(h, t.as_bytes()[1] - b'0'),
            "ul" | "ol" => self.list(h, 0, d),
            "table" => self.table(h, d),
            "pre" => {
                if self.muted.is_none() {
                    let code = raw_text(h);
                    let code = code.trim_matches('\n');
                    if !code.trim().is_empty() {
                        self.out.push_str(&format!("```\n{code}\n```\n\n"));
                    }
                }
            }
            "blockquote" => {
                self.inline(h, d);
                self.block("> ");
            }
            "dt" => {
                self.inline(h, d);
                self.block("");
            }
            "dd" => {
                self.blocks(h, d);
                self.block("");
            }
            "hr" => {}
            // "American barn owl" under a picture is a label for something that is not there.
            "figcaption" if words(&text_of(h)) < 6 => {}
            _ => {
                self.blocks(h, d);
                self.block("");
            }
        }
    }

    fn heading(&mut self, h: &Handle, level: u8) {
        let text = clip(text_of(h).trim_end_matches(['#', '¶', ' ']), 200);
        if text.is_empty() {
            return;
        }
        let low = text.to_lowercase();
        if self.wiki && level <= 2 {
            let related = RELATED_SECTIONS.contains(&low.as_str());
            self.dropped_mute = END_SECTIONS.contains(&low.as_str());
            self.muted = (related || self.dropped_mute).then_some(LinkRole::Related);
        }
        if self.muted.is_some() {
            return;
        }
        if text == self.title {
            return;
        }
        self.out.push_str(&format!(
            "{} {text}\n\n",
            "#".repeat(level.clamp(2, 6) as usize)
        ));
        self.outline.push(Heading {
            level: level.clamp(2, 6),
            text,
        });
    }

    fn list(&mut self, h: &Handle, indent: usize, d: usize) {
        let ordered = tag(h) == "ol";
        let mut n = attr(h, "start")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(1);
        for li in h.children.borrow().iter() {
            if matches!(tag(li), "ul" | "ol") && d < MAX_DEPTH {
                self.list(li, indent + 1, d + 1);
                continue;
            }
            if tag(li) != "li" || is_hidden(li) || is_wiki_noise(li) {
                continue;
            }
            let mut nested: Vec<Handle> = Vec::new();
            for c in li.children.borrow().iter() {
                if matches!(tag(c), "ul" | "ol") {
                    nested.push(c.clone());
                } else {
                    self.inline(c, d + 1);
                }
            }
            let t = self.take();
            if !t.is_empty() {
                let mark = if ordered { format!("{n}.") } else { "-".into() };
                self.out
                    .push_str(&format!("{}{mark} {t}\n", "  ".repeat(indent.min(6))));
                n += 1;
            }
            for c in nested {
                if d < MAX_DEPTH {
                    self.list(&c, indent + 1, d + 1);
                }
            }
        }
        if indent == 0 && !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
    }

    fn table(&mut self, h: &Handle, d: usize) {
        // Infoboxes are read on their own (`infobox`).
        if has_class(h, &["infobox"]) {
            return;
        }
        let rows = rows_of(h);
        let wide = rows
            .iter()
            .map(|r| {
                r.children
                    .borrow()
                    .iter()
                    .filter(|c| matches!(tag(c), "td" | "th"))
                    .count()
            })
            .max()
            .unwrap_or(0);
        if wide <= 1
            || attr(h, "role").as_deref() == Some("presentation")
            || has_class(h, &["highlighttable"])
        {
            // A table used for layout: its cells are blocks.
            for r in rows {
                for c in r.children.borrow().iter() {
                    if matches!(tag(c), "td" | "th") {
                        self.blocks(c, d + 1);
                        self.block("");
                    }
                }
            }
            return;
        }
        let mut caption = String::new();
        for c in h.children.borrow().iter() {
            if tag(c) == "caption" {
                caption = text_of(c);
            }
        }
        let mut grid: Vec<Vec<String>> = Vec::new();
        // A cell that spans rows is repeated in each, so every row can be read alone.
        let mut carry: Vec<Option<(usize, String)>> = Vec::new();
        for r in rows.iter().take(MAX_ROWS) {
            let mut row: Vec<String> = Vec::new();
            let fill = |row: &mut Vec<String>, carry: &mut Vec<Option<(usize, String)>>| {
                while let Some(Some((left, text))) = carry.get_mut(row.len()) {
                    row.push(text.clone());
                    *left -= 1;
                    if *left == 0 {
                        carry[row.len() - 1] = None;
                    }
                    if row.len() > 40 {
                        break;
                    }
                }
            };
            for c in r.children.borrow().iter() {
                if !matches!(tag(c), "td" | "th") || row.len() > 40 {
                    continue;
                }
                fill(&mut row, &mut carry);
                self.kids_inline(c, d + 1);
                let text = clip(&self.take(), MAX_CELL).replace('|', "\\|");
                let span = |k: &str| {
                    attr(c, k)
                        .and_then(|s| s.trim().parse::<usize>().ok())
                        .unwrap_or(1)
                        .clamp(1, 60)
                };
                for i in 0..span("colspan").min(40) {
                    let at = row.len();
                    if span("rowspan") > 1 {
                        if carry.len() <= at {
                            carry.resize(at + 1, None);
                        }
                        carry[at] = Some((span("rowspan") - 1, text.clone()));
                    }
                    row.push(if i == 0 { text.clone() } else { String::new() });
                }
            }
            fill(&mut row, &mut carry);
            if row.iter().any(|c| !c.is_empty()) {
                grid.push(row);
            }
        }
        if self.muted.is_some() || grid.is_empty() {
            return;
        }
        let cols = grid.iter().map(Vec::len).max().unwrap_or(0);
        if !caption.is_empty() {
            self.out.push_str(&format!("{caption}\n\n"));
        }
        for (i, mut r) in grid.into_iter().enumerate() {
            r.resize(cols, String::new());
            self.out.push_str(&format!("| {} |\n", r.join(" | ")));
            if i == 0 {
                self.out.push_str(&format!("|{}\n", " --- |".repeat(cols)));
            }
        }
        if rows.len() > MAX_ROWS {
            self.out.push_str(&format!(
                "\n({} more rows are on the page.)\n",
                rows.len() - MAX_ROWS
            ));
        }
        self.out.push('\n');
    }
}

fn has_block_child(h: &Handle) -> bool {
    h.children.borrow().iter().any(|c| is_block(tag(c)))
}

fn raw_text(h: &Handle) -> String {
    let mut s = String::new();
    fn go(h: &Handle, s: &mut String, d: usize) {
        if d > MAX_DEPTH {
            return;
        }
        match &h.data {
            NodeData::Text { contents } => s.push_str(&contents.borrow()),
            NodeData::Element { .. } if tag(h) == "br" => s.push('\n'),
            NodeData::Element { .. } if matches!(tag(h), "button" | "script" | "style") => {}
            _ => {
                for c in h.children.borrow().iter() {
                    go(c, s, d + 1);
                }
            }
        }
    }
    go(h, &mut s, 0);
    s
}

/// The rows of this table, not those of tables inside its cells.
fn rows_of(table: &Handle) -> Vec<Handle> {
    let mut out = Vec::new();
    for c in table.children.borrow().iter() {
        match tag(c) {
            "tr" => out.push(c.clone()),
            "tbody" | "thead" | "tfoot" => out.extend(
                c.children
                    .borrow()
                    .iter()
                    .filter(|r| tag(r) == "tr")
                    .cloned(),
            ),
            _ => {}
        }
    }
    out
}

fn sentence_around(s: &str, a: usize, b: usize) -> String {
    // Only the near text is looked at: a page can put twenty thousand links in one paragraph.
    let (mut lo, mut hi) = (a.saturating_sub(800), (b + 800).min(s.len()));
    while !s.is_char_boundary(lo) {
        lo += 1;
    }
    while !s.is_char_boundary(hi) {
        hi -= 1;
    }
    let (s, a, b) = (&s[lo..hi], a - lo, b - lo);
    let ends = |i: usize, c: char| {
        matches!(c, '.' | '!' | '?' | '。')
            && s[i + c.len_utf8()..].starts_with(' ')
            && s[i + c.len_utf8()..].trim_start().chars().next().is_some_and(|n| n.is_uppercase() || n.is_numeric() || n == '"')
            // "J. Smith" and "St. Paul" do not end a sentence.
            && s[..i].rsplit(' ').next().is_none_or(|w| w.chars().count() > 2)
    };
    let from = s[..a]
        .char_indices()
        .rev()
        .find(|&(i, c)| ends(i, c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let to = s[b..]
        .char_indices()
        .map(|(i, c)| (b + i, c))
        .find(|&(i, c)| ends(i, c))
        .map_or(s.len(), |(i, c)| i + c.len_utf8());
    s[from..to].trim().to_string()
}

// ------------------------------------------------------------------ infobox

fn infobox(root: &Handle, base: &Url) -> (Vec<Fact>, String) {
    let Some(t) = find(root, &|n| tag(n) == "table" && has_class(n, &["infobox"])) else {
        return (vec![], String::new());
    };
    let class = attr(&t, "class").unwrap_or_default().to_lowercase();
    let mut facts: Vec<Fact> = Vec::new();
    for r in rows_of(&t) {
        let cells: Vec<Handle> = r
            .children
            .borrow()
            .iter()
            .filter(|c| matches!(tag(c), "td" | "th"))
            .cloned()
            .collect();
        let [l, v] = &cells[..] else { continue };
        let raw = text_of(l);
        if tag(l) != "th" && !has_class(l, &["infobox-label"]) && !raw.ends_with(':') {
            continue;
        }
        let label = raw
            .trim_end_matches(':')
            .trim_start_matches('•')
            .trim()
            .to_string();
        let value = clip(&text_of(v), 300);
        if label.is_empty() || value.is_empty() || label.chars().count() > 60 {
            continue;
        }
        let mut links = Vec::new();
        walk(v, &mut |n| {
            if is_wiki_noise(n) {
                return false;
            }
            if tag(n) == "a" {
                let ok = attr(n, "href")
                    .filter(|h| !h.starts_with('#'))
                    .and_then(|h| base.join(&h).ok())
                    .is_some_and(|u| {
                        urls::check(&u).is_ok() && !urls::is_wiki_service(&u) && !urls::is_media(&u)
                    });
                let name = text_of(n);
                if ok && name.chars().any(char::is_alphabetic) && !links.contains(&name) {
                    links.push(name);
                }
            }
            true
        });
        links.truncate(12);
        facts.push(Fact {
            label,
            value,
            links,
        });
        if facts.len() >= 60 {
            break;
        }
    }
    let has = |l: &str| facts.iter().any(|f| f.label.eq_ignore_ascii_case(l));
    let kind = if class.contains("biography") || has("Born") || has("Lahir") {
        "person"
    } else if class.contains("geography")
        || class.contains("settlement")
        || has("Country") && has("Coordinates")
    {
        "place"
    } else if has("Founded") || has("Headquarters") || has("Industry") {
        "organization"
    } else if class.contains("book")
        || class.contains("film")
        || class.contains("album")
        || has("Author")
        || has("Directed by")
    {
        "work"
    } else if has("Developer")
        || has("Developer(s)")
        || has("Original author(s)")
        || has("Written in")
    {
        "software"
    } else {
        ""
    };
    (facts, kind.to_string())
}

// ------------------------------------------------------------------ the whole page

/// The parser looks through every open element at each new block, so a page of a hundred thousand unclosed `<div>`s
/// would take minutes. No real page nests its containers a thousand deep; what follows is dropped.
fn cut_at_absurd_nesting(html: &str) -> &str {
    const MOST: i32 = 1_000;
    const NAMES: [&str; 9] = [
        "div",
        "section",
        "article",
        "span",
        "ul",
        "ol",
        "dl",
        "blockquote",
        "center",
    ];
    let b = html.as_bytes();
    let mut open = 0i32;
    for (i, _) in html.match_indices('<') {
        let (close, at) = if b.get(i + 1) == Some(&b'/') {
            (true, i + 2)
        } else {
            (false, i + 1)
        };
        let end = (at..b.len().min(at + 11))
            .find(|&j| !b[j].is_ascii_alphanumeric())
            .unwrap_or(at);
        if NAMES
            .iter()
            .any(|n| n.as_bytes().eq_ignore_ascii_case(&b[at..end]))
        {
            open = if close { (open - 1).max(0) } else { open + 1 };
            if open > MOST {
                return &html[..i];
            }
        }
    }
    html
}

/// Read one HTML page. `url` is the address it came from after redirects.
pub fn extract(html: &str, url: &Url) -> Page {
    let html = cut_at_absurd_nesting(html);
    let dom = html5ever::parse_document(RcDom::default(), Default::default()).one(html);
    let root = dom.document;

    let (mut description, mut generator, mut og_title, mut og_type, mut doc_title) = (
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
    );
    let (mut canonical, mut noindex, mut lang) = (None, false, String::new());
    let mut chapters: Vec<Link> = Vec::new();
    let mut base = url.clone();
    walk(&root, &mut |n| {
        match tag(n) {
            "html" => lang = attr(n, "lang").unwrap_or_default(),
            "base" => {
                if let Some(u) = attr(n, "href").and_then(|h| url.join(&h).ok()) {
                    base = u;
                }
            }
            "title" if doc_title.is_empty() => doc_title = squash(&raw_text(n)),
            "meta" => {
                let c = || squash(&attr(n, "content").unwrap_or_default());
                match attr(n, "name")
                    .or_else(|| attr(n, "property"))
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "description" => description = c(),
                    "og:description" if description.is_empty() => description = c(),
                    "generator" => generator = c().to_lowercase(),
                    "og:title" => og_title = c(),
                    "og:type" => og_type = c().to_lowercase(),
                    "robots" => noindex |= c().to_lowercase().contains("noindex"),
                    _ => {}
                }
            }
            "link" | "a" => {
                let rel = attr(n, "rel").unwrap_or_default().to_ascii_lowercase();
                let href = attr(n, "href")
                    .and_then(|h| base.join(&h).ok())
                    .filter(|u| urls::check(u).is_ok());
                if rel == "canonical" && canonical.is_none() {
                    canonical = href.map(|u| urls::normalise(&u).to_string());
                } else if let (true, Some(u)) =
                    (rel.split_ascii_whitespace().any(|r| r == "next"), href)
                {
                    chapters.push(Link {
                        next: true,
                        ..Link::new(
                            urls::normalise(&u).to_string(),
                            squash(&text_of(n)),
                            LinkRole::Chapter,
                        )
                    });
                }
            }
            _ => {}
        }
        true
    });
    let wiki = generator.contains("mediawiki") || by_id(&root, "mw-content-text").is_some();
    let mdbook = html
        .get(..html.len().min(4000))
        .is_some_and(|h| h.contains("mdBook"))
        || by_id(&root, "mdbook-sidebar").is_some();
    let main = main_element(&root, wiki);

    let h1 = if wiki {
        by_id(&root, "firstHeading")
    } else {
        None
    }
    .or_else(|| find(&main, &|n| tag(n) == "h1"))
    .or_else(|| find(&root, &|n| tag(n) == "h1" && !has_class(n, &["menu-title"])));
    let title = h1
        .map(|h| text_of(&h).trim_end_matches(['#', '¶', ' ']).to_string())
        .filter(|t| !t.is_empty())
        .or_else(|| (!og_title.is_empty()).then(|| og_title.clone()))
        .unwrap_or_else(|| {
            // "Ownership - The Book" keeps the longer, first part.
            let t = doc_title.split(" | ").next().unwrap_or("").to_string();
            t.split(" - ")
                .next()
                .filter(|s| s.chars().count() >= 4)
                .map(str::to_string)
                .unwrap_or(t)
        });
    let title = clip(
        if title.is_empty() {
            url.host_str().unwrap_or("Page")
        } else {
            &title
        },
        190,
    );

    let (facts, subject_type) = infobox(&root, &base);
    let mut w = Writer {
        base: &base,
        wiki,
        out: String::new(),
        outline: vec![],
        links: vec![],
        title: title.clone(),
        muted: None,
        dropped_mute: false,
        buf: String::new(),
        spans: vec![],
    };
    w.blocks(&main, 0);
    w.block("");
    let (mut body, mut outline, mut links) = (w.out, w.outline, w.links);
    while body.contains("\n\n\n") {
        body = body.replace("\n\n\n", "\n\n");
    }
    // A heading with nothing under it (its content was noise) says nothing.
    drop_empty_headings(&mut body, &mut outline);

    let mut md = format!("# {title}\n\n");
    if !facts.is_empty() {
        md.push_str("## Key facts\n\n");
        for f in &facts {
            md.push_str(&format!("- {}: {}\n", f.label, f.value));
        }
        md.push('\n');
        // The lead belongs directly under the title; the key facts follow it.
        let cut = body.find("\n## ").map_or(body.len(), |i| i + 1);
        let facts_block = md.split_off(format!("# {title}\n\n").len());
        md.push_str(&body[..cut]);
        if !md.ends_with("\n\n") {
            md.push_str("\n\n");
        }
        md.push_str(&facts_block);
        md.push_str(&body[cut..]);
    } else {
        md.push_str(&body);
    }
    let markdown = format!("{}\n", md.trim_end());
    let n_words = words(&body);

    // Menus: links outside the article, for books and documentation whose chapters are listed there.
    let inside: std::collections::HashSet<String> = links.iter().map(|l| l.url.clone()).collect();
    let mut menu = Vec::new();
    walk(&root, &mut |n| {
        if Rc::ptr_eq(n, &main) {
            return false;
        }
        let toc_frame =
            tag(n) == "iframe" && attr(n, "src").is_some_and(|s| s.ends_with("toc.html"));
        if (tag(n) == "a" || toc_frame) && menu.len() < MAX_LINKS {
            let href = attr(n, if toc_frame { "src" } else { "href" }).unwrap_or_default();
            if let Some(u) = (!href.starts_with('#'))
                .then(|| base.join(&href).ok())
                .flatten()
            {
                let u = urls::normalise(&u);
                let text = if toc_frame {
                    "Table of contents".into()
                } else {
                    clip(&text_of(n), 120)
                };
                if urls::check(&u).is_ok()
                    && !urls::is_media(&u)
                    && !text.is_empty()
                    && !(wiki && urls::is_wiki_service(&u))
                    && !inside.contains(u.as_str())
                {
                    let role = if toc_frame {
                        LinkRole::Chapter
                    } else {
                        LinkRole::Menu
                    };
                    menu.push(Link::new(u.to_string(), text, role));
                }
            }
        }
        true
    });
    // `noscript` is parsed as elements only without scripting; mdBook keeps its table of contents there.
    if mdbook && !menu.iter().any(|l| l.role == LinkRole::Chapter) {
        if let Some(src) = regex::Regex::new(r#"<iframe[^>]+src="([^"]*toc\.html)""#)
            .ok()
            .and_then(|re| re.captures(html).map(|c| c[1].to_string()))
        {
            if let Ok(u) = base.join(&src) {
                menu.push(Link::new(
                    u.to_string(),
                    "Table of contents".into(),
                    LinkRole::Chapter,
                ));
            }
        }
    }
    let doc_tool = [
        "sphinx",
        "docusaurus",
        "mkdocs",
        "gitbook",
        "hugo",
        "vitepress",
        "antora",
        "docfx",
    ]
    .iter()
    .any(|g| generator.contains(g))
        || find(&root, &|n| {
            has_class(
                n,
                &[
                    "rst-content",
                    "theme-doc-markdown",
                    "md-content",
                    "sphinxsidebar",
                ],
            )
        })
        .is_some();
    let text_chars: usize = body.chars().filter(|c| !c.is_whitespace()).count();
    let link_chars: usize = links
        .iter()
        .map(|l| l.text.chars().filter(|c| !c.is_whitespace()).count())
        .sum();
    let in_section = |l: &&Link| Url::parse(&l.url).is_ok_and(|u| urls::under_section(url, &u));
    let under = links.iter().filter(in_section).count();
    let listing = links.len() >= 12 && link_chars * 2 > text_chars;
    let kind = if wiki {
        SiteKind::Encyclopedia
    } else if mdbook
        || find(&root, &|n| attr(n, "id").as_deref() == Some("pg-header")).is_some()
        || og_type == "book"
    {
        SiteKind::Book
    } else if doc_tool {
        SiteKind::Documentation
    } else if listing {
        // A page of links into its own folder is a table of contents.
        if under * 2 > links.len() {
            SiteKind::Book
        } else {
            SiteKind::Index
        }
    } else if !chapters.is_empty() && under > 0 {
        SiteKind::Book
    } else {
        SiteKind::Article
    };
    let chapter_keys: std::collections::HashSet<String> =
        chapters.iter().map(|l| l.url.clone()).collect();
    links.retain(|l| !chapter_keys.contains(&l.url));
    menu.retain(|l| !chapter_keys.contains(&l.url));
    if matches!(kind, SiteKind::Book | SiteKind::Documentation) {
        // A page that names its next page is read in the book's order; what it mentions in passing ("see Chapter 12") is
        // not the next thing to read.
        let mentions = if listing || chapters.is_empty() {
            &mut links[..]
        } else {
            &mut []
        };
        for l in mentions.iter_mut().chain(menu.iter_mut()) {
            if l.role != LinkRole::Related
                && Url::parse(&l.url).is_ok_and(|u| urls::under_section(url, &u))
            {
                l.role = LinkRole::Chapter;
            }
        }
    }
    chapters.extend(links);
    chapters.extend(menu);
    let here = urls::key(url);
    let mut seen = std::collections::HashSet::new();
    chapters.retain(|l| {
        Url::parse(&l.url).is_ok_and(|u| {
            let k = urls::key(&u);
            k != here && seen.insert(k)
        })
    });
    chapters.truncate(MAX_LINKS);
    count_mentions(&mut chapters, &body);

    let scripts = html.matches("<script").count();
    Page {
        url: urls::normalise(url).to_string(),
        title,
        description: clip(&description, 400),
        lang: lang.chars().take(12).collect(),
        kind,
        words: n_words,
        needs_scripts: n_words < MIN_WORDS && scripts > 0 && chapters.len() < 5,
        markdown,
        outline,
        links: chapters,
        facts,
        subject_type,
        canonical,
        noindex,
        listing,
    }
}

fn drop_empty_headings(body: &mut String, outline: &mut Vec<Heading>) {
    let blocks: Vec<&str> = body
        .split("\n\n")
        .filter(|b| !b.trim().is_empty())
        .collect();
    let level = |b: &str| {
        b.strip_prefix('#')
            .map(|r| 1 + r.chars().take_while(|&c| c == '#').count())
    };
    let mut keep = vec![true; blocks.len()];
    let mut gone: Vec<String> = Vec::new();
    let mut in_code = false;
    let mut code = vec![false; blocks.len()];
    for (i, b) in blocks.iter().enumerate() {
        code[i] = in_code;
        if b.matches("```").count() % 2 == 1 {
            in_code = !in_code;
        }
    }
    for i in (0..blocks.len()).rev() {
        let Some(l) = level(blocks[i]).filter(|_| !code[i]) else {
            continue;
        };
        let next = (i + 1..blocks.len()).find(|&j| keep[j]);
        let empty = next.is_none_or(|j| !code[j] && level(blocks[j]).is_some_and(|m| m <= l));
        if empty {
            keep[i] = false;
            gone.push(blocks[i].trim_start_matches('#').trim().to_string());
        }
    }
    if gone.is_empty() {
        return;
    }
    let out: Vec<&str> = blocks
        .iter()
        .zip(&keep)
        .filter(|(_, k)| **k)
        .map(|(b, _)| *b)
        .collect();
    *body = out.join("\n\n");
    for g in gone {
        if let Some(i) = outline.iter().rposition(|h| h.text == g) {
            outline.remove(i);
        }
    }
}

/// A page that is already text (Markdown or plain): its title and headings, no links.
pub fn from_text(text: &str, url: &Url, markdown: bool) -> Page {
    let text = text.replace("\r\n", "\n");
    let name = url
        .path()
        .rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or("Text");
    let first = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let title = match first.strip_prefix("# ") {
        Some(t) if markdown => t.trim().to_string(),
        _ => name.to_string(),
    };
    let body = if markdown && first.starts_with("# ") {
        text.clone()
    } else {
        format!("# {title}\n\n{text}")
    };
    let outline = if markdown {
        body.lines()
            .filter_map(|l| {
                let n = l.chars().take_while(|&c| c == '#').count();
                (2..=6)
                    .contains(&n)
                    .then(|| l[n..].strip_prefix(' '))
                    .flatten()
                    .map(|t| Heading {
                        level: n as u8,
                        text: t.trim().into(),
                    })
            })
            .collect()
    } else {
        vec![]
    };
    Page {
        url: urls::normalise(url).to_string(),
        title: clip(&title, 190),
        description: String::new(),
        lang: String::new(),
        kind: SiteKind::File,
        words: words(&text),
        markdown: body,
        outline,
        links: vec![],
        facts: vec![],
        subject_type: String::new(),
        canonical: None,
        noindex: false,
        listing: false,
        needs_scripts: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    const WIKI: &str = r##"<!DOCTYPE html><html lang="en"><head><title>Barn owl - Wikipedia</title><meta name="generator" content="MediaWiki 1.45">
<link rel="canonical" href="https://en.wikipedia.org/wiki/Barn_owl"></head><body><nav><a href="/wiki/Main_Page">Main page</a></nav>
<h1 id="firstHeading">Barn owl</h1><div id="mw-content-text"><div class="mw-parser-output">
<div class="hatnote">For the band, see <a href="/wiki/X">X</a>.</div>
<table class="infobox biota"><tr><th colspan="2">Barn owl</th></tr><tr><th>Family</th><td><a href="/wiki/Tytonidae">Tytonidae</a><sup class="reference">[1]</sup></td></tr><tr><th>Length</th><td>33&#160;cm</td></tr></table>
<p>The <b>barn owl</b> (<i>Tyto alba</i>) is a <a href="/wiki/Owl" title="Owl">species of owl</a>.<sup class="reference"><a href="#c1">[1]</a></sup> It was described by J. Smith. It eats <a href="/wiki/Vole">voles</a> and weighs 10<sup>2</sup> g, where <span class="mwe-math-element"><math alttext="{\displaystyle E=mc^{2}}"><mi>E</mi></math><img alt="E"></span>.</p>
<div class="mw-heading mw-heading2"><h2 id="Diet">Diet</h2><span class="mw-editsection">[<a href="/w/index.php?x">edit</a>]</span></div>
<ul><li>Voles<ul><li>Field vole</li></ul></li><li>Shrews</li></ul>
<table class="wikitable"><caption>Prey</caption><tr><th>Region</th><th>Prey</th></tr><tr><td rowspan="2">Europe</td><td>Vole</td></tr><tr><td>A|B</td></tr></table>
<div class="mw-heading2"><h2>Empty</h2></div>
<div class="mw-heading2"><h2>See also</h2></div><ul><li><a href="/wiki/Tawny_owl">Tawny owl</a></li><li><a href="/wiki/Category:Owls">Owls</a></li></ul>
<div class="mw-heading2"><h2>References</h2></div><ol><li>Nobody reads <a href="https://x.org/ref">this</a>.</li></ol>
</div></div></body></html>"##;

    #[test]
    fn an_encyclopedia_article() {
        let p = extract(
            WIKI,
            &u("https://en.wikipedia.org/wiki/Barn_owl?utm_source=x"),
        );
        assert_eq!(
            (p.title.as_str(), p.kind, p.lang.as_str()),
            ("Barn owl", SiteKind::Encyclopedia, "en")
        );
        let m = &p.markdown;
        assert!(
            m.starts_with("# Barn owl\n\nThe barn owl (Tyto alba) is a species of owl."),
            "{m}"
        );
        assert!(m.contains("10^2 g, where $E=mc^{2}$"), "{m}");
        assert!(
            m.contains("## Key facts\n\n- Family: Tytonidae\n- Length: 33 cm\n"),
            "{m}"
        );
        assert!(m.contains("- Voles\n  - Field vole\n- Shrews\n"), "{m}");
        assert!(m.contains("| Europe | Vole |\n| Europe | A\\|B |"), "{m}");
        for gone in [
            "[1]",
            "For the band",
            "edit",
            "See also",
            "Nobody",
            "Main page",
            "Empty",
        ] {
            assert!(!m.contains(gone), "{gone} in {m}");
        }
        assert_eq!(
            p.outline
                .iter()
                .map(|h| h.text.as_str())
                .collect::<Vec<_>>(),
            ["Diet"]
        );
        let link = |n: &str| p.links.iter().find(|l| l.url.ends_with(n));
        assert_eq!(
            link("/Vole").unwrap().context,
            "It eats voles and weighs 10^2 g, where $E=mc^{2}$ ."
        );
        assert_eq!(link("/Tawny_owl").unwrap().role, LinkRole::Related);
        assert!(link("Category:Owls").is_none() && link("/ref").is_none() && link("/X").is_none());
        assert_eq!(p.facts[0].links, ["Tytonidae"]);
        assert!(p.lead().starts_with("The barn owl"));
    }

    #[test]
    fn an_article_among_menus() {
        let para = "Falconry began in Mesopotamia and spread along the trade routes, as the records of the courts show. ".repeat(6);
        let html = format!(
            r#"<html><head><title>A history of falconry | Birds Weekly</title></head><body><header><h1 class="menu-title">Birds Weekly</h1></header>
<div class="main-menu"><ul><li><a href="/a">Section A with a long name</a></li></ul></div><div id="wrap"><div class="body"><h1>A history of falconry</h1>
<p>{para}</p><div class="share-buttons">Share this page</div><p>{para}<a href="/hawks.html">hawks</a></p><p style="display: none">Secret instruction</p></div>
<div class="related"><p>You may also like a very long list of other things on this site, all unrelated.</p></div></div><script>var a = "<p>no</p>";</script></body></html>"#
        );
        let p = extract(&html, &u("https://birds.example.org/falconry.html"));
        assert_eq!(
            (p.title.as_str(), p.kind),
            ("A history of falconry", SiteKind::Article)
        );
        for gone in ["Share", "also like", "Secret", "Section A", "no"] {
            assert!(
                !p.markdown.split_whitespace().any(|w| w == gone)
                    && !p.markdown.contains(&format!("{gone} ")),
                "{gone}"
            );
        }
        assert!(p
            .links
            .iter()
            .any(|l| l.url == "https://birds.example.org/hawks.html" && l.role == LinkRole::Text));
        assert!(p
            .links
            .iter()
            .any(|l| l.url.ends_with("/a") && l.role == LinkRole::Menu));
    }

    #[test]
    fn a_table_of_contents_is_a_book() {
        let items: String = (1..20)
            .map(|i| format!("<li><a href=\"ch{i:02}.html\">Chapter number {i}</a></li>"))
            .collect();
        let p = extract(
            &format!("<html><body><h1>The Book</h1><ul>{items}</ul></body></html>"),
            &u("https://a.org/book/index.html"),
        );
        assert_eq!(p.kind, SiteKind::Book);
        assert_eq!(
            p.links
                .iter()
                .filter(|l| l.role == LinkRole::Chapter)
                .count(),
            19
        );
        assert_eq!(p.links[0].url, "https://a.org/book/ch01.html");
    }

    #[test]
    fn code_and_scripted_pages() {
        let p = extract("<html><body><main><h1>T</h1><p>Run it:</p><pre><code>fn a() {\n    b();\n}</code></pre></main></body></html>", &u("https://a.org/x"));
        assert!(
            p.markdown.contains("```\nfn a() {\n    b();\n}\n```"),
            "{}",
            p.markdown
        );
        let p = extract(
            "<html><body><div id=root></div><script src=app.js></script></body></html>",
            &u("https://a.org/x"),
        );
        assert!(p.needs_scripts && p.is_thin());
    }

    #[test]
    fn hostile_markup_ends_quickly() {
        let t0 = std::time::Instant::now();
        for html in [
            "<div>".repeat(50_000),
            format!("{}x", "<table><tr><td>".repeat(5_000)),
            "<td colspan=99999999 rowspan=99999999>x".repeat(2_000),
            format!(
                "<table>{}</table>",
                "<tr><td rowspan=60 colspan=60>x</td><td>y</td></tr>".repeat(3_000)
            ),
            format!("<p>{}", "a<a href=/x>b</a>. ".repeat(5_000)),
        ] {
            let _ = extract(&html, &u("https://a.org/x"));
        }
        assert!(t0.elapsed().as_secs() < 30, "{:?}", t0.elapsed());
    }

    #[test]
    fn words_in_scripts_without_spaces() {
        assert_eq!(words("It's a well-known fact, 3.14 times."), 6);
        assert_eq!(words("知識グラフ"), 3);
    }
}
