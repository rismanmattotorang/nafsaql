//! Knowledge: the person's packs. A pack holds sources about one subject: web addresses read by the local crawler
//! and files. This page creates, renames and deletes packs, adds and maintains sources, searches them, helps study
//! one, and shows the knowledge graph as lists. The same gateway routes as the Web app's Knowledge page.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::{
    AnyElement, App, Context, Div, Entity, FontWeight, PathPromptOptions, Stateful, Subscription,
    Window, div, prelude::*, px,
};
use serde_json::{Value, json};

use crate::input::{InputEvent, TextInput};
use crate::net::{self, Method};
use crate::theme::{Theme, theme};
use crate::ui::{self, Kind, button, card, chip, icon, icon_button};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Sources,
    Search,
    Graph,
    Rules,
}

/// What is shown over the tabs: a document's passages, or one source to study.
enum Over {
    Passages {
        doc: String,
        title: String,
        offset: u64,
        mark: Option<String>,
        data: Option<Value>,
    },
    Study {
        unit: String,
        data: Option<Value>,
        questions: Vec<Value>,
        shown: HashSet<usize>,
        next: Option<u64>,
        dropped: u64,
        busy: bool,
    },
}

/// The page that was looked at, with the person's choices.
struct Plan {
    page: Value,
    scope: String,
    pages: u64,
    depth: u64,
    picks: HashSet<String>,
    only: bool,
    graph: bool,
    refresh: &'static str,
}

/// "Ask about this" on the page: the workspace opens Chat with the pack, the sources and a first line.
pub enum KnowledgeEvent {
    Ask {
        kb: (String, String),
        units: Vec<String>,
        draft: String,
    },
}
impl gpui::EventEmitter<KnowledgeEvent> for KnowledgePage {}

pub struct KnowledgePage {
    bases: Vec<Value>,
    cur: Option<String>,
    docs: Vec<Value>,
    units: Vec<Value>,
    pages: HashMap<String, Vec<Value>>,
    open: HashSet<String>,
    status: Option<Value>,
    error: Option<String>,
    tab: Tab,
    over: Option<Over>,
    new_name: Entity<TextInput>,
    uploading: bool,
    watching: bool,
    // adding a web address
    url: Entity<TextInput>,
    focus: Entity<TextInput>,
    looking: bool,
    plan: Option<Plan>,
    plan_error: Option<String>,
    // renaming the pack or one source (None: the pack)
    rename: Option<Option<String>>,
    rename_to: Entity<TextInput>,
    // searching
    query: Entity<TextInput>,
    search_mode: &'static str,
    within: Option<String>,
    hits: Option<Value>,
    searching: bool,
    // the graph
    graph: Option<Value>,
    find: Entity<TextInput>,
    things: Vec<Value>,
    thing: Option<(Value, Option<Value>)>,
    conflicts: Option<Vec<Value>>,
    // what belongs in the pack
    rule: [Entity<TextInput>; 5],
    relevance: f64,
    rules_loaded: bool,
    _subs: Vec<Subscription>,
}

const SCOPES: [(&str, &str, &str); 4] = [
    ("page", "This page only", "One page is read."),
    (
        "linked",
        "Pages it links to",
        "The pages this page links to in its text are read too, the closest to the subject first.",
    ),
    (
        "section",
        "Pages under this address",
        "For a book or a manual: every page below this address, in its order.",
    ),
    (
        "site",
        "The whole site",
        "Any page of this site, the closest to the subject first.",
    ),
];
const REFRESH: [(&str, &str); 4] = [
    ("manual", "Only when I ask"),
    ("daily", "Every day"),
    ("weekly", "Every week"),
    ("monthly", "Every month"),
];
const RELEVANCE: [(f64, &str); 3] = [
    (0.0, "Any page"),
    (0.35, "Related pages"),
    (0.5, "Closely related pages"),
];
const MODES: [(&str, &str); 3] = [
    ("hybrid", "Meaning and words"),
    ("vector", "Meaning"),
    ("lexical", "Words"),
];

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn n(v: &Value, k: &str) -> u64 {
    v[k].as_u64().unwrap_or(0)
}
pub fn count(k: u64, word: &str) -> String {
    format!("{k} {word}{}", if k == 1 { "" } else { "s" })
}
fn short_url(u: &str) -> String {
    u.trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.")
        .trim_end_matches('/')
        .to_string()
}
/// Why a page was left out, in the words of the Web app.
pub fn skip_words(reason: &str) -> &'static str {
    match reason {
        "robots" => "The site asks programs not to read it",
        "out_of_scope" => "Outside what you chose",
        "duplicate" => "Already in this pack",
        "criteria" => "Does not fit this pack",
        "no_text" => "Almost no text",
        "needs_scripts" => "Shows its text only in a browser",
        "too_large" => "Too large",
        "type" => "Not a page or a document",
        "gone" => "No longer there",
        "unreachable" => "Could not be fetched",
        "removed" => "You removed it",
        _ => "Could not be read",
    }
}
fn unit_open(u: &Value) -> bool {
    matches!(s(u, "status"), "queued" | "crawling")
}
fn doc_busy(d: &Value) -> bool {
    !matches!(s(d, "status"), "ready" | "failed" | "error")
}
/// What the last check of a source found: "3 new, 1 changed".
pub fn outcome_words(o: &Value) -> String {
    let parts: Vec<String> = [
        ("new", "new"),
        ("changed", "changed"),
        ("gone", "no longer there"),
        ("unchanged", "unchanged"),
    ]
    .iter()
    .filter(|(k, _)| n(o, k) > 0)
    .map(|(k, w)| format!("{} {w}", n(o, k)))
    .collect();
    if parts.is_empty() {
        "nothing found".into()
    } else {
        parts.join(", ")
    }
}
/// A source's state in words, and whether it is settled (true), at work (false) or failed (None).
pub fn unit_state(u: &Value, meaning: bool) -> (String, Option<bool>) {
    match s(u, "status") {
        "queued" => ("Waiting".into(), Some(false)),
        "crawling" => {
            let p = &u["progress"];
            let max = n(p, "max_pages").max(1);
            (
                format!(
                    "Reading page {} of at most {max}",
                    (n(p, "kept") + 1).min(max)
                ),
                Some(false),
            )
        }
        "failed" => ("Failed".into(), None),
        _ if n(u, "reading") > 0 => (
            format!("Storing {}", count(n(u, "reading"), "page")),
            Some(false),
        ),
        _ if meaning && n(u, "embedded") < n(u, "passages") => (
            format!("Indexing {}%", 100 * n(u, "embedded") / n(u, "passages")),
            Some(false),
        ),
        "stopped" => ("Stopped".into(), Some(true)),
        _ => ("Ready".into(), Some(true)),
    }
}
fn list(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(str::to_string)
        .collect()
}
fn joined(v: &Value) -> String {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}
fn clean(text: &str) -> String {
    text.lines()
        .map(|l| l.trim_start_matches('#').trim_start())
        .collect::<Vec<_>>()
        .join("\n")
}

impl KnowledgePage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut line = |hint: &'static str| cx.new(|cx| TextInput::new(cx, hint).single_line());
        let new_name = line("Name a new knowledge pack");
        let url = line("Paste a web address, e.g. en.wikipedia.org/wiki/Barn_owl");
        let focus = line("Look for (optional)");
        let rename_to = line("New name");
        let query = line("Search this pack");
        let find = line("Find a thing by name");
        let rule = [
            line("What the pack is about, e.g. the biology and protection of owls"),
            line("Keep a page only if it has one of these words (separated by commas)"),
            line("Leave out pages with any of these words"),
            line("Fewest words on a page"),
            line("Languages, e.g. en, id (empty: any)"),
        ];
        let submit = |e: &Entity<TextInput>,
                      f: fn(&mut Self, &mut Context<Self>),
                      cx: &mut Context<Self>| {
            cx.subscribe(e, move |this, _, e: &InputEvent, cx| {
                if let InputEvent::Submit = e {
                    f(this, cx)
                }
            })
        };
        let _ = window;
        let subs = vec![
            submit(&new_name, Self::create, cx),
            submit(&url, Self::look, cx),
            submit(&rename_to, Self::save_name, cx),
            submit(&query, Self::search, cx),
            submit(&find, Self::find_things, cx),
        ];
        let mut me = KnowledgePage {
            bases: vec![],
            cur: None,
            docs: vec![],
            units: vec![],
            pages: HashMap::new(),
            open: HashSet::new(),
            status: None,
            error: None,
            tab: Tab::Sources,
            over: None,
            new_name,
            uploading: false,
            watching: false,
            url,
            focus,
            looking: false,
            plan: None,
            plan_error: None,
            rename: None,
            rename_to,
            query,
            search_mode: "hybrid",
            within: None,
            hits: None,
            searching: false,
            graph: None,
            find,
            things: vec![],
            thing: None,
            conflicts: None,
            rule,
            relevance: 0.0,
            rules_loaded: false,
            _subs: subs,
        };
        me.load(cx);
        me
    }

    // ---------------------------------------------------------------- talking to the gateway

    fn path(&self, rest: &str) -> String {
        format!(
            "/v1/kb/{}{rest}",
            net::enc(self.cur.as_deref().unwrap_or(""))
        )
    }

    /// Send a request and hand its reply to `then`, unless another pack was opened meanwhile.
    fn ask(
        &mut self,
        m: Method,
        path: String,
        body: Option<Value>,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, anyhow::Result<Value>, &mut Context<Self>) + 'static,
    ) {
        let kb = self.cur.clone();
        let f = net::call(cx, m, &path, body);
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                if this.cur == kb {
                    then(this, r, cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// A change: say that it worked (or why not) and load the lists again.
    fn change(
        &mut self,
        m: Method,
        path: String,
        body: Option<Value>,
        ok: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let ok = ok.into();
        self.ask(m, path, body, cx, move |this, r, cx| {
            match r {
                Ok(_) if ok.is_empty() => {}
                Ok(_) => ui::toast(cx, ok),
                Err(e) => ui::toast_err(cx, e.to_string()),
            }
            this.load(cx);
        });
    }

    pub fn load(&mut self, cx: &mut Context<Self>) {
        let (fs, fb) = (net::get(cx, "/v1/kb/status"), net::get(cx, "/v1/kb"));
        cx.spawn(async move |this, cx| {
            let (s, b) = (fs.await, fb.await);
            let _ = this.update(cx, |this, cx| {
                this.status = s.ok();
                match b {
                    Ok(v) => {
                        this.bases = v["bases"].as_array().cloned().unwrap_or_default();
                        this.error = None;
                        let there = |c: &String| {
                            this.bases
                                .iter()
                                .any(|b| b["id"].as_str() == Some(c.as_str()))
                        };
                        if !this.cur.as_ref().is_some_and(there) {
                            this.cur = this
                                .bases
                                .first()
                                .and_then(|b| b["id"].as_str())
                                .map(str::to_string);
                        }
                        this.load_sources(cx);
                    }
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The sources and the files of the open pack; looks again every few seconds while something is at work.
    fn load_sources(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.cur.clone() else { return };
        let (fu, fd) = (
            net::get(cx, &self.path("/units")),
            net::get(cx, &self.path("/documents")),
        );
        cx.spawn(async move |this, cx| {
            let (u, d) = (fu.await, fd.await);
            let _ = this.update(cx, |this, cx| {
                if this.cur.as_deref() != Some(&id) {
                    return;
                }
                if let Ok(v) = u {
                    let new = v["units"].as_array().cloned().unwrap_or_default();
                    for x in &new {
                        let Some(was) = this.units.iter().find(|w| w["id"] == x["id"]) else {
                            continue;
                        };
                        if unit_open(was) && !unit_open(x) {
                            let t = s(x, "title");
                            if s(x, "status") == "failed" {
                                ui::toast_err(cx, format!("“{t}” could not be read."));
                            } else {
                                ui::toast(cx, format!("“{t}”: {}", outcome_words(&x["outcome"])));
                            }
                        }
                    }
                    this.units = new;
                }
                if let Ok(v) = d {
                    this.docs = v["documents"].as_array().cloned().unwrap_or_default();
                }
                // The pages of a source come with the documents, in the same order.
                this.pages.clear();
                for d in &this.docs {
                    if let Some(u) = d["unit"].as_str() {
                        this.pages.entry(u.to_string()).or_default().push(d.clone());
                    }
                }
                cx.notify();
                this.watch(cx);
            });
        })
        .detach();
    }

    fn busy(&self) -> bool {
        let meaning = self.meaning();
        self.docs.iter().any(doc_busy)
            || self
                .units
                .iter()
                .any(|u| s(u, "kind") == "web" && unit_state(u, meaning).1 == Some(false))
    }
    fn meaning(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(|v| v["embedder"]["reachable"] == json!(true))
    }

    fn watch(&mut self, cx: &mut Context<Self>) {
        if self.watching || !self.busy() {
            return;
        }
        self.watching = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |this, cx| {
                this.watching = false;
                this.load(cx)
            });
        })
        .detach();
    }

    fn select(&mut self, id: String, cx: &mut Context<Self>) {
        self.cur = Some(id);
        self.docs.clear();
        self.units.clear();
        self.pages.clear();
        self.open.clear();
        self.plan = None;
        self.plan_error = None;
        self.looking = false;
        self.hits = None;
        self.searching = false;
        self.within = None;
        self.graph = None;
        self.things.clear();
        self.thing = None;
        self.conflicts = None;
        self.rules_loaded = false;
        self.rename = None;
        self.over = None;
        self.load_sources(cx);
        self.show(self.tab, cx);
    }

    fn show(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.over = None;
        match tab {
            Tab::Graph => self.load_graph(cx),
            Tab::Rules if !self.rules_loaded => self.load_rules(cx),
            _ => {}
        }
        cx.notify();
    }

    // ---------------------------------------------------------------- packs

    fn name_of(&self, id: &str) -> String {
        self.bases
            .iter()
            .find(|b| b["id"].as_str() == Some(id))
            .map(|b| s(b, "name").to_string())
            .unwrap_or_default()
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let name = self.new_name.read(cx).text().trim().to_string();
        if name.is_empty() {
            return;
        }
        let f = net::post(cx, "/v1/kb", json!({ "name": name, "description": "" }));
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| match r {
                Ok(b) => {
                    this.new_name.update(cx, |i, cx| i.set_text("", cx));
                    ui::toast(cx, "Pack created: add a web address or files to it");
                    this.tab = Tab::Sources;
                    this.select(s(&b, "id").to_string(), cx);
                    this.load(cx)
                }
                Err(e) => ui::toast_err(cx, format!("It was not created. {e}")),
            });
        })
        .detach();
    }

    fn start_rename(
        &mut self,
        unit: Option<String>,
        now: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rename = Some(unit);
        self.rename_to.update(cx, |i, cx| i.set_text(now, cx));
        self.rename_to.update(cx, |i, cx| i.focus(w, cx));
        cx.notify();
    }
    fn save_name(&mut self, cx: &mut Context<Self>) {
        let name = self.rename_to.read(cx).text().trim().to_string();
        let Some(what) = self.rename.take() else {
            return;
        };
        if name.is_empty() {
            return cx.notify();
        }
        match what {
            None => self.change(
                Method::Patch,
                self.path(""),
                Some(json!({ "name": name })),
                "Saved",
                cx,
            ),
            Some(u) => self.change(
                Method::Patch,
                self.path(&format!("/units/{}", net::enc(&u))),
                Some(json!({ "title": name })),
                "Saved",
                cx,
            ),
        }
    }

    /// Ask first, in the system's dialog, then delete.
    fn ask_delete(
        &mut self,
        title: String,
        detail: String,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let me = cx.entity().downgrade();
        ui::confirm(
            window,
            cx,
            &format!("Delete “{title}”?"),
            &detail,
            "Delete",
            move |_, cx| {
                let _ = me.update(cx, |this, cx| {
                    this.change(Method::Delete, path, None, "Deleted", cx)
                });
            },
        );
    }

    // ---------------------------------------------------------------- web addresses

    fn look(&mut self, cx: &mut Context<Self>) {
        let url = self.url.read(cx).text().trim().to_string();
        if url.is_empty() || self.looking {
            return;
        }
        self.looking = true;
        self.plan = None;
        self.plan_error = None;
        let body = json!({ "url": url, "ai": true });
        self.ask(
            Method::Post,
            self.path("/units/preview"),
            Some(body),
            cx,
            |this, r, cx| {
                this.looking = false;
                match r {
                    Ok(p) => {
                        this.focus.update(cx, |i, cx| i.set_text("", cx));
                        let pl = &p["plan"];
                        this.plan = Some(Plan {
                            scope: s(pl, "scope").to_string(),
                            pages: n(pl, "max_pages").max(1),
                            depth: n(pl, "max_depth").max(1),
                            picks: pl["picks"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|x| s(x, "url").to_string())
                                .collect(),
                            only: false,
                            graph: false,
                            refresh: "manual",
                            page: p.clone(),
                        });
                    }
                    Err(e) => this.plan_error = Some(e.to_string()),
                }
            },
        );
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.plan.take() else { return };
        let many = p.scope != "page";
        let suggested = many && p.scope == s(&p.page["plan"], "scope");
        // In the order the page suggests them, not the set's.
        let picks: Vec<&str> = p.page["plan"]["picks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| s(x, "url"))
            .filter(|u| suggested && p.picks.contains(*u))
            .collect();
        let body = json!({
            "url": p.page["url"], "title": p.page["title"], "summary": p.page["plan"]["summary"],
            "scope": p.scope, "max_pages": if many { p.pages } else { 1 }, "max_depth": if many { p.depth } else { 0 },
            "focus": self.focus.read(cx).text().trim(), "picks": picks, "only_picks": suggested && p.only,
            "graph": p.graph, "refresh": p.refresh,
        });
        let title = s(&p.page, "title").to_string();
        self.ask(
            Method::Post,
            self.path("/units"),
            Some(body),
            cx,
            move |this, r, cx| {
                match r {
                    Ok(_) => {
                        ui::toast(cx, format!("Reading “{title}”"));
                        this.url.update(cx, |i, cx| i.set_text("", cx));
                    }
                    Err(e) => {
                        ui::toast_err(cx, format!("The source was not added. {e}"));
                        this.plan = Some(p);
                    }
                }
                this.load(cx);
            },
        );
    }

    fn upload(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.cur.clone() else { return };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add to the pack".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Ok(f) = this.update(cx, |this, cx| {
                this.uploading = true;
                cx.notify();
                net::upload(cx, &format!("/v1/kb/{}/documents", net::enc(&id)), paths)
            }) else {
                return;
            };
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                this.uploading = false;
                match r {
                    Ok(v) => {
                        let added = v["documents"].as_array().map_or(0, |a| a.len());
                        match v["refused"].as_array().and_then(|a| a.first()) {
                            Some(r) => ui::toast_err(
                                cx,
                                format!(
                                    "{added} added. Not added: {}",
                                    r["message"]
                                        .as_str()
                                        .or(r["reason"].as_str())
                                        .or(r.as_str())
                                        .unwrap_or("a file that cannot be read")
                                ),
                            ),
                            None => ui::toast(cx, format!("{added} added: they are being read")),
                        }
                    }
                    Err(e) => ui::toast_err(cx, format!("The files were not added. {e}")),
                }
                this.load(cx);
            });
        })
        .detach();
    }

    // ---------------------------------------------------------------- search, passages, study

    fn search(&mut self, cx: &mut Context<Self>) {
        let q = self.query.read(cx).text().trim().to_string();
        if q.is_empty() {
            self.hits = None;
            return cx.notify();
        }
        self.searching = true;
        let body = json!({ "query": q, "k": 8, "mode": self.search_mode,
            "units": self.within.iter().collect::<Vec<_>>() });
        self.ask(
            Method::Post,
            self.path("/search"),
            Some(body),
            cx,
            |this, r, cx| {
                this.searching = false;
                match r {
                    Ok(v) => this.hits = Some(v),
                    Err(e) => ui::toast_err(cx, format!("The search did not finish. {e}")),
                }
            },
        );
    }

    fn read(
        &mut self,
        doc: String,
        title: String,
        offset: u64,
        mark: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let path = self.path(&format!(
            "/documents/{}/chunks?offset={offset}&limit=50",
            net::enc(&doc)
        ));
        self.over = Some(Over::Passages {
            doc,
            title,
            offset,
            mark,
            data: None,
        });
        self.ask(Method::Get, path, None, cx, |this, r, cx| match r {
            Ok(v) => {
                if let Some(Over::Passages { data, .. }) = &mut this.over {
                    *data = Some(v);
                }
            }
            Err(e) => {
                this.over = None;
                ui::toast_err(cx, e.to_string());
            }
        });
    }

    fn study(&mut self, unit: String, cx: &mut Context<Self>) {
        let path = self.path(&format!("/units/{}/study", net::enc(&unit)));
        self.over = Some(Over::Study {
            unit,
            data: None,
            questions: vec![],
            shown: HashSet::new(),
            next: Some(0),
            dropped: 0,
            busy: false,
        });
        self.ask(Method::Get, path, None, cx, |this, r, cx| match r {
            Ok(v) => {
                if let Some(Over::Study { data, .. }) = &mut this.over {
                    *data = Some(v);
                }
            }
            Err(e) => {
                this.over = None;
                ui::toast_err(cx, e.to_string());
            }
        });
    }

    fn more_questions(&mut self, cx: &mut Context<Self>) {
        let Some(Over::Study {
            unit, next, busy, ..
        }) = &mut self.over
        else {
            return;
        };
        let (Some(start), false) = (*next, *busy) else {
            return;
        };
        *busy = true;
        let of = unit.clone();
        let path = self.path(&format!("/units/{}/questions", net::enc(&of)));
        self.ask(
            Method::Post,
            path,
            Some(json!({ "n": 3, "start": start })),
            cx,
            move |this, r, cx| {
                let Some(Over::Study {
                    unit,
                    questions,
                    next,
                    dropped,
                    busy,
                    ..
                }) = &mut this.over
                else {
                    return;
                };
                if *unit != of {
                    return;
                }
                *busy = false;
                match r {
                    Ok(v) => {
                        let new = v["questions"].as_array().cloned().unwrap_or_default();
                        if new.is_empty() {
                            ui::toast(cx, "No question passed the check this time.");
                        }
                        questions.extend(new);
                        *next = v["next"].as_u64();
                        *dropped += n(&v, "dropped");
                    }
                    Err(e) => ui::toast_err(cx, e.to_string()),
                }
            },
        );
    }

    fn chat(&mut self, units: Vec<String>, draft: String, cx: &mut Context<Self>) {
        let Some(id) = self.cur.clone() else { return };
        let name = self.name_of(&id);
        cx.emit(KnowledgeEvent::Ask {
            kb: (id, name),
            units,
            draft,
        });
    }

    // ---------------------------------------------------------------- the graph and the rules

    fn load_graph(&mut self, cx: &mut Context<Self>) {
        self.ask(
            Method::Get,
            self.path("/graph?depth=1&limit=40"),
            None,
            cx,
            |this, r, cx| match r {
                Ok(v) => {
                    let building = v["progress"]["building"] == json!(true);
                    this.graph = Some(v);
                    if building && this.tab == Tab::Graph {
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_secs(5)).await;
                            let _ = this.update(cx, |this, cx| {
                                if this.tab == Tab::Graph {
                                    this.load_graph(cx)
                                }
                            });
                        })
                        .detach();
                    }
                }
                Err(e) => ui::toast_err(cx, format!("The graph could not be loaded. {e}")),
            },
        );
        self.ask(
            Method::Get,
            self.path("/graph/conflicts"),
            None,
            cx,
            |this, r, _| this.conflicts = r.ok().and_then(|v| v["conflicts"].as_array().cloned()),
        );
    }

    fn find_things(&mut self, cx: &mut Context<Self>) {
        let q = self.find.read(cx).text().trim().to_string();
        if q.is_empty() {
            self.things.clear();
            return cx.notify();
        }
        let path = self.path(&format!("/graph/entities?q={}", net::enc(&q)));
        self.ask(Method::Get, path, None, cx, |this, r, cx| match r {
            Ok(v) => {
                this.things = v["entities"].as_array().cloned().unwrap_or_default();
                if this.things.is_empty() {
                    ui::toast(cx, "Nothing in the graph has that name.");
                }
            }
            Err(e) => ui::toast_err(cx, e.to_string()),
        });
    }

    fn open_thing(&mut self, v: Value, cx: &mut Context<Self>) {
        let path = self.path(&format!("/graph/entities/{}", net::enc(s(&v, "id"))));
        let id = v["id"].clone();
        self.thing = Some((v, None));
        self.ask(Method::Get, path, None, cx, move |this, r, cx| match r {
            Ok(d) => {
                if let Some((v, slot)) = &mut this.thing
                    && v["id"] == id
                {
                    *slot = Some(d);
                }
            }
            Err(e) => ui::toast_err(cx, e.to_string()),
        });
    }

    fn build_graph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let g = self.graph.clone().unwrap_or_default();
        let left = n(&g["progress"], "passages").saturating_sub(n(&g["progress"], "passages_read"));
        let me = cx.entity().downgrade();
        ui::confirm(
            window,
            cx,
            "Build the knowledge graph?",
            &format!(
                "The quick model reads {left} passages for names and relations. That takes about {} minutes on this \
                 computer; Chat keeps working, but answers are slower meanwhile. Once started it runs to the end.",
                (left * 15 / 60).max(1)
            ),
            "Build the graph",
            move |_, cx| {
                let _ = me.update(cx, |this, cx| {
                    this.ask(
                        Method::Post,
                        this.path("/graph/build"),
                        Some(json!({})),
                        cx,
                        |this, r, cx| {
                            match r {
                                Ok(_) => ui::toast(cx, "Reading the passages for the graph"),
                                Err(e) => ui::toast_err(cx, e.to_string()),
                            }
                            this.load_graph(cx)
                        },
                    )
                });
            },
        );
    }

    fn export_graph(&mut self, format: &'static str, ext: &str, cx: &mut Context<Self>) {
        let dir = std::env::var_os("HOME")
            .or(std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(&format!("knowledge-graph.{ext}")));
        let f = net::get_bytes(cx, &self.path(&format!("/graph/export?format={format}")));
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            let r = match f.await {
                Ok(b) => std::fs::write(&path, b).map_err(anyhow::Error::from),
                Err(e) => Err(e),
            };
            cx.update(|cx| match r {
                Ok(_) => ui::toast(cx, format!("Saved as {}", path.display())),
                Err(e) => ui::toast_err(cx, format!("The graph was not saved. {e}")),
            });
        })
        .detach();
    }

    fn load_rules(&mut self, cx: &mut Context<Self>) {
        self.ask(
            Method::Get,
            self.path("/criteria"),
            None,
            cx,
            |this, r, cx| match r {
                Ok(c) => {
                    let text = [
                        s(&c, "about").to_string(),
                        joined(&c["include"]),
                        joined(&c["exclude"]),
                        n(&c, "min_words").to_string(),
                        joined(&c["languages"]),
                    ];
                    for (i, t) in this.rule.iter().zip(text) {
                        i.update(cx, |i, cx| i.set_text(t, cx));
                    }
                    this.relevance = c["min_relevance"].as_f64().unwrap_or(0.0);
                    this.rules_loaded = true;
                }
                Err(e) => ui::toast_err(cx, format!("The rules could not be loaded. {e}")),
            },
        );
    }

    fn save_rules(&mut self, cx: &mut Context<Self>) {
        let v: Vec<String> = self
            .rule
            .iter()
            .map(|i| i.read(cx).text().trim().to_string())
            .collect();
        let words = if v[3].is_empty() {
            Some(0)
        } else {
            v[3].parse::<u32>().ok()
        };
        let Some(words) = words else {
            return ui::toast_err(cx, "The fewest words on a page must be a number.");
        };
        let body = json!({ "about": v[0], "include": list(&v[1]), "exclude": list(&v[2]),
            "min_words": words, "languages": list(&v[4]), "min_relevance": self.relevance });
        self.change(
            Method::Put,
            self.path("/criteria"),
            Some(body),
            "Saved. It applies to pages read from now on.",
            cx,
        );
    }
}

// ---------------------------------------------------------------- drawing

fn field(i: &Entity<TextInput>, t: &Theme) -> Div {
    div()
        .flex_1()
        .min_w(px(160.))
        .px_2()
        .h(px(32.))
        .flex()
        .items_center()
        .rounded(px(8.))
        .bg(t.surface2)
        .border_1()
        .border_color(t.border)
        .text_size(px(13.))
        .child(i.clone())
}
fn small(text: impl Into<gpui::SharedString>, t: &Theme) -> Div {
    div()
        .text_size(px(12.))
        .text_color(t.muted)
        .child(text.into())
}
fn strong(text: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}
fn quote(text: &str, t: &Theme) -> Div {
    div()
        .border_l_2()
        .border_color(t.accent)
        .pl_2()
        .text_size(px(12.5))
        .text_color(t.muted)
        .child(format!("“{text}”"))
}
/// One of several choices: the chosen one is filled.
fn option(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    on: bool,
    t: &Theme,
) -> Stateful<Div> {
    button(id, label, if on { Kind::Plain } else { Kind::Ghost }, t)
        .h(px(28.))
        .when(on, |d| d.bg(t.surface3))
}
fn tick(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    on: bool,
    t: &Theme,
) -> Stateful<Div> {
    let label = label.into();
    ui::reach(div().id(id.into()), label.clone(), t)
        .flex()
        .items_center()
        .gap_1p5()
        .rounded(px(6.))
        .cursor_pointer()
        .text_size(px(12.5))
        .child(
            div()
                .size(px(15.))
                .flex_none()
                .rounded(px(4.))
                .border_1()
                .border_color(if on { t.accent } else { t.border })
                .when(on, |d| {
                    d.bg(t.accent).child(icon("check", 13., t.accent_ink))
                }),
        )
        .child(label)
}
fn open_url(url: &str, cx: &mut App) {
    if url.starts_with("https://") || url.starts_with("http://") {
        cx.open_url(url)
    }
}

impl KnowledgePage {
    fn draw_side(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows: Vec<AnyElement> = self
            .bases
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let id = s(b, "id").to_string();
                let on = self.cur.as_deref() == Some(id.as_str());
                let web = n(b, "web_units");
                let mut about = vec![];
                if web > 0 {
                    about.push(count(web, "web source"));
                }
                about.push(count(n(b, "documents"), "document"));
                about.push(count(n(b, "chunks"), "passage"));
                if n(b, "crawling") > 0 {
                    about.push("reading".into());
                }
                ui::reach(div().id(("kb", i)), s(b, "name").to_string(), t)
                    .px_2()
                    .py_2()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(t.surface3))
                    .hover(|s| s.bg(t.surface2))
                    .on_click(cx.listener(move |this, _, _, cx| this.select(id.clone(), cx)))
                    .child(strong(s(b, "name").to_string()))
                    .child(small(about.join(" · "), t))
                    .into_any_element()
            })
            .collect();
        div()
            .w(px(280.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(t.surface)
            .border_r_1()
            .border_color(t.border)
            .child(ui::section_title("KNOWLEDGE PACKS", t))
            .child(div().flex().child(field(&self.new_name, t)))
            .child(
                div()
                    .id("kb-list")
                    .flex_1()
                    .min_w_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(rows),
            )
    }

    fn draw_head(&self, b: &Value, t: &Theme, cx: &mut Context<Self>) -> Div {
        let name = s(b, "name").to_string();
        let (n2, docs) = (name.clone(), n(b, "documents"));
        let renaming = self.rename == Some(None);
        let tabs = [
            (Tab::Sources, "Sources"),
            (Tab::Search, "Search"),
            (Tab::Graph, "Knowledge graph"),
            (Tab::Rules, "What belongs here"),
        ];
        card(t)
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .when(!renaming, |d| {
                        d.child(
                            div()
                                .text_size(px(17.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(name.clone()),
                        )
                    })
                    .when(renaming, |d| d.child(self.draw_rename(t, cx)))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                button("kb-ask", "Ask in Chat", Kind::Primary, t).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.chat(vec![], String::new(), cx)
                                    }),
                                ),
                            )
                            .child(button("kb-ren", "Rename", Kind::Plain, t).on_click(
                                cx.listener(move |this, _, w, cx| {
                                    this.start_rename(None, name.clone(), w, cx)
                                }),
                            ))
                            .child(button("kb-del", "Delete", Kind::Danger, t).on_click(
                                cx.listener(move |this, _, w, cx| {
                                    let detail = format!(
                                        "Its {} and everything learned from them are removed from this computer. This \
                                         cannot be undone. Files you added are not touched where they came from.",
                                        count(docs, "document")
                                    );
                                    this.ask_delete(n2.clone(), detail, this.path(""), w, cx)
                                }),
                            )),
                    ),
            )
            .when(!s(b, "description").is_empty(), |d| {
                d.child(small(s(b, "description").to_string(), t))
            })
            .child(
                div().flex().flex_wrap().gap_1().children(
                    tabs.into_iter().enumerate().map(|(i, (tab, label))| {
                        option(("kb-tab", i), label, self.tab == tab && self.over.is_none(), t)
                            .on_click(cx.listener(move |this, _, _, cx| this.show(tab, cx)))
                    }),
                ),
            )
    }

    fn draw_rename(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        div()
            .flex_1()
            .flex()
            .items_center()
            .gap_2()
            .child(field(&self.rename_to, t))
            .child(
                button("ren-ok", "Save", Kind::Primary, t)
                    .on_click(cx.listener(|this, _, _, cx| this.save_name(cx))),
            )
            .child(
                button("ren-no", "Cancel", Kind::Ghost, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.rename = None;
                        cx.notify()
                    },
                )),
            )
    }

    fn draw_sources(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let crawl = self
            .status
            .as_ref()
            .is_some_and(|v| v["crawl"]["enabled"] == json!(true));
        let web: Vec<Value> = self
            .units
            .iter()
            .filter(|u| s(u, "kind") == "web")
            .cloned()
            .collect();
        let files: Vec<Value> = self
            .docs
            .iter()
            .filter(|d| d["unit"].is_null())
            .cloned()
            .collect();
        let units: Vec<Div> = web
            .iter()
            .enumerate()
            .map(|(i, u)| self.draw_unit(i, u, t, cx))
            .collect();
        let docs: Vec<Div> = files
            .iter()
            .enumerate()
            .map(|(i, d)| self.draw_doc(("file", i), d, false, t, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .when(crawl, |d| {
                d.child(
                    card(t)
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(strong("From the web"))
                        .child(small("An article, a web book, a manual or a file. The pages are read on this computer and kept in this pack.", t))
                        .child(
                            div().flex().gap_2().child(field(&self.url, t)).child(
                                button(
                                    "kb-look",
                                    if self.looking { "Reading the page…" } else { "Look at it" },
                                    Kind::Primary,
                                    t,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.look(cx))),
                            ),
                        )
                        .when_some(self.plan_error.clone(), |d, e| d.child(ui::notice(e, true, t)))
                        .when_some(self.plan.as_ref(), |d, p| d.child(self.draw_plan(p, t, cx)))
                        .children(units),
                )
            })
            .child(
                card(t)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(strong("Files"))
                            .child(
                                button(
                                    "kb-up",
                                    if self.uploading { "Adding…" } else { "Add files" },
                                    Kind::Plain,
                                    t,
                                )
                                .child(icon("upload", 14., t.muted))
                                .on_click(cx.listener(|this, _, _, cx| this.upload(cx))),
                            ),
                    )
                    .child(small("PDF, Word, PowerPoint (also .ppt), Excel, CSV, LaTeX, e-books (EPUB), web pages, Markdown and text.", t))
                    .children(docs),
            )
    }

    fn draw_plan(&self, p: &Plan, t: &Theme, cx: &mut Context<Self>) -> Div {
        let (v, pl) = (&p.page, &p.page["plan"]);
        let many = p.scope != "page";
        let suggested = p.scope == s(pl, "scope");
        let why = if suggested {
            s(pl, "reason").to_string()
        } else {
            SCOPES
                .iter()
                .find(|x| x.0 == p.scope)
                .map_or(String::new(), |x| x.2.into())
        };
        let picks: Vec<Value> = pl["picks"].as_array().cloned().unwrap_or_default();
        let facts = v["facts"].as_array().cloned().unwrap_or_default();
        let outline = v["outline"].as_array().cloned().unwrap_or_default();
        let existing = v["existing"].is_string();
        let step = |id: &'static str,
                    label: String,
                    f: fn(&mut Plan, i64),
                    by: i64,
                    cx: &mut Context<Self>| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    button((id, 0usize), "−", Kind::Plain, t)
                        .h(px(26.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(p) = &mut this.plan {
                                f(p, -by)
                            }
                            cx.notify()
                        })),
                )
                .child(div().text_size(px(12.5)).child(label))
                .child(
                    button((id, 1usize), "+", Kind::Plain, t)
                        .h(px(26.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(p) = &mut this.plan {
                                f(p, by)
                            }
                            cx.notify()
                        })),
                )
        };
        div()
            .p_3()
            .rounded(px(10.))
            .bg(t.surface2)
            .flex()
            .flex_col()
            .gap_2()
            .child(strong(s(v, "title").to_string()))
            .child(small(
                format!(
                    "{} · {} words · {}",
                    s(v, "kind"),
                    n(v, "words"),
                    short_url(s(v, "url"))
                ),
                t,
            ))
            .when(existing, |d| {
                d.child(ui::notice(
                    "This address is already in this pack. Check it for changes in the list below.",
                    false,
                    t,
                ))
            })
            .when(!s(v, "note").is_empty(), |d| {
                d.child(ui::notice(s(v, "note").to_string(), false, t))
            })
            .child(div().text_size(px(13.)).child(s(pl, "summary").to_string()))
            .when(!facts.is_empty(), |d| {
                d.child(small(
                    facts
                        .iter()
                        .take(6)
                        .map(|f| format!("{}: {}", s(f, "label"), s(f, "value")))
                        .collect::<Vec<_>>()
                        .join("  ·  "),
                    t,
                ))
            })
            .when(!outline.is_empty(), |d| {
                d.child(small(
                    format!(
                        "Outline: {}",
                        outline
                            .iter()
                            .take(12)
                            .map(|h| s(h, "text"))
                            .collect::<Vec<_>>()
                            .join("  ›  ")
                    ),
                    t,
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(SCOPES.iter().enumerate().map(|(i, (id, label, _))| {
                        option(("scope", i), *label, p.scope == *id, t).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if let Some(p) = &mut this.plan {
                                    p.scope = id.to_string();
                                    if *id != "page" && p.pages < 2 {
                                        p.pages = 20;
                                    }
                                }
                                cx.notify()
                            },
                        ))
                    })),
            )
            .child(small(why, t))
            .when(many, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(step(
                            "pages",
                            format!("at most {}", count(p.pages, "page")),
                            |p, by| {
                                // 1, 5, 10, 15 ...
                                let v = if p.pages == 1 && by > 0 {
                                    by
                                } else {
                                    p.pages as i64 + by
                                };
                                p.pages = v.clamp(1, 500) as u64
                            },
                            5,
                            cx,
                        ))
                        .child(step(
                            "depth",
                            format!("{} away", count(p.depth, "link")),
                            |p, by| p.depth = (p.depth as i64 + by).clamp(1, 5) as u64,
                            1,
                            cx,
                        ))
                        .child(field(&self.focus, t)),
                )
                .when(suggested && !picks.is_empty(), |d| {
                    d.child(small("Suggested, read first:", t))
                        .child(div().flex().flex_wrap().gap_x_4().gap_y_1().children(
                            picks.iter().enumerate().map(|(i, x)| {
                                let url = s(x, "url").to_string();
                                let label = if s(x, "text").is_empty() {
                                    short_url(&url)
                                } else {
                                    s(x, "text").to_string()
                                };
                                tick(("pick", i), label, p.picks.contains(&url), t).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if let Some(p) = &mut this.plan
                                            && !p.picks.remove(&url)
                                        {
                                            p.picks.insert(url.clone());
                                        }
                                        cx.notify()
                                    }),
                                )
                            }),
                        ))
                        .child(
                            tick("only", "Only these, nothing else", p.only, t).on_click(
                                cx.listener(|this, _, _, cx| {
                                    if let Some(p) = &mut this.plan {
                                        p.only = !p.only
                                    }
                                    cx.notify()
                                }),
                            ),
                        )
                })
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(small("Check for changes:", t))
                    .children(REFRESH.iter().enumerate().map(|(i, (id, label))| {
                        option(("when", i), *label, p.refresh == *id, t).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if let Some(p) = &mut this.plan {
                                    p.refresh = id
                                }
                                cx.notify()
                            },
                        ))
                    })),
            )
            .child(
                tick(
                    "plan-graph",
                    "Read the pages for the knowledge graph too (slow: about 15 seconds a passage)",
                    p.graph,
                    t,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(p) = &mut this.plan {
                        p.graph = !p.graph
                    }
                    cx.notify()
                })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(!existing, |d| {
                        d.child(
                            button("plan-add", "Add to this pack", Kind::Primary, t)
                                .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
                        )
                    })
                    .child(
                        button("plan-no", "Close", Kind::Ghost, t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.plan = None;
                                cx.notify()
                            },
                        )),
                    )
                    .child(small("Please respect the site's terms and copyright.", t)),
            )
    }

    fn draw_unit(&self, i: usize, u: &Value, t: &Theme, cx: &mut Context<Self>) -> Div {
        let id = s(u, "id").to_string();
        let title = s(u, "title").to_string();
        let on = self.open.contains(&id);
        let busy = unit_open(u);
        let (state, good) = unit_state(u, self.meaning());
        let (fg, bg) = match good {
            Some(true) => (t.ok, t.ok_bg),
            Some(false) => (t.warn, t.warn_bg),
            None => (t.bad, t.bad_bg),
        };
        let mut about = vec![
            count(n(u, "pages"), "page"),
            count(n(u, "passages"), "passage"),
        ];
        if n(u, "gone") > 0 {
            about.push(format!("{} no longer at the source", n(u, "gone")));
        }
        if let Some(c) = u["checked_at"].as_str() {
            about.push(format!("checked {}", c.get(..10).unwrap_or(c)));
        }
        let o = &u["outcome"];
        let skipped = o["skipped"].as_array().cloned().unwrap_or_default();
        let pages = self.pages.get(&id).cloned().unwrap_or_default();
        let has = n(u, "pages") > 0;
        let unit_path = self.path(&format!("/units/{}", net::enc(&id)));
        let (p1, p2, p3, p4) = (
            format!("{unit_path}/stop"),
            format!("{unit_path}/refresh"),
            unit_path.clone(),
            unit_path,
        );
        let (i1, i2, i3, i4) = (id.clone(), id.clone(), id.clone(), id.clone());
        let (t1, t2, t3) = (title.clone(), title.clone(), title.clone());
        let url = s(u, "url").to_string();
        let count_pages = n(u, "pages");
        let refresh = s(u, "refresh").to_string();
        div()
            .border_1()
            .border_color(t.border)
            .rounded(px(10.))
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        ui::reach(
                            div().id(("unit", i)),
                            format!("{} {title}", if on { "Hide the pages of" } else { "Show the pages of" }),
                            t,
                        )
                        .flex_1()
                        .min_w_0()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.open.remove(&i1) {
                                this.open.insert(i1.clone());
                            }
                            cx.notify()
                        }))
                        .child(strong(format!("{} {title}", if on { "▾" } else { "▸" })))
                        .child(small(about.join(" · "), t)),
                    )
                    .child(chip(state, fg, bg)),
            )
            .when(!s(u, "error").is_empty(), |d| {
                d.child(div().text_size(px(12.)).text_color(t.bad).child(s(u, "error").to_string()))
            })
            .when(self.rename.as_ref() == Some(&Some(id.clone())), |d| {
                d.child(self.draw_rename(t, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .when(busy, |d| {
                        d.child(button(("u-stop", i), "Stop", Kind::Plain, t).h(px(28.)).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.change(Method::Post, p1.clone(), Some(json!({})), "Stopping. The pages read so far are kept.", cx)
                            }),
                        ))
                    })
                    .when(!busy && has, |d| {
                        d.child(button(("u-ask", i), "Ask", Kind::Plain, t).h(px(28.)).on_click(
                            cx.listener(move |this, _, _, cx| this.chat(vec![i2.clone()], String::new(), cx)),
                        ))
                        .child(button(("u-study", i), "Study", Kind::Plain, t).h(px(28.)).on_click(
                            cx.listener(move |this, _, _, cx| this.study(i3.clone(), cx)),
                        ))
                    })
                    .when(!busy, |d| {
                        d.child(button(("u-check", i), "Check for changes", Kind::Plain, t).h(px(28.)).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.change(Method::Post, p2.clone(), Some(json!({})), format!("Checking “{t1}” for changes"), cx)
                            }),
                        ))
                    })
                    .child(button(("u-open", i), "Open the page", Kind::Ghost, t).h(px(28.)).on_click(
                        move |_, _, cx| open_url(&url, cx),
                    ))
                    .child(button(("u-ren", i), "Rename", Kind::Ghost, t).h(px(28.)).on_click(
                        cx.listener(move |this, _, w, cx| this.start_rename(Some(i4.clone()), t2.clone(), w, cx)),
                    ))
                    .child(button(("u-del", i), "Delete", Kind::Ghost, t).h(px(28.)).on_click(
                        cx.listener(move |this, _, w, cx| {
                            let detail = format!(
                                "Its {}, their passages and the facts only they state are deleted from this pack. This \
                                 cannot be undone; the address can be added again.",
                                count(count_pages, "page")
                            );
                            this.ask_delete(t3.clone(), detail, p3.clone(), w, cx)
                        }),
                    )),
            )
            .when(on, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .child(small("Check for changes:", t))
                        .children(REFRESH.iter().enumerate().map(|(k, (v, label))| {
                            let p = p4.clone();
                            option(("u-when", i * 4 + k), *label, refresh == *v, t).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.change(Method::Patch, p.clone(), Some(json!({ "refresh": v })), "Saved", cx)
                                }),
                            )
                        })),
                )
                .when(o.is_object() && !busy, |d| {
                    d.child(small(format!("Last check: {}", outcome_words(o)), t))
                })
                .children(
                    pages
                        .iter()
                        .enumerate()
                        .map(|(k, p)| self.draw_doc(("page", i * 1000 + k), p, true, t, cx)),
                )
                .when(!skipped.is_empty(), |d| {
                    d.child(small(format!("{} left out:", count(n(o, "skipped_total"), "page")), t))
                        .children(skipped.iter().take(20).map(|x| {
                            small(format!("{} · {}", short_url(s(x, "url")), skip_words(s(x, "reason"))), t)
                        }))
                })
            })
    }

    /// One document: a file, or a page of a web source.
    fn draw_doc(
        &self,
        key: (&'static str, usize),
        d: &Value,
        page: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let st = s(d, "status");
        let (fg, bg) = match st {
            "ready" => (t.ok, t.ok_bg),
            "failed" | "error" => (t.bad, t.bad_bg),
            _ => (t.warn, t.warn_bg),
        };
        let title = d["title"]
            .as_str()
            .or(d["filename"].as_str())
            .unwrap_or("")
            .to_string();
        let id = s(d, "id").to_string();
        let path = self.path(&format!("/documents/{}", net::enc(&id)));
        let again = format!("{path}/reingest");
        let (t1, t2, t3) = (title.clone(), title.clone(), title.clone());
        let mut about = vec![];
        if !page {
            about.push(s(d, "kind").to_string());
        }
        about.push(count(n(d, "n_chunks"), "passage"));
        if let Some(p) = d["pages"].as_u64() {
            about.push(count(p, "page"));
        }
        if let Some(x) = d["fetched_at"].as_str() {
            about.push(format!("read {}", x.get(..10).unwrap_or(x)));
        }
        if d["gone"] == json!(true) {
            about.push("no longer at the source".into());
        }
        let url = s(d, "url").to_string();
        let (k, i) = key;
        div()
            .flex()
            .items_center()
            .gap_2()
            .py_1p5()
            .border_b_1()
            .border_color(t.border)
            .child(icon("file", 15., t.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_size(px(13.)).child(title))
                    .child(small(about.join(" · "), t))
                    .when(!s(d, "error").is_empty(), |x| {
                        x.child(div().text_size(px(12.)).text_color(t.bad).child(s(d, "error").to_string()))
                    }),
            )
            .child(chip(
                match st {
                    "ready" => "Ready",
                    "failed" | "error" => "Failed",
                    "embedding" => "Indexing",
                    "queued" => "Waiting",
                    _ => "Reading",
                },
                fg,
                bg,
            ))
            .when(n(d, "n_chunks") > 0, |x| {
                x.child(
                    button(gpui::SharedString::from(format!("{k}-read-{i}")), "Passages", Kind::Ghost, t)
                        .h(px(28.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.read(id.clone(), t1.clone(), 0, None, cx)
                        })),
                )
            })
            .when(page, |x| {
                x.child(
                    button(gpui::SharedString::from(format!("{k}-web-{i}")), "Open", Kind::Ghost, t)
                        .h(px(28.))
                        .on_click(move |_, _, cx| open_url(&url, cx)),
                )
            })
            .when(!page && !doc_busy(d), |x| {
                x.child(
                    icon_button(gpui::SharedString::from(format!("{k}-again-{i}")), "retry", "Read again", t)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change(Method::Post, again.clone(), Some(json!({})), format!("Reading “{t2}” again"), cx)
                        })),
                )
            })
            .child(
                icon_button(
                    gpui::SharedString::from(format!("{k}-del-{i}")),
                    "x",
                    if page { "Remove this page" } else { "Delete this file" },
                    t,
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    let detail = if page {
                        "The page and its passages are deleted from this pack. Checking the source again will not bring it back."
                    } else {
                        "The stored copy and its passages are deleted from this pack. The original file is not touched."
                    };
                    this.ask_delete(t3.clone(), detail.into(), path.clone(), w, cx)
                })),
            )
    }

    fn draw_search(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let hits = self
            .hits
            .as_ref()
            .and_then(|h| h["results"].as_array())
            .cloned();
        let took = self.hits.as_ref().and_then(|h| h["took_ms"].as_f64());
        let sources: Vec<(Option<String>, String)> = std::iter::once((None, "Every source".into()))
            .chain(
                self.units
                    .iter()
                    .filter(|u| n(u, "pages") > 0)
                    .map(|u| (Some(s(u, "id").to_string()), s(u, "title").to_string())),
            )
            .collect();
        card(t)
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div().flex().gap_2().child(field(&self.query, t)).child(
                    button(
                        "kb-find",
                        if self.searching {
                            "Searching…"
                        } else {
                            "Search"
                        },
                        Kind::Primary,
                        t,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(MODES.iter().enumerate().map(|(i, (m, label))| {
                        option(("smode", i), *label, self.search_mode == *m, t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.search_mode = m;
                                this.search(cx)
                            }),
                        )
                    })),
            )
            .when(sources.len() > 2, |d| {
                d.child(
                    div()
                        .id("kb-within")
                        .max_h(px(96.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(sources.into_iter().enumerate().map(|(i, (id, label))| {
                            option(("within", i), label, self.within == id, t).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.within = id.clone();
                                    this.search(cx)
                                }),
                            )
                        })),
                )
            })
            .when_some(hits, |d, hits| {
                let none = hits.is_empty();
                d.child(small(
                    if none {
                        "No passage matches. Try other words.".to_string()
                    } else {
                        format!(
                            "{} in {}",
                            count(hits.len() as u64, "passage"),
                            ui::fmt_ms(took.unwrap_or(0.0))
                        )
                    },
                    t,
                ))
                .children(hits.into_iter().enumerate().map(|(i, h)| {
                    let (doc, title) =
                        (s(&h, "doc_id").to_string(), s(&h, "doc_title").to_string());
                    let (at, mark) = (n(&h, "ord") / 50 * 50, s(&h, "chunk_id").to_string());
                    let url = s(&h, "url").to_string();
                    let mut head = title.clone();
                    if !s(&h, "heading").is_empty() && s(&h, "heading") != title {
                        head = format!("{head} › {}", s(&h, "heading"));
                    }
                    if let Some(p) = h["page"].as_u64() {
                        head = format!("{head} · page {p}");
                    }
                    div()
                        .p_3()
                        .rounded(px(10.))
                        .bg(t.surface2)
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(strong(head))
                        .child(
                            div()
                                .id(("hit-text", i))
                                .max_h(px(220.))
                                .overflow_y_scroll()
                                .text_size(px(13.))
                                .child(clean(s(&h, "text"))),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_1()
                                .child(
                                    button(("hit-open", i), "Open in the document", Kind::Ghost, t)
                                        .h(px(26.))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.read(
                                                doc.clone(),
                                                title.clone(),
                                                at,
                                                Some(mark.clone()),
                                                cx,
                                            )
                                        })),
                                )
                                .when(!url.is_empty(), |d| {
                                    d.child(
                                        button(("hit-web", i), "Open the page", Kind::Ghost, t)
                                            .h(px(26.))
                                            .on_click(move |_, _, cx| open_url(&url, cx)),
                                    )
                                }),
                        )
                }))
            })
    }

    fn draw_graph(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let Some(g) = &self.graph else {
            return card(t).p_4().child(small("Loading…", t));
        };
        let (st, p) = (&g["stats"], &g["progress"]);
        let left = n(p, "passages").saturating_sub(n(p, "passages_read"));
        let building = p["building"] == json!(true);
        let nodes = if self.things.is_empty() {
            g["nodes"].as_array().cloned().unwrap_or_default()
        } else {
            self.things.clone()
        };
        let typed = s(g, "source") != "text";
        let conflicts = self.conflicts.clone().unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                card(t)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(strong(format!(
                                "{} · {} · {}",
                                count(n(st, "entities"), "thing"),
                                count(n(st, "relations"), "relation"),
                                count(n(st, "communities"), "group")
                            )))
                            .when(building, |d| {
                                d.child(chip(format!("Reading {} of {} passages", n(p, "passages_read"), n(p, "passages")), t.warn, t.warn_bg))
                            })
                            .when(!building && left > 0 && g["enabled"] == json!(true), |d| {
                                d.child(button("g-build", "Build the graph", Kind::Primary, t).on_click(
                                    cx.listener(|this, _, w, cx| this.build_graph(w, cx)),
                                ))
                            }),
                    )
                    .when(!typed && !nodes.is_empty(), |d| {
                        d.child(small("Read from the text of your sources. Build the full graph to add relations with the sentences that state them.", t))
                    })
                    .child(div().flex().gap_2().child(field(&self.find, t)).child(
                        button("g-find", "Find", Kind::Plain, t)
                            .on_click(cx.listener(|this, _, _, cx| this.find_things(cx))),
                    ))
                    .child(div().flex().flex_wrap().gap_1().children(
                        nodes.into_iter().take(40).enumerate().map(|(i, v)| {
                            let on = self.thing.as_ref().is_some_and(|(x, _)| x["id"] == v["id"]);
                            option(("thing", i), format!("{} ({})", s(&v, "name"), n(&v, "mentions")), on, t)
                                .on_click(cx.listener(move |this, _, _, cx| this.open_thing(v.clone(), cx)))
                        }),
                    ))
                    .when_some(self.thing.as_ref(), |d, (v, detail)| {
                        let facts = detail
                            .as_ref()
                            .and_then(|x| x["facts"].as_array())
                            .cloned()
                            .unwrap_or_default();
                        let none = detail.is_some() && facts.is_empty();
                        d.child(
                            div()
                                .p_3()
                                .rounded(px(10.))
                                .bg(t.surface2)
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(strong(format!("{} · {}", s(v, "name"), s(v, "type"))))
                                .when(none, |d| d.child(small("No relation recorded.", t)))
                                .children(facts.iter().map(|f| {
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(div().text_size(px(13.)).child(format!(
                                            "{} {} {}",
                                            s(f, "source"),
                                            s(f, "predicate").replace('_', " "),
                                            s(f, "target")
                                        )))
                                        .when(!s(f, "quote").is_empty(), |d| d.child(quote(s(f, "quote"), t)))
                                })),
                        )
                    })
                    .when(n(st, "entities") > 0, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1()
                                .child(small("Save as:", t))
                                .children(
                                    [
                                        ("json", "json", "JSON"),
                                        ("turtle", "ttl", "Turtle"),
                                        ("jsonld", "jsonld", "JSON-LD"),
                                        ("graphml", "graphml", "GraphML"),
                                        ("mermaid", "mmd", "Mermaid"),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, (f, ext, label))| {
                                        button(("g-save", i), label, Kind::Ghost, t).h(px(26.)).on_click(
                                            cx.listener(move |this, _, _, cx| this.export_graph(f, ext, cx)),
                                        )
                                    }),
                                ),
                        )
                    }),
            )
            .when(typed && self.conflicts.is_some(), |d| {
                d.child(
                    card(t)
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(strong("Where your sources disagree"))
                        .child(small(
                            if conflicts.is_empty() {
                                "No disagreements found."
                            } else {
                                "Something that can have only one answer has more than one. Which one is right is for you to judge."
                            },
                            t,
                        ))
                        .children(conflicts.iter().map(|c| {
                            div()
                                .p_3()
                                .rounded(px(10.))
                                .bg(t.surface2)
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(strong(format!("{} {}", s(c, "subject"), s(c, "predicate").replace('_', " "))))
                                .children(c["values"].as_array().into_iter().flatten().map(|v| {
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(div().text_size(px(13.)).child(s(v, "value").to_string()))
                                        .when(!s(v, "quote").is_empty(), |d| d.child(quote(s(v, "quote"), t)))
                                        .child(small(s(v, "doc_title").to_string(), t))
                                }))
                        })),
                )
            })
    }

    fn draw_rules(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let label = [
            "What the pack is about",
            "Keep a page only if it has one of these words",
            "Leave out pages with any of these words",
            "Fewest words on a page",
            "Languages",
        ];
        card(t)
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(small("These rules decide which pages are kept when a source is read. The address you add yourself and the files you upload are always kept.", t))
            .children(self.rule.iter().zip(label).map(|(i, l)| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(small(l, t))
                    .child(div().flex().child(field(i, t)))
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(small("How close a page must be to that:", t))
                    .children(RELEVANCE.iter().enumerate().map(|(i, (v, l))| {
                        option(("rel", i), *l, (self.relevance - v).abs() < 0.01, t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.relevance = *v;
                                cx.notify()
                            }),
                        )
                    })),
            )
            .child(
                div().flex().child(
                    button("rules-save", "Save", Kind::Primary, t)
                        .on_click(cx.listener(|this, _, _, cx| this.save_rules(cx))),
                ),
            )
    }

    fn draw_over(&self, o: &Over, t: &Theme, cx: &mut Context<Self>) -> Div {
        let back = button("over-back", "Back", Kind::Plain, t)
            .child(icon("left", 13., t.muted))
            .on_click(cx.listener(|this, _, _, cx| {
                this.over = None;
                cx.notify()
            }));
        let root = card(t)
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().child(back));
        match o {
            Over::Passages {
                doc,
                title,
                offset,
                mark,
                data,
            } => {
                let Some(v) = data else {
                    return root
                        .child(strong(title.clone()))
                        .child(small("Loading…", t));
                };
                let (total, offset) = (n(v, "total"), *offset);
                let chunks = v["chunks"].as_array().cloned().unwrap_or_default();
                let turn = |id: &'static str,
                            label: &'static str,
                            to: u64,
                            cx: &mut Context<Self>| {
                    let (doc, title) = (doc.clone(), title.clone());
                    button(id, label, Kind::Plain, t).on_click(cx.listener(
                        move |this, _, _, cx| this.read(doc.clone(), title.clone(), to, None, cx),
                    ))
                };
                let end = offset + chunks.len() as u64;
                root.child(strong(title.clone()))
                    .child(small(
                        format!(
                            "{}; showing {} to {end}",
                            count(total, "passage"),
                            offset + 1
                        ),
                        t,
                    ))
                    .children(chunks.iter().map(|c| {
                        let hit = mark.as_deref() == Some(s(c, "id"));
                        div()
                            .p_3()
                            .rounded(px(10.))
                            .bg(t.surface2)
                            .border_1()
                            .border_color(if hit { t.accent } else { t.surface2 })
                            .child(small(
                                format!(
                                    "#{}{}{}",
                                    n(c, "ord") + 1,
                                    if s(c, "heading").is_empty() {
                                        String::new()
                                    } else {
                                        format!(" · {}", s(c, "heading"))
                                    },
                                    if hit {
                                        " · the passage you opened"
                                    } else {
                                        ""
                                    }
                                ),
                                t,
                            ))
                            .child(div().text_size(px(13.)).child(clean(s(c, "text"))))
                    }))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .when(offset > 0, |d| {
                                d.child(turn("ch-prev", "Previous", offset.saturating_sub(50), cx))
                            })
                            .when(end < total, |d| {
                                d.child(turn("ch-next", "Next 50", offset + 50, cx))
                            }),
                    )
            }
            Over::Study {
                unit,
                data,
                questions,
                shown,
                next,
                dropped,
                busy,
            } => {
                let Some(v) = data else {
                    return root.child(small("Reading the source…", t));
                };
                let terms = v["terms"].as_array().cloned().unwrap_or_default();
                let pages = v["pages"].as_array().cloned().unwrap_or_default();
                root.child(strong(format!("Study: {}", s(v, "title"))))
                    .child(ui::section_title("KEY TERMS", t))
                    .child(div().flex().flex_wrap().gap_1().children(
                        terms.iter().filter_map(Value::as_str).enumerate().map(|(i, term)| {
                            let (u, q) = (unit.clone(), format!("What does this source say about {term}?"));
                            button(("term", i), term.to_string(), Kind::Plain, t).h(px(26.)).on_click(
                                cx.listener(move |this, _, _, cx| this.chat(vec![u.clone()], q.clone(), cx)),
                            )
                        }),
                    ))
                    .child(ui::section_title("TEST YOURSELF", t))
                    .child(small("The quick model writes questions from this source. A question is shown only if its answer is quoted from the text, word for word.", t))
                    .children(questions.iter().enumerate().map(|(i, q)| {
                        let open = shown.contains(&i);
                        div()
                            .p_3()
                            .rounded(px(10.))
                            .bg(t.surface2)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(strong(format!("{}. {}", i + 1, s(q, "question"))))
                            .when(!open, |d| {
                                d.child(div().flex().child(
                                    button(("q-show", i), "Show the answer", Kind::Plain, t).h(px(26.)).on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            if let Some(Over::Study { shown, .. }) = &mut this.over {
                                                shown.insert(i);
                                            }
                                            cx.notify()
                                        }),
                                    ),
                                ))
                            })
                            .when(open, |d| {
                                d.child(div().text_size(px(13.)).child(s(q, "answer").to_string()))
                                    .child(quote(s(q, "quote"), t))
                                    .child(small(s(q, "doc_title").to_string(), t))
                            })
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(match next {
                                None => small("Every passage has been used.", t).into_any_element(),
                                Some(_) => button(
                                    "q-more",
                                    if *busy {
                                        "Writing and checking…"
                                    } else if questions.is_empty() {
                                        "Write three questions"
                                    } else {
                                        "Three more"
                                    },
                                    Kind::Primary,
                                    t,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.more_questions(cx)))
                                .into_any_element(),
                            })
                            .when(*dropped > 0, |d| {
                                d.child(small(format!("{} did not pass the check and are not shown.", count(*dropped, "question")), t))
                            }),
                    )
                    .child(ui::section_title("OUTLINE", t))
                    .children(pages.iter().enumerate().map(|(i, p)| {
                        let (doc, title) = (s(p, "doc_id").to_string(), s(p, "title").to_string());
                        let sections = p["sections"].as_array().cloned().unwrap_or_default();
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(strong(title.clone()))
                            .child(small(s(p, "lead").to_string(), t))
                            .child(div().flex().flex_wrap().gap_1().children(
                                sections
                                    .iter()
                                    .filter(|x| x[0].as_str().is_some_and(|h| !h.is_empty()))
                                    .enumerate()
                                    .map(|(k, x)| {
                                        let (doc, title) = (doc.clone(), title.clone());
                                        let at = x[1].as_u64().unwrap_or(0) / 50 * 50;
                                        button(("sec", i * 1000 + k), x[0].as_str().unwrap_or("").to_string(), Kind::Ghost, t)
                                            .h(px(24.))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.read(doc.clone(), title.clone(), at, None, cx)
                                            }))
                                    }),
                            ))
                    }))
            }
        }
    }
}

impl Render for KnowledgePage {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let base = self
            .cur
            .as_ref()
            .and_then(|c| self.bases.iter().find(|b| b["id"].as_str() == Some(c)))
            .cloned();
        let off = self
            .status
            .as_ref()
            .is_some_and(|s| s["enabled"] == json!(false));
        let body = base.map(|b| {
            let head = self.draw_head(&b, &t, cx);
            let rest = match (&self.over, self.tab) {
                (Some(o), _) => self.draw_over(o, &t, cx),
                (None, Tab::Sources) => self.draw_sources(&t, cx),
                (None, Tab::Search) => self.draw_search(&t, cx),
                (None, Tab::Graph) => self.draw_graph(&t, cx),
                (None, Tab::Rules) => self.draw_rules(&t, cx),
            };
            div().flex().flex_col().gap_4().child(head).child(rest)
        });
        div()
            .size_full()
            .flex()
            .child(self.draw_side(&t, cx))
            .child(
                div()
                    .id("kb-main")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(ui::page_header("Knowledge", "Packs of sources you choose, read and kept on this computer. Answers cite the passages they use.", &t))
                    .when(off, |d| d.child(ui::notice("Knowledge is turned off in the gateway's settings.", false, &t)))
                    .when_some(self.error.clone(), |d, e| {
                        d.child(ui::notice_retry("kb-retry", e, &t, cx.listener(|this, _, _, cx| this.load(cx))))
                    })
                    .when(self.bases.is_empty() && self.error.is_none(), |d| {
                        d.child(div().text_color(t.muted).child("No knowledge pack yet. Name one on the left and press Enter, then add a web address or files."))
                    })
                    .children(body),
            )
    }
}

/// Handles for the scripted tour (`--features tour`, `tour.rs`); not built into releases.
#[cfg(feature = "tour")]
impl KnowledgePage {
    pub fn tour_bases(&self) -> Vec<(String, String)> {
        self.bases
            .iter()
            .map(|b| (s(b, "id").to_string(), s(b, "name").to_string()))
            .collect()
    }
    pub fn tour_select(&mut self, id: &str, cx: &mut Context<Self>) {
        self.select(id.to_string(), cx);
    }
    pub fn tour_docs(&self) -> usize {
        self.docs.len()
    }
    pub fn tour_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.show(tab, cx);
    }
    pub fn tour_look(&mut self, url: &str, cx: &mut Context<Self>) {
        self.tab = Tab::Sources;
        self.url.update(cx, |i, cx| i.set_text(url, cx));
        self.look(cx);
    }
    /// The title of the page that was looked at, or why it could not be read.
    pub fn tour_plan(&self) -> Option<Result<String, String>> {
        self.plan
            .as_ref()
            .map(|p| Ok(s(&p.page, "title").to_string()))
            .or(self.plan_error.clone().map(Err))
    }
    pub fn tour_close_plan(&mut self, cx: &mut Context<Self>) {
        self.plan = None;
        self.url.update(cx, |i, cx| i.set_text("", cx));
        cx.notify();
    }
    /// Add the page that was looked at, alone, without the pages it links to.
    pub fn tour_add_page(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.plan {
            p.scope = "page".into();
        }
        self.add(cx);
    }
    pub fn tour_reload(&mut self, cx: &mut Context<Self>) {
        self.load(cx);
    }
    /// The state of the first web source, as the gateway reports it.
    pub fn tour_unit_state(&self) -> Option<String> {
        let u = self.units.iter().find(|u| s(u, "kind") == "web")?;
        (n(u, "reading") == 0).then(|| s(u, "status").to_string())
    }
    pub fn tour_ask(&mut self, unit: &str, q: &str, cx: &mut Context<Self>) {
        self.chat(vec![unit.to_string()], q.to_string(), cx);
    }
    /// The first web source with pages, opened in the list: (id, pages).
    pub fn tour_unit(&mut self, cx: &mut Context<Self>) -> Option<(String, u64)> {
        let u = self
            .units
            .iter()
            .find(|u| s(u, "kind") == "web" && n(u, "pages") > 0)?;
        let r = (s(u, "id").to_string(), n(u, "pages"));
        self.open.insert(r.0.clone());
        cx.notify();
        Some(r)
    }
    pub fn tour_search(&mut self, q: &str, within: Option<String>, cx: &mut Context<Self>) {
        self.tab = Tab::Search;
        self.over = None;
        self.within = within;
        self.query.update(cx, |i, cx| i.set_text(q, cx));
        self.search(cx);
    }
    pub fn tour_hits(&self) -> Option<usize> {
        self.hits
            .as_ref()
            .filter(|_| !self.searching)
            .and_then(|h| h["results"].as_array())
            .map(Vec::len)
    }
    pub fn tour_study(&mut self, unit: &str, cx: &mut Context<Self>) {
        self.study(unit.to_string(), cx);
    }
    pub fn tour_studied(&self) -> usize {
        match &self.over {
            Some(Over::Study { data: Some(v), .. }) => v["terms"].as_array().map_or(0, Vec::len),
            _ => 0,
        }
    }
    pub fn tour_graph(&self) -> Option<(u64, u64)> {
        self.graph
            .as_ref()
            .map(|g| (n(&g["stats"], "entities"), n(&g["stats"], "relations")))
    }
    pub fn tour_rules(&self) -> bool {
        self.rules_loaded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_says_what_it_is_doing() {
        let u = json!({"status": "crawling", "progress": {"kept": 2, "max_pages": 10}});
        assert_eq!(unit_state(&u, true).0, "Reading page 3 of at most 10");
        // The last page kept must not read "11 of 10".
        let u = json!({"status": "crawling", "progress": {"kept": 10, "max_pages": 10}});
        assert_eq!(unit_state(&u, true).0, "Reading page 10 of at most 10");
        let u = json!({"status": "ready", "reading": 0, "embedded": 5, "passages": 20});
        assert_eq!(unit_state(&u, true), ("Indexing 25%".into(), Some(false)));
        // Without the embedding service nothing is being indexed: the source is ready for words.
        assert_eq!(unit_state(&u, false), ("Ready".into(), Some(true)));
        assert_eq!(unit_state(&json!({"status": "failed"}), true).1, None);
    }

    #[test]
    fn the_last_check_in_words() {
        assert_eq!(
            outcome_words(&json!({"new": 3, "changed": 1, "gone": 0, "unchanged": 0})),
            "3 new, 1 changed"
        );
        assert_eq!(outcome_words(&Value::Null), "nothing found");
    }

    #[test]
    fn rules_are_split_on_commas_and_lines() {
        assert_eq!(
            list("owl, nest ,, prey\nhunt"),
            ["owl", "nest", "prey", "hunt"]
        );
        assert_eq!(joined(&json!(["a", "b"])), "a, b");
    }
}
