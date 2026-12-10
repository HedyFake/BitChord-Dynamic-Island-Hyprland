//! Artwork: fetched on a worker thread, cached on disk and as GPU textures in
//! memory, and handed to pictures without them ever showing a stale cover.

use crate::config::cache_dir;
use crate::task;
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};

const MEMORY_ENTRIES: usize = 240;

type Waiter = Box<dyn FnOnce(Option<gdk::Texture>)>;

#[derive(Default)]
struct Cache {
    textures: HashMap<String, gdk::Texture>,
    order: VecDeque<String>,
    waiting: HashMap<String, Vec<Waiter>>,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

fn disk_path(url: &str) -> std::path::PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut h);
    cache_dir().join("art").join(format!("{:016x}", h.finish()))
}

fn fetch_bytes(url: &str) -> Option<Vec<u8>> {
    let path = disk_path(url);
    if let Ok(b) = std::fs::read(&path) {
        return Some(b);
    }
    let bytes = crate::http::get_bytes(url).ok()?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&path, &bytes);
    Some(bytes)
}

/// Decodes on a worker thread (textures are thread-safe), and squares video
/// thumbnails the way YouTube Music shows them: the middle of a 16:9 frame,
/// or of the 16:9 picture letterboxed inside a 4:3 one.
fn decode(bytes: Vec<u8>) -> Option<gdk::Texture> {
    let t = gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).ok()?;
    let (w, h) = (t.width(), t.height());
    if w <= 0 || h <= 0 || (w - h).abs() <= 2 {
        return Some(t);
    }
    let picture_h = if (w * 3 - h * 4).abs() <= 6 { (w * 9 / 16).min(h) } else { h };
    let side = picture_h.min(w);
    let (x, y) = ((w - side) / 2, (h - side) / 2);
    let stride = w as usize * 4;
    let mut all = vec![0u8; stride * h as usize];
    t.download(&mut all, stride);
    let row = side as usize * 4;
    let mut out = Vec::with_capacity(row * side as usize);
    for r in y..y + side {
        let start = r as usize * stride + x as usize * 4;
        out.extend_from_slice(&all[start..start + row]);
    }
    let bytes = glib::Bytes::from_owned(out);
    Some(gdk::MemoryTexture::new(side, side, gdk::MemoryFormat::B8g8r8a8Premultiplied, &bytes, row).upcast())
}

/// Loads `url` at `size` px and calls `done` with the texture (or `None`).
pub fn load(url: &str, size: u32, done: impl FnOnce(Option<gdk::Texture>) + 'static) {
    let url = crate::ytm::sized_thumb(url, size);
    let hit = CACHE.with(|c| c.borrow().textures.get(&url).cloned());
    if let Some(t) = hit {
        done(Some(t));
        return;
    }
    let first = CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let list = c.waiting.entry(url.clone()).or_default();
        list.push(Box::new(done));
        list.len() == 1
    });
    if !first {
        return;
    }
    let key = url.clone();
    task::spawn(
        move || fetch_bytes(&url).and_then(decode),
        move |texture: Option<gdk::Texture>| {
            let waiters = CACHE.with(|c| {
                let mut c = c.borrow_mut();
                if let Some(t) = &texture {
                    c.textures.insert(key.clone(), t.clone());
                    c.order.push_back(key.clone());
                    while c.order.len() > MEMORY_ENTRIES {
                        if let Some(old) = c.order.pop_front() {
                            c.textures.remove(&old);
                        }
                    }
                }
                c.waiting.remove(&key).unwrap_or_default()
            });
            for w in waiters {
                w(texture.clone());
            }
        },
    );
}

/// Points `picture` at `url`. A picture recycled for another song before its
/// cover arrives keeps the newer request: the stale one is dropped.
pub fn set_picture(picture: &Art, url: Option<&str>, size: u32) {
    let key = url.unwrap_or("").to_string();
    // SAFETY: the key is always stored and read back as a String.
    unsafe { picture.set_data("bc-art-url", key.clone()) };
    let Some(url) = url else {
        picture.set_paintable(None);
        return;
    };
    let weak = picture.downgrade();
    load(url, size, move |t| {
        let Some(p) = weak.upgrade() else { return };
        let current = unsafe { p.data::<String>("bc-art-url").map(|d| d.as_ref().clone()) };
        if current.as_deref() == Some(key.as_str()) {
            p.set_paintable(t.as_ref());
        }
    });
}

/// A square cover with rounded corners, filled cover-style, `size` px.
pub fn picture(size: i32, radius_class: &str) -> Art {
    let a = Art::new(size);
    a.add_css_class("art");
    a.add_css_class(radius_class);
    a
}

mod imp {
    use super::*;
    use gtk::subclass::prelude::*;
    use std::cell::{Cell, OnceCell};

    #[derive(Default)]
    pub struct Art {
        pub picture: OnceCell<gtk::Picture>,
        pub min: Cell<i32>,
        pub max: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Art {
        const NAME: &'static str = "BcArt";
        type Type = super::Art;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("bcart");
        }
    }

    impl ObjectImpl for Art {
        fn constructed(&self) {
            self.parent_constructed();
            let p = gtk::Picture::new();
            p.set_content_fit(gtk::ContentFit::Cover);
            p.set_can_shrink(true);
            p.set_parent(&*self.obj());
            self.obj().set_overflow(gtk::Overflow::Hidden);
            let _ = self.picture.set(p);
        }

        fn dispose(&self) {
            if let Some(p) = self.picture.get() {
                p.unparent();
            }
        }
    }

    impl WidgetImpl for Art {
        // A picture's natural size is its image's (720 px for a big cover),
        // which would widen whatever holds it. This one asks for its own
        // size, and when allowed to grow, stays square.
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let (min, max) = (self.min.get(), self.max.get());
            match orientation {
                gtk::Orientation::Horizontal => (min, max, -1, -1),
                _ => {
                    let side = if for_size > 0 { for_size.clamp(min, max) } else { max };
                    (side, side, -1, -1)
                }
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(p) = self.picture.get() {
                p.allocate(width, height, baseline, None);
            }
        }
    }
}

glib::wrapper! {
    pub struct Art(ObjectSubclass<imp::Art>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Art {
    pub fn new(size: i32) -> Art {
        let a: Art = glib::Object::new();
        // Never stretched taller than wide by a tall row or button.
        a.set_valign(gtk::Align::Center);
        a.imp().min.set(size);
        a.imp().max.set(size);
        a
    }

    /// Lets the cover grow to `max` px (still square) when there is room.
    pub fn set_max_size(&self, max: i32) {
        self.imp().max.set(max.max(self.imp().min.get()));
        self.queue_resize();
    }

    pub fn set_paintable(&self, p: Option<&gdk::Texture>) {
        if let Some(pic) = self.imp().picture.get() {
            pic.set_paintable(p);
        }
    }
}

use gtk::subclass::prelude::ObjectSubclassIsExt;
