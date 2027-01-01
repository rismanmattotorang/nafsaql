//! Files: the `nafs://` tree (knowledge, memory files, skills, saved chats), layered reads
//! (summary, overview, full text) and search.

use gpui::{Context, Entity, FontWeight, Subscription, Window, div, prelude::*, px};
use serde_json::{Value, json};

use crate::input::{InputEvent, TextInput};
use crate::markdown;
use crate::net;
use crate::theme::theme;
use crate::ui::{self, Kind, button, card, icon};

pub struct FilesPage {
    uri: String,
    items: Vec<Value>,
    sel: Option<String>,
    level: u8,
    doc: Option<Value>,
    hits: Option<Value>,
    error: Option<String>,
    q: Entity<TextInput>,
    /// Search this folder only (`/v1/fs/find`) or let the assistant choose where (`/v1/fs/search`), as on the Web.
    everywhere: bool,
    _subs: Vec<Subscription>,
}

const ROOTS: &[(&str, &str)] = &[
    ("nafs://knowledge", "Knowledge"),
    ("nafs://memory", "Memory"),
    ("nafs://skills", "Skills"),
    ("nafs://sessions", "Saved chats"),
];

impl FilesPage {
    pub fn new(_w: &mut Window, cx: &mut Context<Self>) -> Self {
        let q = cx.new(|cx| TextInput::new(cx, "Search").single_line());
        let subs = vec![cx.subscribe(&q, |this, _, e: &InputEvent, cx| {
            if let InputEvent::Submit = e {
                this.search(cx)
            }
        })];
        let mut me = FilesPage {
            uri: "nafs://memory".into(),
            items: vec![],
            sel: None,
            level: 1,
            doc: None,
            hits: None,
            error: None,
            q,
            everywhere: false,
            _subs: subs,
        };
        me.open("nafs://memory".into(), cx);
        me
    }

    /// List the folder again (after the gateway came back, or "Try again").
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.open(self.uri.clone(), cx);
    }

    fn open(&mut self, uri: String, cx: &mut Context<Self>) {
        self.uri = uri.clone();
        self.hits = None;
        let f = net::get(cx, &format!("/v1/fs/ls?uri={}", net::enc(&uri)));
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(v) => {
                        this.items = v["items"].as_array().cloned().unwrap_or_default();
                        this.error = None;
                    }
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn show(&mut self, uri: String, level: u8, cx: &mut Context<Self>) {
        self.sel = Some(uri.clone());
        self.level = level;
        self.hits = None;
        let f = net::get(
            cx,
            &format!("/v1/fs/read?uri={}&level={level}", net::enc(&uri)),
        );
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(v) => this.doc = Some(v),
                    Err(e) => ui::toast_err(cx, format!("This file could not be read. {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let q = self.q.read(cx).text().trim().to_string();
        if q.is_empty() {
            return;
        }
        let f = if self.everywhere {
            net::post(cx, "/v1/fs/search", json!({ "query": q, "k": 10 }))
        } else {
            net::post(
                cx,
                "/v1/fs/find",
                json!({ "query": q, "scope": self.uri, "k": 10 }),
            )
        };
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(v) => this.hits = Some(v),
                    Err(e) => ui::toast_err(cx, e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for FilesPage {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let cur = self.uri.clone();
        let parent = cur
            .rsplit_once('/')
            .map(|(p, _)| p.to_string())
            .filter(|p| p.len() > "nafs:/".len());
        let main = if let Some(h) = &self.hits {
            let hits = h["hits"].as_array().cloned().unwrap_or_default();
            card(&t)
                .p_4()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                    "{} results · {} ms",
                    hits.len(),
                    h["ms"].as_u64().unwrap_or(0)
                )))
                .children(hits.into_iter().enumerate().map(|(i, x)| {
                    let u = x["uri"].as_str().unwrap_or("").to_string();
                    div()
                        .id(("hit", i))
                        .p_2()
                        .rounded(px(8.))
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface2))
                        .on_click(cx.listener(move |this, _, _, cx| this.show(u.clone(), 2, cx)))
                        .child(
                            div().text_color(t.accent).child(
                                x["title"]
                                    .as_str()
                                    .or(x["uri"].as_str())
                                    .unwrap_or("")
                                    .to_string(),
                            ),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(t.muted)
                                .child(x["l0"].as_str().unwrap_or("").to_string()),
                        )
                }))
                .into_any_element()
        } else if let Some(d) = &self.doc {
            let title = d["meta"]["title"]
                .as_str()
                .or(self.sel.as_deref())
                .unwrap_or("")
                .to_string();
            let content = d["content"].as_str().unwrap_or("").to_string();
            let sel = self.sel.clone().unwrap_or_default();
            let level = self.level;
            card(&t)
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(
                            div().flex().gap_1().children(
                                [(0u8, "Summary"), (1, "Overview"), (2, "Full text")]
                                    .into_iter()
                                    .map(|(l, name)| {
                                        let s2 = sel.clone();
                                        button(
                                            ("lvl", l as usize),
                                            name,
                                            if l == level {
                                                Kind::Primary
                                            } else {
                                                Kind::Plain
                                            },
                                            &t,
                                        )
                                        .h(px(28.))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.show(s2.clone(), l, cx)
                                            }),
                                        )
                                    }),
                            ),
                        ),
                )
                .child(markdown::render(&content, "fsdoc", &t, cx))
                .into_any_element()
        } else {
            div()
                .text_color(t.muted)
                .child("Choose a file on the left, or search everything.")
                .into_any_element()
        };
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .w(px(300.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .bg(t.surface)
                    .border_r_1()
                    .border_color(t.border)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .children(ROOTS.iter().enumerate().map(|(i, (u, n))| {
                                let on = cur.starts_with(u);
                                button(
                                    ("root", i),
                                    *n,
                                    if on { Kind::Primary } else { Kind::Plain },
                                    &t,
                                )
                                .h(px(28.))
                                .text_size(px(12.))
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.open(u.to_string(), cx)),
                                )
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(t.muted)
                            .font_family(markdown::mono_family())
                            .child(cur.clone()),
                    )
                    .when_some(parent, |d, p| {
                        d.child(
                            div()
                                .id("up")
                                .text_size(px(13.))
                                .text_color(t.accent)
                                .cursor_pointer()
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.open(p.clone(), cx)),
                                )
                                .child("↑ Up"),
                        )
                    })
                    .when_some(self.error.clone(), |d, e| {
                        d.child(ui::notice_retry(
                            "files-retry",
                            e,
                            &t,
                            cx.listener(|this, _, _, cx| this.reload(cx)),
                        ))
                    })
                    .child(
                        div()
                            .id("fs-list")
                            .flex_1()
                            .min_w_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .children(self.items.iter().enumerate().map(|(i, it)| {
                                let u = it["uri"].as_str().unwrap_or("").to_string();
                                let dir = it["dir"].as_bool().unwrap_or(false);
                                let on = self.sel.as_deref() == Some(u.as_str());
                                div()
                                    .id(("it", i))
                                    .flex()
                                    .gap_2()
                                    .px_2()
                                    .py_1p5()
                                    .rounded(px(8.))
                                    .cursor_pointer()
                                    .when(on, |d| d.bg(t.surface3))
                                    .hover(|s| s.bg(t.surface2))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if dir {
                                            this.open(u.clone(), cx)
                                        } else {
                                            this.show(u.clone(), 1, cx)
                                        }
                                    }))
                                    .child(icon(if dir { "folder" } else { "file" }, 15., t.muted))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div().truncate().text_size(px(13.)).child(
                                                    it["title"]
                                                        .as_str()
                                                        .or(it["name"].as_str())
                                                        .unwrap_or("")
                                                        .to_string(),
                                                ),
                                            )
                                            .when_some(
                                                it["l0"].as_str().map(str::to_string),
                                                |d, l| {
                                                    d.child(
                                                        div()
                                                            .text_size(px(11.5))
                                                            .text_color(t.muted)
                                                            .line_clamp(2)
                                                            .child(l),
                                                    )
                                                },
                                            ),
                                    )
                            }))
                            .when(self.items.is_empty(), |d| {
                                d.child(
                                    div()
                                        .p_2()
                                        .text_size(px(12.5))
                                        .text_color(t.muted)
                                        .child("Nothing here yet."),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .id("fs-main")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(ui::page_header(
                        "Files",
                        "Documents, memories, skills and saved chats in one place.",
                        &t,
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .px_3()
                                    .h(px(34.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(8.))
                                    .bg(t.surface)
                                    .border_1()
                                    .border_color(t.border)
                                    .child(self.q.clone()),
                            )
                            .child({
                                let everywhere = self.everywhere;
                                let seg =
                                    |id: &'static str,
                                     label: &'static str,
                                     on: bool,
                                     val: bool,
                                     cx: &mut Context<Self>| {
                                        div()
                                            .id(id)
                                            .px_2p5()
                                            .py_1()
                                            .rounded(px(6.))
                                            .text_size(px(12.5))
                                            .cursor_pointer()
                                            .when(on, |d| d.bg(t.surface3).text_color(t.text))
                                            .when(!on, |d| d.text_color(t.muted))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.everywhere = val;
                                                cx.notify()
                                            }))
                                            .child(label)
                                    };
                                div()
                                    .flex()
                                    .items_center()
                                    .p_0p5()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(t.border)
                                    .child(seg("fs-here", "This folder", !everywhere, false, cx))
                                    .child(seg("fs-all", "Everywhere", everywhere, true, cx))
                            })
                            .child(
                                button("fs-go", "Search", Kind::Primary, &t)
                                    .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                            ),
                    )
                    .child(main),
            )
    }
}

/// Handles for the scripted tour (`--features tour`, `tour.rs`); not built into releases.
#[cfg(feature = "tour")]
impl FilesPage {
    pub fn tour_open(&mut self, uri: &str, cx: &mut Context<Self>) {
        self.open(uri.to_string(), cx);
    }
    pub fn tour_items(&self) -> Vec<String> {
        self.items
            .iter()
            .map(|i| i["uri"].as_str().unwrap_or("").to_string())
            .collect()
    }
    pub fn tour_show(&mut self, uri: &str, cx: &mut Context<Self>) {
        self.show(uri.to_string(), 1, cx);
    }
    pub fn tour_doc(&self) -> bool {
        self.doc.is_some()
    }
    pub fn tour_search(&mut self, q: &str, cx: &mut Context<Self>) {
        self.everywhere = true;
        self.q.update(cx, |c, cx| c.set_text(q.to_string(), cx));
        self.search(cx);
    }
    pub fn tour_hits(&self) -> usize {
        self.hits
            .as_ref()
            .and_then(|h| {
                h["hits"]
                    .as_array()
                    .or_else(|| h["results"].as_array())
                    .map(|a| a.len())
            })
            .unwrap_or(0)
    }
}
