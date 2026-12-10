# BitChord untuk Linux (Rust + GTK4)

Port native BitChord-Dynamic-Island untuk Linux, dibuat untuk Hyprland. Versi Kotlin/JVM
(Compose Desktop) hanya jalan di Windows dan berat untuk laptop low-spec. Versi ini
ditulis ulang dengan Rust + GTK4 + libadwaita, dan audionya diputar oleh `mpv`.

Semua animasi dan efek **menyala secara bawaan**. Versi ini ringan karena cara
membuatnya, bukan karena fitur dipangkas:

- Animasi digambar dengan GSK di GPU, bukan cairo di CPU.
- Kanvas hanya meminta frame saat sedang bergerak. Pil poni yang diam dan lirik
  per baris tidak memakai CPU sama sekali.
- Pemutaran memakai `mpv`, yang hemat dan mendukung gapless, normalisasi
  volume dan cache.
- Alamat stream diambil langsung dari InnerTube (±0,4 detik). `yt-dlp` hanya
  dipakai sebagai cadangan (±8 detik).
- Tidak ada JVM dan tidak ada Chromium.

## Fitur tahap 1 (sudah ada)

| Fitur | Keterangan |
|---|---|
| Beranda, Jelajahi, Cari | Data YouTube Music (WEB_REMIX). Beranda dimuat terus saat di-scroll. Ada saran pencarian dan riwayat pencarian. |
| Album, playlist, artis | Tombol Putar dan Acak. Klik kanan atau ⋮ untuk *Putar berikutnya*, *Tambah ke antrean*, *Mulai radio* dan *Salin tautan*. |
| Pemutar | Gapless, radio otomatis saat antrean habis, acak, ulangi (semua/satu), kecepatan 0,5–2×, timer tidur, pilihan output audio, normalisasi volume, coba ulang otomatis jika stream gagal. |
| Antrean | Panel samping: klik untuk lompat, seret untuk mengurutkan, tombol untuk menghapus. |
| Sedang diputar | Latar *mesh gradient* animasi dari warna sampul, sampul besar, warna aksen dinamis, *stats for nerds* (codec/kbps/kHz/dB/klien). |
| Lirik | Sinkron per kata dari LRCLIB: efek *wipe* dengan tepi lembut, kata naik, glow pada kata panjang, blur dan pudar berjenjang, scroll bertahap, titik napas di jeda instrumental, klik baris untuk lompat ke posisinya, scroll untuk melihat-lihat. Lirik per baris dan lirik polos dari YouTube Music menjadi cadangan. Lirik disimpan di cache. |
| **Mode Poni** | Kapsul hitam di atas-tengah layar (layer-shell) dengan sampul kecil dan baris lirik. Lebarnya mengikuti teks (150–380 px) dan teks selalu berada di dalam kapsul; baris panjang menjadi 2 baris rata tengah. Baris baru naik (*slide*) sementara kapsul melebar/menyempit dengan halus. Huruf hias Unicode (𝐀𝐁𝐂, 𝓪𝓫𝓬, ＡＢＣ) ditampilkan sebagai huruf biasa agar fontnya seragam. Arahkan kursor untuk memperbesar: sampul, judul, lirik, prev/play/next, progres, volume, menu output audio, tombol lirik, lirik mengambang, menu antrean dan **pin**. |
| **Sematkan poni** | Tombol pin di poni (atau Pengaturan): kartu besar tetap terbuka dan mengambang di atas aplikasi lain, tidak menutup saat kursor pergi. |
| **Lirik mengambang** | Baris lirik di lapisan sendiri di atas semua aplikasi (juga di atas jendela layar penuh). Latar 100% transparan secara bawaan, hanya lirik dengan bayangan halus; kata yang dinyanyikan terisi emas (lirik per kata), baris berikutnya lebih kecil di bawahnya, titik "napas" saat jeda instrumental. Arahkan kursor untuk toolbar: A−/A+, slider transparansi latar, kunci, tutup. Seret untuk memindahkan, scroll untuk memperbesar/memperkecil. **Kunci** membuatnya klik tembus; buka lagi dari poni, menu ikon baki, atau Pengaturan. |
| **Morph jendela ⇄ poni** | Menutup jendela memotretnya, mengecilkannya ke tengah, lalu menerbangkannya ke poni. Mengklik poni melakukan kebalikannya. Posisi jendela dibaca dari IPC Hyprland. |
| Integrasi desktop | MPRIS (tombol media, waybar, `playerctl`), ikon tray, sesi antrean dipulihkan saat dibuka lagi, pintasan Spasi, Ctrl+F dan Ctrl+←/→. |

## Belum ada (tahap berikutnya)

Fitur-fitur ini belum diport. Semuanya akan **menyala secara bawaan** saat sudah dibuat:

- Login Google: library, playlist, lagu yang disukai, riwayat
- Unduh lagu dan musik lokal
- Discord Rich Presence, scrobble Last.fm/ListenBrainz
- Listen Together (backend Go yang sudah ada)
- Equalizer, crossfade/Automix
- Video Canvas Spotify, terjemahan lirik dan penyedia lirik lain
- Sumber JioSaavn/modul

## Membangun dan memasang

Yang dibutuhkan:

- Rust (`~/.cargo`)
- GTK 4.14 dan libadwaita 1.5 (paket `-dev`)
- `gtk4-layer-shell` ≥ 1.0 (sudah dibangun ke `~/.local`)
- `mpv`
- `yt-dlp` (opsional, hanya sebagai cadangan)

```sh
cd linux
./install.sh      # build release + pasang ke ~/.local/bin dan launcher
bitchord          # atau buka "BitChord" dari rofi
```

Hanya build tanpa memasang: `./build.sh`, hasilnya di `target/release/bitchord`.

## Hyprland

Aturan opsional ada di [`hyprland/bitchord.lua`](hyprland/bitchord.lua). Isinya
menyalakan blur di belakang poni dan mematikan animasi buka/tutup Hyprland agar
tidak bertabrakan dengan animasi morph dari aplikasi dan dengan lirik mengambang
yang diseret. Salin bagian `apply_layer_rule`
ke `~/.config/hypr/UserConfigs/user_layer_rules.lua` dan bagian `apply_window_rule`
ke `user_window_rules.lua`. Teks yang sama juga bisa disalin dari
**Pengaturan → Hyprland**. Konfigurasi Hyprland Anda tidak diubah otomatis.

## Struktur

```
src/
  main.rs        aplikasi: jendela, poni, morph, MPRIS, tray, sinyal
  player.rs      antrean, radio, gapless, coba ulang, lirik
  mpv.rs         proses mpv lewat IPC JSON
  ytm.rs         YouTube Music InnerTube + resolver stream
  lyrics.rs      LRCLIB (per kata), LRC, YAML lyricsfile, cache
  hypr.rs        IPC Hyprland (monitor, jendela, layer, posisi kursor)
  mpris.rs       org.mpris.MediaPlayer2 (zbus)
  tray.rs        StatusNotifierItem (ksni)
  art.rs         cache sampul (memori + disk)
  palette.rs     warna dominan sampul (k-means)
  ui/            jendela, pengaturan, kanvas GSK, lirik, mesh, poni, morph,
                 lirik mengambang (floating.rs)
data/style.css   tema (warna dari versi desktop)
```

Lisensi GPL-3.0-or-later, sama dengan BitChord.
