//! A scripted walk through every page of the app against a running gateway (`--features tour`).
//!
//! `NAFS_DESKTOP_TOUR=<dir> nafs-aql-desktop` opens the window as usual. It then does what a person would do:
//! asks questions (quick, queued, checked, with a file, thorough), searches, opens the palette, reads lessons,
//! steps a scene, answers an exercise and a quiz, switches the theme, opens Knowledge and Files, runs the Code
//! harness and talks in a room. After each step it saves the window as it was drawn (`NN-name.png`, rendered from
//! the frame the window shows) and a line of the report (`report.json`, `report.md`). The app quits at the end.
//! Nothing here is built into a release: the feature turns on GPUI's test support for `render_to_image`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{AppContext, AsyncApp, Context, Entity, Window, WindowHandle};
use serde_json::{Value, json};

use crate::app::{Page, Workspace};
use crate::prefs::Mode;

struct Tour {
    dir: PathBuf,
    handle: WindowHandle<Workspace>,
    rows: Vec<Value>,
    n: usize,
    t0: Instant,
}

impl Tour {
    async fn sleep(cx: &mut AsyncApp, ms: u64) {
        cx.background_executor()
            .timer(Duration::from_millis(ms))
            .await;
    }

    fn with<R>(
        &self,
        cx: &mut AsyncApp,
        f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
    ) -> Option<R> {
        self.handle.update(cx, |ws, w, cx| f(ws, w, cx)).ok()
    }

    /// Wait until `pred` holds (checked every 250 ms), at most `secs`; true when it held.
    async fn until(
        &self,
        cx: &mut AsyncApp,
        secs: u64,
        pred: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) -> bool,
    ) -> bool {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if self.with(cx, |ws, w, cx| pred(ws, w, cx)) == Some(true) {
                return true;
            }
            Self::sleep(cx, 250).await;
        }
        false
    }

    /// Ask for one frame now (what the display link does for a window on screen).
    /// Draws one frame now and returns how long the draw took.
    fn frame(&self, cx: &mut AsyncApp) -> Duration {
        let _ = self.with(cx, |ws, _, cx| {
            // A page that asked for the next frame is a cached view until it is notified.
            if let Some(l) = ws.tour_learn() {
                l.update(cx, |_, cx| cx.notify());
            }
            cx.notify();
        });
        // Draw now: a window behind others gets no display-link callbacks to draw it.
        let t0 = Instant::now();
        let _ = cx.update_window(self.handle.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        t0.elapsed()
    }

    /// Let the window draw the current state, then save that frame.
    async fn snap(&mut self, cx: &mut AsyncApp, name: &str) -> String {
        // A window behind others gets no display-link frames, so draw it as a screen would: one frame starts
        // what the state asks for (an image to decode, a tween), the next shows it.
        for _ in 0..3 {
            self.frame(cx);
            Self::sleep(cx, 160).await;
        }
        self.n += 1;
        let file = format!("{:02}-{name}.png", self.n);
        let path = self.dir.join(&file);
        let r = self.with(cx, |_, w, _| w.render_to_image());
        match r {
            Some(Ok(img)) => {
                let sz = img.size();
                let (wd, ht) = (sz.width.0 as u32, sz.height.0 as u32);
                let mut rgba = img.as_bytes().to_vec();
                for px in rgba.as_chunks_mut::<4>().0 {
                    px.swap(0, 2);
                }
                match image::RgbaImage::from_raw(wd, ht, rgba).map(|i| i.save(&path)) {
                    Some(Ok(())) => file,
                    Some(Err(e)) => format!("(not saved: {e})"),
                    None => "(not saved: bad size)".into(),
                }
            }
            // GPUI cannot render to an image on Linux: photograph the (virtual) screen with ImageMagick instead.
            Some(Err(e)) => match std::process::Command::new("import")
                .args(["-silent", "-window", "root"])
                .arg(&path)
                .status()
            {
                Ok(s) if s.success() => file,
                _ => format!("(not rendered: {e})"),
            },
            None => "(window gone)".into(),
        }
    }

    async fn check(&mut self, cx: &mut AsyncApp, name: &str, ok: bool, detail: impl Into<String>) {
        let shot = self.snap(cx, name).await;
        let detail = detail.into();
        eprintln!(
            "tour: {} {name}: {detail}",
            if ok { "PASS" } else { "FAIL" }
        );
        self.rows.push(json!({ "step": name, "ok": ok, "detail": detail, "shot": shot, "at_s": self.t0.elapsed().as_secs_f64().round() }));
        self.write();
    }

    fn write(&self) {
        let pass = self.rows.iter().filter(|r| r["ok"] == true).count();
        let _ = std::fs::write(
            self.dir.join("report.json"),
            serde_json::to_string_pretty(
                &json!({ "pass": pass, "total": self.rows.len(), "steps": self.rows }),
            )
            .unwrap_or_default(),
        );
        let mut md = format!(
            "# Desktop tour\n\n{pass} of {} steps passed.\n\n| # | Step | Result | Detail | Window |\n|---|---|---|---|---|\n",
            self.rows.len()
        );
        for (i, r) in self.rows.iter().enumerate() {
            let d = r["detail"]
                .as_str()
                .unwrap_or("")
                .replace('|', "/")
                .replace('\n', " ");
            let d: String = d.chars().take(160).collect();
            md += &format!(
                "| {} | {} | {} | {} | {} |\n",
                i + 1,
                r["step"].as_str().unwrap_or(""),
                if r["ok"] == true { "pass" } else { "**fail**" },
                d,
                r["shot"].as_str().unwrap_or("")
            );
        }
        let _ = std::fs::write(self.dir.join("report.md"), md);
    }

    /// DELETE on the gateway; true when it answered with success.
    async fn http_delete(&self, cx: &mut AsyncApp, path: &str) -> bool {
        let f = cx.update(|cx| crate::net::call(cx, crate::net::Method::Delete, path, None));
        f.await.is_ok()
    }

    async fn http_post(&self, cx: &mut AsyncApp, path: &str, body: Value) -> Option<Value> {
        let f = cx.update(|cx| crate::net::post(cx, path, body));
        f.await.ok()
    }

    fn pack<R>(
        &self,
        cx: &mut AsyncApp,
        f: impl FnOnce(
            &mut crate::pages::knowledge::KnowledgePage,
            &mut Context<crate::pages::knowledge::KnowledgePage>,
        ) -> R,
    ) -> Option<R> {
        self.page(cx, |ws| ws.tour_knowledge(), |k, _, cx| f(k, cx))
    }

    async fn until_pack(
        &self,
        cx: &mut AsyncApp,
        secs: u64,
        ok: impl Fn(&crate::pages::knowledge::KnowledgePage) -> bool,
    ) -> bool {
        self.until(cx, secs, |ws, _, cx| {
            ws.tour_knowledge().is_some_and(|k| ok(k.read(cx)))
        })
        .await
    }

    fn go(&self, cx: &mut AsyncApp, p: Page) {
        let _ = self.with(cx, |ws, w, cx| ws.go(p, w, cx));
    }

    fn chat<R>(
        &self,
        cx: &mut AsyncApp,
        f: impl FnOnce(
            &mut crate::chat::ChatPage,
            &mut Window,
            &mut Context<crate::chat::ChatPage>,
        ) -> R,
    ) -> Option<R> {
        self.with(cx, |ws, w, cx| {
            ws.chat.clone().update(cx, |c, cx| f(c, w, cx))
        })
    }

    fn page<T: 'static, R>(
        &self,
        cx: &mut AsyncApp,
        get: impl Fn(&Workspace) -> Option<Entity<T>>,
        f: impl FnOnce(&mut T, &mut Window, &mut Context<T>) -> R,
    ) -> Option<R> {
        self.with(cx, |ws, w, cx| {
            get(ws).map(|e| e.update(cx, |p, cx| f(p, w, cx)))
        })
        .flatten()
    }

    /// Ask in the chat and wait for the answer; the answer's text.
    async fn ask(&self, cx: &mut AsyncApp, q: &str, secs: u64) -> (bool, String, f64) {
        let t = Instant::now();
        self.chat(cx, |c, w, cx| c.tour_send(q, w, cx));
        Self::sleep(cx, 300).await;
        let done = self
            .until(cx, secs, |ws, _, cx| !ws.chat.read(cx).tour_busy())
            .await;
        let a = self
            .chat(cx, |c, _, _| c.tour_answer(0))
            .unwrap_or_default();
        (done, a, t.elapsed().as_secs_f64())
    }
}

fn has(a: &str, words: &[&str]) -> bool {
    let a = a.to_lowercase();
    words.iter().any(|w| a.contains(&w.to_lowercase()))
}

fn short(a: &str) -> String {
    let s: String = a.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > 110 {
        format!("{}…", s.chars().take(110).collect::<String>())
    } else {
        s
    }
}

/// An exercise answer as a person would type it.
fn typed(ans: &Value) -> String {
    match ans {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Object(o) => o
            .get("num")
            .or_else(|| o.get("value"))
            .or_else(|| o.get("text"))
            .map(typed)
            .or_else(|| o.get("accept").and_then(|a| a.get(0)).map(typed))
            .unwrap_or_default(),
        Value::Array(a) => a.first().map(typed).unwrap_or_default(),
        _ => String::new(),
    }
}

/// The page both tours read (`scripts/web_tour.py`).
const PACK_URL: &str = "https://en.wikipedia.org/wiki/Western_barn_owl";

async fn packs(t: &mut Tour, cx: &mut AsyncApp) {
    use crate::pages::knowledge::Tab;
    let made = t
        .http_post(
            cx,
            "/v1/kb",
            json!({ "name": "Tour pack", "description": "Made by the tour; deleted at its end" }),
        )
        .await;
    let id = made
        .as_ref()
        .and_then(|v| v["id"].as_str())
        .unwrap_or("")
        .to_string();
    t.pack(cx, |k, cx| k.tour_reload(cx));
    t.until_pack(cx, 20, |k| k.tour_bases().iter().any(|b| b.0 == id))
        .await;
    t.pack(cx, |k, cx| {
        k.tour_select(&id, cx);
        k.tour_look(PACK_URL, cx)
    });
    let ok = t.until_pack(cx, 90, |k| k.tour_plan().is_some()).await;
    let plan = t.pack(cx, |k, _| k.tour_plan()).flatten();
    t.check(
        cx,
        "packs-look",
        ok && matches!(&plan, Some(Ok(_))),
        match &plan {
            Some(Ok(title)) => format!("a web address was read and a plan suggested: {title}"),
            Some(Err(e)) => format!("the page could not be read: {e}"),
            None => "no answer in 90 s".into(),
        },
    )
    .await;
    t.pack(cx, |k, cx| k.tour_add_page(cx));
    let ok = t
        .until_pack(cx, 120, |k| k.tour_unit_state().as_deref() == Some("ready"))
        .await;
    let unit = t.pack(cx, |k, cx| k.tour_unit(cx)).flatten();
    Tour::sleep(cx, 1200).await;
    t.check(
        cx,
        "packs-add",
        ok && unit.is_some(),
        format!(
            "the source is ready with {} page(s)",
            unit.as_ref().map_or(0, |u| u.1)
        ),
    )
    .await;
    let unit = unit.map(|u| u.0).unwrap_or_default();
    t.pack(cx, |k, cx| k.tour_study(&unit, cx));
    let ok = t.until_pack(cx, 30, |k| k.tour_studied() > 0).await;
    let n = t.pack(cx, |k, _| k.tour_studied()).unwrap_or(0);
    t.check(
        cx,
        "packs-study",
        ok && n > 4,
        format!("the source shows its outline and {n} key terms"),
    )
    .await;
    t.pack(cx, |k, cx| {
        k.tour_search("what do barn owls eat", Some(unit.clone()), cx)
    });
    let ok = t
        .until_pack(cx, 60, |k| k.tour_hits().is_some_and(|n| n > 0))
        .await;
    let n = t.pack(cx, |k, _| k.tour_hits()).flatten().unwrap_or(0);
    t.check(
        cx,
        "packs-search",
        ok,
        format!("a search within that source found {n} passages"),
    )
    .await;
    t.pack(cx, |k, cx| k.tour_tab(Tab::Rules, cx));
    let ok = t.until_pack(cx, 20, |k| k.tour_rules()).await;
    t.check(
        cx,
        "packs-rules",
        ok,
        "the rules for what belongs in the pack",
    )
    .await;
    t.pack(cx, |k, cx| k.tour_ask(&unit, "", cx));
    Tour::sleep(cx, 1500).await;
    let (done, a, secs) = t.ask(cx, "What do barn owls mostly eat?", 240).await;
    let n = t.chat(cx, |c, _, _| c.tour_sources()).unwrap_or(0);
    t.check(
        cx,
        "packs-ask",
        done && n > 0 && has(&a, &["rodent", "mammal", "vole", "mice", "mouse"]),
        format!(
            "{secs:.0} s, {n} passages with their web page: {}",
            short(&a)
        ),
    )
    .await;
    let gone = t.http_delete(cx, &format!("/v1/kb/{id}")).await;
    t.go(cx, Page::Knowledge);
    t.pack(cx, |k, cx| k.tour_reload(cx));
    let ok = t
        .until_pack(cx, 20, |k| !k.tour_bases().iter().any(|b| b.0 == id))
        .await;
    t.check(cx, "packs-delete", gone && ok, "the pack was deleted again")
        .await;
}

pub fn start(handle: WindowHandle<Workspace>, dir: PathBuf, cx: &mut gpui::App) {
    let _ = std::fs::create_dir_all(&dir);
    cx.spawn(async move |cx| {
        let mut t = Tour {
            dir,
            handle,
            rows: vec![],
            n: 0,
            t0: Instant::now(),
        };
        run(&mut t, cx).await;
        t.write();
        let pass = t.rows.iter().filter(|r| r["ok"] == true).count();
        eprintln!(
            "tour: {pass} of {} steps passed; report in {}",
            t.rows.len(),
            t.dir.display()
        );
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// `NAFS_DESKTOP_TOUR_ONLY=learn,code` runs only those sections (chat, learn, knowledge, code, rooms, speed, status).
fn want(section: &str) -> bool {
    std::env::var("NAFS_DESKTOP_TOUR_ONLY")
        .map_or(true, |v| v.split(',').any(|x| x.trim() == section))
}

async fn run(t: &mut Tour, cx: &mut AsyncApp) {
    Tour::sleep(cx, 1500).await;
    let ready = t
        .until(cx, 60, |ws, _, _| ws.tour_health() == Some(true))
        .await;
    t.check(
        cx,
        "start",
        ready,
        if ready {
            "the window opened and the gateway answered its health check"
        } else {
            "the gateway was not ready in 60 s"
        },
    )
    .await;
    if cfg!(target_os = "macos") {
        let icon = crate::DOCK_ICON.load(std::sync::atomic::Ordering::Relaxed);
        t.check(
            cx,
            "dock-icon",
            icon,
            if icon {
                "the Dock shows the Nafs-Aql icon (512 px image set on the application)"
            } else {
                "the Dock icon was not set"
            },
        )
        .await;
    }

    // ---- Chat ----
    if want("chat") {
        t.go(cx, Page::Chat);
        t.chat(cx, |c, w, cx| c.new_chat(w, cx));
        t.check(
            cx,
            "chat-welcome",
            true,
            "a new chat shows the welcome screen",
        )
        .await;

        t.chat(cx, |c, _, cx| c.tour_type("/", cx));
        t.check(
            cx,
            "chat-slash-commands",
            true,
            "typing / lists the commands",
        )
        .await;
        t.chat(cx, |c, _, cx| c.tour_type("", cx));

        let (done, a, s) = t
            .ask(
                cx,
                "/quick What is 7 times 8? Answer in one short sentence.",
                300,
            )
            .await;
        t.check(
            cx,
            "chat-quick-answer",
            done && has(&a, &["56"]),
            format!("{s:.1} s: {}", short(&a)),
        )
        .await;

        // Queue: the second question waits for the first answer.
        t.chat(cx, |c, w, cx| {
            c.tour_send("Name the capital of France in one word.", w, cx)
        });
        Tour::sleep(cx, 200).await;
        t.chat(cx, |c, w, cx| {
            c.tour_send("And the capital of Japan? One word.", w, cx)
        });
        let queued = t.chat(cx, |c, _, _| c.tour_queued()).unwrap_or(0);
        t.check(
            cx,
            "chat-queue-waiting",
            queued == 1,
            format!("{queued} question waiting while the first is answered"),
        )
        .await;
        let done = t
            .until(cx, 400, |ws, _, cx| !ws.chat.read(cx).tour_busy())
            .await;
        let (a1, a2) = t
            .chat(cx, |c, _, _| (c.tour_answer(1), c.tour_answer(0)))
            .unwrap_or_default();
        t.check(
            cx,
            "chat-queue-sent-in-order",
            done && has(&a1, &["paris"]) && has(&a2, &["tokyo"]),
            format!("{} / {}", short(&a1), short(&a2)),
        )
        .await;

        // A check: the reply is held to an expected answer.
        t.chat(cx, |c, _, cx| c.tour_check("391", cx));
        t.check(
            cx,
            "chat-add-a-check",
            true,
            "the check panel holds the expected answer 391",
        )
        .await;
        let (done, a, s) = t
            .ask(cx, "What is 17 times 23? Reply with the number only.", 600)
            .await;
        let passed = t
            .chat(cx, |c, _, _| c.tour_assurance())
            .flatten()
            .as_deref()
            == Some("verified");
        t.check(
            cx,
            "chat-checked-answer",
            done && has(&a, &["391"]) && passed,
            format!(
                "{s:.1} s: {} · marked {}",
                short(&a),
                if passed { "Checked" } else { "not checked" }
            ),
        )
        .await;

        // A file beside one question.
        t.chat(cx, |c, _, cx| {
            c.tour_attach(
            "meeting.txt",
            "Project sync: the meeting is on Thursday at 3 pm in room 4B. Bring the budget sheet.",
            cx,
        )
        });
        t.check(
            cx,
            "chat-attach-file",
            true,
            "meeting.txt is attached to the next question",
        )
        .await;
        let (done, a, s) = t
            .ask(
                cx,
                "/quick When and where is the meeting? One sentence.",
                300,
            )
            .await;
        t.check(
            cx,
            "chat-answer-from-file",
            done && has(&a, &["4b"]),
            format!("{s:.1} s: {}", short(&a)),
        )
        .await;

        // The thorough model.
        let (done, a, s) = t
            .ask(
                cx,
                "/thorough Is 221 a prime number? Answer yes or no and give its factors if any.",
                1200,
            )
            .await;
        t.check(
            cx,
            "chat-thorough-answer",
            done && has(&a, &["13"]) && has(&a, &["17"]),
            format!("{s:.1} s: {}", short(&a)),
        )
        .await;
        t.chat(cx, |c, _, cx| c.tour_set_mode(Mode::Auto, cx));

        // Search inside messages.
        t.chat(cx, |c, _, cx| c.tour_search("capital of Japan", cx));
        let found = t
            .until(cx, 10, |ws, _, cx| {
                ws.chat.read(cx).tour_hits().is_some_and(|n| n >= 1)
            })
            .await;
        let hits = t.chat(cx, |c, _, _| c.tour_hits()).flatten().unwrap_or(0);
        t.check(
            cx,
            "chat-search-messages",
            found,
            format!("{hits} chats found for a phrase inside a message"),
        )
        .await;
        t.chat(cx, |c, _, cx| c.tour_search("", cx));

        // Palette.
        let n = t
            .with(cx, |ws, w, cx| ws.tour_palette("learn", w, cx))
            .unwrap_or(0);
        t.check(
            cx,
            "palette",
            n > 0,
            format!("the palette lists {n} entries"),
        )
        .await;
        t.with(cx, |ws, w, cx| ws.tour_palette_close(w, cx));
    }
    // ---- Learn ----
    if want("learn") {
        t.go(cx, Page::Learn);
        let ok = t
            .until(cx, 30, |ws, _, cx| {
                ws.tour_learn()
                    .is_some_and(|l| l.read(cx).tour_course_lessons() >= 75)
            })
            .await;
        let n = t
            .page(cx, |ws| ws.tour_learn(), |l, _, _| l.tour_course_lessons())
            .unwrap_or(0);
        t.check(
            cx,
            "learn-course-map",
            ok,
            format!("{n} lessons on the map"),
        )
        .await;

        t.page(cx, |ws| ws.tour_learn(), |l, w, cx| l.open("n6", w, cx));
        let ok = t
            .until(cx, 30, |ws, _, cx| {
                ws.tour_learn()
                    .is_some_and(|l| l.read(cx).tour_lesson_id().as_deref() == Some("n6"))
            })
            .await;
        t.check(
            cx,
            "learn-lesson-duo",
            ok,
            "lesson n6 (KV cache, prefix cache and shadow prefill) opened",
        )
        .await;
        let figs = t
            .page(cx, |ws| ws.tour_learn(), |l, _, _| l.tour_figures())
            .unwrap_or_default();
        if let Some((fid, _)) = figs.iter().find(|(_, scene)| *scene).cloned() {
            t.page(
                cx,
                |ws| ws.tour_learn(),
                |l, _, cx| l.tour_scroll_to(&fid, cx),
            );
            Tour::sleep(cx, 600).await;
            t.page(
                cx,
                |ws| ws.tour_learn(),
                |l, _, cx| l.tour_scroll_to(&fid, cx),
            );
            t.check(cx, "learn-scene", true, format!("scene {fid} on screen"))
                .await;
            let (from, to) = t
                .page(
                    cx,
                    |ws| ws.tour_learn(),
                    |l, _, cx| l.tour_glide(&fid, 99, cx),
                )
                .flatten()
                .unwrap_or((0.0, 0.0));
            // Sample the position as the frames are drawn: a glide shows positions between the two ends.
            let mut seen: Vec<f64> = vec![];
            let t_glide = Instant::now();
            let mut draws: Vec<f64> = Vec::new();
            while t_glide.elapsed() < Duration::from_millis(1200) {
                if let Some((x, _)) = t
                    .page(cx, |ws| ws.tour_learn(), |l, _, _| l.tour_scene_t(&fid))
                    .flatten()
                    && seen.last() != Some(&x)
                {
                    seen.push(x);
                }
                draws.push(t.frame(cx).as_secs_f64() * 1000.0);
                Tour::sleep(cx, 30).await;
            }
            let between: Vec<f64> = seen
                .iter()
                .copied()
                .filter(|x| *x > from + 1.0 && *x < to - 1.0)
                .collect();
            let gliding = !between.is_empty();
            t.check(
                cx,
                "learn-scene-glide",
                gliding,
                format!(
                    "a click on the last step moves {from:.0} → {to:.0} ms over frames at {:?}",
                    seen.iter().map(|x| x.round()).collect::<Vec<_>>()
                ),
            )
            .await;
            // One frame budget at 60 Hz is 16.7 ms; the draw is the whole lesson page, not just the figure.
            draws.sort_by(f64::total_cmp);
            let q = |p: f64| {
                draws
                    .get(((draws.len() as f64 - 1.0) * p).round() as usize)
                    .copied()
                    .unwrap_or(f64::NAN)
            };
            let (med, p95) = (q(0.5), q(0.95));
            t.check(
                cx,
                "learn-frame-time",
                p95 <= 16.7,
                format!(
                    "{} frames drawn while the scene moved: median {med:.1} ms, 95th percentile {p95:.1} ms ({} build)",
                    draws.len(),
                    if cfg!(debug_assertions) { "debug" } else { "release" }
                ),
            )
            .await;
            Tour::sleep(cx, 1500).await;
            let end = t
                .page(cx, |ws| ws.tour_learn(), |l, _, _| l.tour_scene_t(&fid))
                .flatten();
            let ok = end.is_some_and(|(x, c)| (x - to).abs() < 1.0 && c.is_some());
            t.check(
                cx,
                "learn-scene-end",
                ok,
                format!(
                    "it ends at {:?} with the last caption (step {:?})",
                    end.map(|e| e.0.round()),
                    end.and_then(|e| e.1)
                ),
            )
            .await;
        } else {
            t.check(cx, "learn-scene", false, "lesson n6 has no scene figure")
                .await;
        }

        t.page(cx, |ws| ws.tour_learn(), |l, w, cx| l.open("a1", w, cx));
        let ok = t
            .until(cx, 30, |ws, _, cx| {
                ws.tour_learn()
                    .is_some_and(|l| l.read(cx).tour_lesson_id().as_deref() == Some("a1"))
            })
            .await;
        let figs = t
            .page(cx, |ws| ws.tour_learn(), |l, _, _| l.tour_figures())
            .unwrap_or_default();
        if let Some((fid, _)) = figs.iter().find(|(_, scene)| !*scene).cloned() {
            t.page(
                cx,
                |ws| ws.tour_learn(),
                |l, _, cx| l.tour_scroll_to(&fid, cx),
            );
            Tour::sleep(cx, 600).await;
            t.page(
                cx,
                |ws| ws.tour_learn(),
                |l, _, cx| l.tour_scroll_to(&fid, cx),
            );
            let loaded = t
                .until(cx, 20, |ws, _, cx| {
                    ws.tour_learn()
                        .is_some_and(|l| l.read(cx).tour_images() > 0)
                })
                .await;
            Tour::sleep(cx, 800).await;
            t.check(
                cx,
                "learn-frames",
                ok && loaded,
                format!("lesson a1: figure {fid}, its frames decoded"),
            )
            .await;
        } else {
            t.check(cx, "learn-frames", false, "lesson a1 has no frames figure")
                .await;
        }

        let ans = t
            .page(
                cx,
                |ws| ws.tour_learn(),
                |l, _, _| l.tour_exercise_answer(0),
            )
            .unwrap_or(Value::Null);
        let wrong = t
            .page(
                cx,
                |ws| ws.tour_learn(),
                |l, w, cx| l.tour_answer_exercise(0, "zzz", w, cx),
            )
            .flatten();
        let right = t
            .page(
                cx,
                |ws| ws.tour_learn(),
                |l, w, cx| l.tour_answer_exercise(0, &typed(&ans), w, cx),
            )
            .flatten();
        t.page(
            cx,
            |ws| ws.tour_learn(),
            |l, _, cx| l.tour_scroll_by(100_000., cx),
        );
        Tour::sleep(cx, 300).await;
        t.page(
            cx,
            |ws| ws.tour_learn(),
            |l, _, cx| l.tour_scroll_by(-900., cx),
        );
        t.check(
            cx,
            "learn-exercise",
            wrong == Some(false) && right == Some(true),
            format!(
                "a wrong answer is refused ({wrong:?}), “{}” is accepted ({right:?})",
                typed(&ans)
            ),
        )
        .await;
        let done = t
            .page(
                cx,
                |ws| ws.tour_learn(),
                |l, _, cx| l.tour_pick_right(0, cx),
            )
            .flatten();
        t.page(
            cx,
            |ws| ws.tour_learn(),
            |l, _, cx| l.tour_scroll_by(100_000., cx),
        );
        t.check(
            cx,
            "learn-quiz",
            done == Some(true),
            "the right option of question 1 marks the lesson done",
        )
        .await;

        // The takeaways box sits right after the last figure: look at it, wrapped to the page width.
        t.page(
            cx,
            |ws| ws.tour_learn(),
            |l, _, cx| {
                if let Some((fid, _)) = l.tour_figures().last().cloned() {
                    l.tour_scroll_to(&fid, cx);
                    l.tour_scroll_by(330., cx);
                }
            },
        );
        t.check(
            cx,
            "learn-layout",
            true,
            "the takeaways box and the text around the last figure, wrapped inside their boxes",
        )
        .await;

        t.with(cx, |ws, w, cx| ws.tour_toggle_theme(w, cx));
        t.page(cx, |ws| ws.tour_learn(), |l, _, cx| l.open_map(cx));
        t.check(cx, "learn-dark", true, "the course map in the other theme")
            .await;
        t.with(cx, |ws, w, cx| ws.tour_toggle_theme(w, cx));
    }
    // ---- Knowledge, Files ----
    if want("knowledge") {
        t.go(cx, Page::Knowledge);
        let ok = t
            .until(cx, 20, |ws, _, cx| {
                ws.tour_knowledge()
                    .is_some_and(|k| !k.read(cx).tour_bases().is_empty())
            })
            .await;
        let bases = t
            .page(cx, |ws| ws.tour_knowledge(), |k, _, _| k.tour_bases())
            .unwrap_or_default();
        if let Some((id, _)) = bases
            .iter()
            .find(|b| b.1.to_lowercase().contains("nafs"))
            .or(bases.first())
            .cloned()
        {
            t.page(
                cx,
                |ws| ws.tour_knowledge(),
                |k, _, cx| k.tour_select(&id, cx),
            );
            t.until(cx, 20, |ws, _, cx| {
                ws.tour_knowledge()
                    .is_some_and(|k| k.read(cx).tour_docs() > 0)
            })
            .await;
        }
        let docs = t
            .page(cx, |ws| ws.tour_knowledge(), |k, _, _| k.tour_docs())
            .unwrap_or(0);
        t.check(
            cx,
            "knowledge",
            ok && docs > 0,
            format!(
                "{} knowledge packs; the one opened lists {docs} documents",
                bases.len()
            ),
        )
        .await;

        // Knowledge packs (Phase 48): look at a web page, add it, study it, search and ask within it.
        packs(t, cx).await;

        t.go(cx, Page::Files);
        let ok = t
            .until(cx, 20, |ws, _, cx| {
                ws.tour_files()
                    .is_some_and(|f| !f.read(cx).tour_items().is_empty())
            })
            .await;
        let items = t
            .page(cx, |ws| ws.tour_files(), |f, _, _| f.tour_items())
            .unwrap_or_default();
        t.check(
            cx,
            "files-memory",
            ok,
            format!("nafs://memory lists {} entries", items.len()),
        )
        .await;
        t.page(
            cx,
            |ws| ws.tour_files(),
            |f, _, cx| f.tour_search("model", cx),
        );
        let ok = t
            .until(cx, 30, |ws, _, cx| {
                ws.tour_files().is_some_and(|f| f.read(cx).tour_hits() > 0)
            })
            .await;
        let n = t
            .page(cx, |ws| ws.tour_files(), |f, _, _| f.tour_hits())
            .unwrap_or(0);
        t.check(
            cx,
            "files-search",
            ok,
            format!("a search across documents, memories and skills found {n}"),
        )
        .await;
    }
    // ---- Code harness ----
    if want("code") {
        t.go(cx, Page::Code);
        Tour::sleep(cx, 400).await;
        t.page(
            cx,
            |ws| ws.tour_code(),
            |c, _, cx| {
                c.tour_start(
                    "Write a Python function add(a, b) that returns the sum of a and b.",
                    "assert add(2, 3) == 5\nassert add(-1, 1) == 0",
                    cx,
                )
            },
        );
        let started = t
            .until(cx, 30, |ws, _, cx| {
                ws.tour_code()
                    .is_some_and(|c| c.read(cx).tour_run().is_some())
            })
            .await;
        t.check(
            cx,
            "code-run-started",
            started,
            "a harness run started with two tests",
        )
        .await;
        let tc = Instant::now();
        t.until(cx, 1200, |ws, _, cx| {
            ws.tour_code()
                .and_then(|c| c.read(cx).tour_run())
                .is_some_and(|r| {
                    !matches!(
                        r["status"].as_str(),
                        Some("running") | Some("queued") | Some("starting")
                    )
                })
        })
        .await;
        let run = t
            .page(cx, |ws| ws.tour_code(), |c, _, _| c.tour_run())
            .flatten()
            .unwrap_or(Value::Null);
        let status = run["status"].as_str().unwrap_or("?").to_string();
        t.check(
            cx,
            "code-run-passed",
            matches!(status.as_str(), "verified" | "passed"),
            format!("{:.0} s, status {status}", tc.elapsed().as_secs_f64()),
        )
        .await;
    }
    // ---- Rooms ----
    if want("rooms") {
        t.go(cx, Page::Rooms);
        Tour::sleep(cx, 500).await;
        t.page(
            cx,
            |ws| ws.tour_rooms(),
            |r, _, cx| r.tour_create("Desktop tour room", cx),
        );
        let joined = t
            .until(cx, 30, |ws, _, cx| {
                ws.tour_rooms().is_some_and(|r| r.read(cx).tour_joined())
            })
            .await;
        Tour::sleep(cx, 1000).await;
        t.page(
            cx,
            |ws| ws.tour_rooms(),
            |r, _, cx| r.tour_post("Hello room. What is 2 plus 2? One word.", cx),
        );
        let replied = t
            .until(cx, 600, |ws, _, cx| {
                ws.tour_rooms()
                    .is_some_and(|r| r.read(cx).tour_msgs().1 >= 1)
            })
            .await;
        let m = t
            .page(cx, |ws| ws.tour_rooms(), |r, _, _| r.tour_msgs())
            .unwrap_or_default();
        t.check(
            cx,
            "rooms-live",
            joined && replied,
            format!(
                "joined over the WebSocket; {} messages, {} from the assistant",
                m.0, m.1
            ),
        )
        .await;
        t.page(cx, |ws| ws.tour_rooms(), |r, _, cx| r.tour_delete(cx));
        Tour::sleep(cx, 800).await;
    }
    // ---- Status, Settings ----
    // ---- Speed and Decide (Phase 49) ----
    if want("speed") {
        t.go(cx, Page::Speed);
        let report = |ws: &Workspace, cx: &gpui::App| {
            ws.tour_speed()
                .map(|s| s.read(cx).tour_view())
                .unwrap_or_default()
        };
        let all = |v: &Value, f: &dyn Fn(&Value) -> bool| {
            v["models"]
                .as_array()
                .is_some_and(|m| !m.is_empty() && m.iter().all(f))
        };
        let ok = t
            .until(cx, 20, |ws, _, cx| {
                all(&report(ws, cx), &|m| {
                    m["ok"] == true && m["cpu"].is_string()
                })
            })
            .await;
        let v = t.with(cx, |ws, _, cx| report(ws, cx)).unwrap_or_default();
        let m = &v["models"][0];
        t.check(
            cx,
            "speed-this-computer",
            ok,
            format!(
                "{}: {}",
                m["cpu"].as_str().unwrap_or("no report"),
                m["kernels"].as_str().unwrap_or("")
            ),
        )
        .await;
        t.page(cx, |ws| ws.tour_speed(), |s, _, cx| s.calibrate(cx));
        let started = t
            .until(cx, 20, |ws, _, cx| {
                let v = report(ws, cx);
                v["calibration"]["running"] == true || all(&v, &|m| m["calibrated"] == true)
            })
            .await;
        let ended = t
            .until(cx, 1800, |ws, _, cx| {
                let v = report(ws, cx);
                v["calibration"]["running"] == false && all(&v, &|m| m["calibrated"] == true)
            })
            .await;
        t.check(
            cx,
            "speed-calibrated",
            started && ended,
            "both models were timed, and the page shows before and after",
        )
        .await;
        t.go(cx, Page::Decide);
        t.page(
            cx,
            |ws| ws.tour_decide(),
            |d, _, cx| {
                d.tour_ask(
                    "The parcel came two weeks late and nobody answered my emails. I want my money back.",
                    &[
                        ("Is the writer unhappy?", ""),
                        ("What is it about?", "a late parcel, a recipe, praise"),
                    ],
                    cx,
                )
            },
        );
        let done = t
            .until(cx, 120, |ws, _, cx| {
                ws.tour_decide()
                    .is_some_and(|d| d.read(cx).tour_results().is_some())
            })
            .await;
        let r = t
            .page(cx, |ws| ws.tour_decide(), |d, _, _| d.tour_results())
            .flatten()
            .unwrap_or_default();
        let (a, b) = (
            r[0]["answer"].as_str().unwrap_or(""),
            r[1]["answer"].as_str().unwrap_or(""),
        );
        t.check(
            cx,
            "decide",
            done && a == "Yes" && b == "a late parcel",
            format!("unhappy: {a}; about: {b}"),
        )
        .await;
    }

    if want("status") {
        t.go(cx, Page::Status);
        Tour::sleep(cx, 2500).await;
        t.check(cx, "status", true, "the service status page").await;
        t.go(cx, Page::Settings);
        t.check(
            cx,
            "settings",
            true,
            "settings, with the keyboard list and the waiting options",
        )
        .await;
        // Models (Phase 46): the suggested lists, a search of Hugging Face, and one small download that is
        // checked against Hugging Face's checksum, shown with its progress, chosen for a role, then removed.
        let ready = t
            .until(cx, 20, |ws, _, cx| {
                ws.tour_settings()
                    .map(|s| s.read(cx).tour_models().read(cx).tour_catalog().3)
                    .unwrap_or(false)
            })
            .await;
        let cat = t
            .page(
                cx,
                |ws| ws.tour_settings(),
                |s, _, cx| {
                    s.tour_scroll(760.0, cx);
                    s.tour_models().read(cx).tour_catalog()
                },
            )
            .unwrap_or_default();
        t.check(
            cx,
            "models-catalog",
            ready && cat.0 >= 4 && cat.1 >= 4 && cat.2 == 3,
            format!(
                "Settings lists {} models for the quick model and {} for the reasoning model, one default each",
                cat.0, cat.1
            ),
        )
        .await;
        t.page(
            cx,
            |ws| ws.tour_settings(),
            |s, _, cx| {
                s.tour_models()
                    .update(cx, |m, cx| m.tour_search("qwen3 gguf", cx))
            },
        );
        let found = t
            .until(cx, 40, |ws, _, cx| {
                ws.tour_settings()
                    .map(|s| {
                        let f = s.read(cx).tour_models().read(cx).tour_found();
                        f.0 > 0 && !f.1
                    })
                    .unwrap_or(false)
            })
            .await;
        t.check(
            cx,
            "models-search",
            found,
            "a Hugging Face search lists models a processor can run, with each engine's verdict",
        )
        .await;
        t.page(
            cx,
            |ws| ws.tour_settings(),
            |s, _, cx| s.tour_models().update(cx, |m, cx| m.tour_updates(cx)),
        );
        let checked = t
            .until(cx, 90, |ws, _, cx| {
                ws.tour_settings().is_some_and(|s| {
                    let c = s.read(cx).tour_models().read(cx).tour_checked();
                    c.0 > 0 && !c.1
                })
            })
            .await;
        t.check(
            cx,
            "models-updates",
            checked,
            "each model on this computer was compared with the file Hugging Face lists now",
        )
        .await;
        const TEST_FILE: &str = "Qwen3-0.6B-Q8_0.gguf";
        t.page(
            cx,
            |ws| ws.tour_settings(),
            |s, _, cx| {
                s.tour_models().update(cx, |m, cx| {
                    m.tour_download("unsloth/Qwen3-0.6B-GGUF", TEST_FILE, cx)
                })
            },
        );
        Tour::sleep(cx, 6000).await;
        let mid = t
            .page(
                cx,
                |ws| ws.tour_settings(),
                |s, _, cx| s.tour_models().read(cx).tour_job(),
            )
            .unwrap_or_default();
        t.check(
            cx,
            "models-progress",
            mid.0 == "downloading" || mid.0 == "verifying" || mid.0 == "done",
            format!("the download shows its progress ({} at {} %)", mid.0, mid.1),
        )
        .await;
        let done = t
            .until(cx, 900, |ws, _, cx| {
                ws.tour_settings()
                    .map(|s| {
                        let m = s.read(cx).tour_models();
                        let m = m.read(cx);
                        m.tour_job().0 == "done" && m.tour_has_file(TEST_FILE)
                    })
                    .unwrap_or(false)
            })
            .await;
        t.check(
            cx,
            "models-download",
            done,
            "the file was downloaded, matched Hugging Face's SHA-256 and its GGUF header was read",
        )
        .await;
        // Clean up what the tour made: nothing chose it, so the file can be removed.
        let rm = t
            .http_delete(cx, &format!("/v1/models/files/{TEST_FILE}"))
            .await;
        t.page(
            cx,
            |ws| ws.tour_settings(),
            |s, _, cx| s.tour_models().update(cx, |m, cx| m.tour_reload(cx)),
        );
        Tour::sleep(cx, 800).await;
        t.check(cx, "models-remove", rm, "the test file was removed again")
            .await;
        t.go(cx, Page::Chat);
    }
}
