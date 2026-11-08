# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Satu pengguna: pemilik laptop ini (Windows 11 Home, build 26300, layar 1920x1200 pada skala 150%, bahasa Indonesia). Dipakai setiap hari untuk browsing (Brave), file, dan game. Tidak ada rencana membagikan atau mempublikasikan shell ini (dikonfirmasi 2026-11-05).

## Product Purpose

Win12 Shell menggantikan taskbar bawaan Windows 11 dengan desktop bergaya konsep Windows 12: dok mengambang, pil atas (jam, media, status), panel Start dengan kondisi HP, widget, flyout tray, panel Files sendiri, dan ikon asli Windows. Berhasil bila desktop terasa baru dan rapi, tetap ringan, dan tidak rusak oleh Windows Update.

## Positioning

Shell native yang berjalan di samping `explorer.exe` tanpa mem-patch sistem. Taskbar bawaan hanya disembunyikan, dan semuanya bisa dikembalikan dengan `win12.ps1 Off`. Ponsel pengguna ikut tampil di Start lewat API lokal NectarLink, bukan lewat Phone Link.

## Operating Context

- Laptop pribadi. Pernah mati mendadak karena panas saat bermain game (lihat catatan memori), jadi beban CPU dan GPU shell harus minimal.
- Shell dijalankan lewat `win12.ps1 On` atau `win12shell.exe`. Autostart memakai shortcut yang terlihat di folder Startup; biner tidak mendaftarkan dirinya sendiri ke Run key HKCU dan tidak memulai pengawas crash.
- Aplikasi NectarLink desktop terpasang dengan satu HP Android terpasang. API lokalnya masih mati.

## Capabilities and Constraints

- Produk sebenarnya native Windows (Win32, Direct2D, DirectWrite, DWM, WinEvent hook). Nilai `web` di Platform hanya karena skema impeccable tidak punya nilai Windows native. Mockup desain dibuat dalam HTML lalu di-screenshot.
- Sudah ada: dok dengan drag, pil atas (jam, media) yang hanya tampil di desktop, Win+D, animasi minimize, tray kustom, deploy, dan autostart lewat shortcut Startup.
- Batas: hanya API terdokumentasi, registri hanya HKCU, tidak mengubah `explorer.exe` atau folder sistem.
- NectarLink API (`127.0.0.1:53320`, token bearer): perangkat, baterai, kirim, clipboard teks, ring, kamera, play-on-phone, timeline. Sinyal, Wi-Fi, notifikasi, media HP, dan toggle HP tidak diekspos.
- File Explorer: dibuat panel Files sendiri. Explorer bawaan tetap ada sebagai cadangan (dikonfirmasi 2026-11-05).
- Kondisi HP tampil di Start (tombol Windows), bukan di desktop (dikonfirmasi 2026-11-05). Sinyal dan Wi-Fi HP di Start baru bisa tampil setelah API NectarLink diperluas; tanpa itu bagian tersebut disembunyikan.
- Flyout tray (Wi-Fi, Pengaturan Cepat, Baterai) memakai API terdokumentasi: Native Wifi, Windows.Devices.Radios, Core Audio, WMI kecerahan, power plan (`PowerSetActiveScheme`). Mengganti perangkat keluaran audio dan menyalakan penghemat baterai tidak punya API publik: tombolnya membuka Settings Windows.
- Riwayat baterai di flyout berasal dari sampel yang dicatat shell sendiri, bukan data per-aplikasi Windows.
- Belum diputuskan: WhiteSur sebagai mode terang; sumber data cuaca; sumber agenda kalender.

## Brand Commitments

- Nama: Win12 Shell.
- Aksen `#0078D4`. Mode gelap default, mode terang juga harus bagus.
- Ikon aplikasi memakai ikon asli Windows apa adanya, tanpa squircle atau pelat (keputusan user 2026-11-05, menggantikan keputusan squircle sebelumnya). Tetap tajam: diambil 256 px lalu diskalakan sekali per DPI. Panel Files memakai ikon File Explorer.
- Identitas Windows 12 dengan sentuhan macOS: dari macOS hanya dok dan animasi minimize. Pil atas tetap mengambang, bukan menu bar macOS.
- Harus terhindar dari: terasa berat atau ramai, tiruan macOS mentah-mentah, dan mirip Windows 11 biasa.
- Kaca (glassmorphism) tidak boleh dominan, dan efek yang berlebihan dikurangi (masukan 2026-11-05).
- Tombol Start memakai logo Windows (permintaan user 2026-11-05). Selain itu tidak menyalin logo, ikon, font, atau wallpaper pihak lain. Font sistem saja.
- Bahasa UI Indonesia dengan jam 24 jam dan zona `WIB` (diambil dari gambar contoh user, 2026-11-05).

## Evidence on Hand

- Wallpaper orisinal: `wallpapers/win12-{night,blue,gold,green,purple}.png` (dibuat oleh `make-wallpaper.ps1`).
- Gambar acuan "Luminous Windows 11 Glass Desktop" di Downloads (acuan tata letak, bukan aset).
- Lima gambar contoh dari user di Downloads (`ChatGPT Image Nov 5, 2026, 11_13_59 PM-1.png` sampai `-5.png`): desktop, Wi-Fi, Baterai, Pengaturan Cepat, dan Explorer (acuan panel Files). Posisi kartu Ponsel di desktop pada gambar itu dinyatakan salah oleh user.
- `design-brief-opus.md` dan `gambaran-desain-desktop.md`.
- Tidak ada: isi video konsep Windows 12 (belum terverifikasi), sumber cuaca, sumber agenda kalender. Jangan dikarang.

## Product Principles

1. Ringan lebih dulu: tidak ada pekerjaan saat diam, dan efek visual tidak boleh terasa sebagai beban.
2. Aman dan bisa dibatalkan: tidak menyentuh sistem, setiap perubahan bisa dikembalikan.
3. Desktop tenang: pil dan widget hanya tampil di desktop dan memberi informasi sekilas.
4. Jujur terhadap data: tampilkan hanya data yang benar-benar tersedia. Keadaan kosong lebih baik daripada data palsu.
5. Windows 12 sebagai identitas, macOS sebagai bumbu.

## Accessibility & Inclusion

Teks harus terbaca di atas kaca dan wallpaper pada kedua mode. Hormati pengaturan Windows untuk mengurangi animasi dan mematikan transparansi.

## Status implementasi (2026-11-06)

Bagian ini mencatat keadaan kode, tanpa mengubah niat produk di atas. Build terbaru ada di folder TEMP (pukul 03:14) dan belum dipasang. Belum ada yang dijalankan atau diuji di layar.

- **Baris 15 (isi shell).** Sudah ada: dok (dengan cahaya, `g_glow` dan `GlowUpdate()`, belum diuji di layar), pil jam dan media, panel Start, widget Sistem dan Kalender (grid bulan), flyout Wi-Fi, Baterai, dan Pengaturan Cepat (18 ubin, digulir dengan roda mouse), serta ikon asli Windows. Belum ada: pil status ponsel, panel Files sendiri, dan data ponsel di Start (kartu masih teks statis).
- **Baris 19 (Ponsel lewat NectarLink).** Belum berjalan. Kode tidak memanggil API NectarLink. Kartu Ponsel menampilkan "NectarLink belum diaktifkan" dan tombol "Atur ponsel" yang membuka `ms-settings:mobile-devices` (asumsi, bukan NectarLink).
- **Baris 33 (panel Files).** Belum ada. Tidak ditemukan identifier Files di kode. `explorer.exe` bawaan tidak diubah dan tetap berjalan.
- **Baris 34 (kondisi HP di Start lewat tombol Windows).** Belum. Start dibuka dari ikon Start di dok. Tombol Windows belum dikaitkan: opsi `winkey` ada (`win12shell.cpp:94`) tetapi tidak dipakai. Sinyal dan Wi-Fi HP belum ada di kode. Footer Start belum punya tombol daya.
- **Baris 35 (sumber data flyout).** Volume memakai Core Audio. Wi-Fi memakai `GetAdaptersAddresses` untuk nama adaptor, bukan Native Wifi; WLAN API sengaja tidak dipakai karena izin lokasi. `Windows.Devices.Radios`, `PowerSetActiveScheme`, dan kecerahan WMI belum dipakai. Audio, Perangkat, dan Penghemat membuka Settings.
- **Baris 36 (riwayat baterai).** Belum ada. Flyout Baterai hanya menampilkan kondisi saat ini.
- **Baris 43 (ikon app).** Ikon asli Windows sudah dipakai, tanpa squircle atau pelat. Ukuran sumber belum 256 px: kode memakai `IconSize() × 1.28` (`win12shell.cpp:468`). Tampilan di 100%, 150%, dan 200% belum diuji.
- **Bahasa UI.** `Night light` (`w12qs.inc:21`) dan `Cast` (`w12qs.inc:24`) masih bahasa Inggris, padahal bahasa UI Indonesia adalah komitmen (Brand Commitments, baris 48). `Hotspot`, `VPN`, dan `Bluetooth` juga kata pinjaman. Perlu perubahan kode dan build.
- **Timer saat diam.** Prinsip 1 belum terpenuhi. Timer berkala: `T_STATUS` 10 detik (`win12shell.cpp:3421`), `T_MEDIA` 3 detik (`:3422`), `T_FGPOLL` 500 ms (`:3425`), `T_CLOCK` tiap menit (`:3110`), dan `T_SYSW` 3 detik saat widget Sistem tampil (`w12widgets.inc:66`). `T_TRIM` 4 detik hanya sekali jalan (`:3424`). Biaya CPU saat diam belum diukur.
