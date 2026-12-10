//! The audio engine: an `mpv` process driven over its JSON IPC socket.
//!
//! mpv decodes, resamples and talks to PipeWire/PulseAudio far more cheaply
//! than anything we would write, and keeping it in its own process means a
//! codec crash can never take the UI with it. The playhead is kept here and
//! interpolated between mpv's reports, so lyrics and progress move smoothly
//! without waking the UI thread for every position change.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct AudioDevice {
    pub name: String,
    pub description: String,
}

#[derive(Clone, Debug)]
pub enum Event {
    FileLoaded,
    EndFile { reason: String, error: Option<String> },
    PlaylistPos(i64),
    Pause(bool),
    Duration(f64),
    Volume(f64),
    Devices(Vec<AudioDevice>),
    Device(String),
    Buffering(bool),
    Idle(bool),
    Restart,
    AudioInfo { codec: String, samplerate: i64, channels: String, format: String },
    Bitrate(f64),
    Exited,
}

#[derive(Debug)]
struct PlayheadState {
    pos: f64,
    at: Instant,
    paused: bool,
    buffering: bool,
    idle: bool,
    speed: f64,
}

impl PlayheadState {
    fn running(&self) -> bool {
        !self.paused && !self.buffering && !self.idle
    }

    fn predicted(&self) -> f64 {
        if self.running() {
            self.pos + self.at.elapsed().as_secs_f64() * self.speed
        } else {
            self.pos
        }
    }
}

/// Where playback is right now, readable from any thread.
#[derive(Debug)]
pub struct Playhead {
    state: Mutex<PlayheadState>,
}

impl Playhead {
    fn new() -> Self {
        Self {
            state: Mutex::new(PlayheadState {
                pos: 0.0,
                at: Instant::now(),
                paused: true,
                buffering: false,
                idle: true,
                speed: 1.0,
            }),
        }
    }

    pub fn ms(&self) -> u64 {
        (self.state.lock().unwrap().predicted().max(0.0) * 1000.0) as u64
    }

    pub fn is_running(&self) -> bool {
        self.state.lock().unwrap().running()
    }

    /// A report from mpv. Small disagreements are eased into rather than
    /// jumped to, so the playhead never visibly steps backwards.
    fn report(&self, pos: f64) {
        let mut s = self.state.lock().unwrap();
        let predicted = s.predicted();
        let diff = pos - predicted;
        s.pos = if s.running() && diff.abs() < 0.15 { predicted + diff * 0.25 } else { pos };
        s.at = Instant::now();
    }

    /// A seek the UI asked for: jump at once instead of waiting for mpv.
    pub fn jump(&self, pos: f64) {
        let mut s = self.state.lock().unwrap();
        s.pos = pos.max(0.0);
        s.at = Instant::now();
    }

    fn update(&self, f: impl FnOnce(&mut PlayheadState)) {
        let mut s = self.state.lock().unwrap();
        s.pos = s.predicted();
        s.at = Instant::now();
        f(&mut s);
    }
}

pub struct Mpv {
    socket: Mutex<UnixStream>,
    child: Mutex<Child>,
    path: PathBuf,
    pub playhead: Arc<Playhead>,
    alive: Arc<AtomicBool>,
}

const OBSERVED: [&str; 12] = [
    "pause",
    "duration",
    "volume",
    "audio-device-list",
    "audio-device",
    "time-pos",
    "playlist-pos",
    "idle-active",
    "paused-for-cache",
    "audio-codec-name",
    "audio-params",
    "audio-bitrate",
];

impl Mpv {
    pub fn spawn(volume: f64, device: Option<&str>, events: async_channel::Sender<Event>) -> std::io::Result<Arc<Mpv>> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let path = runtime.join(format!("bitchord-mpv-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut cmd = Command::new("mpv");
        cmd.args([
            "--idle=yes",
            "--no-config",
            "--no-video",
            "--terminal=no",
            "--ytdl=no",
            "--audio-display=no",
            "--input-default-bindings=no",
            "--volume-max=100",
            "--cache=yes",
            "--demuxer-max-bytes=48MiB",
            "--demuxer-readahead-secs=60",
            "--gapless-audio=weak",
            "--prefetch-playlist=yes",
            "--network-timeout=15",
            "--hr-seek=yes",
            "--audio-client-name=BitChord",
        ])
        .arg(format!("--volume={volume}"))
        .arg(format!("--input-ipc-server={}", path.display()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        if let Some(d) = device {
            cmd.arg(format!("--audio-device={d}"));
        }
        // mpv goes when we go, even if we crash.
        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let child = cmd.spawn()?;

        // mpv creates the socket a moment after it starts.
        let started = Instant::now();
        let socket = loop {
            match UnixStream::connect(&path) {
                Ok(s) => break s,
                Err(e) if started.elapsed() > Duration::from_secs(5) => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(30)),
            }
        };
        let reader = socket.try_clone()?;
        let mpv = Arc::new(Mpv {
            socket: Mutex::new(socket),
            child: Mutex::new(child),
            path,
            playhead: Arc::new(Playhead::new()),
            alive: Arc::new(AtomicBool::new(true)),
        });
        for (i, name) in OBSERVED.iter().enumerate() {
            mpv.command(json!(["observe_property", i + 1, name]));
        }

        let playhead = mpv.playhead.clone();
        let alive = mpv.alive.clone();
        std::thread::Builder::new()
            .name("mpv-events".into())
            .spawn(move || {
                let reader = BufReader::new(reader);
                for line in reader.lines() {
                    let Ok(line) = line else { break };
                    let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                    if let Some(ev) = translate(&v, &playhead) {
                        if events.send_blocking(ev).is_err() {
                            break;
                        }
                    }
                }
                alive.store(false, Ordering::SeqCst);
                let _ = events.send_blocking(Event::Exited);
            })?;
        Ok(mpv)
    }

    fn command(&self, args: Value) {
        let mut line = json!({ "command": args }).to_string();
        line.push('\n');
        let _ = self.socket.lock().unwrap().write_all(line.as_bytes());
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub fn set_property(&self, name: &str, value: Value) {
        self.command(json!(["set_property", name, value]));
    }

    /// Replaces what is playing with `url`, starting at `start_secs`.
    pub fn load(&self, url: &str, user_agent: &str, start_secs: f64, paused: bool) {
        self.set_property("user-agent", json!(user_agent));
        self.set_property("start", json!(if start_secs > 0.5 { format!("{start_secs:.3}") } else { "none".into() }));
        self.set_property("pause", json!(paused));
        self.playhead.update(|s| {
            s.pos = start_secs;
            s.idle = false;
            s.paused = paused;
        });
        self.command(json!(["loadfile", url, "replace"]));
    }

    /// Queues `url` behind the current file, so the change-over is gapless.
    pub fn append(&self, url: &str) {
        self.command(json!(["loadfile", url, "append"]));
    }

    /// Drops everything queued behind the current file.
    pub fn clear_upcoming(&self) {
        self.command(json!(["playlist-clear"]));
    }

    pub fn remove_entry(&self, index: i64) {
        self.command(json!(["playlist-remove", index]));
    }

    pub fn set_pause(&self, paused: bool) {
        self.playhead.update(|s| s.paused = paused);
        self.set_property("pause", json!(paused));
    }

    pub fn seek(&self, secs: f64) {
        self.playhead.jump(secs);
        self.command(json!(["seek", secs.max(0.0), "absolute+exact"]));
    }

    pub fn stop(&self) {
        self.command(json!(["stop"]));
    }

    pub fn set_volume(&self, v: f64) {
        self.set_property("volume", json!(v.clamp(0.0, 100.0)));
    }

    /// Loudness normalisation from YouTube's own measurement, in dB.
    pub fn set_gain(&self, db: f64) {
        self.set_property("volume-gain", json!(db.clamp(-15.0, 6.0)));
    }

    pub fn set_speed(&self, speed: f64) {
        self.playhead.update(|s| s.speed = speed);
        self.set_property("speed", json!(speed));
    }

    pub fn set_audio_device(&self, name: &str) {
        self.set_property("audio-device", json!(name));
    }

    pub fn set_filters(&self, af: &str) {
        self.set_property("af", json!(af));
    }

    pub fn quit(&self) {
        self.command(json!(["quit"]));
        let mut child = self.child.lock().unwrap();
        for _ in 0..20 {
            if let Ok(Some(_)) = child.try_wait() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = child.kill();
        let _ = std::fs::remove_file(&self.path);
    }
}

fn translate(v: &Value, playhead: &Playhead) -> Option<Event> {
    let event = v.get("event")?.as_str()?;
    match event {
        "property-change" => {
            let name = v.get("name")?.as_str()?;
            let data = v.get("data").unwrap_or(&Value::Null);
            match name {
                "time-pos" => {
                    if let Some(p) = data.as_f64() {
                        playhead.report(p);
                    }
                    None
                }
                "pause" => {
                    let p = data.as_bool().unwrap_or(true);
                    playhead.update(|s| s.paused = p);
                    Some(Event::Pause(p))
                }
                "paused-for-cache" => {
                    let b = data.as_bool().unwrap_or(false);
                    playhead.update(|s| s.buffering = b);
                    Some(Event::Buffering(b))
                }
                "idle-active" => {
                    let b = data.as_bool().unwrap_or(false);
                    playhead.update(|s| s.idle = b);
                    Some(Event::Idle(b))
                }
                "duration" => data.as_f64().map(Event::Duration),
                "volume" => data.as_f64().map(Event::Volume),
                "playlist-pos" => data.as_i64().map(Event::PlaylistPos),
                "audio-device" => data.as_str().map(|s| Event::Device(s.to_string())),
                "audio-device-list" => {
                    let list = data
                        .as_array()?
                        .iter()
                        .filter_map(|d| {
                            Some(AudioDevice {
                                name: d.get("name")?.as_str()?.to_string(),
                                description: d.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
                            })
                        })
                        .collect();
                    Some(Event::Devices(list))
                }
                "audio-codec-name" | "audio-params" => {
                    // Both feed the same "stats for nerds" line; send the params
                    // when they arrive, the codec on its own otherwise.
                    if name == "audio-params" {
                        Some(Event::AudioInfo {
                            codec: String::new(),
                            samplerate: data.get("samplerate").and_then(Value::as_i64).unwrap_or(0),
                            channels: data.get("channels").and_then(Value::as_str).unwrap_or("").to_string(),
                            format: data.get("format").and_then(Value::as_str).unwrap_or("").to_string(),
                        })
                    } else {
                        Some(Event::AudioInfo {
                            codec: data.as_str().unwrap_or("").to_string(),
                            samplerate: -1,
                            channels: String::new(),
                            format: String::new(),
                        })
                    }
                }
                "audio-bitrate" => data.as_f64().map(Event::Bitrate),
                _ => None,
            }
        }
        "file-loaded" => Some(Event::FileLoaded),
        "playback-restart" => Some(Event::Restart),
        "end-file" => Some(Event::EndFile {
            reason: v.get("reason").and_then(Value::as_str).unwrap_or("").to_string(),
            error: v.get("file_error").and_then(Value::as_str).map(String::from),
        }),
        _ => None,
    }
}
