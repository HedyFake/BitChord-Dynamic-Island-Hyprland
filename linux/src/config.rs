//! Settings and the saved session, as JSON under the XDG config/state dirs.

use crate::model::Song;
use crate::ytm::Quality;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback))
        .join("bitchord")
}

pub fn config_dir() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
}

pub fn cache_dir() -> PathBuf {
    xdg("XDG_CACHE_HOME", ".cache")
}

pub fn state_dir() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Mode Poni (Dynamic Island): on by default, as in the Windows build since 1.9.1.
    pub island_enabled: bool,
    /// Connector name of the island's monitor ("eDP-1"); none means the focused one.
    pub island_monitor: Option<String>,
    /// Whether the island shows the lyric line.
    pub island_lyrics: bool,
    /// Keep the island open as the big card, floating over other apps.
    pub island_pinned: bool,
    /// Floating lyrics: the sung line on its own layer above every app.
    pub float_lyrics: bool,
    /// Clicks go through the floating lyrics to the apps below.
    pub float_lyrics_locked: bool,
    /// Size of the floating lyric line, in px.
    pub float_lyrics_font: f64,
    /// Opacity of the backdrop behind the floating lyrics, 0–1 (0 = lyrics only).
    pub float_lyrics_bg: f64,
    /// Show the next line under the one being sung.
    pub float_lyrics_next: bool,
    /// Where the floating lyrics sit: centre x and top y on the monitor, in px.
    pub float_lyrics_pos: Option<(f64, f64)>,
    /// The animated artwork mesh behind the now-playing view.
    pub mesh_background: bool,
    /// Keep the mesh orbiting instead of settling after each track change.
    pub mesh_always_moving: bool,
    /// Blur on lyric lines away from the one being sung.
    pub lyrics_blur: bool,
    /// The bloom behind long-held words.
    pub lyrics_glow: bool,
    pub lyrics_offset_ms: i64,
    pub audio_quality: Quality,
    pub volume: f64,
    pub tray_icon: bool,
    /// Closing the window hides it to the tray/island instead of quitting.
    pub close_to_tray: bool,
    pub audio_device: Option<String>,
    pub autoplay: bool,
    pub normalize_volume: bool,
    pub window_width: i32,
    pub window_height: i32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            island_enabled: true,
            island_monitor: None,
            island_lyrics: true,
            island_pinned: false,
            float_lyrics: true,
            float_lyrics_locked: false,
            float_lyrics_font: 30.0,
            float_lyrics_bg: 0.0,
            float_lyrics_next: true,
            float_lyrics_pos: None,
            mesh_background: true,
            mesh_always_moving: false,
            lyrics_blur: true,
            lyrics_glow: true,
            lyrics_offset_ms: 0,
            audio_quality: Quality::High,
            volume: 80.0,
            tray_icon: true,
            close_to_tray: true,
            audio_device: None,
            autoplay: true,
            normalize_volume: true,
            window_width: 1220,
            window_height: 780,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read(config_dir().join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        write_json(&config_dir().join("settings.json"), self);
    }
}

/// The queue as it was when the app last closed, restored paused at start.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub queue: Vec<Song>,
    pub index: usize,
    pub position_ms: u64,
    pub recent_searches: Vec<String>,
}

impl Session {
    pub fn load() -> Self {
        std::fs::read(state_dir().join("session.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        write_json(&state_dir().join("session.json"), self);
    }
}

fn write_json<T: Serialize>(path: &std::path::Path, value: &T) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec_pretty(value) {
        // Write-then-rename, so a crash mid-write never leaves half a file.
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}
