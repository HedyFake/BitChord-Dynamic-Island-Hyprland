#!/usr/bin/env bash
# Builds BitChord for Linux. gtk4-layer-shell may live in ~/.local (built from
# source) rather than the system prefix; build.rs bakes its rpath into the binary.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
export PKG_CONFIG_PATH="$HOME/.local/lib/pkgconfig:$HOME/.local/lib/x86_64-linux-gnu/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
cargo build --release "$@"
echo "Built: $(pwd)/target/release/bitchord"
