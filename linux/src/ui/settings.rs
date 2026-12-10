//! The settings page.

use crate::config::Settings;
use crate::ytm::Quality;
use adw::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

pub const HYPR_RULES: &str = include_str!("../../hyprland/bitchord.lua");

fn switch(title: &str, subtitle: &str, value: bool, on: impl Fn(bool) + 'static) -> adw::SwitchRow {
    let r = adw::SwitchRow::new();
    r.set_title(title);
    if !subtitle.is_empty() {
        r.set_subtitle(subtitle);
    }
    r.set_active(value);
    r.connect_active_notify(move |r| on(r.is_active()));
    r
}

/// `changed` runs after every edit, once the new settings are saved. Also
/// returns a function that puts settings changed elsewhere (the island, the
/// tray, the floating lyrics' own toolbar) back on this page's rows.
pub fn page(settings: Rc<RefCell<Settings>>, changed: Rc<dyn Fn()>) -> (gtk::Widget, Rc<dyn Fn(&Settings)>) {
    let page = adw::PreferencesPage::new();
    page.add_css_class("settings-page");

    let edit = {
        let settings = settings.clone();
        let changed = changed.clone();
        move |f: &dyn Fn(&mut Settings)| {
            f(&mut settings.borrow_mut());
            settings.borrow().save();
            changed();
        }
    };
    let edit = Rc::new(edit);
    let s = settings.borrow().clone();

    // ── Mode Poni ────────────────────────────────────────────────────────
    let island = adw::PreferencesGroup::new();
    island.set_title("Mode Poni (Dynamic Island)");
    island.set_description(Some("Pil lirik melayang di atas-tengah layar saat jendela utama disembunyikan. Arahkan kursor untuk kontrol, klik untuk membuka jendela."));
    let e = edit.clone();
    island.add(&switch("Mode Poni", "Menutup jendela memorf-kannya menjadi poni", s.island_enabled, move |v| e(&|s| s.island_enabled = v)));
    let e = edit.clone();
    let island_lyrics = switch("Lirik di poni", "Tampilkan baris lirik yang sedang dinyanyikan", s.island_lyrics, move |v| e(&|s| s.island_lyrics = v));
    island.add(&island_lyrics);
    let e = edit.clone();
    let pinned = switch(
        "Sematkan poni",
        "Poni tetap terbuka sebagai kartu besar, mengambang di atas aplikasi lain (juga lewat tombol pin di poni)",
        s.island_pinned,
        move |v| e(&|s| s.island_pinned = v),
    );
    island.add(&pinned);
    let monitors = super::island::monitors();
    let names: Vec<String> = std::iter::once("Otomatis (monitor yang aktif)".to_string()).chain(monitors.iter().map(|m| m.1.clone())).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let combo = adw::ComboRow::new();
    combo.set_title("Monitor poni");
    combo.set_model(Some(&gtk::StringList::new(&refs)));
    let selected = s.island_monitor.as_ref().and_then(|c| monitors.iter().position(|m| &m.0 == c)).map(|i| i + 1).unwrap_or(0);
    combo.set_selected(selected as u32);
    let e = edit.clone();
    combo.connect_selected_notify(move |c| {
        let i = c.selected() as usize;
        let value = if i == 0 { None } else { monitors.get(i - 1).map(|m| m.0.clone()) };
        e(&|s| s.island_monitor = value.clone());
    });
    island.add(&combo);
    page.add(&island);

    // ── Floating lyrics ──────────────────────────────────────────────────
    let float = adw::PreferencesGroup::new();
    float.set_title("Lirik mengambang");
    float.set_description(Some(
        "Baris lirik yang sedang dinyanyikan, mengambang di atas semua aplikasi. Arahkan kursor ke lirik untuk toolbar, seret untuk memindahkan, scroll untuk memperbesar/memperkecil.",
    ));
    let e = edit.clone();
    let float_on = switch("Lirik mengambang", "Tampilkan lirik di atas aplikasi lain", s.float_lyrics, move |v| e(&|s| s.float_lyrics = v));
    float.add(&float_on);
    let e = edit.clone();
    let float_lock = switch(
        "Kunci (klik tembus)",
        "Lirik tidak bisa disentuh: klik langsung ke aplikasi di bawahnya",
        s.float_lyrics_locked,
        move |v| e(&|s| s.float_lyrics_locked = v),
    );
    float.add(&float_lock);
    let transparency = adw::SpinRow::with_range(0.0, 100.0, 5.0);
    transparency.set_title("Transparansi latar (%)");
    transparency.set_subtitle("100% = hanya lirik, tanpa latar belakang");
    transparency.set_value(((1.0 - s.float_lyrics_bg) * 100.0).round());
    let e = edit.clone();
    transparency.connect_value_notify(move |r| {
        let v = (1.0 - r.value() / 100.0).clamp(0.0, 1.0);
        e(&|s| s.float_lyrics_bg = v);
    });
    float.add(&transparency);
    let size = adw::SpinRow::with_range(super::floating::FONT_MIN, super::floating::FONT_MAX, 2.0);
    size.set_title("Ukuran lirik (px)");
    size.set_subtitle("Juga dengan A− / A+ di toolbar, atau scroll di atas lirik");
    size.set_value(s.float_lyrics_font);
    let e = edit.clone();
    size.connect_value_notify(move |r| {
        let v = r.value();
        e(&|s| s.float_lyrics_font = v);
    });
    float.add(&size);
    let e = edit.clone();
    let float_next = switch("Baris berikutnya", "Tampilkan baris selanjutnya, lebih kecil, di bawahnya", s.float_lyrics_next, move |v| e(&|s| s.float_lyrics_next = v));
    float.add(&float_next);
    let reset = adw::ActionRow::new();
    reset.set_title("Posisi");
    reset.set_subtitle("Kembalikan ke tengah bawah layar");
    let reset_btn = gtk::Button::with_label("Atur ulang");
    reset_btn.set_valign(gtk::Align::Center);
    let e = edit.clone();
    reset_btn.connect_clicked(move |_| e(&|s| s.float_lyrics_pos = None));
    reset.add_suffix(&reset_btn);
    float.add(&reset);
    page.add(&float);

    // ── Appearance ───────────────────────────────────────────────────────
    let look = adw::PreferencesGroup::new();
    look.set_title("Tampilan &amp; animasi");
    let e = edit.clone();
    look.add(&switch("Latar mesh animasi", "Gradasi warna dari sampul di layar sedang diputar", s.mesh_background, move |v| e(&|s| s.mesh_background = v)));
    let e = edit.clone();
    look.add(&switch("Mesh selalu bergerak", "Blob terus berputar, bukan diam setelah lagu berganti", s.mesh_always_moving, move |v| e(&|s| s.mesh_always_moving = v)));
    let e = edit.clone();
    look.add(&switch("Blur lirik", "Baris yang jauh dari baris aktif diburamkan", s.lyrics_blur, move |v| e(&|s| s.lyrics_blur = v)));
    let e = edit.clone();
    look.add(&switch("Glow kata", "Kilau di belakang kata yang ditahan panjang", s.lyrics_glow, move |v| e(&|s| s.lyrics_glow = v)));
    let offset = adw::SpinRow::with_range(-3000.0, 3000.0, 50.0);
    offset.set_title("Offset lirik (ms)");
    offset.set_subtitle("Positif = lirik lebih awal");
    offset.set_value(s.lyrics_offset_ms as f64);
    let e = edit.clone();
    offset.connect_value_notify(move |r| {
        let v = r.value() as i64;
        e(&|s| s.lyrics_offset_ms = v);
    });
    look.add(&offset);
    page.add(&look);

    // ── Audio ────────────────────────────────────────────────────────────
    let audio = adw::PreferencesGroup::new();
    audio.set_title("Audio");
    let q = adw::ComboRow::new();
    q.set_title("Kualitas audio");
    q.set_model(Some(&gtk::StringList::new(&["Tinggi (Opus ~160 kbps)", "Sedang (~70 kbps)", "Rendah (~50 kbps, hemat data)"])));
    q.set_selected(match s.audio_quality {
        Quality::High => 0,
        Quality::Medium => 1,
        Quality::Low => 2,
    });
    let e = edit.clone();
    q.connect_selected_notify(move |c| {
        let v = match c.selected() {
            0 => Quality::High,
            1 => Quality::Medium,
            _ => Quality::Low,
        };
        e(&|s| s.audio_quality = v);
    });
    audio.add(&q);
    let e = edit.clone();
    audio.add(&switch("Normalisasi volume", "Samakan kenyaringan antarlagu memakai data YouTube", s.normalize_volume, move |v| e(&|s| s.normalize_volume = v)));
    let e = edit.clone();
    audio.add(&switch("Putar otomatis", "Lanjutkan dengan radio saat antrean habis", s.autoplay, move |v| e(&|s| s.autoplay = v)));
    page.add(&audio);

    // ── Misc ─────────────────────────────────────────────────────────────
    let misc = adw::PreferencesGroup::new();
    misc.set_title("Lainnya");
    let e = edit.clone();
    misc.add(&switch("Ikon baki", "Ikon di tray waybar (berlaku setelah aplikasi dibuka ulang)", s.tray_icon, move |v| e(&|s| s.tray_icon = v)));
    let e = edit.clone();
    misc.add(&switch("Tutup ke baki/poni", "Menutup jendela tidak menghentikan musik", s.close_to_tray, move |v| e(&|s| s.close_to_tray = v)));
    page.add(&misc);

    // ── Hyprland ─────────────────────────────────────────────────────────
    let hypr = adw::PreferencesGroup::new();
    hypr.set_title("Hyprland");
    let detected = crate::hypr::available();
    hypr.set_description(Some(if detected {
        "Hyprland terdeteksi. Aturan di bawah menyalakan blur di poni dan mematikan animasi ganda saat morph."
    } else {
        "Hyprland tidak terdeteksi; morph memakai posisi tengah layar."
    }));
    let copy = adw::ActionRow::new();
    copy.set_title("Aturan Hyprland (Lua)");
    copy.set_subtitle("Salin, lalu tempel ke ~/.config/hypr/UserConfigs/user_layer_rules.lua");
    let btn = gtk::Button::with_label("Salin");
    btn.set_valign(gtk::Align::Center);
    btn.connect_clicked(|b| {
        b.clipboard().set_text(HYPR_RULES);
        b.set_label("Tersalin ✓");
    });
    copy.add_suffix(&btn);
    hypr.add(&copy);
    page.add(&hypr);

    // ── About ────────────────────────────────────────────────────────────
    let about = adw::PreferencesGroup::new();
    about.set_title("Tentang");
    let row = adw::ActionRow::new();
    row.set_title(&format!("BitChord untuk Linux {}", env!("CARGO_PKG_VERSION")));
    row.set_subtitle("Port Rust/GTK4 dari BitChord-Dynamic-Island · GPL-3.0 · lirik dari LRCLIB");
    about.add(&row);
    page.add(&about);

    let sync: Rc<dyn Fn(&Settings)> = Rc::new(move |s: &Settings| {
        // Only rows whose value differs are touched, so this never loops.
        for (row, v) in [
            (&island_lyrics, s.island_lyrics),
            (&pinned, s.island_pinned),
            (&float_on, s.float_lyrics),
            (&float_lock, s.float_lyrics_locked),
            (&float_next, s.float_lyrics_next),
        ] {
            if row.is_active() != v {
                row.set_active(v);
            }
        }
        let t = ((1.0 - s.float_lyrics_bg) * 100.0).round();
        if (transparency.value() - t).abs() > 0.5 {
            transparency.set_value(t);
        }
        if (size.value() - s.float_lyrics_font).abs() > 0.5 {
            size.set_value(s.float_lyrics_font);
        }
    });
    (page.upcast(), sync)
}
