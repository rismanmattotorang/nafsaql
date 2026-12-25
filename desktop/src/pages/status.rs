//! Status (Advanced): what the gateway reports about itself: version, engines, models, safety.

use gpui::{Context, FontWeight, Window, div, prelude::*, px};
use serde_json::Value;

use crate::net;
use crate::theme::theme;
use crate::ui::{self, card, chip};

pub struct StatusPage {
    sys: Option<Value>,
    error: Option<String>,
}

impl StatusPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut me = StatusPage {
            sys: None,
            error: None,
        };
        me.reload(cx);
        me
    }
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let f = net::get(cx, "/v1/system");
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(v) => {
                        this.sys = Some(v);
                        this.error = None
                    }
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(if *b { "yes".into() } else { "no".into() }),
        _ => None,
    }
}

impl Render for StatusPage {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let kv = |k: &str, v: String| {
            div()
                .flex()
                .gap_3()
                .py_1()
                .border_b_1()
                .border_color(t.border)
                .text_size(px(13.))
                .child(
                    div()
                        .w(px(200.))
                        .text_color(t.muted)
                        .child(k.replace('_', " ")),
                )
                .child(div().flex_1().min_w_0().child(v))
        };
        let mut col = div()
            .id("status")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .child(ui::page_header(
                "Status",
                "Models, settings in force and health.",
                &t,
            ));
        if let Some(e) = &self.error {
            col = col.child(ui::notice_retry(
                "status-retry",
                e.clone(),
                &t,
                cx.listener(|this, _, _, cx| this.reload(cx)),
            ));
        }
        if self.sys.is_none() && self.error.is_none() {
            col = col.child(
                div()
                    .text_color(t.muted)
                    .child("Asking Nafs-Aql how it is…"),
            );
        }
        if let Some(s) = &self.sys {
            let top: Vec<(String, String)> = s
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| scalar(v).map(|x| (k.clone(), x)))
                .collect();
            col = col.child(
                card(&t)
                    .p_4()
                    .children(top.into_iter().map(|(k, v)| kv(&k, v))),
            );
            if let Some(b) = s["backends"].as_array() {
                col =
                    col.child(ui::section_title("ENGINES AND MODELS", &t))
                        .child(
                            card(&t)
                                .p_4()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .children(b.iter().map(|x| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div().font_weight(FontWeight::MEDIUM).child(
                                                x["label"]
                                                    .as_str()
                                                    .or(x["name"].as_str())
                                                    .unwrap_or("")
                                                    .to_string(),
                                            ),
                                        )
                                        .child(
                                            div().text_color(t.muted).text_size(px(12.5)).child(
                                                x["kind"].as_str().unwrap_or("").to_string(),
                                            ),
                                        )
                                        .when(x["active"] == Value::Bool(true), |d| {
                                            d.child(chip("in use", t.ok, t.ok_bg))
                                        })
                                })),
                        );
            }
            for sec in ["security", "gate", "knowledge"] {
                if let Some(o) = s[sec].as_object() {
                    col = col.child(ui::section_title(sec.to_uppercase(), &t)).child(
                        card(&t)
                            .p_4()
                            .children(o.iter().filter_map(|(k, v)| scalar(v).map(|x| kv(k, x)))),
                    );
                }
            }
        }
        col
    }
}
