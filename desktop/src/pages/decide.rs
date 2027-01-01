//! Decide (Advanced): questions about one text, answered with the probability of each option instead of a written
//! answer. Same route as the Web app's Decide page (`/v1/decide`).

use gpui::{Context, Entity, FontWeight, Window, div, prelude::*, px};
use serde_json::{Value, json};

use crate::input::TextInput;
use crate::net;
use crate::theme::{Theme, theme};
use crate::ui::{self, Kind, button, card};

const MAX_QUESTIONS: usize = 64;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    YesNo,
    Choice,
    Score,
}

struct Question {
    ask: Entity<TextInput>,
    shape: Shape,
    /// The options of a choice, with commas.
    options: Entity<TextInput>,
    /// The highest level of a score.
    levels: u64,
}

pub struct DecidePage {
    text: Entity<TextInput>,
    questions: Vec<Question>,
    thorough: bool,
    asking: bool,
    error: Option<String>,
    /// The questions as asked, and the reply to them.
    answer: Option<(Vec<String>, Value)>,
}

/// One question of the request, or what is wrong with it.
fn question(
    n: usize,
    ask: &str,
    shape: Shape,
    options: &str,
    levels: u64,
) -> Result<Value, String> {
    let ask = ask.trim();
    if ask.is_empty() {
        return Err(format!("Write question {n}, or remove it."));
    }
    Ok(match shape {
        Shape::YesNo => json!({"question": ask, "type": "yes_no"}),
        Shape::Choice => {
            let o: Vec<&str> = options
                .split(',')
                .map(str::trim)
                .filter(|o| !o.is_empty())
                .collect();
            if !(2..=26).contains(&o.len()) {
                return Err(format!(
                    "Question {n} needs 2 to 26 options, separated by commas."
                ));
            }
            json!({"question": ask, "type": "choice", "options": o})
        }
        Shape::Score => json!({"question": ask, "type": "score", "levels": levels.clamp(2, 26)}),
    })
}

impl DecidePage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| {
            let mut i = TextInput::new(cx, "Paste the message, review or passage to judge.");
            i.enter_submits = false;
            i.max_lines = 10;
            i
        });
        let mut me = DecidePage {
            text,
            questions: vec![],
            thorough: false,
            asking: false,
            error: None,
            answer: None,
        };
        me.add(cx);
        me
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        if self.questions.len() < MAX_QUESTIONS {
            self.questions.push(Question {
                ask: cx.new(|cx| TextInput::new(cx, "Is the writer unhappy?").single_line()),
                shape: Shape::YesNo,
                options: cx
                    .new(|cx| TextInput::new(cx, "praise, question, complaint").single_line()),
                levels: 5,
            });
        }
        cx.notify();
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        if self.asking {
            return;
        }
        self.error = None;
        let input = self.text.read(cx).text().to_string();
        let qs: Result<Vec<Value>, String> = self
            .questions
            .iter()
            .enumerate()
            .map(|(i, q)| {
                let (a, o) = (q.ask.read(cx).text(), q.options.read(cx).text());
                question(i + 1, a, q.shape, o, q.levels)
            })
            .collect();
        let qs = match qs {
            _ if input.trim().is_empty() => Err("Paste a text first.".to_string()),
            other => other,
        };
        let qs = match qs {
            Ok(q) => q,
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                return;
            }
        };
        let asked: Vec<String> = qs
            .iter()
            .map(|q| q["question"].as_str().unwrap_or("").to_string())
            .collect();
        let model = if self.thorough { "system2" } else { "system1" };
        let body = json!({"input": input, "model": model, "questions": qs});
        self.asking = true;
        cx.notify();
        let f = net::post(cx, "/v1/decide", body);
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                this.asking = false;
                match r {
                    Ok(v) => this.answer = Some((asked, v)),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn answers(&self, t: &Theme) -> Option<gpui::Div> {
        let (asked, v) = self.answer.as_ref()?;
        let lead = if v["calibrated"] == true {
            "The probabilities were fitted on questions with known answers."
        } else {
            "The probabilities are not fitted for this model yet, so they can be too sure."
        };
        let small = |s: String| div().text_size(px(12.5)).text_color(t.muted).child(s);
        let results = v["results"].as_array().cloned().unwrap_or_default();
        Some(
            card(t)
                .p_4()
                .flex()
                .flex_col()
                .gap_4()
                .child(small(lead.into()))
                .children(asked.iter().zip(results).map(|(q, r)| {
                    let p = |v: &Value| v["probability"].as_f64().unwrap_or(0.);
                    let options = r["options"].as_array().cloned().unwrap_or_default();
                    let mean = r["score"]
                        .as_f64()
                        .map(|s| format!(" · average {s:.1} of {}", options.len()))
                        .unwrap_or_default();
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(q.clone()))
                        .child(small(format!(
                            "{}, {:.0} % likely{mean}",
                            r["answer"].as_str().unwrap_or(""),
                            p(&r) * 100.
                        )))
                        .children(options.iter().map(|o| {
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .text_size(px(13.))
                                .child(
                                    div()
                                        .w(px(200.))
                                        .flex_none()
                                        .child(o["option"].as_str().unwrap_or("").to_string()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .h(px(8.))
                                        .rounded_full()
                                        .bg(t.surface3)
                                        .child(
                                            div()
                                                .h_full()
                                                .rounded_full()
                                                .bg(t.accent)
                                                .w(gpui::relative(p(o).clamp(0., 1.) as f32)),
                                        ),
                                )
                                .child(
                                    div()
                                        .w(px(48.))
                                        .flex_none()
                                        .child(format!("{:.0} %", p(o) * 100.)),
                                )
                        }))
                }))
                .child(small(format!(
                    "{} tokens read, none written. What you ask here is not kept.",
                    v["usage"]["prompt_tokens"]
                ))),
        )
    }
}

impl Render for DecidePage {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let boxed = |input: Entity<TextInput>| {
            div()
                .p_2()
                .rounded(px(8.))
                .bg(t.surface)
                .border_1()
                .border_color(t.border)
                .text_size(px(13.5))
                .child(input)
        };
        let label = |s: &str| {
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(s.to_string())
        };
        let pick = |on: bool| if on { Kind::Primary } else { Kind::Plain };
        let many = self.questions.len() > 1;
        let rows: Vec<_> = self
            .questions
            .iter()
            .enumerate()
            .map(|(i, q)| {
                let shape = q.shape;
                let mut b = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label(&format!("Question {}", i + 1)))
                    .child(boxed(q.ask.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .children(
                                [
                                    (Shape::YesNo, "Yes or no"),
                                    (Shape::Choice, "One of a list"),
                                    (Shape::Score, "A score"),
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(k, (s, name))| {
                                    button(("dc-shape", i * 4 + k), name, pick(shape == s), &t)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(q) = this.questions.get_mut(i) {
                                                q.shape = s;
                                            }
                                            cx.notify();
                                        }))
                                }),
                            )
                            .when(many, |d| {
                                d.child(
                                    ui::icon_button(("dc-rm", i), "x", "Remove this question", &t)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if i < this.questions.len() {
                                                this.questions.remove(i);
                                            }
                                            cx.notify();
                                        })),
                                )
                            }),
                    );
                if shape == Shape::Choice {
                    b = b
                        .child(label("The list, with commas"))
                        .child(boxed(q.options.clone()));
                }
                if shape == Shape::Score {
                    let step = |id: &'static str, name: &'static str, up: bool| {
                        button((id, i), name, Kind::Plain, &t).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if let Some(q) = this.questions.get_mut(i) {
                                    let n = if up { q.levels + 1 } else { q.levels - 1 };
                                    q.levels = n.clamp(2, 26);
                                }
                                cx.notify();
                            },
                        ))
                    };
                    b = b.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(13.))
                            .child(format!("From 1 to {}", q.levels))
                            .child(step("dc-less", "Fewer levels", false))
                            .child(step("dc-more", "More levels", true)),
                    );
                }
                b
            })
            .collect();
        let go = if self.asking { "Reading…" } else { "Decide" };
        div()
            .id("decide")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .max_w(px(980.))
            .child(ui::page_header(
                "Decide",
                "Give a text and ask about it. The model reads it once and shows how likely it finds each option. The probabilities are its own belief, not proof.",
                &t,
            ))
            .child(
                card(&t)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(label("The text"))
                    .child(boxed(self.text.clone()))
                    .children(rows)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                button("dc-add", "Add a question", Kind::Ghost, &t)
                                    .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
                            )
                            .child(
                                button("dc-quick", "Quick model", pick(!self.thorough), &t)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.thorough = false;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                button("dc-slow", "Thorough model", pick(self.thorough), &t)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.thorough = true;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                button("dc-go", go, Kind::Primary, &t)
                                    .on_click(cx.listener(|this, _, _, cx| this.ask(cx))),
                            ),
                    )
                    .when_some(self.error.clone(), |d, e| d.child(ui::notice(e, true, &t))),
            )
            .children(self.answers(&t))
    }
}

/// Handles for the scripted tour (`--features tour`, `tour.rs`); not built into releases.
#[cfg(feature = "tour")]
impl DecidePage {
    pub fn tour_ask(&mut self, text: &str, asks: &[(&str, &str)], cx: &mut Context<Self>) {
        self.text
            .update(cx, |i, cx| i.set_text(text.to_string(), cx));
        self.questions.clear();
        for (ask, options) in asks {
            self.add(cx);
            if let Some(q) = self.questions.last_mut() {
                q.ask.update(cx, |i, cx| i.set_text(ask.to_string(), cx));
                q.options
                    .update(cx, |i, cx| i.set_text(options.to_string(), cx));
                if !options.is_empty() {
                    q.shape = Shape::Choice;
                }
            }
        }
        self.ask(cx);
    }
    pub fn tour_results(&self) -> Option<Value> {
        self.answer.as_ref().map(|(_, v)| v["results"].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_are_checked_before_they_are_sent() {
        let ok = question(1, " Is it? ", Shape::YesNo, "", 5).unwrap();
        assert_eq!(ok, json!({"question": "Is it?", "type": "yes_no"}));
        let c = question(1, "Which?", Shape::Choice, "a, b ,,c", 5).unwrap();
        assert_eq!(c["options"], json!(["a", "b", "c"]));
        let s = question(1, "How?", Shape::Score, "", 99).unwrap();
        assert_eq!(s["levels"], 26);
        assert!(
            question(2, " ", Shape::YesNo, "", 5)
                .unwrap_err()
                .contains("question 2")
        );
        assert!(question(3, "Which?", Shape::Choice, "one", 5).is_err());
    }
}
