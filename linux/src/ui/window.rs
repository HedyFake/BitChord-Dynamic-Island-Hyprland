//! The main window: sidebar, pages, queue panel, the player dock, and the
//! full-window now-playing view with the artwork mesh and lyrics.

use super::lyrics_view::LyricsView;
use super::mesh::Mesh;
use super::{clear, icon_button, label, message_page, section, spinner_page, Navigator};
use crate::art;
use crate::model::{format_time, Link, Page, SectionLayout, Song};
use crate::palette;
use crate::player::{Change, Player, Repeat};
use crate::task;
use crate::ytm;
use adw::prelude::*;
use gtk::{gdk, glib, pango};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct MainWindow {
    pub window: adw::ApplicationWindow,
    player: Rc<Player>,
    root: gtk::Stack,
    content: gtk::Stack,
    history: RefCell<Vec<String>>,
    back: gtk::Button,
    sidebar: gtk::ListBox,
    home_box: gtk::Box,
    explore_box: gtk::Box,
    search_box: gtk::Box,
    page_box: gtk::Box,
    page_scroll: gtk::ScrolledWindow,
    search_entry: gtk::SearchEntry,
    suggest_pop: gtk::Popover,
    suggest_list: gtk::ListBox,
    suggest_gen: Cell<u64>,
    home_more: RefCell<Option<String>>,
    home_loading: Cell<bool>,
    // Dock.
    dock_art: art::Art,
    dock_title: gtk::Label,
    dock_artist: gtk::Label,
    dock_play: gtk::Button,
    dock_shuffle: gtk::ToggleButton,
    dock_repeat: gtk::Button,
    dock_scale: gtk::Scale,
    dock_elapsed: gtk::Label,
    dock_total: gtk::Label,
    dock_volume: gtk::Scale,
    dock_volume_icon: gtk::Image,
    output_list: gtk::ListBox,
    // Queue panel.
    queue_revealer: gtk::Revealer,
    queue_list: gtk::ListBox,
    // Now playing.
    mesh: Mesh,
    lyrics: LyricsView,
    np_art: art::Art,
    np_title: gtk::Label,
    np_artist: gtk::Label,
    np_play: gtk::Button,
    np_scale: gtk::Scale,
    np_elapsed: gtk::Label,
    np_total: gtk::Label,
    np_shuffle: gtk::ToggleButton,
    np_repeat: gtk::Button,
    np_stats: gtk::Label,
    /// The floating-lyrics toggles in the dock and the now-playing view.
    float_toggles: [gtk::ToggleButton; 2],
    accent: gtk::CssProvider,
    seeking: Cell<Option<glib::SourceId>>,
    updating: Cell<bool>,
    sleep: RefCell<Option<glib::SourceId>>,
    sleep_after_track: Cell<bool>,
    sleep_label: gtk::Label,
    timer: RefCell<Option<glib::SourceId>>,
    settings_page: RefCell<Option<gtk::Widget>>,
    pub on_settings_changed: RefCell<Option<Rc<dyn Fn()>>>,
    this: RefCell<std::rc::Weak<MainWindow>>,
}

impl Navigator for MainWindow {
    fn open_link(&self, link: &Link) {
        if let Some(me) = self.this.borrow().upgrade() {
            me.open_browse(link.browse_id.clone(), link.params.clone(), link.title.clone());
        }
    }
    fn player(&self) -> Rc<Player> {
        self.player.clone()
    }
}

fn scale(min: f64, max: f64, class: &str) -> gtk::Scale {
    let s = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, 1.0);
    s.set_draw_value(false);
    s.add_css_class(class);
    s
}

fn transport(player: &Rc<Player>, big: bool) -> (gtk::Box, gtk::ToggleButton, gtk::Button, gtk::Button) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, if big { 18 } else { 10 });
    row.set_halign(gtk::Align::Center);
    let shuffle = gtk::ToggleButton::new();
    shuffle.set_icon_name("media-playlist-shuffle-symbolic");
    shuffle.set_tooltip_text(Some("Acak"));
    shuffle.add_css_class("flat");
    shuffle.add_css_class("icon-button");
    let prev = icon_button("media-skip-backward-symbolic", "Sebelumnya");
    let play = gtk::Button::from_icon_name("media-playback-start-symbolic");
    play.add_css_class(if big { "play-big" } else { "play" });
    play.set_tooltip_text(Some("Putar/Jeda"));
    let next = icon_button("media-skip-forward-symbolic", "Berikutnya");
    let repeat = icon_button("media-playlist-repeat-symbolic", "Ulangi");
    for b in [&prev, &next] {
        if big {
            b.add_css_class("big-icon");
        }
    }
    row.append(&shuffle);
    row.append(&prev);
    row.append(&play);
    row.append(&next);
    row.append(&repeat);
    let p = player.clone();
    shuffle.connect_clicked(move |b| p.set_shuffle(b.is_active()));
    let p = player.clone();
    prev.connect_clicked(move |_| p.previous());
    let p = player.clone();
    play.connect_clicked(move |_| p.toggle());
    let p = player.clone();
    next.connect_clicked(move |_| p.next());
    let p = player.clone();
    repeat.connect_clicked(move |_| p.cycle_repeat());
    (row, shuffle, play, repeat)
}

impl MainWindow {
    pub fn new(app: &adw::Application, player: Rc<Player>) -> Rc<MainWindow> {
        let (mut w, mut h) = {
            let s = player.settings.borrow();
            (s.window_width, s.window_height)
        };
        // Never open bigger than the screen (1366×768 laptops, bars on top).
        let usable = crate::hypr::monitors()
            .into_iter()
            .find(|m| m.focused)
            .map(|m| (m.w, m.h - m.reserved_top))
            .or_else(|| {
                let d = gdk::Display::default()?;
                let m = d.monitors().item(0)?.downcast::<gdk::Monitor>().ok()?;
                Some((m.geometry().width() as f64, m.geometry().height() as f64))
            });
        if let Some((mw, mh)) = usable {
            w = w.min((mw * 0.94) as i32).max(860);
            h = h.min((mh * 0.92) as i32).max(560);
        }
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("BitChord")
            .default_width(w)
            .default_height(h)
            .width_request(600)
            .height_request(480)
            .icon_name(crate::APP_ID)
            .build();
        window.add_css_class("bitchord");

        // ── Sidebar ──────────────────────────────────────────────────────
        let sidebar = gtk::ListBox::new();
        sidebar.add_css_class("sidebar-list");
        sidebar.set_selection_mode(gtk::SelectionMode::Single);
        let mut side_labels: Vec<gtk::Label> = Vec::new();
        for (name, icon, text) in [
            ("home", "go-home-symbolic", "Beranda"),
            ("explore", "find-location-symbolic", "Jelajahi"),
            ("search", "system-search-symbolic", "Cari"),
            ("settings", "emblem-system-symbolic", "Pengaturan"),
        ] {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            b.append(&gtk::Image::from_icon_name(icon));
            let l = label(text, "sidebar-label");
            b.append(&l);
            side_labels.push(l);
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&b));
            row.set_widget_name(name);
            sidebar.append(&row);
        }
        let brand = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        brand.add_css_class("brand");
        let logo = gtk::Image::from_icon_name(crate::APP_ID);
        logo.set_pixel_size(28);
        brand.append(&logo);
        let brand_label = label("BitChord", "brand-label");
        brand.append(&brand_label);
        side_labels.push(brand_label);
        let side = gtk::Box::new(gtk::Orientation::Vertical, 8);
        side.add_css_class("sidebar");
        side.set_size_request(210, -1);
        side.append(&brand);
        side.append(&sidebar);

        // ── Header: back + search ────────────────────────────────────────
        let back = icon_button("go-previous-symbolic", "Kembali");
        back.set_sensitive(false);
        let search_entry = gtk::SearchEntry::new();
        search_entry.set_placeholder_text(Some("Cari lagu, album, artis…"));
        search_entry.set_hexpand(true);
        search_entry.set_max_width_chars(48);
        search_entry.add_css_class("search");
        let suggest_list = gtk::ListBox::new();
        suggest_list.add_css_class("suggestions");
        let suggest_pop = gtk::Popover::new();
        suggest_pop.set_child(Some(&suggest_list));
        suggest_pop.set_autohide(true);
        suggest_pop.set_has_arrow(false);
        suggest_pop.set_halign(gtk::Align::Start);
        suggest_pop.set_parent(&search_entry);
        suggest_pop.set_can_focus(false);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        header.add_css_class("content-header");
        header.append(&back);
        let search_clamp = adw::Clamp::new();
        search_clamp.set_maximum_size(560);
        search_clamp.set_child(Some(&search_entry));
        search_clamp.set_hexpand(true);
        search_clamp.set_halign(gtk::Align::Start);
        header.append(&search_clamp);

        // ── Pages ────────────────────────────────────────────────────────
        let content = gtk::Stack::new();
        content.set_transition_type(gtk::StackTransitionType::Crossfade);
        content.set_transition_duration(180);
        content.set_vexpand(true);
        content.set_hexpand(true);
        let scrolled_page = |b: &gtk::Box| {
            let sc = gtk::ScrolledWindow::new();
            sc.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
            let clamp = adw::Clamp::new();
            clamp.set_maximum_size(1280);
            clamp.set_tightening_threshold(900);
            clamp.set_child(Some(b));
            sc.set_child(Some(&clamp));
            sc
        };
        let mk = || {
            let b = gtk::Box::new(gtk::Orientation::Vertical, 26);
            b.add_css_class("page");
            b
        };
        let (home_box, explore_box, search_box, page_box) = (mk(), mk(), mk(), mk());
        let home_scroll = scrolled_page(&home_box);
        content.add_named(&home_scroll, Some("home"));
        content.add_named(&scrolled_page(&explore_box), Some("explore"));
        content.add_named(&scrolled_page(&search_box), Some("search"));
        let page_scroll = scrolled_page(&page_box);
        content.add_named(&page_scroll, Some("page"));

        let main_col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        main_col.add_css_class("main-column");
        main_col.append(&header);
        main_col.append(&content);

        // ── Queue panel ──────────────────────────────────────────────────
        let queue_list = gtk::ListBox::new();
        queue_list.add_css_class("queue-list");
        queue_list.set_selection_mode(gtk::SelectionMode::None);
        let queue_scroll = gtk::ScrolledWindow::new();
        queue_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        queue_scroll.set_vexpand(true);
        queue_scroll.set_child(Some(&queue_list));
        let queue_panel = gtk::Box::new(gtk::Orientation::Vertical, 6);
        queue_panel.add_css_class("queue-panel");
        queue_panel.set_size_request(330, -1);
        let qh = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        qh.append(&label("Antrean", "panel-title"));
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        qh.append(&spacer);
        let close_q = icon_button("window-close-symbolic", "Tutup");
        qh.append(&close_q);
        queue_panel.append(&qh);
        queue_panel.append(&queue_scroll);
        let queue_revealer = gtk::Revealer::new();
        queue_revealer.set_transition_type(gtk::RevealerTransitionType::SlideLeft);
        queue_revealer.set_transition_duration(260);
        queue_revealer.set_child(Some(&queue_panel));

        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body.append(&side);
        body.append(&main_col);
        body.append(&queue_revealer);
        body.set_vexpand(true);

        // ── Dock ─────────────────────────────────────────────────────────
        let dock = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        dock.add_css_class("dock");
        let dock_art = art::picture(56, "radius-8");
        let art_button = gtk::Button::new();
        art_button.add_css_class("flat");
        art_button.add_css_class("art-button");
        art_button.set_child(Some(&dock_art));
        art_button.set_valign(gtk::Align::Center);
        art_button.set_tooltip_text(Some("Sedang diputar"));
        let info = gtk::Box::new(gtk::Orientation::Vertical, 2);
        info.set_valign(gtk::Align::Center);
        info.set_size_request(230, -1);
        let dock_title = label("Tidak ada yang diputar", "dock-title");
        let dock_artist = label("", "dock-artist");
        for l in [&dock_title, &dock_artist] {
            // Ellipsize inside the dock's fixed width: a new title never
            // re-lays-out the whole dock.
            l.set_width_chars(1);
            l.set_max_width_chars(1);
            l.set_hexpand(true);
            info.append(l);
        }
        let left = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        left.append(&art_button);
        left.append(&info);
        left.set_size_request(320, -1);

        let (controls, dock_shuffle, dock_play, dock_repeat) = transport(&player, false);
        let prog = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let dock_elapsed = label("0:00", "time");
        let dock_total = label("0:00", "time");
        let dock_scale = scale(0.0, 1.0, "seek");
        dock_scale.set_hexpand(true);
        prog.append(&dock_elapsed);
        prog.append(&dock_scale);
        prog.append(&dock_total);
        let centre = gtk::Box::new(gtk::Orientation::Vertical, 2);
        centre.set_hexpand(true);
        centre.append(&controls);
        centre.append(&prog);
        let centre_clamp = adw::Clamp::new();
        centre_clamp.set_maximum_size(620);
        centre_clamp.set_child(Some(&centre));
        centre_clamp.set_hexpand(true);

        let right = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        right.set_valign(gtk::Align::Center);
        let lyrics_btn = icon_button("format-justify-left-symbolic", "Lirik & sedang diputar");
        let float_toggle = |tip: &str| {
            let t = gtk::ToggleButton::new();
            t.set_icon_name("media-view-subtitles-symbolic");
            t.set_tooltip_text(Some(tip));
            t.add_css_class("flat");
            t.add_css_class("icon-button");
            t
        };
        let dock_float = float_toggle("Lirik mengambang di atas aplikasi lain");
        let queue_btn = gtk::ToggleButton::new();
        queue_btn.set_icon_name("view-list-symbolic");
        queue_btn.set_tooltip_text(Some("Antrean"));
        queue_btn.add_css_class("flat");
        queue_btn.add_css_class("icon-button");
        let output_list = gtk::ListBox::new();
        output_list.add_css_class("menu-list");
        output_list.set_selection_mode(gtk::SelectionMode::None);
        let output_pop = gtk::Popover::new();
        let output_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        output_box.append(&label("OUTPUT AUDIO", "menu-header"));
        output_box.append(&output_list);
        output_pop.set_child(Some(&output_box));
        let output_btn = gtk::MenuButton::new();
        output_btn.set_icon_name("audio-headphones-symbolic");
        output_btn.set_tooltip_text(Some("Output audio"));
        output_btn.add_css_class("flat");
        output_btn.set_popover(Some(&output_pop));
        output_btn.set_direction(gtk::ArrowType::Up);

        let sleep_label = label("", "menu-note");
        let more_pop = gtk::Popover::new();
        let more_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        more_box.add_css_class("more-menu");
        more_box.append(&label("KECEPATAN", "menu-header"));
        let speeds = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        more_box.append(&speeds);
        more_box.append(&label("TIMER TIDUR", "menu-header"));
        let sleeps = gtk::FlowBox::new();
        sleeps.set_max_children_per_line(3);
        sleeps.set_selection_mode(gtk::SelectionMode::None);
        more_box.append(&sleeps);
        more_box.append(&sleep_label);
        more_pop.set_child(Some(&more_box));
        let more_btn = gtk::MenuButton::new();
        more_btn.set_icon_name("view-more-symbolic");
        more_btn.set_tooltip_text(Some("Kecepatan & timer tidur"));
        more_btn.add_css_class("flat");
        more_btn.set_popover(Some(&more_pop));
        more_btn.set_direction(gtk::ArrowType::Up);

        let dock_volume_icon = gtk::Image::from_icon_name("audio-volume-high-symbolic");
        let dock_volume = scale(0.0, 100.0, "volume");
        dock_volume.set_size_request(110, -1);
        right.append(&lyrics_btn);
        right.append(&dock_float);
        right.append(&queue_btn);
        right.append(&output_btn);
        right.append(&more_btn);
        right.append(&dock_volume_icon);
        right.append(&dock_volume);
        right.set_size_request(320, -1);
        right.set_halign(gtk::Align::End);

        dock.append(&left);
        dock.append(&centre_clamp);
        dock.append(&right);

        let browse = gtk::Box::new(gtk::Orientation::Vertical, 0);
        browse.append(&body);
        browse.append(&dock);

        // ── Now playing ──────────────────────────────────────────────────
        let mesh = Mesh::new();
        let p = player.clone();
        let lyrics = LyricsView::new(move || (p.position_ms(), p.is_running()));
        // Fills its column (clamped below), square, never forcing it wider.
        let np_art = art::picture(160, "radius-14");
        np_art.set_max_size(380);
        np_art.add_css_class("np-art");
        np_art.set_halign(gtk::Align::Center);
        let np_title = label("", "np-title");
        let np_artist = label("", "np-artist");
        for l in [&np_title, &np_artist] {
            l.set_xalign(0.0);
            l.set_max_width_chars(28);
        }
        let np_scale = scale(0.0, 1.0, "seek");
        let np_elapsed = label("0:00", "time");
        let np_total = label("0:00", "time");
        np_total.set_xalign(1.0);
        let times = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        np_elapsed.set_hexpand(true);
        times.append(&np_elapsed);
        times.append(&np_total);
        let (np_controls, np_shuffle, np_play, np_repeat) = transport(&player, true);
        let np_stats = label("", "np-stats");
        np_stats.set_wrap(true);
        np_stats.set_ellipsize(pango::EllipsizeMode::None);
        let close_np = icon_button("go-down-symbolic", "Tutup");
        close_np.set_halign(gtk::Align::Start);
        let np_float = float_toggle("Lirik mengambang di atas aplikasi lain");
        let np_head = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        np_head.add_css_class("np-head");
        np_head.append(&close_np);
        let np_head_space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        np_head_space.set_hexpand(true);
        np_head.append(&np_head_space);
        np_head.append(&np_float);
        let np_left = gtk::Box::new(gtk::Orientation::Vertical, 10);
        np_left.add_css_class("np-left");
        np_left.set_valign(gtk::Align::Center);
        np_left.append(&np_art);
        np_left.append(&np_title);
        np_left.append(&np_artist);
        np_left.append(&np_scale);
        np_left.append(&times);
        np_left.append(&np_controls);
        np_left.append(&np_stats);
        let np_row = gtk::Box::new(gtk::Orientation::Horizontal, 40);
        np_row.add_css_class("np-row");
        // The left column never takes more than its share: the lyrics get the rest.
        let np_clamp = adw::Clamp::new();
        np_clamp.set_maximum_size(380);
        np_clamp.set_tightening_threshold(380);
        np_clamp.set_child(Some(&np_left));
        np_clamp.set_hexpand(false);
        np_row.append(&np_clamp);
        np_row.append(&lyrics.canvas);
        let np_col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        np_col.append(&np_head);
        np_col.append(&np_row);
        np_row.set_vexpand(true);
        let np = gtk::Overlay::new();
        np.add_css_class("now-playing");
        np.set_child(Some(&mesh.canvas));
        np.add_overlay(&np_col);

        let root = gtk::Stack::new();
        root.set_transition_type(gtk::StackTransitionType::SlideUpDown);
        root.set_transition_duration(380);
        root.add_named(&browse, Some("browse"));
        root.add_named(&np, Some("player"));
        window.set_content(Some(&root));

        // ── Responsive: half a 1366 px screen is ~670 px ─────────────────
        let bp = |cond: &str, narrow: bool| {
            let b = adw::Breakpoint::new(adw::BreakpointCondition::parse(cond).unwrap());
            for l in &side_labels {
                b.add_setter(l, "visible", Some(&false.to_value()));
            }
            b.add_setter(&side, "width-request", Some(&64.to_value()));
            b.add_setter(&info, "width-request", Some(&100.to_value()));
            b.add_setter(&left, "width-request", Some(&170.to_value()));
            b.add_setter(&dock, "spacing", Some(&6.to_value()));
            b.add_setter(&right, "width-request", Some(&150.to_value()));
            b.add_setter(&dock_volume, "visible", Some(&false.to_value()));
            b.add_setter(&dock_volume_icon, "visible", Some(&false.to_value()));
            let col = if narrow { 230 } else { 300 };
            b.add_setter(&np_clamp, "maximum-size", Some(&col.to_value()));
            b.add_setter(&np_clamp, "tightening-threshold", Some(&col.to_value()));
            b.add_setter(&np_row, "spacing", Some(&20.to_value()));
            b.add_setter(&np_controls, "spacing", Some(&(if narrow { 2 } else { 8 }).to_value()));
            b
        };
        // The last matching breakpoint wins, so the narrower one comes last.
        window.add_breakpoint(bp("max-width: 1000px", false));
        // Half a laptop screen: the floating-lyrics toggle leaves the dock (it
        // stays in the now-playing view, the island, the tray and Settings).
        let narrow = bp("max-width: 760px", true);
        narrow.add_setter(&dock_float, "visible", Some(&false.to_value()));
        window.add_breakpoint(narrow);

        let accent = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &accent, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2);
        }

        let me = Rc::new(MainWindow {
            window,
            player: player.clone(),
            root,
            content,
            history: RefCell::new(vec!["home".into()]),
            back: back.clone(),
            sidebar: sidebar.clone(),
            home_box,
            explore_box,
            search_box,
            page_box,
            page_scroll,
            search_entry: search_entry.clone(),
            suggest_pop,
            suggest_list: suggest_list.clone(),
            suggest_gen: Cell::new(0),
            home_more: RefCell::new(None),
            home_loading: Cell::new(false),
            dock_art,
            dock_title,
            dock_artist,
            dock_play,
            dock_shuffle,
            dock_repeat,
            dock_scale: dock_scale.clone(),
            dock_elapsed,
            dock_total,
            dock_volume: dock_volume.clone(),
            dock_volume_icon,
            output_list,
            queue_revealer: queue_revealer.clone(),
            queue_list,
            mesh,
            lyrics,
            np_art,
            np_title,
            np_artist,
            np_play,
            np_scale: np_scale.clone(),
            np_elapsed,
            np_total,
            np_shuffle,
            np_repeat,
            np_stats,
            float_toggles: [dock_float.clone(), np_float.clone()],
            accent,
            seeking: Cell::new(None),
            updating: Cell::new(false),
            sleep: RefCell::new(None),
            sleep_after_track: Cell::new(false),
            sleep_label,
            timer: RefCell::new(None),
            settings_page: RefCell::new(None),
            on_settings_changed: RefCell::new(None),
            this: RefCell::new(std::rc::Weak::new()),
        });
        *me.this.borrow_mut() = Rc::downgrade(&me);

        // ── Wiring ───────────────────────────────────────────────────────
        for t in [&dock_float, &np_float] {
            let w = Rc::downgrade(&me);
            t.connect_toggled(move |b| {
                let Some(me) = w.upgrade() else { return };
                if me.updating.get() {
                    return;
                }
                me.player.settings.borrow_mut().float_lyrics = b.is_active();
                me.player.settings.borrow().save();
                let cb = me.on_settings_changed.borrow().clone();
                match cb {
                    Some(cb) => cb(),
                    None => me.apply_settings(),
                }
            });
        }
        let w = Rc::downgrade(&me);
        sidebar.connect_row_selected(move |_, row| {
            let (Some(me), Some(row)) = (w.upgrade(), row) else { return };
            let name = row.widget_name().to_string();
            me.navigate(&name, true);
        });
        let w = Rc::downgrade(&me);
        back.connect_clicked(move |_| {
            if let Some(me) = w.upgrade() {
                me.go_back();
            }
        });
        let w = Rc::downgrade(&me);
        search_entry.connect_activate(move |e| {
            if let Some(me) = w.upgrade() {
                me.suggest_pop.popdown();
                me.run_search(e.text().trim());
            }
        });
        let w = Rc::downgrade(&me);
        search_entry.connect_search_changed(move |e| {
            if let Some(me) = w.upgrade() {
                me.suggest(e.text().trim().to_string());
            }
        });
        let w = Rc::downgrade(&me);
        suggest_list.connect_row_activated(move |_, row| {
            if let Some(me) = w.upgrade() {
                let q = row.widget_name().to_string();
                me.suggest_pop.popdown();
                me.search_entry.set_text(&q);
                me.run_search(&q);
            }
        });
        let w = Rc::downgrade(&me);
        home_scroll.connect_edge_reached(move |_, pos| {
            if pos == gtk::PositionType::Bottom {
                if let Some(me) = w.upgrade() {
                    me.load_more_home();
                }
            }
        });

        let w = Rc::downgrade(&me);
        art_button.connect_clicked(move |_| {
            if let Some(me) = w.upgrade() {
                me.toggle_now_playing();
            }
        });
        let w = Rc::downgrade(&me);
        lyrics_btn.connect_clicked(move |_| {
            if let Some(me) = w.upgrade() {
                me.toggle_now_playing();
            }
        });
        let w = Rc::downgrade(&me);
        close_np.connect_clicked(move |_| {
            if let Some(me) = w.upgrade() {
                me.root.set_visible_child_name("browse");
            }
        });
        let qr = queue_revealer.clone();
        queue_btn.connect_toggled(move |b| qr.set_reveal_child(b.is_active()));
        close_q.connect_clicked(move |_| queue_btn.set_active(false));
        let w = Rc::downgrade(&me);
        output_pop.connect_show(move |_| {
            if let Some(me) = w.upgrade() {
                me.fill_outputs();
            }
        });

        for (text, speed) in [("0.5×", 0.5), ("0.75×", 0.75), ("1×", 1.0), ("1.25×", 1.25), ("1.5×", 1.5), ("2×", 2.0)] {
            let b = gtk::Button::with_label(text);
            b.add_css_class("chip");
            let p = player.clone();
            b.connect_clicked(move |_| p.set_speed(speed));
            speeds.append(&b);
        }
        for (text, mins) in [("Mati", 0), ("15 mnt", 15), ("30 mnt", 30), ("45 mnt", 45), ("60 mnt", 60), ("Akhir lagu", -1)] {
            let b = gtk::Button::with_label(text);
            b.add_css_class("chip");
            let w = Rc::downgrade(&me);
            b.connect_clicked(move |_| {
                if let Some(me) = w.upgrade() {
                    me.set_sleep(mins);
                }
            });
            sleeps.insert(&b, -1);
        }

        for sc in [&dock_scale, &np_scale] {
            let w = Rc::downgrade(&me);
            sc.connect_change_value(move |_, _, v| {
                if let Some(me) = w.upgrade() {
                    me.user_seek(v);
                }
                glib::Propagation::Proceed
            });
        }
        let p = player.clone();
        let w = Rc::downgrade(&me);
        dock_volume.connect_value_changed(move |s| {
            if w.upgrade().is_some_and(|me| !me.updating.get()) {
                p.set_volume(s.value());
            }
        });
        let p = player.clone();
        me.lyrics.connect_seek(move |ms| p.seek(ms));

        let keys = gtk::EventControllerKey::new();
        let w = Rc::downgrade(&me);
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(me) = w.upgrade() else { return glib::Propagation::Proceed };
            let typing = gtk::prelude::GtkWindowExt::focus(&me.window).is_some_and(|f| f.is::<gtk::Text>() || f.is::<gtk::Entry>() || f.is::<gtk::SearchEntry>());
            match key {
                gdk::Key::space if !typing => {
                    me.player.toggle();
                    glib::Propagation::Stop
                }
                gdk::Key::f if mods.contains(gdk::ModifierType::CONTROL_MASK) => {
                    me.search_entry.grab_focus();
                    glib::Propagation::Stop
                }
                gdk::Key::Escape if me.root.visible_child_name().as_deref() == Some("player") => {
                    me.root.set_visible_child_name("browse");
                    glib::Propagation::Stop
                }
                gdk::Key::Right if mods.contains(gdk::ModifierType::CONTROL_MASK) => {
                    me.player.next();
                    glib::Propagation::Stop
                }
                gdk::Key::Left if mods.contains(gdk::ModifierType::CONTROL_MASK) => {
                    me.player.previous();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        me.window.add_controller(keys);

        let w = Rc::downgrade(&me);
        player.subscribe(move |c| {
            if let Some(me) = w.upgrade() {
                me.on_change(c);
            }
        });
        let w = Rc::downgrade(&me);
        me.window.connect_visible_notify(move |win| {
            if let Some(me) = w.upgrade() {
                if win.is_visible() {
                    me.start_timer();
                }
            }
        });

        me.apply_settings();
        for c in [Change::Track, Change::Queue, Change::PlayState, Change::Volume, Change::Lyrics] {
            me.on_change(c);
        }
        if let Some(row) = sidebar.row_at_index(0) {
            sidebar.select_row(Some(&row));
        }
        me.start_timer();
        me
    }

    pub fn set_settings_page(&self, page: gtk::Widget) {
        let sc = gtk::ScrolledWindow::new();
        sc.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        sc.set_child(Some(&page));
        self.content.add_named(&sc, Some("settings"));
        *self.settings_page.borrow_mut() = Some(page);
    }

    /// Settings that the window itself reads (lyrics effects, mesh).
    pub fn apply_settings(&self) {
        let s = self.player.settings.borrow();
        self.lyrics.set_effects(s.lyrics_blur, s.lyrics_glow, s.lyrics_offset_ms);
        self.mesh.set_options(s.mesh_background, s.mesh_always_moving);
        let float = s.float_lyrics;
        drop(s);
        self.updating.set(true);
        for t in &self.float_toggles {
            t.set_active(float);
        }
        self.updating.set(false);
    }

    // ── Navigation ───────────────────────────────────────────────────────

    fn navigate(self: &Rc<Self>, name: &str, from_sidebar: bool) {
        match name {
            "home" => self.ensure_home(),
            "explore" => self.ensure_explore(),
            "search" => {
                if self.search_box.first_child().is_none() {
                    self.show_recent();
                }
                self.search_entry.grab_focus();
            }
            _ => {}
        }
        self.content.set_visible_child_name(name);
        if from_sidebar {
            let mut h = self.history.borrow_mut();
            if h.last().map(|x| x.as_str()) != Some(name) {
                h.push(name.to_string());
            }
        }
        self.back.set_sensitive(self.history.borrow().len() > 1);
        self.root.set_visible_child_name("browse");
    }

    fn go_back(self: &Rc<Self>) {
        let target = {
            let mut h = self.history.borrow_mut();
            if h.len() > 1 {
                h.pop();
            }
            h.last().cloned().unwrap_or_else(|| "home".into())
        };
        if let Some(id) = target.strip_prefix("browse:") {
            let (id, params) = id.split_once('|').map(|(a, b)| (a.to_string(), Some(b.to_string()).filter(|p| !p.is_empty()))).unwrap_or((id.to_string(), None));
            self.load_browse(id, params);
        } else {
            self.select_sidebar(&target);
            self.content.set_visible_child_name(&target);
        }
        self.back.set_sensitive(self.history.borrow().len() > 1);
    }

    fn select_sidebar(&self, name: &str) {
        let mut i = 0;
        while let Some(row) = self.sidebar.row_at_index(i) {
            if row.widget_name() == name {
                self.sidebar.select_row(Some(&row));
                return;
            }
            i += 1;
        }
        self.sidebar.unselect_all();
    }

    fn render_sections(self: &Rc<Self>, target: &gtk::Box, page: &Page) {
        let nav: Rc<dyn Navigator> = self.clone();
        for s in &page.sections {
            target.append(&section(&nav, s, None));
        }
    }

    fn ensure_home(self: &Rc<Self>) {
        if self.home_box.first_child().is_some() || self.home_loading.get() {
            return;
        }
        self.home_loading.set(true);
        self.home_box.append(&spinner_page("Memuat beranda…"));
        let me = self.clone();
        task::spawn(ytm::home, move |r| {
            me.home_loading.set(false);
            clear(&me.home_box);
            match r {
                Ok(page) => {
                    me.home_box.append(&label(&greeting(), "page-title"));
                    me.render_sections(&me.home_box, &page);
                    *me.home_more.borrow_mut() = page.continuation;
                    // The first screen is often short; fetch the next one straight away.
                    me.load_more_home();
                }
                Err(e) => me.home_box.append(&retry_page(&e, {
                    let me = me.clone();
                    move || me.ensure_home()
                })),
            }
        });
    }

    fn load_more_home(self: &Rc<Self>) {
        if self.home_loading.get() {
            return;
        }
        let Some(token) = self.home_more.borrow_mut().take() else { return };
        self.home_loading.set(true);
        let me = self.clone();
        task::spawn(
            move || ytm::browse_continue(&token),
            move |r| {
                me.home_loading.set(false);
                if let Ok((sections, next)) = r {
                    let page = Page { sections, ..Default::default() };
                    me.render_sections(&me.home_box, &page);
                    *me.home_more.borrow_mut() = next;
                }
            },
        );
    }

    fn ensure_explore(self: &Rc<Self>) {
        if self.explore_box.first_child().is_some() {
            return;
        }
        self.explore_box.append(&spinner_page("Memuat…"));
        let me = self.clone();
        task::spawn(ytm::explore, move |r| {
            clear(&me.explore_box);
            match r {
                Ok(page) => {
                    me.explore_box.append(&label("Jelajahi", "page-title"));
                    me.render_sections(&me.explore_box, &page);
                }
                Err(e) => me.explore_box.append(&retry_page(&e, {
                    let me = me.clone();
                    move || me.ensure_explore()
                })),
            }
        });
    }

    fn show_recent(self: &Rc<Self>) {
        clear(&self.search_box);
        let recent = self.player.recent_searches();
        if recent.is_empty() {
            self.search_box.append(&message_page("system-search-symbolic", "Cari musik", "Ketik judul lagu, artis atau album di kolom pencarian."));
            return;
        }
        self.search_box.append(&label("Pencarian terakhir", "section-title"));
        let flow = gtk::FlowBox::new();
        flow.set_selection_mode(gtk::SelectionMode::None);
        flow.set_max_children_per_line(6);
        for q in recent {
            let b = gtk::Button::with_label(&q);
            b.add_css_class("chip");
            let me = self.clone();
            b.connect_clicked(move |_| {
                me.search_entry.set_text(&q);
                me.run_search(&q);
            });
            flow.insert(&b, -1);
        }
        self.search_box.append(&flow);
    }

    fn suggest(self: &Rc<Self>, q: String) {
        let ticket = self.suggest_gen.get() + 1;
        self.suggest_gen.set(ticket);
        if q.len() < 2 {
            self.suggest_pop.popdown();
            return;
        }
        let me = self.clone();
        task::after(250, move || {
            if me.suggest_gen.get() != ticket {
                return;
            }
            let q2 = q.clone();
            let me2 = me.clone();
            task::spawn(
                move || ytm::suggestions(&q2),
                move |r| {
                    if me2.suggest_gen.get() != ticket {
                        return;
                    }
                    let list = r.unwrap_or_default();
                    while let Some(c) = me2.suggest_list.first_child() {
                        me2.suggest_list.remove(&c);
                    }
                    if list.is_empty() || !me2.search_entry.has_focus() {
                        me2.suggest_pop.popdown();
                        return;
                    }
                    for s in list {
                        let row = gtk::ListBoxRow::new();
                        let l = label(&s, "suggestion");
                        row.set_child(Some(&l));
                        row.set_widget_name(&s);
                        me2.suggest_list.append(&row);
                    }
                    me2.suggest_pop.set_size_request(me2.search_entry.width(), -1);
                    me2.suggest_pop.popup();
                },
            );
        });
    }

    fn run_search(self: &Rc<Self>, q: &str) {
        if q.is_empty() {
            return;
        }
        self.suggest_gen.set(self.suggest_gen.get() + 1);
        self.player.remember_search(q);
        clear(&self.search_box);
        self.search_box.append(&spinner_page("Mencari…"));
        self.select_sidebar("search");
        self.content.set_visible_child_name("search");
        self.root.set_visible_child_name("browse");
        let me = self.clone();
        let query = q.to_string();
        task::spawn(
            move || ytm::search(&query),
            move |r| {
                clear(&me.search_box);
                match r {
                    Ok(sections) if !sections.is_empty() => {
                        let page = Page { sections, ..Default::default() };
                        me.render_sections(&me.search_box, &page);
                    }
                    Ok(_) => me.search_box.append(&message_page("edit-find-symbolic", "Tidak ada hasil", "Coba kata kunci lain.")),
                    Err(e) => me.search_box.append(&message_page("network-error-symbolic", "Pencarian gagal", &e)),
                }
            },
        );
    }

    pub fn open_browse(self: &Rc<Self>, id: String, params: Option<String>, _title: String) {
        self.history.borrow_mut().push(format!("browse:{id}|{}", params.clone().unwrap_or_default()));
        self.back.set_sensitive(true);
        self.load_browse(id, params);
    }

    fn load_browse(self: &Rc<Self>, id: String, params: Option<String>) {
        clear(&self.page_box);
        self.page_box.append(&spinner_page("Memuat…"));
        self.sidebar.unselect_all();
        self.content.set_visible_child_name("page");
        self.root.set_visible_child_name("browse");
        self.page_scroll.vadjustment().set_value(0.0);
        let me = self.clone();
        task::spawn(
            move || ytm::browse(&id, params.as_deref()),
            move |r| {
                clear(&me.page_box);
                match r {
                    Ok(page) => me.render_page(page),
                    Err(e) => me.page_box.append(&message_page("network-error-symbolic", "Gagal memuat", &e)),
                }
            },
        );
    }

    fn render_page(self: &Rc<Self>, page: Page) {
        let songs = Rc::new(page.songs());
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        header.add_css_class("page-header");
        let pic = art::picture(200, "radius-12");
        art::set_picture(&pic, page.thumb.as_deref(), 480);
        header.append(&pic);
        let col = gtk::Box::new(gtk::Orientation::Vertical, 8);
        col.set_valign(gtk::Align::End);
        let t = label(&page.title, "page-big-title");
        t.set_wrap(true);
        t.set_lines(2);
        col.append(&t);
        let st = label(&page.subtitle, "page-subtitle");
        st.set_wrap(true);
        st.set_lines(2);
        col.append(&st);
        if !songs.is_empty() {
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            let play = gtk::Button::with_label("Putar");
            play.add_css_class("pill-button");
            play.add_css_class("suggested-action");
            let shuffle = gtk::Button::with_label("Acak");
            shuffle.add_css_class("pill-button");
            let p = self.player.clone();
            let s = songs.clone();
            play.connect_clicked(move |_| p.play_queue((*s).clone(), 0));
            let p = self.player.clone();
            let s = songs.clone();
            shuffle.connect_clicked(move |_| {
                p.play_queue((*s).clone(), 0);
                p.set_shuffle(true);
            });
            buttons.append(&play);
            buttons.append(&shuffle);
            col.append(&buttons);
        }
        header.append(&col);
        self.page_box.append(&header);
        let nav: Rc<dyn Navigator> = self.clone();
        for (n, s) in page.sections.iter().enumerate() {
            // The first list of a collection is its track list: play it as a queue.
            let ctx = (s.layout == SectionLayout::List && n == 0).then(|| songs.clone());
            let mut s2 = s.clone();
            if ctx.is_some() {
                s2.title.clear();
            }
            self.page_box.append(&section(&nav, &s2, ctx));
        }
    }

    // ── Player surfaces ──────────────────────────────────────────────────

    fn toggle_now_playing(&self) {
        let showing = self.root.visible_child_name().as_deref() == Some("player");
        self.root.set_visible_child_name(if showing { "browse" } else { "player" });
        if !showing {
            self.mesh.drift();
            self.lyrics.wake();
            self.refresh_progress();
        }
    }

    pub fn show_now_playing(&self) {
        if self.root.visible_child_name().as_deref() != Some("player") {
            self.toggle_now_playing();
        }
    }

    fn on_change(self: &Rc<Self>, c: Change) {
        match c {
            Change::Track => self.refresh_track(),
            Change::Queue => self.refresh_queue(),
            Change::PlayState => {
                self.refresh_play();
                self.lyrics.wake();
            }
            Change::Volume => {
                let v = self.player.state.borrow().volume;
                self.updating.set(true);
                self.dock_volume.set_value(v);
                self.updating.set(false);
                self.dock_volume_icon.set_icon_name(Some(volume_icon(v)));
            }
            Change::Lyrics => {
                let s = self.player.state.borrow();
                if s.lyrics_loading && s.lyrics.is_none() {
                    drop(s);
                    self.lyrics.set_loading();
                } else {
                    let l = s.lyrics.clone();
                    drop(s);
                    self.lyrics.set_lyrics(l);
                }
            }
            Change::Info => self.refresh_stats(),
            Change::Devices => self.fill_outputs(),
            Change::Error => {
                if let Some(e) = self.player.state.borrow().error.clone() {
                    self.toast(&e);
                }
            }
        }
    }

    fn refresh_track(self: &Rc<Self>) {
        let song = self.player.current();
        let (title, artist) = song
            .as_ref()
            .map(|s| (crate::model::plain_text(&s.title).into_owned(), crate::model::plain_text(&s.artists).into_owned()))
            .unwrap_or(("Tidak ada yang diputar".into(), String::new()));
        self.dock_title.set_text(&title);
        self.dock_artist.set_text(&artist);
        self.np_title.set_text(&title);
        self.np_artist.set_text(&artist);
        self.window.set_title(Some(&if song.is_some() { format!("{title} — {artist} · BitChord") } else { "BitChord".into() }));
        let thumb = song.as_ref().and_then(|s| s.thumb.clone());
        art::set_picture(&self.dock_art, thumb.as_deref(), 120);
        art::set_picture(&self.np_art, thumb.as_deref(), 720);
        if let Some(url) = thumb {
            let me = self.clone();
            let id = song.as_ref().map(|s| s.id.clone());
            art::load(&url, 120, move |t| {
                if me.player.current().map(|s| s.id) != id {
                    return;
                }
                let colors = t.as_ref().map(palette::extract).unwrap_or(palette::FALLBACK);
                me.mesh.set_colors(colors);
                me.set_accent(colors);
            });
        }
        if self.sleep_after_track.get() && self.player.state.borrow().index.is_some() {
            // "Stop after this track": the track just changed, so stop here.
            self.sleep_after_track.set(false);
            self.sleep_label.set_text("");
            self.player.set_paused(true);
        }
        self.refresh_queue();
        self.refresh_play();
        self.refresh_stats();
    }

    /// Dynamic theming: the cover's most vivid colour becomes the accent.
    fn set_accent(&self, colors: [[f32; 3]; 4]) {
        let c = colors[0];
        let hex = format!("#{:02x}{:02x}{:02x}", (c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8);
        let css = format!(
            "@define-color accent_bg_color {hex}; @define-color accent_color mix({hex}, white, 0.35);\n\
             .bitchord scale.seek highlight, .bitchord scale.volume highlight {{ background-color: mix({hex}, white, 0.55); }}\n\
             .bitchord button.play-big {{ background-color: mix({hex}, white, 0.82); }}"
        );
        self.accent.load_from_string(&css);
    }

    fn refresh_play(&self) {
        let s = self.player.state.borrow();
        let icon = if s.paused { "media-playback-start-symbolic" } else { "media-playback-pause-symbolic" };
        self.dock_play.set_icon_name(icon);
        self.np_play.set_icon_name(icon);
        for b in [&self.dock_play, &self.np_play] {
            if s.loading || s.buffering {
                b.add_css_class("loading");
            } else {
                b.remove_css_class("loading");
            }
        }
        let (rep_icon, rep_on) = match s.repeat {
            Repeat::Off => ("media-playlist-repeat-symbolic", false),
            Repeat::All => ("media-playlist-repeat-symbolic", true),
            Repeat::One => ("media-playlist-repeat-song-symbolic", true),
        };
        for b in [&self.dock_repeat, &self.np_repeat] {
            b.set_icon_name(rep_icon);
            if rep_on {
                b.add_css_class("active");
            } else {
                b.remove_css_class("active");
            }
        }
        let shuffle = s.shuffle;
        drop(s);
        self.updating.set(true);
        self.dock_shuffle.set_active(shuffle);
        self.np_shuffle.set_active(shuffle);
        self.updating.set(false);
        self.refresh_progress();
    }

    fn refresh_stats(&self) {
        let s = self.player.state.borrow();
        let i = &s.info;
        if i.client.is_empty() {
            self.np_stats.set_text("");
            return;
        }
        let codec = if i.codec.is_empty() {
            i.mime.split(['"', ';']).nth(2).unwrap_or("").to_string()
        } else {
            i.codec.clone()
        };
        let mut parts = vec![codec.to_uppercase()];
        let kbps = if i.live_bitrate > 0.0 { i.live_bitrate / 1000.0 } else { i.bitrate as f64 / 1000.0 };
        if kbps > 0.0 {
            parts.push(format!("{kbps:.0} kbps"));
        }
        if i.samplerate > 0 {
            parts.push(format!("{:.1} kHz", i.samplerate as f64 / 1000.0));
        }
        if !i.channels.is_empty() {
            parts.push(i.channels.clone());
        }
        if let Some(db) = i.loudness_db {
            parts.push(format!("{db:+.1} dB"));
        }
        parts.push(format!("via {}", i.client));
        self.np_stats.set_text(&parts.join(" · "));
    }

    fn refresh_progress(&self) {
        let pos = self.player.position_ms();
        let dur = self.player.duration_ms().max(1);
        // A label's new text re-lays-out the window: only when it changes,
        // and only for the view that is on screen.
        let set = |l: &gtk::Label, t: String| {
            if l.text() != t {
                l.set_text(&t);
            }
        };
        let np = self.root.visible_child_name().as_deref() == Some("player");
        set(&self.dock_elapsed, format_time(pos));
        set(&self.dock_total, format_time(dur));
        if np {
            set(&self.np_elapsed, format_time(pos));
            set(&self.np_total, format!("-{}", format_time(dur.saturating_sub(pos))));
        }
        if self.seeking.take().map(|id| self.seeking.set(Some(id))).is_none() {
            let scales: &[&gtk::Scale] = if np { &[&self.dock_scale, &self.np_scale] } else { &[&self.dock_scale] };
            for sc in scales {
                let adj = sc.adjustment();
                if adj.upper() != dur as f64 {
                    sc.set_range(0.0, dur as f64);
                }
                sc.set_value(pos as f64);
            }
        }
    }

    fn user_seek(self: &Rc<Self>, v: f64) {
        if let Some(id) = self.seeking.take() {
            id.remove();
        }
        let me = self.clone();
        let id = task::after(140, move || {
            me.seeking.set(None);
            me.player.seek(v.max(0.0) as u64);
            me.lyrics.wake();
        });
        self.seeking.set(Some(id));
    }

    fn start_timer(self: &Rc<Self>) {
        if self.timer.borrow().is_some() {
            return;
        }
        let w = Rc::downgrade(self);
        let id = glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
            let Some(me) = w.upgrade() else { return glib::ControlFlow::Break };
            if !me.window.is_visible() {
                *me.timer.borrow_mut() = None;
                return glib::ControlFlow::Break;
            }
            me.refresh_progress();
            glib::ControlFlow::Continue
        });
        *self.timer.borrow_mut() = Some(id);
    }

    fn refresh_queue(self: &Rc<Self>) {
        while let Some(c) = self.queue_list.first_child() {
            self.queue_list.remove(&c);
        }
        let (queue, index) = {
            let s = self.player.state.borrow();
            (s.queue.clone(), s.index)
        };
        for (n, song) in queue.iter().enumerate() {
            self.queue_list.append(&self.queue_row(n, song, Some(n) == index));
        }
    }

    fn queue_row(self: &Rc<Self>, n: usize, song: &Song, current: bool) -> gtk::ListBoxRow {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        b.add_css_class("queue-row");
        if current {
            b.add_css_class("current");
        }
        let pic = art::picture(40, "radius-6");
        art::set_picture(&pic, song.thumb.as_deref(), 120);
        b.append(&pic);
        let col = gtk::Box::new(gtk::Orientation::Vertical, 1);
        col.set_hexpand(true);
        col.set_valign(gtk::Align::Center);
        let t = label(&song.title, "row-title");
        t.set_max_width_chars(22);
        col.append(&t);
        let a = label(&song.artists, "row-subtitle");
        a.set_max_width_chars(22);
        col.append(&a);
        b.append(&col);
        if !current {
            let rm = icon_button("list-remove-symbolic", "Hapus dari antrean");
            rm.set_valign(gtk::Align::Center);
            let p = self.player.clone();
            rm.connect_clicked(move |_| p.remove(n));
            b.append(&rm);
        } else {
            let eq = gtk::Image::from_icon_name("audio-speakers-symbolic");
            eq.add_css_class("accent");
            b.append(&eq);
        }
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&b));
        let click = gtk::GestureClick::new();
        let p = self.player.clone();
        click.connect_released(move |_, count, _, _| {
            if count >= 1 {
                p.jump(n);
            }
        });
        row.add_controller(click);
        // Drag to reorder.
        let drag = gtk::DragSource::new();
        drag.set_actions(gdk::DragAction::MOVE);
        drag.connect_prepare(move |_, _, _| Some(gdk::ContentProvider::for_value(&(n as u32).to_value())));
        row.add_controller(drag);
        let drop = gtk::DropTarget::new(u32::static_type(), gdk::DragAction::MOVE);
        let p = self.player.clone();
        drop.connect_drop(move |_, v, _, _| {
            if let Ok(from) = v.get::<u32>() {
                p.move_item(from as usize, n);
                return true;
            }
            false
        });
        row.add_controller(drop);
        row
    }

    fn fill_outputs(&self) {
        while let Some(c) = self.output_list.first_child() {
            self.output_list.remove(&c);
        }
        let (devices, current) = {
            let s = self.player.state.borrow();
            (s.devices.clone(), s.device.clone())
        };
        for d in devices {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let l = label(&super::output_label(&d), "");
            l.set_hexpand(true);
            l.set_max_width_chars(36);
            b.append(&l);
            if d.name == current {
                b.append(&gtk::Image::from_icon_name("object-select-symbolic"));
            }
            let btn = gtk::Button::new();
            btn.add_css_class("flat");
            btn.set_child(Some(&b));
            let p = self.player.clone();
            let name = d.name.clone();
            btn.connect_clicked(move |_| {
                p.set_device(&name);
                p.settings.borrow().save();
            });
            self.output_list.append(&btn);
        }
    }

    fn set_sleep(self: &Rc<Self>, mins: i32) {
        if let Some(id) = self.sleep.borrow_mut().take() {
            id.remove();
        }
        self.sleep_after_track.set(false);
        match mins {
            0 => self.sleep_label.set_text(""),
            -1 => {
                self.sleep_after_track.set(true);
                self.sleep_label.set_text("Berhenti setelah lagu ini");
            }
            m => {
                let at = glib::DateTime::now_local().ok().and_then(|d| d.add_minutes(m).ok()).and_then(|d| d.format("%H:%M").ok());
                self.sleep_label.set_text(&format!("Berhenti pukul {}", at.map(|s| s.to_string()).unwrap_or_default()));
                let me = self.clone();
                let id = glib::timeout_add_seconds_local_once(m as u32 * 60, move || {
                    *me.sleep.borrow_mut() = None;
                    me.sleep_label.set_text("");
                    me.player.set_paused(true);
                });
                *self.sleep.borrow_mut() = Some(id);
            }
        }
    }

    pub fn toast(&self, text: &str) {
        // A lightweight in-window notice on the dock title.
        self.dock_artist.set_text(text);
        let a = self.dock_artist.clone();
        let p = self.player.clone();
        task::after(4000, move || {
            a.set_text(&p.current().map(|s| s.artists).unwrap_or_default());
        });
    }
}

fn volume_icon(v: f64) -> &'static str {
    if v <= 0.5 {
        "audio-volume-muted-symbolic"
    } else if v < 34.0 {
        "audio-volume-low-symbolic"
    } else if v < 67.0 {
        "audio-volume-medium-symbolic"
    } else {
        "audio-volume-high-symbolic"
    }
}

fn greeting() -> String {
    let h = glib::DateTime::now_local().map(|d| d.hour()).unwrap_or(12);
    match h {
        4..=10 => "Selamat pagi",
        11..=14 => "Selamat siang",
        15..=17 => "Selamat sore",
        _ => "Selamat malam",
    }
    .into()
}

fn retry_page(err: &str, retry: impl Fn() + 'static) -> gtk::Widget {
    let page = adw::StatusPage::new();
    page.set_icon_name(Some("network-error-symbolic"));
    page.set_title("Tidak bisa memuat");
    page.set_description(Some(err));
    let b = gtk::Button::with_label("Coba lagi");
    b.add_css_class("pill-button");
    b.set_halign(gtk::Align::Center);
    let page2 = page.clone();
    b.connect_clicked(move |_| {
        if let Some(parent) = page2.parent().and_downcast::<gtk::Box>() {
            parent.remove(&page2);
        }
        retry();
    });
    page.set_child(Some(&b));
    page.upcast()
}
