//! Speed (Advanced): what the models run on here, the calibration of this computer with its before and after, guessing
//! ahead, and the saved conversations. Same routes as the Web app's Speed page (`/v1/system/speed`).

use std::time::Duration;

use gpui::{Context, Div, FontWeight, Task, Window, div, prelude::*, px};
use serde_json::{Value, json};

use crate::net::{self, Method};
use crate::theme::{Theme, theme};
use crate::ui::{self, Kind, button, card, chip};

const ROUTE: &str = "/v1/system/speed";

pub struct SpeedPage {
    view: Option<Value>,
    error: Option<String>,
    /// An action is on its way: the buttons wait for its answer.
    busy: bool,
    follow: Option<Task<()>>,
}

fn role(r: &str) -> &'static str {
    match r {
        "system1" => "Quick model",
        _ => "Thorough model",
    }
}

/// The engine's name for a trial, in the words the Web app uses.
fn what(w: &str) -> &str {
    match w {
        "threads that write" => "Cores that write",
        "threads that read" => "Cores that read",
        "drafts on copied text" => "Guessing ahead, repeated text",
        "drafts on new text" => "Guessing ahead, new text",
        other => other,
    }
}

fn setting(x: &Value, w: &str) -> String {
    if w.starts_with("drafts") {
        return if x["speculate"] == true { "on" } else { "off" }.into();
    }
    let n = if w.ends_with("write") {
        &x["threads"]
    } else {
        &x["prefill_threads"]
    };
    match n.as_u64().unwrap_or(0) {
        1 => "1 core".into(),
        n => format!("{n} cores"),
    }
}

fn bytes(v: &Value) -> String {
    let b = v.as_f64().unwrap_or(0.0);
    match b {
        b if b < 1024. => format!("{b:.0} B"),
        b if b < 1048576. => format!("{:.0} KB", b / 1024.),
        b if b < 1073741824. => format!("{:.1} MB", b / 1048576.),
        b => format!("{:.1} GB", b / 1073741824.),
    }
}

fn guessing(sp: &Value) -> String {
    let state = match (sp["enabled"] == true, sp["drafting"] == true) {
        (false, _) => "off",
        (true, true) => "on",
        (true, false) => "on, but paused because it was not helping",
    };
    match (sp["accepted"].as_f64(), sp["drafted"].as_f64()) {
        (Some(a), Some(d)) if d > 0. => {
            format!("{state} · {:.0} % of {d:.0} guesses right", a / d * 100.)
        }
        _ => state.into(),
    }
}

fn saved(sv: &Value) -> String {
    if sv.is_null() {
        return "off".into();
    }
    let used = match sv["restored"].as_u64().unwrap_or(0) {
        0 => String::new(),
        1 => " · used 1 time".into(),
        n => format!(" · used {n} times"),
    };
    format!(
        "{}, {} of {}{used}",
        sv["conversations"],
        bytes(&sv["bytes"]),
        bytes(&sv["budget_bytes"])
    )
}

impl SpeedPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut me = SpeedPage {
            view: None,
            error: None,
            busy: false,
            follow: None,
        };
        me.reload(cx);
        me
    }

    /// Read the report now, then again while it is shown: every second during a calibration, else now and then.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.follow = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(f) = this.update(cx, |_, cx| net::get(cx, ROUTE)) else {
                    return;
                };
                let r = f.await;
                let Ok(running) = this.update(cx, |this, cx| {
                    this.take(r, cx);
                    this.running()
                }) else {
                    return;
                };
                let wait = if running { 1 } else { 15 };
                cx.background_executor()
                    .timer(Duration::from_secs(wait))
                    .await;
            }
        }));
    }

    /// Stop asking while another page is shown.
    pub fn rest(&mut self) {
        self.follow = None;
    }

    fn take(&mut self, r: anyhow::Result<Value>, cx: &mut Context<Self>) {
        match r {
            Ok(v) => {
                self.view = Some(v);
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    fn running(&self) -> bool {
        let v = self.view.as_ref();
        v.is_some_and(|v| v["calibration"]["running"] == true)
    }

    fn models(&self) -> Vec<Value> {
        let v = self.view.as_ref().and_then(|v| v["models"].as_array());
        v.cloned().unwrap_or_default()
    }

    fn act(&mut self, m: Method, path: &str, body: Option<Value>, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.follow = None;
        cx.notify();
        let f = net::call(cx, m, path, body);
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match r {
                    Ok(v) => {
                        if let Some(n) = v["deleted"].as_u64() {
                            let s = if n == 1 { "" } else { "s" };
                            ui::toast(cx, format!("{n} saved conversation{s} cleared"));
                        }
                    }
                    Err(e) => ui::toast_err(cx, e.to_string()),
                }
                this.reload(cx);
            });
        })
        .detach();
    }

    pub fn calibrate(&mut self, cx: &mut Context<Self>) {
        let path = format!("{ROUTE}/calibrate");
        self.act(Method::Post, &path, None, cx);
    }

    fn model(&self, m: &Value, t: &Theme) -> Div {
        let text = |k: &str| m[k].as_str().unwrap_or("").to_string();
        let box_ = div().flex_1().min_w(px(300.)).flex().flex_col().gap_1();
        let head = div()
            .text_size(px(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(role(m["role"].as_str().unwrap_or("")));
        let note = |s: String| div().text_size(px(13.)).text_color(t.muted).child(s);
        if m["supported"] != true {
            return box_.child(head).child(note(format!(
                "Runs on {}, which does not report this.",
                text("engine")
            )));
        }
        if m["ok"] != true {
            return box_.child(head).child(note(text("error")));
        }
        let kv = |k: &str, v: String| {
            div()
                .flex()
                .gap_3()
                .py(px(3.))
                .text_size(px(13.))
                .child(
                    div()
                        .w(px(150.))
                        .flex_none()
                        .text_color(t.muted)
                        .child(k.to_string()),
                )
                .child(div().flex_1().min_w_0().child(v))
        };
        let c = &m["calibration"];
        let mut b = box_
            .child(head)
            .child(kv("Processor", text("cpu")))
            .child(kv("Instructions in use", text("kernels")));
        if let Some(n) = m["kernels_note"].as_str() {
            b = b.child(ui::notice(n.to_string(), true, t));
        }
        b = b
            .child(
                kv(
                    "Cores",
                    format!(
                        "{} to write and {} to read, of {}",
                        m["threads"], m["prefill_threads"], m["cores"]
                    ),
                )
                .when(m["calibrated"] == true, |d| {
                    d.child(chip("calibrated", t.ok, t.ok_bg))
                }),
            )
            .child(kv("Guessing ahead", guessing(&m["speculation"])))
            .child(kv("Saved conversations", saved(&m["saved"])));
        let timing = self.view.as_ref().map(|v| &v["calibration"]);
        if timing.is_some_and(|x| x["running"] == true && x["role"] == m["role"])
            && c["state"] == "running"
        {
            let (done, of) = (
                c["done"].as_f64().unwrap_or(0.),
                c["of"].as_f64().unwrap_or(0.),
            );
            let part = if of > 0. { (done / of) as f32 } else { 0. };
            b = b
                .child(
                    div().h(px(6.)).mt_2().rounded_full().bg(t.surface3).child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(t.accent)
                            .w(gpui::relative(part.clamp(0., 1.))),
                    ),
                )
                .child(note(format!(
                    "Timing: {}",
                    what(c["timing"].as_str().unwrap_or("starting")).to_lowercase()
                )));
        }
        if let Some(rows) = c["result"]["measured"].as_array() {
            b = b.child(self.timed(rows, t));
        }
        b
    }

    /// What the last calibration timed: each setting before and as tried, in milliseconds for a token.
    fn timed(&self, rows: &[Value], t: &Theme) -> Div {
        let line = |cells: [String; 4], head: bool| {
            let mut d = div()
                .flex()
                .gap_2()
                .py_1()
                .border_b_1()
                .border_color(t.border)
                .text_size(px(12.5));
            if head {
                d = d.text_color(t.muted);
            }
            let [a, b, c, e] = cells;
            d.child(div().flex_1().min_w_0().child(a))
                .child(div().w(px(104.)).flex_none().child(b))
                .child(div().w(px(104.)).flex_none().child(c))
                .child(div().w(px(84.)).flex_none().child(e))
        };
        let ms = |v: &Value| format!("{:.1} ms", v.as_f64().unwrap_or(0.));
        div()
            .mt_2()
            .flex()
            .flex_col()
            .child(line(
                ["What was timed", "Before", "Tried", "Result"].map(String::from),
                true,
            ))
            .children(rows.iter().map(|r| {
                let w = r["what"].as_str().unwrap_or("");
                let end = match (r["kept"] == true, r["faster"] == true) {
                    (true, _) => "kept",
                    (_, true) => "faster",
                    _ => "no clear gain",
                };
                line(
                    [
                        what(w).to_string(),
                        format!(
                            "{}, {}",
                            setting(&r["from"], w),
                            ms(&r["ms_per_token_before"])
                        ),
                        format!("{}, {}", setting(&r["to"], w), ms(&r["ms_per_token_after"])),
                        end.to_string(),
                    ],
                    false,
                )
            }))
    }
}

impl Render for SpeedPage {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let models = self.models();
        let up = |f: &dyn Fn(&Value) -> bool| models.iter().any(|m| m["ok"] == true && f(m));
        let can = up(&|_| true);
        let on = up(&|m| m["speculation"]["enabled"] == true);
        let kept = up(&|m| m["saved"]["conversations"].as_u64().unwrap_or(0) > 0);
        let (running, busy) = (self.running(), self.busy);
        let mut col = div()
            .id("speed")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .child(ui::page_header(
                "Speed",
                "What the models run on here, and the settings that make them fast.",
                &t,
            ));
        if let Some(e) = &self.error {
            col = col.child(ui::notice_retry(
                "speed-retry",
                e.clone(),
                &t,
                cx.listener(|this, _, _, cx| this.reload(cx)),
            ));
        } else if self.view.is_none() {
            col = col.child(
                div()
                    .text_color(t.muted)
                    .child("Asking the models what they run on…"),
            );
        }
        if models.is_empty() {
            return col;
        }
        let ended = self
            .view
            .as_ref()
            .and_then(|v| v["calibration"]["error"].as_str())
            .filter(|_| !running)
            .map(|e| format!("The last calibration ended early: {e}"));
        let mut c = card(&t).p_4().flex().flex_col().gap_4().child(
            div()
                .flex()
                .flex_wrap()
                .gap_6()
                .children(models.iter().map(|m| self.model(m, &t))),
        );
        if let Some(e) = ended {
            c = c.child(ui::notice(e, false, &t));
        }
        if can {
            let first = if running {
                button("speed-stop", "Stop calibrating", Kind::Plain, &t).on_click(cx.listener(
                    |this, _, _, cx| {
                        let path = format!("{ROUTE}/calibrate/stop");
                        this.act(Method::Post, &path, None, cx)
                    },
                ))
            } else {
                button("speed-calibrate", "Calibrate", Kind::Primary, &t).on_click(cx.listener(
                    |_, _, w, cx| {
                        let me = cx.entity();
                        ui::confirm(
                            w,
                            cx,
                            "Calibrate this computer?",
                            "Each model is timed with different settings, one model after the other. A setting changes only when it is clearly faster. This takes several minutes, and answers are slower meanwhile.",
                            "Calibrate",
                            move |_, cx| me.update(cx, |this, cx| this.calibrate(cx)),
                        )
                    },
                ))
            };
            let label = if on {
                "Stop guessing ahead"
            } else {
                "Guess ahead"
            };
            let guess = button("speed-guess", label, Kind::Plain, &t).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.act(Method::Post, ROUTE, Some(json!({ "speculate": !on })), cx)
                },
            ));
            let clear = button("speed-clear", "Clear saved conversations", Kind::Danger, &t)
                .on_click(cx.listener(|_, _, w, cx| {
                    let me = cx.entity();
                    ui::confirm(
                        w,
                        cx,
                        "Clear saved conversations?",
                        "Your chats stay. The models read a conversation again the next time you continue it.",
                        "Clear",
                        move |_, cx| {
                            me.update(cx, |this, cx| {
                                this.act(Method::Delete, "/v1/cache/disk", None, cx)
                            })
                        },
                    )
                }));
            c = c.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .when(busy, |d| d.opacity(0.5))
                    .child(first)
                    .when(!running, |d| d.child(guess))
                    .when(kept && !running, |d| d.child(clear)),
            );
            c = c.child(
                div()
                    .text_size(px(12.5))
                    .text_color(t.muted)
                    .child("Guessing ahead writes repeated text faster. Answers stay the same, and it pauses itself when it does not help."),
            );
        }
        col.child(c)
    }
}

/// Handles for the scripted tour (`--features tour`, `tour.rs`); not built into releases.
#[cfg(feature = "tour")]
impl SpeedPage {
    pub fn tour_view(&self) -> Value {
        self.view.clone().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_reads_as_sentences() {
        let sp = |e, d| json!({"enabled": e, "drafting": d, "accepted": 30, "drafted": 60});
        assert_eq!(guessing(&sp(true, true)), "on · 50 % of 60 guesses right");
        assert!(guessing(&sp(true, false)).contains("paused"));
        assert_eq!(guessing(&json!({"enabled": false, "drafted": 0})), "off");
        assert_eq!(saved(&Value::Null), "off");
        let sv = json!({"conversations": 2, "bytes": 3 << 20, "budget_bytes": 2u64 << 30, "restored": 1});
        assert_eq!(saved(&sv), "2, 3.0 MB of 2.0 GB · used 1 time");
        let x = json!({"threads": 3, "prefill_threads": 1, "speculate": true});
        assert_eq!(setting(&x, "threads that write"), "3 cores");
        assert_eq!(setting(&x, "threads that read"), "1 core");
        assert_eq!(setting(&x, "drafts on new text"), "on");
    }
}
