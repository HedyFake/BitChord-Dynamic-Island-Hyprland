//! Bakes an rpath to gtk4-layer-shell into the binary when the library lives
//! outside the system library path (e.g. built from source into ~/.local), so
//! the app starts without LD_LIBRARY_PATH.
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=PKG_CONFIG_PATH");
    let out = Command::new("pkg-config")
        .args(["--variable=libdir", "gtk4-layer-shell-0"])
        .output();
    if let Ok(out) = out {
        let dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let system = dir.is_empty() || dir.starts_with("/usr/lib") || dir == "/lib" || dir.starts_with("/lib/");
        if !system {
            println!("cargo:rustc-link-arg=-Wl,-rpath,{dir}");
        }
    }
}
