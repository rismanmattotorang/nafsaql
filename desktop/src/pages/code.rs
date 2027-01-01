//! Code: a small program written by the local models and checked against the person's tests
//! (the harness, `/v1/harness/runs`). Shows the run's steps live and the final file.

use gpui::{Context, Entity, FontWeight, Task, Window, div, prelude::*, px};
use serde_json::{Value, json};
use std::time::Duration;

use crate::input::TextInput;
use crate::markdown;
use crate::net;
use crate::theme::theme;
use crate::ui::{self, Kind, button, card, chip};

pub struct CodePage {
    task: Entity<TextInput>,
    tests: Entity<TextInput>,
    runs: Vec<Value>,
    run: Option<Value>,
    follow: Option<Task<()>>,
}

impl CodePage {
    pub fn new(_w: &mut Window, cx: &mut Context<Self>) -> Self {
        let task = cx.new(|cx| {
            let mut i = TextInput::new(cx, "What should the program do?");
            i.enter_submits = false;
            i.max_lines = 6;
            i
        });
        let tests = cx.new(|cx| {
            let mut i = TextInput::new(cx, "assert f(2) == 4   (one test per line)");
            i.enter_submits = false;
            i.max_lines = 8;
            i
        });
        let mut me = CodePage {
            task,
            tests,
            runs: vec![],
            run: None,
            follow: None,
        };
        me.load_runs(cx);
        me
    }

    pub fn load_runs(&mut self, cx: &mut Context<Self>) {
        let f = net::get(cx, "/v1/harness/runs");
        cx.spawn(async move |this, cx| {
            if let Ok(v) = f.await {
                let _ = this.update(cx, |this, cx| {
                    this.runs = v["runs"]
                        .as_array()
                        .cloned()
                        .or_else(|| v.as_array().cloned())
                        .unwrap_or_default();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let task = self.task.read(cx).text().trim().to_string();
        let tests: Vec<String> = self
            .tests
            .read(cx)
            .text()
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect();
        if task.len() < 10 {
            ui::toast_err(cx, "Describe the program in a sentence or two.");
            return;
        }
        if tests.is_empty() || tests.iter().any(|t| !t.starts_with("assert")) {
            ui::toast_err(cx, "Give at least one test, each like: assert f(2) == 4");
            return;
        }
        let f = net::post(
            cx,
            "/v1/harness/runs",
            json!({ "task": task, "verification": { "tests": tests }, "files": {} }),
        );
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| match r {
                Ok(v) => {
                    if let Some(id) = v["run_id"].as_str() {
                        this.watch(id.to_string(), cx)
                    }
                }
                Err(e) => ui::toast_err(cx, format!("The run could not be started. {e}")),
            });
        })
        .detach();
    }

    fn watch(&mut self, id: String, cx: &mut Context<Self>) {
        self.follow = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(f) =
                    this.update(cx, |_, cx| net::get(cx, &format!("/v1/harness/runs/{id}")))
                else {
                    return;
                };
                let r = f.await;
                let done = this
                    .update(cx, |this, cx| {
                        let done = match &r {
                            Ok(v) => !matches!(
                                v["status"].as_str(),
                                Some("running") | Some("queued") | Some("starting")
                            ),
                            Err(_) => false,
                        };
                        if let Ok(v) = r {
                            this.run = Some(v);
                        }
                        if done {
                            this.load_runs(cx);
                        }
                        cx.notify();
                        done
                    })
                    .unwrap_or(true);
                if done {
                    return;
                }
                cx.background_executor().timer(Duration::from_secs(2)).await;
            }
        }));
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self
            .run
            .as_ref()
            .and_then(|r| r["id"].as_str())
            .map(str::to_string)
        {
            let f = net::post(cx, &format!("/v1/harness/runs/{id}/stop"), json!({}));
            cx.spawn(async move |_, cx| {
                let _ = f.await;
                cx.update(|cx| ui::toast(cx, "Stopping after this step…"));
            })
            .detach();
        }
    }
}

impl Render for CodePage {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let running = self.run.as_ref().is_some_and(|r| r["status"] == "running");
        let field = |label: &str, input: Entity<TextInput>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .p_2()
                        .rounded(px(8.))
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.border)
                        .font_family(markdown::mono_family())
                        .text_size(px(13.))
                        .child(input),
                )
        };
        let run_view = self.run.clone().map(|r| {
            let steps = r["steps"].as_array().cloned().unwrap_or_default();
            let status = r["status"].as_str().unwrap_or("").to_string();
            let (fg, bg) = match status.as_str() {
                "passed" | "done" | "succeeded" => (t.ok, t.ok_bg),
                "failed" | "error" => (t.bad, t.bad_bg),
                _ => (t.warn, t.warn_bg),
            };
            let code = r["result"]["files"]["solution.py"]
                .as_str()
                .or(r["result"]["code"].as_str())
                .map(str::to_string);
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
                            div().font_weight(FontWeight::SEMIBOLD).child(
                                r["task"]
                                    .as_str()
                                    .unwrap_or("Run")
                                    .chars()
                                    .take(90)
                                    .collect::<String>(),
                            ),
                        )
                        .child(chip(status, fg, bg)),
                )
                .children(steps.iter().enumerate().map(|(i, s)| {
                    let ok = s["score"].as_f64().map(|x| x >= 1.0);
                    div()
                        .flex()
                        .gap_2()
                        .text_size(px(13.))
                        .child(
                            div()
                                .w(px(56.))
                                .text_color(t.muted)
                                .child(format!("Step {}", i + 1)),
                        )
                        .child(
                            div().flex_1().min_w_0().child(
                                s["summary"]
                                    .as_str()
                                    .or(s["action"].as_str())
                                    .unwrap_or("")
                                    .to_string(),
                            ),
                        )
                        .child(
                            div()
                                .text_color(match ok {
                                    Some(true) => t.ok,
                                    Some(false) => t.bad,
                                    None => t.muted,
                                })
                                .child(
                                    s["score"]
                                        .as_f64()
                                        .map(|x| format!("{:.0} % tests", x * 100.))
                                        .unwrap_or_default(),
                                ),
                        )
                }))
                .when_some(r["error"].as_str().map(str::to_string), |d, e| {
                    d.child(ui::notice(e, true, &t))
                })
                .when_some(code, |d, c| {
                    d.child(markdown::render(
                        &format!("```python\n{c}\n```"),
                        "code-result",
                        &t,
                        cx,
                    ))
                })
        });
        div()
            .id("code")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .max_w(px(980.))
            .child(ui::page_header(
                "Code",
                "A small program, written and checked against your tests on this computer.",
                &t,
            ))
            .child(
                card(&t)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(field("Task", self.task.clone()))
                    .child(field("Tests", self.tests.clone()))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                button("code-go", "Write and check", Kind::Primary, &t)
                                    .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                            )
                            .when(running, |d| {
                                d.child(
                                    button("code-stop", "Stop", Kind::Plain, &t)
                                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                                )
                            }),
                    ),
            )
            .children(run_view)
            .child(ui::section_title("EARLIER RUNS", &t))
            .children(self.runs.iter().take(12).enumerate().map(|(i, r)| {
                let id = r["id"].as_str().unwrap_or("").to_string();
                div()
                    .id(("run", i))
                    .flex()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface2))
                    .on_click(cx.listener(move |this, _, _, cx| this.watch(id.clone(), cx)))
                    .child(
                        div().truncate().child(
                            r["task"]
                                .as_str()
                                .unwrap_or("")
                                .chars()
                                .take(100)
                                .collect::<String>(),
                        ),
                    )
                    .child(
                        div()
                            .text_color(t.muted)
                            .text_size(px(12.))
                            .child(r["status"].as_str().unwrap_or("").to_string()),
                    )
            }))
    }
}

/// Handles for the scripted tour (`--features tour`, `tour.rs`); not built into releases.
#[cfg(feature = "tour")]
impl CodePage {
    pub fn tour_start(&mut self, task: &str, tests: &str, cx: &mut Context<Self>) {
        self.task
            .update(cx, |c, cx| c.set_text(task.to_string(), cx));
        self.tests
            .update(cx, |c, cx| c.set_text(tests.to_string(), cx));
        self.start(cx);
    }
    pub fn tour_run(&self) -> Option<Value> {
        self.run.clone()
    }
}
