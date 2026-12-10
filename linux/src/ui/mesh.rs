//! The Apple-Music-style now-playing backdrop from the phone build: four
//! luminous blobs sampled from the cover, as soft radial gradients. Colours
//! crossfade over ~1.4 s on a track change; the blobs drift when there is a
//! reason to (player opening, new track) and then come to rest, so a settled
//! screen costs nothing. "Always moving" keeps them orbiting.

use super::canvas::{self, rect, Canvas};
use crate::palette;
use gtk::prelude::*;
use gtk::{graphene, gsk};
use std::cell::RefCell;
use std::f32::consts::TAU;
use std::rc::Rc;

const CROSSFADE_US: i64 = 1_400_000;
const DRIFT_US: i64 = 8_000_000;

struct State {
    from: [[f32; 3]; 4],
    to: [[f32; 3]; 4],
    fade_start: i64,
    drift_start: i64,
    phase: f32,
    always_moving: bool,
    enabled: bool,
}

#[derive(Clone)]
pub struct Mesh {
    pub canvas: Canvas,
    state: Rc<RefCell<State>>,
}

/// Where each blob rests, as fractions of the backdrop, and how far it roams.
const HOMES: [(f32, f32, f32); 4] = [(0.18, 0.22, 0.10), (0.82, 0.18, 0.12), (0.25, 0.85, 0.11), (0.78, 0.78, 0.09)];

impl Mesh {
    pub fn new() -> Self {
        let state = Rc::new(RefCell::new(State {
            from: palette::FALLBACK,
            to: palette::FALLBACK,
            fade_start: 0,
            drift_start: canvas::now_us(),
            phase: 0.0,
            always_moving: false,
            enabled: true,
        }));
        let canvas = Canvas::default();
        canvas.set_hexpand(true);
        canvas.set_vexpand(true);
        canvas.set_can_target(false);
        let st = state.clone();
        canvas.set_draw(move |c, s, w, h| draw(c, s, w, h, &st));
        let mesh = Mesh { canvas, state };
        let m = mesh.clone();
        mesh.canvas.connect_map(move |_| m.drift());
        let m = mesh.clone();
        mesh.canvas.connect_unmap(move |_| m.canvas.animate(false));
        mesh
    }

    pub fn set_colors(&self, colors: [[f32; 3]; 4]) {
        let now = canvas::now_us();
        {
            let mut s = self.state.borrow_mut();
            s.from = current(&s, now);
            s.to = colors;
            s.fade_start = now;
        }
        self.drift();
    }

    pub fn set_options(&self, enabled: bool, always_moving: bool) {
        {
            let mut s = self.state.borrow_mut();
            s.enabled = enabled;
            s.always_moving = always_moving;
        }
        self.drift();
    }

    /// A reason to move: the blobs set off, then settle.
    pub fn drift(&self) {
        {
            let mut s = self.state.borrow_mut();
            let now = canvas::now_us();
            s.phase = phase(&s, now);
            s.drift_start = now;
        }
        if self.canvas.is_mapped() {
            self.canvas.animate(true);
        }
        self.canvas.queue_draw();
    }
}

fn current(s: &State, now: i64) -> [[f32; 3]; 4] {
    let t = canvas::ease_in_out_cubic(((now - s.fade_start) as f32 / CROSSFADE_US as f32).clamp(0.0, 1.0));
    let mut out = s.to;
    for i in 0..4 {
        for j in 0..3 {
            out[i][j] = canvas::lerp(s.from[i][j], s.to[i][j], t);
        }
    }
    out
}

fn phase(s: &State, now: i64) -> f32 {
    let elapsed = (now - s.drift_start).max(0) as f32;
    if s.always_moving {
        s.phase + elapsed / DRIFT_US as f32 * TAU * 0.25
    } else {
        // Ease out over the drift, so the blobs glide to a stop.
        let t = (elapsed / DRIFT_US as f32).clamp(0.0, 1.0);
        s.phase + (1.0 - (1.0 - t).powi(3)) * TAU * 0.18
    }
}

fn draw(c: &Canvas, s: &gtk::Snapshot, w: f32, h: f32, st: &Rc<RefCell<State>>) {
    let now = canvas::now_us();
    let state = st.borrow();
    let colors = current(&state, now);
    let ph = phase(&state, now);
    let moving = state.always_moving || now - state.drift_start < DRIFT_US || now - state.fade_start < CROSSFADE_US;
    let enabled = state.enabled;
    drop(state);

    let bounds = rect(0.0, 0.0, w, h);
    if !enabled {
        // A still, cheap two-colour wash in the cover's colours.
        s.append_linear_gradient(
            &bounds,
            &graphene::Point::new(0.0, 0.0),
            &graphene::Point::new(w, h),
            &[
                gsk::ColorStop::new(0.0, palette::rgba(scale(colors[0], 0.55), 1.0)),
                gsk::ColorStop::new(1.0, palette::rgba(scale(colors[2], 0.35), 1.0)),
            ],
        );
        s.append_color(&canvas::rgba(0.0, 0.0, 0.0, 0.30), &bounds);
        c.animate(false);
        return;
    }

    // Deep base from the darkest blend, then the blobs over it.
    let base = scale([(colors[0][0] + colors[2][0]) / 2.0, (colors[0][1] + colors[2][1]) / 2.0, (colors[0][2] + colors[2][2]) / 2.0], 0.45);
    s.append_color(&palette::rgba(base, 1.0), &bounds);
    let radius = w.max(h) * 0.75;
    for (k, (hx, hy, roam)) in HOMES.iter().enumerate() {
        let a = ph + k as f32 * TAU / 4.0;
        let cx = (hx + roam * a.cos()) * w;
        let cy = (hy + roam * (a * 1.3).sin()) * h;
        let col = colors[k];
        s.append_radial_gradient(
            &bounds,
            &graphene::Point::new(cx, cy),
            radius,
            radius * 0.85,
            0.0,
            1.0,
            &[
                gsk::ColorStop::new(0.0, palette::rgba(col, 0.95)),
                gsk::ColorStop::new(0.45, palette::rgba(col, 0.45)),
                gsk::ColorStop::new(1.0, palette::rgba(col, 0.0)),
            ],
        );
    }
    // A scrim so white lyrics always read.
    s.append_color(&canvas::rgba(0.0, 0.0, 0.0, 0.26), &bounds);
    if !moving {
        c.animate(false);
    }
}

fn scale(c: [f32; 3], f: f32) -> [f32; 3] {
    [c[0] * f, c[1] * f, c[2] * f]
}
