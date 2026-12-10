//! The now-playing lyrics panel, after the phone build's renderer:
//! word-by-word wipe with a feathered edge, sung words rising and blooming,
//! lines away from the sung one dimmed and blurred by distance, and the rows
//! fanning out as the panel hands over from one line to the next.

use super::canvas::{self, lyric_ease, rect, white, Canvas, Tween};
use crate::lyrics::Lyrics;
use gtk::prelude::*;
use gtk::{gdk, glib, graphene, gsk, pango};
use std::cell::RefCell;
use std::rc::Rc;

const FONT_PX: f64 = 32.0;
const LINE_GAP: f32 = 26.0;
const PAD_X: f32 = 28.0;
const FOCUS_AT: f32 = 0.30;
const UNSUNG_ALPHA: f32 = 0.45;
const GLOW_ALPHA: f32 = 0.62;
const GLOW_RADIUS: f64 = 6.0;
const WIPE_FEATHER: f32 = 30.0;
const WORD_RISE: f32 = 2.0;
const INACTIVE_SCALE: f32 = 0.98;
const LINE_FALLOFF_ALPHA: [f32; 5] = [1.0, 0.8, 0.7, 0.58, 0.46];
const LINE_FALLOFF_BLUR: [f64; 5] = [0.0, 1.0, 1.0, 1.7, 2.4];
const STAGGER_STEPS: usize = 3;
const STAGGER_FRACTION: f32 = 0.06;
const SCROLL_LEAD_MIN_MS: u64 = 350;
const SCROLL_LEAD_MAX_MS: u64 = 500;
const LYRIC_SETTLE_MS: i64 = 400;
const GAP_MIN_MS: u64 = 4500;
const GAP_ROW: f32 = 40.0;
const GAP_DOT: f32 = 13.0;
const GAP_DOT_GAP: f32 = 5.0;
const GAP_DOT_REST: f32 = 0.25;
const GAP_REST_SCALE: f32 = 0.76;
const GLOW_MIN_WORD_MS: u64 = 900;
const BROWSE_RESUME_MS: i64 = 2500;

#[derive(Clone, Copy, Debug)]
enum Row {
    Line(usize),
    Gap { start: u64, end: u64 },
}

/// One run of a word on one visual line of its layout, in px.
#[derive(Clone, Copy, Debug)]
pub(super) struct Segment {
    pub word: usize,
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    pub y1: f32,
}

struct LineLayout {
    layout: pango::Layout,
    height: f32,
    width: f32,
    segments: Vec<Segment>,
}

struct Inner {
    lyrics: Option<Rc<Lyrics>>,
    rows: Vec<Row>,
    layouts: Vec<LineLayout>,
    built_width: f32,
    focus: Option<usize>,
    scroll: Tween,
    emphasis: Vec<Tween>,
    browse: f32,
    browse_at: i64,
    browse_return: Tween,
    message: Option<String>,
    blur: bool,
    glow: bool,
    offset_ms: i64,
}

#[derive(Clone)]
pub struct LyricsView {
    pub canvas: Canvas,
    inner: Rc<RefCell<Inner>>,
    clock: Rc<dyn Fn() -> (u64, bool)>,
    on_seek: Rc<RefCell<Option<Box<dyn Fn(u64)>>>>,
}

fn font() -> pango::FontDescription {
    let mut fd = pango::FontDescription::new();
    fd.set_family("SF Pro Display,Inter,Noto Sans,Cantarell,sans-serif");
    fd.set_weight(pango::Weight::Bold);
    fd.set_absolute_size(FONT_PX * pango::SCALE as f64);
    fd
}

impl LyricsView {
    /// `clock` answers (position in ms, whether playback is running).
    pub fn new(clock: impl Fn() -> (u64, bool) + 'static) -> Self {
        let inner = Rc::new(RefCell::new(Inner {
            lyrics: None,
            rows: vec![],
            layouts: vec![],
            built_width: 0.0,
            focus: None,
            scroll: Tween::settled(0.0),
            emphasis: vec![],
            browse: 0.0,
            browse_at: 0,
            browse_return: Tween::settled(0.0),
            message: Some("Memuat lirik…".into()),
            blur: true,
            glow: true,
            offset_ms: 0,
        }));
        let clock: Rc<dyn Fn() -> (u64, bool)> = Rc::new(clock);
        let view = LyricsView {
            canvas: Canvas::default(),
            inner,
            clock,
            on_seek: Rc::new(RefCell::new(None)),
        };
        view.canvas.set_hexpand(true);
        view.canvas.set_vexpand(true);
        view.canvas.set_overflow(gtk::Overflow::Hidden);
        view.canvas.add_css_class("lyrics-view");
        let v = view.clone();
        view.canvas.set_draw(move |c, s, w, h| v.draw(c, s, w, h));
        view.install_input();
        let v = view.clone();
        view.canvas.connect_map(move |_| v.wake());
        let v = view.clone();
        view.canvas.connect_unmap(move |_| v.canvas.animate(false));
        view
    }

    pub fn connect_seek(&self, f: impl Fn(u64) + 'static) {
        *self.on_seek.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_effects(&self, blur: bool, glow: bool, offset_ms: i64) {
        let mut i = self.inner.borrow_mut();
        i.blur = blur;
        i.glow = glow;
        i.offset_ms = offset_ms;
        drop(i);
        self.canvas.queue_draw();
    }

    pub fn set_loading(&self) {
        let mut i = self.inner.borrow_mut();
        i.lyrics = None;
        i.rows.clear();
        i.layouts.clear();
        i.message = Some("Memuat lirik…".into());
        drop(i);
        self.canvas.animate(false);
        self.canvas.queue_draw();
    }

    pub fn set_lyrics(&self, lyrics: Option<Rc<Lyrics>>) {
        let mut i = self.inner.borrow_mut();
        i.message = match &lyrics {
            None => Some("Lirik tidak tersedia untuk lagu ini".into()),
            Some(l) if l.lines.is_empty() => Some("♪  Instrumental  ♪".into()),
            _ => None,
        };
        i.rows = lyrics.as_ref().map(|l| rows_for(l)).unwrap_or_default();
        i.lyrics = lyrics;
        i.layouts.clear();
        i.built_width = 0.0;
        i.focus = None;
        i.scroll = Tween::settled(0.0);
        i.browse = 0.0;
        i.emphasis = vec![Tween::settled(0.0); i.rows.len()];
        drop(i);
        self.wake();
    }

    /// Something changed (play/pause, seek): pick the animation back up.
    pub fn wake(&self) {
        if !self.canvas.is_mapped() {
            return;
        }
        self.canvas.animate(true);
        self.canvas.queue_draw();
    }

    fn install_input(&self) {
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let v = self.clone();
        scroll.connect_scroll(move |_, _, dy| {
            let mut i = v.inner.borrow_mut();
            i.browse += dy as f32 * 48.0;
            i.browse_at = canvas::now_us();
            i.browse_return = Tween::settled(i.browse);
            drop(i);
            v.wake();
            glib::Propagation::Stop
        });
        self.canvas.add_controller(scroll);

        let click = gtk::GestureClick::new();
        let v = self.clone();
        click.connect_released(move |_, _, _x, y| {
            if let Some(ms) = v.line_at(y as f32) {
                if let Some(f) = v.on_seek.borrow().as_ref() {
                    f(ms);
                }
                let mut i = v.inner.borrow_mut();
                i.browse = 0.0;
                i.browse_return = Tween::settled(0.0);
                drop(i);
                v.wake();
            }
        });
        self.canvas.add_controller(click);
    }

    fn line_at(&self, y: f32) -> Option<u64> {
        let i = self.inner.borrow();
        let lyrics = i.lyrics.as_ref()?;
        if !lyrics.synced {
            return None;
        }
        let h = self.canvas.height() as f32;
        let now = canvas::now_us();
        let scroll = i.scroll.value(now, lyric_ease) + i.browse;
        let mut top = h * FOCUS_AT - scroll;
        for (r, row) in i.rows.iter().enumerate() {
            let rh = row_height(&i, r);
            if y >= top && y < top + rh {
                if let Row::Line(l) = row {
                    return Some(lyrics.lines[*l].start);
                }
            }
            top += rh;
        }
        None
    }

    fn build(&self, i: &mut Inner, width: f32) {
        let Some(lyrics) = i.lyrics.clone() else { return };
        let ctx = self.canvas.pango_context();
        let mut fd = font();
        // Full size from ~560 px wide; a half-screen tile gets smaller type
        // so lines don't break after every word.
        let px = (width as f64 / 17.5).clamp(22.0, FONT_PX);
        fd.set_absolute_size(px * pango::SCALE as f64);
        let wrap = ((width - PAD_X * 2.0).max(100.0) * pango::SCALE as f32) as i32;
        // Words wrap whole, as on the phone: no inserted hyphens.
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrInt::new_insert_hyphens(false));
        i.layouts = lyrics
            .lines
            .iter()
            .map(|line| {
                let layout = pango::Layout::new(&ctx);
                layout.set_font_description(Some(&fd));
                layout.set_wrap(pango::WrapMode::WordChar);
                layout.set_width(wrap);
                layout.set_attributes(Some(&attrs));
                layout.set_text(&line.text);
                let (_, logical) = layout.pixel_extents();
                let segments = segments_for(&layout, line);
                LineLayout { layout, height: logical.height() as f32, width: logical.width() as f32, segments }
            })
            .collect();
        i.built_width = width;
    }

    fn draw(&self, c: &Canvas, s: &gtk::Snapshot, w: f32, h: f32) {
        let (pos, running) = (self.clock)();
        let now = canvas::now_us();
        let mut i = self.inner.borrow_mut();
        let ms = (pos as i64 + i.offset_ms).max(0) as u64;

        if let Some(msg) = i.message.clone() {
            drop(i);
            let layout = c.create_pango_layout(Some(&msg));
            let mut fd = font();
            fd.set_absolute_size(22.0 * pango::SCALE as f64);
            layout.set_font_description(Some(&fd));
            let (_, ext) = layout.pixel_extents();
            s.save();
            s.translate(&graphene::Point::new(PAD_X, h * 0.42 - ext.height() as f32 / 2.0));
            s.append_layout(&layout, &white(0.55));
            s.restore();
            c.animate(false);
            return;
        }
        if (i.built_width - w).abs() > 0.5 || i.layouts.is_empty() {
            self.build(&mut i, w);
        }
        let Some(lyrics) = i.lyrics.clone() else { return };

        if !lyrics.synced {
            // Plain lyrics: a quiet, scrollable column.
            let mut y = 24.0 - i.browse.max(0.0);
            for l in &i.layouts {
                if y + l.height > 0.0 && y < h {
                    s.save();
                    s.translate(&graphene::Point::new(PAD_X, y));
                    s.append_layout(&l.layout, &white(0.85));
                    s.restore();
                }
                y += l.height + LINE_GAP * 0.6;
            }
            c.animate(false);
            return;
        }

        // Which row the panel should be on, a run-up ahead of the line itself.
        let lead = scroll_lead(&lyrics, ms);
        let focus = focus_row(&i.rows, &lyrics, ms + lead);
        if focus != i.focus {
            let target = focus.map(|f| (0..f).map(|r| row_height(&i, r)).sum::<f32>()).unwrap_or(0.0);
            let jump = i.focus.is_none() || (target - i.scroll.to).abs() > h * 3.0;
            if jump {
                i.scroll = Tween::settled(target);
            } else {
                i.scroll.retarget(target, now, lead as i64, lyric_ease);
            }
            for (r, e) in i.emphasis.iter_mut().enumerate() {
                e.retarget(if Some(r) == focus { 1.0 } else { 0.0 }, now, LYRIC_SETTLE_MS, lyric_ease);
            }
            i.focus = focus;
        }

        // Browsing by wheel eases back to the sung line after a pause.
        if i.browse != 0.0 && now - i.browse_at > BROWSE_RESUME_MS * 1000 {
            if i.browse_return.to != 0.0 || i.browse_return.from == i.browse_return.to {
                let b = i.browse;
                i.browse_return = Tween { from: b, to: 0.0, start: now, duration_us: 600_000 };
            }
            let v = i.browse_return.value(now, lyric_ease);
            i.browse = if i.browse_return.done(now) { 0.0 } else { v };
        }

        let run = i.scroll;
        let span_us = (run.duration_us as f32 * STAGGER_FRACTION) as i64;
        let mut top_base = h * FOCUS_AT - i.browse;
        let focus_idx = i.focus.unwrap_or(0);
        let mut animating = !run.done(now) || i.browse != 0.0 || i.emphasis.iter().any(|e| !e.done(now));

        for r in 0..i.rows.len() {
            let rh = row_height(&i, r);
            // Rows behind the one being scrolled to set off a little later.
            let steps = r.saturating_sub(focus_idx).min(STAGGER_STEPS) as i64;
            let scroll = run.value(now - steps * span_us, lyric_ease);
            let y = top_base - scroll;
            top_base += rh;
            if y + rh < -40.0 || y > h + 40.0 {
                continue;
            }
            let distance = (r as i64 - focus_idx as i64).unsigned_abs() as usize;
            let emph = i.emphasis.get(r).map(|e| e.value(now, lyric_ease)).unwrap_or(0.0);
            match i.rows[r] {
                Row::Gap { start, end } => {
                    let active = i.focus == Some(r) && ms >= start && ms < end;
                    draw_gap(s, PAD_X, y, ms, start, end, active, emph);
                    if active {
                        animating = true;
                    }
                }
                Row::Line(l) => {
                    let ll = &i.layouts[l];
                    let line = &lyrics.lines[l];
                    let falloff = LINE_FALLOFF_ALPHA[distance.min(4)];
                    let blur = if i.blur { LINE_FALLOFF_BLUR[distance.min(4)] * (1.0 - emph as f64) } else { 0.0 };
                    let scale = canvas::lerp(INACTIVE_SCALE, 1.0, emph);
                    s.save();
                    s.translate(&graphene::Point::new(PAD_X, y));
                    // Scale about the line's left edge, as the phone does.
                    s.translate(&graphene::Point::new(0.0, ll.height / 2.0));
                    s.scale(scale, scale);
                    s.translate(&graphene::Point::new(0.0, -ll.height / 2.0));
                    let sung_now = i.focus == Some(r) && ms >= line.start && ms < line.end + 200;
                    if blur > 0.05 {
                        s.push_blur(blur);
                    }
                    if sung_now && !line.words.is_empty() {
                        draw_wiped_line(s, ll, line, ms, i.glow);
                        if running {
                            animating = true;
                        }
                    } else {
                        // Dim by distance; the line being handed to lights up as it arrives.
                        let a = canvas::lerp(UNSUNG_ALPHA * falloff, 1.0, emph);
                        s.append_layout(&ll.layout, &white(a.min(1.0)));
                    }
                    if blur > 0.05 {
                        s.pop();
                    }
                    s.restore();
                }
            }
        }

        let credit_y = top_base - run.value(now, lyric_ease) + 12.0;
        if !lyrics.source.is_empty() && credit_y < h - 10.0 && credit_y > 0.0 {
            let layout = c.create_pango_layout(Some(&format!("Lirik dari {}", lyrics.source)));
            let mut fd = font();
            fd.set_weight(pango::Weight::Normal);
            fd.set_absolute_size(13.0 * pango::SCALE as f64);
            layout.set_font_description(Some(&fd));
            s.save();
            s.translate(&graphene::Point::new(PAD_X, credit_y));
            s.append_layout(&layout, &white(0.4));
            s.restore();
        }

        drop(i);
        if animating && running {
            c.animate(true);
        } else if animating {
            // Paused mid-transition: finish the transition, then rest.
            c.animate(true);
            let still = !self.inner.borrow().scroll.done(now) || self.inner.borrow().emphasis.iter().any(|e| !e.done(now));
            if !still {
                c.animate(false);
            }
        } else {
            c.animate(false);
            if running {
                self.sleep_until_next_line(ms, lead);
            }
        }
    }

    /// Line-synced lyrics have nothing to move between lines: sleep until the
    /// next one is due instead of drawing frames nobody can tell apart.
    fn sleep_until_next_line(&self, ms: u64, lead: u64) {
        let next = {
            let i = self.inner.borrow();
            let Some(l) = i.lyrics.as_ref() else { return };
            l.lines.iter().map(|x| x.start).find(|&st| st > ms + lead)
        };
        let Some(next) = next else { return };
        let wait = (next - lead).saturating_sub(ms).clamp(16, 30_000);
        let v = self.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(wait), move || v.wake());
    }
}

fn rows_for(l: &Lyrics) -> Vec<Row> {
    let mut rows = Vec::new();
    if !l.synced {
        return (0..l.lines.len()).map(Row::Line).collect();
    }
    if let Some(first) = l.lines.first() {
        if first.start >= GAP_MIN_MS {
            rows.push(Row::Gap { start: 0, end: first.start });
        }
    }
    for (i, line) in l.lines.iter().enumerate() {
        rows.push(Row::Line(i));
        if let Some(next) = l.lines.get(i + 1) {
            let end = line.words.last().map(|w| w.end).unwrap_or(line.end).min(line.end);
            if next.start.saturating_sub(end) >= GAP_MIN_MS {
                rows.push(Row::Gap { start: end, end: next.start });
            }
        }
    }
    rows
}

fn row_height(i: &Inner, r: usize) -> f32 {
    match i.rows[r] {
        Row::Gap { .. } => GAP_ROW + LINE_GAP * 0.6,
        Row::Line(l) => i.layouts.get(l).map(|x| x.height).unwrap_or(FONT_PX as f32 * 1.3) + LINE_GAP,
    }
}

fn focus_row(rows: &[Row], l: &Lyrics, ms: u64) -> Option<usize> {
    let mut focus = None;
    for (r, row) in rows.iter().enumerate() {
        let start = match row {
            Row::Line(i) => l.lines[*i].start,
            Row::Gap { start, .. } => *start,
        };
        if start <= ms {
            focus = Some(r);
        } else {
            break;
        }
    }
    focus
}

fn scroll_lead(l: &Lyrics, ms: u64) -> u64 {
    let Some(cur) = l.index_at(ms) else { return SCROLL_LEAD_MIN_MS };
    let Some(next) = l.lines.get(cur + 1) else { return SCROLL_LEAD_MIN_MS };
    next.start.saturating_sub(l.lines[cur].end).clamp(SCROLL_LEAD_MIN_MS, SCROLL_LEAD_MAX_MS)
}

/// Where each word sits on the wrapped layout, split at line wraps. Works for
/// any alignment: each visual line's own offset is added.
pub(super) fn segments_for(layout: &pango::Layout, line: &crate::lyrics::Line) -> Vec<Segment> {
    if line.words.is_empty() {
        return vec![];
    }
    let text = &line.text;
    // Map each word onto a byte range of the line text, in order.
    let mut ranges = Vec::new();
    let mut cursor = 0usize;
    for w in &line.words {
        let needle = w.text.trim();
        if needle.is_empty() {
            ranges.push(None);
            continue;
        }
        match text[cursor..].find(needle) {
            Some(off) => {
                let a = cursor + off;
                let b = a + needle.len();
                ranges.push(Some((a, b)));
                cursor = b;
            }
            None => ranges.push(None),
        }
    }
    // The visual lines: where each starts in the text, and its vertical range.
    let mut visual = Vec::new();
    let mut iter = layout.iter();
    loop {
        let Some(pl) = iter.line_readonly() else { break };
        let (y0, y1) = iter.line_yrange();
        let (_, extents) = iter.line_extents();
        let lx = extents.x() as f32 / pango::SCALE as f32;
        visual.push((iter.index() as usize, pl, y0, y1, lx));
        if !iter.next_line() {
            break;
        }
    }
    let mut out = Vec::new();
    for (n, (ls, pl, y0, y1, lx)) in visual.iter().enumerate() {
        let le = visual.get(n + 1).map(|v| v.0).unwrap_or(text.len());
        for (wi, r) in ranges.iter().enumerate() {
            let Some((a, b)) = r else { continue };
            let (a, b) = ((*a).max(*ls), (*b).min(le));
            if a >= b {
                continue;
            }
            let x0 = pl.index_to_x(a as i32, false) as f32 / pango::SCALE as f32;
            // The end of a run that stops at the wrap sits at the line's far edge.
            let x1 = if b >= le && n + 1 < visual.len() {
                let (_, logical) = pl.pixel_extents();
                (logical.x() + logical.width()) as f32
            } else {
                pl.index_to_x(b as i32, false) as f32 / pango::SCALE as f32
            };
            let (x0, x1) = (x0.min(x1) + lx, x0.max(x1) + lx);
            out.push(Segment { word: wi, x0, x1, y0: *y0 as f32 / pango::SCALE as f32, y1: *y1 as f32 / pango::SCALE as f32 });
        }
    }
    out
}

fn draw_wiped_line(s: &gtk::Snapshot, ll: &LineLayout, line: &crate::lyrics::Line, ms: u64, glow: bool) {
    if ll.segments.is_empty() {
        s.append_layout(&ll.layout, &white(1.0));
        return;
    }
    for seg in &ll.segments {
        let w = &line.words[seg.word];
        let dur = w.end.saturating_sub(w.start).max(1);
        let p = ((ms as f32 - w.start as f32) / dur as f32).clamp(0.0, 1.0);
        let lift = WORD_RISE * canvas::ease_in_out_cubic(p);
        let clip = rect(seg.x0 - 1.0, seg.y0 - 6.0, seg.x1 - seg.x0 + 2.0, seg.y1 - seg.y0 + 12.0);
        s.save();
        s.translate(&graphene::Point::new(0.0, -lift));
        s.push_clip(&clip);
        // Bloom behind a held note.
        if glow && dur >= GLOW_MIN_WORD_MS && p > 0.0 && p < 1.0 {
            let bell = (p * std::f32::consts::PI).sin();
            s.push_blur(GLOW_RADIUS);
            s.push_opacity((GLOW_ALPHA * bell) as f64);
            s.append_layout(&ll.layout, &white(1.0));
            s.pop();
            s.pop();
        }
        s.append_layout(&ll.layout, &white(UNSUNG_ALPHA));
        if p > 0.0 {
            let width = seg.x1 - seg.x0;
            let edge = seg.x0 + (width + WIPE_FEATHER) * p - WIPE_FEATHER;
            s.push_mask(gsk::MaskMode::Alpha);
            // The mask: solid up to the wipe, then a feathered edge.
            s.append_color(&white(1.0), &rect(seg.x0 - 1.0, clip.y(), (edge - seg.x0 + 1.0).max(0.0), clip.height()));
            s.append_linear_gradient(
                &rect(edge, clip.y(), WIPE_FEATHER, clip.height()),
                &graphene::Point::new(edge, 0.0),
                &graphene::Point::new(edge + WIPE_FEATHER, 0.0),
                &[gsk::ColorStop::new(0.0, white(1.0)), gsk::ColorStop::new(1.0, white(0.0))],
            );
            s.pop();
            s.append_layout(&ll.layout, &white(1.0));
            s.pop();
        }
        s.pop();
        s.restore();
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_gap(s: &gtk::Snapshot, x: f32, y: f32, ms: u64, start: u64, end: u64, active: bool, emph: f32) {
    let total = (end - start).max(1) as f32;
    let p = ((ms as f32 - start as f32) / total).clamp(0.0, 1.0);
    // Breathing while the break runs; at rest otherwise.
    let breath = if active { 1.0 + 0.06 * ((ms as f32 / 1000.0) * std::f32::consts::TAU / 2.4).sin() } else { 1.0 };
    let scale = canvas::lerp(GAP_REST_SCALE, 1.0, emph) * breath;
    let cy = y + GAP_ROW / 2.0;
    for d in 0..3 {
        let lit = if active { ((p * 3.0) - d as f32).clamp(0.0, 1.0) } else { 0.0 };
        let alpha = canvas::lerp(GAP_DOT_REST, 1.0, lit) * canvas::lerp(0.6, 1.0, emph);
        let size = GAP_DOT * scale;
        let cx = x + d as f32 * (GAP_DOT + GAP_DOT_GAP) + GAP_DOT / 2.0;
        canvas::fill_rounded(s, cx - size / 2.0, cy - size / 2.0, size, size, size / 2.0, &white(alpha));
    }
}

#[allow(dead_code)]
fn _assert_types(_: gdk::RGBA) {}
