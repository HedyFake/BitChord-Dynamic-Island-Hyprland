# BitChord-Dynamic-Island

[![License](https://img.shields.io/github/license/RayAngga/BitChord-Dynamic-Island?style=for-the-badge)](LICENSE) [![Stars](https://img.shields.io/github/stars/RayAngga/BitChord-Dynamic-Island?style=for-the-badge)](https://github.com/RayAngga/BitChord-Dynamic-Island/stargazers) ![Platform](https://img.shields.io/badge/platform-Windows-blue?style=for-the-badge)

**Bahasa Indonesia** | [English](README.en.md)

Fork BitChord (Kotlin/JVM, berbasis v1.8) khusus Windows dengan **Mode Poni (Dynamic Island)**: pil lirik melayang di atas-tengah layar, mirip Dynamic Island. Pemutar **YouTube Music tanpa iklan** dan **YouTube tanpa iklan** untuk Windows — dengar musik bebas iklan dengan lirik sinkron. Fokus fork ini: memperbaiki bug versi 1.8 dan menambahkan fitur poni.

**Performa:** Pemakaian RAM terukur **±515 MB** (Task Manager, Windows) saat aplikasi berjalan — di mesin yang sama, Google Chrome terukur ±1,3 GB dan WhatsApp ±815 MB.

![Pemakaian RAM BitChord-Dynamic-Island di Task Manager](docs/screenshots/ram-task-manager.png)

| | |
|---|---|
| **Platform** | Windows (x64) |
| **Basis** | BitChord v1.8 — Kotlin/JVM + Compose Desktop |
| **Fitur andalan** | Mode Poni (Dynamic Island) |
| **RAM terukur** | ±515 MB (Task Manager) |
| **Unduhan** | setup.exe · .msi · portable .zip |
| **Lisensi** | GPL-3.0 |


**Isi:** [Mode Poni](#mode-poni-dynamic-island) · [Cara mengaktifkan](#cara-mengaktifkan-mode-poni) · [Perbaikan bug](#perbaikan-bug-dari-v18) · [Riwayat versi](#riwayat-versi) · [Unduh](#unduh)

## Mode Poni (Dynamic Island)

![Mode Poni melebar](docs/screenshots/poni-animasi.gif)

- Pil kecil selalu paling atas di atas-tengah layar, menampilkan baris lirik yang sedang dimainkan (1–2 baris utuh; baris berganti dengan geser naik halus, tanpa ticker menyamping).
- Arahkan kursor ke pil: pil melebar menampilkan sampul, judul, artis, tombol lagu sebelumnya / putar-jeda / berikutnya, dan garis progres.
- Klik pil di bagian mana saja: jendela utama terbuka.
- Menutup jendela utama (tombol merah) membuat jendela **difoto, lalu fotonya menyusut di tengah layar dan terbang ke posisi poni**; mengklik poni membuat jendela **melebar kembali**. Poni hanya tampil saat jendela utama tersembunyi, dan tetap aktif (lirik berjalan terus) selama aplikasi hidup di tray.
- Poni tidak muncul sebagai jendela terpisah di Alt-Tab.

### Cara mengaktifkan Mode Poni

![Morph jendela utama menjadi poni](docs/screenshots/poni-morph.gif)

1. Buka **Pengaturan**.
2. Gulir ke seksi **Lainnya** (MISCELLANEOUS), tepat di bawah saklar **Ikon baki**.
3. Nyalakan saklar **Mode Poni (Dynamic Island)**.
4. Putar lagu, lalu sembunyikan jendela utama dengan tombol merah: poni muncul di atas-tengah layar.

> [!TIP]
Sejak versi 1.9.1, Mode Poni **menyala secara bawaan** pada pemasangan baru. Matikan dari saklar yang sama bila tidak ingin dipakai.

## Perbaikan bug (dari v1.8)

1. Pemeriksa pembaruan kini menunjuk ke rilis fork ini, bukan lagi halaman rilis yang hanya berisi unduhan Android.
2. Lirik tidak lagi macet saat jendela aplikasi tidak fokus.
3. "Not Responding" saat pertama kali memutar lagu diperbaiki: pemeriksaan mesin analisis dipindah dari utas UI dan dipanaskan di latar saat aplikasi mulai.

## Perubahan lain

- Modul Android dibuang; repo ini khusus desktop (Windows). Untuk unduhan Android, gunakan rilis upstream.
- Rilis Windows saja: `.msi`, `setup.exe`, dan `.zip` portabel.
- Tidak ada versi iOS di fork ini.

## Riwayat versi

- **1.9.2** — Animasi morph snapshot dua tahap (foto jendela menyusut di tempat lalu terbang ke poni, dan sebaliknya); volume dan lirik poni kini berjalan dari level aplikasi, lirik langsung berganti mengikuti lagu; poni melebar baru dengan slider volume, pengalih output audio, saklar lirik, dan daftar putar; pemilih monitor untuk poni di Pengaturan.

- **1.9.1** — Lirik tetap berjalan saat jendela tidak fokus; lirik poni tampil 1–2 baris utuh; material jendela (Mica/Acrylic) dan saklar tampilan berfungsi lagi; poni tidak muncul di Alt-Tab; poni tetap aktif saat jendela utama tersembunyi; animasi jendela menyusut ke poni dan melebar kembali; Mode Poni menyala secara bawaan.
- **1.9.0** — Rilis pertama: Mode Poni, tiga perbaikan bug di atas, repo khusus Windows.

## Unduh

Ambil installer dari halaman **Releases** repo ini (file `setup.exe`).

| File | Keterangan |
|---|---|
| `*-setup.exe` | Installer — **disarankan**, tinggal jalankan |
| `*.msi` | Paket installer MSI |
| `*-portable.zip` | Portabel, ekstrak lalu jalankan tanpa install |

Lisensi GPL-3.0, sama seperti proyek asalnya: [kushagrasinghx/BitChord](https://github.com/kushagrasinghx/BitChord).

## Dukung Pengembangan

Fork ini gratis dan akan selalu gratis. Kalau aplikasi ini bermanfaat buat kamu, dukung pengembangannya lewat Tako:

[![Dukung via Tako](https://img.shields.io/badge/Dukung_via-Tako-orange?style=for-the-badge)](https://tako.id/ilhmmmmn)

## README Asli Upstream

Fitur lengkap dan dokumentasi proyek aslinya ada di README original upstream (disimpan apa adanya untuk referensi & atribusi):

[![Lihat README Asli Upstream](https://img.shields.io/badge/Lihat_README_Asli-Upstream-blue?style=for-the-badge)](README.upstream.md)

