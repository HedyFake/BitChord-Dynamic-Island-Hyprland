//! BitChord for Linux: a native YouTube Music player for Hyprland with a
//! Dynamic Island ("Mode Poni"), ported from the Kotlin/JVM Windows build.

mod art;
mod config;
mod http;
mod hypr;
mod lyrics;
mod model;
mod mpris;
mod mpv;
mod palette;
mod player;
mod task;
mod tray;
mod ui;
mod ytm;

use adw::prelude::*;
use config::{Session, Settings};
use gtk::{gdk, gio, glib};
use hypr::Rect;
use mpris::{Command, Mpris, Snapshot};
use player::{Change, Player, Repeat};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use ui::floating::FloatingLyrics;
use ui::island::Island;
use ui::morph::Morph;
use ui::window::MainWindow;

pub const APP_ID: &str = "com.music.bitchord";

struct App {
    app: adw::Application,
    settings: Rc<RefCell<Settings>>,
    player: Rc<Player>,
    window: Rc<MainWindow>,
    island: Rc<Island>,
    floating: Rc<FloatingLyrics>,
    morph: Rc<Morph>,
    mpris: Option<Mpris>,
    tray: RefCell<Option<tray::Tray>>,
    saved_rect: RefCell<Option<(Rect, String)>>,
    hold: RefCell<Option<gio::ApplicationHoldGuard>>,
    session_save: RefCell<Option<glib::SourceId>>,
    last_snapshot: RefCell<Snapshot>,
    /// Puts edits made elsewhere (island, tray, floating lyrics) on the
    /// settings page's own switches.
    settings_sync: RefCell<Option<Rc<dyn Fn(&Settings)>>>,
    quitting: Cell<bool>,
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    let state: Rc<RefCell<Option<Rc<App>>>> = Rc::new(RefCell::new(None));
    app.connect_startup(|_| {
        adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
        load_css();
        install_icon();
    });
    let st = state.clone();
    app.connect_activate(move |app| {
        if let Some(a) = st.borrow().as_ref() {
            a.show_main();
            return;
        }
        let a = App::new(app);
        *st.borrow_mut() = Some(a);
    });
    app.run()
}

fn load_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(include_str!("../data/style.css"));
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
}

thread_local! {
    static ON_SIGNAL: RefCell<Option<Box<dyn Fn()>>> = RefCell::new(None);
}

unsafe extern "C" {
    // GLib's own Unix signal source: the handler runs on the main loop, so
    // it may touch GTK. (glib-rs 0.22 moved its wrapper to another crate.)
    fn g_unix_signal_add(
        signum: std::ffi::c_int,
        handler: unsafe extern "C" fn(*mut std::ffi::c_void) -> std::ffi::c_int,
        data: *mut std::ffi::c_void,
    ) -> std::ffi::c_uint;
}

unsafe extern "C" fn signal_handler(_: *mut std::ffi::c_void) -> std::ffi::c_int {
    ON_SIGNAL.with(|f| {
        if let Some(f) = f.borrow().as_ref() {
            f();
        }
    });
    0 // G_SOURCE_REMOVE
}

/// Ctrl+C and SIGTERM run `f` on the main loop.
fn on_signals(f: impl Fn() + 'static) {
    ON_SIGNAL.with(|s| *s.borrow_mut() = Some(Box::new(f)));
    for sig in [libc::SIGINT, libc::SIGTERM] {
        unsafe {
            g_unix_signal_add(sig, signal_handler, std::ptr::null_mut());
        }
    }
}

/// Puts the app icon where GTK (and the window's app id) can find it.
fn install_icon() {
    let root = config::cache_dir().join("icons");
    let path = root.join("hicolor/256x256/apps").join(format!("{APP_ID}.png"));
    if !path.exists() {
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::write(&path, tray::ICON_PNG);
    }
    if let Some(display) = gdk::Display::default() {
        gtk::IconTheme::for_display(&display).add_search_path(&root);
    }
}

impl App {
    fn new(app: &adw::Application) -> Rc<App> {
        let settings = Rc::new(RefCell::new(Settings::load()));
        let player = Player::new(settings.clone());
        let window = MainWindow::new(app, player.clone());
        let island = Island::new(app, player.clone());
        let floating = FloatingLyrics::new(app, player.clone());
        let morph = Morph::new(app);

        let (tx, rx) = async_channel::unbounded::<Command>();
        let mpris = Mpris::start(tx.clone());
        let tray = settings.borrow().tray_icon.then(|| tray::Tray::start(tx.clone())).flatten();

        let me = Rc::new(App {
            app: app.clone(),
            settings: settings.clone(),
            player: player.clone(),
            window: window.clone(),
            island: island.clone(),
            floating: floating.clone(),
            morph,
            mpris,
            tray: RefCell::new(tray),
            saved_rect: RefCell::new(None),
            hold: RefCell::new(Some(app.hold())),
            session_save: RefCell::new(None),
            last_snapshot: RefCell::new(Snapshot::default()),
            settings_sync: RefCell::new(None),
            quitting: Cell::new(false),
        });

        // Commands from MPRIS and the tray.
        let w = Rc::downgrade(&me);
        glib::MainContext::default().spawn_local(async move {
            while let Ok(cmd) = rx.recv().await {
                let Some(a) = w.upgrade() else { break };
                a.command(cmd);
            }
        });

        // Settings page, and what its edits change live.
        let w = Rc::downgrade(&me);
        let changed: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(a) = w.upgrade() {
                a.settings_changed();
            }
        });
        let (page, sync) = ui::settings::page(settings.clone(), changed.clone());
        window.set_settings_page(page);
        *me.settings_sync.borrow_mut() = Some(sync);
        *window.on_settings_changed.borrow_mut() = Some(changed.clone());
        island.connect_settings_changed(changed.clone());
        floating.connect_settings_changed(changed);

        let w = Rc::downgrade(&me);
        window.window.connect_close_request(move |_| {
            let Some(a) = w.upgrade() else { return glib::Propagation::Proceed };
            if a.quitting.get() {
                return glib::Propagation::Proceed;
            }
            let s = a.settings.borrow();
            let keep = s.close_to_tray || s.island_enabled;
            drop(s);
            if keep {
                a.hide_main();
            } else {
                a.quit();
            }
            glib::Propagation::Stop
        });
        let w = Rc::downgrade(&me);
        island.connect_open(move || {
            if let Some(a) = w.upgrade() {
                a.show_main();
            }
        });

        let w = Rc::downgrade(&me);
        player.subscribe(move |c| {
            if let Some(a) = w.upgrade() {
                a.on_change(c);
            }
        });

        // MPRIS position, once a second.
        let w = Rc::downgrade(&me);
        glib::timeout_add_seconds_local(1, move || {
            let Some(a) = w.upgrade() else { return glib::ControlFlow::Break };
            if let Some(m) = &a.mpris {
                m.set_position(a.player.position_ms() as i64 * 1000);
            }
            glib::ControlFlow::Continue
        });

        // Ctrl+C / SIGTERM shut down cleanly (session saved, mpv stopped).
        let w = Rc::downgrade(&me);
        on_signals(move || {
            if let Some(a) = w.upgrade() {
                a.quit();
            }
        });

        player.restore(&Session::load());
        let island_monitor = settings.borrow().island_monitor.clone();
        island.set_monitor(island_monitor.as_deref());
        window.window.present();
        me.on_change(Change::Track);
        floating.apply_settings();
        me.sync_tray();
        // Developer aid for screenshots: BITCHORD_DEBUG=player opens the
        // now-playing view; =island-hover keeps the island expanded; =hide
        // starts in island mode; =png writes the island and the floating
        // lyrics, as drawn, to PNGs in $BITCHORD_DEBUG_DIR every two seconds
        // (their own pixels only, never the screen behind them).
        let debug = std::env::var("BITCHORD_DEBUG").unwrap_or_default();
        if debug.contains("hide") {
            let w = Rc::downgrade(&me);
            glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
                if let Some(a) = w.upgrade() {
                    a.hide_main();
                }
            });
        }
        // BITCHORD_DEBUG_PLAY=<video id>[@ms] plays that song and seeks there.
        if let Ok(spec) = std::env::var("BITCHORD_DEBUG_PLAY") {
            let (id, at) = match spec.split_once('@') {
                Some((id, ms)) => (id.to_string(), ms.parse::<u64>().unwrap_or(0)),
                None => (spec.clone(), 0),
            };
            let p = player.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                p.play_song(model::Song { id, ..Default::default() });
                let p2 = p.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(5000), move || p2.seek(at));
            });
        }
        if debug.contains("float-hover") {
            let w = Rc::downgrade(&me);
            glib::timeout_add_local_once(std::time::Duration::from_millis(2500), move || {
                if let Some(a) = w.upgrade() {
                    a.floating.debug_hover();
                }
            });
        }
        if debug.contains("png") {
            let dir = std::path::PathBuf::from(std::env::var_os("BITCHORD_DEBUG_DIR").unwrap_or_else(|| "/tmp".into()));
            let w = Rc::downgrade(&me);
            let n = Cell::new(0u32);
            glib::timeout_add_local(std::time::Duration::from_millis(2000), move || {
                let Some(a) = w.upgrade() else { return glib::ControlFlow::Break };
                let i = n.get();
                n.set(i + 1);
                if a.island.window.is_visible() {
                    ui::save_png(&a.island.window, &dir.join(format!("island-{i:03}.png")));
                }
                if a.floating.window.is_visible() {
                    ui::save_png(&a.floating.window, &dir.join(format!("lyrics-{i:03}.png")));
                }
                glib::ControlFlow::Continue
            });
        }
        if debug.contains("player") {
            window.show_now_playing();
        }
        if debug.contains("island-hover") {
            let w = Rc::downgrade(&me);
            glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
                let Some(a) = w.upgrade() else { return glib::ControlFlow::Break };
                if a.island.window.is_visible() && !a.island.is_expanded() {
                    a.island.set_hovered(true);
                }
                glib::ControlFlow::Continue
            });
        }
        me
    }

    fn command(self: &Rc<Self>, cmd: Command) {
        let p = &self.player;
        match cmd {
            Command::PlayPause => p.toggle(),
            Command::Play => p.set_paused(false),
            Command::Pause => p.set_paused(true),
            Command::Stop => {
                p.set_paused(true);
                p.seek(0);
            }
            Command::Next => p.next(),
            Command::Previous => p.previous(),
            Command::SeekBy(us) => {
                let target = (p.position_ms() as i64 + us / 1000).max(0) as u64;
                p.seek(target);
                if let Some(m) = &self.mpris {
                    m.seeked(target as i64 * 1000);
                }
            }
            Command::SetPosition(us) => {
                p.seek((us / 1000).max(0) as u64);
                if let Some(m) = &self.mpris {
                    m.seeked(us);
                }
            }
            Command::Volume(v) => p.set_volume(v * 100.0),
            Command::Shuffle(on) => p.set_shuffle(on),
            Command::Loop(mode) => {
                let want = match mode.as_str() {
                    "Track" => Repeat::One,
                    "Playlist" => Repeat::All,
                    _ => Repeat::Off,
                };
                for _ in 0..3 {
                    if p.state.borrow().repeat == want {
                        break;
                    }
                    p.cycle_repeat();
                }
            }
            Command::OpenUri(uri) => {
                let id = uri
                    .split(['?', '&'])
                    .find_map(|kv| kv.strip_prefix("v="))
                    .or_else(|| uri.rsplit('/').next())
                    .unwrap_or("")
                    .to_string();
                if id.len() == 11 {
                    p.play_song(model::Song { id, ..Default::default() });
                }
            }
            Command::Raise => self.show_main(),
            Command::ToggleFloatingLyrics => {
                {
                    let mut s = self.settings.borrow_mut();
                    s.float_lyrics = !s.float_lyrics;
                    s.save();
                }
                self.settings_changed();
            }
            Command::ToggleFloatingLock => {
                {
                    let mut s = self.settings.borrow_mut();
                    s.float_lyrics_locked = !s.float_lyrics_locked;
                    if !s.float_lyrics_locked {
                        s.float_lyrics = true;
                    }
                    s.save();
                }
                self.settings_changed();
            }
            Command::Quit => self.quit(),
            Command::ToggleWindow => {
                if self.window.window.is_visible() {
                    self.hide_main();
                } else {
                    self.show_main();
                }
            }
        }
    }

    fn on_change(self: &Rc<Self>, c: Change) {
        if matches!(c, Change::Track | Change::PlayState | Change::Volume | Change::Queue) {
            self.push_snapshot();
        }
        if matches!(c, Change::Track | Change::Queue) {
            self.schedule_session_save();
        }
    }

    fn push_snapshot(&self) {
        let st = self.player.state.borrow();
        let song = st.index.and_then(|i| st.queue.get(i));
        let snap = Snapshot {
            status: match (song.is_some(), st.paused) {
                (false, _) => "Stopped",
                (true, true) => "Paused",
                (true, false) => "Playing",
            }
            .into(),
            id: song.map(|s| s.id.clone()).unwrap_or_default(),
            title: song.map(|s| s.title.clone()).unwrap_or_default(),
            artists: song.map(|s| s.artists.split(", ").map(String::from).collect()).unwrap_or_default(),
            album: song.and_then(|s| s.album.clone()).unwrap_or_default(),
            art_url: song.and_then(|s| s.thumb.as_deref()).map(|u| ytm::sized_thumb(u, 544)).unwrap_or_default(),
            length_us: st.duration_ms as i64 * 1000,
            volume: st.volume / 100.0,
            shuffle: st.shuffle,
            loop_status: match st.repeat {
                Repeat::Off => "None",
                Repeat::All => "Playlist",
                Repeat::One => "Track",
            }
            .into(),
            has_next: st.index.is_some_and(|i| i + 1 < st.queue.len()),
            has_prev: st.index.is_some(),
        };
        drop(st);
        if *self.last_snapshot.borrow() == snap {
            return;
        }
        if let Some(t) = self.tray.borrow().as_ref() {
            t.update(snap.status == "Playing", &snap.title, &snap.artists.join(", "));
        }
        if let Some(m) = &self.mpris {
            m.update(snap.clone());
        }
        *self.last_snapshot.borrow_mut() = snap;
    }

    fn schedule_session_save(self: &Rc<Self>) {
        if let Some(id) = self.session_save.borrow_mut().take() {
            id.remove();
        }
        let w = Rc::downgrade(self);
        let id = task::after(3000, move || {
            if let Some(a) = w.upgrade() {
                *a.session_save.borrow_mut() = None;
                a.player.session().save();
            }
        });
        *self.session_save.borrow_mut() = Some(id);
    }

    fn settings_changed(self: &Rc<Self>) {
        self.window.apply_settings();
        let s = self.settings.borrow().clone();
        // "Automatic" keeps the island where it is; the next close of the
        // window puts it on the focused monitor.
        if s.island_monitor.is_some() {
            self.island.set_monitor(s.island_monitor.as_deref());
        }
        self.island.apply_settings();
        self.floating.apply_settings();
        let sync = self.settings_sync.borrow().clone();
        if let Some(sync) = sync {
            sync(&s);
        }
        self.sync_tray();
        if !s.island_enabled && self.island.window.is_visible() {
            self.island.show(false);
        }
        if s.island_enabled && !self.window.window.is_visible() && !self.morph.is_flying() {
            self.island.show(true);
        }
        // Quality and normalisation apply from the next track; the rest is live.
        self.player.set_volume(s.volume);
    }

    fn sync_tray(&self) {
        let s = self.settings.borrow();
        if let Some(t) = self.tray.borrow().as_ref() {
            t.set_floating(s.float_lyrics, s.float_lyrics_locked);
        }
    }

    /// The monitor the island lives on: the chosen one, else the focused one.
    fn island_monitor(&self) -> String {
        if let Some(m) = self.settings.borrow().island_monitor.clone() {
            return m;
        }
        hypr::focused_monitor()
            .or_else(|| {
                let d = gdk::Display::default()?;
                let list = d.monitors();
                list.item(0)?.downcast::<gdk::Monitor>().ok()?.connector().map(|c| c.to_string())
            })
            .unwrap_or_default()
    }

    fn screen_size(&self, monitor: &str) -> (f64, f64) {
        if let Some(m) = hypr::monitors().into_iter().find(|m| m.name == monitor) {
            return (m.w, m.h);
        }
        gdk::Display::default()
            .and_then(|d| ui::island::find_monitor(&d, monitor))
            .map(|m| (m.geometry().width() as f64, m.geometry().height() as f64))
            .unwrap_or((1920.0, 1080.0))
    }

    fn hide_main(self: &Rc<Self>) {
        let win = self.window.window.clone();
        if !win.is_visible() || self.morph.is_flying() {
            return;
        }
        {
            let mut s = self.settings.borrow_mut();
            if win.width() > 0 && win.height() > 0 && !win.is_maximized() && !win.is_fullscreen() {
                s.window_width = win.width();
                s.window_height = win.height();
            }
            s.save();
        }
        self.player.session().save();
        if !self.settings.borrow().island_enabled {
            win.set_visible(false);
            return;
        }
        let monitor = self.island_monitor();
        let screen = self.screen_size(&monitor);
        let (ww, wh) = (win.width() as f64, win.height() as f64);
        let from = match hypr::our_window(APP_ID) {
            Some((r, m)) if m == monitor => r,
            _ => Rect { x: (screen.0 - ww) / 2.0, y: (screen.1 - wh) / 2.0, w: ww, h: wh },
        };
        *self.saved_rect.borrow_mut() = Some((from, monitor.clone()));
        let fullscreen = win.is_fullscreen() || hypr::our_window_fullscreen(APP_ID);
        let image = win.content().map(|c| gtk::WidgetPaintable::new(Some(&c)).current_image());
        win.set_visible(false);
        self.island.set_monitor(Some(&monitor));
        self.morph.set_monitor(Some(&monitor));
        match (image, fullscreen) {
            (Some(image), false) => {
                let pill = self.island.pill_rect(self.island.rests_open(), &monitor, screen.0);
                let island = self.island.clone();
                // The island appears once the photograph lands on it; the
                // photograph then crossfades away over the real pill.
                self.morph.hide_flight(image, from, pill, screen, move || island.show(true), || {});
            }
            _ => self.island.show(true),
        }
    }

    fn show_main(self: &Rc<Self>) {
        let win = self.window.window.clone();
        if win.is_visible() {
            win.present();
            return;
        }
        if self.morph.is_flying() {
            return;
        }
        let island_up = self.island.window.is_visible() && self.settings.borrow().island_enabled;
        let photo = if island_up { self.island.photograph() } else { None };
        match photo {
            Some(image) => {
                let monitor = self.island_monitor();
                let screen = self.screen_size(&monitor);
                let target = match self.saved_rect.borrow().clone() {
                    Some((r, m)) if m == monitor => r,
                    _ => {
                        let (w, h) = {
                            let s = self.settings.borrow();
                            (s.window_width as f64, s.window_height as f64)
                        };
                        Rect { x: (screen.0 - w) / 2.0, y: (screen.1 - h) / 2.0, w, h }
                    }
                };
                let pill = self.island.pill_rect(self.island.is_expanded(), &monitor, screen.0);
                self.island.show(false);
                self.morph.set_monitor(Some(&monitor));
                let w2 = win.clone();
                self.morph.show_flight(image, pill, target, screen, move || w2.present(), || {});
            }
            None => {
                self.island.show(false);
                win.present();
            }
        }
    }

    fn quit(self: &Rc<Self>) {
        if self.quitting.replace(true) {
            return;
        }
        let win = &self.window.window;
        {
            let mut s = self.settings.borrow_mut();
            if win.is_visible() && win.width() > 0 && !win.is_maximized() {
                s.window_width = win.width();
                s.window_height = win.height();
            }
            s.save();
        }
        self.player.session().save();
        self.player.shutdown();
        if let Some(t) = self.tray.borrow_mut().take() {
            t.stop();
        }
        self.hold.borrow_mut().take();
        self.app.quit();
    }
}
