//! Runs blocking work (network, disk) off the GTK thread and hands the result
//! back to it.

use gtk::{gio, glib};

pub fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    glib::MainContext::default().spawn_local(async move {
        if let Ok(v) = gio::spawn_blocking(work).await {
            done(v);
        }
    });
}

/// Like `spawn`, on a thread of its own: for work the listener is waiting
/// on (the stream to play, its lyrics), which must not queue behind a page
/// of cover downloads in the shared pool.
pub fn spawn_now<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    let (tx, rx) = async_channel::bounded(1);
    let spawned = std::thread::Builder::new().name("bc-urgent".into()).spawn(move || {
        let _ = tx.send_blocking(work());
    });
    if spawned.is_err() {
        return;
    }
    glib::MainContext::default().spawn_local(async move {
        if let Ok(v) = rx.recv().await {
            done(v);
        }
    });
}

/// Calls `f` once, `ms` from now, on the GTK thread.
pub fn after(ms: u64, f: impl FnOnce() + 'static) -> glib::SourceId {
    glib::timeout_add_local_once(std::time::Duration::from_millis(ms), f)
}
