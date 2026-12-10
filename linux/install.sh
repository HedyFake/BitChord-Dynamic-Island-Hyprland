#!/usr/bin/env bash
# Builds BitChord for Linux and installs it for the current user only
# (~/.local/bin, ~/.local/share). Nothing outside $HOME is touched.
set -euo pipefail
cd "$(dirname "$0")"

./build.sh

BIN="$HOME/.local/bin"
SHARE="$HOME/.local/share"
APP_ID="com.music.bitchord"
ICON_SRC="../desktopApp/packaging/icons/AppIcon.png"

install -Dm755 target/release/bitchord "$BIN/bitchord"

for size in 48 64 128 256 512; do
  dir="$SHARE/icons/hicolor/${size}x${size}/apps"
  mkdir -p "$dir"
  if command -v convert >/dev/null; then
    convert "$ICON_SRC" -resize "${size}x${size}" "$dir/$APP_ID.png"
  else
    cp "$ICON_SRC" "$dir/$APP_ID.png"
  fi
done

install -Dm644 data/$APP_ID.desktop "$SHARE/applications/$APP_ID.desktop"
sed -i "s|^Exec=.*|Exec=$BIN/bitchord %U|" "$SHARE/applications/$APP_ID.desktop"

command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$SHARE/icons/hicolor" || true
command -v update-desktop-database >/dev/null && update-desktop-database -q "$SHARE/applications" || true

echo
echo "Terpasang: $BIN/bitchord"
echo "Buka dari launcher (rofi) dengan nama \"BitChord\", atau jalankan: bitchord"
echo "Aturan Hyprland opsional ada di: $(pwd)/hyprland/bitchord.lua"
