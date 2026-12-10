//! The interface: the main window and its pages, the now-playing view, the
//! Dynamic Island and the morph between them.

pub mod canvas;
pub mod floating;
pub mod island;
pub mod lyrics_view;
pub mod mesh;
pub mod morph;
pub mod settings;
pub mod window;

use crate::art;
use crate::model::{format_time, Item, Link, LinkKind, Section, SectionLayout, Song};
use crate::mpv::AudioDevice;
use crate::player::Player;
use gtk::prelude::*;
use gtk::{gio, glib, pango};
use std::rc::Rc;

/// What a click on an item asks the window to do.
pub trait Navigator {
    fn open_link(&self, link: &Link);
    fn player(&self) -> Rc<Player>;
}

/// Developer aid: renders `window` as it is drawn now (its own pixels only,
/// on transparency) into a PNG.
pub fn save_png(window: &gtk::Window, path: &std::path::Path) {
    let Some(child) = window.child() else { return };
    let Some(renderer) = window.renderer() else { return };
    let (w, h) = (child.width() as f64, child.height() as f64);
    if w < 1.0 || h < 1.0 {
        return;
    }
    let image = gtk::WidgetPaintable::new(Some(&child)).current_image();
    let snap = gtk::Snapshot::new();
    image.snapshot(&snap, w, h);
    let Some(node) = snap.to_node() else { return };
    let texture = renderer.render_texture(&node, None);
    if let Err(e) = texture.save_to_png(path) {
        eprintln!("[debug] {}: {e}", path.display());
    }
}

pub fn output_label(d: &AudioDevice) -> String {
    match d.name.as_str() {
        "auto" => "Otomatis (bawaan sistem)".into(),
        "pipewire" => "PipeWire (bawaan)".into(),
        "pulse" => "PulseAudio (bawaan)".into(),
        _ => {
            let desc = d.description.trim();
            if desc.is_empty() { d.name.clone() } else { desc.to_string() }
        }
    }
}

pub fn label(text: &str, class: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.0);
    l.set_ellipsize(pango::EllipsizeMode::End);
    if !class.is_empty() {
        l.add_css_class(class);
    }
    l
}

pub fn icon_button(icon: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.set_tooltip_text(Some(tip));
    b.add_css_class("flat");
    b.add_css_class("icon-button");
    b
}

/// The right-click / "⋮" menu every song row and card shares.
fn song_menu(nav: &Rc<dyn Navigator>, song: &Song, anchor: &impl IsA<gtk::Widget>) -> gtk::PopoverMenu {
    let menu = gio::Menu::new();
    menu.append(Some("Putar berikutnya"), Some("song.next"));
    menu.append(Some("Tambah ke antrean"), Some("song.queue"));
    menu.append(Some("Mulai radio"), Some("song.radio"));
    menu.append(Some("Salin tautan"), Some("song.copy"));
    let group = gio::SimpleActionGroup::new();
    let add = |name: &str, f: Box<dyn Fn()>| {
        let a = gio::SimpleAction::new(name, None);
        a.connect_activate(move |_, _| f());
        group.add_action(&a);
    };
    let (p, s) = (nav.player(), song.clone());
    add("next", Box::new(move || p.add_next(s.clone())));
    let (p, s) = (nav.player(), song.clone());
    add("queue", Box::new(move || p.add_to_queue(s.clone())));
    let (p, s) = (nav.player(), song.clone());
    add("radio", Box::new(move || p.play_song(s.clone())));
    let id = song.id.clone();
    let w = anchor.as_ref().clone();
    add(
        "copy",
        Box::new(move || {
            w.clipboard().set_text(&format!("https://music.youtube.com/watch?v={id}"));
        }),
    );
    anchor.as_ref().insert_action_group("song", Some(&group));
    let pop = gtk::PopoverMenu::from_model(Some(&menu));
    pop.set_parent(anchor.as_ref());
    pop.set_has_arrow(false);
    pop
}

fn attach_context_menu(nav: &Rc<dyn Navigator>, song: &Song, widget: &impl IsA<gtk::Widget>) {
    let click = gtk::GestureClick::new();
    click.set_button(3);
    let nav = nav.clone();
    let song = song.clone();
    let w = widget.as_ref().clone();
    click.connect_pressed(move |g, _, x, y| {
        g.set_state(gtk::EventSequenceState::Claimed);
        let pop = song_menu(&nav, &song, &w);
        pop.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        pop.connect_closed(|p| {
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        pop.popup();
    });
    widget.as_ref().add_controller(click);
}

/// A row in a song list: cover, title, artists · album, duration.
pub fn song_row(nav: &Rc<dyn Navigator>, song: &Song, index: Option<usize>, on_play: Rc<dyn Fn()>) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("song-row");
    if let Some(i) = index {
        let n = label(&format!("{}", i + 1), "row-index");
        n.set_width_chars(2);
        n.set_xalign(1.0);
        row.append(&n);
    }
    let pic = art::picture(46, "radius-6");
    art::set_picture(&pic, song.thumb.as_deref(), 120);
    row.append(&pic);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.set_valign(gtk::Align::Center);
    col.set_hexpand(true);
    col.append(&label(&song.title, "row-title"));
    let sub = match &song.album {
        Some(a) if !a.is_empty() && !song.artists.is_empty() => format!("{} • {a}", song.artists),
        _ => song.artists.clone(),
    };
    col.append(&label(&sub, "row-subtitle"));
    row.append(&col);
    if let Some(d) = song.duration_ms {
        let l = label(&format_time(d), "row-duration");
        l.set_valign(gtk::Align::Center);
        row.append(&l);
    }
    let more = icon_button("view-more-symbolic", "Lainnya");
    more.set_valign(gtk::Align::Center);
    {
        let nav = nav.clone();
        let song = song.clone();
        more.connect_clicked(move |b| {
            let pop = song_menu(&nav, &song, b);
            pop.connect_closed(|p| {
                let p = p.clone();
                glib::idle_add_local_once(move || p.unparent());
            });
            pop.popup();
        });
    }
    row.append(&more);

    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("row-button");
    button.set_child(Some(&row));
    button.connect_clicked(move |_| on_play());
    attach_context_menu(nav, song, &button);
    button.upcast()
}

/// A carousel card: square cover (round for artists), title, subtitle.
pub fn card(nav: &Rc<dyn Navigator>, item: &Item) -> gtk::Widget {
    let (title, subtitle, thumb, round) = match item {
        Item::Song(s) => (s.title.clone(), s.artists.clone(), s.thumb.clone(), false),
        Item::Link(l) => (l.title.clone(), l.subtitle.clone(), l.thumb.clone(), l.kind == LinkKind::Artist),
    };
    let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
    col.add_css_class("card");
    let pic = art::picture(168, if round { "radius-round" } else { "radius-10" });
    art::set_picture(&pic, thumb.as_deref(), 320);
    col.append(&pic);
    let t = label(&title, "card-title");
    t.set_max_width_chars(18);
    t.set_width_chars(18);
    col.append(&t);
    let st = label(&subtitle, "card-subtitle");
    st.set_max_width_chars(18);
    st.set_width_chars(18);
    col.append(&st);
    let b = gtk::Button::new();
    b.add_css_class("flat");
    b.add_css_class("card-button");
    b.set_child(Some(&col));
    let nav2 = nav.clone();
    let item2 = item.clone();
    b.connect_clicked(move |_| match &item2 {
        Item::Song(s) => nav2.player().play_song(s.clone()),
        Item::Link(l) => nav2.open_link(l),
    });
    if let Item::Song(s) = item {
        attach_context_menu(nav, s, &b);
    }
    b.upcast()
}

/// One section of a page: a titled song list or a carousel of cards.
pub fn section(nav: &Rc<dyn Navigator>, s: &Section, queue_context: Option<Rc<Vec<Song>>>) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    b.add_css_class("section");
    if !s.title.is_empty() {
        b.append(&label(&s.title, "section-title"));
    }
    match s.layout {
        SectionLayout::List => {
            let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let songs: Rc<Vec<Song>> = queue_context.unwrap_or_else(|| {
                Rc::new(s.items.iter().filter_map(|i| if let Item::Song(x) = i { Some(x.clone()) } else { None }).collect())
            });
            let numbered = s.title.is_empty();
            for item in s.items.iter().take(60) {
                match item {
                    Item::Song(song) => {
                        let idx = songs.iter().position(|x| x.id == song.id);
                        let nav2 = nav.clone();
                        let songs2 = songs.clone();
                        let song2 = song.clone();
                        let play: Rc<dyn Fn()> = Rc::new(move || {
                            // A list that is a real collection plays as a queue;
                            // a loose result starts that song's radio.
                            match idx {
                                Some(i) if numbered => nav2.player().play_queue((*songs2).clone(), i),
                                _ => nav2.player().play_song(song2.clone()),
                            }
                        });
                        list.append(&song_row(nav, song, if numbered { idx } else { None }, play));
                    }
                    Item::Link(l) => list.append(&link_row(nav, l)),
                }
            }
            b.append(&list);
        }
        SectionLayout::Carousel => {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 14);
            for item in s.items.iter().take(30) {
                row.append(&card(nav, item));
            }
            let sc = gtk::ScrolledWindow::new();
            sc.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
            sc.set_child(Some(&row));
            sc.add_css_class("carousel");
            // Vertical wheel scrolls the carousel sideways, as on the desktop build.
            let ctl = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
            let sc2 = sc.clone();
            ctl.connect_scroll(move |_, _, dy| {
                let adj = sc2.hadjustment();
                if adj.upper() - adj.page_size() <= 0.0 {
                    return glib::Propagation::Proceed;
                }
                adj.set_value(adj.value() + dy * 60.0);
                glib::Propagation::Stop
            });
            sc.add_controller(ctl);
            b.append(&sc);
        }
    }
    b.upcast()
}

fn link_row(nav: &Rc<dyn Navigator>, l: &Link) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("song-row");
    let pic = art::picture(46, if l.kind == LinkKind::Artist { "radius-round" } else { "radius-6" });
    art::set_picture(&pic, l.thumb.as_deref(), 120);
    row.append(&pic);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.set_valign(gtk::Align::Center);
    col.set_hexpand(true);
    col.append(&label(&l.title, "row-title"));
    col.append(&label(&l.subtitle, "row-subtitle"));
    row.append(&col);
    let chevron = gtk::Image::from_icon_name("go-next-symbolic");
    chevron.add_css_class("dim");
    row.append(&chevron);
    let b = gtk::Button::new();
    b.add_css_class("flat");
    b.add_css_class("row-button");
    b.set_child(Some(&row));
    let nav = nav.clone();
    let l = l.clone();
    b.connect_clicked(move |_| nav.open_link(&l));
    b.upcast()
}

pub fn clear(container: &gtk::Box) {
    while let Some(c) = container.first_child() {
        container.remove(&c);
    }
}

pub fn spinner_page(text: &str) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 12);
    b.set_valign(gtk::Align::Center);
    b.set_halign(gtk::Align::Center);
    b.set_vexpand(true);
    let sp = gtk::Spinner::new();
    sp.set_spinning(true);
    sp.set_size_request(32, 32);
    b.append(&sp);
    b.append(&label(text, "dim"));
    b.upcast()
}

pub fn message_page(icon: &str, title: &str, text: &str) -> gtk::Widget {
    let st = adw::StatusPage::new();
    st.set_icon_name(Some(icon));
    st.set_title(title);
    st.set_description(Some(text));
    st.set_vexpand(true);
    st.upcast()
}
