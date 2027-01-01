//! Models (Settings): the models Nafs-Aql suggests for the quick model (System 1) and the reasoning model
//! (System 2), a search of Hugging Face, downloads checked against Hugging Face's checksum, and the file each
//! role uses. Same dialog and same gateway routes as the Web app (`/v1/models/*`).

use std::time::Duration;

use gpui::{Context, Div, Entity, FontWeight, Subscription, Window, div, prelude::*, px};
use serde_json::{Value, json};

use crate::input::{InputEvent, TextInput};
use crate::net::{self, Method};
use crate::theme::theme;
use crate::ui::{self, Kind, button, chip};

pub struct ModelsPanel {
    role: &'static str,
    cat: Option<Value>,
    have: Option<Value>,
    dl: Vec<Value>,
    found: Option<Value>,
    repo: Option<Value>,
    say: String,
    err: Option<String>,
    searching: bool,
    watching: bool,
    /// What Hugging Face has for each file, once asked.
    updates: Vec<Value>,
    checking: bool,
    query: Entity<TextInput>,
    _subs: Vec<Subscription>,
}

fn gb(b: u64) -> String {
    let g = b as f64 / 1e9;
    if g < 10.0 {
        format!("{g:.2} GB")
    } else {
        format!("{g:.1} GB")
    }
}
fn label(f: &str) -> String {
    f.strip_suffix(".gguf").unwrap_or(f).to_string()
}
fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

impl ModelsPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query =
            cx.new(|cx| TextInput::new(cx, "For example: qwen3, llama 3.2, phi").single_line());
        let subs = vec![
            cx.subscribe_in(&query, window, |this, _, e: &InputEvent, _w, cx| {
                if let InputEvent::Submit = e {
                    this.search(cx)
                }
            }),
        ];
        let mut me = ModelsPanel {
            role: "system1",
            cat: None,
            have: None,
            dl: vec![],
            found: None,
            repo: None,
            say: String::new(),
            err: None,
            searching: false,
            watching: false,
            updates: vec![],
            checking: false,
            query,
            _subs: subs,
        };
        me.load(cx);
        me
    }

    /// Reads the catalog, the folder and the downloads; keeps polling while a download runs.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let (a, b, c) = (
            net::get(cx, "/v1/models/catalog"),
            net::get(cx, "/v1/models/installed"),
            net::get(cx, "/v1/models/downloads"),
        );
        cx.spawn(async move |this, cx| {
            let r = (a.await, b.await, c.await);
            let _ = this.update(cx, |this, cx| {
                match r {
                    (Ok(a), Ok(b), Ok(c)) => {
                        this.cat = Some(a);
                        this.have = Some(b);
                        this.dl = c["downloads"].as_array().cloned().unwrap_or_default();
                        this.err = None;
                    }
                    (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => {
                        this.err = Some(e.to_string())
                    }
                }
                cx.notify();
                this.watch(cx);
            });
        })
        .detach();
    }

    fn running(&self) -> bool {
        self.dl
            .iter()
            .any(|d| matches!(s(d, "status"), "downloading" | "verifying"))
    }

    fn watch(&mut self, cx: &mut Context<Self>) {
        if self.watching || !self.running() {
            return;
        }
        self.watching = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;
                let Ok(f) = this.update(cx, |_, cx| net::get(cx, "/v1/models/downloads")) else {
                    return;
                };
                let r = f.await;
                let Ok(done) = this.update(cx, |this, cx| {
                    let was = this.running();
                    if let Ok(v) = r {
                        this.dl = v["downloads"].as_array().cloned().unwrap_or_default();
                    }
                    cx.notify();
                    was && !this.running()
                }) else {
                    return;
                };
                let still = this.update(cx, |this, _| this.running()).unwrap_or(false);
                if done {
                    let _ = this.update(cx, |this, cx| {
                        this.watching = false;
                        this.updates.clear();
                        this.load(cx);
                    });
                    return;
                }
                if !still {
                    let _ = this.update(cx, |this, _| this.watching = false);
                    return;
                }
            }
        })
        .detach();
    }

    fn act(
        &mut self,
        m: Method,
        path: String,
        body: Option<Value>,
        ok: &'static str,
        cx: &mut Context<Self>,
    ) {
        let f = net::call(cx, m, &path, body);
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(v) => {
                        if let Some(n) = v["note"].as_str() {
                            this.say = format!("{ok} {n}");
                        } else if !ok.is_empty() {
                            this.say = ok.to_string();
                        }
                        this.load(cx);
                    }
                    Err(e) => ui::toast_err(cx, e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Ask Hugging Face whether any file here has a newer version.
    fn check_updates(&mut self, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        self.checking = true;
        let f = net::get(cx, "/v1/models/updates");
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                this.checking = false;
                match r {
                    Ok(v) => {
                        this.updates = v["files"].as_array().cloned().unwrap_or_default();
                        let n = this
                            .updates
                            .iter()
                            .filter(|x| s(x, "status") == "newer")
                            .count();
                        this.say = match n {
                            0 => "No newer files were found.".into(),
                            1 => "One model has a newer file.".into(),
                            n => format!("{n} models have a newer file."),
                        };
                    }
                    Err(e) => ui::toast_err(cx, e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let q = self.query.read(cx).text().trim().to_string();
        if q.chars().count() < 2 {
            ui::toast_err(cx, "Type at least two letters.");
            return;
        }
        self.searching = true;
        self.repo = None;
        let enc: String = q
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        let f = net::get(cx, &format!("/v1/models/search?q={enc}&role={}", self.role));
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                this.searching = false;
                match r {
                    Ok(v) => this.found = Some(v),
                    Err(e) => ui::toast_err(cx, e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn show_repo(&mut self, repo: String, cx: &mut Context<Self>) {
        let f = net::get(
            cx,
            &format!("/v1/models/repo?repo={}", repo.replace('/', "%2F")),
        );
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(v) => this.repo = Some(v),
                    Err(e) => ui::toast_err(cx, e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn download(&mut self, repo: String, file: String, cx: &mut Context<Self>) {
        let f = net::post(
            cx,
            "/v1/models/download",
            json!({"repo": repo, "file": file, "role": self.role}),
        );
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| match r {
                Ok(_) => {
                    this.say.clear();
                    this.load(cx);
                }
                Err(e) => ui::toast_err(cx, e.to_string()),
            });
        })
        .detach();
    }
}

/// Handles for the scripted tour (`--features tour`).
#[cfg(feature = "tour")]
impl ModelsPanel {
    /// (suggested files for the quick model, for the reasoning model, defaults marked, loaded)
    pub fn tour_catalog(&self) -> (usize, usize, usize, bool) {
        let e = self
            .cat
            .as_ref()
            .and_then(|c| c["entries"].as_array())
            .cloned()
            .unwrap_or_default();
        let n = |r: &str| e.iter().filter(|x| s(x, "role") == r).count();
        let d = e.iter().filter(|x| x["default"] == true).count();
        (
            n("system1"),
            n("system2"),
            d,
            self.cat.is_some() && self.have.is_some(),
        )
    }
    pub fn tour_role(&mut self, r: &'static str, cx: &mut Context<Self>) {
        self.role = r;
        self.found = None;
        self.repo = None;
        cx.notify();
    }
    pub fn tour_search(&mut self, q: &str, cx: &mut Context<Self>) {
        self.query.update(cx, |i, cx| i.set_text(q, cx));
        self.search(cx);
    }
    /// (results shown, searching)
    pub fn tour_found(&self) -> (usize, bool) {
        (
            self.found
                .as_ref()
                .and_then(|f| f["results"].as_array())
                .map_or(0, |a| a.len()),
            self.searching,
        )
    }
    pub fn tour_download(&mut self, repo: &str, file: &str, cx: &mut Context<Self>) {
        self.download(repo.to_string(), file.to_string(), cx);
    }
    /// (status, percent) of the newest download.
    pub fn tour_job(&self) -> (String, f64) {
        self.dl
            .first()
            .map(|d| {
                (
                    s(d, "status").to_string(),
                    d["percent"].as_f64().unwrap_or(0.0),
                )
            })
            .unwrap_or_default()
    }
    pub fn tour_updates(&mut self, cx: &mut Context<Self>) {
        self.check_updates(cx);
    }
    /// (files checked, still checking)
    pub fn tour_checked(&self) -> (usize, bool) {
        (self.updates.len(), self.checking)
    }
    pub fn tour_reload(&mut self, cx: &mut Context<Self>) {
        self.load(cx);
    }
    pub fn tour_has_file(&self, f: &str) -> bool {
        self.have
            .as_ref()
            .and_then(|h| h["files"].as_array())
            .is_some_and(|a| a.iter().any(|x| s(x, "file") == f))
    }
}

fn badges(engines: &Value, t: &crate::theme::Theme) -> Div {
    let mut row = div().flex().flex_wrap().gap_x_2().gap_y_1().items_center();
    for (k, name) in [("smiley", "Smiley Core"), ("peregrine", "Peregrine")] {
        let v = &engines[k];
        let (mark, fg, bg) = match s(v, "status") {
            "yes" => ("✓", t.ok, t.ok_bg),
            "no" => ("✗", t.bad, t.bad_bg),
            _ => ("?", t.warn, t.warn_bg),
        };
        row = row.child(chip(format!("{mark} {name}"), fg, bg));
        if s(v, "status") == "no" && !s(v, "reason").is_empty() {
            row = row.child(
                div()
                    .text_size(px(11.5))
                    .text_color(t.muted)
                    .child(format!("{}.", s(v, "reason"))),
            );
        }
    }
    row
}

impl Render for ModelsPanel {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let role = self.role;
        let mut root = div().flex().flex_col().gap_3().p_4().min_w_0();
        let (Some(cat), Some(have)) = (self.cat.clone(), self.have.clone()) else {
            return root.child(
                div().text_color(t.muted).child(
                    self.err
                        .clone()
                        .unwrap_or_else(|| "Reading the models folder…".into()),
                ),
            );
        };
        let words = if role == "system1" {
            "The quick model answers at once and handles most questions. Small and fast is best."
        } else if role == "embedding" {
            "The search model turns passages of your knowledge packs into vectors, so that they are found by meaning. It is small, and every pack was indexed with it, so there is one to use."
        } else {
            "The reasoning model thinks before it answers and is used for questions that are worth the wait. It can be larger, and slower."
        };
        let now = have["selection"][role]
            .as_str()
            .or_else(|| {
                let used = have["files"].as_array()?.iter().find(|f| f[role] == true)?;
                used["file"].as_str()
            })
            .unwrap_or("none")
            .to_string();
        let default_mark = if have["chosen"][role].is_null() {
            " (default)"
        } else {
            ""
        };
        root = root
            .child(div().text_size(px(12.5)).text_color(t.muted).child(format!(
                "Models come from Hugging Face and run on this computer’s processor. {words}"
            )))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .p_0p5()
                            .rounded(px(9.))
                            .bg(t.surface2)
                            .children(
                                [
                                    ("system1", "Quick model"),
                                    ("system2", "Reasoning model"),
                                    ("embedding", "Search model"),
                                ]
                                .into_iter()
                                .map(|(id, name)| {
                                    div()
                                        .id(id)
                                        .px_3()
                                        .py_1()
                                        .rounded(px(7.))
                                        .text_size(px(13.))
                                        .cursor_pointer()
                                        .when(role == id, |d| {
                                            d.bg(t.surface)
                                                .shadow_sm()
                                                .font_weight(FontWeight::MEDIUM)
                                        })
                                        .when(role != id, |d| d.text_color(t.muted))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.role = id;
                                            this.found = None;
                                            this.repo = None;
                                            cx.notify();
                                        }))
                                        .child(name)
                                }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .child(format!("Now: {}{default_mark}", label(&now))),
                    ),
            );
        if !self.say.is_empty() {
            root = root.child(
                div()
                    .p_2()
                    .rounded(px(10.))
                    .bg(t.ok_bg)
                    .text_color(t.ok)
                    .text_size(px(13.))
                    .child(self.say.clone()),
            );
        }
        // Downloads in progress or just finished.
        for d in self.dl.iter().take(3) {
            let st = s(d, "status");
            let total = d["total"].as_u64().unwrap_or(0);
            let got = d["bytes"].as_u64().unwrap_or(0);
            let text = match st {
                "downloading" => format!("{}  {} of {}", label(s(d, "file")), gb(got), gb(total)),
                "verifying" => format!("{}  checking the file…", label(s(d, "file"))),
                "done" => format!("{}  downloaded and checked", label(s(d, "file"))),
                "cancelled" => format!(
                    "{}  cancelled (the part is kept, so it can resume)",
                    label(s(d, "file"))
                ),
                _ => format!(
                    "{}  {}",
                    label(s(d, "file")),
                    d["error"].as_str().unwrap_or("failed")
                ),
            };
            let pct = if st == "verifying" {
                100.0
            } else {
                d["percent"].as_f64().unwrap_or(0.0)
            };
            let id = s(d, "id").to_string();
            let mut b = div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded(px(10.))
                .bg(t.surface2)
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(13.))
                                .text_color(if st == "error" { t.bad } else { t.text })
                                .child(text),
                        )
                        .when(st == "downloading", |r| {
                            r.child(
                                button(("cancel", 0usize), "Cancel", Kind::Ghost, &t).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.act(
                                            Method::Delete,
                                            format!("/v1/models/downloads/{id}"),
                                            None,
                                            "",
                                            cx,
                                        )
                                    }),
                                ),
                            )
                        }),
                );
            if matches!(st, "downloading" | "verifying") {
                b = b.child(
                    div().h(px(6.)).rounded_full().bg(t.surface3).child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(t.accent)
                            .w(gpui::relative((pct / 100.0).clamp(0.0, 1.0) as f32)),
                    ),
                );
            }
            root = root.child(b);
        }

        // One downloadable file: a suggestion, or a file of a searched repository.
        let file_row =
            |i: usize, repo: &str, o: &Value, cx: &mut Context<Self>| -> gpui::AnyElement {
                let file = s(o, "file").to_string();
                let bytes = o["bytes"].as_u64().unwrap_or(0);
                let name = o["name"]
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| label(&file));
                let fit = s(o, "fit");
                let mut meta = format!("{} · {}", gb(bytes), s(o, "quant"));
                for k in ["arch", "license"] {
                    if !s(o, k).is_empty() {
                        meta += &format!(" · {}", s(o, k));
                    }
                }
                if o["gated"] == true {
                    meta += " · needs a Hugging Face sign-in";
                }
                let installed = o["installed"] == true;
                let too_big = fit == "no" || o["too_big"] == true;
                let repo = repo.to_string();
                div()
                    .flex()
                    .gap_3()
                    .justify_between()
                    .items_start()
                    .p_3()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .items_center()
                                    .child(div().font_weight(FontWeight::MEDIUM).child(name))
                                    .when(o["best"] == true, |d| {
                                        d.child(chip("Best fit for this computer", t.ok, t.ok_bg))
                                    })
                                    .when(o["default"] == true && o["best"] != true, |d| {
                                        d.child(chip("Default", t.muted, t.surface2))
                                    })
                                    .when(o["in_use"] == true, |d| {
                                        d.child(chip("In use", t.ok, t.ok_bg))
                                    }),
                            )
                            .child(div().text_size(px(12.)).text_color(t.muted).child(meta))
                            .when(!s(o, "note").is_empty(), |d| {
                                d.child(div().text_size(px(12.5)).child(s(o, "note").to_string()))
                            })
                            .when(fit == "tight", |d| {
                                d.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(t.warn)
                                        .child("Uses most of this computer’s memory."),
                                )
                            })
                            .when(fit == "no", |d| {
                                d.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(t.warn)
                                        .child("Too large for this computer’s memory."),
                                )
                            })
                            .child(badges(&o["engines"], &t)),
                    )
                    .child(if installed {
                        chip("On this computer", t.ok, t.ok_bg).into_any_element()
                    } else if too_big {
                        div()
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child("Too large")
                            .into_any_element()
                    } else {
                        button(("dl", i), "Download", Kind::Primary, &t)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.download(repo.clone(), file.clone(), cx)
                            }))
                            .into_any_element()
                    })
                    .into_any_element()
            };

        let mut sug = div().flex().flex_col().gap_2();
        let entries: Vec<Value> = cat["entries"].as_array().cloned().unwrap_or_default();
        for (i, e) in entries.iter().filter(|e| s(e, "role") == role).enumerate() {
            sug = sug.child(file_row(i, s(e, "repo"), e, cx));
        }
        root = root.child(ui::section_title("SUGGESTED", &t)).child(sug);

        // Search.
        if role != "embedding" {
            root = root
                .child(ui::section_title("SEARCH HUGGING FACE", &t))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px_2()
                                .h(px(32.))
                                .flex()
                                .items_center()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(t.border)
                                .child(self.query.clone()),
                        )
                        .child(
                            button(
                                "mdl-go",
                                if self.searching {
                                    "Searching…"
                                } else {
                                    "Search"
                                },
                                Kind::Primary,
                                &t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                        ),
                );
            if let Some(f) = &self.found {
                let results = f["results"].as_array().cloned().unwrap_or_default();
                if results.is_empty() {
                    root = root.child(div().text_size(px(13.)).text_color(t.muted).child(format!(
                        "Nothing a processor can run was found for “{}”.",
                        s(f, "query")
                    )));
                }
                for (i, x) in results.iter().enumerate() {
                    let repo = s(x, "repo").to_string();
                    let meta = format!(
                        "{}{} · {} downloads{}",
                        if x["params_b"].as_f64().unwrap_or(0.0) > 0.0 {
                            format!("{} billion numbers · ", x["params_b"])
                        } else {
                            String::new()
                        },
                        s(x, "arch"),
                        x["downloads"].as_u64().unwrap_or(0),
                        if x["gated"] == true {
                            " · needs a Hugging Face sign-in"
                        } else {
                            ""
                        }
                    );
                    root = root.child(
                        div()
                            .flex()
                            .gap_3()
                            .justify_between()
                            .items_start()
                            .p_3()
                            .rounded(px(12.))
                            .border_1()
                            .border_color(t.border)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div().font_weight(FontWeight::MEDIUM).child(repo.clone()),
                                    )
                                    .child(div().text_size(px(12.)).text_color(t.muted).child(meta))
                                    .child(badges(&x["engines"], &t)),
                            )
                            .child(button(("repo", i), "Show files", Kind::Plain, &t).on_click(
                                cx.listener(move |this, _, _, cx| this.show_repo(repo.clone(), cx)),
                            )),
                    );
                }
                if f["hidden"].as_u64().unwrap_or(0) > 0 {
                    root = root.child(div().text_size(px(12.)).text_color(t.muted).child(format!("{} other results hidden: not a text model, too large for a processor, or an architecture neither engine runs.", f["hidden"])));
                }
            }
            if let Some(r) = self.repo.clone() {
                let repo = s(&r, "repo").to_string();
                let mut b = div().flex().flex_col().gap_2().p_3().rounded(px(12.)).bg(t.surface2)
                .child(div().flex().justify_between().items_center()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(repo.clone()))
                    .child(button("repo-close", "Close", Kind::Ghost, &t).on_click(cx.listener(|this, _, _, cx| { this.repo = None; cx.notify() }))))
                .child(div().text_size(px(12.)).text_color(t.muted).child(format!("{} · {} billion numbers. A smaller number in the file name (Q4) is smaller and faster; a larger one (Q8) is more exact.", s(&r, "arch"), r["params_b"])));
                let mut any = false;
                for (i, f) in r["files"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                {
                    any = true;
                    let mut f = f.clone();
                    f["arch"] = r["arch"].clone();
                    b = b.child(file_row(100 + i, &repo, &f, cx));
                }
                if !any {
                    b = b.child(
                        div()
                            .text_size(px(13.))
                            .text_color(t.muted)
                            .child("No single-file GGUF models here."),
                    );
                }
                root = root.child(b);
            }
        }

        // Files on this computer.
        let files: Vec<Value> = have["files"].as_array().cloned().unwrap_or_default();
        let size: u64 = files.iter().filter_map(|f| f["bytes"].as_u64()).sum();
        root = root.child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(ui::section_title(
                    &format!("ON THIS COMPUTER · {}", gb(size)),
                    &t,
                ))
                .child(
                    button(
                        "mdl-upd",
                        if self.checking {
                            "Checking…"
                        } else {
                            "Check for updates"
                        },
                        Kind::Ghost,
                        &t,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.check_updates(cx))),
                ),
        );
        if files.is_empty() {
            root = root.child(
                div()
                    .text_size(px(13.))
                    .text_color(t.muted)
                    .child("No model files yet."),
            );
        }
        for (i, f) in files.iter().enumerate() {
            let file = s(f, "file").to_string();
            let insp = &f["inspect"];
            let meta = if insp.is_null() {
                format!(
                    "{} · not readable as a model",
                    gb(f["bytes"].as_u64().unwrap_or(0))
                )
            } else {
                let fm: Vec<&str> = insp["formats"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .take(3)
                            .filter_map(|x| x["type"].as_str())
                            .collect()
                    })
                    .unwrap_or_default();
                format!(
                    "{} · {} · {} billion numbers · {}",
                    gb(f["bytes"].as_u64().unwrap_or(0)),
                    s(insp, "arch"),
                    insp["params_b"],
                    fm.join(", ")
                )
            };
            let used = f[role] == true;
            let embedding = insp["embedding"] == true;
            let update = self.updates.iter().find(|u| s(u, "file") == file);
            let newer = update
                .filter(|u| s(u, "status") == "newer")
                .map(|u| (s(u, "repo").to_string(), u["bytes"].as_u64().unwrap_or(0)));
            let checked = match update.map(|u| s(u, "status")) {
                Some("current") => "Up to date",
                Some("gone") => "No longer listed",
                Some("unknown") => "Source not known",
                Some("unreachable") => "Could not be checked",
                Some("unreadable") => "Could not be read",
                _ => "",
            };
            let usable = role != "embedding"
                && !embedding
                && !insp.is_null()
                && ["smiley", "peregrine"]
                    .iter()
                    .any(|k| s(&insp["engines"][*k], "status") == "yes");
            let in_any = f["system1"] == true || f["system2"] == true || f["embedding"] == true;
            let (f1, f2, f3) = (file.clone(), file.clone(), file.clone());
            let r = role;
            root = root.child(
                div()
                    .flex()
                    .gap_3()
                    .justify_between()
                    .items_start()
                    .p_3()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div().font_weight(FontWeight::MEDIUM).child(label(&file)),
                                    )
                                    .when(f["system1"] == true, |d| {
                                        d.child(chip("Quick model", t.ok, t.ok_bg))
                                    })
                                    .when(f["system2"] == true, |d| {
                                        d.child(chip("Reasoning model", t.ok, t.ok_bg))
                                    })
                                    .when(f["embedding"] == true, |d| {
                                        d.child(chip("Search model", t.ok, t.ok_bg))
                                    })
                                    .when(!checked.is_empty(), |d| {
                                        d.child(chip(checked, t.muted, t.surface2))
                                    }),
                            )
                            .child(div().text_size(px(12.)).text_color(t.muted).child(meta))
                            .when(!insp.is_null(), |d| d.child(badges(&insp["engines"], &t))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .when_some(newer, |d, (repo, bytes)| {
                                d.child(
                                    button(("upd", i), format!("Update ({})", gb(bytes)), Kind::Primary, &t)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.download(repo.clone(), f3.clone(), cx)
                                        })),
                                )
                            })
                            .when(!used && usable, |d| {
                                d.child(
                                    button(
                                        ("use", i),
                                        if role == "system1" {
                                            "Use for quick model"
                                        } else {
                                            "Use for reasoning model"
                                        },
                                        Kind::Primary,
                                        &t,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.act(
                                                Method::Put,
                                                "/v1/models/selection".into(),
                                                Some(json!({"role": r, "file": f1.clone()})),
                                                "Chosen. Restart the app to load it.",
                                                cx,
                                            )
                                        },
                                    )),
                                )
                            })
                            .when(!in_any, |d| {
                                d.child(button(("rm", i), "Remove", Kind::Danger, &t).on_click(
                                    cx.listener(move |_, _, w, cx| {
                                        // A model is a download of several GB: ask before it goes.
                                        let me = cx.entity().downgrade();
                                        let file = f2.clone();
                                        ui::confirm(
                                            w,
                                            cx,
                                            &format!("Remove {file}?"),
                                            "The model file is deleted from this computer. To use it again you would \
                                             download it again.",
                                            "Remove",
                                            move |_, cx| {
                                                let _ = me.update(cx, |this, cx| {
                                                    this.act(
                                                        Method::Delete,
                                                        format!("/v1/models/files/{file}"),
                                                        None,
                                                        "Removed.",
                                                        cx,
                                                    )
                                                });
                                            },
                                        );
                                    }),
                                ))
                            }),
                    ),
            );
        }
        let ram = cat["ram_gb"]
            .as_f64()
            .map(|g| format!("This computer has about {g} GB of memory"))
            .unwrap_or_default();
        let disk = cat["free_disk_gb"]
            .as_f64()
            .map(|g| format!(" and {g} GB of free disk"))
            .unwrap_or_default();
        root.child(div().text_size(px(12.)).text_color(t.muted).child(format!(
            "{ram}{disk}. Files are saved in {} and checked against the checksum Hugging Face publishes. A model is read when the app starts: after choosing one, restart the app. ✓ means the engine can read the file; ? means it is checked once the file is here.{}",
            s(&cat, "dir"),
            if cat["token"] == true { "" } else { " Gated models need a Hugging Face access token (HF_TOKEN)." }
        )))
    }
}
