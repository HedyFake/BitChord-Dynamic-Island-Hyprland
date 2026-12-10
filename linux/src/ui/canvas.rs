//! A widget that draws itself with a closure, through GSK render nodes (the
//! GPU path), never cairo. Lyrics, the mesh, the island pill and the morph
//! overlay are all one of these.
//!
//! It animates only while asked to: `animate(true)` attaches a frame-clock
//! tick, `animate(false)` drops it, so a settled screen costs nothing.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::{Cell, RefCell};

pub type DrawFn = Box<dyn Fn(&Canvas, &gtk::Snapshot, f32, f32)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        pub draw: RefCell<Option<DrawFn>>,
        pub tick: RefCell<Option<gtk::TickCallbackId>>,
        pub before_frame: RefCell<Option<std::rc::Rc<dyn Fn(&super::Canvas)>>>,
        pub min: Cell<(i32, i32)>,
        pub nat: Cell<(i32, i32)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "BcCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Canvas {}

    impl WidgetImpl for Canvas {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            if let Some(f) = self.draw.borrow().as_ref() {
                f(&obj, snapshot, w, h);
            }
        }

        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let (min, nat) = (self.min.get(), self.nat.get());
            match orientation {
                gtk::Orientation::Horizontal => (min.0, nat.0.max(min.0), -1, -1),
                _ => (min.1, nat.1.max(min.1), -1, -1),
            }
        }
    }
}

glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Canvas {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Canvas {
    pub fn new(draw: impl Fn(&Canvas, &gtk::Snapshot, f32, f32) + 'static) -> Self {
        let c = Self::default();
        c.set_draw(draw);
        c
    }

    pub fn set_draw(&self, draw: impl Fn(&Canvas, &gtk::Snapshot, f32, f32) + 'static) {
        *self.imp().draw.borrow_mut() = Some(Box::new(draw));
        self.queue_draw();
    }

    pub fn set_min_size(&self, w: i32, h: i32) {
        self.imp().min.set((w, h));
        self.queue_resize();
    }

    pub fn set_natural_size(&self, w: i32, h: i32) {
        self.imp().nat.set((w, h));
        self.queue_resize();
    }

    /// Runs on each animation frame, before layout and drawing.
    pub fn set_before_frame(&self, f: impl Fn(&Canvas) + 'static) {
        *self.imp().before_frame.borrow_mut() = Some(std::rc::Rc::new(f));
    }

    /// Redraws on every frame while `on`.
    pub fn animate(&self, on: bool) {
        let imp = self.imp();
        if on {
            if imp.tick.borrow().is_none() {
                let id = self.add_tick_callback(|w, _| {
                    // Widget changes (sizes, opacity, visibility) belong here,
                    // before layout, never inside the draw itself.
                    let hook = w.imp().before_frame.borrow().clone();
                    if let Some(f) = hook {
                        f(w);
                    }
                    w.queue_draw();
                    glib::ControlFlow::Continue
                });
                *imp.tick.borrow_mut() = Some(id);
            }
        } else if let Some(id) = imp.tick.borrow_mut().take() {
            id.remove();
        }
    }

    pub fn is_animating(&self) -> bool {
        self.imp().tick.borrow().is_some()
    }
}

// ── Drawing helpers ─────────────────────────────────────────────────────────

use gtk::{gdk, graphene, gsk};

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> graphene::Rect {
    graphene::Rect::new(x, y, w.max(0.0), h.max(0.0))
}

pub fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> gsk::RoundedRect {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    gsk::RoundedRect::from_rect(rect(x, y, w, h), r)
}

pub fn fill_rounded(s: &gtk::Snapshot, x: f32, y: f32, w: f32, h: f32, r: f32, color: &gdk::RGBA) {
    s.push_rounded_clip(&rounded(x, y, w, h, r));
    s.append_color(color, &rect(x, y, w, h));
    s.pop();
}

pub fn rgba(r: f32, g: f32, b: f32, a: f32) -> gdk::RGBA {
    gdk::RGBA::new(r, g, b, a)
}

pub fn white(a: f32) -> gdk::RGBA {
    gdk::RGBA::new(1.0, 1.0, 1.0, a)
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// CSS-style cubic-bezier easing, solved for x by Newton iteration.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let bez = |a: f32, b: f32, u: f32| 3.0 * a * u * (1.0 - u).powi(2) + 3.0 * b * u * u * (1.0 - u) + u * u * u;
    let dbez = |a: f32, b: f32, u: f32| 3.0 * a * (1.0 - u).powi(2) + 6.0 * (b - a) * u * (1.0 - u) + 3.0 * (1.0 - b) * u * u;
    let mut u = t;
    for _ in 0..8 {
        let x = bez(x1, x2, u) - t;
        let d = dbez(x1, x2, u);
        if d.abs() < 1e-5 {
            break;
        }
        u = (u - x / d).clamp(0.0, 1.0);
    }
    bez(y1, y2, u)
}

/// The lyrics handover curve from the phone build: away quickly, in softly.
pub fn lyric_ease(t: f32) -> f32 {
    cubic_bezier(0.41, 0.0, 0.12, 0.99, t)
}

/// A simple time-based tween the frame callbacks advance.
#[derive(Clone, Copy, Debug)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub start: i64,
    pub duration_us: i64,
}

impl Tween {
    pub fn settled(v: f32) -> Self {
        Self { from: v, to: v, start: 0, duration_us: 1 }
    }

    pub fn value(&self, now: i64, ease: fn(f32) -> f32) -> f32 {
        let t = ((now - self.start) as f32 / self.duration_us.max(1) as f32).clamp(0.0, 1.0);
        lerp(self.from, self.to, ease(t))
    }

    pub fn done(&self, now: i64) -> bool {
        now - self.start >= self.duration_us
    }

    /// Retargets from wherever the tween is now.
    pub fn retarget(&mut self, to: f32, now: i64, duration_ms: i64, ease: fn(f32) -> f32) {
        if (self.to - to).abs() < f32::EPSILON {
            return;
        }
        self.from = self.value(now, ease);
        self.to = to;
        self.start = now;
        self.duration_us = duration_ms * 1000;
    }
}

pub fn now_us() -> i64 {
    glib::monotonic_time()
}
