//! The window ⇄ island morph, as a two-stage snapshot flight — the same
//! choreography as the Windows 1.9.2 build.
//!
//! Hiding: the window is photographed and hidden at once; the photograph
//! shrinks in place at the centre of the screen (400 ms), flies to the island
//! (400 ms), and crossfades into the real pill (150 ms). Showing runs it
//! backwards: the pill photograph drops to the centre, grows to the window's
//! bounds, and the real window takes over.
//!
//! The photograph flies on a full-screen, click-through overlay layer, so the
//! real window is never resized frame by frame.

use super::canvas::{self, Canvas};
use crate::hypr::Rect;
use gtk::prelude::*;
use gtk::{cairo, gdk, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::RefCell;
use std::rc::Rc;

pub const NAMESPACE: &str = "bitchord-morph";
const STAGE_ONE_MS: i64 = 400;
const STAGE_TWO_MS: i64 = 400;
const CROSSFADE_MS: i64 = 150;

#[derive(Clone, Copy)]
struct Stage {
    from: Rect,
    to: Rect,
    r_from: f32,
    r_to: f32,
    start: i64,
    duration: i64,
}

struct Flight {
    image: gdk::Paintable,
    stages: Vec<Stage>,
    fade_start: Option<i64>,
    /// Runs once the photograph has landed (before the crossfade).
    on_landed: Option<Box<dyn FnOnce()>>,
    on_done: Option<Box<dyn FnOnce()>>,
}

pub struct Morph {
    window: gtk::Window,
    canvas: Canvas,
    flight: Rc<RefCell<Option<Flight>>>,
}

impl Morph {
    pub fn new(app: &adw::Application) -> Rc<Morph> {
        let window = gtk::Window::builder().application(app).title("BitChord — Morph").decorated(false).build();
        window.add_css_class("morph-window");
        window.init_layer_shell();
        window.set_layer(Layer::Overlay);
        window.set_namespace(Some(NAMESPACE));
        for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(e, true);
        }
        window.set_exclusive_zone(-1);
        window.set_keyboard_mode(KeyboardMode::None);
        let canvas = Canvas::default();
        canvas.set_hexpand(true);
        canvas.set_vexpand(true);
        canvas.set_can_target(false);
        window.set_child(Some(&canvas));
        window.connect_realize(|w| {
            // Click-through: nothing on the overlay takes input.
            if let Some(s) = w.surface() {
                s.set_input_region(Some(&cairo::Region::create()));
            }
        });
        let flight: Rc<RefCell<Option<Flight>>> = Rc::new(RefCell::new(None));
        let morph = Rc::new(Morph { window, canvas, flight });
        let w = Rc::downgrade(&morph);
        morph.canvas.set_draw(move |c, s, _, _| {
            if let Some(m) = w.upgrade() {
                m.draw(c, s);
            }
        });
        morph
    }

    pub fn is_flying(&self) -> bool {
        self.flight.borrow().is_some()
    }

    pub fn set_monitor(&self, connector: Option<&str>) {
        let display = gdk::Display::default();
        let monitor = connector.and_then(|name| super::island::find_monitor(display.as_ref()?, name));
        self.window.set_monitor(monitor.as_ref());
    }

    /// Window → island. `from` is the window, `pill` the standby pill, both in
    /// the monitor's logical pixels.
    pub fn hide_flight(&self, image: gdk::Paintable, from: Rect, pill: Rect, screen: (f64, f64), on_landed: impl FnOnce() + 'static, on_done: impl FnOnce() + 'static) {
        let (sw, sh) = screen;
        let shrunk_w = (from.w * 0.38).max(120.0);
        let shrunk_h = (from.h * 0.38).max(80.0);
        let shrunk = Rect { x: sw / 2.0 - shrunk_w / 2.0, y: sh / 2.0 - shrunk_h / 2.0, w: shrunk_w, h: shrunk_h };
        let now = canvas::now_us();
        let stages = vec![
            Stage { from, to: shrunk, r_from: 12.0, r_to: 18.0, start: now, duration: STAGE_ONE_MS * 1000 },
            Stage { from: shrunk, to: pill, r_from: 18.0, r_to: (pill.h / 2.0) as f32, start: now + STAGE_ONE_MS * 1000, duration: STAGE_TWO_MS * 1000 },
        ];
        self.fly(image, stages, Box::new(on_landed), Box::new(on_done));
    }

    /// Island → window: the pill drops to the centre, then grows to `to`.
    pub fn show_flight(&self, image: gdk::Paintable, pill: Rect, to: Rect, screen: (f64, f64), on_landed: impl FnOnce() + 'static, on_done: impl FnOnce() + 'static) {
        let (sw, sh) = screen;
        let centred = Rect { x: sw / 2.0 - pill.w / 2.0, y: sh / 2.0 - pill.h / 2.0, ..pill };
        let now = canvas::now_us();
        let stages = vec![
            Stage { from: pill, to: centred, r_from: 24.0, r_to: 24.0, start: now, duration: STAGE_ONE_MS * 1000 },
            Stage { from: centred, to, r_from: 24.0, r_to: 12.0, start: now + STAGE_ONE_MS * 1000, duration: STAGE_TWO_MS * 1000 },
        ];
        self.fly(image, stages, Box::new(on_landed), Box::new(on_done));
    }

    fn fly(&self, image: gdk::Paintable, stages: Vec<Stage>, on_landed: Box<dyn FnOnce()>, on_done: Box<dyn FnOnce()>) {
        // A flight already in the air finishes at once in favour of this one.
        if let Some(old) = self.flight.borrow_mut().take() {
            if let Some(f) = old.on_landed {
                f();
            }
            if let Some(f) = old.on_done {
                f();
            }
        }
        *self.flight.borrow_mut() = Some(Flight { image, stages, fade_start: None, on_landed: Some(on_landed), on_done: Some(on_done) });
        self.window.set_visible(true);
        self.canvas.animate(true);
        self.canvas.queue_draw();
    }

    fn draw(&self, c: &Canvas, s: &gtk::Snapshot) {
        let now = canvas::now_us();
        let mut landed = None;
        let mut done = None;
        {
            let mut guard = self.flight.borrow_mut();
            let Some(f) = guard.as_mut() else {
                c.animate(false);
                return;
            };
            let last = *f.stages.last().unwrap();
            let stage = f.stages.iter().rev().find(|st| now >= st.start).copied().unwrap_or(f.stages[0]);
            let t = canvas::ease_in_out_cubic(((now - stage.start) as f32 / stage.duration as f32).clamp(0.0, 1.0));
            let r = lerp_rect(stage.from, stage.to, t);
            let radius = canvas::lerp(stage.r_from, stage.r_to, t);
            let arrived = now >= last.start + last.duration;
            if arrived && f.fade_start.is_none() {
                f.fade_start = Some(now);
                landed = f.on_landed.take();
            }
            let alpha = f.fade_start.map(|fs| 1.0 - ((now - fs) as f32 / (CROSSFADE_MS * 1000) as f32).clamp(0.0, 1.0)).unwrap_or(1.0);
            let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
            s.push_opacity(alpha as f64);
            // A soft shadow under the flying photograph.
            s.append_outset_shadow(&canvas::rounded(x, y, w, h, radius), &canvas::rgba(0.0, 0.0, 0.0, 0.35), 0.0, 8.0, 0.0, 24.0);
            s.push_rounded_clip(&canvas::rounded(x, y, w, h, radius));
            s.save();
            s.translate(&gtk::graphene::Point::new(x, y));
            f.image.snapshot(s.upcast_ref::<gdk::Snapshot>(), w as f64, h as f64);
            s.restore();
            s.pop();
            s.pop();
            if alpha <= 0.0 {
                done = guard.take().and_then(|mut f| f.on_done.take());
            }
        }
        // Showing other windows waits until this frame is drawn.
        if let Some(f) = landed {
            glib::idle_add_local_once(f);
        }
        if let Some(f) = done {
            glib::idle_add_local_once(f);
            c.animate(false);
            let w = self.window.clone();
            glib::idle_add_local_once(move || w.set_visible(false));
        }
    }
}

fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    let t = t as f64;
    Rect { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t, w: a.w + (b.w - a.w) * t, h: a.h + (b.h - a.h) * t }
}
