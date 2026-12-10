//! Lirik mengambang (floating lyrics): the line being sung, on its own
//! wlr-layer-shell surface above every app.
//!
//! The backdrop is fully transparent by default, so only the words show, each
//! with a soft shadow that keeps it readable on any background. Word-synced
//! lines fill with gold as they are sung; the next line waits, smaller, below.
//! Hover for a toolbar (text size, backdrop transparency, lock, hide); drag
//! to move, scroll to resize the text. Locked, the surface takes no input at
//! all and clicks go straight through to the apps below; the island, the
//! tray and Settings unlock it again.

use super::canvas::{self, lyric_ease, rect, white, Canvas, Tween};
use super::lyrics_view::{segments_for, Segment};
use crate::model::plain_text;
use crate::player::{Change, Player};
use gtk::prelude::*;
use gtk::{cairo, gdk, glib, graphene, gsk, pango};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const NAMESPACE: &str = "bitchord-lyrics";
pub const FONT_MIN: f64 = 16.0;
pub const FONT_MAX: f64 = 72.0;
const FONT_STEP: f64 = 2.0;
const NEXT_SCALE: f64 = 0.6;
/// The band the toolbar appears in, above the lyrics.
const TOOLBAR_H: f32 = 38.0;
const TOOLBAR_GAP: f32 = 8.0;
const PAD_X: f32 = 22.0;
const PAD_Y: f32 = 10.0;
const LINE_GAP: f32 = 4.0;
const SWAP_MS: i64 = 420;
const SIZE_MS: i64 = 320;
const HOVER_MS: i64 = 180;
/// A break this long between lines shows the breathing dots.
const GAP_MIN_MS: u64 = 4500;
/// A finished line stays up this long before a break takes over.
const HOLD_MS: u64 = 1500;
/// The backdrop shown while hovering, so the grab area is visible.
const HOVER_BACKDROP: f32 = 0.38;
/// Distance from the bottom of the screen when no position is saved.
const DEFAULT_BOTTOM: f64 = 48.0;

fn sung_color() -> gdk::RGBA {
    // BitChord's gold (#E9C46A).
    gdk::RGBA::new(0.914, 0.769, 0.416, 1.0)
}

fn font(px: f64, weight: pango::Weight) -> pango::FontDescription {
    let mut fd = pango::FontDescription::new();
    fd.set_family("Noto Sans,Inter,SF Pro Display,Cantarell,sans-serif");
    fd.set_weight(weight);
    fd.set_absolute_size(px * pango::SCALE as f64);
    fd
}

/// What the overlay is showing.
#[derive(Clone, PartialEq, Debug)]
enum Shown {
    Nothing,
    /// No synced lyrics: the song's title and artists. Keyed by song id.
    Title(String),
    Line(usize),
    /// An instrumental break, with the line that follows it.
    Gap { start: u64, end: u64, next: Option<usize> },
}

struct Text {
    layout: pango::Layout,
    w: f32,
    h: f32,
}

struct Block {
    shown: Shown,
    main: Option<Text>,
    main_h: f32,
    /// The words of a word-synced line, for the gold fill.
    line: Option<crate::lyrics::Line>,
    segments: Vec<Segment>,
    next: Option<Text>,
}

impl Block {
    /// The content's width and height, which the backdrop hugs.
    fn extent(&self, font_px: f32) -> (f32, f32) {
        if self.shown == Shown::Nothing {
            return (0.0, 0.0);
        }
        let main_w = self.main.as_ref().map(|t| t.w).unwrap_or(font_px * 2.2);
        let next_w = self.next.as_ref().map(|t| t.w).unwrap_or(0.0);
        let h = self.main_h + self.next.as_ref().map(|t| t.h + LINE_GAP).unwrap_or(0.0);
        (main_w.max(next_w), h)
    }
}

struct DragStart {
    cursor: Option<(f64, f64)>,
    left: f64,
    top: f64,
    moved: bool,
}

pub struct FloatingLyrics {
    pub window: gtk::Window,
    player: Rc<Player>,
    canvas: Canvas,
    toolbar: gtk::Box,
    bg_scale: gtk::Scale,
    cur: RefCell<Option<Block>>,
    old: RefCell<Option<Block>>,
    swap: RefCell<Tween>,
    bg_w: RefCell<Tween>,
    bg_h: RefCell<Tween>,
    hover: RefCell<Tween>,
    hovered: Cell<bool>,
    dirty: Cell<bool>,
    hide_timer: RefCell<Option<glib::SourceId>>,
    timer: RefCell<Option<glib::SourceId>>,
    size: Cell<(i32, i32)>,
    font_px: Cell<f64>,
    show_next: Cell<bool>,
    wrap_w: Cell<f32>,
    margins: Cell<(f64, f64)>,
    monitor: RefCell<Option<gdk::Monitor>>,
    drag: RefCell<Option<DragStart>>,
    updating: Cell<bool>,
    on_settings: RefCell<Option<Rc<dyn Fn()>>>,
}

fn text_button(text: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    b.add_css_class("float-button");
    b.set_tooltip_text(Some(tip));
    b.set_valign(gtk::Align::Center);
    b
}

fn icon_button(icon: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.add_css_class("float-button");
    b.set_tooltip_text(Some(tip));
    b.set_valign(gtk::Align::Center);
    b
}

impl FloatingLyrics {
    pub fn new(app: &adw::Application, player: Rc<Player>) -> Rc<FloatingLyrics> {
        let window = gtk::Window::builder()
            .application(app)
            .title("BitChord — Lirik mengambang")
            .decorated(false)
            .resizable(false)
            .build();
        window.add_css_class("float-lyrics-window");
        window.init_layer_shell();
        window.set_layer(Layer::Overlay);
        window.set_namespace(Some(NAMESPACE));
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Left, true);
        // Margins count from the monitor's own edges, bars or not.
        window.set_exclusive_zone(-1);
        window.set_keyboard_mode(KeyboardMode::None);

        let overlay = gtk::Overlay::new();
        let canvas = Canvas::default();
        overlay.set_child(Some(&canvas));

        // ── Toolbar, shown on hover ──────────────────────────────────────
        let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        toolbar.add_css_class("float-toolbar");
        toolbar.set_halign(gtk::Align::Center);
        toolbar.set_valign(gtk::Align::Start);
        toolbar.set_can_target(false);
        let grip = gtk::Image::from_icon_name("list-drag-handle-symbolic");
        grip.add_css_class("float-grip");
        grip.set_tooltip_text(Some("Seret untuk memindahkan"));
        let smaller = text_button("A−", "Perkecil lirik (atau scroll ke bawah)");
        let bigger = text_button("A+", "Perbesar lirik (atau scroll ke atas)");
        let bg_label = gtk::Label::new(Some("Transparan"));
        bg_label.add_css_class("float-label");
        let bg_scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 5.0);
        bg_scale.set_draw_value(false);
        bg_scale.add_css_class("float-scale");
        bg_scale.set_size_request(96, -1);
        bg_scale.set_valign(gtk::Align::Center);
        bg_scale.set_tooltip_text(Some("Transparansi latar: 100% = hanya lirik"));
        let lock = icon_button("changes-prevent-symbolic", "Kunci: klik tembus ke aplikasi di bawah.\nBuka lagi dari poni, ikon baki atau Pengaturan.");
        let close = icon_button("window-close-symbolic", "Sembunyikan lirik mengambang");
        toolbar.append(&grip);
        toolbar.append(&smaller);
        toolbar.append(&bigger);
        toolbar.append(&bg_label);
        toolbar.append(&bg_scale);
        toolbar.append(&lock);
        toolbar.append(&close);
        overlay.add_overlay(&toolbar);
        window.set_child(Some(&overlay));

        let me = Rc::new(FloatingLyrics {
            window,
            player: player.clone(),
            canvas: canvas.clone(),
            toolbar,
            bg_scale: bg_scale.clone(),
            cur: RefCell::new(None),
            old: RefCell::new(None),
            swap: RefCell::new(Tween::settled(1.0)),
            bg_w: RefCell::new(Tween::settled(0.0)),
            bg_h: RefCell::new(Tween::settled(0.0)),
            hover: RefCell::new(Tween::settled(0.0)),
            hovered: Cell::new(false),
            dirty: Cell::new(true),
            hide_timer: RefCell::new(None),
            timer: RefCell::new(None),
            size: Cell::new((0, 0)),
            font_px: Cell::new(0.0),
            show_next: Cell::new(true),
            wrap_w: Cell::new(400.0),
            margins: Cell::new((0.0, 0.0)),
            monitor: RefCell::new(None),
            drag: RefCell::new(None),
            updating: Cell::new(false),
            on_settings: RefCell::new(None),
        });

        // Drawing and the frame loop.
        let w = Rc::downgrade(&me);
        canvas.set_draw(move |_, s, cw, _| {
            if let Some(f) = w.upgrade() {
                f.draw(s, cw);
            }
        });
        let w = Rc::downgrade(&me);
        canvas.set_before_frame(move |c| {
            if let Some(f) = w.upgrade() {
                if !f.needs_frames() {
                    c.animate(false);
                }
            }
        });

        // Toolbar.
        let w = Rc::downgrade(&me);
        smaller.connect_clicked(move |_| {
            if let Some(f) = w.upgrade() {
                f.step_font(-FONT_STEP);
            }
        });
        let w = Rc::downgrade(&me);
        bigger.connect_clicked(move |_| {
            if let Some(f) = w.upgrade() {
                f.step_font(FONT_STEP);
            }
        });
        let w = Rc::downgrade(&me);
        bg_scale.connect_value_changed(move |sc| {
            let Some(f) = w.upgrade() else { return };
            if f.updating.get() {
                return;
            }
            let opacity = (1.0 - sc.value() / 100.0).clamp(0.0, 1.0);
            f.edit(|s| s.float_lyrics_bg = opacity);
        });
        let w = Rc::downgrade(&me);
        lock.connect_clicked(move |_| {
            if let Some(f) = w.upgrade() {
                f.edit(|s| s.float_lyrics_locked = true);
            }
        });
        let w = Rc::downgrade(&me);
        close.connect_clicked(move |_| {
            if let Some(f) = w.upgrade() {
                f.edit(|s| s.float_lyrics = false);
            }
        });

        // Hover shows the toolbar and a backdrop to grab.
        let motion = gtk::EventControllerMotion::new();
        let w = Rc::downgrade(&me);
        motion.connect_enter(move |_, _, _| {
            if let Some(f) = w.upgrade() {
                f.set_hovered(true);
            }
        });
        let w = Rc::downgrade(&me);
        motion.connect_leave(move |_| {
            if let Some(f) = w.upgrade() {
                f.set_hovered(false);
            }
        });
        overlay.add_controller(motion);

        // Scroll resizes the text; a touchpad's smooth scroll is summed into steps.
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE);
        let w = Rc::downgrade(&me);
        scroll.connect_scroll(move |_, _, dy| {
            if let Some(f) = w.upgrade() {
                if dy.abs() > 0.01 {
                    f.step_font(if dy < 0.0 { FONT_STEP } else { -FONT_STEP });
                }
            }
            glib::Propagation::Stop
        });
        overlay.add_controller(scroll);

        // Drag moves it. Buttons and the slider claim their own presses.
        let drag = gtk::GestureDrag::new();
        let w = Rc::downgrade(&me);
        drag.connect_drag_begin(move |_, _, _| {
            if let Some(f) = w.upgrade() {
                let (left, top) = f.margins.get();
                *f.drag.borrow_mut() = Some(DragStart { cursor: crate::hypr::cursor_pos(), left, top, moved: false });
            }
        });
        let w = Rc::downgrade(&me);
        drag.connect_drag_update(move |_, dx, dy| {
            if let Some(f) = w.upgrade() {
                f.drag_to(dx, dy);
            }
        });
        let w = Rc::downgrade(&me);
        drag.connect_drag_end(move |_, _, _| {
            if let Some(f) = w.upgrade() {
                f.drag_end();
            }
        });
        overlay.add_controller(drag);

        let w = Rc::downgrade(&me);
        me.window.connect_realize(move |_| {
            if let Some(f) = w.upgrade() {
                f.update_input_region();
            }
        });

        let w = Rc::downgrade(&me);
        player.subscribe(move |c| {
            if let Some(f) = w.upgrade() {
                f.on_change(c);
            }
        });
        me
    }

    /// `f` runs after the floating lyrics change a setting themselves.
    pub fn connect_settings_changed(&self, f: Rc<dyn Fn()>) {
        *self.on_settings.borrow_mut() = Some(f);
    }

    fn edit(self: &Rc<Self>, f: impl FnOnce(&mut crate::config::Settings)) {
        f(&mut self.player.settings.borrow_mut());
        self.player.settings.borrow().save();
        let cb = self.on_settings.borrow().clone();
        match cb {
            Some(cb) => cb(),
            None => self.apply_settings(),
        }
    }

    fn step_font(self: &Rc<Self>, by: f64) {
        let now = self.player.settings.borrow().float_lyrics_font;
        let next = (now + by).clamp(FONT_MIN, FONT_MAX);
        if (next - now).abs() > 0.01 {
            self.edit(|s| s.float_lyrics_font = next);
        }
    }

    /// Picks up every floating-lyrics setting: size, backdrop, lock, position,
    /// monitor and whether it is shown at all.
    pub fn apply_settings(self: &Rc<Self>) {
        let s = self.player.settings.borrow().clone();
        self.updating.set(true);
        self.bg_scale.set_value(((1.0 - s.float_lyrics_bg) * 100.0).round());
        self.updating.set(false);
        let font_px = s.float_lyrics_font.clamp(FONT_MIN, FONT_MAX);
        let relayout = (font_px - self.font_px.get()).abs() > 0.01
            || s.float_lyrics_next != self.show_next.get()
            || self.monitor_changed();
        if relayout {
            self.show_next.set(s.float_lyrics_next);
            self.layout_surface();
            self.dirty.set(true);
            self.refresh(false);
        }
        self.place();
        if s.float_lyrics_locked {
            self.set_hovered_now(false);
        }
        self.update_input_region();
        self.sync_visible();
        self.canvas.queue_draw();
    }

    fn on_change(self: &Rc<Self>, c: Change) {
        match c {
            Change::Track => {
                self.dirty.set(true);
                self.sync_visible();
                self.refresh(false);
            }
            Change::Lyrics => {
                self.dirty.set(true);
                self.refresh(false);
            }
            Change::PlayState => self.wake(),
            _ => {}
        }
    }

    // ── Visibility, size and place ───────────────────────────────────────

    fn sync_visible(self: &Rc<Self>) {
        let want = self.player.settings.borrow().float_lyrics && self.player.current().is_some();
        if want == self.window.is_visible() {
            return;
        }
        if want {
            if self.font_px.get() <= 0.0 || self.monitor_changed() {
                self.layout_surface();
            }
            self.place();
            self.dirty.set(true);
            self.refresh(true);
            self.window.set_visible(true);
            self.update_input_region();
            self.start_timer();
        } else {
            self.window.set_visible(false);
            if let Some(t) = self.timer.borrow_mut().take() {
                t.remove();
            }
            self.canvas.animate(false);
        }
    }

    /// The chosen island monitor, else the focused one, else the first.
    fn pick_monitor(&self) -> Option<gdk::Monitor> {
        let display = gdk::Display::default()?;
        let name = self.player.settings.borrow().island_monitor.clone().or_else(crate::hypr::focused_monitor);
        name.and_then(|n| super::island::find_monitor(&display, &n))
            .or_else(|| display.monitors().item(0)?.downcast::<gdk::Monitor>().ok())
    }

    fn monitor_changed(&self) -> bool {
        let want = self.pick_monitor().and_then(|m| m.connector());
        let have = self.monitor.borrow().as_ref().and_then(|m| m.connector());
        want != have
    }

    fn monitor_size(&self) -> (f64, f64) {
        self.monitor
            .borrow()
            .as_ref()
            .map(|m| (m.geometry().width() as f64, m.geometry().height() as f64))
            .unwrap_or((1366.0, 768.0))
    }

    fn line_height(&self, px: f64, weight: pango::Weight) -> f32 {
        let layout = self.canvas.create_pango_layout(Some("Ág"));
        layout.set_font_description(Some(&font(px, weight)));
        layout.pixel_extents().1.height() as f32
    }

    /// Sizes the surface for the text size: two lines for the sung one, one
    /// for the next, and the toolbar's band on top.
    fn layout_surface(&self) {
        let font_px = self.player.settings.borrow().float_lyrics_font.clamp(FONT_MIN, FONT_MAX);
        self.font_px.set(font_px);
        let monitor = self.pick_monitor();
        let moved = monitor.as_ref().and_then(|m| m.connector()) != self.monitor.borrow().as_ref().and_then(|m| m.connector());
        if moved {
            let was = self.window.is_visible();
            if was {
                self.window.set_visible(false);
            }
            self.window.set_monitor(monitor.as_ref());
            *self.monitor.borrow_mut() = monitor;
            if was {
                self.window.set_visible(true);
            }
        }
        let (mw, _) = self.monitor_size();
        let w = (font_px as f32 * 24.0).clamp(440.0, (mw as f32 - 16.0).max(320.0));
        self.wrap_w.set(w - PAD_X * 2.0 - 24.0);
        let main = self.line_height(font_px, pango::Weight::Bold);
        let next = self.line_height(font_px * NEXT_SCALE, pango::Weight::Semibold);
        let h = TOOLBAR_H + TOOLBAR_GAP + PAD_Y * 2.0 + main * 2.0 + LINE_GAP + next + 12.0;
        let size = (w.ceil() as i32, h.ceil() as i32);
        self.size.set(size);
        self.canvas.set_size_request(size.0, size.1);
        self.window.set_default_size(size.0, size.1);
    }

    /// Puts the surface where it was left (its centre x and top), on screen.
    fn place(&self) {
        let (w, h) = self.size.get();
        let (w, h) = (w as f64, h as f64);
        let (mw, mh) = self.monitor_size();
        let (cx, top) = self.player.settings.borrow().float_lyrics_pos.unwrap_or((mw / 2.0, mh - h - DEFAULT_BOTTOM));
        self.set_margins(cx - w / 2.0, top);
    }

    fn set_margins(&self, left: f64, top: f64) {
        let (w, h) = self.size.get();
        let (mw, mh) = self.monitor_size();
        let left = left.clamp(0.0, (mw - w as f64).max(0.0)).round();
        let top = top.clamp(0.0, (mh - h as f64).max(0.0)).round();
        if (left, top) == self.margins.get() && self.window.is_visible() {
            return;
        }
        self.margins.set((left, top));
        self.window.set_margin(Edge::Left, left as i32);
        self.window.set_margin(Edge::Top, top as i32);
    }

    fn drag_to(&self, dx: f64, dy: f64) {
        if self.player.settings.borrow().float_lyrics_locked {
            return;
        }
        let target = {
            let mut d = self.drag.borrow_mut();
            let Some(st) = d.as_mut() else { return };
            if dx.abs() + dy.abs() > 2.0 {
                st.moved = true;
            }
            if !st.moved {
                return;
            }
            // Hyprland knows where the pointer is on screen; without it, the
            // offset is relative to a surface that moves, so add it up.
            match (st.cursor, crate::hypr::cursor_pos()) {
                (Some(c0), Some(c)) => (st.left + c.0 - c0.0, st.top + c.1 - c0.1),
                _ => {
                    let (l, t) = self.margins.get();
                    (l + dx, t + dy)
                }
            }
        };
        self.set_margins(target.0, target.1);
    }

    fn drag_end(self: &Rc<Self>) {
        let Some(st) = self.drag.borrow_mut().take() else { return };
        if !st.moved {
            return;
        }
        let (left, top) = self.margins.get();
        let w = self.size.get().0 as f64;
        let mut s = self.player.settings.borrow_mut();
        s.float_lyrics_pos = Some((left + w / 2.0, top));
        s.save();
    }

    // ── Hover and input ──────────────────────────────────────────────────

    fn set_hovered(self: &Rc<Self>, on: bool) {
        if let Some(t) = self.hide_timer.borrow_mut().take() {
            t.remove();
        }
        if on {
            self.set_hovered_now(true);
            return;
        }
        // A short grace period, so crossing to the toolbar doesn't flicker it.
        let w = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(350), move || {
            if let Some(f) = w.upgrade() {
                *f.hide_timer.borrow_mut() = None;
                if f.drag.borrow().is_none() {
                    f.set_hovered_now(false);
                }
            }
        });
        *self.hide_timer.borrow_mut() = Some(id);
    }

    /// Developer aid for screenshots: shows the toolbar as if hovered.
    pub fn debug_hover(&self) {
        self.set_hovered_now(true);
    }

    fn set_hovered_now(&self, on: bool) {
        let on = on && !self.player.settings.borrow().float_lyrics_locked;
        if on == self.hovered.get() {
            return;
        }
        self.hovered.set(on);
        if on {
            self.toolbar.add_css_class("shown");
        } else {
            self.toolbar.remove_css_class("shown");
        }
        self.toolbar.set_can_target(on);
        self.hover.borrow_mut().retarget(if on { 1.0 } else { 0.0 }, canvas::now_us(), HOVER_MS, canvas::ease_in_out_cubic);
        self.canvas.animate(true);
    }

    /// Locked: no input at all. Unlocked: the lyrics' backdrop and the
    /// toolbar above it, nothing else, so the transparent rest of the
    /// surface never swallows a click.
    fn update_input_region(&self) {
        let Some(surface) = self.window.surface() else { return };
        if self.player.settings.borrow().float_lyrics_locked {
            surface.set_input_region(Some(&cairo::Region::create()));
            return;
        }
        let (w, _) = self.size.get();
        let bw = self.bg_w.borrow().to.max(self.bg_w.borrow().from);
        let bh = self.bg_h.borrow().to.max(self.bg_h.borrow().from);
        let (_, tw, _, _) = self.toolbar.measure(gtk::Orientation::Horizontal, -1);
        let rw = bw.max(tw as f32).max(120.0).min(w as f32);
        let x = ((w as f32 - rw) / 2.0).floor() as i32;
        let h = (TOOLBAR_H + TOOLBAR_GAP + bh.max(PAD_Y * 2.0)).ceil() as i32;
        let region = cairo::Region::create_rectangle(&cairo::RectangleInt::new(x, 0, rw.ceil() as i32, h));
        surface.set_input_region(Some(&region));
    }

    // ── Content ──────────────────────────────────────────────────────────

    fn start_timer(self: &Rc<Self>) {
        if self.timer.borrow().is_some() {
            return;
        }
        let w = Rc::downgrade(self);
        let id = glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            let Some(f) = w.upgrade() else { return glib::ControlFlow::Break };
            if !f.window.is_visible() {
                *f.timer.borrow_mut() = None;
                return glib::ControlFlow::Break;
            }
            f.refresh(false);
            glib::ControlFlow::Continue
        });
        *self.timer.borrow_mut() = Some(id);
    }

    fn ms(&self) -> u64 {
        let offset = self.player.settings.borrow().lyrics_offset_ms;
        (self.player.position_ms() as i64 + offset).max(0) as u64
    }

    /// What should be up at the current position.
    fn shown_now(&self) -> Shown {
        let Some(song) = self.player.current() else { return Shown::Nothing };
        let lyrics = self.player.lyrics();
        let Some(l) = lyrics.as_ref().filter(|l| l.synced && !l.lines.is_empty()) else {
            return Shown::Title(song.id);
        };
        let ms = self.ms();
        match l.index_at(ms) {
            None => {
                let first = l.lines[0].start;
                if first >= GAP_MIN_MS { Shown::Gap { start: 0, end: first, next: Some(0) } } else { Shown::Line(0) }
            }
            Some(i) => {
                let line = &l.lines[i];
                let end = line.words.last().map(|w| w.end).unwrap_or(line.end).min(line.end).max(line.start);
                match l.lines.get(i + 1) {
                    Some(n) if n.start.saturating_sub(end) >= GAP_MIN_MS && ms > end + HOLD_MS => {
                        Shown::Gap { start: end, end: n.start, next: Some(i + 1) }
                    }
                    None if ms > end + HOLD_MS => {
                        Shown::Gap { start: end, end: self.player.duration_ms().max(end + 1), next: None }
                    }
                    _ => Shown::Line(i),
                }
            }
        }
    }

    fn text(&self, s: &str, fd: &pango::FontDescription, lines: i32) -> Text {
        let layout = self.canvas.create_pango_layout(Some(&plain_text(s)));
        layout.set_font_description(Some(fd));
        layout.set_width((self.wrap_w.get() * pango::SCALE as f32) as i32);
        layout.set_wrap(pango::WrapMode::WordChar);
        layout.set_alignment(pango::Alignment::Center);
        layout.set_height(-lines);
        layout.set_ellipsize(pango::EllipsizeMode::End);
        // Words wrap whole: no inserted hyphens.
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrInt::new_insert_hyphens(false));
        layout.set_attributes(Some(&attrs));
        let (_, logical) = layout.pixel_extents();
        Text { layout, w: logical.width() as f32, h: logical.height() as f32 }
    }

    fn build(&self, shown: &Shown) -> Block {
        let px = self.font_px.get();
        let main_fd = font(px, pango::Weight::Bold);
        let next_fd = font(px * NEXT_SCALE, pango::Weight::Semibold);
        let main_line_h = self.line_height(px, pango::Weight::Bold);
        let mut b = Block { shown: shown.clone(), main: None, main_h: 0.0, line: None, segments: vec![], next: None };
        let lyrics = self.player.lyrics();
        match shown {
            Shown::Nothing => {}
            Shown::Title(_) => {
                if let Some(song) = self.player.current() {
                    let t = self.text(&song.title, &main_fd, 2);
                    b.main_h = t.h;
                    b.main = Some(t);
                    if !song.artists.is_empty() {
                        b.next = Some(self.text(&song.artists, &next_fd, 1));
                    }
                }
            }
            Shown::Line(i) => {
                if let Some(line) = lyrics.as_ref().and_then(|l| l.lines.get(*i)) {
                    let t = self.text(&line.text, &main_fd, 2);
                    if !line.words.is_empty() {
                        // The words are matched against the text as laid out.
                        let mut plain = line.clone();
                        plain.text = plain_text(&plain.text).into_owned();
                        for w in &mut plain.words {
                            w.text = plain_text(&w.text).into_owned();
                        }
                        b.segments = segments_for(&t.layout, &plain);
                        b.line = Some(plain);
                    }
                    b.main_h = t.h;
                    b.main = Some(t);
                    if self.show_next.get() {
                        b.next = lyrics
                            .as_ref()
                            .and_then(|l| l.lines.get(i + 1))
                            .filter(|n| !n.text.trim().is_empty())
                            .map(|n| self.text(&n.text, &next_fd, 1));
                    }
                }
            }
            Shown::Gap { next, .. } => {
                b.main_h = main_line_h;
                if self.show_next.get() {
                    b.next = next
                        .and_then(|n| lyrics.as_ref().and_then(|l| l.lines.get(n)))
                        .filter(|n| !n.text.trim().is_empty())
                        .map(|n| self.text(&n.text, &next_fd, 1));
                }
            }
        }
        b
    }

    /// Swaps in a new block when the line changes: the old one slides up
    /// and fades as the new one rises into place.
    fn refresh(&self, instant: bool) {
        // Hidden (or not sized yet): nothing to lay out until it shows.
        // `sync_visible` sizes it and refreshes instantly before mapping.
        if (!instant && !self.window.is_visible()) || self.font_px.get() <= 0.0 {
            self.dirty.set(true);
            return;
        }
        let shown = self.shown_now();
        let same = self.cur.borrow().as_ref().is_some_and(|b| b.shown == shown);
        if same && !self.dirty.get() {
            if self.needs_frames() {
                self.canvas.animate(true);
            }
            return;
        }
        let rebuild_in_place = same;
        self.dirty.set(false);
        let block = self.build(&shown);
        let (cw, ch) = block.extent(self.font_px.get() as f32);
        let (bw, bh) = if shown == Shown::Nothing { (0.0, 0.0) } else { (cw + PAD_X * 2.0, ch + PAD_Y * 2.0) };
        let now = canvas::now_us();
        let animate = !instant && self.window.is_visible() && self.cur.borrow().is_some();
        if animate {
            if !rebuild_in_place {
                *self.old.borrow_mut() = self.cur.borrow_mut().take();
                *self.swap.borrow_mut() = Tween { from: 0.0, to: 1.0, start: now, duration_us: SWAP_MS * 1000 };
            }
            self.bg_w.borrow_mut().retarget(bw, now, SIZE_MS, canvas::ease_in_out_cubic);
            self.bg_h.borrow_mut().retarget(bh, now, SIZE_MS, canvas::ease_in_out_cubic);
        } else {
            *self.old.borrow_mut() = None;
            *self.swap.borrow_mut() = Tween::settled(1.0);
            *self.bg_w.borrow_mut() = Tween::settled(bw);
            *self.bg_h.borrow_mut() = Tween::settled(bh);
        }
        *self.cur.borrow_mut() = Some(block);
        self.update_input_region();
        self.canvas.animate(true);
    }

    fn wake(&self) {
        if self.window.is_visible() {
            self.canvas.animate(true);
        }
    }

    /// Whether anything on screen is still moving: a transition, a word
    /// being filled, or the dots breathing through a break.
    fn needs_frames(&self) -> bool {
        if !self.window.is_visible() {
            return false;
        }
        let now = canvas::now_us();
        if !self.swap.borrow().done(now) || !self.bg_w.borrow().done(now) || !self.bg_h.borrow().done(now) || !self.hover.borrow().done(now) {
            return true;
        }
        if self.old.borrow().is_some() {
            // The swap just finished: one more frame without the old block.
            *self.old.borrow_mut() = None;
            return true;
        }
        if !self.player.is_running() {
            return false;
        }
        let ms = self.ms();
        match self.cur.borrow().as_ref() {
            Some(Block { shown: Shown::Gap { .. }, .. }) => true,
            Some(Block { line: Some(line), .. }) => ms + 100 >= line.start && ms <= line.end + 300,
            _ => false,
        }
    }

    // ── Drawing ──────────────────────────────────────────────────────────

    fn draw(&self, s: &gtk::Snapshot, w: f32) {
        let now = canvas::now_us();
        let ease = canvas::ease_in_out_cubic as fn(f32) -> f32;
        let (bg_setting, locked) = {
            let st = self.player.settings.borrow();
            (st.float_lyrics_bg as f32, st.float_lyrics_locked)
        };
        let hover = if locked { 0.0 } else { self.hover.borrow().value(now, ease) };
        let bw = self.bg_w.borrow().value(now, ease);
        let bh = self.bg_h.borrow().value(now, ease);
        let top = TOOLBAR_H + TOOLBAR_GAP;
        let backdrop = bg_setting.max(HOVER_BACKDROP * hover);
        if backdrop > 0.003 && bw > 1.0 && bh > 1.0 {
            let bx = (w - bw) / 2.0;
            let r = 18.0f32.min(bh / 2.0);
            canvas::fill_rounded(s, bx, top, bw, bh, r, &canvas::rgba(0.03, 0.03, 0.04, backdrop));
            if hover > 0.01 {
                let rr = canvas::rounded(bx, top, bw, bh, r);
                s.push_rounded_clip(&rr);
                s.append_inset_shadow(&rr, &white(0.16 * hover), 0.0, 0.0, 1.0, 0.0);
                s.pop();
            }
        }

        let ms = self.ms();
        let running = self.player.is_running();
        // On a see-through backdrop the words carry their own shadow.
        let shadow = backdrop < 0.6;
        if shadow {
            s.push_shadow(&[
                gsk::Shadow::new(canvas::rgba(0.0, 0.0, 0.0, 0.85), 0.0, 1.0, 2.0),
                gsk::Shadow::new(canvas::rgba(0.0, 0.0, 0.0, 0.45), 0.0, 2.0, 8.0),
            ]);
        }
        let e = self.swap.borrow().value(now, lyric_ease);
        let slide = self.font_px.get() as f32 * 0.7;
        let text_top = top + PAD_Y;
        let has_old = self.old.borrow().is_some();
        if let Some(old) = self.old.borrow().as_ref() {
            self.draw_block(s, old, w, text_top - slide * e, 1.0 - e, ms, running);
        }
        if let Some(cur) = self.cur.borrow().as_ref() {
            let (dy, a) = if has_old { (slide * (1.0 - e), e) } else { (0.0, 1.0) };
            self.draw_block(s, cur, w, text_top + dy, a, ms, running);
        }
        if shadow {
            s.pop();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_block(&self, s: &gtk::Snapshot, b: &Block, w: f32, y: f32, alpha: f32, ms: u64, running: bool) {
        if alpha <= 0.01 {
            return;
        }
        let wrap = self.wrap_w.get();
        let x0 = ((w - wrap) / 2.0).round();
        let fade = alpha < 0.999;
        if fade {
            s.push_opacity(alpha as f64);
        }
        match (&b.shown, &b.main) {
            (Shown::Gap { start, end, .. }, _) => {
                draw_dots(s, w / 2.0, y + b.main_h / 2.0, self.font_px.get() as f32, ms, *start, *end, running);
            }
            (_, Some(t)) => {
                s.save();
                s.translate(&graphene::Point::new(x0, y));
                match &b.line {
                    Some(line) if !b.segments.is_empty() => {
                        draw_karaoke(s, &t.layout, &b.segments, line, ms, self.font_px.get() as f32 * 0.8);
                    }
                    _ => s.append_layout(&t.layout, &white(0.97)),
                }
                s.restore();
            }
            _ => {}
        }
        if let Some(n) = &b.next {
            s.save();
            s.translate(&graphene::Point::new(x0, y + b.main_h + LINE_GAP));
            s.append_layout(&n.layout, &white(0.62));
            s.restore();
        }
        if fade {
            s.pop();
        }
    }
}

/// A word-synced line: white, filling with gold word by word behind a
/// feathered edge.
fn draw_karaoke(s: &gtk::Snapshot, layout: &pango::Layout, segs: &[Segment], line: &crate::lyrics::Line, ms: u64, feather: f32) {
    s.append_layout(layout, &white(0.95));
    let gold = sung_color();
    for seg in segs {
        let Some(word) = line.words.get(seg.word) else { continue };
        let dur = word.end.saturating_sub(word.start).max(1);
        let p = ((ms as f32 - word.start as f32) / dur as f32).clamp(0.0, 1.0);
        if p <= 0.0 {
            continue;
        }
        let clip = rect(seg.x0 - 1.0, seg.y0 - 2.0, seg.x1 - seg.x0 + 2.0, seg.y1 - seg.y0 + 4.0);
        s.push_clip(&clip);
        if p >= 1.0 {
            s.append_layout(layout, &gold);
            s.pop();
            continue;
        }
        let edge = seg.x0 + (seg.x1 - seg.x0 + feather) * p - feather;
        s.push_mask(gsk::MaskMode::Alpha);
        s.append_color(&white(1.0), &rect(clip.x(), clip.y(), (edge - clip.x()).max(0.0), clip.height()));
        s.append_linear_gradient(
            &rect(edge, clip.y(), feather, clip.height()),
            &graphene::Point::new(edge, 0.0),
            &graphene::Point::new(edge + feather, 0.0),
            &[gsk::ColorStop::new(0.0, white(1.0)), gsk::ColorStop::new(1.0, white(0.0))],
        );
        s.pop();
        s.append_layout(layout, &gold);
        s.pop();
        s.pop();
    }
}

/// Three dots lighting up through an instrumental break, breathing gently.
#[allow(clippy::too_many_arguments)]
fn draw_dots(s: &gtk::Snapshot, cx: f32, cy: f32, font_px: f32, ms: u64, start: u64, end: u64, running: bool) {
    let total = end.saturating_sub(start).max(1) as f32;
    let p = ((ms as f32 - start as f32) / total).clamp(0.0, 1.0);
    let breath = if running { 1.0 + 0.08 * ((ms as f32 / 1000.0) * std::f32::consts::TAU / 2.4).sin() } else { 1.0 };
    let size = font_px * 0.3 * breath;
    let step = font_px * 0.3 + font_px * 0.22;
    for d in 0..3 {
        let lit = ((p * 3.0) - d as f32).clamp(0.0, 1.0);
        let x = cx + (d as f32 - 1.0) * step;
        canvas::fill_rounded(s, x - size / 2.0, cy - size / 2.0, size, size, size / 2.0, &white(canvas::lerp(0.35, 1.0, lit)));
    }
}
