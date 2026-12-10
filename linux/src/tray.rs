//! The tray icon (StatusNotifierItem), which waybar's tray module shows.

use crate::mpris::Command;
use gtk::{gdk_pixbuf, gio, glib};
use ksni::blocking::TrayMethods;

pub static ICON_PNG: &[u8] = include_bytes!("../../desktopApp/packaging/icons/AppIcon.png");

struct BitTray {
    tx: async_channel::Sender<Command>,
    icons: Vec<ksni::Icon>,
    playing: bool,
    title: String,
    artist: String,
    floating: bool,
    floating_locked: bool,
}

impl ksni::Tray for BitTray {
    fn id(&self) -> String {
        "bitchord".into()
    }
    fn title(&self) -> String {
        "BitChord".into()
    }
    fn icon_name(&self) -> String {
        crate::APP_ID.into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icons.clone()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: if self.title.is_empty() { "BitChord".into() } else { self.title.clone() },
            description: self.artist.clone(),
            ..Default::default()
        }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send_blocking(Command::ToggleWindow);
    }
    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send_blocking(Command::PlayPause);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::{CheckmarkItem, StandardItem};
        let item = |label: &str, cmd: Command| -> ksni::MenuItem<Self> {
            StandardItem {
                label: label.into(),
                activate: Box::new(move |t: &mut Self| {
                    let _ = t.tx.send_blocking(cmd.clone());
                }),
                ..Default::default()
            }
            .into()
        };
        vec![
            item("Tampilkan / Sembunyikan", Command::ToggleWindow),
            ksni::MenuItem::Separator,
            item(if self.playing { "Jeda" } else { "Putar" }, Command::PlayPause),
            item("Berikutnya", Command::Next),
            item("Sebelumnya", Command::Previous),
            ksni::MenuItem::Separator,
            CheckmarkItem {
                label: "Lirik mengambang".into(),
                checked: self.floating,
                activate: Box::new(|t: &mut Self| {
                    let _ = t.tx.send_blocking(Command::ToggleFloatingLyrics);
                }),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Kunci lirik (klik tembus)".into(),
                checked: self.floating_locked,
                enabled: self.floating,
                activate: Box::new(|t: &mut Self| {
                    let _ = t.tx.send_blocking(Command::ToggleFloatingLock);
                }),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            item("Keluar", Command::Quit),
        ]
    }
}

fn icons() -> Vec<ksni::Icon> {
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_static(ICON_PNG));
    let Ok(pixbuf) = gdk_pixbuf::Pixbuf::from_stream(&stream, None::<&gio::Cancellable>) else { return vec![] };
    [22, 32, 48, 64]
        .iter()
        .filter_map(|&size| {
            let p = pixbuf.scale_simple(size, size, gdk_pixbuf::InterpType::Bilinear)?;
            let p = if p.has_alpha() { p } else { p.add_alpha(false, 0, 0, 0).ok()? };
            let bytes = p.read_pixel_bytes();
            let stride = p.rowstride() as usize;
            let mut data = Vec::with_capacity((size * size * 4) as usize);
            for y in 0..size as usize {
                for x in 0..size as usize {
                    let i = y * stride + x * 4;
                    let (r, g, b, a) = (bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]);
                    data.extend_from_slice(&[a, r, g, b]);
                }
            }
            Some(ksni::Icon { width: size, height: size, data })
        })
        .collect()
}

pub struct Tray {
    handle: ksni::blocking::Handle<BitTray>,
}

impl Tray {
    pub fn start(tx: async_channel::Sender<Command>) -> Option<Tray> {
        let tray = BitTray {
            tx,
            icons: icons(),
            playing: false,
            title: String::new(),
            artist: String::new(),
            floating: false,
            floating_locked: false,
        };
        match tray.spawn() {
            Ok(handle) => Some(Tray { handle }),
            Err(e) => {
                eprintln!("[tray] not available: {e}");
                None
            }
        }
    }

    pub fn update(&self, playing: bool, title: &str, artist: &str) {
        let (title, artist) = (title.to_string(), artist.to_string());
        self.handle.update(move |t| {
            t.playing = playing;
            t.title = title;
            t.artist = artist;
        });
    }

    pub fn set_floating(&self, on: bool, locked: bool) {
        self.handle.update(move |t| {
            t.floating = on;
            t.floating_locked = locked;
        });
    }

    pub fn stop(&self) {
        let _ = self.handle.shutdown();
    }
}
