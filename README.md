<p align="center">
  <img src="Logo.png" alt="Logo BitChord" width="140">
</p>

<h1 align="center">BitChord Dynamic Island untuk Linux</h1>

<p align="center">
  Pemutar YouTube Music tanpa iklan untuk Linux, dengan lirik sinkron per kata dan
  <b>Mode Poni</b>: kapsul lirik yang melayang di atas-tengah layar, mirip Dynamic Island.
</p>

<p align="center">
  <img alt="Lisensi GPL-3.0" src="https://img.shields.io/badge/lisensi-GPL--3.0-blue?style=for-the-badge">
  <img alt="Platform Linux" src="https://img.shields.io/badge/platform-Linux%20(Wayland)-orange?style=for-the-badge">
  <img alt="Dibuat dengan Rust dan GTK4" src="https://img.shields.io/badge/Rust-GTK4-black?style=for-the-badge">
</p>

---

## Tentang aplikasi ini

BitChord versi ini ditulis ulang dari nol untuk Linux. Versi aslinya memakai Kotlin dan JVM,
hanya jalan di Windows, dan cukup berat untuk laptop dengan spesifikasi rendah. Versi Linux
memakai **Rust**, **GTK4** dan **libadwaita**, sedangkan lagunya diputar oleh **mpv**.

Aplikasi ini dirancang untuk **Hyprland**, tetapi bisa dipakai di desktop Linux lain yang
berjalan di atas Wayland (lihat [Kompatibilitas](#kompatibilitas)).

Semua animasi dan efek **langsung menyala** tanpa perlu diatur. Aplikasinya ringan karena
cara membuatnya, bukan karena fiturnya dipangkas:

- Tidak ada JVM dan tidak ada Chromium di dalamnya.
- Animasi digambar oleh GPU.
- Layar hanya digambar ulang saat ada yang bergerak. Saat poni diam, CPU tidak terpakai.
- Alamat lagu diambil langsung dari YouTube Music dalam sekitar 0,4 detik.

**Hasil ukur** di laptop AMD A9-9425 (2 thread) dengan Radeon R5:

| Keadaan | Pemakaian CPU |
|---|---|
| Hanya poni yang tampil | ±0,3% |
| Jendela terbuka, lagu dijeda | ±1% |
| Lagu diputar | ±3–4% |
| Tampilan lirik per kata | ±11% |

Pemakaian RAM sekitar 280 MB.

## Fitur

### Mode Poni (Dynamic Island)

- Kapsul hitam kecil di atas-tengah layar, berisi sampul mini dan baris lirik yang sedang
  dinyanyikan.
- Lebar kapsul mengikuti panjang teks. Baris yang panjang dibagi menjadi dua baris. Saat
  baris berganti, teks baru naik perlahan dan kapsul melebar atau menyempit dengan halus.
- Arahkan kursor ke poni untuk membukanya lebih lebar. Di sana ada sampul, judul, lirik,
  tombol sebelumnya, putar/jeda dan berikutnya, garis progres, volume, pilihan output
  audio, daftar antrean, tombol lirik mengambang dan tombol pin.
- **Pin poni**: poni yang terbuka lebar tetap tampil di atas aplikasi lain dan tidak
  menutup saat kursor pergi.
- **Animasi morph**: saat jendela utama ditutup, jendela itu "difoto", mengecil ke tengah
  layar, lalu terbang masuk ke poni. Klik poni untuk membuka jendela lagi dengan animasi
  sebaliknya.
- Huruf hias Unicode di judul lagu (misalnya 𝐀𝐁𝐂 atau 𝓪𝓫𝓬) ditampilkan sebagai huruf biasa
  agar tampilannya rapi.

### Lirik mengambang

- Lirik tampil di lapisan tersendiri di atas semua aplikasi, termasuk di atas jendela layar
  penuh.
- Latarnya transparan, jadi yang terlihat hanya teks liriknya. Kata yang sedang dinyanyikan
  terisi warna emas, dan baris berikutnya tampil lebih kecil di bawahnya.
- Arahkan kursor untuk memunculkan toolbar: perbesar atau perkecil huruf, atur transparansi
  latar, kunci, dan tutup.
- Seret untuk memindahkan dan scroll untuk mengubah ukuran. Saat **dikunci**, klik akan
  tembus ke aplikasi di belakangnya.

### Lirik sinkron

- Lirik sinkron per kata dari LRCLIB, dengan efek warna yang mengisi kata demi kata.
- Kata panjang diberi efek glow. Baris yang jauh dari baris aktif tampak buram dan pudar.
- Saat bagian instrumental, muncul titik-titik "napas".
- Klik sebuah baris untuk melompat ke bagian lagu itu.
- Jika lirik per kata tidak tersedia, aplikasi memakai lirik per baris atau lirik biasa dari
  YouTube Music. Lirik disimpan agar tidak perlu diunduh ulang.

### Pemutar musik

- Beranda, Jelajahi dan Cari dari YouTube Music, lengkap dengan saran dan riwayat pencarian.
- Halaman album, playlist dan artis dengan tombol Putar dan Acak.
- Klik kanan sebuah lagu untuk *Putar berikutnya*, *Tambah ke antrean*, *Mulai radio* atau
  *Salin tautan*.
- Lagu berganti tanpa jeda (gapless). Saat antrean habis, radio otomatis melanjutkan dengan
  lagu yang mirip.
- Acak, ulangi semua atau satu lagu, kecepatan 0,5× sampai 2×, timer tidur, pilihan output
  audio dan penyamaan volume.
- Jika sebuah lagu gagal dimuat, aplikasi otomatis mencoba lagi.
- Antrean di panel samping: klik untuk melompat, seret untuk mengubah urutan.

### Tampilan "Sedang diputar"

- Latar gradasi bergerak yang warnanya diambil dari sampul lagu.
- Warna aksen aplikasi ikut berubah sesuai sampul.
- Panel *stats for nerds*: codec, bitrate, sample rate dan tingkat volume.

### Menyatu dengan desktop

- Tombol media di keyboard, waybar dan `playerctl` bisa mengendalikan pemutar (MPRIS).
- Ikon di tray sistem.
- Antrean dan lagu terakhir dipulihkan saat aplikasi dibuka lagi.
- Pintasan keyboard: **Spasi** untuk putar/jeda, **Ctrl+F** untuk mencari,
  **Ctrl+←/→** untuk lagu sebelumnya/berikutnya.

### Fitur yang sedang dikerjakan

Fitur berikut sudah ada di versi Windows dan sedang dibawa ke Linux:

- Login akun Google: library, playlist, lagu yang disukai dan riwayat
- Unduh lagu dan putar musik dari komputer sendiri
- Discord Rich Presence, scrobble ke Last.fm dan ListenBrainz
- Listen Together (mendengarkan bersama teman)
- Equalizer, crossfade dan Automix
- Video Canvas, terjemahan lirik, dan sumber lirik lain

## Kompatibilitas

### Desktop dan compositor

Poni dan lirik mengambang memakai protokol Wayland bernama *layer-shell*. Protokol ini
didukung oleh sebagian besar compositor Wayland, tetapi tidak oleh GNOME dan X11.

| Desktop | Status |
|---|---|
| **Hyprland** | Didukung penuh dan sudah diuji. Animasi morph berangkat dari posisi asli jendela. |
| Sway, niri, river, Wayfire, labwc, KDE Plasma 6 (Wayland), COSMIC | Semestinya berjalan, tetapi belum diuji. Animasi morph berangkat dari tengah layar karena posisi jendela hanya bisa dibaca di Hyprland. |
| GNOME (Wayland) | Jendela utama dan pemutar berjalan. Poni dan lirik mengambang tidak bisa melayang di atas aplikasi lain, karena GNOME tidak mendukung layer-shell. |
| Sesi X11 (Xorg) | Sama seperti GNOME: pemutar berjalan, tetapi poni tidak bisa melayang. |

Ikon tray butuh panel yang punya tray, misalnya modul tray di waybar, panel KDE, atau
ekstensi AppIndicator di GNOME.

### Distro

Yang menentukan adalah versi pustaka di distro kamu, bukan nama distronya. Aplikasi ini butuh
**GTK 4.14 atau lebih baru**, **libadwaita 1.5 atau lebih baru**, dan **gtk4-layer-shell 1.0
atau lebih baru**.

| Distro | Status |
|---|---|
| Arch Linux, Manjaro, EndeavourOS, CachyOS, Garuda | Semua kebutuhan tersedia di repo resmi. |
| Fedora 40 ke atas | Semua kebutuhan tersedia di repo resmi. |
| openSUSE Tumbleweed | Semua kebutuhan tersedia di repo resmi. |
| Debian 13 (Trixie) ke atas, Ubuntu 24.10 ke atas | Semua kebutuhan tersedia di repo resmi. |
| Ubuntu 24.04, Linux Mint 22, Pop!\_OS 24.04, Zorin OS 18 | Bisa dipakai, tetapi gtk4-layer-shell harus dibangun sendiri (ada langkahnya di bawah). |
| Debian 12, Ubuntu 22.04, Linux Mint 21, dan distro lain yang lebih lama | Tidak bisa, karena versi GTK4 dan libadwaita-nya terlalu lama. |

Perhatikan juga desktop bawaan distronya. Linux Mint (Cinnamon) memakai X11 dan Zorin OS
memakai desktop berbasis GNOME, jadi poninya tidak bisa melayang. Untuk mendapat semua fitur,
pakai Hyprland atau compositor lain dari tabel [Desktop dan compositor](#desktop-dan-compositor).
Pop!\_OS 24.04 memakai COSMIC, yang mendukung layer-shell.

Saat ini aplikasi dibangun dari kode sumber. Belum ada paket siap pakai seperti `.deb`,
`.rpm`, AppImage atau Flatpak untuk versi Linux.

## Cara memasang

Ada empat langkah: pasang paket pendukung, pasang Rust, unduh kode sumber, lalu jalankan
skrip instalasi.

### Langkah 1: pasang paket pendukung

Pilih perintah yang sesuai dengan distro kamu.

**Arch Linux, Manjaro, EndeavourOS, CachyOS**

```sh
sudo pacman -S --needed base-devel git pkgconf openssl gtk4 libadwaita gtk4-layer-shell mpv yt-dlp noto-fonts
```

**Fedora**

```sh
sudo dnf install gcc git pkgconf-pkg-config openssl-devel gtk4-devel libadwaita-devel gtk4-layer-shell-devel mpv yt-dlp google-noto-sans-fonts
```

**openSUSE Tumbleweed**

```sh
sudo zypper install gcc git pkgconf libopenssl-devel gtk4-devel libadwaita-devel gtk4-layer-shell-devel mpv yt-dlp google-noto-sans-fonts
```

**Debian 13 ke atas, Ubuntu 24.10 ke atas**

```sh
sudo apt install build-essential git pkg-config libssl-dev libgtk-4-dev libadwaita-1-dev libgtk4-layer-shell-dev mpv yt-dlp fonts-noto-core
```

**Ubuntu 24.04, Linux Mint 22, Pop!\_OS 24.04, Zorin OS 18**

Repo distro ini belum punya gtk4-layer-shell, jadi pasang paket lainnya dulu:

```sh
sudo apt install build-essential git pkg-config libssl-dev libgtk-4-dev libadwaita-1-dev mpv yt-dlp fonts-noto-core meson ninja-build libwayland-dev libwayland-bin wayland-protocols
```

Lalu bangun gtk4-layer-shell ke folder rumahmu (`~/.local`). Tidak ada file sistem yang
diubah, dan skrip build BitChord akan menemukannya sendiri.

```sh
git clone --depth 1 --branch v1.3.0 https://github.com/wmww/gtk4-layer-shell.git
cd gtk4-layer-shell
meson setup build --prefix="$HOME/.local" -Dintrospection=false -Dvapi=false
ninja -C build install
cd ..
```

**Distro lain** (Void, Gentoo, NixOS dan lainnya): cari paket dengan nama yang mirip, yaitu
compiler C, git, pkg-config, header OpenSSL, GTK4, libadwaita, gtk4-layer-shell, mpv dan
yt-dlp. Versi minimumnya ada di bagian [Distro](#distro).

> [!NOTE]
> `yt-dlp` sebenarnya opsional, hanya dipakai jika cara utama mengambil lagu gagal. Tetap
> disarankan untuk dipasang dan diperbarui secara berkala.

### Langkah 2: pasang Rust

Aplikasi ini butuh Rust versi 1.93 atau lebih baru. Versi Rust dari repo distro biasanya
terlalu lama, jadi pasang lewat **rustup**:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Tutup lalu buka lagi terminal setelah selesai. Kalau Rust sudah pernah dipasang lewat
rustup, cukup perbarui dengan `rustup update`.

### Langkah 3: unduh kode sumber

```sh
git clone https://github.com/HedyFake/BitChord-Dynamic-Island-Hyprland.git
cd BitChord-Dynamic-Island-Hyprland/linux
```

### Langkah 4: bangun dan pasang

```sh
./install.sh
```

Skrip ini membangun aplikasi, lalu memasangnya **hanya untuk pengguna kamu**: program ke
`~/.local/bin`, ikon dan pintasan menu ke `~/.local/share`. Tidak perlu `sudo` dan tidak
ada file di luar folder rumah yang diubah.

Build pertama memakan waktu beberapa menit, dan bisa lebih lama di laptop dengan prosesor
2 thread. Build berikutnya jauh lebih cepat.

### Menjalankan

Buka **BitChord** dari menu aplikasi (rofi, wofi, fuzzel, menu KDE dan sejenisnya), atau
ketik `bitchord` di terminal.

Mode Poni langsung menyala. Putar sebuah lagu, lalu tutup jendela utama: jendela akan
terbang masuk ke poni di atas-tengah layar, dan musik tetap berjalan.

## Pengaturan tambahan untuk Hyprland (opsional)

File [`linux/hyprland/bitchord.lua`](linux/hyprland/bitchord.lua) berisi aturan Hyprland
yang:

- menyalakan efek blur di belakang poni,
- mematikan animasi buka/tutup bawaan Hyprland untuk poni, lirik mengambang dan jendela
  utama, supaya tidak bertabrakan dengan animasi morph milik aplikasi.

Aturan ini memakai format konfigurasi Lua. Salin bagian `apply_layer_rule` ke
`~/.config/hypr/UserConfigs/user_layer_rules.lua` dan bagian `apply_window_rule` ke
`~/.config/hypr/UserConfigs/user_window_rules.lua`, lalu muat ulang Hyprland. Teks yang sama
bisa disalin dari **Pengaturan → Hyprland** di dalam aplikasi. Jika konfigurasi kamu memakai
`hyprland.conf` biasa, terjemahkan aturan itu ke format `layerrule` dan `windowrule`.

Aplikasi tidak pernah mengubah konfigurasi Hyprland kamu secara otomatis.

## Memperbarui

Masuk ke folder kode sumber, ambil versi terbaru, lalu jalankan lagi skrip instalasi:

```sh
cd BitChord-Dynamic-Island-Hyprland
git pull
cd linux && ./install.sh
```

Pengaturan, antrean dan cache lirik tetap tersimpan.

## Menghapus aplikasi

Hapus program, pintasan menu dan ikonnya:

```sh
rm -f ~/.local/bin/bitchord ~/.local/share/applications/com.music.bitchord.desktop
rm -f ~/.local/share/icons/hicolor/*/apps/com.music.bitchord.png
```

Jika ingin menghapus pengaturan, antrean dan cache juga, hapus folder `~/.config/bitchord`,
`~/.local/state/bitchord` dan `~/.cache/bitchord`.

## Jika ada masalah

**Muncul `bitchord: command not found`**
Folder `~/.local/bin` belum masuk ke PATH. Tambahkan baris
`export PATH="$HOME/.local/bin:$PATH"` ke `~/.bashrc` atau `~/.zshrc`, lalu buka terminal
baru. Kamu juga bisa membuka BitChord dari menu aplikasi.

**Build gagal dengan pesan tentang `gtk4-layer-shell-0`, `gtk4` atau `libadwaita-1`**
Paket pengembang (`-dev` atau `-devel`) belum terpasang, atau versinya terlalu lama. Cek
lagi Langkah 1 dan tabel [Distro](#distro).

**Build gagal karena versi Rust**
Jalankan `rustup update`, lalu coba lagi.

**Poni tampil sebagai jendela biasa, tidak melayang**
Desktop kamu tidak mendukung layer-shell, misalnya GNOME atau sesi X11. Lihat tabel
[Desktop dan compositor](#desktop-dan-compositor).

**Lagu tidak mau diputar**
Pastikan `mpv` terpasang, lalu perbarui `yt-dlp` ke versi terbaru. Cara perbaruinya
tergantung cara memasangnya: lewat manajer paket distro, `pipx upgrade yt-dlp`, atau
`yt-dlp -U`.

**Ikon tray tidak muncul**
Panel kamu belum punya tray. Di waybar, tambahkan modul `tray`. Di GNOME, pasang ekstensi
AppIndicator.

## Struktur repositori

| Folder | Isi |
|---|---|
| `linux/` | Versi Linux (Rust + GTK4): kode, skrip build dan instalasi, aturan Hyprland |
| `desktopApp/`, `shared/`, `sharedUi/` | Versi Windows asli (Kotlin/JVM + Compose Desktop) |
| `backend/` | Server Listen Together (Go) |

## Lisensi dan kredit

Dirilis dengan lisensi **GPL-3.0**, sama seperti proyek asalnya.

- Proyek asli: [kushagrasinghx/BitChord](https://github.com/kushagrasinghx/BitChord)
- Fork Windows dengan Mode Poni: [RayAngga/BitChord-Dynamic-Island](https://github.com/RayAngga/BitChord-Dynamic-Island)
- Dokumentasi lengkap proyek asli: [README.upstream.md](README.upstream.md)
