//! MPRIS on the session bus: media keys, waybar's mpris module, playerctl,
//! the lock screen and notification daemons all see BitChord through this.
//!
//! The bus runs on its own thread. The GTK thread pushes snapshots to it and
//! receives commands back, so a slow bus never stalls the UI.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

#[derive(Clone, Debug)]
pub enum Command {
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    SeekBy(i64),
    SetPosition(i64),
    Volume(f64),
    Shuffle(bool),
    Loop(String),
    OpenUri(String),
    Raise,
    Quit,
    ToggleWindow,
    /// From the tray: show or hide the floating lyrics.
    ToggleFloatingLyrics,
    /// From the tray: lock (click-through) or unlock the floating lyrics.
    ToggleFloatingLock,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub status: String,
    pub id: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: String,
    pub art_url: String,
    pub length_us: i64,
    pub volume: f64,
    pub shuffle: bool,
    pub loop_status: String,
    pub has_next: bool,
    pub has_prev: bool,
}

pub enum Update {
    State(Snapshot),
    Seeked(i64),
}

struct Shared {
    snap: Mutex<Snapshot>,
    position_us: AtomicI64,
    tx: async_channel::Sender<Command>,
}

impl Shared {
    fn send(&self, c: Command) {
        let _ = self.tx.send_blocking(c);
    }
}

struct Root(Arc<Shared>);

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {
        self.0.send(Command::Raise);
    }
    fn quit(&self) {
        self.0.send(Command::Quit);
    }
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> String {
        "BitChord".into()
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> String {
        crate::APP_ID.into()
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        vec!["https".into(), "bitchord".into()]
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        vec![]
    }
}

struct Player(Arc<Shared>);

fn track_path(id: &str) -> ObjectPath<'static> {
    let clean: String = id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let p = if clean.is_empty() { "/org/mpris/MediaPlayer2/TrackList/NoTrack".to_string() } else { format!("/com/music/bitchord/track/{clean}") };
    ObjectPath::try_from(p).unwrap_or_else(|_| ObjectPath::from_static_str_unchecked("/org/mpris/MediaPlayer2/TrackList/NoTrack"))
}

fn owned(v: Value<'_>) -> OwnedValue {
    OwnedValue::try_from(v).unwrap_or_else(|_| OwnedValue::from(0i64))
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn next(&self) {
        self.0.send(Command::Next);
    }
    fn previous(&self) {
        self.0.send(Command::Previous);
    }
    fn pause(&self) {
        self.0.send(Command::Pause);
    }
    fn play_pause(&self) {
        self.0.send(Command::PlayPause);
    }
    fn stop(&self) {
        self.0.send(Command::Stop);
    }
    fn play(&self) {
        self.0.send(Command::Play);
    }
    fn seek(&self, offset: i64) {
        self.0.send(Command::SeekBy(offset));
    }
    fn set_position(&self, _track_id: ObjectPath<'_>, position: i64) {
        self.0.send(Command::SetPosition(position));
    }
    fn open_uri(&self, uri: String) {
        self.0.send(Command::OpenUri(uri));
    }

    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> String {
        self.0.snap.lock().unwrap().status.clone()
    }
    #[zbus(property)]
    fn loop_status(&self) -> String {
        self.0.snap.lock().unwrap().loop_status.clone()
    }
    #[zbus(property)]
    fn set_loop_status(&mut self, value: String) {
        self.0.send(Command::Loop(value));
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn set_rate(&mut self, _value: f64) {}
    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.0.snap.lock().unwrap().shuffle
    }
    #[zbus(property)]
    fn set_shuffle(&mut self, value: bool) {
        self.0.send(Command::Shuffle(value));
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let s = self.0.snap.lock().unwrap();
        let mut m = HashMap::new();
        m.insert("mpris:trackid".into(), owned(Value::from(track_path(&s.id))));
        if s.id.is_empty() {
            return m;
        }
        m.insert("xesam:title".into(), owned(Value::from(s.title.clone())));
        m.insert("xesam:artist".into(), owned(Value::from(s.artists.clone())));
        m.insert("xesam:album".into(), owned(Value::from(s.album.clone())));
        m.insert("xesam:url".into(), owned(Value::from(format!("https://music.youtube.com/watch?v={}", s.id))));
        if !s.art_url.is_empty() {
            m.insert("mpris:artUrl".into(), owned(Value::from(s.art_url.clone())));
        }
        if s.length_us > 0 {
            m.insert("mpris:length".into(), owned(Value::from(s.length_us)));
        }
        m
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.0.snap.lock().unwrap().volume
    }
    #[zbus(property)]
    fn set_volume(&mut self, value: f64) {
        self.0.send(Command::Volume(value));
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        self.0.position_us.load(Ordering::Relaxed)
    }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.0.snap.lock().unwrap().has_next
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.0.snap.lock().unwrap().has_prev
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        !self.0.snap.lock().unwrap().id.is_empty()
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        !self.0.snap.lock().unwrap().id.is_empty()
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

pub struct Mpris {
    tx: std::sync::mpsc::Sender<Update>,
    position: Arc<Shared>,
}

impl Mpris {
    pub fn start(commands: async_channel::Sender<Command>) -> Option<Mpris> {
        let shared = Arc::new(Shared {
            snap: Mutex::new(Snapshot { status: "Stopped".into(), loop_status: "None".into(), volume: 1.0, ..Default::default() }),
            position_us: AtomicI64::new(0),
            tx: commands,
        });
        let path = "/org/mpris/MediaPlayer2";
        let conn = zbus::blocking::connection::Builder::session()
            .and_then(|b| b.name("org.mpris.MediaPlayer2.bitchord"))
            .and_then(|b| b.serve_at(path, Root(shared.clone())))
            .and_then(|b| b.serve_at(path, Player(shared.clone())))
            .and_then(|b| b.build());
        let conn = match conn {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[mpris] not available: {e}");
                return None;
            }
        };
        let (tx, rx) = std::sync::mpsc::channel::<Update>();
        let thread_shared = shared.clone();
        std::thread::Builder::new()
            .name("mpris".into())
            .spawn(move || {
                let Ok(iface) = conn.object_server().interface::<_, Player>(path) else { return };
                while let Ok(update) = rx.recv() {
                    match update {
                        Update::State(snap) => {
                            let old = std::mem::replace(&mut *thread_shared.snap.lock().unwrap(), snap.clone());
                            let player = iface.get();
                            let e = iface.signal_emitter();
                            zbus::block_on(async {
                                if old.status != snap.status {
                                    let _ = player.playback_status_changed(e).await;
                                    let _ = player.can_play_changed(e).await;
                                    let _ = player.can_pause_changed(e).await;
                                }
                                if old.id != snap.id || old.title != snap.title || old.art_url != snap.art_url || old.length_us != snap.length_us {
                                    let _ = player.metadata_changed(e).await;
                                }
                                if old.volume != snap.volume {
                                    let _ = player.volume_changed(e).await;
                                }
                                if old.shuffle != snap.shuffle {
                                    let _ = player.shuffle_changed(e).await;
                                }
                                if old.loop_status != snap.loop_status {
                                    let _ = player.loop_status_changed(e).await;
                                }
                                if old.has_next != snap.has_next || old.has_prev != snap.has_prev {
                                    let _ = player.can_go_next_changed(e).await;
                                    let _ = player.can_go_previous_changed(e).await;
                                }
                            });
                        }
                        Update::Seeked(us) => {
                            let _ = zbus::block_on(Player::seeked(iface.signal_emitter(), us));
                        }
                    }
                }
            })
            .ok()?;
        Some(Mpris { tx, position: shared })
    }

    pub fn update(&self, snap: Snapshot) {
        let _ = self.tx.send(Update::State(snap));
    }

    pub fn seeked(&self, position_us: i64) {
        self.position.position_us.store(position_us, Ordering::Relaxed);
        let _ = self.tx.send(Update::Seeked(position_us));
    }

    pub fn set_position(&self, position_us: i64) {
        self.position.position_us.store(position_us, Ordering::Relaxed);
    }
}
