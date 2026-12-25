//! Knowledge: the person's document bases. Create, rename, delete, upload files (native picker),
//! see each document's state, and ask a base from Chat (`@base`).

use gpui::{
    Context, Entity, FontWeight, PathPromptOptions, Subscription, Window, div, prelude::*, px,
};
use serde_json::{Value, json};

use crate::input::{InputEvent, TextInput};
use crate::net::{self, Method};
use crate::theme::theme;
use crate::ui::{self, Kind, button, card, chip, icon};

pub struct KnowledgePage {
    bases: Vec<Value>,
    cur: Option<String>,
    docs: Vec<Value>,
    status: Option<Value>,
    error: Option<String>,
    new_name: Entity<TextInput>,
    uploading: bool,
    _subs: Vec<Subscription>,
}

impl KnowledgePage {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let new_name = cx.new(|cx| TextInput::new(cx, "Name a new knowledge base").single_line());
        let subs = vec![cx.subscribe(&new_name, |this, _, e: &InputEvent, cx| {
            if let InputEvent::Submit = e {
                this.create(cx)
            }
        })];
        let mut me = KnowledgePage {
            bases: vec![],
            cur: None,
            docs: vec![],
            status: None,
            error: None,
            new_name,
            uploading: false,
            _subs: subs,
        };
        me.load(cx);
        me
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
                        if this.cur.is_none() {
                            this.cur = this
                                .bases
                                .first()
                                .and_then(|b| b["id"].as_str())
                                .map(str::to_string);
                        }
                        this.load_docs(cx);
                    }
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_docs(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.cur.clone() else { return };
        let f = net::get(cx, &format!("/v1/kb/{}/documents", net::enc(&id)));
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                if this.cur.as_deref() == Some(&id) {
                    this.docs = r
                        .ok()
                        .and_then(|v| v["documents"].as_array().cloned())
                        .unwrap_or_default();
                    cx.notify();
                }
            });
            // Documents still being read: look again in a few seconds.
            let busy = this
                .update(cx, |this, _| {
                    this.docs.iter().any(|d| {
                        !matches!(
                            d["status"].as_str(),
                            Some("ready") | Some("failed") | Some("error")
                        )
                    })
                })
                .unwrap_or(false);
            if busy {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(4))
                    .await;
                let _ = this.update(cx, |this, cx| this.load_docs(cx));
            }
        })
        .detach();
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let name = self.new_name.read(cx).text().trim().to_string();
        if name.is_empty() {
            return;
        }
        self.new_name.update(cx, |i, cx| i.set_text("", cx));
        let f = net::post(cx, "/v1/kb", json!({ "name": name, "description": "" }));
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| match r {
                Ok(b) => {
                    this.cur = b["id"].as_str().map(str::to_string);
                    ui::toast(cx, "Knowledge base created: add files to it");
                    this.load(cx)
                }
                Err(e) => ui::toast_err(cx, format!("It was not created. {e}")),
            });
        })
        .detach();
    }

    fn upload(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.cur.clone() else { return };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add to knowledge".into()),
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
                        let n = v["documents"].as_array().map_or(0, |a| a.len());
                        let refused = v["refused"].as_array().map_or(0, |a| a.len());
                        ui::toast(
                            cx,
                            if refused > 0 {
                                format!("{n} added, {refused} refused")
                            } else {
                                format!("{n} added: they are being read")
                            },
                        );
                    }
                    Err(e) => ui::toast_err(cx, format!("The files were not added. {e}")),
                }
                this.load(cx);
            });
        })
        .detach();
    }

    /// Deleting a knowledge base takes its documents and their index with it: ask first.
    fn ask_delete_base(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.cur.clone() else { return };
        let (name, docs) = self
            .bases
            .iter()
            .find(|b| b["id"].as_str() == Some(id.as_str()))
            .map(|b| {
                (
                    b["name"]
                        .as_str()
                        .unwrap_or("this knowledge base")
                        .to_string(),
                    b["documents"].as_u64().unwrap_or(0),
                )
            })
            .unwrap_or_else(|| ("this knowledge base".into(), 0));
        let me = cx.entity().downgrade();
        ui::confirm(
            window,
            cx,
            &format!("Delete “{name}”?"),
            &format!(
                "Its {docs} document{} and everything Nafs-Aql learned from them are removed from this computer. \
                 This cannot be undone. The original files you added are not touched.",
                if docs == 1 { "" } else { "s" }
            ),
            "Delete",
            move |_, cx| {
                let _ = me.update(cx, |this, cx| {
                    // Only if the person is still looking at the one they were asked about.
                    if this.cur.as_deref() == Some(id.as_str()) {
                        this.delete_base(cx)
                    }
                });
            },
        );
    }

    fn delete_base(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.cur.clone() else { return };
        let f = net::call(
            cx,
            Method::Delete,
            &format!("/v1/kb/{}", net::enc(&id)),
            None,
        );
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(_) => ui::toast(cx, "Knowledge base deleted"),
                    Err(e) => ui::toast_err(cx, e.to_string()),
                }
                this.cur = None;
                this.docs.clear();
                this.load(cx);
            });
        })
        .detach();
    }
}

impl Render for KnowledgePage {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let cur = self.cur.clone();
        let base = cur
            .as_ref()
            .and_then(|c| self.bases.iter().find(|b| b["id"].as_str() == Some(c)))
            .cloned();
        let off = self
            .status
            .as_ref()
            .is_some_and(|s| s["enabled"] == json!(false));
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .w(px(280.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .bg(t.surface)
                    .border_r_1()
                    .border_color(t.border)
                    .child(ui::section_title("KNOWLEDGE BASES", &t))
                    .child(div().px_2().h(px(32.)).flex().items_center().rounded(px(8.)).bg(t.surface2).border_1().border_color(t.border).text_size(px(13.)).child(self.new_name.clone()))
                    .child(div().id("kb-list").flex_1().min_w_0().overflow_y_scroll().flex().flex_col().gap_1().children(self.bases.iter().enumerate().map(|(i, b)| {
                        let id = b["id"].as_str().unwrap_or("").to_string();
                        let on = cur.as_deref() == Some(id.as_str());
                        div()
                            .id(("kb", i))
                            .px_2()
                            .py_2()
                            .rounded(px(8.))
                            .cursor_pointer()
                            .when(on, |d| d.bg(t.surface3))
                            .hover(|s| s.bg(t.surface2))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.cur = Some(id.clone());
                                this.docs.clear();
                                this.load_docs(cx);
                                cx.notify()
                            }))
                            .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(b["name"].as_str().unwrap_or("").to_string()))
                            .child(div().text_size(px(12.)).text_color(t.muted).child(format!("{} documents · {} passages", b["documents"].as_u64().unwrap_or(0), b["chunks"].as_u64().unwrap_or(0))))
                    }))),
            )
            .child(
                div()
                    .id("kb-main")
                    .flex_1().min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(ui::page_header("Knowledge", "Your documents, searchable and ready for questions. Answers cite the passages they use.", &t))
                    .when(off, |d| d.child(ui::notice("Knowledge is turned off in the gateway's settings.", false, &t)))
                    .when_some(self.error.clone(), |d, e| d.child(ui::notice_retry("kb-retry", e, &t, cx.listener(|this, _, _, cx| this.load(cx)))))
                    .when(self.bases.is_empty() && self.error.is_none(), |d| d.child(div().text_color(t.muted).child("No knowledge base yet. Name one on the left and press Enter.")))
                    .when_some(base, |d, b| {
                        let name = b["name"].as_str().unwrap_or("").to_string();
                        d.child(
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
                                        .child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).child(name.clone()))
                                        .child(
                                            div()
                                                .flex()
                                                .gap_2()
                                                .child(button("kb-up", if self.uploading { "Adding…" } else { "Add files" }, Kind::Primary, &t).child(icon("upload", 14., t.accent_ink)).on_click(cx.listener(|this, _, _, cx| this.upload(cx))))
                                                .child(button("kb-del", "Delete", Kind::Danger, &t).on_click(cx.listener(|this, _, w, cx| this.ask_delete_base(w, cx)))),
                                        ),
                                )
                                .when(!b["description"].as_str().unwrap_or("").is_empty(), |d| d.child(div().text_color(t.muted).child(b["description"].as_str().unwrap_or("").to_string())))
                                .child(div().text_size(px(12.5)).text_color(t.muted).child(format!("Ask it in Chat with @{} followed by your question.", name.replace(' ', "-")))),
                        )
                        .child(
                            card(&t)
                                .overflow_hidden()
                                .child(div().px_4().py_2().border_b_1().border_color(t.border).bg(t.surface2).text_size(px(12.)).text_color(t.muted).child("DOCUMENTS"))
                                .when(self.docs.is_empty(), |d| d.child(div().p_4().text_color(t.muted).child("No documents yet: add PDF, Word, Markdown, text, CSV or Excel files.")))
                                .children(self.docs.iter().map(|doc| {
                                    let st = doc["status"].as_str().unwrap_or("").to_string();
                                    let (fg, bg) = match st.as_str() {
                                        "ready" => (t.ok, t.ok_bg),
                                        "failed" | "error" => (t.bad, t.bad_bg),
                                        _ => (t.warn, t.warn_bg),
                                    };
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .px_4()
                                        .py_2p5()
                                        .border_b_1()
                                        .border_color(t.border)
                                        .child(icon("file", 16., t.muted))
                                        .child(div().flex_1().min_w_0().child(div().truncate().text_size(px(13.5)).child(doc["title"].as_str().or(doc["filename"].as_str()).unwrap_or("").to_string())).child(div().text_size(px(12.)).text_color(t.muted).child(format!("{} · {} passages{}", doc["kind"].as_str().unwrap_or(""), doc["n_chunks"].as_u64().unwrap_or(0), doc["pages"].as_u64().map(|p| format!(" · {p} pages")).unwrap_or_default()))))
                                        .child(chip(match st.as_str() { "ready" => "Ready".to_string(), "failed" | "error" => "Failed".into(), s => format!("{}…", capitalise(s)) }, fg, bg))
                                })),
                        )
                    }),
            )
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// Handles for the scripted tour (`--features tour`, `tour.rs`); not built into releases.
#[cfg(feature = "tour")]
impl KnowledgePage {
    pub fn tour_bases(&self) -> Vec<(String, String)> {
        self.bases
            .iter()
            .map(|b| {
                (
                    b["id"].as_str().unwrap_or("").to_string(),
                    b["name"].as_str().unwrap_or("").to_string(),
                )
            })
            .collect()
    }
    pub fn tour_select(&mut self, id: &str, cx: &mut Context<Self>) {
        self.cur = Some(id.to_string());
        self.load_docs(cx);
        cx.notify();
    }
    pub fn tour_docs(&self) -> usize {
        self.docs.len()
    }
}
