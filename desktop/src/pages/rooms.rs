//! Rooms: shared chats where several people ask the same assistant. Live over the gateway's
//! room WebSocket (`/ws/rooms/{id}`): messages, presence, typing, queued questions and the
//! assistant's streamed answer.

use futures::StreamExt;
use gpui::{Context, Entity, FontWeight, Subscription, Task, Window, div, prelude::*, px};
use serde_json::{Value, json};

use crate::input::{InputEvent, TextInput};
use crate::markdown;
use crate::net::{self, Method};
use crate::theme::theme;
use crate::ui::{self, Kind, button, chip};

#[derive(Clone)]
struct Msg {
    who: String,
    text: String,
    assistant: bool,
    slow: bool,
}

pub struct RoomsPage {
    rooms: Vec<Value>,
    cur: Option<String>,
    msgs: Vec<Msg>,
    live: Option<Msg>,
    users: Vec<String>,
    queued: usize,
    me: String,
    sock: Option<net::Ws>,
    reader: Option<Task<()>>,
    input: Entity<TextInput>,
    new_name: Entity<TextInput>,
    error: Option<String>,
    _subs: Vec<Subscription>,
}

impl RoomsPage {
    pub fn new(_w: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new(cx, "Write to the room"));
        let new_name = cx.new(|cx| TextInput::new(cx, "Name a new room").single_line());
        let subs = vec![
            cx.subscribe(&input, |this, _, e: &InputEvent, cx| {
                if let InputEvent::Submit = e {
                    this.post(cx)
                }
            }),
            cx.subscribe(&new_name, |this, _, e: &InputEvent, cx| {
                if let InputEvent::Submit = e {
                    this.create(cx)
                }
            }),
        ];
        let me = std::env::var("USER").unwrap_or_else(|_| "guest".into());
        let mut page = RoomsPage {
            rooms: vec![],
            cur: None,
            msgs: vec![],
            live: None,
            users: vec![],
            queued: 0,
            me,
            sock: None,
            reader: None,
            input,
            new_name,
            error: None,
            _subs: subs,
        };
        page.load(cx);
        page
    }

    pub fn load(&mut self, cx: &mut Context<Self>) {
        let f = net::get(cx, "/v1/rooms");
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(v) => {
                        this.rooms = v.as_array().cloned().unwrap_or_default();
                        this.error = None;
                    }
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let name = self.new_name.read(cx).text().trim().to_string();
        if name.is_empty() {
            return;
        }
        self.new_name.update(cx, |i, cx| i.set_text("", cx));
        let f = net::post(cx, "/v1/rooms", json!({ "name": name }));
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| match r {
                Ok(v) => {
                    this.load(cx);
                    if let Some(id) = v["room_id"].as_str() {
                        this.join(id.to_string(), cx)
                    }
                }
                Err(e) => ui::toast_err(cx, format!("The room was not created. {e}")),
            });
        })
        .detach();
    }

    fn join(&mut self, id: String, cx: &mut Context<Self>) {
        self.cur = Some(id.clone());
        self.msgs.clear();
        self.live = None;
        self.sock = None;
        self.reader = None;
        // The transcript so far, then the live socket.
        let room = net::get(cx, &format!("/v1/rooms/{id}"));
        let id2 = id.clone();
        cx.spawn(async move |this, cx| {
            let Ok(r) = room.await else { return };
            let Some(conv) = r["conversation_id"].as_str().map(str::to_string) else {
                return;
            };
            let Ok(f) = this.update(cx, |_, cx| {
                net::get(cx, &format!("/v1/conversations/{conv}"))
            }) else {
                return;
            };
            if let Ok(c) = f.await {
                let _ = this.update(cx, |this, cx| {
                    if this.cur.as_deref() != Some(&id2) {
                        return;
                    }
                    let mut stored: Vec<Msg> = c["messages"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|m| {
                            let assistant = m["role"] != "user";
                            let (who, text) = if assistant {
                                (
                                    "Nafs-Aql".to_string(),
                                    m["content"].as_str().unwrap_or("").to_string(),
                                )
                            } else {
                                split_author(m["content"].as_str().unwrap_or(""))
                            };
                            Msg {
                                who,
                                text,
                                assistant,
                                slow: m["reply"]["reasoning_mode"] == "slow",
                            }
                        })
                        .collect();
                    stored.append(&mut this.msgs);
                    this.msgs = stored;
                    cx.notify();
                });
            }
        })
        .detach();
        let ws = net::ws(cx, &format!("/ws/rooms/{id}?user={}", net::enc(&self.me)));
        let net::Ws { tx, mut rx } = ws;
        self.sock = Some(net::Ws {
            tx,
            rx: futures::channel::mpsc::unbounded().1,
        });
        self.reader = Some(cx.spawn(async move |this, cx| {
            while let Some(frame) = rx.next().await {
                let alive = this.update(cx, |this, cx| {
                    match frame {
                        Ok(s) => this.on_frame(&s),
                        Err(e) => this.error = Some(e),
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
        }));
        cx.notify();
    }

    fn on_frame(&mut self, s: &str) {
        let Ok(v) = serde_json::from_str::<Value>(s) else {
            return;
        };
        let p = &v["payload"];
        match v["type"].as_str().unwrap_or("") {
            "welcome" => {
                self.me = p["you"].as_str().unwrap_or(&self.me).to_string();
                self.users = str_list(&p["users"]);
            }
            "presence" => self.users = str_list(&p["users"]),
            "queue" => self.queued = p["pending"].as_array().map_or(0, |a| a.len()),
            "user_message" => self.msgs.push(Msg {
                who: v["user"].as_str().unwrap_or("someone").to_string(),
                text: p["content"].as_str().unwrap_or("").to_string(),
                assistant: false,
                slow: false,
            }),
            "assistant_event" => {
                let ev = &p["event"];
                let name = ev["type"].as_str().or(ev["event"].as_str()).unwrap_or("");
                let d = &ev["data"];
                let live = self.live.get_or_insert(Msg {
                    who: "Nafs-Aql".into(),
                    text: String::new(),
                    assistant: true,
                    slow: false,
                });
                match name {
                    "token" if d["reasoning"] != json!(true) => {
                        if d["mode"] == "slow" && !live.slow {
                            live.slow = true;
                            live.text.clear();
                        }
                        live.text.push_str(d["text"].as_str().unwrap_or(""))
                    }
                    "done" => {
                        let mut m = self.live.take().unwrap_or(Msg {
                            who: "Nafs-Aql".into(),
                            text: String::new(),
                            assistant: true,
                            slow: false,
                        });
                        if let Some(c) = d["message"]["content"].as_str() {
                            m.text = c.to_string();
                        }
                        m.slow = d["reasoning_mode"] == "slow";
                        self.msgs.push(m);
                    }
                    "error" => {
                        self.live = None;
                        self.error = d["message"].as_str().map(str::to_string);
                    }
                    _ => {}
                }
            }
            "error" => self.error = p["message"].as_str().map(str::to_string),
            "room_deleted" => {
                self.cur = None;
                self.sock = None;
            }
            _ => {}
        }
    }

    fn post(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text().trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(s) = &self.sock else {
            ui::toast_err(cx, "Join a room first.");
            return;
        };
        if s.tx
            .unbounded_send(
                json!({ "type": "user_message", "payload": { "content": text } }).to_string(),
            )
            .is_err()
        {
            ui::toast_err(cx, "The room connection was lost. Open the room again.");
            return;
        }
        self.input.update(cx, |i, cx| i.set_text("", cx));
    }

    /// A room is shared: deleting it takes it, and its conversation, from everyone in it. Ask first.
    fn ask_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.cur.clone() else { return };
        let me = cx.entity().downgrade();
        ui::confirm(
            window,
            cx,
            "Delete this room?",
            "The room and its conversation are removed for everyone in it. This cannot be undone.",
            "Delete room",
            move |_, cx| {
                let _ = me.update(cx, |this, cx| {
                    if this.cur.as_deref() == Some(id.as_str()) {
                        this.delete(cx)
                    }
                });
            },
        );
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.cur.take() else { return };
        self.sock = None;
        self.reader = None;
        let f = net::call(cx, Method::Delete, &format!("/v1/rooms/{id}"), None);
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(_) => ui::toast(cx, "Room deleted"),
                    Err(e) => ui::toast_err(cx, e.to_string()),
                }
                this.load(cx)
            });
        })
        .detach();
        cx.notify();
    }
}

/// Room messages are stored as "**name:** text".
fn split_author(s: &str) -> (String, String) {
    // The gateway stores a room question as "[name] text" (the Web reads it the same way).
    if let Some(rest) = s.strip_prefix('[')
        && let Some((who, text)) = rest.split_once("] ")
        && !who.is_empty()
        && who.len() <= 64
        && !who.contains('\n')
    {
        return (who.to_string(), text.to_string());
    }
    if let Some(rest) = s.strip_prefix("**")
        && let Some((who, text)) = rest.split_once(":**")
    {
        return (who.to_string(), text.trim().to_string());
    }
    if let Some((who, text)) = s.split_once(": ")
        && who.len() < 40
        && !who.contains(' ')
    {
        return (who.to_string(), text.to_string());
    }
    ("someone".into(), s.to_string())
}

#[cfg(test)]
mod author_tests {
    #[test]
    fn stored_room_questions_keep_their_author() {
        assert_eq!(
            super::split_author("[rismanadnan] Hello room. What is 2 plus 2?"),
            (
                "rismanadnan".to_string(),
                "Hello room. What is 2 plus 2?".to_string()
            )
        );
        assert_eq!(super::split_author("plain text").0, "someone");
    }
}

fn str_list(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

impl Render for RoomsPage {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let cur = self.cur.clone();
        let room = cur
            .as_ref()
            .and_then(|c| self.rooms.iter().find(|r| r["room_id"].as_str() == Some(c)))
            .cloned();
        let mut shown = self.msgs.clone();
        if let Some(l) = &self.live {
            shown.push(l.clone());
        }
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .w(px(264.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .bg(t.surface)
                    .border_r_1()
                    .border_color(t.border)
                    .child(ui::section_title("ROOMS", &t))
                    .child(div().px_2().h(px(32.)).flex().items_center().rounded(px(8.)).bg(t.surface2).border_1().border_color(t.border).text_size(px(13.)).child(self.new_name.clone()))
                    .child(div().id("rooms").flex_1().min_w_0().overflow_y_scroll().flex().flex_col().gap_1().children(self.rooms.iter().enumerate().map(|(i, r)| {
                        let id = r["room_id"].as_str().unwrap_or("").to_string();
                        let on = cur.as_deref() == Some(id.as_str());
                        div()
                            .id(("room", i))
                            .px_2()
                            .py_2()
                            .rounded(px(8.))
                            .cursor_pointer()
                            .when(on, |d| d.bg(t.surface3))
                            .hover(|s| s.bg(t.surface2))
                            .on_click(cx.listener(move |this, _, _, cx| this.join(id.clone(), cx)))
                            .child(div().text_size(px(13.5)).child(r["name"].as_str().unwrap_or("").to_string()))
                            .child(div().text_size(px(12.)).text_color(t.muted).child(format!("{} questions", r["questions"].as_i64().unwrap_or(0))))
                    }))),
            )
            .child(
                div()
                    .flex_1().min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(52.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_5()
                            .bg(t.surface)
                            .border_b_1()
                            .border_color(t.border)
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(room.as_ref().and_then(|r| r["name"].as_str()).unwrap_or("Rooms").to_string()))
                            .when(cur.is_some(), |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(div().text_size(px(12.5)).text_color(t.muted).child(format!("{} here: {}", self.users.len(), self.users.join(", "))))
                                        .when(self.queued > 0, |d| d.child(chip(format!("{} waiting", self.queued), t.warn, t.warn_bg)))
                                        .child(button("room-del", "Delete room", Kind::Danger, &t).h(px(28.)).on_click(cx.listener(|this, _, w, cx| this.ask_delete(w, cx)))),
                                )
                            }),
                    )
                    .when_some(self.error.clone(), |d, e| d.child(div().p_3().child(ui::notice(e, true, &t))))
                    .child(
                        div()
                            .id("room-msgs")
                            .flex_1().min_w_0()
                            .overflow_y_scroll()
                            .p_5()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .when(cur.is_none(), |d| d.child(div().text_color(t.muted).child("Rooms are shared chats: everyone in a room sees the questions and the answers. Choose one, or name a new room.")))
                            .children(shown.into_iter().enumerate().map(|(i, m)| {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().flex().items_center().gap_2().child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(if m.assistant { t.accent } else { t.text }).child(m.who.clone())).when(m.assistant, |d| d.child(if m.slow { chip("Thorough", t.slow, t.slow_bg) } else { chip("Quick", t.fast, t.fast_bg) })))
                                    .child(markdown::render(&m.text, &format!("room{i}"), &t, cx))
                            })),
                    )
                    .when(cur.is_some(), |d| {
                        d.child(
                            div()
                                .p_4()
                                .child(
                                    div()
                                        .flex()
                                        .items_end()
                                        .gap_2()
                                        .p_3()
                                        .rounded(px(12.))
                                        .bg(t.surface)
                                        .border_1()
                                        .border_color(t.border)
                                        .child(div().flex_1().min_w_0().child(self.input.clone()))
                                        .child(button("room-send", "Send", Kind::Primary, &t).on_click(cx.listener(|this, _, _, cx| this.post(cx)))),
                                ),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn authors_are_split() {
        assert_eq!(
            super::split_author("**ana:** hello"),
            ("ana".into(), "hello".into())
        );
        assert_eq!(
            super::split_author("plain text here"),
            ("someone".into(), "plain text here".into())
        );
    }
}

/// Handles for the scripted tour (`--features tour`, `tour.rs`); not built into releases.
#[cfg(feature = "tour")]
impl RoomsPage {
    pub fn tour_create(&mut self, name: &str, cx: &mut Context<Self>) {
        self.new_name
            .update(cx, |c, cx| c.set_text(name.to_string(), cx));
        self.create(cx);
    }
    pub fn tour_joined(&self) -> bool {
        self.cur.is_some() && self.sock.is_some()
    }
    pub fn tour_post(&mut self, text: &str, cx: &mut Context<Self>) {
        self.input
            .update(cx, |c, cx| c.set_text(text.to_string(), cx));
        self.post(cx);
    }
    /// (messages, of which from the assistant, the live one's length).
    pub fn tour_msgs(&self) -> (usize, usize, usize) {
        (
            self.msgs.len(),
            self.msgs.iter().filter(|m| m.assistant).count(),
            self.live.as_ref().map_or(0, |m| m.text.len()),
        )
    }
    pub fn tour_delete(&mut self, cx: &mut Context<Self>) {
        self.delete(cx);
    }
}
