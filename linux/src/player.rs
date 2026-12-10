//! The player: queue, transport and the glue between mpv, the lyrics store and
//! everything that shows the current track (window, island, MPRIS, tray).
//!
//! Lives on the GTK thread. The next track is resolved ahead of time and
//! appended to mpv's own playlist, so the change-over is gapless; its lyrics
//! are fetched ahead too, so the island switches lines the moment it starts.

use crate::config::{Session, Settings};
use crate::lyrics::{self, Lyrics};
use crate::model::Song;
use crate::mpv::{self, AudioDevice, Mpv};
use crate::task;
use crate::ytm;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    Off,
    All,
    One,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Track,
    Queue,
    PlayState,
    Volume,
    Devices,
    Lyrics,
    Info,
    Error,
}

#[derive(Clone, Debug, Default)]
pub struct StreamInfo {
    pub client: String,
    pub mime: String,
    pub bitrate: u64,
    pub codec: String,
    pub samplerate: i64,
    pub channels: String,
    pub format: String,
    pub live_bitrate: f64,
    pub loudness_db: Option<f64>,
}

pub struct State {
    pub queue: Vec<Song>,
    pub index: Option<usize>,
    pub paused: bool,
    pub buffering: bool,
    pub loading: bool,
    pub duration_ms: u64,
    pub volume: f64,
    pub devices: Vec<AudioDevice>,
    pub device: String,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub speed: f64,
    pub info: StreamInfo,
    pub error: Option<String>,
    pub lyrics: Option<Rc<Lyrics>>,
    pub lyrics_loading: bool,
    /// The queue index appended to mpv's playlist behind the current file.
    appended: Option<usize>,
    radio_token: Option<String>,
    radio_seed: Option<String>,
    lyrics_browse_id: Option<String>,
    retries: u32,
    unshuffled: Option<Vec<Song>>,
}

pub struct Player {
    mpv: RefCell<Option<Arc<Mpv>>>,
    events: async_channel::Sender<mpv::Event>,
    pub state: RefCell<State>,
    pub settings: Rc<RefCell<Settings>>,
    listeners: RefCell<Vec<Rc<dyn Fn(Change)>>>,
    generation: Cell<u64>,
    recent: RefCell<Vec<String>>,
    /// A seek asked for while the track was still loading.
    pending_seek: Cell<Option<f64>>,
}

impl Player {
    pub fn new(settings: Rc<RefCell<Settings>>) -> Rc<Player> {
        let (tx, rx) = async_channel::unbounded();
        let volume = settings.borrow().volume;
        let player = Rc::new(Player {
            mpv: RefCell::new(None),
            events: tx,
            state: RefCell::new(State {
                queue: vec![],
                index: None,
                paused: true,
                buffering: false,
                loading: false,
                duration_ms: 0,
                volume,
                devices: vec![],
                device: String::new(),
                shuffle: false,
                repeat: Repeat::Off,
                speed: 1.0,
                info: StreamInfo::default(),
                error: None,
                lyrics: None,
                lyrics_loading: false,
                appended: None,
                radio_token: None,
                radio_seed: None,
                lyrics_browse_id: None,
                retries: 0,
                unshuffled: None,
            }),
            settings,
            listeners: RefCell::new(vec![]),
            generation: Cell::new(0),
            pending_seek: Cell::new(None),
            recent: RefCell::new(vec![]),
        });
        player.ensure_mpv();
        let weak = Rc::downgrade(&player);
        gtk::glib::MainContext::default().spawn_local(async move {
            while let Ok(ev) = rx.recv().await {
                let Some(p) = weak.upgrade() else { break };
                p.on_mpv(ev);
            }
        });
        player
    }

    fn ensure_mpv(&self) -> Option<Arc<Mpv>> {
        if let Some(m) = self.mpv.borrow().as_ref() {
            if m.is_alive() {
                return Some(m.clone());
            }
        }
        let s = self.settings.borrow();
        match Mpv::spawn(s.volume, s.audio_device.as_deref(), self.events.clone()) {
            Ok(m) => {
                *self.mpv.borrow_mut() = Some(m.clone());
                Some(m)
            }
            Err(e) => {
                self.fail(format!("mpv tidak bisa dijalankan: {e}"));
                None
            }
        }
    }

    pub fn mpv(&self) -> Option<Arc<Mpv>> {
        self.mpv.borrow().clone()
    }

    pub fn subscribe(&self, f: impl Fn(Change) + 'static) {
        self.listeners.borrow_mut().push(Rc::new(f));
    }

    fn emit(&self, c: Change) {
        let listeners: Vec<_> = self.listeners.borrow().clone();
        for l in listeners {
            l(c);
        }
    }

    fn fail(&self, msg: String) {
        eprintln!("[player] {msg}");
        self.state.borrow_mut().error = Some(msg);
        self.emit(Change::Error);
    }

    // ── Reading ──────────────────────────────────────────────────────────

    pub fn current(&self) -> Option<Song> {
        let s = self.state.borrow();
        s.index.and_then(|i| s.queue.get(i).cloned())
    }

    pub fn position_ms(&self) -> u64 {
        self.mpv().map(|m| m.playhead.ms()).unwrap_or(0)
    }

    pub fn is_running(&self) -> bool {
        self.mpv().is_some_and(|m| m.playhead.is_running())
    }

    pub fn duration_ms(&self) -> u64 {
        let s = self.state.borrow();
        if s.duration_ms > 0 {
            return s.duration_ms;
        }
        s.index.and_then(|i| s.queue.get(i)).and_then(|t| t.duration_ms).unwrap_or(0)
    }

    pub fn lyrics(&self) -> Option<Rc<Lyrics>> {
        self.state.borrow().lyrics.clone()
    }

    // ── Queue ────────────────────────────────────────────────────────────

    /// Plays `song` and fills the queue behind it with its radio.
    pub fn play_song(self: &Rc<Self>, song: Song) {
        let id = song.id.clone();
        self.play_queue(vec![song], 0);
        self.state.borrow_mut().radio_seed = Some(id);
        self.extend_radio();
    }

    pub fn play_queue(self: &Rc<Self>, songs: Vec<Song>, start: usize) {
        if songs.is_empty() {
            return;
        }
        {
            let mut s = self.state.borrow_mut();
            s.queue = songs;
            s.unshuffled = None;
            s.shuffle = false;
            s.radio_token = None;
            s.radio_seed = None;
            s.appended = None;
        }
        self.emit(Change::Queue);
        let last = self.state.borrow().queue.len() - 1;
        self.load_index(start.min(last), 0.0, false);
    }

    pub fn jump(self: &Rc<Self>, index: usize) {
        if index < self.state.borrow().queue.len() {
            self.load_index(index, 0.0, false);
        }
    }

    pub fn add_next(self: &Rc<Self>, song: Song) {
        let at = {
            let mut s = self.state.borrow_mut();
            let at = s.index.map(|i| i + 1).unwrap_or(0).min(s.queue.len());
            s.queue.insert(at, song);
            at
        };
        if self.state.borrow().index.is_none() {
            self.load_index(at, 0.0, false);
        } else {
            self.requeue_upcoming();
        }
        self.emit(Change::Queue);
    }

    pub fn add_to_queue(self: &Rc<Self>, song: Song) {
        self.state.borrow_mut().queue.push(song);
        if self.state.borrow().index.is_none() {
            self.load_index(0, 0.0, false);
        } else {
            self.requeue_upcoming();
        }
        self.emit(Change::Queue);
    }

    pub fn remove(self: &Rc<Self>, index: usize) {
        let current = self.state.borrow().index;
        if current == Some(index) {
            return;
        }
        {
            let mut s = self.state.borrow_mut();
            if index >= s.queue.len() {
                return;
            }
            s.queue.remove(index);
            if let Some(c) = s.index {
                if index < c {
                    s.index = Some(c - 1);
                }
            }
        }
        self.requeue_upcoming();
        self.emit(Change::Queue);
    }

    pub fn move_item(self: &Rc<Self>, from: usize, to: usize) {
        {
            let mut s = self.state.borrow_mut();
            if from >= s.queue.len() || to >= s.queue.len() || from == to {
                return;
            }
            let song = s.queue.remove(from);
            s.queue.insert(to, song);
            if let Some(c) = s.index {
                s.index = Some(if c == from {
                    to
                } else if from < c && to >= c {
                    c - 1
                } else if from > c && to <= c {
                    c + 1
                } else {
                    c
                });
            }
        }
        self.requeue_upcoming();
        self.emit(Change::Queue);
    }

    pub fn set_shuffle(self: &Rc<Self>, on: bool) {
        {
            let mut s = self.state.borrow_mut();
            if s.shuffle == on {
                return;
            }
            s.shuffle = on;
            let Some(cur) = s.index else { return };
            if on {
                s.unshuffled = Some(s.queue.clone());
                let current = s.queue.remove(cur);
                let mut rest = std::mem::take(&mut s.queue);
                shuffle(&mut rest);
                rest.insert(0, current);
                s.queue = rest;
                s.index = Some(0);
            } else if let Some(original) = s.unshuffled.take() {
                let id = s.queue[cur].id.clone();
                s.index = original.iter().position(|x| x.id == id).or(Some(0));
                s.queue = original;
            }
        }
        self.requeue_upcoming();
        self.emit(Change::Queue);
    }

    pub fn cycle_repeat(self: &Rc<Self>) {
        {
            let mut s = self.state.borrow_mut();
            s.repeat = match s.repeat {
                Repeat::Off => Repeat::All,
                Repeat::All => Repeat::One,
                Repeat::One => Repeat::Off,
            };
        }
        self.requeue_upcoming();
        self.emit(Change::PlayState);
    }

    fn next_index(&self) -> Option<usize> {
        let s = self.state.borrow();
        let i = s.index?;
        match s.repeat {
            Repeat::One => Some(i),
            _ if i + 1 < s.queue.len() => Some(i + 1),
            Repeat::All if !s.queue.is_empty() => Some(0),
            _ => None,
        }
    }

    // ── Transport ────────────────────────────────────────────────────────

    pub fn toggle(self: &Rc<Self>) {
        let (paused, has) = {
            let s = self.state.borrow();
            (s.paused, s.index.is_some())
        };
        if !has {
            return;
        }
        if self.mpv().is_none_or(|m| !m.is_alive()) || self.state.borrow().error.is_some() && paused {
            // mpv went away (or never loaded this track): start it again from here.
            let pos = self.position_ms() as f64 / 1000.0;
            let i = self.state.borrow().index.unwrap();
            self.load_index(i, pos, false);
            return;
        }
        self.set_paused(!paused);
    }

    pub fn set_paused(self: &Rc<Self>, paused: bool) {
        if let Some(m) = self.mpv() {
            if self.state.borrow().loading {
                self.state.borrow_mut().paused = paused;
                self.emit(Change::PlayState);
                return;
            }
            m.set_pause(paused);
        }
    }

    pub fn next(self: &Rc<Self>) {
        let next = {
            let s = self.state.borrow();
            s.index.map(|i| if i + 1 < s.queue.len() { i + 1 } else { 0 })
        };
        if let Some(n) = next {
            self.load_index(n, 0.0, false);
        }
    }

    pub fn previous(self: &Rc<Self>) {
        if self.position_ms() > 3000 {
            self.seek(0);
            return;
        }
        let prev = self.state.borrow().index.map(|i| i.saturating_sub(1));
        if let Some(p) = prev {
            self.load_index(p, 0.0, false);
        }
    }

    pub fn seek(&self, ms: u64) {
        let secs = ms as f64 / 1000.0;
        if self.state.borrow().loading {
            // Nothing to seek in yet: start there once it loads.
            self.pending_seek.set(Some(secs));
            if let Some(m) = self.mpv() {
                m.playhead.jump(secs);
            }
        } else if let Some(m) = self.mpv() {
            m.seek(secs);
        }
        self.emit(Change::PlayState);
    }

    pub fn set_volume(&self, v: f64) {
        let v = v.clamp(0.0, 100.0);
        self.state.borrow_mut().volume = v;
        self.settings.borrow_mut().volume = v;
        if let Some(m) = self.mpv() {
            m.set_volume(v);
        }
        self.emit(Change::Volume);
    }

    pub fn set_speed(&self, speed: f64) {
        self.state.borrow_mut().speed = speed;
        if let Some(m) = self.mpv() {
            m.set_speed(speed);
        }
        self.emit(Change::PlayState);
    }

    pub fn set_device(&self, name: &str) {
        self.settings.borrow_mut().audio_device = Some(name.to_string());
        if let Some(m) = self.mpv() {
            m.set_audio_device(name);
        }
    }

    pub fn set_filters(&self, af: &str) {
        if let Some(m) = self.mpv() {
            m.set_filters(af);
        }
    }

    /// Restores the last session, paused where it left off.
    pub fn restore(self: &Rc<Self>, session: &Session) {
        *self.recent.borrow_mut() = session.recent_searches.clone();
        if session.queue.is_empty() {
            return;
        }
        let index = session.index.min(session.queue.len() - 1);
        self.state.borrow_mut().queue = session.queue.clone();
        self.state.borrow_mut().paused = true;
        self.emit(Change::Queue);
        self.load_index(index, session.position_ms as f64 / 1000.0, true);
    }

    pub fn session(&self) -> Session {
        let s = self.state.borrow();
        Session {
            queue: s.queue.clone(),
            index: s.index.unwrap_or(0),
            position_ms: self.position_ms(),
            recent_searches: self.recent.borrow().clone(),
        }
    }

    pub fn remember_search(&self, q: &str) {
        let mut r = self.recent.borrow_mut();
        r.retain(|x| !x.eq_ignore_ascii_case(q));
        r.insert(0, q.to_string());
        r.truncate(12);
    }

    pub fn recent_searches(&self) -> Vec<String> {
        self.recent.borrow().clone()
    }

    pub fn shutdown(&self) {
        if let Some(m) = self.mpv.borrow_mut().take() {
            m.quit();
        }
    }

    // ── Loading ──────────────────────────────────────────────────────────

    fn load_index(self: &Rc<Self>, index: usize, start_secs: f64, paused: bool) {
        let Some(song) = self.state.borrow().queue.get(index).cloned() else { return };
        let ticket = self.generation.get() + 1;
        self.generation.set(ticket);
        self.pending_seek.set(None);
        {
            let mut s = self.state.borrow_mut();
            s.index = Some(index);
            s.loading = true;
            s.paused = paused;
            s.error = None;
            s.appended = None;
            s.duration_ms = song.duration_ms.unwrap_or(0);
            s.lyrics = None;
            s.lyrics_loading = false;
            s.lyrics_browse_id = None;
            s.info = StreamInfo::default();
            if start_secs == 0.0 {
                s.retries = 0;
            }
        }
        if let Some(m) = self.mpv() {
            m.playhead.jump(start_secs);
        }
        self.emit(Change::Track);
        self.emit(Change::PlayState);
        // A song known only by its id gets its title from the stream first:
        // lyrics are looked up once that is in (see start_stream).
        if !song.title.is_empty() {
            self.fetch_lyrics(&song);
        }

        let quality = self.settings.borrow().audio_quality;
        let id = song.id.clone();
        let this = self.clone();
        task::spawn_now(
            move || ytm::stream(&id, quality),
            move |result| {
                if this.generation.get() != ticket {
                    return;
                }
                match result {
                    Ok(stream) => this.start_stream(index, stream, start_secs),
                    Err(e) => {
                        this.state.borrow_mut().loading = false;
                        this.fail(format!("Lagu tidak bisa diputar: {e}"));
                        // Skip what cannot play, as the phone does, unless it is the only one.
                        if this.state.borrow().queue.len() > 1 && this.state.borrow().retries < 3 {
                            this.state.borrow_mut().retries += 1;
                            let t = this.clone();
                            task::after(1500, move || {
                                if t.generation.get() == ticket {
                                    t.next();
                                }
                            });
                        }
                    }
                }
            },
        );
    }

    fn start_stream(self: &Rc<Self>, index: usize, stream: ytm::Stream, start_secs: f64) {
        let Some(mpv) = self.ensure_mpv() else { return };
        let start_secs = self.pending_seek.take().unwrap_or(start_secs);
        let paused = self.state.borrow().paused;
        {
            let mut s = self.state.borrow_mut();
            if let Some(song) = s.queue.get_mut(index) {
                if song.duration_ms.is_none() {
                    song.duration_ms = stream.duration_ms;
                }
                if song.title.is_empty() {
                    song.title = stream.title.clone().unwrap_or_default();
                }
                if song.artists.is_empty() {
                    song.artists = stream.author.clone().unwrap_or_default();
                }
                if song.thumb.is_none() {
                    song.thumb = stream.thumb.clone();
                }
            }
            if let Some(d) = stream.duration_ms {
                s.duration_ms = d;
            }
            s.info.client = stream.client.to_string();
            s.info.mime = stream.mime.clone();
            s.info.bitrate = stream.bitrate;
            s.info.loudness_db = stream.loudness_db;
        }
        let needs_lyrics = {
            let s = self.state.borrow();
            !s.lyrics_loading && s.lyrics.is_none()
        };
        if needs_lyrics {
            let song = self.state.borrow().queue.get(index).cloned();
            if let Some(song) = song.filter(|s| !s.title.is_empty()) {
                self.fetch_lyrics(&song);
            }
        }
        let gain = if self.settings.borrow().normalize_volume {
            stream.loudness_db.map(|db| -db).unwrap_or(0.0)
        } else {
            0.0
        };
        mpv.set_gain(gain.min(0.0));
        mpv.load(&stream.url, &stream.user_agent, start_secs, paused);
        let speed = self.state.borrow().speed;
        if speed != 1.0 {
            mpv.set_speed(speed);
        }
        self.emit(Change::Info);
        self.emit(Change::Track);
    }

    /// Resolves the next track and appends it to mpv's playlist.
    fn queue_upcoming(self: &Rc<Self>) {
        let Some(next) = self.next_index() else { return };
        if self.state.borrow().appended.is_some() {
            return;
        }
        let Some(song) = self.state.borrow().queue.get(next).cloned() else { return };
        let ticket = self.generation.get();
        let quality = self.settings.borrow().audio_quality;
        let this = self.clone();
        let id = song.id.clone();
        task::spawn_now(
            move || ytm::stream(&id, quality),
            move |result| {
                if this.generation.get() != ticket || this.state.borrow().appended.is_some() {
                    return;
                }
                if this.next_index() != Some(next) {
                    return;
                }
                if let (Ok(stream), Some(m)) = (result, this.mpv()) {
                    m.append(&stream.url);
                    this.state.borrow_mut().appended = Some(next);
                }
            },
        );
        // The next lyrics, ahead of time, into the disk cache.
        task::spawn(move || lyrics::fetch(&song, None), |_| {});
    }

    /// The queue changed behind the current track: re-append what comes next.
    fn requeue_upcoming(self: &Rc<Self>) {
        if self.state.borrow_mut().appended.take().is_some() {
            if let Some(m) = self.mpv() {
                m.clear_upcoming();
            }
        }
        if !self.state.borrow().loading {
            self.queue_upcoming();
        }
    }

    fn extend_radio(self: &Rc<Self>) {
        if !self.settings.borrow().autoplay {
            return;
        }
        let (token, seed) = {
            let s = self.state.borrow();
            (s.radio_token.clone(), s.radio_seed.clone())
        };
        let Some(seed) = seed else { return };
        let this = self.clone();
        task::spawn(
            move || match token {
                Some(t) => ytm::up_next_continue(&t).map(|(songs, next)| (songs, next, None)),
                None => ytm::up_next(&seed, None).map(|u| (u.songs, u.continuation, u.lyrics_browse_id)),
            },
            move |result| {
                let Ok((songs, next, _)) = result else { return };
                {
                    let mut s = this.state.borrow_mut();
                    let have: std::collections::HashSet<String> = s.queue.iter().map(|x| x.id.clone()).collect();
                    s.queue.extend(songs.into_iter().filter(|x| !have.contains(&x.id)));
                    s.radio_token = next;
                }
                this.emit(Change::Queue);
                if !this.state.borrow().loading {
                    this.queue_upcoming();
                }
            },
        );
    }

    fn fetch_lyrics(self: &Rc<Self>, song: &Song) {
        self.state.borrow_mut().lyrics_loading = true;
        self.emit(Change::Lyrics);
        let ticket = self.generation.get();
        let song = song.clone();
        let browse = self.state.borrow().lyrics_browse_id.clone();
        let this = self.clone();
        task::spawn_now(
            move || lyrics::fetch(&song, browse.as_deref()),
            move |found| {
                if this.generation.get() != ticket {
                    return;
                }
                let mut s = this.state.borrow_mut();
                s.lyrics = found.map(Rc::new);
                s.lyrics_loading = false;
                drop(s);
                this.emit(Change::Lyrics);
            },
        );
    }

    // ── mpv events ───────────────────────────────────────────────────────

    fn on_mpv(self: &Rc<Self>, ev: mpv::Event) {
        use mpv::Event::*;
        match ev {
            FileLoaded => {
                self.state.borrow_mut().loading = false;
                if let (Some(secs), Some(m)) = (self.pending_seek.take(), self.mpv()) {
                    m.seek(secs);
                }
                self.emit(Change::PlayState);
                self.queue_upcoming();
                let near_end = {
                    let s = self.state.borrow();
                    s.index.is_some_and(|i| i + 4 >= s.queue.len())
                };
                if near_end && self.state.borrow().radio_seed.is_none() {
                    self.state.borrow_mut().radio_seed = self.current().map(|s| s.id);
                }
                if near_end {
                    self.extend_radio();
                }
            }
            PlaylistPos(pos) => {
                // mpv moved on to the file we appended: the gapless change-over.
                if pos >= 1 {
                    let appended = self.state.borrow_mut().appended.take();
                    if let Some(next) = appended {
                        if let Some(m) = self.mpv() {
                            m.remove_entry(0);
                            m.playhead.jump(0.0);
                        }
                        let song = self.state.borrow().queue.get(next).cloned();
                        {
                            let mut s = self.state.borrow_mut();
                            s.index = Some(next);
                            s.duration_ms = song.as_ref().and_then(|x| x.duration_ms).unwrap_or(0);
                            s.lyrics = None;
                            s.retries = 0;
                        }
                        self.generation.set(self.generation.get() + 1);
                        if let Some(song) = song {
                            self.fetch_lyrics(&song);
                        }
                        self.emit(Change::Track);
                        self.queue_upcoming();
                        let near_end = {
                            let s = self.state.borrow();
                            s.index.is_some_and(|i| i + 4 >= s.queue.len())
                        };
                        if near_end {
                            self.extend_radio();
                        }
                    }
                }
            }
            EndFile { reason, error } => {
                if reason == "error" {
                    let current = self.current();
                    if let Some(song) = current {
                        ytm::forget_stream(&song.id);
                        let retries = self.state.borrow().retries;
                        if retries < 2 {
                            self.state.borrow_mut().retries += 1;
                            let pos = self.position_ms() as f64 / 1000.0;
                            let i = self.state.borrow().index.unwrap_or(0);
                            self.load_index(i, pos, false);
                            return;
                        }
                    }
                    self.state.borrow_mut().loading = false;
                    self.fail(format!("Gagal memutar: {}", error.unwrap_or_else(|| "kesalahan tidak diketahui".into())));
                } else if reason == "eof" && self.state.borrow().appended.is_none() {
                    // Nothing was appended in time (or the queue ran out).
                    match self.next_index() {
                        Some(n) => self.load_index(n, 0.0, false),
                        None => {
                            self.state.borrow_mut().paused = true;
                            if let Some(m) = self.mpv() {
                                m.playhead.jump(0.0);
                            }
                            self.emit(Change::PlayState);
                        }
                    }
                }
            }
            Pause(p) => {
                if !self.state.borrow().loading {
                    self.state.borrow_mut().paused = p;
                }
                self.emit(Change::PlayState);
            }
            Buffering(b) => {
                self.state.borrow_mut().buffering = b;
                self.emit(Change::PlayState);
            }
            Idle(_) | Restart => self.emit(Change::PlayState),
            Duration(d) => {
                if d > 0.0 {
                    self.state.borrow_mut().duration_ms = (d * 1000.0) as u64;
                    self.emit(Change::PlayState);
                }
            }
            Volume(v) => {
                self.state.borrow_mut().volume = v;
                self.emit(Change::Volume);
            }
            Devices(list) => {
                self.state.borrow_mut().devices = list;
                self.emit(Change::Devices);
            }
            Device(d) => {
                self.state.borrow_mut().device = d;
                self.emit(Change::Devices);
            }
            AudioInfo { codec, samplerate, channels, format } => {
                {
                    let mut s = self.state.borrow_mut();
                    if samplerate >= 0 {
                        s.info.samplerate = samplerate;
                        s.info.channels = channels;
                        s.info.format = format;
                    } else {
                        s.info.codec = codec;
                    }
                }
                self.emit(Change::Info);
            }
            Bitrate(b) => {
                self.state.borrow_mut().info.live_bitrate = b;
            }
            Exited => {
                *self.mpv.borrow_mut() = None;
                let mut s = self.state.borrow_mut();
                s.paused = true;
                s.loading = false;
                drop(s);
                self.emit(Change::PlayState);
            }
        }
    }
}

/// Fisher–Yates with a xorshift seeded from the clock; good enough for a queue.
fn shuffle<T>(v: &mut [T]) {
    let mut x = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15)
        | 1;
    for i in (1..v.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.swap(i, (x % (i as u64 + 1)) as usize);
    }
}
