//! Learn (Phase 43): the course from the gateway (`/v1/learn/*`, schema `nafs-learn/1`,
//! docs/spec/learn_schema.md), drawn natively: a course map, a lesson reader, figure players for
//! captured frames and declarative scenes, exercises, a quiz and progress shared with the Web page.

pub mod check;
pub mod scene;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, DefaultImageDecoder, Entity, FontWeight, Image, ImageDecodeLimits,
    ImageDecoder, ImageFormat, ImageSource, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit,
    Pixels, ScrollHandle, SharedString, Window, canvas, div, img, point, prelude::*, px,
};
use serde_json::{Map, Value, json};

use crate::input::{InputEvent, TextInput};
use crate::markdown::{self, LinkFn};
use crate::net::{self, Method};
use crate::theme::{Theme, alpha, theme};
use crate::ui::{self, Kind, button, card, chip, icon};
use scene::Scene;

const XFADE_MS: f64 = 300.0;
const VARIANT_MS: f64 = 500.0;

#[derive(Clone, PartialEq)]
enum View {
    Map,
    Lesson(String),
}

/// Where a figure is on screen, written by its canvas each frame (fraction visible, and width).
#[derive(Default)]
struct Seen {
    visible: Cell<f32>,
    /// Where the figure was last drawn (window y), for scrolling to it.
    top: Cell<f32>,
}

struct FrameFig {
    def: Value,
    variant: usize,
    i: usize,
    /// (variant, frame) shown before the last change, and when it changed: the cross-fade.
    prev: Option<(usize, usize, Instant)>,
    playing: bool,
    since: Instant,
    seen: Rc<Seen>,
    auto_done: bool,
    /// Paused because it left the screen: plays again when it is back (the Web's `wantPlay`).
    parked: bool,
    scrub: Rc<Cell<Bounds<Pixels>>>,
}

struct SceneFig {
    scene: Scene,
    t: f64,
    playing: bool,
    last: Instant,
    values: Vec<String>,
    /// Variant key before the last control change, and when it changed.
    from_key: Option<(String, Instant)>,
    seen: Rc<Seen>,
    auto_done: bool,
    parked: bool,
    scrub: Rc<Cell<Bounds<Pixels>>>,
    /// A chip or ‹ › moving the timeline: (from, to, start, duration ms), Smiley's `goStep` tween.
    seek: Option<(f64, f64, Instant, f64)>,
}

enum Fig {
    Frames(FrameFig),
    Scene(SceneFig),
}

#[derive(Default, Clone)]
struct ExState {
    tried: Option<bool>,
    hint: bool,
    solution: bool,
}

pub struct LearnPage {
    course: Option<Value>,
    glossary: Map<String, Value>,
    progress: Map<String, Value>,
    error: Option<String>,
    view: View,
    lesson: Option<Value>,
    lesson_error: Option<String>,
    figs: HashMap<String, Fig>,
    /// When a pending timer will render the page again (a frame figure's next picture).
    wake: Option<Instant>,
    /// Figure frames, decoded once off the main thread and painted as they are (`ImageSource::Render`).
    images: HashMap<String, ImageSource>,
    ex_inputs: Vec<Entity<TextInput>>,
    ex: Vec<ExState>,
    popover: Option<String>,
    filter: Entity<TextInput>,
    query: String,
    path: Option<String>,
    scroll: ScrollHandle,
    col_w: Rc<Cell<f32>>,
}

/// `[[key|words]]`, `[[lesson:id|words]]` → links the renderer can route; `$$x$$` → `$x$`.
pub fn prepare_md(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(a) = rest.find("[[") {
        out.push_str(&rest[..a]);
        let after = &rest[a + 2..];
        match after.find("]]") {
            Some(b) => {
                let inner = &after[..b];
                let (target, words) = inner.split_once('|').unwrap_or((inner, inner));
                let url = match target.strip_prefix("lesson:") {
                    Some(id) => format!("lesson:{id}"),
                    None => format!("term:{target}"),
                };
                out.push_str(&format!("[{words}]({url})"));
                rest = &after[b + 2..];
            }
            None => {
                out.push_str("[[");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    // Display maths becomes an inline span on its own line (no TeX engine here: spec §3).
    let mut m = String::with_capacity(out.len());
    let mut parts = out.split("$$");
    if let Some(first) = parts.next() {
        m.push_str(first);
    }
    for (i, p) in parts.enumerate() {
        if i % 2 == 0 {
            m.push_str("\n\n$");
            m.push_str(p.trim());
            m.push_str("$\n\n");
        } else {
            m.push_str(p);
        }
    }
    m
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn now_rfc3339() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

impl LearnPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| TextInput::new(cx, "Find a lesson").single_line());
        cx.subscribe_in(&filter, window, |this, f, e: &InputEvent, _w, cx| {
            if matches!(e, InputEvent::Changed) {
                this.query = f.read(cx).text().to_string();
                cx.notify();
            }
        })
        .detach();
        let mut me = LearnPage {
            course: None,
            glossary: Map::new(),
            progress: Map::new(),
            error: None,
            view: View::Map,
            lesson: None,
            lesson_error: None,
            figs: HashMap::new(),
            wake: None,
            images: HashMap::new(),
            ex_inputs: vec![],
            ex: vec![],
            popover: None,
            filter,
            query: String::new(),
            path: None,
            scroll: ScrollHandle::new(),
            col_w: Rc::new(Cell::new(720.0)),
        };
        me.reload(cx);
        me
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let (c, g, p) = (
            net::get(cx, "/v1/learn/course"),
            net::get(cx, "/v1/learn/glossary"),
            net::get(cx, "/v1/learn/progress"),
        );
        cx.spawn(async move |this, cx| {
            let (c, g, p) = (c.await, g.await, p.await);
            let _ = this.update(cx, |this, cx| {
                match c {
                    Ok(v) => {
                        this.course = Some(v);
                        this.error = None;
                    }
                    Err(e) => this.error = Some(e.to_string()),
                }
                if let Ok(g) = g {
                    this.glossary = g["terms"].as_object().cloned().unwrap_or_default();
                }
                if let Ok(Value::Object(p)) = p {
                    this.progress = p;
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ---------------- course order and progress ----------------

    fn order(&self) -> Vec<String> {
        self.course
            .as_ref()
            .map(|c| {
                c["tracks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .flat_map(|t| t["lessons"].as_array().cloned().unwrap_or_default())
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    }
    fn info(&self, id: &str) -> Value {
        self.course
            .as_ref()
            .map(|c| c["index"][id].clone())
            .unwrap_or(Value::Null)
    }
    fn title_of(&self, id: &str) -> String {
        self.info(id)["title"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| id.to_uppercase())
    }
    fn track(&self, tid: &str) -> Value {
        self.course
            .as_ref()
            .and_then(|c| {
                c["tracks"]
                    .as_array()
                    .and_then(|a| a.iter().find(|t| t["id"] == tid).cloned())
            })
            .unwrap_or(Value::Null)
    }
    fn prog(&self, id: &str) -> Value {
        self.progress.get(id).cloned().unwrap_or_else(|| json!({}))
    }
    fn save_prog(&mut self, id: &str, mut p: Value, cx: &mut Context<Self>) {
        p["updated_at"] = json!(now_rfc3339());
        self.progress.insert(id.to_string(), p.clone());
        let f = net::call(
            cx,
            Method::Put,
            &format!("/v1/learn/progress/{}", net::enc(id)),
            Some(p),
        );
        cx.spawn(async move |_, cx| {
            if let Err(e) = f.await {
                cx.update(|cx| ui::toast_err(cx, format!("Progress was not saved: {e}")));
            }
        })
        .detach();
        cx.notify();
    }
    fn mark(&mut self, id: &str, key: &str, val: Value, cx: &mut Context<Self>) {
        let mut p = self.prog(id);
        if p[key] == val {
            return;
        }
        p[key] = val;
        self.save_prog(id, p, cx);
    }

    // ---------------- navigation ----------------

    pub fn open_map(&mut self, cx: &mut Context<Self>) {
        self.view = View::Map;
        self.popover = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    pub fn open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.view = View::Lesson(id.to_string());
        self.lesson = None;
        self.lesson_error = None;
        self.figs.clear();
        self.popover = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        let f = net::get(cx, &format!("/v1/learn/lessons/{}", net::enc(id)));
        let want = id.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let r = f.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.view != View::Lesson(want.clone()) {
                    return;
                }
                match r {
                    Ok(l) => this.set_lesson(l, window, cx),
                    Err(e) => this.lesson_error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        self.mark(id, "seen", json!(true), cx);
        cx.notify();
    }

    fn set_lesson(&mut self, l: Value, window: &mut Window, cx: &mut Context<Self>) {
        let reduced = cx.reduce_motion();
        for f in l["anims"].as_array().into_iter().flatten() {
            let id = s(&f["id"]);
            let fig = if f["kind"] == "scene" {
                let sc = Scene::from_json(f);
                let values = sc.controls.iter().map(|c| c.value.clone()).collect();
                let t = if reduced { sc.total() } else { 0.0 };
                Fig::Scene(SceneFig {
                    scene: sc,
                    t,
                    playing: false,
                    last: Instant::now(),
                    values,
                    from_key: None,
                    seen: Rc::default(),
                    auto_done: reduced,
                    parked: false,
                    scrub: Rc::new(Cell::new(Bounds::default())),
                    seek: None,
                })
            } else {
                let n = f["frames"].as_array().map_or(0, |a| a.len());
                let i = if reduced { n.saturating_sub(1) } else { 0 };
                let auto_done = reduced || f["mode"] != "time";
                Fig::Frames(FrameFig {
                    def: f.clone(),
                    variant: 0,
                    i,
                    prev: None,
                    playing: false,
                    since: Instant::now(),
                    seen: Rc::default(),
                    auto_done,
                    parked: false,
                    scrub: Rc::new(Cell::new(Bounds::default())),
                })
            };
            self.figs.insert(id, fig);
        }
        // Exercises: one input each.
        let n_ex = l["exercises"].as_array().map_or(0, |a| a.len());
        self.ex = vec![ExState::default(); n_ex];
        self.ex_inputs = (0..n_ex)
            .map(|k| {
                let e = cx.new(|cx| TextInput::new(cx, "Your answer").single_line());
                cx.subscribe_in(&e, window, move |this, _, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::Submit) {
                        this.check_ex(k, window, cx);
                    }
                })
                .detach();
                e
            })
            .collect();
        let id = s(&l["id"]);
        if let Some(solved) = self.prog(&id)["ex"].as_object() {
            for (k, v) in solved {
                if let (Ok(k), true) = (k.parse::<usize>(), v.as_bool() == Some(true))
                    && let Some(e) = self.ex.get_mut(k)
                {
                    e.tried = Some(true);
                }
            }
        }
        // Captured frames: fetch every picture of the lesson once.
        let srcs: Vec<String> = l["anims"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|f| f["kind"] != "scene")
            .flat_map(|f| {
                let mut v: Vec<String> = f["frames"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|x| s(&x["src"]))
                    .collect();
                for o in f["variants"]["options"].as_array().into_iter().flatten() {
                    v.extend(
                        o["frames"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|x| s(&x["src"])),
                    );
                }
                v
            })
            .filter(|s| !s.is_empty() && !self.images.contains_key(s))
            .collect();
        for src in srcs {
            let f = net::get_bytes(cx, &format!("/learn/figures/{src}"));
            cx.spawn(async move |this, cx| {
                if let Ok(bytes) = f.await {
                    let fmt = if src.ends_with(".png") {
                        ImageFormat::PNG
                    } else if src.ends_with(".svg") {
                        ImageFormat::SVG
                    } else {
                        ImageFormat::WEBP
                    };
                    // Decode now, in the background: a frame then paints at once when its turn comes,
                    // instead of waiting on the asset loader mid-animation.
                    let im = if fmt == ImageFormat::SVG {
                        Some(ImageSource::Image(Arc::new(Image::from_bytes(fmt, bytes))))
                    } else {
                        cx.background_executor()
                            .spawn(async move {
                                DefaultImageDecoder
                                    .decode(&bytes, Some(&fmt), ImageDecodeLimits::default())
                                    .ok()
                                    .flatten()
                                    .map(Arc::new)
                            })
                            .await
                            .map(ImageSource::Render)
                    };
                    let Some(im) = im else { return };
                    let _ = this.update(cx, |this, cx| {
                        this.images.insert(src, im);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        self.lesson = Some(l);
    }

    fn neighbours(&self, id: &str) -> (Option<String>, Option<String>) {
        let o = self.order();
        let i = o.iter().position(|x| x == id);
        (
            i.and_then(|i| i.checked_sub(1))
                .and_then(|j| o.get(j).cloned()),
            i.and_then(|i| o.get(i + 1).cloned()),
        )
    }

    fn link_handler(cx: &mut Context<Self>) -> LinkFn {
        let me = cx.entity().downgrade();
        Rc::new(move |url: &str, window: &mut Window, cx: &mut App| {
            let url = url.to_string();
            if let Some(id) = url.strip_prefix("lesson:") {
                let id = id.to_string();
                let _ = me.update(cx, |this, cx| this.open(&id, window, cx));
            } else if let Some(k) = url.strip_prefix("term:") {
                let k = k.to_string();
                let _ = me.update(cx, |this, cx| {
                    this.popover = Some(k);
                    cx.notify();
                });
            } else if url.starts_with("http://") || url.starts_with("https://") {
                cx.open_url(&url);
            }
        })
    }

    // ---------------- assessment ----------------

    fn check_ex(&mut self, k: usize, _w: &mut Window, cx: &mut Context<Self>) {
        let Some(l) = &self.lesson else { return };
        let id = s(&l["id"]);
        let ans = l["exercises"][k]["answer"].clone();
        let input = self
            .ex_inputs
            .get(k)
            .map(|e| e.read(cx).text().to_string())
            .unwrap_or_default();
        if input.trim().is_empty() {
            return;
        }
        let ok = check::check(&ans, &input);
        if let Some(e) = self.ex.get_mut(k) {
            e.tried = Some(ok);
        }
        if ok {
            let mut p = self.prog(&id);
            if !p["ex"].is_object() {
                p["ex"] = json!({});
            }
            p["ex"][k.to_string()] = json!(true);
            self.save_prog(&id, p, cx);
        }
        cx.notify();
    }

    fn pick(&mut self, q: usize, opt: usize, cx: &mut Context<Self>) {
        let Some(l) = &self.lesson else { return };
        let id = s(&l["id"]);
        let quiz = l["quiz"].as_array().cloned().unwrap_or_default();
        let mut p = self.prog(&id);
        if !p["quiz"].is_object() {
            p["quiz"] = json!({});
        }
        p["quiz"][q.to_string()] = json!(opt);
        let right = |qi: usize, o: &Value| {
            o.as_u64()
                .and_then(|o| quiz.get(qi)?["options"].get(o as usize))
                .is_some_and(|x| x["right"] == true)
        };
        let first_right = q == 0 && right(0, &json!(opt));
        let all_right = (0..quiz.len()).all(|qi| right(qi, &p["quiz"][qi.to_string()]));
        if first_right || all_right {
            p["done"] = json!(true);
        }
        self.save_prog(&id, p, cx);
    }

    // ---------------- animation clock ----------------

    /// Advance every playing figure. Returns whether anything moves this frame (draw the next one), and else how
    /// long until a captured-frame figure changes picture (no redraws while a frame just stays up).
    fn tick(&mut self, reduced: bool) -> (bool, Option<Duration>) {
        let now = Instant::now();
        let mut moving = false;
        let mut wake: Option<Duration> = None;
        for f in self.figs.values_mut() {
            match f {
                Fig::Scene(sf) => {
                    let vis = sf.seen.visible.get();
                    if !sf.auto_done && sf.scene.autoplay && vis >= 0.15 {
                        sf.auto_done = true;
                        sf.playing = true;
                        sf.last = now;
                        if sf.t >= sf.scene.total() {
                            sf.t = 0.0;
                        }
                    }
                    if sf.playing && vis <= 0.0 {
                        sf.playing = false;
                        sf.parked = true;
                    } else if sf.parked && vis >= 0.15 {
                        sf.parked = false;
                        sf.playing = true;
                        sf.last = now;
                    }
                    if let Some((from, to, at, dur)) = sf.seek {
                        let u = now.duration_since(at).as_secs_f64() * 1000.0 / dur.max(1.0);
                        if reduced || u >= 1.0 {
                            sf.t = to;
                            sf.seek = None;
                        } else {
                            sf.t = from + (to - from) * scene::ease(u);
                            moving = true;
                        }
                    }
                    if sf.playing {
                        // At most 100 ms a frame, as on the Web: a late frame slows the picture, it does not skip.
                        let dt = (now.duration_since(sf.last).as_secs_f64() * 1000.0).min(100.0);
                        sf.last = now;
                        sf.t += dt;
                        let total = sf.scene.total();
                        if sf.t >= total {
                            if sf.scene.looped && total > 0.0 {
                                sf.t = 0.0;
                            } else {
                                sf.t = total;
                                sf.playing = false;
                            }
                        }
                        moving |= sf.playing;
                    }
                    if let Some((_, at)) = &sf.from_key {
                        if !reduced && now.duration_since(*at).as_secs_f64() * 1000.0 < VARIANT_MS {
                            moving = true;
                        } else {
                            sf.from_key = None;
                        }
                    }
                }
                Fig::Frames(ff) => {
                    let n = frames_of(&ff.def, ff.variant).len();
                    let vis = ff.seen.visible.get();
                    if !ff.auto_done && vis >= 0.15 && n > 1 {
                        ff.auto_done = true;
                        ff.playing = true;
                        ff.since = now;
                    }
                    if ff.playing && vis <= 0.0 {
                        ff.playing = false;
                        ff.parked = true;
                    } else if ff.parked && vis >= 0.15 {
                        ff.parked = false;
                        ff.playing = true;
                        ff.since = now;
                    }
                    if ff.playing && n > 1 {
                        let frames = frames_of(&ff.def, ff.variant);
                        let dwell = frames
                            .get(ff.i)
                            .and_then(|f| f["ms"].as_f64())
                            .or_else(|| ff.def["ms"].as_f64())
                            .unwrap_or(1600.0);
                        let up = now.duration_since(ff.since).as_secs_f64() * 1000.0;
                        if up < dwell {
                            let left = Duration::from_secs_f64((dwell - up) / 1000.0);
                            wake = Some(wake.map_or(left, |w| w.min(left)));
                        } else {
                            let last = ff.i + 1 >= n;
                            if last && ff.def["loop"] != true {
                                ff.playing = false;
                            } else {
                                let next = if last { 0 } else { ff.i + 1 };
                                ff.prev = if reduced {
                                    None
                                } else {
                                    Some((ff.variant, ff.i, now))
                                };
                                ff.i = next;
                                ff.since = now;
                                wake = Some(Duration::ZERO);
                            }
                        }
                    }
                    if let Some((_, _, at)) = ff.prev {
                        if now.duration_since(at).as_secs_f64() * 1000.0 < XFADE_MS {
                            moving = true;
                        } else {
                            ff.prev = None;
                        }
                    }
                }
            }
        }
        (moving, wake)
    }

    /// Render again after `d` (a frame figure's next picture), unless an earlier wake is already pending.
    fn wake_in(&mut self, d: Duration, cx: &mut Context<Self>) {
        let at = Instant::now() + d;
        if self.wake.is_some_and(|w| w <= at) {
            return;
        }
        self.wake = Some(at);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(d).await;
            let _ = this.update(cx, |this, cx| {
                if this.wake.is_some_and(|w| w <= Instant::now()) {
                    this.wake = None;
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn frames_of(def: &Value, variant: usize) -> Vec<Value> {
    if variant == 0 {
        def["frames"].as_array().cloned().unwrap_or_default()
    } else {
        def["variants"]["options"][variant - 1]["frames"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }
}

/// A zero-height probe that records the column width, so figures can be sized to it.
fn width_probe(cell: Rc<Cell<f32>>) -> impl IntoElement {
    canvas(
        move |b, window, _| {
            let w = f32::from(b.size.width);
            if (cell.get() - w).abs() > 0.5 {
                cell.set(w);
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .w_full()
    .h(px(0.))
}

/// Records how much of the element is inside the visible (clipped) area.
fn visibility_probe(seen: Rc<Seen>) -> impl IntoElement {
    canvas(
        move |b: Bounds<Pixels>, window, _| {
            let mask = window.content_mask().bounds;
            let inter = b.intersect(&mask);
            let area = f32::from(b.size.width) * f32::from(b.size.height);
            let v = if area > 0.0 {
                (f32::from(inter.size.width).max(0.0) * f32::from(inter.size.height).max(0.0))
                    / area
            } else {
                0.0
            };
            let old = seen.visible.get();
            seen.visible.set(v);
            seen.top.set(f32::from(b.origin.y));
            // Crossing the autoplay threshold needs a fresh render to start playing.
            if (old < 0.15) != (v < 0.15) || (old > 0.0) != (v > 0.0) {
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn bounds_probe(cell: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(move |b, _, _| cell.set(b), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

fn scrub_frac(b: Bounds<Pixels>, x: Pixels) -> f64 {
    let w = f32::from(b.size.width);
    if w <= 0.0 {
        0.0
    } else {
        (f32::from(x - b.origin.x) / w).clamp(0.0, 1.0) as f64
    }
}

impl Render for LearnPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let reduced = cx.reduce_motion();
        let (moving, wake) = self.tick(reduced);
        if moving {
            window.request_animation_frame();
        } else if let Some(d) = wake {
            self.wake_in(d, cx);
        }
        let body = match self.view.clone() {
            View::Map => self.render_map(&t, cx).into_any_element(),
            View::Lesson(id) => self.render_lesson(&id, &t, window, cx).into_any_element(),
        };
        div()
            .relative()
            .size_full()
            .bg(t.bg)
            .child(
                div()
                    .id("learn-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div().flex().justify_center().px_8().py_6().child(
                            div()
                                .w_full()
                                .max_w(px(820.))
                                .flex()
                                .flex_col()
                                .gap_5()
                                .child(width_probe(self.col_w.clone()))
                                .child(body),
                        ),
                    ),
            )
            .children(self.render_popover(&t, cx))
    }
}

impl LearnPage {
    fn render_map(&mut self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut col = div().flex().flex_col().gap_5();
        let course = self.course.clone();
        let Some(c) = course else {
            col = col.child(ui::page_header(
                "Learn",
                "How a language model works, and how Nafs-Aql's two models work together.",
                t,
            ));
            return match &self.error {
                Some(e) => col.child(ui::notice(
                    format!("The course could not be loaded. {e}"),
                    true,
                    t,
                )),
                None => col.child(div().text_color(t.muted).child("Loading the course…")),
            };
        };
        let order = self.order();
        let done = order
            .iter()
            .filter(|id| self.prog(id)["done"] == true)
            .count();
        let next = order
            .iter()
            .find(|id| self.prog(id)["seen"] == true && self.prog(id)["done"] != true)
            .or_else(|| order.iter().find(|id| self.prog(id)["done"] != true))
            .cloned();
        let frac = if order.is_empty() {
            0.0
        } else {
            done as f32 / order.len() as f32
        };
        col = col.child(ui::page_header(
            c["title"].as_str().unwrap_or("Learn"),
            c["blurb"].as_str().unwrap_or(""),
            t,
        ));
        // Progress and continue.
        let mut top = card(t).p_4().flex().items_center().gap_4().child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(px(13.))
                        .child(format!("{done} of {} lessons read", order.len())),
                )
                .child(
                    div()
                        .h(px(6.))
                        .w_full()
                        .rounded(px(3.))
                        .bg(t.surface3)
                        .child(
                            div()
                                .h_full()
                                .rounded(px(3.))
                                .bg(t.accent)
                                .w(gpui::relative(frac)),
                        ),
                ),
        );
        if let Some(n) = next {
            let label = format!(
                "{} {}",
                if self.prog(&n)["seen"] == true {
                    "Continue:"
                } else {
                    "Start:"
                },
                self.title_of(&n)
            );
            top = top.child(
                button("learn-continue", label, Kind::Primary, t)
                    .on_click(cx.listener(move |this, _, w, cx| this.open(&n, w, cx))),
            );
        }
        col = col.child(top);
        // Paths and lesson search.
        let paths = c["paths"].as_array().cloned().unwrap_or_default();
        let mut bar = div().flex().flex_wrap().items_center().gap_2().child(
            div()
                .w(px(260.))
                .h(px(32.))
                .px_2()
                .flex()
                .items_center()
                .rounded(px(8.))
                .border_1()
                .border_color(t.border)
                .bg(t.surface)
                .child(icon("search", 14., t.muted))
                .child(div().flex_1().min_w_0().pl_2().child(self.filter.clone())),
        );
        if !paths.is_empty() {
            let cur = self.path.clone();
            bar = bar.child(
                seg_chip("path-all", "All tracks", cur.is_none(), t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.path = None;
                        cx.notify();
                    },
                )),
            );
            for p in &paths {
                let pid = s(&p["id"]);
                let on = cur.as_deref() == Some(pid.as_str());
                let tip = s(&p["who"]);
                bar = bar.child(
                    seg_chip(
                        SharedString::from(format!("path-{pid}")),
                        s(&p["title"]),
                        on,
                        t,
                    )
                    .tooltip(move |_, cx| cx.new(|_| TipOwned(tip.clone())).into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.path = Some(pid.clone());
                        cx.notify();
                    })),
                );
            }
        }
        col = col.child(bar);
        let q = self.query.trim().to_lowercase();
        let path_tracks: Option<Vec<String>> = self
            .path
            .as_ref()
            .and_then(|pid| paths.iter().find(|p| p["id"] == pid.as_str()))
            .map(|p| {
                p["tracks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(s)
                    .collect()
            });
        let mut shown = 0;
        for tr in c["tracks"].as_array().cloned().unwrap_or_default() {
            let tid = s(&tr["id"]);
            if path_tracks.as_ref().is_some_and(|v| !v.contains(&tid)) {
                continue;
            }
            let tone = scene::tone(tr["tone"].as_str().unwrap_or("blue"), t.dark);
            let ids: Vec<String> = tr["lessons"]
                .as_array()
                .into_iter()
                .flatten()
                .map(s)
                .filter(|id| {
                    if q.is_empty() {
                        return true;
                    }
                    let i = self.info(id);
                    let hay = format!(
                        "{} {} {} {}",
                        id,
                        s(&i["title"]),
                        s(&i["blurb"]),
                        i["keywords"]
                            .as_array()
                            .map(|k| k.iter().map(s).collect::<Vec<_>>().join(" "))
                            .unwrap_or_default()
                    )
                    .to_lowercase();
                    q.split_whitespace().all(|w| hay.contains(w))
                })
                .collect();
            if ids.is_empty() {
                continue;
            }
            shown += ids.len();
            let tdone = ids
                .iter()
                .filter(|id| self.prog(id)["done"] == true)
                .count();
            let head = div()
                .flex()
                .items_center()
                .gap_3()
                .child(div().size(px(10.)).rounded(px(5.)).bg(tone))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("{}  ·  {}", tid.to_uppercase(), s(&tr["title"]))),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(t.muted)
                                .child(s(&tr["sub"])),
                        ),
                )
                .child(div().flex_1().min_w_0())
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(format!("{tdone}/{}", ids.len())),
                );
            let mut grid = div().flex().flex_wrap().gap_3();
            for id in ids {
                let i = self.info(&id);
                let p = self.prog(&id);
                let (mark, mc) = if p["done"] == true {
                    ("check", t.ok)
                } else if p["seen"] == true {
                    ("dot", t.accent)
                } else {
                    ("", t.muted)
                };
                let oid = id.clone();
                grid = grid.child(
                    div()
                        .id(SharedString::from(format!("lesson-card-{id}")))
                        .w(px(250.))
                        .flex_grow(1.)
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(t.border)
                        .border_t_2()
                        .bg(t.surface)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface2))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(t.muted)
                                        .font_family(markdown::mono_family())
                                        .child(id.to_uppercase()),
                                )
                                .child(div().flex_1().min_w_0())
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(t.muted)
                                        .child(format!("{} min", i["mins"].as_u64().unwrap_or(5))),
                                )
                                .when(!mark.is_empty(), |d| {
                                    d.child(if mark == "dot" {
                                        div().size(px(7.)).rounded(px(4.)).bg(mc).into_any_element()
                                    } else {
                                        icon("check", 13., mc).into_any_element()
                                    })
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(s(&i["title"])),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(t.muted)
                                .line_clamp(3)
                                .child(s(&i["blurb"])),
                        )
                        .on_click(cx.listener(move |this, _, w, cx| this.open(&oid, w, cx)))
                        .map(|d| d.border_color(t.border)),
                );
            }
            col = col.child(div().flex().flex_col().gap_3().child(head).child(grid));
        }
        if shown == 0 {
            col = col.child(
                div()
                    .text_color(t.muted)
                    .child("No lesson matches that search."),
            );
        }
        if let Some(src) = c["source"]["note"].as_str() {
            col = col.child(
                div()
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(src.to_string()),
            );
        }
        col
    }

    fn render_lesson(
        &mut self,
        id: &str,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (prev, next) = self.neighbours(id);
        let links = Self::link_handler(cx);
        let mut col = div().flex().flex_col().gap_4();
        // Top bar: back, position, previous/next.
        let o = self.order();
        let pos = o
            .iter()
            .position(|x| x == id)
            .map(|i| format!("Lesson {} of {}", i + 1, o.len()))
            .unwrap_or_default();
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    button("learn-back", "All lessons", Kind::Ghost, t)
                        .child(div())
                        .on_click(cx.listener(|this, _, _, cx| this.open_map(cx))),
                )
                .child(div().flex_1().min_w_0())
                .child(div().text_size(px(12.)).text_color(t.muted).child(pos))
                .child(nav_button(
                    "learn-prev-top",
                    "left",
                    "Previous lesson",
                    prev.clone(),
                    t,
                    cx,
                ))
                .child(nav_button(
                    "learn-next-top",
                    "right",
                    "Next lesson",
                    next.clone(),
                    t,
                    cx,
                )),
        );
        let Some(l) = self.lesson.clone() else {
            return match &self.lesson_error {
                Some(e) => col.child(ui::notice(
                    format!("This lesson could not be loaded. {e}"),
                    true,
                    t,
                )),
                None => col.child(div().text_color(t.muted).child("Loading the lesson…")),
            };
        };
        let tr = self.track(&s(&l["track"]));
        let tone = scene::tone(tr["tone"].as_str().unwrap_or("blue"), t.dark);
        // Header.
        let mut head = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(div().size(px(8.)).rounded(px(4.)).bg(tone))
                    .child(format!(
                        "Track {} · {} · {} min",
                        s(&tr["id"]).to_uppercase(),
                        s(&tr["title"]),
                        l["mins"].as_u64().unwrap_or(5)
                    )),
            )
            .child(
                div()
                    .text_size(px(26.))
                    .font_weight(FontWeight::BOLD)
                    .child(s(&l["title"])),
            )
            .child(div().text_color(t.muted).child(markdown::render_with(
                &prepare_md(&s(&l["blurb"])),
                &format!("{id}-blurb"),
                t,
                cx,
                links.clone(),
            )));
        let terms: Vec<String> = l["terms"].as_array().into_iter().flatten().map(s).collect();
        let prereq: Vec<String> = l["prereq"]
            .as_array()
            .into_iter()
            .flatten()
            .map(s)
            .collect();
        if !terms.is_empty() || !prereq.is_empty() {
            let mut row = div().flex().flex_wrap().items_center().gap_2();
            for k in terms {
                let name = self
                    .glossary
                    .get(&k)
                    .map(|g| s(&g["term"]))
                    .unwrap_or_else(|| k.replace('_', " "));
                let kk = k.clone();
                row = row.child(
                    div()
                        .id(SharedString::from(format!("term-{k}")))
                        .cursor_pointer()
                        .child(chip(name, t.slow, t.slow_bg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.popover = Some(kk.clone());
                            cx.notify();
                        })),
                );
            }
            if !prereq.is_empty() {
                row = row.child(
                    div()
                        .pl_2()
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child("Builds on"),
                );
                for p in prereq {
                    let title = self.title_of(&p);
                    let pp = p.clone();
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("pre-{p}")))
                            .cursor_pointer()
                            .child(chip(
                                format!("{} {}", p.to_uppercase(), title),
                                t.text,
                                t.surface3,
                            ))
                            .on_click(cx.listener(move |this, _, w, cx| this.open(&pp, w, cx))),
                    );
                }
            }
            head = head.child(row);
        }
        col = col.child(head);
        // Goals.
        let goals: Vec<String> = l["goals"].as_array().into_iter().flatten().map(s).collect();
        if !goals.is_empty() {
            col = col.child(boxed_list(
                "In this lesson",
                &goals,
                &format!("{id}-goal"),
                t.accent,
                t,
                cx,
                links.clone(),
            ));
        }
        // Body.
        let col_w = self.col_w.get().max(320.0);
        for (bi, b) in l["body"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .enumerate()
        {
            let bid = format!("{id}-b{bi}");
            if let Some(md) = b["md"].as_str().filter(|_| b.get("callout").is_none()) {
                col = col.child(div().text_size(px(14.5)).line_height(px(23.)).child(
                    markdown::render_with(&prepare_md(md), &bid, t, cx, links.clone()),
                ));
            } else if let Some(h) = b["h"].as_str() {
                col = col.child(
                    div()
                        .pt_2()
                        .text_size(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(h.to_string()),
                );
            } else if let Some(kind) = b["callout"].as_str() {
                let (fg, bg) = match kind {
                    "warn" => (t.warn, t.warn_bg),
                    "aside" => (t.muted, t.surface2),
                    _ => (t.fast, t.fast_bg),
                };
                let label = b["label"]
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| match kind {
                        "warn" => "Careful".into(),
                        "aside" => "Aside".into(),
                        _ => "Note".into(),
                    });
                col = col.child(
                    div()
                        .p_3()
                        .rounded(px(10.))
                        .bg(bg)
                        .border_l_4()
                        .border_color(fg)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child(label.to_uppercase()),
                        )
                        .child(markdown::render_with(
                            &prepare_md(&s(&b["md"])),
                            &bid,
                            t,
                            cx,
                            links.clone(),
                        )),
                );
            } else if let Some(code) = b["code"].as_str() {
                let md = format!("```{}\n{}\n```", s(&b["lang"]), code);
                col = col.child(markdown::render(&md, &bid, t, cx));
            } else if let Some(fid) = b["anim"].as_str() {
                let def = l["anims"]
                    .as_array()
                    .and_then(|a| a.iter().find(|f| f["id"] == fid).cloned());
                if let Some(def) = def {
                    col = col.child(self.render_figure(&def, col_w, t, window, cx, links.clone()));
                }
            }
        }
        // Takeaways.
        let take: Vec<String> = l["takeaways"]
            .as_array()
            .into_iter()
            .flatten()
            .map(s)
            .collect();
        if !take.is_empty() {
            col = col.child(boxed_list(
                "Takeaways",
                &take,
                &format!("{id}-take"),
                t.ok,
                t,
                cx,
                links.clone(),
            ));
        }
        // Exercises.
        let exs = l["exercises"].as_array().cloned().unwrap_or_default();
        if !exs.is_empty() {
            col = col.child(
                div()
                    .pt_2()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Try it"),
            );
            for (k, e) in exs.iter().enumerate() {
                col = col.child(self.render_exercise(id, k, e, t, cx, links.clone()));
            }
        }
        // Quiz.
        let quiz = l["quiz"].as_array().cloned().unwrap_or_default();
        if !quiz.is_empty() {
            col = col.child(
                div()
                    .pt_2()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Check yourself"),
            );
            let picks = self.prog(id)["quiz"].clone();
            for (qi, q) in quiz.iter().enumerate() {
                col = col.child(self.render_question(
                    id,
                    qi,
                    q,
                    picks[qi.to_string()].as_u64().map(|x| x as usize),
                    t,
                    cx,
                    links.clone(),
                ));
            }
        }
        // Readings.
        let reads = l["readings"].as_array().cloned().unwrap_or_default();
        if !reads.is_empty() {
            let mut r = card(t)
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(ui::section_title("FURTHER READING", t));
            for (ri, x) in reads.iter().enumerate() {
                let title = s(&x["title"]);
                let head = match x["url"].as_str() {
                    Some(u) => format!("[{}]({})", title.replace(['[', ']'], ""), u),
                    None => format!("**{title}**"),
                };
                let md = format!(
                    "{head} — {}, {}. {}",
                    s(&x["who"]),
                    x["year"]
                        .as_u64()
                        .map(|y| y.to_string())
                        .unwrap_or_else(|| s(&x["year"])),
                    s(&x["why"])
                );
                r = r.child(div().text_size(px(13.)).child(markdown::render_with(
                    &prepare_md(&md),
                    &format!("{id}-r{ri}"),
                    t,
                    cx,
                    links.clone(),
                )));
            }
            col = col.child(r);
        }
        // Footer: mark as read, previous / next. Reaching it counts as reading the lesson.
        let done = self.prog(id)["done"] == true;
        let oid = id.to_string();
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .pt_2()
                .pb_8()
                .child(visibility_footer(self, id, cx))
                .child(
                    button(
                        "learn-done",
                        if done { "Read ✓" } else { "Mark as read" },
                        if done { Kind::Plain } else { Kind::Primary },
                        t,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let d = this.prog(&oid)["done"] == true;
                        this.mark(&oid, "done", json!(!d), cx);
                    })),
                )
                .child(div().flex_1().min_w_0())
                .when_some(prev, |d, p| {
                    let title = format!("‹ {}", self.title_of(&p));
                    d.child(
                        button("learn-prev", title, Kind::Plain, t)
                            .on_click(cx.listener(move |this, _, w, cx| this.open(&p, w, cx))),
                    )
                })
                .when_some(next, |d, n| {
                    let title = format!("{} ›", self.title_of(&n));
                    d.child(
                        button("learn-next", title, Kind::Primary, t)
                            .on_click(cx.listener(move |this, _, w, cx| this.open(&n, w, cx))),
                    )
                }),
        );
        col
    }

    fn render_exercise(
        &mut self,
        lid: &str,
        k: usize,
        e: &Value,
        t: &Theme,
        cx: &mut Context<Self>,
        links: LinkFn,
    ) -> impl IntoElement + use<> {
        let st = self.ex.get(k).cloned().unwrap_or_default();
        let input = self.ex_inputs.get(k).cloned();
        let mut c = card(t)
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(markdown::render_with(
                &prepare_md(&s(&e["q"])),
                &format!("{lid}-ex{k}"),
                t,
                cx,
                links.clone(),
            ));
        let mut row = div().flex().items_center().gap_2();
        if let Some(i) = input {
            row = row.child(
                div()
                    .w(px(220.))
                    .h(px(32.))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(match st.tried {
                        Some(true) => t.ok,
                        Some(false) => t.bad,
                        None => t.border,
                    })
                    .bg(t.surface)
                    .child(i),
            );
        }
        if let Some(u) = e["unit"].as_str() {
            row = row.child(
                div()
                    .text_color(t.muted)
                    .text_size(px(13.))
                    .child(u.to_string()),
            );
        }
        row = row.child(
            button(
                SharedString::from(format!("ex-check-{k}")),
                "Check",
                Kind::Primary,
                t,
            )
            .on_click(cx.listener(move |this, _, w, cx| this.check_ex(k, w, cx))),
        );
        if e.get("hint").is_some() {
            row = row.child(
                button(
                    SharedString::from(format!("ex-hint-{k}")),
                    if st.hint { "Hide hint" } else { "Hint" },
                    Kind::Ghost,
                    t,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(x) = this.ex.get_mut(k) {
                        x.hint = !x.hint;
                    }
                    cx.notify();
                })),
            );
        }
        row = row.child(
            button(
                SharedString::from(format!("ex-sol-{k}")),
                if st.solution {
                    "Hide solution"
                } else {
                    "Show solution"
                },
                Kind::Ghost,
                t,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(x) = this.ex.get_mut(k) {
                    x.solution = !x.solution;
                }
                cx.notify();
            })),
        );
        c = c.child(row);
        match st.tried {
            Some(true) => c = c.child(div().text_color(t.ok).text_size(px(13.)).child("Right.")),
            Some(false) => {
                c = c.child(
                    div()
                        .text_color(t.bad)
                        .text_size(px(13.))
                        .child("Not yet. Try again, or open the hint."),
                )
            }
            None => {}
        }
        if st.hint {
            c = c.child(
                div()
                    .text_size(px(13.))
                    .text_color(t.muted)
                    .child(markdown::render_with(
                        &prepare_md(&s(&e["hint"])),
                        &format!("{lid}-exh{k}"),
                        t,
                        cx,
                        links.clone(),
                    )),
            );
        }
        if st.solution {
            c = c.child(
                div()
                    .p_3()
                    .rounded(px(8.))
                    .bg(t.surface2)
                    .text_size(px(13.5))
                    .child(markdown::render_with(
                        &prepare_md(&s(&e["solution"])),
                        &format!("{lid}-exs{k}"),
                        t,
                        cx,
                        links,
                    )),
            );
        }
        c
    }

    #[allow(clippy::too_many_arguments)]
    fn render_question(
        &mut self,
        lid: &str,
        qi: usize,
        q: &Value,
        picked: Option<usize>,
        t: &Theme,
        cx: &mut Context<Self>,
        links: LinkFn,
    ) -> impl IntoElement + use<> {
        let opts = q["options"].as_array().cloned().unwrap_or_default();
        let ord = check::order(&format!("{lid}#{qi}"), opts.len());
        let mut c = card(t).p_4().flex().flex_col().gap_2().child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(markdown::render_with(
                    &prepare_md(&s(&q["q"])),
                    &format!("{lid}-q{qi}"),
                    t,
                    cx,
                    links.clone(),
                )),
        );
        for (pos, &oi) in ord.iter().enumerate() {
            let o = &opts[oi];
            let right = o["right"] == true;
            let is_pick = picked == Some(oi);
            let reveal = picked.is_some();
            let (border, bg) = if reveal && right {
                (t.ok, alpha(t.ok, 0.10))
            } else if is_pick {
                (t.bad, alpha(t.bad, 0.08))
            } else {
                (t.border, alpha(t.surface, 1.0))
            };
            let mut row = div()
                .id(SharedString::from(format!("q-{qi}-{oi}")))
                .p_3()
                .rounded(px(8.))
                .border_1()
                .border_color(border)
                .bg(bg)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface2))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .text_color(t.muted)
                                .font_family(markdown::mono_family())
                                .child(format!("{}", (b'A' + pos as u8) as char)),
                        )
                        .child(div().flex_1().min_w_0().child(markdown::render_with(
                            &prepare_md(&s(&o["label"])),
                            &format!("{lid}-q{qi}-o{oi}"),
                            t,
                            cx,
                            links.clone(),
                        ))),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.pick(qi, oi, cx)));
            if is_pick || (reveal && right) {
                let lead = if right { "Yes. " } else { "Not quite. " };
                row = row.child(div().pl_5().text_size(px(13.)).text_color(t.muted).child(
                    markdown::render_with(
                        &prepare_md(&format!("{lead}{}", s(&o["why"]))),
                        &format!("{lid}-q{qi}-w{oi}"),
                        t,
                        cx,
                        links.clone(),
                    ),
                ));
            }
            c = c.child(row);
        }
        c
    }

    // ---------------- figures ----------------

    fn render_figure(
        &mut self,
        def: &Value,
        col_w: f32,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
        links: LinkFn,
    ) -> impl IntoElement + use<> {
        let fid = s(&def["id"]);
        let dark = t.dark;
        let mut wrap = div()
            .relative()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(12.))
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.muted)
                    .child(s(&def["title"]).to_uppercase()),
            );
        let inner_w = (col_w - 26.0).max(200.0);
        let reduced = cx.reduce_motion();
        let Some(fig) = self.figs.get(&fid) else {
            return wrap;
        };
        match fig {
            Fig::Scene(sf) => {
                let sc = sf.scene.clone();
                let s_ = (inner_w / sc.view.0 as f32).min(1.25);
                let (w, h) = (sc.view.0 as f32 * s_, sc.view.1 as f32 * s_);
                let base = sc.state(sf.t, !reduced);
                let key = sc.variant_key(&sf.values);
                let st = match &sf.from_key {
                    Some((old, at)) if !reduced => {
                        let u =
                            Instant::now().duration_since(*at).as_secs_f64() * 1000.0 / VARIANT_MS;
                        let a = sc.overlay(&base, old);
                        let b = sc.overlay(&base, &key);
                        a.iter()
                            .zip(&b)
                            .map(|(a, b)| scene::lerp(a, b, scene::ease(u)))
                            .collect()
                    }
                    _ => sc.overlay(&base, &key),
                };
                let seen = sf.seen.clone();
                let sc2 = sc.clone();
                wrap = wrap.child(
                    div().relative().w_full().flex().justify_center().child(
                        div()
                            .relative()
                            .w(px(w))
                            .h(px(h))
                            .rounded(px(8.))
                            .bg(scene::panel(dark))
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |b, _, window, cx| {
                                        scene::paint(&sc2, &st, b, dark, window, cx)
                                    },
                                )
                                .size_full(),
                            )
                            .child(visibility_probe(seen)),
                    ),
                );
                // Controls (variants).
                for (ci, c) in sc.controls.iter().enumerate() {
                    let mut row = div().flex().flex_wrap().items_center().gap_1().child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .pr_2()
                            .child(c.label.clone()),
                    );
                    for o in &c.options {
                        let on = sf.values.get(ci) == Some(o);
                        let (f2, o2) = (fid.clone(), o.clone());
                        row = row.child(
                            seg_chip(
                                SharedString::from(format!("{fid}-c{ci}-{o}")),
                                o.clone(),
                                on,
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(Fig::Scene(sf)) = this.figs.get_mut(&f2) {
                                        let old = sf.scene.variant_key(&sf.values);
                                        if let Some(v) = sf.values.get_mut(ci) {
                                            *v = o2.clone();
                                        }
                                        sf.from_key = Some((old, Instant::now()));
                                    }
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    wrap = wrap.child(row);
                }
                let total = sc.total();
                let cur = sc.step_at(sf.t);
                let labels: Vec<String> = sc.steps.iter().map(|x| x.label.clone()).collect();
                let caption = sc
                    .caption_step(sf.t)
                    .and_then(|k| sc.steps.get(k))
                    .map(|x| x.caption.clone())
                    .filter(|c| !c.is_empty());
                let cur = sc.caption_step(sf.t).or(cur);
                let frac = if total > 0.0 {
                    (sf.t / total).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let ends: Vec<f64> = (0..sc.steps.len()).map(|k| sc.step_end(k)).collect();
                wrap = wrap.child(transport(
                    &fid,
                    sf.playing,
                    frac,
                    &labels,
                    cur,
                    sf.scrub.clone(),
                    t,
                    cx,
                    move |this, act| {
                        let Some(Fig::Scene(sf)) = this.figs.get_mut(&act.0) else {
                            return;
                        };
                        sf.last = Instant::now();
                        sf.auto_done = true;
                        let cap = sf.scene.caption_step(sf.t);
                        let from = sf.t;
                        // Chips and ‹ › glide to their target (340 + 220·|Δt|/T ms); the scrub jumps.
                        let glide = |sf: &mut SceneFig, to: f64| {
                            sf.playing = false;
                            let dur = 340.0 + 220.0 * (to - from).abs() / total.max(1.0);
                            sf.seek = Some((from, to, Instant::now(), dur));
                        };
                        match act.1 {
                            Act::Play => {
                                if !sf.playing && sf.t >= total {
                                    sf.t = 0.0;
                                }
                                sf.playing = !sf.playing;
                            }
                            Act::Reset => {
                                sf.t = 0.0;
                                sf.seek = None;
                                sf.playing = false;
                            }
                            Act::Back => {
                                let to = match cap {
                                    Some(c) if c > 0 => ends[c - 1],
                                    _ => 0.0,
                                };
                                glide(sf, to);
                            }
                            Act::Fwd => {
                                let next = cap.map_or(0, |c| c + 1);
                                if let Some(e) = ends.get(next).copied() {
                                    glide(sf, e);
                                }
                            }
                            Act::Seek(k) => {
                                let to = ends.get(k).copied().unwrap_or(0.0);
                                glide(sf, to);
                            }
                            Act::Scrub(f) => {
                                sf.playing = false;
                                sf.seek = None;
                                sf.t = f * total;
                            }
                        }
                    },
                ));
                if let Some(c) = caption {
                    wrap = wrap.child(div().text_size(px(13.)).child(markdown::render_with(
                        &prepare_md(&c),
                        &format!("{fid}-sc"),
                        t,
                        cx,
                        links.clone(),
                    )));
                }
            }
            Fig::Frames(ff) => {
                let size_ = def["size"]
                    .as_array()
                    .map(|a| {
                        (
                            a.first().and_then(Value::as_f64).unwrap_or(720.0) as f32,
                            a.get(1).and_then(Value::as_f64).unwrap_or(300.0) as f32,
                        )
                    })
                    .unwrap_or((720.0, 300.0));
                let w = inner_w.min(size_.0 * 1.25);
                let h = w * size_.1 / size_.0;
                let frames = frames_of(def, ff.variant);
                let n = frames.len();
                let cur = frames.get(ff.i).cloned().unwrap_or(Value::Null);
                let mut stage = div()
                    .relative()
                    .w(px(w))
                    .h(px(h))
                    .rounded(px(8.))
                    .overflow_hidden()
                    .bg(gpui::white());
                let im = |src: &str| self.images.get(src).cloned();
                let fade = ff.prev.map(|(v, i, at)| {
                    (
                        frames_of(def, v).get(i).map(|f| s(&f["src"])),
                        (Instant::now().duration_since(at).as_secs_f64() * 1000.0 / XFADE_MS)
                            .clamp(0.0, 1.0),
                    )
                });
                let e = fade.as_ref().map_or(1.0, |(_, u)| scene::ease(*u) as f32);
                if let Some((Some(src), _)) = &fade
                    && let Some(a) = im(src)
                {
                    stage = stage.child(
                        img(a)
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .object_fit(ObjectFit::Contain)
                            .opacity(1.0 - e),
                    );
                }
                match im(&s(&cur["src"])) {
                    Some(a) => {
                        stage = stage.child(
                            img(a)
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .object_fit(ObjectFit::Contain)
                                .opacity(e),
                        )
                    }
                    None => {
                        stage = stage.child(
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(gpui::rgb(0x5d6577))
                                .text_size(px(12.))
                                .child("Loading the figure…"),
                        )
                    }
                }
                stage = stage.child(visibility_probe(ff.seen.clone()));
                wrap = wrap.child(div().w_full().flex().justify_center().child(stage));
                // Variant control.
                if let Some(opts) = def["variants"]["options"].as_array() {
                    let mut row = div().flex().flex_wrap().items_center().gap_1().child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .pr_2()
                            .child(s(&def["variants"]["label"])),
                    );
                    let first = def["variants"]["default"]
                        .as_str()
                        .unwrap_or("as shown")
                        .to_string();
                    let names: Vec<String> = std::iter::once(first)
                        .chain(opts.iter().map(|o| s(&o["label"])))
                        .collect();
                    for (vi, name) in names.into_iter().enumerate() {
                        let f2 = fid.clone();
                        row = row.child(
                            seg_chip(
                                SharedString::from(format!("{fid}-v{vi}")),
                                name,
                                ff.variant == vi,
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let reduced = cx.reduce_motion();
                                    if let Some(Fig::Frames(ff)) = this.figs.get_mut(&f2)
                                        && ff.variant != vi
                                    {
                                        let n2 = frames_of(&ff.def, vi).len();
                                        ff.prev = if reduced {
                                            None
                                        } else {
                                            Some((ff.variant, ff.i, Instant::now()))
                                        };
                                        ff.variant = vi;
                                        ff.i = ff.i.min(n2.saturating_sub(1));
                                        ff.since = Instant::now();
                                    }
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    wrap = wrap.child(row);
                }
                if n > 1 {
                    let labels: Vec<String> = frames.iter().map(|f| s(&f["label"])).collect();
                    let frac = ff.i as f64 / (n - 1) as f64;
                    wrap = wrap.child(transport(
                        &fid,
                        ff.playing,
                        frac,
                        &labels,
                        Some(ff.i),
                        ff.scrub.clone(),
                        t,
                        cx,
                        move |this, act| {
                            let reduced = false;
                            let Some(Fig::Frames(ff)) = this.figs.get_mut(&act.0) else {
                                return;
                            };
                            ff.auto_done = true;
                            let n = frames_of(&ff.def, ff.variant).len();
                            let target = match act.1 {
                                Act::Play => {
                                    if !ff.playing && ff.i + 1 >= n {
                                        ff.i = 0;
                                    }
                                    ff.playing = !ff.playing;
                                    ff.since = Instant::now();
                                    return;
                                }
                                Act::Reset => 0,
                                Act::Back => ff.i.saturating_sub(1),
                                Act::Fwd => (ff.i + 1).min(n - 1),
                                Act::Seek(k) => k.min(n - 1),
                                Act::Scrub(f) => ((f * (n - 1) as f64).round() as usize).min(n - 1),
                            };
                            ff.playing = false;
                            if target != ff.i {
                                ff.prev = if reduced {
                                    None
                                } else {
                                    Some((ff.variant, ff.i, Instant::now()))
                                };
                                ff.i = target;
                                ff.since = Instant::now();
                            }
                        },
                    ));
                }
                if let Some(c) = cur["caption"].as_str() {
                    wrap = wrap.child(div().text_size(px(13.)).child(markdown::render_with(
                        &prepare_md(c),
                        &format!("{fid}-fc"),
                        t,
                        cx,
                        links.clone(),
                    )));
                }
            }
        }
        let _ = window;
        if let Some(n) = def["note"].as_str() {
            wrap = wrap.child(
                div()
                    .p_2()
                    .rounded(px(8.))
                    .bg(t.surface2)
                    .text_size(px(12.5))
                    .child(markdown::render_with(
                        &prepare_md(n),
                        &format!("{fid}-note"),
                        t,
                        cx,
                        links.clone(),
                    )),
            );
        }
        if let Some(c) = def["caption"].as_str() {
            wrap = wrap.child(div().text_size(px(12.5)).text_color(t.muted).child(
                markdown::render_with(&prepare_md(c), &format!("{fid}-cap"), t, cx, links),
            ));
        }
        wrap
    }

    fn render_popover(
        &mut self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let k = self.popover.clone()?;
        let g = self.glossary.get(&k).cloned().unwrap_or_else(|| json!({"term": k.replace('_', " "), "short": "This term is not in the glossary yet."}));
        let links = Self::link_handler(cx);
        let mut c =
            card(t)
                .absolute()
                .top(px(16.))
                .right(px(24.))
                .w(px(360.))
                .p_4()
                .flex()
                .flex_col()
                .gap_2()
                .shadow_lg()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(16.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(s(&g["term"])),
                        )
                        .child(ui::icon_button("gloss-close", "x", "Close", t).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.popover = None;
                                cx.notify();
                            }),
                        )),
                )
                .child(div().text_size(px(13.5)).child(markdown::render_with(
                    &prepare_md(&s(&g["short"])),
                    &format!("g-{k}-s"),
                    t,
                    cx,
                    links.clone(),
                )));
        if let Some(b) = g["body"].as_str() {
            c = c.child(
                div()
                    .text_size(px(13.))
                    .text_color(t.muted)
                    .child(markdown::render_with(
                        &prepare_md(b),
                        &format!("g-{k}-b"),
                        t,
                        cx,
                        links,
                    )),
            );
        }
        let see: Vec<String> = g["see"].as_array().into_iter().flatten().map(s).collect();
        if !see.is_empty() {
            let mut row = div().flex().flex_wrap().gap_1().child(
                div()
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .pr_1()
                    .child("See also"),
            );
            for x in see {
                let name = self
                    .glossary
                    .get(&x)
                    .map(|g| s(&g["term"]))
                    .unwrap_or_else(|| x.replace('_', " "));
                let xx = x.clone();
                row = row.child(
                    div()
                        .id(SharedString::from(format!("see-{x}")))
                        .cursor_pointer()
                        .child(chip(name, t.slow, t.slow_bg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.popover = Some(xx.clone());
                            cx.notify();
                        })),
                );
            }
            c = c.child(row);
        }
        if let Some(lid) = g["lesson"].as_str().map(String::from) {
            let title = format!("Open lesson: {}", self.title_of(&lid));
            c = c.child(
                button("gloss-open", title, Kind::Plain, t)
                    .on_click(cx.listener(move |this, _, w, cx| this.open(&lid, w, cx))),
            );
        }
        Some(c)
    }
}

/// Reaching the end of a lesson marks it read (spec §7). A probe at the footer does it.
fn visibility_footer(
    page: &LearnPage,
    id: &str,
    cx: &mut Context<LearnPage>,
) -> impl IntoElement + use<> {
    let reached = Rc::new(Cell::new(false));
    let already = page.prog(id)["done"] == true || page.prog(id)["end"] == true;
    let me = cx.entity().downgrade();
    let id = id.to_string();
    canvas(
        move |b: Bounds<Pixels>, window, _| {
            if already || reached.get() {
                return;
            }
            let mask = window.content_mask().bounds;
            if b.intersect(&mask).size.height > px(0.) || mask.contains(&b.origin) {
                reached.set(true);
                let me = me.clone();
                let id = id.clone();
                window.on_next_frame(move |_, cx| {
                    let _ = me.update(cx, |this, cx| {
                        let mut p = this.prog(&id);
                        p["end"] = json!(true);
                        p["done"] = json!(true);
                        this.save_prog(&id, p, cx);
                    });
                });
            }
        },
        |_, _, _, _| {},
    )
    .w(px(1.))
    .h(px(1.))
}

struct TipOwned(String);
impl Render for TipOwned {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .bg(t.text)
            .text_color(t.surface)
            .text_size(px(12.))
            .max_w(px(320.))
            .child(self.0.clone())
    }
}

fn seg_chip(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    t: &Theme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.into())
        .px_3()
        .h(px(26.))
        .flex()
        .items_center()
        .rounded(px(13.))
        .border_1()
        .border_color(if on { t.accent } else { t.border })
        .bg(if on {
            alpha(t.accent, 0.12)
        } else {
            alpha(t.surface, 1.0)
        })
        .text_color(if on { t.accent } else { t.text })
        .text_size(px(12.))
        .cursor_pointer()
        .hover(|s| s.bg(t.surface2))
        .child(label.into())
}

fn nav_button(
    id: &'static str,
    ic: &str,
    tip: &'static str,
    target: Option<String>,
    t: &Theme,
    cx: &mut Context<LearnPage>,
) -> impl IntoElement + use<> {
    let b = ui::icon_button(id, ic, tip, t);
    match target {
        Some(x) => b
            .on_click(cx.listener(move |this, _, w, cx| this.open(&x, w, cx)))
            .into_any_element(),
        None => b.opacity(0.35).into_any_element(),
    }
}

#[allow(clippy::too_many_arguments)]
fn boxed_list(
    title: &str,
    items: &[String],
    id: &str,
    mark: gpui::Rgba,
    t: &Theme,
    cx: &mut Context<LearnPage>,
    links: LinkFn,
) -> impl IntoElement + use<> {
    card(t)
        .p_4()
        .flex()
        .flex_col()
        .gap_2()
        .child(ui::section_title(title.to_uppercase(), t))
        .children(items.iter().enumerate().map(|(i, g)| {
            div()
                .flex()
                .gap_2()
                .child(
                    div()
                        .pt(px(7.))
                        .child(div().size(px(6.)).rounded(px(3.)).bg(mark)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(14.))
                        .child(markdown::render_with(
                            &prepare_md(g),
                            &format!("{id}{i}"),
                            t,
                            cx,
                            links.clone(),
                        )),
                )
        }))
}

#[derive(Clone, Copy)]
enum Act {
    Play,
    Back,
    Fwd,
    Reset,
    Seek(usize),
    Scrub(f64),
}

/// The transport shared by both figure kinds: play/pause, ‹ ›, scrub, reset, step chips.
#[allow(clippy::too_many_arguments)]
fn transport<F: Fn(&mut LearnPage, (String, Act)) + 'static>(
    fid: &str,
    playing: bool,
    frac: f64,
    labels: &[String],
    cur: Option<usize>,
    scrub: Rc<Cell<Bounds<Pixels>>>,
    t: &Theme,
    cx: &mut Context<LearnPage>,
    on: F,
) -> impl IntoElement + use<F> {
    let on = Rc::new(on);
    let act = |a: Act| {
        let on = on.clone();
        let fid = fid.to_string();
        cx.listener(move |this: &mut LearnPage, _: &gpui::ClickEvent, _, cx| {
            on(this, (fid.clone(), a));
            cx.notify();
        })
    };
    let n = labels.len().max(1);
    let (o1, o2, f1, f2) = (on.clone(), on.clone(), fid.to_string(), fid.to_string());
    let (sb1, sb2) = (scrub.clone(), scrub.clone());
    let track = div()
        .id(SharedString::from(format!("{fid}-scrub")))
        .relative()
        .flex_1()
        .min_w_0()
        .h(px(20.))
        .flex()
        .items_center()
        .cursor_pointer()
        .child(
            div()
                .w_full()
                .h(px(4.))
                .rounded(px(2.))
                .bg(t.surface3)
                .child(
                    div()
                        .h_full()
                        .rounded(px(2.))
                        .bg(t.accent)
                        .w(gpui::relative(frac as f32)),
                ),
        )
        .children((0..n).map(|k| {
            let x = if n > 1 {
                k as f32 / (n - 1) as f32
            } else {
                0.0
            };
            div()
                .absolute()
                .top(px(6.))
                .left(gpui::relative(x))
                .w(px(1.))
                .h(px(8.))
                .bg(t.border)
        }))
        .child(
            div()
                .absolute()
                .top(px(3.))
                .left(gpui::relative(frac as f32))
                .ml(px(-7.))
                .size(px(14.))
                .rounded(px(7.))
                .bg(t.surface)
                .border_2()
                .border_color(t.accent),
        )
        .child(bounds_probe(scrub))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                o1(
                    this,
                    (f1.clone(), Act::Scrub(scrub_frac(sb1.get(), e.position.x))),
                );
                cx.notify();
            }),
        )
        .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
            if e.pressed_button == Some(MouseButton::Left) {
                o2(
                    this,
                    (f2.clone(), Act::Scrub(scrub_frac(sb2.get(), e.position.x))),
                );
                cx.notify();
            }
        }));
    let play = div()
        .id(SharedString::from(format!("{fid}-play")))
        .size(px(27.))
        .rounded(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .bg(t.accent)
        .cursor_pointer()
        .child(icon(
            if playing { "pause" } else { "play" },
            13.,
            t.accent_ink,
        ))
        .on_click(act(Act::Play));
    let mut chips = div().flex().flex_wrap().gap_1();
    for (k, l) in labels.iter().enumerate() {
        let on_ = cur == Some(k);
        let text = if l.is_empty() {
            format!("{}", k + 1)
        } else {
            format!("{} {}", k + 1, l)
        };
        chips = chips.child(
            div()
                .id(SharedString::from(format!("{fid}-chip{k}")))
                .px_2()
                .h(px(22.))
                .flex()
                .items_center()
                .rounded(px(11.))
                .text_size(px(11.5))
                .cursor_pointer()
                .bg(if on_ {
                    t.accent.into()
                } else {
                    alpha(t.surface2, 1.0)
                })
                .text_color(if on_ { t.accent_ink } else { t.text })
                .child(text)
                .on_click(act(Act::Seek(k))),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(play)
                .child(
                    ui::icon_button(
                        SharedString::from(format!("{fid}-back")),
                        "left",
                        "Back one step",
                        t,
                    )
                    .on_click(act(Act::Back)),
                )
                .child(
                    ui::icon_button(
                        SharedString::from(format!("{fid}-fwd")),
                        "right",
                        "Forward one step",
                        t,
                    )
                    .on_click(act(Act::Fwd)),
                )
                .child(track)
                .child(
                    ui::icon_button(
                        SharedString::from(format!("{fid}-reset")),
                        "reset",
                        "Start again",
                        t,
                    )
                    .on_click(act(Act::Reset)),
                ),
        )
        .child(chips)
}

/// Handles for the scripted tour (`--features tour`, `tour.rs`); not built into releases.
#[cfg(feature = "tour")]
impl LearnPage {
    pub fn tour_lesson_id(&self) -> Option<String> {
        self.lesson.as_ref().map(|l| s(&l["id"]))
    }
    pub fn tour_course_lessons(&self) -> usize {
        self.order().len()
    }
    pub fn tour_figures(&self) -> Vec<(String, bool)> {
        let mut v: Vec<(String, bool)> = self
            .figs
            .iter()
            .map(|(k, f)| (k.clone(), matches!(f, Fig::Scene(_))))
            .collect();
        v.sort();
        v
    }
    pub fn tour_images(&self) -> usize {
        self.images.len()
    }
    /// Scroll so the figure's top is near the top of the page (the probe records where it was drawn).
    pub fn tour_scroll_to(&mut self, fid: &str, cx: &mut Context<Self>) -> bool {
        let seen = match self.figs.get(fid) {
            Some(Fig::Scene(f)) => f.seen.clone(),
            Some(Fig::Frames(f)) => f.seen.clone(),
            None => return false,
        };
        let off = self.scroll.offset();
        let top = seen.top.get();
        self.scroll.set_offset(point(off.x, off.y - px(top - 90.)));
        cx.notify();
        true
    }
    pub fn tour_scroll_by(&mut self, dy: f32, cx: &mut Context<Self>) {
        let off = self.scroll.offset();
        self.scroll.set_offset(point(off.x, off.y - px(dy)));
        cx.notify();
    }
    /// What a click on step chip `k` does: glide there.
    pub fn tour_glide(
        &mut self,
        fid: &str,
        k: usize,
        cx: &mut Context<Self>,
    ) -> Option<(f64, f64)> {
        let Some(Fig::Scene(sf)) = self.figs.get_mut(fid) else {
            return None;
        };
        let total = sf.scene.total();
        let to = sf
            .scene
            .step_end(k.min(sf.scene.steps.len().saturating_sub(1)));
        let from = sf.t;
        sf.playing = false;
        sf.auto_done = true;
        sf.seek = Some((
            from,
            to,
            Instant::now(),
            340.0 + 220.0 * (to - from).abs() / total.max(1.0),
        ));
        cx.notify();
        Some((from, to))
    }
    pub fn tour_scene_t(&self, fid: &str) -> Option<(f64, Option<usize>)> {
        match self.figs.get(fid) {
            Some(Fig::Scene(sf)) => Some((sf.t, sf.scene.caption_step(sf.t))),
            _ => None,
        }
    }
    pub fn tour_answer_exercise(
        &mut self,
        k: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        let e = self.ex_inputs.get(k)?.clone();
        e.update(cx, |c, cx| c.set_text(text.to_string(), cx));
        self.check_ex(k, window, cx);
        self.ex.get(k).and_then(|e| e.tried)
    }
    pub fn tour_exercise_answer(&self, k: usize) -> Value {
        self.lesson
            .as_ref()
            .map(|l| l["exercises"][k]["answer"].clone())
            .unwrap_or(Value::Null)
    }
    /// Pick the right option of question `q`; true when the progress says the lesson is done.
    pub fn tour_pick_right(&mut self, q: usize, cx: &mut Context<Self>) -> Option<bool> {
        let l = self.lesson.clone()?;
        let opt = l["quiz"][q]["options"]
            .as_array()?
            .iter()
            .position(|o| o["right"] == true)?;
        self.pick(q, opt, cx);
        cx.notify();
        Some(self.prog(&s(&l["id"]))["done"] == true)
    }
    pub fn tour_progress(&self, id: &str) -> Value {
        self.prog(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn course_notations_become_links() {
        let m = prepare_md("A [[kv_cache|KV cache]] and [[lesson:e2|lesson E2]], then [[broken");
        assert_eq!(
            m,
            "A [KV cache](term:kv_cache) and [lesson E2](lesson:e2), then [[broken"
        );
        let d = prepare_md("so $$E[T] = T_1$$ holds");
        assert_eq!(d, "so \n\n$E[T] = T_1$\n\n holds");
    }

    #[test]
    fn timestamps_are_rfc3339() {
        let s = now_rfc3339();
        assert_eq!(s.len(), 20);
        assert!(s.starts_with("20") && s.ends_with('Z'));
    }
}
