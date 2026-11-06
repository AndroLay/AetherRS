# Gambaran desain desktop Windows (Win12 Shell)

Tanggal: 2026-11-05. Status: gambaran untuk diserahkan ke Opus. Implementasi sebagian per 2026-11-06, lihat bagian 10.
Dokumen pendamping: `design-brief-opus.md` (brief lengkap, bagian 4.3 untuk NectarLink).

> **Sudah sebagian digantikan (2026-11-05):** keputusan terbaru ada di `PRODUCT.md` dan `mockup/desktop.html`. Perubahan utama: ikon asli Windows (squircle ditolak setelah dicoba), kondisi HP berupa panel tetap di Start (bukan tab), logo Windows di tombol Start, kaca tidak dominan, UI bahasa Indonesia. Bagian tentang squircle di bawah tidak berlaku lagi.

---

## 1. Pemahaman permintaan

- Win12 Shell adalah pengganti shell Windows 11 native (Win32, Direct2D, DWM). Taskbar bawaan disembunyikan, dok mengambang dan pil atas tampil di gantinya.
- Yang diminta: desktop, dok, panel Start (dengan kartu Ponsel dari NectarLink), widget, File Explorer, ikon squircle (ditolak 2026-11-05, lihat `PRODUCT.md`), dan gaya aplikasi lain. Arahnya mengikuti konsep "Windows 12" dari video. Isi video belum terverifikasi karena tidak ada frame atau transkrip yang diambil (lihat brief bagian 2).
- Mode gelap sebagai default. Mode terang juga harus bagus.
- Aksen tetap `#0078D4`.
- Aman terhadap Windows Update: tidak mem-patch DLL sistem, hanya API resmi, WinEvent, dan DWM.
- Performa: CPU idle mendekati nol, tidak ada animasi terus-menerus saat diam, working set shell tetap kecil.

## 2. Peta permukaan

| Permukaan | Isi | Sumber data | Catatan |
|---|---|---|---|
| Desktop | Wallpaper, pil atas (jam dan tanggal, pil media). Kondisi HP tidak di desktop | Jam dan media sudah ada (`P_CLOCK`, `P_MEDIA`). Status ponsel dari API, hanya untuk Start | Pil atas hanya tampil di desktop. Keputusan 2026-11-05: kondisi HP di Start |
| Dok | Mengambang, kaca bercahaya, ikon asli Windows tanpa squircle, tray tersembunyi | Lokal | Animasi minimize ala macOS |
| Start | Pencarian, Aplikasi (Pinned, Recommended), kartu Ponsel (panel tetap, bukan tab) | Aplikasi lokal. Ponsel dari API | Detail di bagian 3 |
| Widget | Kartu di panel samping: ponsel, media, timeline, clipboard | Ponsel dari API | Ini widget buatan kita. NectarLink tidak punya widget di Win+W |
| File Explorer | Panel Files sendiri, dengan ikon File Explorer. Explorer bawaan tetap sebagai cadangan | Lokal | Dikonfirmasi 2026-11-05 (`PRODUCT.md` baris 33). Belum dibangun, lihat bagian 6 |
| Aplikasi lain | Dialog, flyout, dan menu memakai gaya yang sama | Lokal | |
| Ikon | Ikon asli Windows apa adanya, tanpa squircle (keputusan 2026-11-05) | Ikon Windows via `IShellItemImageFactory` (`SIIGBF_ICONONLY`). Kode memakai 1,28 × ukuran ikon, bukan 256 px | Detail di bagian 5 dan 10 |
| Tema | Gelap (default) dan terang (WhiteSur belum dikonfirmasi) | Token warna lokal | Aksen tetap `#0078D4` |

## 3. Kartu Ponsel di panel Start (panel tetap, bukan tab)

Tujuannya seperti Phone Link, tetapi dengan hierarki yang lebih jelas: status perangkat di atas, aksi cepat di tengah, dan timeline di bawah.

Sketsa (ASCII, bukan desain final):

```
+------------------------------------------------+
| [ Cari aplikasi, file, setelan...           ]  |
|                                                |
|  Aplikasi        Ponsel                        |
|                  ~~~~~~                        |
|                                                |
|  +------------------------------------------+  |
|  | (ring 100%)  Nama HP                     |  |
|  |              Online - LAN - Mengisi daya |  |
|  +------------------------------------------+  |
|                                                |
|  [ Kirim file ]  [ Kirim clipboard ]           |
|  [ Cari HP ]     [ Foto HP ]    [ Scan ]       |
|                                                |
|  Clipboard       "teks terakhir..."  [Salin]   |
|                                                |
|  Terbaru                             [Semua]   |
|  - Clip dikirim ke HP            2 mnt lalu    |
|  - File notes.txt diterima         kemarin     |
|                                                |
|  (seret file ke area ini untuk kirim ke HP)    |
+------------------------------------------------+
```

Aturan tampilan:
- Saat API mati, kartu Ponsel menampilkan kondisi kosong dengan tombol "Aktifkan API". Ini bukan layar error.
- Saat HP offline, aksi yang butuh HP tampil nonaktif dengan alasan singkat.
- Menyeret file ke kartu Ponsel memanggil `POST /v1/send` dan menampilkan Undo 3 detik (ini usulan desain, bukan fitur NectarLink).
- Data dibaca hanya saat panel Start terbuka. Saat tertutup, tidak ada polling.

## 4. Pemetaan fitur kartu Ponsel ke NectarLink

| Fitur di kartu Ponsel | Status | Sumber |
|---|---|---|
| Nama perangkat, online, link, level baterai, charging | Bisa, lewat API | `GET /v1/devices` |
| Kirim file, URL, atau teks | Bisa | `POST /v1/send` |
| Baca dan tulis clipboard (teks) | Bisa | `GET` dan `POST /v1/clipboard` |
| Cari HP (ring) | Bisa | `POST /v1/ring` |
| Foto HP dan scan dokumen | Bisa | `POST /v1/camera` (`photo` atau `scan`) |
| Play di HP | Bisa | `POST /v1/play-on-phone` (404 `nothing_playing`, 409 `no_phone`) |
| Timeline | Bisa | `GET /v1/timeline` |
| Kirim gambar dari clipboard | Tidak | `POST /v1/clipboard` hanya menerima teks |
| Kekuatan sinyal, bar Wi-Fi, jenis jaringan | Tidak diekspos API | Ada di struct `Battery` dan dibaca UI desktop. Perlu PR upstream |
| Notifikasi masuk (balas, tandai dibaca, mute) | Tidak diekspos API | Ada di event `notify.*` dan `notification-history.json`. Perlu PR upstream |
| Media yang sedang diputar dan kontrolnya | Tidak diekspos API | Event `media.*` |
| Toggle HP (DND, senter, Wi-Fi, Bluetooth, hotspot) | Tidak diekspos API | Event `phone.toggles` |
| SMS, panggilan, foto terbaru | Tidak diekspos API | Event `sms.*`, `call.*`, `photos.*` |
| Mirror layar, ketik di HP, webcam HP, speaker HP | Tidak tersedia lewat API | Hanya di aplikasi desktop NectarLink |

## 5. Ikon aplikasi (keputusan 2026-11-05: ikon asli Windows)

Squircle sudah dicoba di mockup lalu ditolak user karena terlalu jauh dari WhiteSur. Ikon aplikasi memakai ikon asli Windows apa adanya, tanpa masker atau pelat.

> Catatan (2026-11-06): rencana di bawah tidak lagi sesuai kode. Sumber ikon sekarang `SrcPx()` = 1,28 × ukuran ikon (`win12shell.cpp:468`), bukan 256 px, dan cache tidak memakai LRU 64. Lihat bagian 10.

Pendekatan:
- Ambil ikon 256 px dari `IShellItemImageFactory`.
- Skalakan sekali ke ukuran fisik dengan Direct2D.
- Cache hasil per (path, ukuran, DPI). LRU 64 entri.
- Render ulang hanya saat ukuran atau DPI berubah.
- Ukur biaya pada 100%, 150%, dan 200%. Target: tidak ada frame drop saat dok dibuka.

## 6. Keputusan pengguna (sebagian sudah dijawab)

1. **File Explorer.** Dijawab 2026-11-05: panel Files sendiri, pilihan (a), dengan Explorer bawaan sebagai cadangan (`PRODUCT.md` baris 33). Belum dibangun. Di kode saat ini tidak ada File Explorer buatan kita, hanya `explorer.exe` bawaan. Pilihan yang diajukan:
   - (a) Bangun panel Files sendiri di Win12 Shell. Bisa dikendalikan penuh, memakai ikon asli Windows, dan aman. Ini rekomendasi saya dan sudah dipilih (lihat item 1).
   - (b) Biarkan File Explorer bawaan. Hanya bisa diberi Mica atau mode gelap, tanpa squircle di daftar file.
2. **Mode terang.** Apakah WhiteSur dipakai sebagai dunia terang?
3. **Squircle untuk aplikasi pihak ketiga.** Dijawab 2026-11-05: squircle ditolak. Ikon asli Windows dipakai apa adanya, termasuk di dok dan panel Files (`PRODUCT.md` baris 43).
4. **NectarLink.** (a) Tahap 1 sekarang, rekomendasi. (b) PR atau issue upstream untuk sinyal, Wi-Fi, dan notifikasi (butuh persetujuan). (c) Mengaktifkan API lokal di PC pengguna (butuh persetujuan).

## 7. Batas NectarLink yang perlu diketahui desainer

- Aplikasi NectarLink desktop harus berjalan, dan API harus aktif (`localApiEnabled`). Tanpa itu, kartu Ponsel kosong.
- Token ada di `%LOCALAPPDATA%\Nectarlink\api-token.json`. Jangan tampilkan token di UI.
- Shelf, Nectar Island, Command Palette, dan Rules Engine ada di aplikasi NectarLink, tidak lewat API. Win12 Shell bisa meniru pola UI-nya, tetapi tidak bisa memanggilnya.
- Hotkey NectarLink (`Ctrl+Alt+Space`, `Ctrl+Alt+S`, `Ctrl+Alt+C`, `Ctrl+Alt+D`) jangan dipakai ulang oleh Win12 Shell.
- Tidak ada widget NectarLink di Win+W. Widget ponsel harus dibuat sendiri di Win12 Shell.

## 8. Urutan kerja untuk Opus

1. `impeccable init` untuk membuat PRODUCT.md. Mode: Operate untuk shell, Start, dan panel. Setelah itu baru `new-work` dan DESIGN.md.
2. Tulis DESIGN.md: dunia visual gelap (default) dan terang (WhiteSur belum dikonfirmasi), aksen `#0078D4`, dan aturan ikon asli Windows tanpa squircle.
3. Implementasi bertahap:
   - Pertama: cache ikon yang sudah ada (tanpa squircle), ukur biayanya.
   - Kedua: glow pada dok.
   - Ketiga: kartu Ponsel di panel Start (panel tetap, bukan tab). Kode panel ada di `w12start.inc`, `w12panel.inc`, dan `w12*.inc` lain; `win12panels.inc` belum ada. Maksimal 300 baris per file dan akhiri dengan `// @@END@@`, seperti file yang ada. Baca `craft-floor.md` sebelum mengedit UI.
   - Keempat: widget dan panel Files (sesuai keputusan 6.1).
4. Verifikasi: render di 100%, 150%, dan 200% DPI. Ukur CPU idle dan RAM. Uji API dengan token nyata hanya setelah pengguna mengaktifkan API.
5. Deploy lewat `deploy-win12.ps1` hanya setelah pengguna menyetujui.

## 9. Yang belum diverifikasi

- Isi video "Windows 12". Belum ada frame, transkrip, atau aset yang diambil.
- Perilaku API NectarLink secara langsung. API masih mati di PC pengguna.
- Biaya render kaca, glow dok, dan ikon di DPI tinggi. Harus diukur.

## 10. Status implementasi dan deviasi (2026-11-06)

Keadaan kode per 2026-11-06. Sumber terakhir: `win12shell.cpp` 03:04:52 dan `w12qs.inc` 02:54:02. Build dari sumber itu dipasang ke folder proyek lewat `deploy-win12.ps1` (mulai 10:49:24, cadangan `*-before-deploy-20261106-104924.exe`). Shell dan pengawas berjalan dari folder proyek, pil dok terdeteksi, dan autostart terdaftar. **Belum dilihat di layar.**

### Sudah ada di kode

- Dok: ikon Start Windows asli, tray kustom, animasi minimize, dan cahaya di belakang dok (`g_glow`, `GlowUpdate()`; `win12shell.cpp:1164`, `:1366`, `:1822`). Belum diuji di layar.
- Pil atas: jam 24 jam dengan tanggal, dan media.
- Panel Start: Disematkan (maksimal 12), Terbaru (aplikasi berjalan), dan pencarian. Dibuka dari ikon Start di dok (`win12shell.cpp:2074`).
- Widget Sistem dan Kalender (grid bulan dengan navigasi).
- Pengaturan Cepat: 18 ubin berlebar sama, digulir dengan roda mouse (`w12qs.inc:9`). Viewport 268 dip (64–332), tinggi konten 472 dip, gulir maksimum 204 dip.
- Flyout Wi-Fi (nama adaptor) dan Baterai (kondisi saat ini), dibuka dari klik dok (`win12shell.cpp:2077–2079`).
- Volume lewat Core Audio.

### Deviasi dari rencana

| No | Rencana | Kondisi kode 2026-11-06 | Status |
|---|---|---|---|
| 1 | Tombol Windows membuka Start (bagian 2, 3) | Opsi `winkey` ada (`win12shell.cpp:94, 106, 121`) tetapi tidak dipakai. Kait `WH_KEYBOARD_LL` belum dibuat. Start dibuka dari ikon Start di dok | Menunggu persetujuan |
| 2 | Kartu Ponsel berisi data NectarLink (bagian 3, 4) | Teks statis "NectarLink belum diaktifkan". Tombol "Atur ponsel" membuka `ms-settings:mobile-devices` (`w12start.inc:95, 168`). Kode tidak memanggil API | Menunggu keputusan NectarLink |
| 3 | Kartu Ponsel (bagian 3), rencana awal berupa tab | Kartu di kolom kanan 272 dip (`w12start.inc:3`). Keputusan 2026-11-05: panel tetap di Start, bukan tab | Sesuai keputusan |
| 4 | Pil status ponsel di desktop (bagian 2) | Belum ada. Keputusan 2026-11-05 memindahkan kondisi HP ke Start | Perlu konfirmasi |
| 5 | Widget ponsel, timeline, clipboard, media (bagian 2) | Belum ada. Widget yang ada: Sistem dan Kalender | Belum dikerjakan |
| 6 | Panel Files (bagian 2, 6.1) | Belum ada. Keputusan di PRODUCT.md: panel Files sendiri, Explorer bawaan sebagai cadangan. `explorer.exe` tidak diubah | Belum dikerjakan |
| 7 | Ikon sumber 256 px, cache LRU 64 (bagian 5) | `SrcPx()` = 1,28 × ukuran ikon (`win12shell.cpp:468`). Cache per ikon tanpa LRU. Komentar di `:454` masih menyebut "tile squircle" | Perlu keputusan ukuran |
| 8 | Kalender dengan agenda, cuaca (bagian 2) | Grid bulan ada. Agenda dan cuaca belum ada. Sumber belum diputuskan | Menunggu keputusan |
| 9 | Wi-Fi: nama jaringan | Nama adaptor (`GetAdaptersAddresses`). WLAN API tidak dipakai karena izin lokasi Windows 11 | Menunggu keputusan |
| 10 | Riwayat baterai di flyout | Belum ada. Flyout hanya kondisi saat ini | Belum dikerjakan |
| 11 | Sumber flyout: Native Wifi, Radios, WMI kecerahan, `PowerSetActiveScheme` | Belum dipakai. Audio, Perangkat, dan Penghemat membuka Settings | Tidak ada API publik untuk audio dan penghemat |
| 12 | Pengaturan Cepat 15 ubin (mockup) | Kode 18 ubin. Gulir dengan roda ada. Seret scrollbar belum ada (indikator saja) | Sinkronisasi mockup menunggu persetujuan |
| 13 | Bahasa UI Indonesia | `Night light` (`w12qs.inc:21`) dan `Cast` (`:24`) masih Inggris. `Hotspot`, `VPN`, `Bluetooth` kata pinjaman | Perlu perubahan kode dan build |
| 14 | Mode gelap default, terang juga bagus (bagian 1) | Gelap default (`g_themePref` = 1). Ubin Mode gelap QS menulis `Personalize` (`w12qs.inc:75–80`), tetapi tema shell tidak ikut berubah. Tema shell diatur `[shell] theme` di `settings.ini` (bawaan dark, kunci belum ada saat diperiksa), bukan `-Theme`. WhiteSur belum diputuskan | Menunggu keputusan |

### Timer dan pekerjaan saat diam

- `T_CLOCK` tiap menit (`win12shell.cpp:3110`).
- `T_STATUS` 10 detik: jaringan, baterai, volume, pil, dan `TrimWorkingSet(false)` (`:3421`; handler `:3126–3137`).
- `T_MEDIA` 3 detik (`:3422`).
- `T_FGPOLL` 500 ms: jendela aktif dan tray (`:3425`).
- `T_SYSW` 3 detik, hanya saat widget Sistem tampil (`w12widgets.inc:66`).
- `T_TRIM` 4 detik, sekali jalan, lalu dihentikan (`:3424`, `:3138`).
- `T_ANIM` 15 ms hanya saat animasi berjalan (`:1460`, `:1861`; berhenti di `:1918`).
- Ini bertentangan dengan prinsip 1 PRODUCT.md ("tidak ada pekerjaan saat diam"). Biaya CPU saat diam belum diukur.

### Belum diverifikasi

- Runtime dan tampilan di layar: dok bercahaya, animasi minimize, ikon app.
- Tampilan di 100%, 150%, dan 200% DPI. Mode gelap dan terang di layar.
- Gulir roda QS di layar.
- Interaksi khas mockup: cahaya di tepi dok dan ikon terangkat.
- `--exit` pada build lama sudah terbukti saat deploy 2026-11-06: shell dan pengawas berhenti. Kode ada di `win12shell.cpp:3307–3314` dan `win12guard.c:35`. Build baru yang terpasang belum diuji `--exit`-nya.
- Biaya CPU saat diam dan RAM.
- API NectarLink: masih mati di PC pengguna.

### Menunggu keputusan pengguna

1. Deploy berikutnya: perlu persetujuan baru. Deploy 2026-11-06 sudah dijalankan atas permintaan pengguna.
2. Kait tombol Windows (`WH_KEYBOARD_LL`).
3. NectarLink: (a) tahap 1 sekarang; (b) minta upstream menambahkan sinyal, Wi-Fi, dan `plugged` ke `/v1/devices` (brief baris 55); (c) aktifkan API lokal di PC.
4. Dua file backup `.cpp` di folder proyek (contoh: `win12shell-before-integrate-20261106-000514.cpp`): simpan atau hapus.
5. Sinkronisasi `mockup/desktop.html` dengan kode.
6. Wi-Fi: nama adaptor, atau daftar jaringan (butuh izin lokasi).
7. Ukuran ikon: `SrcPx()` saat ini, atau 256 px.
8. Kartu atau tab Ponsel, dan pil status ponsel di desktop.
9. Mode terang: WhiteSur atau tidak.
10. Pil atas saat flyout dok terbuka.
11. Tombol daya di footer Start.
12. Terjemahan `Night light`, `Cast`, dan kata pinjaman lain.
13. Sumber agenda kalender dan sumber cuaca.
14. Commit dan push: folder ini bukan repo git. Inisialisasi repo bila diminta, dan hanya atas nama akun pengguna.
