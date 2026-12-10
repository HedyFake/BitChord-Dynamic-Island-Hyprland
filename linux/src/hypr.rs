//! Hyprland IPC. Wayland never tells a client where its window is on screen;
//! Hyprland's socket does, which is what lets the morph start from the real
//! window and land on the real island.

use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

fn socket() -> Option<PathBuf> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)?;
    let p = runtime.join("hypr").join(sig).join(".socket.sock");
    p.exists().then_some(p)
}

pub fn available() -> bool {
    socket().is_some()
}

fn request(cmd: &str) -> Option<String> {
    let mut s = UnixStream::connect(socket()?).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(400))).ok()?;
    s.write_all(cmd.as_bytes()).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

fn json(cmd: &str) -> Option<Value> {
    serde_json::from_str(&request(cmd)?).ok()
}

/// A rectangle in the monitor's logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug)]
pub struct Monitor {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub focused: bool,
    /// Space bars (waybar) reserve at the top.
    pub reserved_top: f64,
}

pub fn monitors() -> Vec<Monitor> {
    let Some(Value::Array(list)) = json("j/monitors") else { return vec![] };
    list.iter()
        .filter_map(|m| {
            let scale = m.get("scale").and_then(Value::as_f64).unwrap_or(1.0).max(0.1);
            let rotated = m.get("transform").and_then(Value::as_i64).unwrap_or(0) % 2 == 1;
            let (pw, ph) = (
                m.get("width").and_then(Value::as_f64)?,
                m.get("height").and_then(Value::as_f64)?,
            );
            let (pw, ph) = if rotated { (ph, pw) } else { (pw, ph) };
            Some(Monitor {
                name: m.get("name")?.as_str()?.to_string(),
                x: m.get("x").and_then(Value::as_f64).unwrap_or(0.0),
                y: m.get("y").and_then(Value::as_f64).unwrap_or(0.0),
                w: pw / scale,
                h: ph / scale,
                focused: m.get("focused").and_then(Value::as_bool).unwrap_or(false),
                reserved_top: m
                    .get("reserved")
                    .and_then(Value::as_array)
                    .and_then(|r| r.get(1))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0),
            })
        })
        .collect()
}

/// The pointer in global layout coordinates. Wayland only reports it
/// relative to our own surfaces, which move while one is being dragged.
pub fn cursor_pos() -> Option<(f64, f64)> {
    let v = json("j/cursorpos")?;
    Some((v.get("x")?.as_f64()?, v.get("y")?.as_f64()?))
}

pub fn focused_monitor() -> Option<String> {
    monitors().into_iter().find(|m| m.focused).map(|m| m.name)
}

/// Our main window's rectangle, relative to the monitor it is on, and that
/// monitor's name.
pub fn our_window(class: &str) -> Option<(Rect, String)> {
    let pid = std::process::id() as i64;
    let Value::Array(clients) = json("j/clients")? else { return None };
    let monitors = monitors();
    clients.iter().find_map(|c| {
        if c.get("pid").and_then(Value::as_i64) != Some(pid) {
            return None;
        }
        if c.get("class").and_then(Value::as_str) != Some(class) {
            return None;
        }
        if c.get("mapped").and_then(Value::as_bool) == Some(false) || c.get("hidden").and_then(Value::as_bool) == Some(true) {
            return None;
        }
        let at = c.get("at")?.as_array()?;
        let size = c.get("size")?.as_array()?;
        let (gx, gy) = (at.first()?.as_f64()?, at.get(1)?.as_f64()?);
        let (w, h) = (size.first()?.as_f64()?, size.get(1)?.as_f64()?);
        let mon = monitors
            .iter()
            .find(|m| gx + w / 2.0 >= m.x && gx + w / 2.0 < m.x + m.w && gy + h / 2.0 >= m.y && gy + h / 2.0 < m.y + m.h)
            .or_else(|| monitors.first())?;
        Some((Rect { x: gx - mon.x, y: gy - mon.y, w, h }, mon.name.clone()))
    })
}

/// Where the island surface sits (below waybar, say): its top edge relative to
/// `monitor`. Read from the live layer when it is mapped, otherwise worked out
/// from the space bars reserve plus the island's margin.
pub fn island_top(monitor: &str) -> Option<f64> {
    let monitors = monitors();
    let mon = monitors.iter().find(|m| m.name == monitor);
    if let Some(layers) = json("j/layers") {
        if let Some(v) = layers.get(monitor) {
            for list in v.get("levels").and_then(Value::as_object).map(|m| m.values().collect::<Vec<_>>()).unwrap_or_default() {
                for l in list.as_array().into_iter().flatten() {
                    if l.get("namespace").and_then(Value::as_str) == Some(crate::ui::island::NAMESPACE) {
                        if let Some(y) = l.get("y").and_then(Value::as_f64) {
                            return Some(y - mon.map(|m| m.y).unwrap_or(0.0));
                        }
                    }
                }
            }
        }
    }
    mon.map(|m| m.reserved_top + crate::ui::island::TOP_OFFSET as f64)
}

/// Is the window floating, fullscreen or maximised? The morph only flies
/// from a window that is a plain floating/tiled rectangle.
pub fn our_window_fullscreen(class: &str) -> bool {
    let pid = std::process::id() as i64;
    let Some(Value::Array(clients)) = json("j/clients") else { return false };
    clients.iter().any(|c| {
        c.get("pid").and_then(Value::as_i64) == Some(pid)
            && c.get("class").and_then(Value::as_str) == Some(class)
            && c.get("fullscreen").and_then(Value::as_i64).unwrap_or(0) > 0
    })
}
