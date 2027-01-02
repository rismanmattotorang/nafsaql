//! Knowledge units (Phase 48, SPECS.md): the sources of a pack. A crawled unit is a web address with its pages; an
//! uploaded file is a unit of one document. This module holds their life cycle: preview, crawl, check for changes,
//! schedule, stop, delete, and the search limited to chosen units.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nafs_crawl::fetch::BoxFuture;
use nafs_crawl::{
    urls, Content, Criteria, CurlFetcher, Fetch, FetchError, Fetched, FetcherConfig, Item, Known,
    Limits, Outcome, Page, Plan, Progress, Scope, Score, Sink, Skip, Spec, Validators, Word,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use url::Url;

use crate::pagefacts::{read_sidecar, sidecar, Sidecar};
use crate::store::{first_string, rows, Document, NewDocument, Source};
use crate::{display_name, hex, Embedder, JobKind, Kb, KbError, Kind, Store};

/// Settings of web reading (`[crawl]`).
#[derive(Debug, Clone)]
pub struct CrawlConfig {
    pub user_agent: String,
    pub delay_ms: u64,
    /// The most pages one unit may ask for.
    pub max_pages: usize,
    pub max_page_mb: usize,
    pub max_file_mb: usize,
    pub timeout_s: u64,
    pub allow_private_hosts: Vec<String>,
}

impl Default for CrawlConfig {
    fn default() -> Self {
        CrawlConfig {
            user_agent: FetcherConfig::default().user_agent,
            delay_ms: 1_000,
            max_pages: 500,
            max_page_mb: 10,
            max_file_mb: 50,
            timeout_s: 30,
            allow_private_hosts: vec![],
        }
    }
}

impl CrawlConfig {
    /// The product name robots.txt rules are looked up by.
    fn agent(&self) -> String {
        self.user_agent
            .split(['/', ' '])
            .next()
            .unwrap_or("")
            .to_string()
    }
    fn limits(&self, max_pages: usize, max_depth: usize) -> Limits {
        Limits {
            max_pages,
            max_depth,
            delay_ms: self.delay_ms,
            max_page_bytes: self.max_page_mb << 20,
            max_file_bytes: self.max_file_mb.max(self.max_page_mb) << 20,
        }
    }
}

const MAX_DEPTH: usize = 5;
/// Units of one pack.
const MAX_UNITS: usize = 500;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Refresh {
    #[default]
    Manual,
    Daily,
    Weekly,
    Monthly,
}

impl Refresh {
    fn as_str(self) -> &'static str {
        match self {
            Refresh::Manual => "manual",
            Refresh::Daily => "daily",
            Refresh::Weekly => "weekly",
            Refresh::Monthly => "monthly",
        }
    }
}

/// What the person asked a crawl to take.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UnitPlan {
    pub scope: Scope,
    pub max_pages: usize,
    pub max_depth: usize,
    pub focus: String,
    /// Pages to take first; with `only_picks`, the only ones besides the start page.
    pub picks: Vec<String>,
    pub only_picks: bool,
    /// Also have the quick model read the pages for the knowledge graph.
    pub graph: bool,
    /// Pages the person removed: they do not come back.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dropped: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NewUnit {
    pub url: String,
    pub title: String,
    pub summary: String,
    #[serde(flatten)]
    pub plan: UnitPlan,
    pub refresh: Refresh,
}

/// Changes to a unit; what is absent stays.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UnitPatch {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub refresh: Option<Refresh>,
    pub max_pages: Option<usize>,
    pub graph: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Unit {
    pub id: String,
    pub kb: String,
    /// `web` or `file`.
    pub kind: &'static str,
    pub title: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// queued, crawling, ready, stopped, failed; a file has its document's state.
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub refresh: Refresh,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<UnitPlan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    /// How the last crawl ended: new, changed, unchanged, gone, and what was skipped with the reason.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_at: Option<String>,
    pub pages: usize,
    /// Pages still being read, or waiting for it.
    pub reading: usize,
    /// Pages that no longer exist at their source.
    pub gone: usize,
    pub passages: u64,
    pub embedded: u64,
    pub graphed: u64,
    pub chars: u64,
    pub bytes: u64,
}

#[derive(Deserialize)]
struct Row {
    id: String,
    url: String,
    title: String,
    #[serde(default)]
    summary: String,
    plan: String,
    #[serde(default)]
    progress: String,
    #[serde(default)]
    outcome: String,
    refresh: Refresh,
    status: String,
    error: Option<String>,
    created_at: String,
    checked_at: Option<String>,
    changed_at: Option<String>,
}

const FIELDS: &str = "record::id(id) AS id, url, title, summary, plan, progress, outcome, refresh, status, error, \
    <string> created_at AS created_at, IF checked_at THEN <string> checked_at ELSE NONE END AS checked_at, \
    IF changed_at THEN <string> changed_at ELSE NONE END AS changed_at";

fn settled(d: &Document) -> bool {
    matches!(
        d.status.as_str(),
        "ready" | "failed" | "embedding" | "extracting"
    )
}

impl Unit {
    fn from_row(kb: &str, r: Row, docs: &[&Document]) -> Unit {
        let running = matches!(r.status.as_str(), "queued" | "crawling");
        let mut u = Unit {
            id: r.id,
            kb: kb.into(),
            kind: "web",
            title: r.title,
            summary: r.summary,
            url: Some(r.url),
            status: r.status,
            error: r.error,
            refresh: r.refresh,
            plan: serde_json::from_str(&r.plan).ok(),
            progress: serde_json::from_str(&r.progress).ok().filter(|_| running),
            outcome: serde_json::from_str(&r.outcome)
                .ok()
                .filter(|_| r.checked_at.is_some()),
            created_at: r.created_at,
            checked_at: r.checked_at,
            changed_at: r.changed_at,
            pages: 0,
            reading: 0,
            gone: 0,
            passages: 0,
            embedded: 0,
            graphed: 0,
            chars: 0,
            bytes: 0,
        };
        u.count(docs);
        u
    }

    /// An uploaded file shown as a unit: it has the document's id.
    pub fn from_file(d: &Document) -> Unit {
        let mut u = Unit {
            id: d.id.clone(),
            kb: d.kb.clone(),
            kind: "file",
            title: d.title.clone(),
            summary: d.filename.clone(),
            url: None,
            status: d.status.clone(),
            error: d.error.clone(),
            refresh: Refresh::Manual,
            plan: None,
            progress: None,
            outcome: None,
            created_at: d.created_at.clone(),
            checked_at: None,
            changed_at: None,
            pages: 0,
            reading: 0,
            gone: 0,
            passages: 0,
            embedded: 0,
            graphed: 0,
            chars: 0,
            bytes: 0,
        };
        u.count(&[d]);
        u
    }

    fn count(&mut self, docs: &[&Document]) {
        for d in docs {
            self.pages += 1;
            self.reading += usize::from(!settled(d));
            self.gone += usize::from(d.gone == Some(true));
            self.passages += d.n_chunks;
            self.embedded += d.n_embedded;
            self.graphed += d.n_graphed;
            self.chars += d.n_chars;
            self.bytes += d.bytes;
        }
    }
}

/// What a URL is, before anything is stored (FR-P10).
#[derive(Debug, Clone, Serialize)]
pub struct Preview {
    pub url: String,
    pub title: String,
    pub description: String,
    pub lang: String,
    pub kind: nafs_crawl::SiteKind,
    pub words: usize,
    pub outline: Vec<nafs_crawl::extract::Heading>,
    pub facts: Vec<nafs_crawl::Fact>,
    /// Links that a crawl could take, by role.
    pub links: HashMap<&'static str, usize>,
    /// The first lines as they would be stored.
    pub sample: String,
    pub plan: Plan,
    /// Something the person should know first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// A unit of this pack that already has this address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub existing: Option<String>,
}

pub(crate) struct CrawlJob {
    kb: String,
    unit: String,
    resume: bool,
}

/// The crawl lane: one crawl at a time, so the limits per site hold across units.
pub(crate) struct Crawls {
    tx: mpsc::UnboundedSender<CrawlJob>,
    fetcher: Option<Arc<CurlFetcher>>,
    /// Units and packs whose crawl must end.
    stops: Arc<Mutex<HashSet<String>>>,
    active: Mutex<Option<String>>,
    waiting: AtomicUsize,
}

impl Crawls {
    pub fn new(cfg: Option<&CrawlConfig>) -> (Crawls, mpsc::UnboundedReceiver<CrawlJob>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let fetcher = cfg.map(|c| {
            Arc::new(CurlFetcher::new(FetcherConfig {
                user_agent: c.user_agent.clone(),
                timeout_s: c.timeout_s.clamp(5, 300),
                allow_private: c.allow_private_hosts.clone(),
                ..Default::default()
            }))
        });
        (
            Crawls {
                tx,
                fetcher,
                stops: Arc::default(),
                active: Mutex::default(),
                waiting: AtomicUsize::new(0),
            },
            rx,
        )
    }

    pub fn stop_kb(&self, kb: &str) {
        self.stops.lock().expect("stops").insert(kb.to_string());
    }

    fn is_stopped(stops: &Mutex<HashSet<String>>, kb: &str, unit: &str) -> bool {
        let s = stops.lock().expect("stops");
        s.contains(unit) || s.contains(kb)
    }
}

/// The fetcher, giving up as soon as the crawl is stopped: dropping the request ends its process.
struct Stoppable<'a> {
    inner: &'a CurlFetcher,
    stops: &'a Mutex<HashSet<String>>,
    kb: &'a str,
    unit: &'a str,
}

impl Fetch for Stoppable<'_> {
    fn get<'a>(
        &'a self,
        url: &'a Url,
        v: &'a Validators,
        max: usize,
    ) -> BoxFuture<'a, Result<Fetched, FetchError>> {
        Box::pin(async move {
            let stopped = async {
                while !Crawls::is_stopped(self.stops, self.kb, self.unit) {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            };
            tokio::select! {
                r = self.inner.get(url, v, max) => r,
                _ = stopped => Err(FetchError::Network("the crawl was stopped".into())),
            }
        })
    }
}

/// Closeness by the local embedding model. No answer when it cannot be reached: the links are then ordered without it,
/// and no page is refused for its relevance.
struct Meaning<'a> {
    embedder: Option<&'a Embedder>,
}

impl Score for Meaning<'_> {
    fn score<'a>(&'a self, focus: &'a str, texts: &'a [String]) -> BoxFuture<'a, Vec<f32>> {
        Box::pin(async move {
            let Some(e) = self.embedder else {
                return vec![];
            };
            let _first = e.urgent();
            let mut batch = vec![focus.chars().take(800).collect::<String>()];
            batch.extend(
                texts
                    .iter()
                    .map(|t| t.chars().take(800).collect::<String>()),
            );
            let mut vecs = Vec::new();
            for part in batch.chunks(e.cfg.batch.max(1)) {
                match e.embed(part, None).await {
                    Ok(v) => vecs.extend(v),
                    Err(_) => return vec![],
                }
            }
            let norm = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
            let f = vecs.remove(0);
            vecs.iter()
                .map(|v| v.iter().zip(&f).map(|(a, b)| a * b).sum::<f32>() / norm(v) / norm(&f))
                .collect()
        })
    }
    fn measures(&self) -> bool {
        self.embedder.is_some()
    }
}

/// Stores the pages of one crawl.
struct PackSink<'a> {
    kb: &'a Kb,
    base: &'a str,
    unit: &'a str,
    docs: HashMap<String, Document>,
}

impl PackSink<'_> {
    async fn store(&self, item: Item) -> Result<Word, (Skip, String)> {
        let fail = |e: KbError| (Skip::Unreadable, e.to_string());
        let url = item.url.to_string();
        let old = self.docs.get(&url);
        let source = Source {
            unit: self.unit.into(),
            url: url.clone(),
            depth: item.depth,
            etag: item.validators.etag,
            last_modified: item.validators.last_modified,
        };
        let (bytes, kind, title, side) = match item.content {
            Content::Page(p) => {
                let Page {
                    title,
                    subject_type,
                    facts,
                    links,
                    markdown,
                    ..
                } = *p;
                (
                    markdown.into_bytes(),
                    Kind::Md,
                    title.clone(),
                    Some(Sidecar {
                        url: url.clone(),
                        title,
                        subject_type,
                        facts,
                        links,
                    }),
                )
            }
            Content::File { bytes, ext } => {
                let kind = Kind::parse_str(ext)
                    .ok_or((Skip::Type, format!("{ext} files are not read")))?;
                kind.sniff(&bytes).map_err(|e| (Skip::Unreadable, e))?;
                let name = item
                    .url
                    .path_segments()
                    .and_then(|mut s| s.next_back().map(str::to_string))
                    .unwrap_or_default();
                let name = display_name(&name.replace("%20", " "));
                (
                    bytes,
                    kind,
                    name.rsplit_once('.')
                        .map(|x| x.0.to_string())
                        .unwrap_or(name),
                    None,
                )
            }
        };
        let store = self.kb.store();
        let sha = hex(&Sha256::digest(&bytes));
        if let Some(d) = old.filter(|d| d.sha256 == sha && d.status != "failed") {
            store.touch_document(&d.id, &source).await.map_err(fail)?;
            // The text is the same, but its links or facts may have moved.
            write_sidecar(&d.path, side.as_ref()).await;
            return Ok(Word::Unchanged);
        }
        if store
            .find_by_sha(self.base, &sha)
            .await
            .map_err(fail)?
            .is_some_and(|d| old.is_none_or(|o| o.id != d.id))
        {
            return Err((
                Skip::Duplicate,
                "the same text is already in this pack".into(),
            ));
        }
        let dir = self.kb.kb_dir(self.base);
        let io = |e: std::io::Error| (Skip::Unreadable, format!("it could not be saved: {e}"));
        tokio::fs::create_dir_all(&dir).await.map_err(io)?;
        let path = dir
            .join(format!("{}.{}", &sha[..32], kind.extension()))
            .to_string_lossy()
            .into_owned();
        tokio::fs::write(&path, &bytes).await.map_err(io)?;
        write_sidecar(&path, side.as_ref()).await;
        let filename = display_name(&format!(
            "{}.{}",
            title
                .chars()
                .take(150)
                .collect::<String>()
                .replace(['/', '\\'], "-"),
            kind.extension()
        ));
        let new = NewDocument {
            title,
            filename,
            kind: kind.as_str().into(),
            bytes: bytes.len() as u64,
            sha256: sha,
            path,
            source: Some(source),
        };
        match old {
            Some(d) => {
                store.replace_document(&d.id, &new).await.map_err(fail)?;
                if d.path != new.path {
                    let _ = tokio::fs::remove_file(&d.path).await;
                    let _ = tokio::fs::remove_file(sidecar(&d.path)).await;
                }
                self.kb.enqueue(self.base, &d.id, JobKind::Ingest);
                Ok(Word::Changed)
            }
            None => {
                let base = store.get_kb(self.base).await.map_err(fail)?;
                if base.documents >= self.kb.cfg.limits.max_documents_per_base {
                    return Err((
                        Skip::Unreadable,
                        format!(
                            "the pack already holds {} documents, which is the limit",
                            base.documents
                        ),
                    ));
                }
                let d = store.create_document(self.base, &new).await.map_err(fail)?;
                self.kb.enqueue(self.base, &d.id, JobKind::Ingest);
                Ok(Word::New)
            }
        }
    }
}

async fn write_sidecar(path: &str, s: Option<&Sidecar>) {
    if let Some(Ok(b)) = s.map(serde_json::to_vec) {
        let _ = tokio::fs::write(sidecar(path), b).await;
    }
}

impl Sink for PackSink<'_> {
    fn keep<'a>(&'a self, item: Item) -> BoxFuture<'a, Result<Word, (Skip, String)>> {
        Box::pin(self.store(item))
    }
    fn unchanged<'a>(&'a self, url: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(d) = self.docs.get(url) {
                let s = Source {
                    etag: d.etag.clone(),
                    last_modified: d.last_modified.clone(),
                    depth: d.depth.unwrap_or(0) as usize,
                    ..Default::default()
                };
                let _ = self.kb.store().touch_document(&d.id, &s).await;
            }
        })
    }
    fn gone<'a>(&'a self, url: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(d) = self.docs.get(url) {
                let _ = self
                    .kb
                    .store()
                    .query(
                        "UPDATE type::record('document', $d) SET gone = true;",
                        json!({ "d": d.id }),
                    )
                    .await;
            }
        })
    }
    fn progress<'a>(&'a self, p: &'a Progress) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let p = serde_json::to_string(p).unwrap_or_default();
            let _ = self
                .kb
                .store()
                .set_unit(self.unit, json!({ "progress": p }))
                .await;
        })
    }
    fn stopped(&self) -> bool {
        Crawls::is_stopped(&self.kb.crawls.stops, self.base, self.unit)
    }
}

impl Store {
    /// A page was checked and is as it was.
    async fn touch_document(&self, id: &str, s: &Source) -> Result<(), KbError> {
        self.query(
            "UPDATE type::record('document', $id) SET fetched_at = time::now(), gone = NONE, etag = $s.etag ?? NONE, \
             last_modified = $s.last_modified ?? NONE;",
            json!({ "id": id, "s": s }),
        )
        .await
        .map(|_| ())
    }

    /// A page has new text: the record keeps its id, and reading it again keeps the passages that did not change.
    async fn replace_document(&self, id: &str, d: &NewDocument) -> Result<(), KbError> {
        self.query(
            "UPDATE type::record('document', $id) SET filename = $d.filename, kind = $d.kind, bytes = $d.bytes, sha256 = $d.sha256, \
             path = $d.path, status = 'queued', etag = $s.etag ?? NONE, last_modified = $s.last_modified ?? NONE, gone = NONE, \
             fetched_at = time::now(), changed_at = time::now(), updated_at = time::now();",
            json!({ "id": id, "s": d.source, "d": { "filename": d.filename, "kind": d.kind, "bytes": d.bytes, "sha256": d.sha256, "path": d.path } }),
        )
        .await
        .map(|_| ())
    }

    /// Set the given fields of a unit; `null` clears one.
    async fn set_unit(&self, id: &str, fields: Value) -> Result<(), KbError> {
        const TEXT: [&str; 8] = [
            "title", "summary", "plan", "progress", "outcome", "refresh", "status", "error",
        ];
        const NOW: [&str; 3] = ["started_at", "checked_at", "changed_at"];
        let mut sets = Vec::new();
        for (k, v) in fields.as_object().into_iter().flatten() {
            if TEXT.contains(&k.as_str()) {
                sets.push(format!("{k} = $f.{k} ?? NONE"));
            } else if NOW.contains(&k.as_str()) && v == true {
                sets.push(format!("{k} = time::now()"));
            }
        }
        self.query(
            &format!("UPDATE type::record('unit', $id) SET {};", sets.join(", ")),
            json!({ "id": id, "f": fields }),
        )
        .await
        .map(|_| ())
    }

    async fn unit_rows(&self, kb: &str, id: Option<&str>) -> Result<Vec<Row>, KbError> {
        let one = if id.is_some() {
            "AND id = type::record('unit', $id)"
        } else {
            ""
        };
        let r = self
            .query(
                &format!("SELECT {FIELDS} FROM unit WHERE kb = type::record('kb', $kb) {one} ORDER BY created_at DESC;"),
                json!({ "kb": kb, "id": id }),
            )
            .await?;
        rows(r.into_iter().next())
    }

    pub async fn get_criteria(&self, kb: &str) -> Result<Criteria, KbError> {
        let r = self
            .query(
                "RETURN type::record('kb', $kb).criteria;",
                json!({ "kb": kb }),
            )
            .await?;
        Ok(r.last()
            .and_then(Value::as_str)
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default())
    }
}

impl Kb {
    pub fn crawl_enabled(&self) -> bool {
        self.crawls.fetcher.is_some()
    }

    fn crawl_config(&self) -> Result<(&CrawlConfig, &CurlFetcher), KbError> {
        match (&self.cfg.crawl, &self.crawls.fetcher) {
            (Some(c), Some(f)) => Ok((c, f)),
            _ => Err(KbError::Unavailable(
                "reading web pages is turned off ([crawl] enabled = false)".into(),
            )),
        }
    }

    pub async fn criteria(&self, kb: &str) -> Result<Criteria, KbError> {
        self.ready().await?;
        self.store.get_kb(kb).await?;
        self.store.get_criteria(kb).await
    }

    pub async fn set_criteria(&self, kb: &str, c: Criteria) -> Result<Criteria, KbError> {
        self.ready().await?;
        self.store.get_kb(kb).await?;
        let c = c.cleaned().map_err(KbError::BadInput)?;
        self.store
            .query(
                "UPDATE type::record('kb', $kb) SET criteria = $c, updated_at = time::now();",
                json!({ "kb": kb, "c": serde_json::to_string(&c).unwrap_or_default() }),
            )
            .await?;
        Ok(c)
    }

    /// Read one page and propose what to take from it (FR-P10..P14). With `ai`, the quick model improves the plan; when it
    /// does not answer, the rules' plan stands.
    pub async fn preview(&self, kb: &str, address: &str, ai: bool) -> Result<Preview, KbError> {
        let (cfg, fetcher) = self.crawl_config()?;
        let criteria = self.criteria(kb).await?;
        let url = urls::parse_input(address).map_err(KbError::BadInput)?;
        let item = nafs_crawl::read_one(fetcher, &url, &cfg.agent(), &cfg.limits(1, 0))
            .await
            .map_err(KbError::BadInput)?;
        let existing = self.unit_at(kb, &item.url).await?;
        let page = match item.content {
            Content::Page(mut p) => {
                if Plan::from_rules(&p).scope == Scope::Linked {
                    let scorer = Meaning {
                        embedder: self.embedder.as_ref().filter(|_| ai),
                    };
                    nafs_crawl::plan::rank_links(&mut p, &scorer, &criteria.about).await;
                }
                *p
            }
            Content::File { bytes, ext } => {
                let kind = Kind::parse_str(ext)
                    .ok_or_else(|| KbError::Unsupported(format!("{ext} files are not read")))?;
                let limit = Duration::from_secs(self.cfg.limits.parse_timeout_s.max(1));
                let parsed = tokio::time::timeout(
                    limit,
                    tokio::task::spawn_blocking(move || crate::parse(kind, &bytes)),
                )
                .await
                .map_err(|_| KbError::BadInput("the file took too long to read".into()))?
                .map_err(|e| KbError::BadInput(format!("the reader stopped unexpectedly: {e}")))?
                .map_err(KbError::BadInput)?;
                let mut p = nafs_crawl::extract::from_text(&parsed.text, &item.url, true);
                if let Some(t) = parsed.title {
                    p.title = t;
                }
                p
            }
        };
        let mut plan = Plan::from_rules(&page);
        plan.max_pages = plan.max_pages.min(cfg.max_pages);
        if let (true, Some(x)) = (ai, &self.extractor) {
            use nafs_crawl::plan;
            match x
                .ask_json(
                    plan::SYSTEM,
                    &plan::prompt(&page, plan.scope, &criteria.about),
                    plan::schema(),
                    260,
                )
                .await
            {
                Ok(reply) => plan = plan.with_reply(&page, &reply),
                Err(e) => tracing::info!(error = %e, "the plan is the one of the rules"),
            }
        }
        let mut links: HashMap<&'static str, usize> = HashMap::new();
        for l in &page.links {
            let role = match l.role {
                nafs_crawl::LinkRole::Chapter => "chapter",
                nafs_crawl::LinkRole::Text => "text",
                nafs_crawl::LinkRole::Related => "related",
                nafs_crawl::LinkRole::Menu => "menu",
            };
            *links.entry(role).or_default() += 1;
        }
        let note = if page.needs_scripts {
            Some("This page shows its text only in a browser that runs scripts, so there is nothing to read here. Save it as a PDF and upload that instead.".to_string())
        } else if page.is_thin() && page.links.is_empty() {
            Some("This page has almost no text.".to_string())
        } else {
            None
        };
        // A link is shown by what it leads to: "Western" in a sentence says less than "Western Palearctic".
        for l in &mut plan.picks {
            l.text = l.names();
        }
        Ok(Preview {
            title: page.title.clone(),
            description: page.description.clone(),
            lang: page.lang.clone(),
            kind: page.kind,
            words: page.words,
            sample: page.markdown.chars().take(1_500).collect(),
            outline: page.outline.into_iter().take(60).collect(),
            facts: page.facts.into_iter().take(30).collect(),
            links,
            plan,
            note,
            existing,
            url: page.url,
        })
    }

    async fn unit_at(&self, kb: &str, url: &Url) -> Result<Option<String>, KbError> {
        let k = urls::key(url);
        Ok(self
            .store
            .unit_rows(kb, None)
            .await?
            .into_iter()
            .find(|r| Url::parse(&r.url).is_ok_and(|u| urls::key(&u) == k))
            .map(|r| r.id))
    }

    /// Add a web address as a unit and queue its crawl.
    pub async fn add_unit(&self, kb: &str, n: NewUnit) -> Result<Unit, KbError> {
        let cfg = self.crawl_config()?.0;
        self.ready().await?;
        self.store.get_kb(kb).await?;
        let url = urls::parse_input(&n.url).map_err(KbError::BadInput)?;
        let rows_now = self.store.unit_rows(kb, None).await?;
        if rows_now.len() >= MAX_UNITS {
            return Err(KbError::TooLarge(format!(
                "this pack already has {MAX_UNITS} sources, which is the limit; start another pack"
            )));
        }
        if let Some(id) = self.unit_at(kb, &url).await? {
            let title = rows_now
                .into_iter()
                .find(|r| r.id == id)
                .map(|r| r.title)
                .unwrap_or_default();
            return Err(KbError::Conflict(format!("this address is already in the pack as \u{201c}{title}\u{201d}; check it for changes instead")));
        }
        let mut plan = n.plan;
        plan.max_pages = plan.max_pages.clamp(1, cfg.max_pages);
        plan.max_depth = plan.max_depth.min(MAX_DEPTH);
        plan.focus = plan.focus.trim().chars().take(500).collect();
        plan.dropped.clear();
        plan.picks = plan
            .picks
            .iter()
            .filter_map(|p| urls::parse_input(p).ok())
            .map(|u| u.to_string())
            .take(cfg.max_pages)
            .collect();
        let title = match clean_title(&n.title) {
            t if t.is_empty() => format!(
                "{}{}",
                url.host_str().unwrap_or(""),
                url.path().trim_end_matches('/')
            )
            .chars()
            .take(200)
            .collect(),
            t => t,
        };
        let r = self
            .store
            .query(
                "CREATE unit SET kb = type::record('kb', $kb), url = $url, title = $title, summary = $summary, plan = $plan, \
                 refresh = $refresh, status = 'queued', created_at = time::now() RETURN VALUE record::id(id); \
                 UPDATE type::record('kb', $kb) SET updated_at = time::now();",
                json!({ "kb": kb, "url": url.as_str(), "title": title, "summary": n.summary.trim().chars().take(600).collect::<String>(),
                        "plan": serde_json::to_string(&plan).unwrap_or_default(), "refresh": n.refresh }),
            )
            .await?;
        let id = first_string(r.into_iter().next())
            .ok_or_else(|| KbError::Store("create returned no id".into()))?;
        self.queue_crawl(kb, &id, false);
        self.get_unit(kb, &id).await
    }

    fn queue_crawl(&self, kb: &str, unit: &str, resume: bool) {
        self.crawls.stops.lock().expect("stops").remove(unit);
        self.crawls.waiting.fetch_add(1, Ordering::Relaxed);
        if self
            .crawls
            .tx
            .send(CrawlJob {
                kb: kb.into(),
                unit: unit.into(),
                resume,
            })
            .is_err()
        {
            self.crawls.waiting.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// Crawls waiting or running.
    pub fn crawls_open(&self) -> usize {
        self.crawls.waiting.load(Ordering::Relaxed)
            + usize::from(self.crawls.active.lock().expect("active").is_some())
    }

    /// Every source of a pack, crawled and uploaded, newest first.
    pub async fn list_units(&self, kb: &str) -> Result<Vec<Unit>, KbError> {
        self.ready().await?;
        self.store.get_kb(kb).await?;
        let docs = self.store.list_documents(kb).await?;
        let mut by_unit: HashMap<&str, Vec<&Document>> = HashMap::new();
        for d in &docs {
            by_unit
                .entry(d.unit.as_deref().unwrap_or(""))
                .or_default()
                .push(d);
        }
        let mut out: Vec<Unit> = Vec::new();
        for r in self.store.unit_rows(kb, None).await? {
            let mine = by_unit.remove(r.id.as_str()).unwrap_or_default();
            out.push(Unit::from_row(kb, r, &mine));
        }
        // What is left belongs to no crawled unit: the uploads.
        out.extend(by_unit.into_values().flatten().map(Unit::from_file));
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(out)
    }

    /// Crawled units per pack, and how many of them are being read now.
    pub async fn unit_counts(&self) -> Result<HashMap<String, (u64, u64)>, KbError> {
        let r = self
            .store
            .query(
                "SELECT record::id(kb) AS kb, count() AS n, count(status IN ['queued', 'crawling']) AS open FROM unit GROUP BY kb;",
                json!({}),
            )
            .await?;
        Ok(rows::<Value>(r.into_iter().next())?
            .iter()
            .filter_map(|v| {
                Some((
                    v["kb"].as_str()?.to_string(),
                    (v["n"].as_u64()?, v["open"].as_u64()?),
                ))
            })
            .collect())
    }

    pub async fn get_unit(&self, kb: &str, id: &str) -> Result<Unit, KbError> {
        self.ready().await?;
        match self.store.unit_rows(kb, Some(id)).await?.into_iter().next() {
            Some(r) => {
                let docs = self.unit_documents(kb, id).await?;
                Ok(Unit::from_row(kb, r, &docs.iter().collect::<Vec<_>>()))
            }
            None => self
                .store
                .get_document(kb, id)
                .await
                .map(|d| Unit::from_file(&d))
                .map_err(|e| match e {
                    KbError::NotFound(_) => KbError::NotFound("knowledge unit"),
                    e => e,
                }),
        }
    }

    /// The pages of a unit in the order a reader would take them: the start page, then by depth and arrival.
    pub async fn unit_documents(&self, kb: &str, id: &str) -> Result<Vec<Document>, KbError> {
        let mut docs: Vec<Document> = self
            .store
            .list_documents(kb)
            .await?
            .into_iter()
            .filter(|d| d.unit.as_deref() == Some(id) || d.id == id)
            .collect();
        docs.sort_by(|a, b| a.depth.cmp(&b.depth).then(a.created_at.cmp(&b.created_at)));
        Ok(docs)
    }

    /// The documents of the chosen units (unit or document ids), for a search limited to them (FR-P50).
    pub async fn documents_of(
        &self,
        kb: &str,
        units: &[String],
    ) -> Result<HashSet<String>, KbError> {
        let r = self
            .store
            .query(
                "LET $k = type::record('kb', $kb); \
                 SELECT VALUE record::id(id) FROM document WHERE kb = $k AND unit != NONE AND record::id(unit) IN $ids; \
                 SELECT VALUE record::id(id) FROM $ids.map(|$x| type::record('document', $x)) WHERE kb = $k;",
                json!({ "kb": kb, "ids": units }),
            )
            .await?;
        Ok(r.into_iter()
            .skip(1)
            .flat_map(|v| v.as_array().cloned().unwrap_or_default())
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect())
    }

    pub async fn update_unit(&self, kb: &str, id: &str, p: UnitPatch) -> Result<Unit, KbError> {
        let Some(row) = self.store.unit_rows(kb, Some(id)).await?.into_iter().next() else {
            // An uploaded file can be renamed; it has no source to check.
            let d = self
                .store
                .get_document(kb, id)
                .await
                .map_err(|_| KbError::NotFound("knowledge unit"))?;
            if p.refresh.is_some_and(|r| r != Refresh::Manual) {
                return Err(KbError::BadInput(
                    "an uploaded file has no source to check; upload its new version".into(),
                ));
            }
            if let Some(t) = p.title.as_deref().map(clean_title) {
                if t.is_empty() {
                    return Err(KbError::BadInput("a title is needed".into()));
                }
                self.rename_document(kb, &d, &t).await?;
            }
            return self.get_unit(kb, id).await;
        };
        let mut f = serde_json::Map::new();
        if let Some(t) = p.title.as_deref().map(clean_title) {
            if t.is_empty() {
                return Err(KbError::BadInput("a title is needed".into()));
            }
            f.insert("title".into(), json!(t));
        }
        if let Some(s) = &p.summary {
            f.insert(
                "summary".into(),
                json!(s.trim().chars().take(600).collect::<String>()),
            );
        }
        if let Some(r) = p.refresh {
            f.insert("refresh".into(), json!(r.as_str()));
        }
        if p.max_pages.is_some() || p.graph.is_some() {
            let mut plan: UnitPlan = serde_json::from_str(&row.plan).unwrap_or_default();
            if let Some(n) = p.max_pages {
                plan.max_pages = n.clamp(1, self.crawl_config()?.0.max_pages);
            }
            plan.graph = p.graph.unwrap_or(plan.graph);
            f.insert(
                "plan".into(),
                json!(serde_json::to_string(&plan).unwrap_or_default()),
            );
        }
        if !f.is_empty() {
            self.store.set_unit(id, Value::Object(f)).await?;
        }
        self.get_unit(kb, id).await
    }

    async fn rename_document(&self, kb: &str, d: &Document, title: &str) -> Result<(), KbError> {
        if !matches!(d.status.as_str(), "ready" | "failed") {
            return Err(KbError::Conflict(
                "the document is being read; try again in a moment".into(),
            ));
        }
        self.store.rename_document(&d.id, title).await?;
        self.vcache.drop_kb(kb);
        self.index
            .refresh_doc(&self.store, kb, &d.id, self.dims())
            .await;
        if self.embedder.is_some() {
            self.enqueue(kb, &d.id, JobKind::Vectors);
        }
        Ok(())
    }

    /// Check a unit's source for changes now (FR-P30).
    pub async fn refresh_unit(&self, kb: &str, id: &str) -> Result<Unit, KbError> {
        self.crawl_config()?;
        let u = self.get_unit(kb, id).await?;
        if u.kind != "web" {
            return Err(KbError::BadInput(
                "an uploaded file has no source to check; upload its new version".into(),
            ));
        }
        if matches!(u.status.as_str(), "queued" | "crawling") {
            return Err(KbError::Conflict(
                "this source is already being read".into(),
            ));
        }
        self.store
            .set_unit(
                id,
                json!({ "status": "queued", "error": null, "progress": "{}" }),
            )
            .await?;
        self.queue_crawl(kb, id, false);
        self.get_unit(kb, id).await
    }

    /// Stop a crawl; the pages it has stay (FR-P09).
    pub async fn stop_unit(&self, kb: &str, id: &str) -> Result<Unit, KbError> {
        let u = self.get_unit(kb, id).await?;
        if u.kind == "web" && matches!(u.status.as_str(), "queued" | "crawling") {
            self.crawls
                .stops
                .lock()
                .expect("stops")
                .insert(id.to_string());
            if self.crawls.active.lock().expect("active").as_deref() != Some(id) {
                self.store
                    .set_unit(id, json!({ "status": "stopped" }))
                    .await?;
            }
        }
        self.get_unit(kb, id).await
    }

    /// Delete a unit with its pages, vectors and the facts only it supports (FR-P21). Returns (documents, passages).
    pub async fn delete_unit(&self, kb: &str, id: &str) -> Result<(u64, u64), KbError> {
        let u = self.get_unit(kb, id).await?;
        if u.kind != "web" {
            return self.delete_document(kb, id).await.map(|n| (1, n));
        }
        self.crawls
            .stops
            .lock()
            .expect("stops")
            .insert(id.to_string());
        // A running crawl could store one more page after this; it ends within a request.
        for _ in 0..300 {
            if self.crawls.active.lock().expect("active").as_deref() != Some(id) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let docs = self.unit_documents(kb, id).await?;
        self.vcache.drop_kb(kb);
        let (mut n, mut passages) = (0, 0);
        for d in &docs {
            match self.store.delete_document(kb, &d.id).await {
                Ok(c) => passages += c,
                Err(KbError::NotFound(_)) => {}
                Err(e) => return Err(e),
            }
            n += 1;
            self.index.remove_doc(kb, &d.id);
            let _ = tokio::fs::remove_file(&d.path).await;
            let _ = tokio::fs::remove_file(sidecar(&d.path)).await;
        }
        self.store
            .query("DELETE type::record('unit', $id);", json!({ "id": id }))
            .await?;
        if self.store.prune_graph(kb).await.is_ok() {
            let _ = self.recompute_communities(kb).await;
        }
        Ok((n, passages))
    }

    /// Remember that the person removed a page, so that a refresh does not bring it back.
    pub(crate) async fn leave_out(&self, kb: &str, unit: &str, url: &str) -> Result<(), KbError> {
        let Some(r) = self
            .store
            .unit_rows(kb, Some(unit))
            .await?
            .into_iter()
            .next()
        else {
            return Ok(());
        };
        let mut plan: UnitPlan = serde_json::from_str(&r.plan).unwrap_or_default();
        plan.dropped.push(url.to_string());
        self.store
            .set_unit(
                unit,
                json!({ "plan": serde_json::to_string(&plan).unwrap_or_default() }),
            )
            .await
    }

    pub(crate) async fn resume_units(&self) -> Result<(), KbError> {
        if !self.crawl_enabled() {
            return Ok(());
        }
        let r = self
            .store
            .query("SELECT record::id(id) AS id, record::id(kb) AS kb, status FROM unit WHERE status IN ['queued', 'crawling'] ORDER BY created_at ASC;", json!({}))
            .await?;
        for v in rows::<Value>(r.into_iter().next())? {
            if let (Some(id), Some(kb)) = (v["id"].as_str(), v["kb"].as_str()) {
                self.queue_crawl(kb, id, v["status"] == "crawling");
            }
        }
        Ok(())
    }

    /// Queue the units whose scheduled check is due (FR-P35). A check that was missed while the program was off is due once.
    pub async fn queue_due_units(&self) -> Result<usize, KbError> {
        self.crawl_config()?;
        self.ready().await?;
        let r = self
            .store
            .query(
                "SELECT record::id(id) AS id, record::id(kb) AS kb FROM unit WHERE status IN ['ready', 'failed', 'stopped'] AND kb.deleting != true \
                 AND ((refresh = 'daily' AND (checked_at ?? created_at) < time::now() - 1d) \
                   OR (refresh = 'weekly' AND (checked_at ?? created_at) < time::now() - 1w) \
                   OR (refresh = 'monthly' AND (checked_at ?? created_at) < time::now() - 30d));",
                json!({}),
            )
            .await?;
        let due = rows::<Value>(r.into_iter().next())?;
        for v in &due {
            if let (Some(id), Some(kb)) = (v["id"].as_str(), v["kb"].as_str()) {
                self.store
                    .set_unit(id, json!({ "status": "queued" }))
                    .await?;
                self.queue_crawl(kb, id, false);
            }
        }
        Ok(due.len())
    }

    async fn run_unit(&self, job: &CrawlJob) -> Result<(), KbError> {
        let (cfg, fetcher) = self.crawl_config()?;
        self.ready().await?;
        let (kb, id) = (job.kb.as_str(), job.unit.as_str());
        let Some(row) = self.store.unit_rows(kb, Some(id)).await?.into_iter().next() else {
            return Ok(());
        };
        // A crawl stopped while it waited and then asked for again is in the lane twice: the first run settles it.
        if !matches!(row.status.as_str(), "queued" | "crawling")
            || Crawls::is_stopped(&self.crawls.stops, kb, id)
        {
            return Ok(());
        }
        let plan: UnitPlan = serde_json::from_str(&row.plan).unwrap_or_default();
        let start = Url::parse(&row.url).map_err(|e| KbError::BadInput(e.to_string()))?;
        let fresh: HashSet<String> = if job.resume {
            let r = self
                .store
                .query(
                    "LET $u = type::record('unit', $id); LET $t = $u.started_at; \
                     SELECT VALUE record::id(id) FROM document WHERE unit = $u AND fetched_at >= $t;",
                    json!({ "id": id }),
                )
                .await?;
            r.into_iter()
                .last()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        } else {
            HashSet::new()
        };
        let mut f = json!({ "status": "crawling", "error": null });
        if !job.resume {
            f["started_at"] = json!(true);
        }
        self.store.set_unit(id, f).await?;

        let (mut known, mut docs, mut taken) = (Vec::new(), HashMap::new(), HashMap::new());
        for d in self.store.list_documents(kb).await? {
            let Some(u) = d.url.clone() else { continue };
            if d.unit.as_deref() == Some(id) {
                let side = read_sidecar(&d.path).await;
                known.push(Known {
                    url: u.clone(),
                    // A page whose reading failed is fetched whole, not asked whether it changed.
                    validators: if d.status == "failed" {
                        Validators::default()
                    } else {
                        Validators {
                            etag: d.etag.clone(),
                            last_modified: d.last_modified.clone(),
                        }
                    },
                    links: side.map(|s| s.links).unwrap_or_default(),
                    depth: d.depth.unwrap_or(1) as usize,
                    fresh: fresh.contains(&d.id),
                });
                docs.insert(u, d);
            } else if let Ok(u) = Url::parse(&u) {
                taken.insert(
                    urls::key(&u),
                    (Skip::Duplicate, "it is already in this pack".to_string()),
                );
            }
        }
        for u in plan.dropped.iter().filter_map(|u| Url::parse(u).ok()) {
            taken.insert(
                urls::key(&u),
                (Skip::Removed, "you removed it from this pack".into()),
            );
        }
        // The start page first, then in the order a reader would take them.
        known.sort_by_key(|k| k.depth);
        let first_crawl = known.is_empty();
        let criteria = self.store.get_criteria(kb).await?;
        let spec = Spec {
            start,
            scope: plan.scope,
            limits: cfg.limits(
                plan.max_pages.clamp(1, cfg.max_pages),
                plan.max_depth.min(MAX_DEPTH),
            ),
            criteria: criteria.clone(),
            // An unchanged start page is not read again, so its name stands for the subject.
            focus: if plan.focus.is_empty() && criteria.about.is_empty() && !first_crawl {
                row.title.clone()
            } else {
                plan.focus.clone()
            },
            picks: plan.picks.clone(),
            only_picks: plan.only_picks,
            agent: cfg.agent(),
            known,
            taken,
        };
        let sink = PackSink {
            kb: self,
            base: kb,
            unit: id,
            docs,
        };
        let scorer = Meaning {
            embedder: self.embedder.as_ref(),
        };
        let net = Stoppable {
            inner: fetcher,
            stops: &self.crawls.stops,
            kb,
            unit: id,
        };
        let t0 = std::time::Instant::now();
        let out = nafs_crawl::crawl(&spec, &net, &scorer, &sink).await;
        let stopped = sink.stopped();
        tracing::info!(
            unit = id,
            new = out.new,
            changed = out.changed,
            unchanged = out.unchanged,
            gone = out.gone,
            skipped = out.skipped_total,
            fetched = out.fetched,
            stopped,
            ms = t0.elapsed().as_millis() as u64,
            "crawl ended"
        );
        if Crawls::is_stopped(&self.crawls.stops, kb, "") {
            return Ok(()); // the pack is being deleted
        }
        let pages = self.wait_until_read(kb, id).await?;
        let error = if stopped { None } else { out.error.clone() };
        let status = match (stopped, pages.is_empty()) {
            (true, _) => "stopped",
            (false, true) => "failed",
            (false, false) => "ready",
        };
        let error = error.or_else(|| {
            (status == "failed")
                .then(|| "No page could be kept. The list of skipped pages says why.".to_string())
        });
        let changed = out.new + out.changed > 0;
        let mut f = json!({ "status": status, "error": error, "checked_at": true, "outcome": serde_json::to_string(&out).unwrap_or_default() });
        if changed {
            f["changed_at"] = json!(true);
        }
        // A unit added without a preview takes the name of its first page.
        let placeholder = row.title.starts_with(spec.start.host_str().unwrap_or("\0"));
        if let (true, true, Some(d)) = (first_crawl, placeholder, pages.first()) {
            f["title"] = json!(d.title);
        }
        if changed {
            self.apply_page_links(kb).await?;
            self.recompute_communities(kb).await?;
        }
        self.store.set_unit(id, f).await?;
        if plan.graph && self.extractor.is_some() && !stopped {
            for d in pages.iter().filter(|d| d.n_graphed < d.n_chunks) {
                self.enqueue(kb, &d.id, JobKind::Graph);
            }
        }
        Ok(())
    }

    /// Wait until the pages of a unit are stored (their vectors may still be made); returns them.
    async fn wait_until_read(&self, kb: &str, id: &str) -> Result<Vec<Document>, KbError> {
        let limit = Duration::from_secs(self.cfg.limits.parse_timeout_s * 2 + 60);
        let t0 = std::time::Instant::now();
        loop {
            let docs = self.unit_documents(kb, id).await?;
            if docs.iter().all(settled) || t0.elapsed() > limit {
                return Ok(docs);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

fn clean_title(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect()
}

pub(crate) async fn worker(kb: std::sync::Weak<Kb>, mut rx: mpsc::UnboundedReceiver<CrawlJob>) {
    // Scheduled checks are looked for a minute after start and every ten minutes after that.
    let mut tick = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(60),
        Duration::from_secs(600),
    );
    loop {
        tokio::select! {
            job = rx.recv() => {
                let Some(job) = job else { return };
                let Some(kb) = kb.upgrade() else { return };
                *kb.crawls.active.lock().expect("active") = Some(job.unit.clone());
                kb.crawls.waiting.fetch_sub(1, Ordering::Relaxed);
                if let Err(e) = kb.run_unit(&job).await {
                    tracing::warn!(unit = %job.unit, error = %e, "crawl failed");
                    let _ = kb.store.set_unit(&job.unit, json!({ "status": "failed", "error": e.to_string(), "checked_at": true })).await;
                }
                kb.crawls.stops.lock().expect("stops").remove(&job.unit);
                *kb.crawls.active.lock().expect("active") = None;
            }
            _ = tick.tick() => {
                let Some(kb) = kb.upgrade() else { return };
                if kb.crawl_enabled() {
                    let _ = kb.queue_due_units().await;
                }
            }
        }
    }
}
