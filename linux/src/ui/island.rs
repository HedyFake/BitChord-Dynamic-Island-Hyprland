//! Mode Poni — the Dynamic Island, as a wlr-layer-shell surface on Hyprland.
//!
//! Standby: a black capsule at the top centre with a small cover and the line
//! being sung. The capsule hugs its text (150–380 px wide, 30 px tall, 46 for
//! two lines) and the text is drawn inside it and clipped to it, so nothing
//! ever spills past its edge. A new line slides up into place while the
//! capsule eases to its new width. Hover: the pill grows over 340 ms into a
//! 400×136 card with cover, title, artist, lyric, transport, progress, and a
//! strip with volume, audio output, lyrics, floating lyrics, queue and pin.
//! Pinned, the card stays open above every app. Click it: the main window
//! morphs back.
//!
//! The surface is fixed-size and transparent; its input region follows the
//! pill, so clicks around it reach the windows underneath.

use super::canvas::{self, lyric_ease, rect, Canvas, Tween};
use crate::art;
use crate::model::{format_time, plain_text};
use crate::player::{Change, Player};
use gtk::prelude::*;
use gtk::{cairo, gdk, glib, graphene, gsk, pango};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const NAMESPACE: &str = "bitchord-island";
pub const WINDOW_W: i32 = 424;
pub const WINDOW_H: i32 = 480;
pub const STANDBY_MIN_W: f32 = 150.0;
pub const STANDBY_MAX_W: f32 = 380.0;
pub const STANDBY_H: f32 = 30.0;
pub const STANDBY_H_TWO: f32 = 46.0;
pub const EXPANDED_W: f32 = 400.0;
pub const EXPANDED_H: f32 = 136.0;
pub const EXPANDED_H_NO_LYRICS: f32 = 128.0;
pub const TOP_OFFSET: i32 = 8;
pub const RADIUS: f32 = 24.0;
const MORPH_MS: i64 = 340;
const DROPDOWN_W: i32 = 330;
/// The standby pill: the cover (or note) at the left end, then the text.
const LEAD_X: f32 = 6.0;
const LEAD_SIZE: f32 = 20.0;
const LEAD_GAP: f32 = 9.0;
const TEXT_X: f32 = LEAD_X + LEAD_SIZE + LEAD_GAP;
const TEXT_PAD_R: f32 = 15.0;
const STANDBY_FONT_PX: f64 = 12.5;
/// A new line slides up this far while the old one leaves.
const LINE_SLIDE: f32 = 12.0;
const LINE_SWAP_MS: i64 = 300;
const ACCENT: &str = "#E9C46A";

/// One standby line, laid out once and drawn every frame it is on screen.
struct PillLine {
    layout: pango::Layout,
    /// Left edge and width of the text block inside the layout.
    x: f32,
    w: f32,
    /// Top edge and height of what is centred vertically: the line box for
    /// text, the glyph itself for a lone symbol such as ♪.
    y: f32,
    h: f32,
    two: bool,
}

fn standby_font() -> pango::FontDescription {
    let mut fd = pango::FontDescription::new();
    fd.set_family("Noto Sans,Inter,SF Pro Display,Cantarell,sans-serif");
    fd.set_weight(pango::Weight::Semibold);
    fd.set_absolute_size(STANDBY_FONT_PX * pango::SCALE as f64);
    fd
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dropdown {
    None,
    Output,
    Queue,
}

pub struct Island {
    pub window: gtk::Window,
    player: Rc<Player>,
    pill: Canvas,
    expanded: gtk::Box,
    dropdown_box: gtk::Box,
    dropdown_list: gtk::ListBox,
    dropdown_header: gtk::Label,
    line_now: RefCell<Option<PillLine>>,
    line_old: RefCell<Option<PillLine>>,
    line_swap: RefCell<Tween>,
    /// The standby capsule's size for the line now showing.
    standby_size: Cell<(f32, f32)>,
    cover: RefCell<Option<gdk::Texture>>,
    cover_url: RefCell<Option<String>>,
    note_icon: RefCell<Option<gtk::IconPaintable>>,
    ex_cover: art::Art,
    ex_title: gtk::Label,
    ex_artist: gtk::Label,
    ex_lyric: gtk::Label,
    ex_play: gtk::Button,
    ex_elapsed: gtk::Label,
    ex_total: gtk::Label,
    ex_progress: Canvas,
    volume: gtk::Scale,
    volume_icon: gtk::Image,
    lyrics_dot: Canvas,
    float_dot: Canvas,
    pin_dot: Canvas,
    pinned: Cell<bool>,
    monitor: RefCell<Option<Option<String>>>,
    on_settings: RefCell<Option<Rc<dyn Fn()>>>,
    width: RefCell<Tween>,
    height: RefCell<Tween>,
    expansion: RefCell<Tween>,
    hovered: Cell<bool>,
    dropdown: Cell<Dropdown>,
    last_line: RefCell<Option<(Option<usize>, String)>>,
    progress: Cell<f32>,
    updating_volume: Cell<bool>,
    timer: RefCell<Option<glib::SourceId>>,
    collapse_timer: RefCell<Option<glib::SourceId>>,
    on_open: RefCell<Option<Box<dyn Fn()>>>,
    pub suppressed: Cell<bool>,
}

fn icon_button(icon: &str, tip: &str, size: i32) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.set_tooltip_text(Some(tip));
    b.add_css_class("island-button");
    b.set_size_request(size, size);
    b.set_valign(gtk::Align::Center);
    b
}

fn label(class: &str) -> gtk::Label {
    let l = gtk::Label::new(None);
    l.add_css_class(class);
    l.set_xalign(0.0);
    l.set_ellipsize(pango::EllipsizeMode::End);
    l.set_single_line_mode(true);
    l
}

/// The queue icon from the Windows build: two full strokes and a short one.
fn queue_icon() -> Canvas {
    let c = Canvas::new(|_, s, w, h| {
        let stroke = 2.0;
        let col = canvas::rgba(0xC9 as f32 / 255.0, 0xCC as f32 / 255.0, 0xD1 as f32 / 255.0, 1.0);
        for (y, len) in [(stroke / 2.0, 1.0), (h / 2.0, 1.0), (h - stroke / 2.0, 0.62)] {
            canvas::fill_rounded(s, 0.0, y - stroke / 2.0, w * len, stroke, stroke / 2.0, &col);
        }
    });
    c.set_min_size(19, 14);
    c.set_valign(gtk::Align::Center);
    c
}

/// A strip button: its icon over a small dot that lights while it is on.
fn dot_button(child: &impl IsA<gtk::Widget>, tip: &str) -> (gtk::Button, Canvas) {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.set_valign(gtk::Align::Center);
    child.set_halign(gtk::Align::Center);
    col.append(child);
    let dot = Canvas::default();
    dot.set_min_size(5, 5);
    dot.set_halign(gtk::Align::Center);
    col.append(&dot);
    let b = gtk::Button::new();
    b.set_child(Some(&col));
    b.add_css_class("island-button");
    b.set_tooltip_text(Some(tip));
    (b, dot)
}

fn strip_icon(name: &str) -> gtk::Image {
    let i = gtk::Image::from_icon_name(name);
    i.set_pixel_size(17);
    i.add_css_class("island-strip-icon");
    i
}

/// A speech bubble, for the lyrics toggle.
fn lyrics_icon() -> Canvas {
    let c = Canvas::new(|_, s, w, h| {
        let col = canvas::rgba(0xC9 as f32 / 255.0, 0xCC as f32 / 255.0, 0xD1 as f32 / 255.0, 1.0);
        let body_h = h * 0.78;
        s.push_rounded_clip(&canvas::rounded(0.0, 0.0, w, body_h, body_h * 0.42));
        s.append_color(&col, &rect(0.0, 0.0, w, body_h));
        s.pop();
        s.push_rounded_clip(&canvas::rounded(1.8, 1.8, w - 3.6, body_h - 3.6, (body_h - 3.6) * 0.42));
        s.append_color(&canvas::rgba(0.0, 0.0, 0.0, 1.0), &rect(0.0, 0.0, w, body_h));
        s.pop();
        // The tail.
        canvas::fill_rounded(s, w * 0.22, body_h - 2.0, 4.0, h - body_h + 2.0, 1.5, &col);
    });
    c.set_min_size(19, 17);
    c
}

impl Island {
    pub fn new(app: &adw::Application, player: Rc<Player>) -> Rc<Island> {
        let window = gtk::Window::builder()
            .application(app)
            .title("BitChord — Poni")
            .decorated(false)
            .resizable(false)
            .default_width(WINDOW_W)
            .default_height(WINDOW_H)
            .build();
        window.add_css_class("island-window");
        window.init_layer_shell();
        window.set_layer(Layer::Overlay);
        window.set_namespace(Some(NAMESPACE));
        window.set_anchor(Edge::Top, true);
        window.set_margin(Edge::Top, TOP_OFFSET);
        window.set_exclusive_zone(0);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_size_request(WINDOW_W, WINDOW_H);

        let overlay = gtk::Overlay::new();
        overlay.set_size_request(WINDOW_W, WINDOW_H);
        let pill = Canvas::default();
        pill.set_size_request(WINDOW_W, WINDOW_H);
        overlay.set_child(Some(&pill));

        // The standby pill's cover, note and line are drawn on `pill` itself,
        // clipped to the capsule.

        // ── Expanded card ────────────────────────────────────────────────
        let expanded = gtk::Box::new(gtk::Orientation::Vertical, 0);
        expanded.add_css_class("island-expanded");
        expanded.set_halign(gtk::Align::Center);
        expanded.set_valign(gtk::Align::Start);
        expanded.set_size_request(EXPANDED_W as i32, -1);

        let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let ex_cover = art::picture(40, "radius-8");
        let text_col = gtk::Box::new(gtk::Orientation::Vertical, 1);
        text_col.set_hexpand(true);
        text_col.set_margin_start(10);
        text_col.set_valign(gtk::Align::Center);
        let ex_title = label("island-title");
        let ex_artist = label("island-artist");
        let ex_lyric = label("island-line");
        // Fill the space they get; never widen the card past the pill.
        for l in [&ex_title, &ex_artist, &ex_lyric] {
            l.set_width_chars(1);
            l.set_max_width_chars(1);
            text_col.append(l);
        }
        let prev = icon_button("media-skip-backward-symbolic", "Sebelumnya", 32);
        let ex_play = icon_button("media-playback-start-symbolic", "Putar/Jeda", 32);
        ex_play.add_css_class("island-play");
        let next = icon_button("media-skip-forward-symbolic", "Berikutnya", 32);
        top.append(&ex_cover);
        top.append(&text_col);
        top.append(&prev);
        top.append(&ex_play);
        top.append(&next);
        expanded.append(&top);

        let prog_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        prog_row.set_margin_top(6);
        let ex_elapsed = label("island-time");
        let ex_total = label("island-time");
        let ex_progress = Canvas::default();
        ex_progress.set_hexpand(true);
        ex_progress.set_min_size(10, 12);
        ex_progress.set_valign(gtk::Align::Center);
        prog_row.append(&ex_elapsed);
        prog_row.append(&ex_progress);
        prog_row.append(&ex_total);
        expanded.append(&prog_row);

        let divider = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        divider.add_css_class("island-divider");
        divider.set_margin_top(5);
        expanded.append(&divider);

        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        strip.set_margin_top(4);
        strip.set_margin_bottom(4);
        let volume_icon = gtk::Image::from_icon_name("audio-volume-high-symbolic");
        volume_icon.set_pixel_size(18);
        volume_icon.add_css_class("island-strip-icon");
        let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
        volume.set_draw_value(false);
        volume.set_hexpand(true);
        volume.add_css_class("island-volume");
        volume.set_margin_start(8);
        let output_btn = gtk::Button::new();
        let headphones = gtk::Image::from_icon_name("audio-headphones-symbolic");
        headphones.set_pixel_size(19);
        output_btn.set_child(Some(&headphones));
        output_btn.add_css_class("island-button");
        output_btn.set_tooltip_text(Some("Output audio"));
        output_btn.set_margin_start(10);
        let (lyrics_btn, lyrics_dot) = dot_button(&lyrics_icon(), "Lirik di poni");
        let (float_btn, float_dot) = dot_button(&strip_icon("media-view-subtitles-symbolic"), "Lirik mengambang di atas aplikasi lain");
        let (pin_btn, pin_dot) = dot_button(&strip_icon("view-pin-symbolic"), "Sematkan: poni tetap terbuka, mengambang di atas aplikasi lain");
        let queue_btn = gtk::Button::new();
        queue_btn.set_child(Some(&queue_icon()));
        queue_btn.add_css_class("island-button");
        queue_btn.set_tooltip_text(Some("Antrean"));
        strip.append(&volume_icon);
        strip.append(&volume);
        strip.append(&output_btn);
        strip.append(&lyrics_btn);
        strip.append(&float_btn);
        strip.append(&queue_btn);
        strip.append(&pin_btn);
        expanded.append(&strip);
        overlay.add_overlay(&expanded);

        // ── Dropdown panel (output devices / queue) ──────────────────────
        let dropdown_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        dropdown_box.add_css_class("island-dropdown");
        dropdown_box.set_halign(gtk::Align::Center);
        dropdown_box.set_valign(gtk::Align::Start);
        dropdown_box.set_size_request(DROPDOWN_W, -1);
        let dropdown_header = gtk::Label::new(None);
        dropdown_header.add_css_class("island-dropdown-header");
        dropdown_header.set_xalign(0.0);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_max_content_height(280);
        scroller.set_propagate_natural_height(true);
        let dropdown_list = gtk::ListBox::new();
        dropdown_list.add_css_class("island-dropdown-list");
        dropdown_list.set_selection_mode(gtk::SelectionMode::None);
        scroller.set_child(Some(&dropdown_list));
        dropdown_box.append(&dropdown_header);
        dropdown_box.append(&scroller);
        dropdown_box.set_visible(false);
        overlay.add_overlay(&dropdown_box);

        window.set_child(Some(&overlay));

        let island = Rc::new(Island {
            window,
            player: player.clone(),
            pill,
            expanded,
            dropdown_box,
            dropdown_list,
            dropdown_header,
            line_now: RefCell::new(None),
            line_old: RefCell::new(None),
            line_swap: RefCell::new(Tween::settled(1.0)),
            standby_size: Cell::new((STANDBY_MIN_W, STANDBY_H)),
            cover: RefCell::new(None),
            cover_url: RefCell::new(None),
            note_icon: RefCell::new(None),
            ex_cover,
            ex_title,
            ex_artist,
            ex_lyric,
            ex_play: ex_play.clone(),
            ex_elapsed,
            ex_total,
            ex_progress: ex_progress.clone(),
            volume: volume.clone(),
            volume_icon,
            lyrics_dot: lyrics_dot.clone(),
            float_dot: float_dot.clone(),
            pin_dot: pin_dot.clone(),
            pinned: Cell::new(player.settings.borrow().island_pinned),
            monitor: RefCell::new(None),
            on_settings: RefCell::new(None),
            width: RefCell::new(Tween::settled(STANDBY_MIN_W)),
            height: RefCell::new(Tween::settled(STANDBY_H)),
            expansion: RefCell::new(Tween::settled(0.0)),
            hovered: Cell::new(false),
            dropdown: Cell::new(Dropdown::None),
            last_line: RefCell::new(None),
            progress: Cell::new(0.0),
            updating_volume: Cell::new(false),
            timer: RefCell::new(None),
            collapse_timer: RefCell::new(None),
            on_open: RefCell::new(None),
            suppressed: Cell::new(false),
        });

        // Drawing.
        let w = Rc::downgrade(&island);
        island.pill.set_draw(move |_, s, cw, _ch| {
            if let Some(i) = w.upgrade() {
                i.draw_pill(s, cw);
            }
        });
        let w = Rc::downgrade(&island);
        island.pill.set_before_frame(move |c| {
            if let Some(i) = w.upgrade() {
                i.frame(c);
            }
        });
        let w = Rc::downgrade(&island);
        ex_progress.set_draw(move |_, s, pw, ph| {
            let Some(i) = w.upgrade() else { return };
            let y = (ph - 3.0) / 2.0;
            canvas::fill_rounded(s, 0.0, y, pw, 3.0, 1.5, &canvas::white(0.25));
            canvas::fill_rounded(s, 0.0, y, pw * i.progress.get(), 3.0, 1.5, &canvas::white(1.0));
        });
        for (dot, which) in [(&lyrics_dot, 0), (&float_dot, 1), (&pin_dot, 2)] {
            let w = Rc::downgrade(&island);
            dot.set_draw(move |_, s, dw, dh| {
                let Some(i) = w.upgrade() else { return };
                let on = {
                    let st = i.player.settings.borrow();
                    match which {
                        0 => st.island_lyrics,
                        1 => st.float_lyrics,
                        _ => i.pinned.get(),
                    }
                };
                if on {
                    let c = gdk::RGBA::parse(ACCENT).unwrap_or(canvas::white(1.0));
                    canvas::fill_rounded(s, 0.0, 0.0, dw, dh, dw / 2.0, &c);
                }
            });
        }

        // Input.
        let w = Rc::downgrade(&island);
        prev.connect_clicked(move |_| {
            if let Some(i) = w.upgrade() {
                i.player.previous();
            }
        });
        let w = Rc::downgrade(&island);
        ex_play.connect_clicked(move |_| {
            if let Some(i) = w.upgrade() {
                i.player.toggle();
            }
        });
        let w = Rc::downgrade(&island);
        next.connect_clicked(move |_| {
            if let Some(i) = w.upgrade() {
                i.player.next();
            }
        });
        let w = Rc::downgrade(&island);
        volume.connect_value_changed(move |s| {
            if let Some(i) = w.upgrade() {
                if !i.updating_volume.get() {
                    i.player.set_volume(s.value());
                }
            }
        });
        let w = Rc::downgrade(&island);
        output_btn.connect_clicked(move |_| {
            if let Some(i) = w.upgrade() {
                i.toggle_dropdown(Dropdown::Output);
            }
        });
        let w = Rc::downgrade(&island);
        queue_btn.connect_clicked(move |_| {
            if let Some(i) = w.upgrade() {
                i.toggle_dropdown(Dropdown::Queue);
            }
        });
        let w = Rc::downgrade(&island);
        lyrics_btn.connect_clicked(move |_| {
            if let Some(i) = w.upgrade() {
                i.edit(|s| s.island_lyrics = !s.island_lyrics);
            }
        });
        let w = Rc::downgrade(&island);
        float_btn.connect_clicked(move |_| {
            if let Some(i) = w.upgrade() {
                i.edit(|s| s.float_lyrics = !s.float_lyrics);
            }
        });
        let w = Rc::downgrade(&island);
        pin_btn.connect_clicked(move |_| {
            if let Some(i) = w.upgrade() {
                i.edit(|s| s.island_pinned = !s.island_pinned);
            }
        });

        let motion = gtk::EventControllerMotion::new();
        let w = Rc::downgrade(&island);
        motion.connect_enter(move |_, _, _| {
            if let Some(i) = w.upgrade() {
                i.set_hovered(true);
            }
        });
        let w = Rc::downgrade(&island);
        motion.connect_leave(move |_| {
            if let Some(i) = w.upgrade() {
                i.set_hovered(false);
            }
        });
        overlay.add_controller(motion);

        let click = gtk::GestureClick::new();
        let w = Rc::downgrade(&island);
        click.connect_released(move |g, _, x, y| {
            let Some(i) = w.upgrade() else { return };
            // Only on the pill itself, and not when a dropdown row took it.
            if i.dropdown.get() != Dropdown::None && y as f32 > i.height.borrow().to + 4.0 {
                return;
            }
            let (px, pw) = i.pill_x_w();
            if (x as f32) < px || (x as f32) > px + pw {
                return;
            }
            g.set_state(gtk::EventSequenceState::Claimed);
            if let Some(f) = i.on_open.borrow().as_ref() {
                f();
            }
        });
        overlay.add_controller(click);

        let w = Rc::downgrade(&island);
        island.window.connect_realize(move |_| {
            if let Some(i) = w.upgrade() {
                i.update_input_region();
            }
        });

        let w = Rc::downgrade(&island);
        player.subscribe(move |c| {
            if let Some(i) = w.upgrade() {
                i.on_change(c);
            }
        });
        island.on_change(Change::Track);
        island.on_change(Change::Volume);
        island.apply_expansion(canvas::now_us());
        island
    }

    pub fn connect_open(&self, f: impl Fn() + 'static) {
        *self.on_open.borrow_mut() = Some(Box::new(f));
    }

    /// `f` runs after the island changes a setting itself (its lyrics,
    /// floating lyrics and pin buttons), so the rest of the app follows.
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

    /// Follows the settings the island shows: its lyric line, the pin and
    /// the floating-lyrics dot.
    pub fn apply_settings(self: &Rc<Self>) {
        let (lyrics, pinned) = {
            let s = self.player.settings.borrow();
            (s.island_lyrics, s.island_pinned)
        };
        if self.ex_lyric.is_visible() != lyrics {
            self.ex_lyric.set_visible(lyrics);
            *self.last_line.borrow_mut() = None;
            self.refresh_line();
        }
        if self.pinned.get() != pinned {
            self.pinned.set(pinned);
            if !pinned {
                self.dropdown.set(Dropdown::None);
                self.dropdown_box.set_visible(false);
            }
        }
        for d in [&self.lyrics_dot, &self.float_dot, &self.pin_dot] {
            d.queue_draw();
        }
        self.retarget();
    }

    /// Pinned, the island rests as the open card instead of the pill.
    pub fn rests_open(&self) -> bool {
        self.pinned.get()
    }

    /// Moves the island to the monitor with this connector (or the
    /// compositor's choice for `None`). Remapping only when it changes keeps
    /// other settings edits from making the island blink.
    pub fn set_monitor(&self, connector: Option<&str>) {
        let want = connector.map(str::to_string);
        if self.monitor.borrow().as_ref() == Some(&want) {
            return;
        }
        *self.monitor.borrow_mut() = Some(want);
        let display = gdk::Display::default();
        let monitor = connector.and_then(|name| find_monitor(display.as_ref()?, name));
        let was = self.window.is_visible();
        if was {
            self.window.set_visible(false);
        }
        self.window.set_monitor(monitor.as_ref());
        if was {
            self.window.set_visible(true);
        }
    }

    pub fn show(self: &Rc<Self>, on: bool) {
        if on == self.window.is_visible() {
            return;
        }
        if on {
            self.hovered.set(false);
            self.dropdown.set(Dropdown::None);
            self.dropdown_box.set_visible(false);
            self.retarget();
            let (w, h) = (self.width.borrow().to, self.height.borrow().to);
            let open = self.expansion.borrow().to;
            *self.width.borrow_mut() = Tween::settled(w);
            *self.height.borrow_mut() = Tween::settled(h);
            *self.expansion.borrow_mut() = Tween::settled(open);
            *self.line_old.borrow_mut() = None;
            *self.line_swap.borrow_mut() = Tween::settled(1.0);
            self.apply_expansion(canvas::now_us());
            self.window.set_visible(true);
            self.update_input_region();
            self.start_timer();
        } else {
            self.window.set_visible(false);
            if let Some(t) = self.timer.borrow_mut().take() {
                t.remove();
            }
        }
    }

    /// The pill's rectangle on the monitor in standby and expanded form,
    /// for the morph to fly to and from.
    pub fn pill_rect(&self, expanded: bool, monitor: &str, monitor_w: f64) -> crate::hypr::Rect {
        let (w, h) = if expanded { (EXPANDED_W, self.expanded_height()) } else { self.standby_size.get() };
        let top = crate::hypr::island_top(monitor).unwrap_or(TOP_OFFSET as f64);
        crate::hypr::Rect { x: (monitor_w - w as f64) / 2.0, y: top, w: w as f64, h: h as f64 }
    }

    pub fn is_expanded(&self) -> bool {
        self.expansion.borrow().to > 0.5
    }

    /// The pill as it looks right now, for the morph's photograph.
    pub fn photograph(&self) -> Option<gdk::Paintable> {
        let child = self.window.child()?;
        let p = gtk::WidgetPaintable::new(Some(&child));
        Some(p.current_image())
    }

    fn expanded_height(&self) -> f32 {
        if self.player.settings.borrow().island_lyrics { EXPANDED_H } else { EXPANDED_H_NO_LYRICS }
    }

    fn pill_x_w(&self) -> (f32, f32) {
        let now = canvas::now_us();
        let w = self.width.borrow().value(now, canvas::ease_in_out_cubic);
        ((WINDOW_W as f32 - w) / 2.0, w)
    }

    pub fn set_hovered(self: &Rc<Self>, on: bool) {
        if let Some(t) = self.collapse_timer.borrow_mut().take() {
            t.remove();
        }
        if on {
            self.hovered.set(true);
            self.retarget();
        } else {
            // A short grace period, so brushing past the edge doesn't snap it shut.
            let w = Rc::downgrade(self);
            let id = canvas_after(160, move || {
                if let Some(i) = w.upgrade() {
                    *i.collapse_timer.borrow_mut() = None;
                    i.hovered.set(false);
                    i.dropdown.set(Dropdown::None);
                    i.dropdown_box.set_visible(false);
                    i.retarget();
                }
            });
            *self.collapse_timer.borrow_mut() = Some(id);
        }
    }

    fn retarget(self: &Rc<Self>) {
        let now = canvas::now_us();
        let open = self.hovered.get() || self.dropdown.get() != Dropdown::None || self.pinned.get();
        let (w, h) = if open { (EXPANDED_W, self.expanded_height()) } else { self.standby_size.get() };
        self.width.borrow_mut().retarget(w, now, MORPH_MS, canvas::ease_in_out_cubic);
        self.height.borrow_mut().retarget(h, now, MORPH_MS, canvas::ease_in_out_cubic);
        self.expansion.borrow_mut().retarget(if open { 1.0 } else { 0.0 }, now, MORPH_MS, canvas::ease_in_out_cubic);
        if open {
            self.refresh_expanded();
        }
        self.pill.animate(true);
    }

    fn draw_pill(&self, s: &gtk::Snapshot, cw: f32) {
        let now = canvas::now_us();
        let ease = canvas::ease_in_out_cubic as fn(f32) -> f32;
        let w = self.width.borrow().value(now, ease);
        let h = self.height.borrow().value(now, ease);
        let x = ((cw - w) / 2.0).round();
        let r = RADIUS.min(h / 2.0);
        let shape = canvas::rounded(x, 0.0, w, h, r);
        // A soft shadow lifts the pill off light windows.
        s.append_outset_shadow(&shape, &canvas::rgba(0.0, 0.0, 0.0, 0.28), 0.0, 2.0, 0.0, 8.0);
        canvas::fill_rounded(s, x, 0.0, w, h, r, &canvas::rgba(0.0, 0.0, 0.0, 0.96));
        s.push_rounded_clip(&shape);
        // A hairline so the pill reads on black wallpapers too.
        s.append_inset_shadow(&shape, &canvas::white(0.09), 0.0, 0.0, 1.0, 0.0);
        let e = self.expansion.borrow().value(now, ease);
        let standby_alpha = (1.0 - e * 2.2).clamp(0.0, 1.0);
        if standby_alpha > 0.01 {
            self.draw_standby(s, x, w, h, standby_alpha, now);
        }
        s.pop();
    }

    /// The standby contents, inside the capsule's clip: the cover (or a
    /// note) at the left end, the line centred in the room after it.
    fn draw_standby(&self, s: &gtk::Snapshot, x: f32, w: f32, h: f32, alpha: f32, now: i64) {
        let fade = alpha < 0.999;
        if fade {
            s.push_opacity(alpha as f64);
        }
        let ly = ((h - LEAD_SIZE) / 2.0).round();
        let lx = x + LEAD_X;
        if let Some(tex) = self.cover.borrow().as_ref() {
            s.push_rounded_clip(&canvas::rounded(lx, ly, LEAD_SIZE, LEAD_SIZE, 5.0));
            s.append_scaled_texture(tex, gsk::ScalingFilter::Trilinear, &rect(lx, ly, LEAD_SIZE, LEAD_SIZE));
            s.pop();
        } else {
            self.draw_note(s, lx + 2.0, ly + 2.0, LEAD_SIZE - 4.0);
        }
        let tx = x + TEXT_X;
        let tw = (w - TEXT_X - TEXT_PAD_R).max(0.0);
        // While the capsule narrows, a wider outgoing line is cut at the
        // text's edge rather than sliding under the cover.
        s.push_clip(&rect(tx - 3.0, 0.0, w - TEXT_X + 3.0, h));
        let t = self.line_swap.borrow().value(now, lyric_ease);
        let old = self.line_old.borrow();
        if let Some(l) = old.as_ref() {
            draw_line(s, l, tx, tw, h, -LINE_SLIDE * t, 1.0 - t);
        }
        if let Some(l) = self.line_now.borrow().as_ref() {
            let (dy, a) = if old.is_some() { (LINE_SLIDE * (1.0 - t), t) } else { (0.0, 1.0) };
            draw_line(s, l, tx, tw, h, dy, a);
        }
        s.pop();
        if fade {
            s.pop();
        }
    }

    fn draw_note(&self, s: &gtk::Snapshot, x: f32, y: f32, size: f32) {
        if self.note_icon.borrow().is_none() {
            let Some(display) = gdk::Display::default() else { return };
            let icon = gtk::IconTheme::for_display(&display).lookup_icon(
                "audio-x-generic-symbolic",
                &[],
                size as i32,
                self.pill.scale_factor(),
                gtk::TextDirection::None,
                gtk::IconLookupFlags::empty(),
            );
            *self.note_icon.borrow_mut() = Some(icon);
        }
        if let Some(icon) = self.note_icon.borrow().as_ref() {
            s.save();
            s.translate(&graphene::Point::new(x, y));
            icon.snapshot_symbolic(s, size as f64, size as f64, &[canvas::white(0.92)]);
            s.restore();
        }
    }

    /// Each animation frame, before layout: move the contents with the pill,
    /// and stop ticking once everything has settled.
    fn frame(&self, c: &Canvas) {
        let now = canvas::now_us();
        self.apply_expansion(now);
        self.update_input_region();
        let settled = self.width.borrow().done(now)
            && self.height.borrow().done(now)
            && self.expansion.borrow().done(now)
            && self.line_swap.borrow().done(now);
        if settled {
            self.line_old.borrow_mut().take();
            c.animate(false);
        }
    }

    /// Crossfades the standby and expanded contents with the pill's growth.
    fn apply_expansion(&self, now: i64) {
        let e = self.expansion.borrow().value(now, canvas::ease_in_out_cubic);
        let expanded_alpha = ((e - 0.45) / 0.55).clamp(0.0, 1.0);
        self.expanded.set_opacity(expanded_alpha as f64);
        self.expanded.set_can_target(expanded_alpha > 0.5);
        self.expanded.set_visible(expanded_alpha > 0.01);
        self.dropdown_box.set_margin_top(self.expanded_height() as i32 + 8);
    }

    fn update_input_region(&self) {
        let Some(surface) = self.window.surface() else { return };
        let now = canvas::now_us();
        let w = self.width.borrow().value(now, canvas::ease_in_out_cubic).max(self.width.borrow().to);
        let h = self.height.borrow().value(now, canvas::ease_in_out_cubic).max(self.height.borrow().to);
        let x = (WINDOW_W as f32 - w) / 2.0;
        let region = cairo::Region::create_rectangle(&cairo::RectangleInt::new(x as i32, 0, w.ceil() as i32, h.ceil() as i32 + 2));
        if self.dropdown_box.is_visible() {
            let dh = self.dropdown_box.height().max(60);
            let dx = (WINDOW_W - DROPDOWN_W) / 2;
            let _ = region.union_rectangle(&cairo::RectangleInt::new(dx, self.expanded_height() as i32, DROPDOWN_W, dh + 12));
        }
        surface.set_input_region(Some(&region));
    }

    fn toggle_dropdown(self: &Rc<Self>, which: Dropdown) {
        let next = if self.dropdown.get() == which { Dropdown::None } else { which };
        self.dropdown.set(next);
        match next {
            Dropdown::None => self.dropdown_box.set_visible(false),
            Dropdown::Output => {
                self.dropdown_header.set_text("OUTPUT AUDIO");
                self.fill_outputs();
                self.dropdown_box.set_visible(true);
            }
            Dropdown::Queue => {
                self.dropdown_header.set_text("ANTREAN");
                self.fill_queue();
                self.dropdown_box.set_visible(true);
            }
        }
        let w = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(i) = w.upgrade() {
                i.update_input_region();
            }
        });
    }

    fn clear_dropdown(&self) {
        while let Some(row) = self.dropdown_list.first_child() {
            self.dropdown_list.remove(&row);
        }
    }

    fn dropdown_row(&self, title: &str, subtitle: &str, active: bool, on: impl Fn() + 'static) {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        b.add_css_class("island-dropdown-row");
        let col = gtk::Box::new(gtk::Orientation::Vertical, 1);
        col.set_hexpand(true);
        let t = label("island-dropdown-title");
        t.set_text(title);
        col.append(&t);
        if !subtitle.is_empty() {
            let st = label("island-dropdown-subtitle");
            st.set_text(subtitle);
            col.append(&st);
        }
        b.append(&col);
        if active {
            let check = gtk::Image::from_icon_name("object-select-symbolic");
            check.add_css_class("island-check");
            b.append(&check);
        }
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&b));
        row.set_activatable(true);
        let click = gtk::GestureClick::new();
        click.connect_released(move |g, _, _, _| {
            g.set_state(gtk::EventSequenceState::Claimed);
            on();
        });
        row.add_controller(click);
        self.dropdown_list.append(&row);
    }

    fn fill_outputs(self: &Rc<Self>) {
        self.clear_dropdown();
        let (devices, current) = {
            let s = self.player.state.borrow();
            (s.devices.clone(), s.device.clone())
        };
        for d in devices {
            let active = d.name == current;
            let title = crate::ui::output_label(&d);
            let p = self.player.clone();
            let w = Rc::downgrade(self);
            let name = d.name.clone();
            self.dropdown_row(&title, if d.name == "auto" { "" } else { &d.name }, active, move || {
                p.set_device(&name);
                p.settings.borrow().save();
                if let Some(i) = w.upgrade() {
                    i.toggle_dropdown(Dropdown::None);
                }
            });
        }
    }

    fn fill_queue(self: &Rc<Self>) {
        self.clear_dropdown();
        let (queue, index) = {
            let s = self.player.state.borrow();
            (s.queue.clone(), s.index.unwrap_or(0))
        };
        if queue.is_empty() {
            self.dropdown_row("Antrean kosong", "", false, || {});
            return;
        }
        for (n, song) in queue.iter().enumerate().skip(index).take(40) {
            let p = self.player.clone();
            let w = Rc::downgrade(self);
            self.dropdown_row(&song.title, &song.artists, n == index, move || {
                p.jump(n);
                if let Some(i) = w.upgrade() {
                    i.toggle_dropdown(Dropdown::None);
                }
            });
        }
    }

    fn start_timer(self: &Rc<Self>) {
        if self.timer.borrow().is_some() {
            return;
        }
        let w = Rc::downgrade(self);
        let id = glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
            let Some(i) = w.upgrade() else { return glib::ControlFlow::Break };
            if !i.window.is_visible() {
                *i.timer.borrow_mut() = None;
                return glib::ControlFlow::Break;
            }
            i.refresh_line();
            if i.expansion.borrow().to > 0.5 {
                i.refresh_progress();
            }
            glib::ControlFlow::Continue
        });
        *self.timer.borrow_mut() = Some(id);
    }

    fn on_change(self: &Rc<Self>, c: Change) {
        match c {
            Change::Track | Change::Queue => {
                *self.last_line.borrow_mut() = None;
                self.refresh_expanded();
                self.refresh_line();
                if self.dropdown.get() == Dropdown::Queue {
                    self.fill_queue();
                }
            }
            Change::Lyrics => {
                *self.last_line.borrow_mut() = None;
                self.refresh_line();
            }
            Change::PlayState => self.refresh_play(),
            Change::Volume => {
                let v = self.player.state.borrow().volume;
                self.updating_volume.set(true);
                self.volume.set_value(v);
                self.updating_volume.set(false);
                let icon = if v <= 0.5 {
                    "audio-volume-muted-symbolic"
                } else if v < 34.0 {
                    "audio-volume-low-symbolic"
                } else if v < 67.0 {
                    "audio-volume-medium-symbolic"
                } else {
                    "audio-volume-high-symbolic"
                };
                self.volume_icon.set_icon_name(Some(icon));
            }
            Change::Devices => {
                if self.dropdown.get() == Dropdown::Output {
                    self.fill_outputs();
                }
            }
            _ => {}
        }
    }

    fn refresh_play(&self) {
        let paused = self.player.state.borrow().paused;
        self.ex_play.set_icon_name(if paused { "media-playback-start-symbolic" } else { "media-playback-pause-symbolic" });
    }

    fn refresh_expanded(self: &Rc<Self>) {
        let song = self.player.current();
        self.ex_title.set_text(&plain_text(song.as_ref().map(|s| s.title.as_str()).unwrap_or("BitChord")));
        self.ex_artist.set_text(&plain_text(song.as_ref().map(|s| s.artists.as_str()).unwrap_or("Tidak ada yang diputar")));
        art::set_picture(&self.ex_cover, song.as_ref().and_then(|s| s.thumb.as_deref()), 120);
        self.refresh_cover(song.as_ref().and_then(|s| s.thumb.clone()));
        self.ex_lyric.set_visible(self.player.settings.borrow().island_lyrics);
        self.refresh_play();
        self.refresh_progress();
    }

    /// The standby pill's cover, from the same cache as the card's.
    fn refresh_cover(self: &Rc<Self>, url: Option<String>) {
        if *self.cover_url.borrow() == url {
            return;
        }
        *self.cover_url.borrow_mut() = url.clone();
        *self.cover.borrow_mut() = None;
        self.pill.queue_draw();
        let Some(url) = url else { return };
        let w = Rc::downgrade(self);
        let want = url.clone();
        art::load(&url, 120, move |t| {
            let Some(i) = w.upgrade() else { return };
            if i.cover_url.borrow().as_deref() == Some(want.as_str()) {
                *i.cover.borrow_mut() = t;
                i.pill.queue_draw();
            }
        });
    }

    fn refresh_progress(&self) {
        let pos = self.player.position_ms();
        let dur = self.player.duration_ms();
        self.ex_elapsed.set_text(&format_time(pos));
        self.ex_total.set_text(&format_time(dur));
        self.progress.set(if dur > 0 { (pos as f32 / dur as f32).clamp(0.0, 1.0) } else { 0.0 });
        self.ex_progress.queue_draw();
    }

    /// The current lyric line, slid up into the standby pill when it changes.
    fn refresh_line(self: &Rc<Self>) {
        let song = self.player.current();
        let show_lyrics = self.player.settings.borrow().island_lyrics;
        let lyrics = self.player.lyrics();
        let ms = (self.player.position_ms() as i64 + self.player.settings.borrow().lyrics_offset_ms).max(0) as u64;
        let (index, text) = match (&song, &lyrics) {
            (None, _) => (None, "BitChord".to_string()),
            (Some(s), Some(l)) if show_lyrics && l.synced => match l.index_at(ms) {
                Some(i) if ms < l.lines[i].end + 1500 || l.lines.get(i + 1).is_none_or(|n| n.start <= ms + 1500) => {
                    (Some(i), l.lines[i].text.clone())
                }
                Some(_) => (None, "♪".to_string()),
                None => (None, format!("{} — {}", s.title, s.artists)),
            },
            (Some(s), _) => (None, format!("{} — {}", s.title, s.artists)),
        };
        let text = plain_text(&text).into_owned();
        let key = (index, text.clone());
        if self.last_line.borrow().as_ref() == Some(&key) {
            return;
        }
        let first = self.last_line.borrow().is_none();
        *self.last_line.borrow_mut() = Some(key);
        self.ex_lyric.set_text(&text);
        let line = self.layout_line(&text);
        let size = standby_size_for(&line);
        let animate = !first && self.window.is_visible();
        let previous = self.line_now.borrow_mut().replace(line);
        if animate && previous.is_some() {
            *self.line_old.borrow_mut() = previous;
            let now = canvas::now_us();
            *self.line_swap.borrow_mut() = Tween { from: 0.0, to: 1.0, start: now, duration_us: LINE_SWAP_MS * 1000 };
        } else {
            *self.line_old.borrow_mut() = None;
            *self.line_swap.borrow_mut() = Tween::settled(1.0);
        }
        // The capsule eases to the new line's width (and height for two lines).
        if size != self.standby_size.get() {
            self.standby_size.set(size);
            self.retarget();
        }
        self.pill.animate(true);
    }

    /// Lays the line out exactly as it will be drawn: one line if it fits
    /// the widest capsule, otherwise wrapped to two centred lines and
    /// ellipsized after that.
    fn layout_line(&self, text: &str) -> PillLine {
        let layout = self.pill.create_pango_layout(Some(text));
        layout.set_font_description(Some(&standby_font()));
        let max_text = STANDBY_MAX_W - TEXT_X - TEXT_PAD_R;
        let (ink, logical) = layout.pixel_extents();
        if logical.width() as f32 <= max_text {
            let symbol = !text.chars().any(char::is_alphanumeric);
            let (y, h) = if symbol { (ink.y() as f32, ink.height() as f32) } else { (logical.y() as f32, logical.height() as f32) };
            return PillLine { layout, x: logical.x() as f32, w: logical.width() as f32, y, h, two: false };
        }
        layout.set_width((max_text * pango::SCALE as f32) as i32);
        layout.set_wrap(pango::WrapMode::WordChar);
        layout.set_height(-2);
        layout.set_ellipsize(pango::EllipsizeMode::End);
        layout.set_alignment(pango::Alignment::Center);
        // Words wrap whole: no inserted hyphens.
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrInt::new_insert_hyphens(false));
        layout.set_attributes(Some(&attrs));
        let (_, logical) = layout.pixel_extents();
        let two = layout.line_count() > 1;
        PillLine { layout, x: logical.x() as f32, w: logical.width() as f32, y: logical.y() as f32, h: logical.height() as f32, two }
    }
}

/// The capsule that fits `line`: its text plus the cover and padding,
/// never narrower than a pill should look, never wider than the card.
fn standby_size_for(line: &PillLine) -> (f32, f32) {
    let w = (TEXT_X + line.w + TEXT_PAD_R).ceil().clamp(STANDBY_MIN_W, STANDBY_MAX_W);
    (w, if line.two { STANDBY_H_TWO } else { STANDBY_H })
}

/// Draws a standby line centred in the text area at `tx`..`tx + tw`,
/// shifted by `dy` and faded to `alpha` while lines swap.
fn draw_line(s: &gtk::Snapshot, l: &PillLine, tx: f32, tw: f32, h: f32, dy: f32, alpha: f32) {
    if alpha <= 0.01 {
        return;
    }
    let x = (tx + (tw - l.w) / 2.0 - l.x).round();
    let y = ((h - l.h) / 2.0 - l.y + dy).round();
    let fade = alpha < 0.999;
    if fade {
        s.push_opacity(alpha as f64);
    }
    s.save();
    s.translate(&graphene::Point::new(x, y));
    s.append_layout(&l.layout, &canvas::white(0.96));
    s.restore();
    if fade {
        s.pop();
    }
}

fn canvas_after(ms: u64, f: impl FnOnce() + 'static) -> glib::SourceId {
    glib::timeout_add_local_once(std::time::Duration::from_millis(ms), f)
}

pub fn find_monitor(display: &gdk::Display, connector: &str) -> Option<gdk::Monitor> {
    let list = display.monitors();
    (0..list.n_items()).find_map(|i| {
        let m = list.item(i)?.downcast::<gdk::Monitor>().ok()?;
        (m.connector().as_deref() == Some(connector)).then_some(m)
    })
}

pub fn monitors() -> Vec<(String, String)> {
    let Some(display) = gdk::Display::default() else { return vec![] };
    let list = display.monitors();
    (0..list.n_items())
        .filter_map(|i| {
            let m = list.item(i)?.downcast::<gdk::Monitor>().ok()?;
            let c = m.connector()?.to_string();
            let g = m.geometry();
            let desc = m.model().map(|x| x.to_string()).unwrap_or_default();
            Some((c.clone(), format!("{c} — {desc} ({}×{})", g.width(), g.height())))
        })
        .collect()
}
