//! Declarative scenes of `nafs-learn/1` (docs/spec/learn_schema.md §4.2): the timeline model (steps,
//! tweens, variant overlays) and a painter for the six primitives on a GPUI canvas.
//! The model is pure and tested; the painter draws one evaluated frame.

use std::collections::HashMap;

use gpui::{
    App, BorderStyle, Bounds, Font, FontWeight, Hsla, PathBuilder, Pixels, Rgba, TextAlign,
    TextRun, Window, font, point, px, quad, rgb, size,
};
use serde_json::{Map, Value};

use crate::markdown::mono_family;

pub type Props = Map<String, Value>;

/// Smiley's ease-in-out quad.
pub fn ease(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    if u < 0.5 {
        2.0 * u * u
    } else {
        1.0 - (-2.0 * u + 2.0).powi(2) / 2.0
    }
}

/// The scene palette (spec §4.2), which follows Smiley's tokens so captured frames and scenes match.
pub fn tone(name: &str, dark: bool) -> Rgba {
    let (l, d) = match name {
        "muted" => (0x5d6577, 0x9aa2b8),
        "accent" => (0xeaa800, 0xffc838),
        "blue" => (0x2a65de, 0x6ea8fe),
        "green" => (0x0f6e2e, 0x4ade80),
        "red" => (0xb8302f, 0xf87171),
        "purple" => (0x8b3fd6, 0xc084fc),
        "c6" => (0x0d9478, 0x34d399),
        "c7" => (0xd97116, 0xfb923c),
        "c8" => (0x6f9a12, 0xa3e635),
        _ => (0x1c202b, 0xe9ebf2),
    };
    rgb(if dark { d } else { l })
}
pub fn panel(dark: bool) -> Rgba {
    rgb(if dark { 0x1b1f2a } else { 0xffffff })
}
pub fn panel2(dark: bool) -> Rgba {
    rgb(if dark { 0x222736 } else { 0xf1f3f7 })
}
pub fn border(dark: bool) -> Rgba {
    rgb(if dark { 0x2b3140 } else { 0xd9dde6 })
}

#[derive(Clone, Debug)]
pub struct Elem {
    pub id: String,
    pub prim: String,
    pub base: Props,
}

#[derive(Clone, Debug)]
pub struct Step {
    pub label: String,
    pub caption: String,
    pub ms: f64,
    pub hold: f64,
    pub set: HashMap<String, Props>,
}

#[derive(Clone, Debug)]
pub struct Control {
    pub key: String,
    pub label: String,
    pub select: bool,
    pub options: Vec<String>,
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub view: (f64, f64),
    pub looped: bool,
    pub autoplay: bool,
    pub elems: Vec<Elem>,
    pub steps: Vec<Step>,
    pub controls: Vec<Control>,
    pub variants: HashMap<String, HashMap<String, Props>>,
    /// S(-1), S(0), …, S(n-1): the picture after each step, made once (the Web's `S`), so a frame only tweens.
    snaps: Vec<Vec<Props>>,
    /// Per step, which elements its `set` touches: the others are copied, not tweened.
    touched: Vec<Vec<bool>>,
}

const PRIMS: [&str; 6] = ["box", "token", "arrow", "bars", "label", "highlight"];

fn sets(v: &Value) -> HashMap<String, Props> {
    v.as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, p)| p.as_object().map(|o| (k.clone(), o.clone())))
                .collect()
        })
        .unwrap_or_default()
}

impl Scene {
    pub fn from_json(f: &Value) -> Scene {
        let view = f["view"]
            .as_array()
            .map(|a| {
                (
                    a.first().and_then(Value::as_f64).unwrap_or(760.0),
                    a.get(1).and_then(Value::as_f64).unwrap_or(260.0),
                )
            })
            .unwrap_or((760.0, 260.0));
        let hold = f["hold"].as_f64().unwrap_or(900.0);
        let elems: Vec<Elem> = f["elements"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let o = e.as_object()?;
                let prim = PRIMS.iter().find(|p| o.contains_key(**p))?;
                Some(Elem {
                    id: e["id"].as_str().unwrap_or("").to_string(),
                    prim: prim.to_string(),
                    base: o[*prim].as_object().cloned().unwrap_or_default(),
                })
            })
            .collect();
        let steps: Vec<Step> = f["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| Step {
                label: s["label"].as_str().unwrap_or("").to_string(),
                caption: s["caption"].as_str().unwrap_or("").to_string(),
                ms: s["ms"].as_f64().unwrap_or(700.0).max(0.0),
                hold: s["hold"].as_f64().unwrap_or(hold).max(0.0),
                set: sets(&s["set"]),
            })
            .collect();
        let controls = f["controls"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| {
                let options: Vec<String> = c["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|o| o.as_str().map(String::from))
                    .collect();
                Control {
                    key: c["key"].as_str().unwrap_or("").to_string(),
                    label: c["label"].as_str().unwrap_or("").to_string(),
                    select: c["type"].as_str() == Some("select"),
                    value: c["value"]
                        .as_str()
                        .map(String::from)
                        .or_else(|| options.first().cloned())
                        .unwrap_or_default(),
                    options,
                }
            })
            .collect();
        let variants = f["variants"]
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| (k.clone(), sets(&v["set"])))
                    .collect()
            })
            .unwrap_or_default();
        let mut snaps = vec![elems.iter().map(|e| e.base.clone()).collect::<Vec<Props>>()];
        for s in &steps {
            let mut next = snaps[snaps.len() - 1].clone();
            apply(&elems, &mut next, &s.set);
            snaps.push(next);
        }
        let touched = steps
            .iter()
            .map(|s| elems.iter().map(|e| s.set.contains_key(&e.id)).collect())
            .collect();
        Scene {
            view,
            looped: f["loop"].as_bool().unwrap_or(false),
            autoplay: f["autoplay"].as_bool().unwrap_or(true),
            elems,
            steps,
            controls,
            variants,
            snaps,
            touched,
        }
    }

    pub fn total(&self) -> f64 {
        self.steps.iter().map(|s| s.ms + s.hold).sum()
    }

    /// Time at which step `k`'s tween ends (what a step chip seeks to).
    pub fn step_end(&self, k: usize) -> f64 {
        self.steps
            .iter()
            .take(k)
            .map(|s| s.ms + s.hold)
            .sum::<f64>()
            + self.steps.get(k).map_or(0.0, |s| s.ms)
    }

    /// The step whose caption shows at `t`: the last one whose tween has ended (None before the first).
    pub fn caption_step(&self, t: f64) -> Option<usize> {
        (0..self.steps.len())
            .rev()
            .find(|&k| self.step_end(k) <= t + 1e-6)
    }

    /// The step whose window contains `t`, or None before the first step starts.
    pub fn step_at(&self, t: f64) -> Option<usize> {
        if t <= 0.0 || self.steps.is_empty() {
            return None;
        }
        let mut c = 0.0;
        for (k, s) in self.steps.iter().enumerate() {
            c += s.ms + s.hold;
            if t < c {
                return Some(k);
            }
        }
        Some(self.steps.len() - 1)
    }

    /// S(k): base props with steps 0..=k applied (k = -1 is the base).
    pub fn state_after(&self, k: isize) -> Vec<Props> {
        self.snaps[(k + 1).clamp(0, self.steps.len() as isize) as usize].clone()
    }

    /// The picture at time `t`. With `tween` false (reduced motion) step changes jump.
    pub fn state(&self, t: f64, tween: bool) -> Vec<Props> {
        if t <= 0.0 {
            return self.snaps[0].clone();
        }
        let mut c = 0.0;
        for (k, s) in self.steps.iter().enumerate() {
            if t < c + s.ms + s.hold {
                let (prev, next) = (&self.snaps[k], &self.snaps[k + 1]);
                if !tween || t >= c + s.ms || s.ms <= 0.0 {
                    return next.clone();
                }
                let e = ease((t - c) / s.ms);
                return (0..next.len())
                    .map(|i| {
                        if self.touched[k][i] {
                            lerp(&prev[i], &next[i], e)
                        } else {
                            next[i].clone()
                        }
                    })
                    .collect();
            }
            c += s.ms + s.hold;
        }
        self.snaps[self.steps.len()].clone()
    }

    pub fn variant_key(&self, values: &[String]) -> String {
        self.controls
            .iter()
            .zip(values)
            .map(|(c, v)| format!("{}={}", c.key, v))
            .collect::<Vec<_>>()
            .join("&")
    }

    /// Overlay a variant's sets on a state.
    pub fn overlay(&self, st: &[Props], key: &str) -> Vec<Props> {
        let mut out = st.to_vec();
        if let Some(set) = self.variants.get(key) {
            apply(&self.elems, &mut out, set);
        }
        out
    }
}

fn apply(elems: &[Elem], st: &mut [Props], set: &HashMap<String, Props>) {
    for (i, e) in elems.iter().enumerate() {
        if let Some(p) = set.get(&e.id) {
            for (k, v) in p {
                st[i].insert(k.clone(), v.clone());
            }
        }
    }
}

const NUMERIC: [&str; 14] = [
    "x", "y", "w", "h", "r", "size", "opacity", "progress", "max", "pad", "width", "value",
    "values", "rect",
];

/// Tween two prop sets: numbers (and equal-length number arrays) interpolate, the rest switch at 0.5.
pub fn lerp(a: &Props, b: &Props, e: f64) -> Props {
    let mut out = Props::new();
    for k in a.keys().chain(b.keys()) {
        if out.contains_key(k) {
            continue;
        }
        let v = match (a.get(k), b.get(k)) {
            (Some(x), Some(y)) if NUMERIC.contains(&k.as_str()) => match (x, y) {
                (Value::Number(p), Value::Number(q)) => {
                    let (p, q) = (p.as_f64().unwrap_or(0.0), q.as_f64().unwrap_or(0.0));
                    Value::from(p + (q - p) * e)
                }
                (Value::Array(p), Value::Array(q))
                    if p.len() == q.len() && p.iter().chain(q).all(Value::is_number) =>
                {
                    Value::Array(
                        p.iter()
                            .zip(q)
                            .map(|(p, q)| {
                                let (p, q) = (p.as_f64().unwrap_or(0.0), q.as_f64().unwrap_or(0.0));
                                Value::from(p + (q - p) * e)
                            })
                            .collect(),
                    )
                }
                _ => {
                    if e < 0.5 {
                        x.clone()
                    } else {
                        y.clone()
                    }
                }
            },
            (Some(x), Some(y)) => {
                if e < 0.5 {
                    x.clone()
                } else {
                    y.clone()
                }
            }
            (Some(x), None) => x.clone(),
            (None, Some(_)) if e < 0.5 => continue,
            (None, Some(y)) => y.clone(),
            (None, None) => continue,
        };
        out.insert(k.clone(), v);
    }
    out
}

// ---------------- geometry ----------------

fn num(p: &Props, k: &str, d: f64) -> f64 {
    p.get(k).and_then(Value::as_f64).unwrap_or(d)
}
fn text(p: &Props, k: &str) -> String {
    match p.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}
fn token_w(p: &Props) -> f64 {
    p.get("w").and_then(Value::as_f64).unwrap_or_else(|| {
        text(p, "text").chars().count() as f64 * 0.62 * num(p, "size", 13.0) + 16.0
    })
}

/// An element's rectangle (x, y, w, h) in view units, for arrows and highlights.
pub fn rect(prim: &str, p: &Props, by_id: &dyn Fn(&str) -> Option<[f64; 4]>) -> [f64; 4] {
    match prim {
        "token" => [
            num(p, "x", 0.0),
            num(p, "y", 0.0),
            token_w(p),
            num(p, "h", 26.0),
        ],
        "label" => {
            let size = num(p, "size", 12.0);
            let w = text(p, "text").chars().count() as f64 * 0.55 * size;
            let x = num(p, "x", 0.0);
            let x = match p.get("align").and_then(Value::as_str) {
                Some("center") => x - w / 2.0,
                Some("right") => x - w,
                _ => x,
            };
            [x, num(p, "y", 0.0) - size / 2.0, w, size]
        }
        "highlight" => {
            let pad = num(p, "pad", 6.0);
            let r = if let Some(a) = p.get("rect").and_then(Value::as_array) {
                let f = |i: usize| a.get(i).and_then(Value::as_f64).unwrap_or(0.0);
                [f(0), f(1), f(2), f(3)]
            } else {
                p.get("target")
                    .and_then(Value::as_str)
                    .and_then(by_id)
                    .unwrap_or([0.0; 4])
            };
            [r[0] - pad, r[1] - pad, r[2] + 2.0 * pad, r[3] + 2.0 * pad]
        }
        _ => [
            num(p, "x", 0.0),
            num(p, "y", 0.0),
            num(p, "w", 0.0),
            num(p, "h", 0.0),
        ],
    }
}

/// Where the segment from the centre of `r` towards `toward` leaves `r` grown by `grow`.
fn clip(r: [f64; 4], toward: (f64, f64), grow: f64) -> (f64, f64) {
    let c = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    let (dx, dy) = (toward.0 - c.0, toward.1 - c.1);
    let (hw, hh) = (r[2] / 2.0 + grow, r[3] / 2.0 + grow);
    let sx = if dx.abs() > 1e-9 {
        hw / dx.abs()
    } else {
        f64::INFINITY
    };
    let sy = if dy.abs() > 1e-9 {
        hh / dy.abs()
    } else {
        f64::INFINITY
    };
    let s = sx.min(sy).min(1.0);
    (c.0 + dx * s, c.1 + dy * s)
}

/// The polyline of an arrow after clipping, in view units.
pub fn arrow_points(p: &Props, by_id: &dyn Fn(&str) -> Option<[f64; 4]>) -> Vec<(f64, f64)> {
    if let Some(pts) = p.get("points").and_then(Value::as_array) {
        return pts
            .iter()
            .filter_map(|q| Some((q.get(0)?.as_f64()?, q.get(1)?.as_f64()?)))
            .collect();
    }
    enum End {
        R([f64; 4]),
        P((f64, f64)),
    }
    let end = |v: Option<&Value>| -> Option<End> {
        match v? {
            Value::String(id) => by_id(id).map(End::R),
            Value::Array(a) => Some(End::P((a.first()?.as_f64()?, a.get(1)?.as_f64()?))),
            _ => None,
        }
    };
    let (Some(a), Some(b)) = (end(p.get("from")), end(p.get("to"))) else {
        return vec![];
    };
    let centre = |e: &End| match e {
        End::R(r) => (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0),
        End::P(q) => *q,
    };
    let (ca, cb) = (centre(&a), centre(&b));
    let s = match &a {
        End::R(r) => clip(*r, cb, 4.0),
        End::P(q) => *q,
    };
    let e = match &b {
        End::R(r) => clip(*r, ca, 4.0),
        End::P(q) => *q,
    };
    vec![s, e]
}

/// The first `progress` of a polyline's length.
pub fn partial(pts: &[(f64, f64)], progress: f64) -> Vec<(f64, f64)> {
    if pts.len() < 2 || progress <= 0.0 {
        return vec![];
    }
    let segs: Vec<f64> = pts
        .windows(2)
        .map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt())
        .collect();
    let mut left = segs.iter().sum::<f64>() * progress.min(1.0);
    let mut out = vec![pts[0]];
    for (i, l) in segs.iter().enumerate() {
        if left >= *l {
            out.push(pts[i + 1]);
            left -= l;
        } else {
            let f = if *l > 0.0 { left / l } else { 0.0 };
            out.push((
                pts[i].0 + (pts[i + 1].0 - pts[i].0) * f,
                pts[i].1 + (pts[i + 1].1 - pts[i].1) * f,
            ));
            break;
        }
    }
    out
}

// ---------------- painting ----------------

fn with_alpha(c: Rgba, a: f64) -> Hsla {
    let mut h: Hsla = c.into();
    h.a *= a.clamp(0.0, 1.0) as f32;
    h
}

struct Painter<'a> {
    origin: (f32, f32),
    s: f32,
    dark: bool,
    ui_font: &'a Font,
}

impl Painter<'_> {
    fn pt(&self, x: f64, y: f64) -> gpui::Point<Pixels> {
        point(
            px(self.origin.0 + x as f32 * self.s),
            px(self.origin.1 + y as f32 * self.s),
        )
    }
    fn bounds(&self, r: [f64; 4]) -> Bounds<Pixels> {
        Bounds::new(
            self.pt(r[0], r[1]),
            size(px(r[2] as f32 * self.s), px(r[3] as f32 * self.s)),
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn text(
        &self,
        s: &str,
        x: f64,
        mid_y: f64,
        size: f64,
        weight: f64,
        mono: bool,
        color: Hsla,
        align: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        if s.is_empty() || color.a <= 0.001 {
            return;
        }
        let s = s.replace('\n', " ");
        let mut f = if mono {
            font(mono_family())
        } else {
            self.ui_font.clone()
        };
        f.weight = FontWeight(weight as f32);
        let fs = px(size as f32 * self.s);
        let run = TextRun {
            len: s.len(),
            font: f,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(s.into(), fs, &[run], None);
        let w = f32::from(line.width());
        let lh = fs * 1.25;
        let x0 = self.origin.0 + x as f32 * self.s
            - match align {
                "center" => w / 2.0,
                "right" => w,
                _ => 0.0,
            };
        let y0 = self.origin.1 + mid_y as f32 * self.s - f32::from(lh) / 2.0;
        let _ = line.paint(point(px(x0), px(y0)), lh, TextAlign::Left, None, window, cx);
    }
    fn stroke(
        &self,
        pts: &[(f64, f64)],
        width: f64,
        dashed: bool,
        color: Hsla,
        window: &mut Window,
    ) {
        if pts.len() < 2 {
            return;
        }
        let mut b = PathBuilder::stroke(px(width as f32 * self.s));
        if dashed {
            b = b.dash_array(&[px(5.0 * self.s), px(4.0 * self.s)]);
        }
        b.move_to(self.pt(pts[0].0, pts[0].1));
        for q in &pts[1..] {
            b.line_to(self.pt(q.0, q.1));
        }
        if let Ok(path) = b.build() {
            window.paint_path(path, color);
        }
    }
    fn head(&self, from: (f64, f64), tip: (f64, f64), color: Hsla, window: &mut Window) {
        let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
        let l = (dx * dx + dy * dy).sqrt();
        if l < 1e-6 {
            return;
        }
        let (ux, uy) = (dx / l, dy / l);
        let (bx, by) = (tip.0 - ux * 7.0, tip.1 - uy * 7.0);
        let mut b = PathBuilder::fill();
        b.add_polygon(
            &[
                self.pt(tip.0, tip.1),
                self.pt(bx - uy * 4.0, by + ux * 4.0),
                self.pt(bx + uy * 4.0, by - ux * 4.0),
            ],
            true,
        );
        if let Ok(path) = b.build() {
            window.paint_path(path, color);
        }
    }
}

/// Paint one evaluated frame of `scene` into `bounds` (already sized to view × scale).
pub fn paint(
    scene: &Scene,
    st: &[Props],
    bounds: Bounds<Pixels>,
    dark: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let s = f32::from(bounds.size.width) / scene.view.0 as f32;
    let ui_font = window.text_style().font();
    let p = Painter {
        origin: (f32::from(bounds.origin.x), f32::from(bounds.origin.y)),
        s,
        dark,
        ui_font: &ui_font,
    };
    // Rectangles of every element first, so arrows and highlights can refer to any of them.
    let mut rects: HashMap<&str, [f64; 4]> = HashMap::new();
    for (e, props) in scene.elems.iter().zip(st) {
        if e.prim != "arrow" && e.prim != "highlight" {
            rects.insert(e.id.as_str(), rect(&e.prim, props, &|_| None));
        }
    }
    let by_id = |id: &str| rects.get(id).copied();
    for (e, props) in scene.elems.iter().zip(st) {
        let op = num(props, "opacity", 1.0);
        if op <= 0.001 {
            continue;
        }
        let tn = props.get("tone").and_then(Value::as_str);
        match e.prim.as_str() {
            "box" => {
                let tone_name = tn.unwrap_or("muted");
                let c = tone(tone_name, dark);
                let r = rect("box", props, &by_id);
                let fill = props.get("fill").and_then(Value::as_str).unwrap_or("soft");
                let bg: Hsla = match fill {
                    "solid" => with_alpha(c, op),
                    "none" => with_alpha(c, 0.0),
                    _ => with_alpha(c, 0.14 * op),
                };
                let bw = if tone_name == "accent" { 1.8 } else { 1.0 };
                window.paint_quad(quad(
                    p.bounds(r),
                    px(num(props, "r", 6.0) as f32 * s),
                    bg,
                    px(bw * s),
                    with_alpha(c, op),
                    BorderStyle::Solid,
                ));
                let size = num(props, "size", 13.0);
                let ink = if fill == "solid" {
                    panel(dark)
                } else {
                    tone("text", dark)
                };
                let sub = text(props, "sub");
                let cx_ = r[0] + r[2] / 2.0;
                let cy = r[1] + r[3] / 2.0;
                if sub.is_empty() {
                    p.text(
                        &text(props, "text"),
                        cx_,
                        cy,
                        size,
                        600.0,
                        false,
                        with_alpha(ink, op),
                        "center",
                        window,
                        cx,
                    );
                } else {
                    p.text(
                        &text(props, "text"),
                        cx_,
                        cy - size * 0.5,
                        size,
                        600.0,
                        false,
                        with_alpha(ink, op),
                        "center",
                        window,
                        cx,
                    );
                    p.text(
                        &sub,
                        cx_,
                        cy + size * 0.6,
                        size * 0.82,
                        400.0,
                        false,
                        with_alpha(
                            if fill == "solid" {
                                panel(dark)
                            } else {
                                tone("muted", dark)
                            },
                            op,
                        ),
                        "center",
                        window,
                        cx,
                    );
                }
            }
            "token" => {
                let tone_name = tn.unwrap_or("text");
                let c = tone(tone_name, dark);
                let r = rect("token", props, &by_id);
                let bg = if tone_name == "text" {
                    with_alpha(panel2(dark), op)
                } else {
                    with_alpha(c, 0.14 * op)
                };
                window.paint_quad(quad(
                    p.bounds(r),
                    px(6.0 * s),
                    bg,
                    px(s),
                    with_alpha(c, op),
                    BorderStyle::Solid,
                ));
                p.text(
                    &text(props, "text"),
                    r[0] + r[2] / 2.0,
                    r[1] + r[3] / 2.0,
                    num(props, "size", 13.0),
                    500.0,
                    true,
                    with_alpha(c, op),
                    "center",
                    window,
                    cx,
                );
            }
            "label" => {
                let size = num(props, "size", 12.0);
                let align = props.get("align").and_then(Value::as_str).unwrap_or("left");
                let mono = props.get("mono").and_then(Value::as_bool).unwrap_or(false);
                p.text(
                    &text(props, "text"),
                    num(props, "x", 0.0),
                    num(props, "y", 0.0),
                    size,
                    num(props, "weight", 400.0),
                    mono,
                    with_alpha(tone(tn.unwrap_or("text"), dark), op),
                    align,
                    window,
                    cx,
                );
            }
            "highlight" => {
                let c = tone(tn.unwrap_or("accent"), dark);
                let r = rect("highlight", props, &by_id);
                window.paint_quad(quad(
                    p.bounds(r),
                    px(8.0 * s),
                    with_alpha(c, 0.12 * op),
                    px(1.8 * s),
                    with_alpha(c, op),
                    BorderStyle::Solid,
                ));
            }
            "arrow" => {
                let c = with_alpha(tone(tn.unwrap_or("muted"), dark), op);
                let pts = arrow_points(props, &by_id);
                let drawn = partial(&pts, num(props, "progress", 1.0));
                let dashed = props
                    .get("dashed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                p.stroke(&drawn, num(props, "width", 1.5), dashed, c, window);
                if drawn.len() >= 2 && props.get("head").and_then(Value::as_bool).unwrap_or(true) {
                    let n = drawn.len();
                    p.head(drawn[n - 2], drawn[n - 1], c, window);
                }
                let label = text(props, "label");
                if !label.is_empty() && pts.len() >= 2 {
                    let full = partial(&pts, 0.5);
                    if let Some(m) = full.last() {
                        p.text(
                            &label,
                            m.0,
                            m.1 - 8.0,
                            11.0,
                            400.0,
                            false,
                            with_alpha(tone("muted", dark), op),
                            "center",
                            window,
                            cx,
                        );
                    }
                }
            }
            "bars" => paint_bars(&p, props, op, tn, window, cx),
            _ => {}
        }
    }
}

fn paint_bars(
    p: &Painter,
    props: &Props,
    op: f64,
    tn: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) {
    let dark = p.dark;
    let r = [
        num(props, "x", 0.0),
        num(props, "y", 0.0),
        num(props, "w", 0.0),
        num(props, "h", 0.0),
    ];
    let values: Vec<f64> = props
        .get("values")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
        .unwrap_or_default();
    if values.is_empty() {
        return;
    }
    let labels: Vec<String> = props
        .get("labels")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|v| v.as_str().unwrap_or("").to_string())
                .collect()
        })
        .unwrap_or_default();
    let tones: Vec<Option<String>> = props
        .get("tones")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let max = props
        .get("max")
        .and_then(Value::as_f64)
        .unwrap_or_else(|| values.iter().cloned().fold(f64::MIN, f64::max))
        .max(1e-9);
    let base_tone = tn.unwrap_or("blue");
    let decimals = num(props, "format", 2.0).clamp(0.0, 6.0) as usize;
    let show = props
        .get("showValues")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let horiz = props.get("orient").and_then(Value::as_str) == Some("h");
    let n = values.len() as f64;
    let muted = with_alpha(tone("muted", dark), op);
    let ext = if horiz { r[3] } else { r[2] };
    let slot = ext / n;
    let gap = slot * 0.22;
    for (i, v) in values.iter().enumerate() {
        let tname = tones
            .get(i)
            .cloned()
            .flatten()
            .unwrap_or_else(|| base_tone.to_string());
        let c = tone(&tname, dark);
        let frac = (v / max).clamp(0.0, 1.0);
        let a = i as f64 * slot + gap / 2.0;
        let bar = if horiz {
            [r[0], r[1] + a, r[2] * frac, slot - gap]
        } else {
            [
                r[0] + a,
                r[1] + r[3] * (1.0 - frac),
                slot - gap,
                r[3] * frac,
            ]
        };
        window.paint_quad(quad(
            p.bounds(bar),
            px(3.0 * p.s),
            with_alpha(c, 0.85 * op),
            px(0.),
            with_alpha(c, 0.0),
            BorderStyle::Solid,
        ));
        let vt = format!("{:.*}", decimals, v);
        if show {
            if horiz {
                p.text(
                    &vt,
                    bar[0] + bar[2] + 6.0,
                    bar[1] + bar[3] / 2.0,
                    11.0,
                    400.0,
                    true,
                    with_alpha(tone("text", dark), op),
                    "left",
                    window,
                    cx,
                );
            } else {
                p.text(
                    &vt,
                    bar[0] + bar[2] / 2.0,
                    bar[1] - 9.0,
                    11.0,
                    400.0,
                    true,
                    with_alpha(tone("text", dark), op),
                    "center",
                    window,
                    cx,
                );
            }
        }
        if let Some(l) = labels.get(i) {
            if horiz {
                p.text(
                    l,
                    r[0] - 8.0,
                    bar[1] + bar[3] / 2.0,
                    11.0,
                    400.0,
                    false,
                    muted,
                    "right",
                    window,
                    cx,
                );
            } else {
                p.text(
                    l,
                    bar[0] + bar[2] / 2.0,
                    r[1] + r[3] + 12.0,
                    11.0,
                    400.0,
                    false,
                    muted,
                    "center",
                    window,
                    cx,
                );
            }
        }
    }
    if let Some(rf) = props.get("ref").and_then(Value::as_object) {
        let v = rf.get("value").and_then(Value::as_f64).unwrap_or(0.0);
        let c = with_alpha(
            tone(
                rf.get("tone").and_then(Value::as_str).unwrap_or("muted"),
                dark,
            ),
            op,
        );
        let f = (v / max).clamp(0.0, 1.0);
        let line = if horiz {
            vec![(r[0] + r[2] * f, r[1]), (r[0] + r[2] * f, r[1] + r[3])]
        } else {
            vec![
                (r[0], r[1] + r[3] * (1.0 - f)),
                (r[0] + r[2], r[1] + r[3] * (1.0 - f)),
            ]
        };
        p.stroke(&line, 1.2, true, c, window);
        let lab = rf.get("label").and_then(Value::as_str).unwrap_or("");
        if horiz {
            p.text(
                lab,
                line[0].0 + 4.0,
                r[1] - 7.0,
                11.0,
                400.0,
                false,
                c,
                "left",
                window,
                cx,
            );
        } else {
            p.text(
                lab,
                r[0] + r[2],
                line[0].1 - 8.0,
                11.0,
                400.0,
                false,
                c,
                "right",
                window,
                cx,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fig() -> Value {
        json!({
            "id": "t", "kind": "scene", "view": [200, 100], "hold": 100,
            "elements": [
                {"id": "a", "box": {"x": 0, "y": 0, "w": 40, "h": 20, "text": "a"}},
                {"id": "b", "box": {"x": 100, "y": 0, "w": 40, "h": 20, "text": "b"}},
                {"id": "ar", "arrow": {"from": "a", "to": "b", "progress": 0}},
                {"id": "bars", "bars": {"x": 0, "y": 50, "w": 100, "h": 40, "values": [1, 2]}}
            ],
            "steps": [
                {"label": "one", "ms": 200, "set": {"ar": {"progress": 1}, "a": {"tone": "accent"}}},
                {"label": "two", "ms": 100, "hold": 0, "set": {"b": {"x": 150}}}
            ],
            "controls": [{"key": "p", "type": "seg", "label": "p", "options": ["1", "2"], "value": "1"}],
            "variants": {"p=1": {"set": {}}, "p=2": {"set": {"bars": {"values": [3, 4]}}}}
        })
    }

    #[test]
    fn ease_is_smiley_quad() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert!((ease(0.25) - 0.125).abs() < 1e-12);
        assert!((ease(0.5) - 0.5).abs() < 1e-12);
        assert!((ease(0.75) - 0.875).abs() < 1e-12);
    }

    #[test]
    fn timeline_tweens_and_holds() {
        let s = Scene::from_json(&fig());
        assert_eq!(s.total(), 400.0);
        assert_eq!(s.step_end(0), 200.0);
        assert_eq!(s.step_end(1), 400.0);
        assert_eq!(s.step_at(0.0), None);
        assert_eq!(s.step_at(250.0), Some(0));
        assert_eq!(s.step_at(301.0), Some(1));
        assert_eq!(s.caption_step(100.0), None);
        assert_eq!(s.caption_step(200.0), Some(0));
        assert_eq!(s.caption_step(350.0), Some(0));
        assert_eq!(s.caption_step(400.0), Some(1));
        // Halfway through step one: progress eased 0.5, tone switched at u = 0.5.
        let st = s.state(100.0, true);
        assert!((st[2]["progress"].as_f64().unwrap() - 0.5).abs() < 1e-9);
        assert_eq!(st[0]["tone"], "accent");
        let st = s.state(50.0, true);
        assert!(st[0].get("tone").is_none());
        // During the hold the step's state is shown; reduced motion jumps.
        assert_eq!(s.state(250.0, true)[2]["progress"].as_f64(), Some(1.0));
        assert_eq!(s.state(1.0, false)[2]["progress"].as_f64(), Some(1.0));
        // Past the end: the last state.
        assert_eq!(s.state(1e9, true)[1]["x"].as_f64(), Some(150.0));
    }

    #[test]
    fn variants_overlay_and_tween() {
        let s = Scene::from_json(&fig());
        assert_eq!(s.variant_key(&["2".into()]), "p=2");
        let st = s.state(0.0, true);
        let a = s.overlay(&st, "p=1");
        let b = s.overlay(&st, "p=2");
        let mid = lerp(&a[3], &b[3], 0.5);
        assert_eq!(mid["values"], json!([2.0, 3.0]));
    }

    #[test]
    fn arrows_clip_to_edges_and_draw_partially() {
        let r = |id: &str| match id {
            "a" => Some([0.0, 0.0, 40.0, 20.0]),
            "b" => Some([100.0, 0.0, 40.0, 20.0]),
            _ => None,
        };
        let p = json!({"from": "a", "to": "b"});
        let pts = arrow_points(p.as_object().unwrap(), &r);
        assert_eq!(pts, vec![(44.0, 10.0), (96.0, 10.0)]);
        let half = partial(&pts, 0.5);
        assert_eq!(half.last(), Some(&(70.0, 10.0)));
        assert!(partial(&pts, 0.0).is_empty());
        let lab = json!({"x": 100, "y": 10, "text": "abcd", "size": 10, "align": "center"});
        assert_eq!(
            rect("label", lab.as_object().unwrap(), &r),
            [89.0, 5.0, 22.0, 10.0]
        );
    }
}

/// Writes the desktop's scene states for `scripts/learn_anim_check.mjs`, which compares them with the Web's.
/// `NAFS_SCENE_SAMPLES` = `[{fig, times, keys}]`; `NAFS_SCENE_OUT` gets `[{states, caps, overlays, us}]`.
#[cfg(test)]
mod golden {
    use super::*;
    use serde_json::json;

    fn by_id(sc: &Scene, st: &[Props]) -> Value {
        Value::Object(
            sc.elems
                .iter()
                .zip(st)
                .map(|(e, p)| (e.id.clone(), Value::Object(p.clone())))
                .collect(),
        )
    }

    #[test]
    #[ignore = "run by scripts/learn_anim_check.mjs"]
    fn scene_golden_dump() {
        let Ok(inp) = std::env::var("NAFS_SCENE_SAMPLES") else {
            return;
        };
        let out = std::env::var("NAFS_SCENE_OUT").unwrap();
        let samples: Vec<Value> =
            serde_json::from_str(&std::fs::read_to_string(inp).unwrap()).unwrap();
        let res: Vec<Value> = samples
            .iter()
            .map(|s| {
                let sc = Scene::from_json(&s["fig"]);
                let times: Vec<f64> = s["times"].as_array().unwrap().iter().filter_map(Value::as_f64).collect();
                let t0 = std::time::Instant::now();
                let states: Vec<Value> = times.iter().map(|&t| by_id(&sc, &sc.state(t, true))).collect();
                let us = t0.elapsed().as_secs_f64() * 1e6 / times.len().max(1) as f64;
                let caps: Vec<i64> = times
                    .iter()
                    .map(|&t| sc.caption_step(t).map_or(-1, |k| k as i64))
                    .collect();
                let end = sc.state(sc.total(), true);
                let overlays: Map<String, Value> = s["keys"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|k| (k.to_string(), by_id(&sc, &sc.overlay(&end, k))))
                    .collect();
                json!({ "total": sc.total(), "states": states, "caps": caps, "overlays": overlays, "us": us })
            })
            .collect();
        std::fs::write(out, serde_json::to_string(&res).unwrap()).unwrap();
    }
}
