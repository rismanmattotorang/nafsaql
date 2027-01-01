//! The crawl (SPECS.md section 5): best-first, one request at a time, bounded in every direction.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::extract::{self, Link, LinkRole, Page, SiteKind};
use crate::fetch::{BoxFuture, Fetch, FetchError, Validators};
use crate::robots::Robots;
use crate::{urls, Criteria};

/// Addresses waiting to be read; the least promising are dropped beyond this.
const MAX_FRONTIER: usize = 5_000;
/// Skipped pages that are listed; the rest are only counted.
pub const MAX_SKIPS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// This page.
    #[default]
    Page,
    /// Pages under this address.
    Section,
    /// Pages this page links to in its text.
    Linked,
    /// Any page of this host.
    Site,
}

#[derive(Debug, Clone)]
pub struct Limits {
    pub max_pages: usize,
    pub max_depth: usize,
    pub delay_ms: u64,
    pub max_page_bytes: usize,
    pub max_file_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_pages: 20,
            max_depth: 1,
            delay_ms: 1_000,
            max_page_bytes: 10 << 20,
            max_file_bytes: 50 << 20,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Spec {
    pub start: Url,
    pub scope: Scope,
    pub limits: Limits,
    pub criteria: Criteria,
    /// What the links are compared with; empty means the start page's title and first paragraph.
    pub focus: String,
    /// Pages to take first, as the person or the plan chose them. They may be on another host.
    pub picks: Vec<String>,
    /// Take the start page and `picks` and nothing else.
    pub only_picks: bool,
    pub agent: String,
    /// Pages an earlier crawl stored, checked before new ones are looked for.
    pub known: Vec<Known>,
    /// Pages that must not be taken, by [`urls::key`], with the reason: held by another unit, or removed by the person.
    pub taken: HashMap<String, (Skip, String)>,
}

/// A page that is already stored.
#[derive(Debug, Clone, Default)]
pub struct Known {
    pub url: String,
    pub validators: Validators,
    pub links: Vec<Link>,
    pub depth: usize,
    /// Stored by the crawl that is being resumed: it is not fetched again.
    pub fresh: bool,
}

/// What a page was.
pub enum Content {
    Page(Box<Page>),
    /// A document file for the store's own readers.
    File {
        bytes: Vec<u8>,
        ext: &'static str,
    },
}

pub struct Item {
    pub url: Url,
    pub depth: usize,
    pub content: Content,
    pub validators: Validators,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    New,
    Changed,
    Unchanged,
}

pub trait Sink: Send + Sync {
    /// Store a page. An error is a reason to skip this page, not to end the crawl.
    fn keep<'a>(&'a self, item: Item) -> BoxFuture<'a, Result<Word, (Skip, String)>>;
    /// The server says a known page has not changed.
    fn unchanged<'a>(&'a self, url: &'a str) -> BoxFuture<'a, ()>;
    /// A known page does not exist any more.
    fn gone<'a>(&'a self, url: &'a str) -> BoxFuture<'a, ()>;
    fn progress<'a>(&'a self, p: &'a Progress) -> BoxFuture<'a, ()>;
    fn stopped(&self) -> bool;
}

/// How close texts are to a subject, 0 to 1.
pub trait Score: Send + Sync {
    fn score<'a>(&'a self, focus: &'a str, texts: &'a [String]) -> BoxFuture<'a, Vec<f32>>;
    /// False when the numbers only order links and must not be held against the person's lowest relevance.
    fn measures(&self) -> bool;
}

/// Shared words, for when the embedder is off.
pub struct SharedWords;

impl Score for SharedWords {
    fn score<'a>(&'a self, focus: &'a str, texts: &'a [String]) -> BoxFuture<'a, Vec<f32>> {
        let bag = |s: &str| -> HashSet<String> {
            s.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| w.chars().count() > 3)
                .map(str::to_string)
                .collect()
        };
        let f = bag(focus);
        let out = texts
            .iter()
            .map(|t| {
                let b = bag(t);
                if b.is_empty() {
                    0.0
                } else {
                    b.intersection(&f).count() as f32
                        / (b.len() as f32).sqrt()
                        / (f.len().max(1) as f32).sqrt()
                }
            })
            .collect();
        Box::pin(async move { out })
    }
    fn measures(&self) -> bool {
        false
    }
}

/// Links whose names a scorer is asked about; an encyclopedia article has a thousand, and the rest keep their own score.
const MAX_SCORED: usize = 48;
const MENTION_WEIGHT: f32 = 0.06;

/// How much each link is worth following for `focus`: how close the name of its page is, and how often this page
/// mentions it. Measured on two articles against the sentence around a link: the sentence put "Birth name" and
/// "Naturalization" first for Marie Curie, the names put Pierre Curie, radium and Irène Joliot-Curie first, in a sixth
/// of the time.
pub async fn rank(scorer: &dyn Score, focus: &str, links: &[&Link]) -> Vec<f32> {
    let names: Vec<String> = links.iter().map(|l| l.names()).collect();
    let words = SharedWords.score(focus, &names).await;
    let own: Vec<f32> = links
        .iter()
        .zip(&words)
        .map(|(l, w)| {
            let bonus = match l.role {
                LinkRole::Chapter => 0.3,
                LinkRole::Text => 0.0,
                LinkRole::Related => 0.05,
                LinkRole::Menu => -0.3,
            };
            w + bonus + MENTION_WEIGHT * (1.0 + l.mentions as f32).ln()
        })
        .collect();
    if !scorer.measures() {
        return own;
    }
    let mut best: Vec<usize> = (0..links.len()).collect();
    best.sort_by(|a, b| own[*b].total_cmp(&own[*a]).then(a.cmp(b)));
    best.truncate(MAX_SCORED);
    let close = scorer
        .score(
            focus,
            &best.iter().map(|i| names[*i].clone()).collect::<Vec<_>>(),
        )
        .await;
    if close.len() != best.len() {
        return own;
    }
    // What was not asked about ranks behind everything that was.
    let mut out: Vec<f32> = own.iter().map(|s| s - 2.0).collect();
    for (i, c) in best.into_iter().zip(close) {
        out[i] = own[i] - words[i] + c;
    }
    out
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub kept: usize,
    pub fetched: usize,
    pub waiting: usize,
    pub max_pages: usize,
    /// The address being read now.
    pub current: String,
}

/// Why a page was not kept (FR-P08).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skip {
    Robots,
    OutOfScope,
    Duplicate,
    Criteria,
    NoText,
    NeedsScripts,
    TooLarge,
    Type,
    Gone,
    Unreachable,
    Unreadable,
    /// The person removed this page from the pack.
    Removed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Skipped {
    pub url: String,
    pub reason: Skip,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Outcome {
    pub new: usize,
    pub changed: usize,
    pub unchanged: usize,
    pub gone: usize,
    pub skipped: Vec<Skipped>,
    pub skipped_total: usize,
    pub fetched: usize,
    pub stopped: bool,
    /// The start page could not be read; nothing else was tried.
    pub error: Option<String>,
}

impl Outcome {
    pub fn kept(&self) -> usize {
        self.new + self.changed + self.unchanged
    }
    fn skip(&mut self, url: &Url, reason: Skip, detail: impl Into<String>) {
        self.skipped_total += 1;
        if self.skipped.len() < MAX_SKIPS {
            self.skipped.push(Skipped {
                url: url.to_string(),
                reason,
                detail: detail.into(),
            });
        }
    }
}

struct Waiting {
    url: Url,
    depth: usize,
    score: f32,
    order: usize,
}

/// What a fetched body is, by its type and then by its name and first bytes.
pub enum BodyKind {
    Html,
    Markdown,
    Text,
    File(&'static str),
    Other,
}

pub fn body_kind(content_type: &str, url: &Url, body: &[u8]) -> BodyKind {
    let t = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let name = url.path().to_ascii_lowercase();
    let ext = name
        .rsplit('/')
        .next()
        .and_then(|f| f.rsplit_once('.'))
        .map_or("", |x| x.1);
    match t.as_str() {
        "text/html" | "application/xhtml+xml" => return BodyKind::Html,
        "text/markdown" | "text/x-markdown" => return BodyKind::Markdown,
        "application/pdf" => return BodyKind::File("pdf"),
        "application/epub+zip" => return BodyKind::File("epub"),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => {
            return BodyKind::File("docx")
        }
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => {
            return BodyKind::File("pptx")
        }
        "application/vnd.ms-powerpoint" => return BodyKind::File("ppt"),
        "application/x-tex" | "text/x-tex" => return BodyKind::File("tex"),
        _ => {}
    }
    if t.is_empty()
        || t == "text/plain"
        || t == "application/octet-stream"
        || t == "binary/octet-stream"
    {
        let by_name = match ext {
            "md" | "markdown" => Some(BodyKind::Markdown),
            "pdf" => Some(BodyKind::File("pdf")),
            "epub" => Some(BodyKind::File("epub")),
            "docx" => Some(BodyKind::File("docx")),
            "pptx" => Some(BodyKind::File("pptx")),
            "ppt" => Some(BodyKind::File("ppt")),
            "tex" => Some(BodyKind::File("tex")),
            _ => None,
        };
        if let Some(k) = by_name {
            return k;
        }
        if body.starts_with(b"%PDF-") {
            return BodyKind::File("pdf");
        }
        let head = String::from_utf8_lossy(&body[..body.len().min(512)])
            .trim_start()
            .to_ascii_lowercase();
        if head.starts_with("<!doctype html") || head.starts_with("<html") {
            return BodyKind::Html;
        }
        if !body.iter().take(4096).any(|b| *b == 0) {
            return BodyKind::Text;
        }
    }
    BodyKind::Other
}

/// The file name without its folder and ending, for a title and a word filter.
fn file_title(u: &Url) -> String {
    u.path()
        .rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or("file")
        .replace("%20", " ")
}

struct Hosts {
    robots: HashMap<String, Robots>,
    last: HashMap<String, Instant>,
}

impl Hosts {
    async fn robots(
        &mut self,
        f: &dyn Fetch,
        u: &Url,
        agent: &str,
        delay_ms: u64,
    ) -> Result<&Robots, FetchError> {
        let host = u.origin().ascii_serialization();
        if !self.robots.contains_key(&host) {
            let mut r = u.clone();
            r.set_path("/robots.txt");
            r.set_query(None);
            r.set_fragment(None);
            self.wait(u, delay_ms).await;
            let rules = match f.get(&r, &Validators::default(), 1 << 20).await {
                Ok(x) => Robots::parse(&String::from_utf8_lossy(&x.body), agent),
                Err(FetchError::Gone | FetchError::TooLarge | FetchError::Redirects) => {
                    Robots::allow_all()
                }
                Err(FetchError::Refused(s)) if (400..500).contains(&s) && s != 429 => {
                    Robots::allow_all()
                }
                Err(FetchError::Refused(_)) => Robots::deny_all(),
                Err(e) => return Err(e),
            };
            self.robots.insert(host.clone(), rules);
        }
        Ok(&self.robots[&host])
    }

    async fn wait(&mut self, u: &Url, delay_ms: u64) {
        let host = u.host_str().unwrap_or("").to_string();
        if let Some(t) = self.last.get(&host) {
            let d = Duration::from_millis(delay_ms);
            if t.elapsed() < d {
                tokio::time::sleep(d - t.elapsed()).await;
            }
        }
        self.last.insert(host, Instant::now());
    }
}

/// Fetch and read one page, for the preview. The address, robots.txt and size rules are those of a crawl.
pub async fn read_one(
    f: &dyn Fetch,
    start: &Url,
    agent: &str,
    limits: &Limits,
) -> Result<Item, String> {
    let mut hosts = Hosts {
        robots: HashMap::new(),
        last: HashMap::new(),
    };
    let robots = hosts
        .robots(f, start, agent, 0)
        .await
        .map_err(|e| sentence(&e.to_string()))?;
    if !robots.allowed(start) {
        return Err("The site's robots.txt asks programs not to read this page.".into());
    }
    let got = f
        .get(start, &Validators::default(), limits.max_file_bytes)
        .await
        .map_err(|e| sentence(&e.to_string()))?;
    // A redirect may lead to a page, or a host, with rules of its own.
    if urls::key(&got.url) != urls::key(start) {
        let robots = hosts
            .robots(f, &got.url, agent, 0)
            .await
            .map_err(|e| sentence(&e.to_string()))?;
        if !robots.allowed(&got.url) {
            return Err(
                "The address leads to a page that the site's robots.txt asks programs not to read."
                    .into(),
            );
        }
    }
    let content = read_body(&got.content_type, &got.url, got.body, limits)
        .map_err(|(_, why)| sentence(&why))?;
    Ok(Item {
        url: got.url,
        depth: 0,
        content,
        validators: got.validators,
    })
}

fn sentence(s: &str) -> String {
    let mut c = s.chars();
    let first = c
        .next()
        .map(|f| f.to_uppercase().collect::<String>())
        .unwrap_or_default();
    format!(
        "{first}{}{}",
        c.as_str(),
        if s.ends_with('.') { "" } else { "." }
    )
}

fn read_body(
    content_type: &str,
    url: &Url,
    body: Vec<u8>,
    limits: &Limits,
) -> Result<Content, (Skip, String)> {
    let kind = body_kind(content_type, url, &body);
    if !matches!(kind, BodyKind::File(_) | BodyKind::Other) && body.len() > limits.max_page_bytes {
        return Err((
            Skip::TooLarge,
            format!("the page is larger than {} MB", limits.max_page_bytes >> 20),
        ));
    }
    Ok(match kind {
        BodyKind::Html => Content::Page(Box::new(extract::extract(
            &crate::fetch::decode(&body, content_type),
            url,
        ))),
        BodyKind::Markdown => Content::Page(Box::new(extract::from_text(
            &crate::fetch::decode(&body, content_type),
            url,
            true,
        ))),
        BodyKind::Text => Content::Page(Box::new(extract::from_text(
            &crate::fetch::decode(&body, content_type),
            url,
            false,
        ))),
        BodyKind::File(ext) => Content::File { bytes: body, ext },
        BodyKind::Other => {
            let t = content_type.split(';').next().unwrap_or("").trim();
            return Err((
                Skip::Type,
                format!(
                    "files of the type {} are not read",
                    if t.is_empty() { "unknown" } else { t }
                ),
            ));
        }
    })
}

pub async fn crawl(spec: &Spec, f: &dyn Fetch, scorer: &dyn Score, sink: &dyn Sink) -> Outcome {
    let mut out = Outcome::default();
    let mut hosts = Hosts {
        robots: HashMap::new(),
        last: HashMap::new(),
    };
    let mut start = spec.start.clone();
    let mut focus = spec.focus.clone();
    let mut in_order = false;
    let mut seen: HashSet<String> = HashSet::from([urls::key(&start)]);
    let mut texts: HashSet<[u8; 32]> = HashSet::new();
    let known: HashMap<String, &Known> = spec
        .known
        .iter()
        .filter_map(|k| Some((urls::key(&Url::parse(&k.url).ok()?), k)))
        .collect();
    let picks: HashSet<String> = spec
        .picks
        .iter()
        .filter_map(|p| Url::parse(p).ok())
        .map(|u| urls::key(&u))
        .collect();
    let mut queue: Vec<Waiting> = vec![Waiting {
        url: start.clone(),
        depth: 0,
        score: f32::MAX,
        order: 0,
    }];
    let mut order = 1;
    let mut push = |queue: &mut Vec<Waiting>,
                    seen: &mut HashSet<String>,
                    url: Url,
                    depth: usize,
                    score: f32| {
        if urls::check(&url).is_ok() && seen.insert(urls::key(&url)) {
            queue.push(Waiting {
                url: urls::normalise(&url),
                depth,
                score,
                order,
            });
            order += 1;
        }
    };
    for k in &spec.known {
        if let Ok(u) = Url::parse(&k.url) {
            push(&mut queue, &mut seen, u, k.depth, 1_000.0);
        }
    }
    if spec.scope != Scope::Page || spec.only_picks {
        for p in &spec.picks {
            if let Ok(u) = Url::parse(p) {
                push(&mut queue, &mut seen, u, 1, 500.0);
            }
        }
    }
    let max_pages = spec.limits.max_pages.max(1);
    // Pages that are fetched and then not kept cost the site the same, so they are bounded too.
    let max_fetches = max_pages * 3 + 20;

    while out.kept() < max_pages && out.fetched < max_fetches && !queue.is_empty() {
        if sink.stopped() {
            out.stopped = true;
            break;
        }
        let best = (0..queue.len())
            .max_by(|&a, &b| {
                let (a, b) = (&queue[a], &queue[b]);
                a.score
                    .total_cmp(&b.score)
                    .then(b.depth.cmp(&a.depth))
                    .then(b.order.cmp(&a.order))
            })
            .expect("not empty");
        let w = queue.swap_remove(best);
        let first = w.order == 0;
        if let Some((reason, why)) = spec.taken.get(&urls::key(&w.url)).filter(|_| !first) {
            out.skip(&w.url, *reason, why.clone());
            continue;
        }
        let picked = picks.contains(&urls::key(&w.url));
        sink.progress(&Progress {
            kept: out.kept(),
            fetched: out.fetched,
            waiting: queue.len(),
            max_pages,
            current: w.url.to_string(),
        })
        .await;
        let stored = known.get(&urls::key(&w.url)).copied();

        let mut links: Vec<Link> = Vec::new();
        if let Some(k) = stored.filter(|k| k.fresh) {
            out.unchanged += 1;
            links = k.links.clone();
        } else {
            let fail = |out: &mut Outcome, reason: Skip, why: String| {
                out.skip(&w.url, reason, why.clone());
                if first {
                    out.error = Some(sentence(&why));
                }
            };
            let delay = match hosts
                .robots(f, &w.url, &spec.agent, spec.limits.delay_ms)
                .await
            {
                Ok(r) if !r.allowed(&w.url) => {
                    fail(
                        &mut out,
                        Skip::Robots,
                        "the site's robots.txt asks programs not to read this page".into(),
                    );
                    if first {
                        break;
                    } else {
                        continue;
                    }
                }
                Ok(r) => r.delay_ms.unwrap_or(0).max(spec.limits.delay_ms),
                Err(e) => {
                    fail(&mut out, Skip::Unreachable, e.to_string());
                    if first {
                        break;
                    } else {
                        continue;
                    }
                }
            };
            hosts.wait(&w.url, delay).await;
            out.fetched += 1;
            let validators = stored.map(|k| k.validators.clone()).unwrap_or_default();
            let got = match f.get(&w.url, &validators, spec.limits.max_file_bytes).await {
                Ok(g) => g,
                Err(e) => {
                    let reason = match &e {
                        FetchError::Gone => Skip::Gone,
                        FetchError::TooLarge => Skip::TooLarge,
                        _ => Skip::Unreachable,
                    };
                    if let (Skip::Gone, Some(k)) = (reason, stored) {
                        out.gone += 1;
                        sink.gone(&k.url).await;
                    }
                    fail(&mut out, reason, e.to_string());
                    // A start page that was stored before may have moved while its other pages are still there.
                    if first && spec.known.is_empty() {
                        break;
                    } else {
                        continue;
                    }
                }
            };
            let here = urls::normalise(&got.url);
            if urls::key(&here) != urls::key(&w.url) {
                // The redirect target must be allowed like any other page.
                let inside = first || picked || in_scope(spec.scope, &start, &here);
                let ok = match hosts
                    .robots(f, &here, &spec.agent, spec.limits.delay_ms)
                    .await
                {
                    Ok(r) => r.allowed(&here),
                    Err(_) => false,
                };
                if !ok || !inside {
                    let (r, why) = if ok {
                        (Skip::OutOfScope, "it leads to another place")
                    } else {
                        (Skip::Robots, "it leads to a page that robots.txt closes")
                    };
                    fail(&mut out, r, why.into());
                    if first {
                        break;
                    } else {
                        continue;
                    }
                }
                if !seen.insert(urls::key(&here)) && !first {
                    out.skip(
                        &w.url,
                        Skip::Duplicate,
                        "it leads to a page that is already listed",
                    );
                    continue;
                }
            }
            if first {
                start = here.clone();
            }
            if got.status == 304 {
                if let Some(k) = stored {
                    out.unchanged += 1;
                    sink.unchanged(&k.url).await;
                    links = k.links.clone();
                }
            } else {
                let content = match read_body(&got.content_type, &here, got.body, &spec.limits) {
                    Ok(c) => c,
                    Err((r, why)) => {
                        fail(&mut out, r, why);
                        if first {
                            break;
                        } else {
                            continue;
                        }
                    }
                };
                let mut item_url = here.clone();
                if let Content::Page(p) = &content {
                    if let Some(c) = p
                        .canonical
                        .as_deref()
                        .and_then(|c| Url::parse(c).ok())
                        .filter(|c| urls::same_host(c, &here))
                    {
                        if urls::key(&c) != urls::key(&here) {
                            if !seen.insert(urls::key(&c)) {
                                out.skip(
                                    &w.url,
                                    Skip::Duplicate,
                                    "it is another address of a page that is already listed",
                                );
                                continue;
                            }
                            item_url = c;
                        }
                    }
                    links = p.links.clone();
                    if first {
                        in_order = matches!(p.kind, SiteKind::Book | SiteKind::Documentation)
                            && matches!(spec.scope, Scope::Section | Scope::Site);
                        if focus.trim().is_empty() {
                            focus = if spec.criteria.about.is_empty() {
                                format!("{}. {}", p.title, p.lead())
                            } else {
                                spec.criteria.about.clone()
                            };
                        }
                    }
                }
                // A known page keeps the address it is stored under.
                if let Some(u) = stored.and_then(|k| Url::parse(&k.url).ok()) {
                    item_url = u;
                }
                let contents = in_order
                    && !first
                    && !picked
                    && stored.is_none()
                    && matches!(&content, Content::Page(p) if p.listing);
                if contents {
                    out.skip(&w.url, Skip::NoText, "it only lists the other pages");
                } else if let Some((r, why)) = refuse(
                    &content,
                    &item_url,
                    spec,
                    scorer,
                    first || picked,
                    &mut texts,
                    stored.is_some(),
                )
                .await
                {
                    out.skip(&w.url, r, why.clone());
                    if first && (spec.scope == Scope::Page || links.is_empty()) {
                        out.error = Some(sentence(&why));
                    }
                } else {
                    match sink
                        .keep(Item {
                            url: item_url,
                            depth: w.depth,
                            content,
                            validators: got.validators,
                        })
                        .await
                    {
                        Ok(Word::New) => out.new += 1,
                        Ok(Word::Changed) => out.changed += 1,
                        Ok(Word::Unchanged) => out.unchanged += 1,
                        Err((r, why)) => fail(&mut out, r, why),
                    }
                }
            }
        }

        if spec.scope == Scope::Page || spec.only_picks {
            continue;
        }
        if first && matches!(spec.scope, Scope::Section | Scope::Site) {
            // An unchanged start page is not read again; its stored links still say that it is part of a book.
            in_order |= links.iter().any(|l| l.next || l.role == LinkRole::Chapter);
        }
        sink.progress(&Progress {
            kept: out.kept(),
            fetched: out.fetched,
            waiting: queue.len(),
            max_pages,
            current: w.url.to_string(),
        })
        .await;
        let mut fresh: Vec<(Url, &Link)> = Vec::new();
        for l in &links {
            let Ok(u) = Url::parse(&l.url) else { continue };
            if l.next && in_order {
                // Already found through the table of contents: it is still the page that comes next.
                let k = urls::key(&u);
                if let Some(w) = queue.iter_mut().find(|w| urls::key(&w.url) == k) {
                    w.score = w.score.max(2.0);
                }
            }
            // A chapter reached from a chapter is not deeper in the site, only further in the book.
            let d = if l.role == LinkRole::Chapter && in_order {
                w.depth.max(1)
            } else {
                w.depth + 1
            };
            let wanted = match spec.scope {
                Scope::Linked => {
                    l.role != LinkRole::Menu
                        && l.text.chars().filter(|c| c.is_alphabetic()).count() >= 2
                }
                _ => true,
            };
            if d <= spec.limits.max_depth
                && wanted
                && !urls::is_media(&u)
                && in_scope(spec.scope, &start, &u)
                && !seen.contains(&urls::key(&u))
            {
                fresh.push((u, l));
            }
        }
        if fresh.is_empty() {
            continue;
        }
        let scores = if in_order {
            // The next page first, then the other chapters in their order, then what the text mentions.
            fresh
                .iter()
                .map(|(_, l)| {
                    if l.next {
                        2.0
                    } else if l.role == LinkRole::Chapter {
                        1.0
                    } else {
                        0.0
                    }
                })
                .collect()
        } else {
            rank(
                scorer,
                &focus,
                &fresh.iter().map(|x| x.1).collect::<Vec<_>>(),
            )
            .await
        };
        for ((u, l), score) in fresh.into_iter().zip(scores) {
            let d = if l.role == LinkRole::Chapter && in_order {
                w.depth.max(1)
            } else {
                w.depth + 1
            };
            push(&mut queue, &mut seen, u, d, score);
        }
        if queue.len() > MAX_FRONTIER {
            queue.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.order.cmp(&b.order)));
            queue.truncate(MAX_FRONTIER);
        }
    }
    sink.progress(&Progress {
        kept: out.kept(),
        fetched: out.fetched,
        waiting: queue.len(),
        max_pages,
        current: String::new(),
    })
    .await;
    out
}

fn in_scope(scope: Scope, start: &Url, u: &Url) -> bool {
    match scope {
        Scope::Page => false,
        Scope::Section => urls::under_section(start, u),
        Scope::Linked | Scope::Site => urls::same_host(start, u),
    }
}

/// Why a fetched page is not stored. The first page and the pages the person picked are not held to the criteria
/// (FR-P16); a page that was kept before is not dropped because a rule changed.
async fn refuse(
    c: &Content,
    url: &Url,
    spec: &Spec,
    scorer: &dyn Score,
    chosen: bool,
    texts: &mut HashSet<[u8; 32]>,
    stored: bool,
) -> Option<(Skip, String)> {
    match c {
        Content::File { bytes, .. } => {
            if !texts.insert(Sha256::digest(bytes).into()) {
                return Some((Skip::Duplicate, "the same file is already listed".into()));
            }
            let t = file_title(url).to_lowercase();
            let hit = spec
                .criteria
                .exclude
                .iter()
                .find(|w| crate::criteria::has_phrase(&t, &w.to_lowercase()));
            hit.filter(|_| !chosen && !stored)
                .map(|w| (Skip::Criteria, format!("its title has \u{201c}{w}\u{201d}")))
        }
        Content::Page(p) => {
            if p.needs_scripts {
                return Some((
                    Skip::NeedsScripts,
                    "the page shows its text only in a browser that runs scripts".into(),
                ));
            }
            if p.is_thin() {
                return Some((Skip::NoText, "the page has almost no text".into()));
            }
            if !texts.insert(Sha256::digest(p.markdown.as_bytes()).into()) {
                return Some((Skip::Duplicate, "the same text is already listed".into()));
            }
            if chosen || stored {
                return None;
            }
            let about = &spec.criteria.about;
            let relevance =
                if spec.criteria.min_relevance > 0.0 && !about.is_empty() && scorer.measures() {
                    scorer
                        .score(about, &[format!("{}. {}", p.title, p.lead())])
                        .await
                        .first()
                        .copied()
                } else {
                    None
                };
            spec.criteria
                .reject(&p.title, &p.url, &p.markdown, &p.lang, p.words, relevance)
                .map(|why| (Skip::Criteria, why))
        }
    }
}
