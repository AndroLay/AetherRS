# Serah-terima ke Opus: Win12 Shell

Tanggal: 2026-11-06. Dibuat sesi Haiku 5.5. Tidak ada kode yang diubah, tidak ada build, tidak ada deploy.

Cara membaca: nomor baris surface brief (baris 9–45), `w12qs.inc:9, 14–35`, `w12start.inc:7, 9, 46`, `PRODUCT.md:78`, dan `win12shell.cpp:79, 1055–1141` dicek ulang pada 2026-11-06. Kutipan kode dan dokumen lain berasal dari pemeriksaan sesi sebelumnya; cek ulang sebelum dijadikan bukti. Yang belum diuji di layar ditulis "belum diuji".

## Ringkasan (baca ini dulu)

1. Tombol Windows belum membuka Start Win12. Belum ada kait keyboard. Start dibuka dari ikon dok: `IT_SEARCH` dan `IT_START` sama-sama memanggil `PN_START` (`win12shell.cpp:2074–2075`; surface brief baris 34).
2. Kartu Ponsel di Start masih statis (`w12start.inc:168`, `:174`). Data NectarLink belum tersedia.
3. Footer Start belum punya tombol daya (surface brief baris 35).
4. Pengaturan Cepat sudah 18 ubin, lebar sama, dan bisa digulir menurut kode (`w12qs.inc:178`, `:61–64`; belum diuji di layar). Label dan daftar ubinnya belum sama dengan mockup (baris 41).
5. Ikon aplikasi sudah ikon Windows asli (`win12shell.cpp:357–367`). Mockup masih memakai squircle (`mockup\desktop.html` baris 57, 541).

Sesi baru: jalankan `"<USERPROFILE>/.claude/skills/impeccable/scripts/impeccable" context` sekali (skill impeccable, bagian Setup). Sebelum mengedit UI, baca `<USERPROFILE>\.claude\skills\impeccable\reference\craft-floor.md`. Mode: Operate (surface brief baris 10). Ini refinement, bukan redesign.

## 1. Permintaan pengguna (dengan kata sendiri)

- Dok di bawah tengah. Ujung dok hanya ikon Windows (kata pengguna).
- Tombol Windows membuka Start Win12, bukan desktop. Kondisi HP tampil di Start (surface brief baris 13).
- Kartu Ponsel di kolom kanan Start, lebar 272 dip. Kolom kiri Start harus seimbang.
- Pengaturan Cepat lengkap: Night light, Tampilan, Cast, Hotspot, dan lainnya. Semua ubin sama lebar dan bisa digulir.
- Ikon aplikasi: Windows asli, tanpa squircle dan tanpa WhiteSur (`PRODUCT.md:43`). Ini menggantikan permintaan awal "ikon bergaya macOS".
- Efek kaca tidak dominan, dan efek tidak berlebihan (kata pengguna).
- Bahasa Indonesia, jam 24 jam WIB (`PRODUCT.md:48`).
- Gelap default, terang opsional. Aksen `#0078D4` hanya untuk status hidup (surface brief baris 20).
- Tidak ada pekerjaan saat diam (`PRODUCT.md:60`; surface brief baris 12, 26).
- Kartu Ponsel memakai NectarLink selengkap mungkin (permintaan pengguna). Aturan data nyata: tanpa data palsu (surface brief baris 12).
- Panel Files sendiri, dengan Explorer bawaan sebagai cadangan (`PRODUCT.md:33`).
- Squircle ditolak (memori `win12-shell-project`, 2026-11-05).

Permintaan awal (ringkas): dok gelap berpendar, animasi minimize, jam dengan tanggal, ikon tray tersembunyi, manajemen RAM, dan performa tidak dikorbankan.

## 2. Target visual

- Acuan utama: lima gambar pengguna di `<USERPROFILE>\Downloads\ChatGPT Image Nov 5, 2026, 11_13_59 PM-1.png` sampai `-5.png` (`PRODUCT.md:54`; isi tiap gambar belum dicek ulang). Posisi kartu Ponsel mengikuti keputusan pengguna untuk desain: kartu di Start, bukan di desktop (surface brief baris 13).
- Mockup turunan: `mockup\desktop.html`. Surface brief: `.impeccable\surfaces\mockup-desktop-html.md`. Ukuran acuan 1280×800 logis, 1920×1200 pada 150% (baris 10). Mockup belum disinkronkan (baris 45). Jangan diubah sebelum pengguna setuju.
- Viewport pertama (baris 24): jam kiri atas, media kanan atas, Sistem di bawah media, Kalender kiri tengah, dok kapsul di bawah tengah (logo Windows, cari, Task View, sembilan aplikasi, tray). Start 780×618 di atas dok: cari di atas, Disematkan 6×3 dan Terbaru 2×2 di kiri, Ponsel 272 di kanan, pengguna dan daya di footer.
- Tesis (baris 18): malam yang tenang. Panel solid semi-transparan di atas wallpaper. Dok adalah satu-satunya sumber cahaya. Menolak taskbar Windows 11 tepi-ke-tepi, bar menu macOS, dan kaca sebagai dekorasi.
- Dunia gelap (baris 20): latar indigo malam; akrilik navy hampir solid, 80–90%; garis tepi tipis; satu bayangan lembut; ikon Windows asli; Segoe UI Variable.
- Dunia terang (baris 20): lilac daylight dengan panel putih hampir solid. WhiteSur sebagai dunia terang belum diputuskan (baris 14).
- Interaksi khas (baris 26): cahaya bergerak di tepi dok mengikuti kursor; ikon terangkat sedikit. Saat diam tidak ada gerak.
- Objek desktop (jam, media, Sistem, Kalender) hanya tampil di desktop kosong, dan tersembunyi saat Start atau flyout terbuka (baris 12).
- Finish (baris 28): DESIGN.md dibuat di akhir, dengan provenance setiap raster.

## 3. Keadaan kode (dicek 2026-11-06)

Build terpasang sejak sekitar 10:49 (memori `win12-shell-project`): prefiks hash shell `2F4FB647D929C9B1`, pengawas `FAEECABAFD9F6334`. Keluaran deploy terakhir: Build OK, peringatan kompiler 0, shell berjalan, pil dok terdeteksi. Build ini lebih baru daripada sumber terakhir (`w12panel.inc`, 03:09:58). `PRODUCT.md:72` ("belum dipasang", build 03:14) sudah usang. `--exit` pada build ini belum diuji.

Toolchain: MinGW-w64 di `C:\msys64\ucrt64\bin`. Build dan deploy diatur `deploy-win12.ps1` (folder sementara `%TEMP%\win12build`). `windres` gagal di Bash, jadi jalankan dari PowerShell.

| # | Area | Keadaan kode (baris) | Target dan selisih |
|---|---|---|---|
| 1 | Tombol Windows | Belum ada kait keyboard. Grep untuk `WH_KEYBOARD`, `SetWindowsHookEx`, dan `RegisterHotKey` kosong. Opsi `winkey` dibaca (`win12shell.cpp:106`) dan ditulis (`:121`), tetapi tidak dipakai untuk kait. Start dibuka dari ikon dok: `IT_SEARCH` dan `IT_START` sama-sama memanggil `PN_START` (`:2074–2075`). | Target: tombol Windows membuka Start Win12 (§1 dokumen ini). Dugaan: tombol Windows membuka Start bawaan (belum diuji). Win+D disebut `PRODUCT.md:30`, belum dicek di kode dan belum diuji. |
| 2 | Start, ukuran dan kolom | Panel 780×618 (`w12start.inc:7`). Kolom Ponsel 272 (`:125`). `START_PINS = 12` (`:7`). Penjelasan isi daftar di `:49`. `START_MAXQ = 63` (`:7`) membatasi buffer kueri `g_stQuery` (`:9`, dipakai di `:46`), bukan daftar. Label Disematkan (`:147`) dan Terbaru (`:156`). | Target: Disematkan 6×3, Terbaru 2×2 (baris 24, 36–37). Selisih: mockup 6×3, kode maksimal 12 pin. |
| 3 | Kartu Ponsel | Statis. Teks "NectarLink belum diaktifkan" (`w12start.inc:168`). Tombol "Atur ponsel" (`:174`) membuka `ms-settings:mobile-devices` (`:95`). Tidak memanggil NectarLink (`PRODUCT.md:75`). Tombol "Buka NectarLink" belum ada (`design-brief-opus.md:54`). | Target: kondisi HP dan aksi (baris 13, 24). Mockup memakai data contoh: Galaxy A35, 78%, 4G (mockup baris 409–418). Selisih: data live belum ada. API lokal NectarLink mati (`localApiEnabled: false` di `desktop-settings.json`), port 53320, hanya 127.0.0.1, dengan Bearer token. Keberadaan file token belum dicek, dan token tidak boleh dibaca (§6). Exe: `C:\Program Files\Nectarlink\nectarlink-desktop.exe`. API belum mengekspos sinyal, Wi-Fi, atau jenis jaringan (baris 38). |
| 4 | Footer Start | Tidak ada tombol daya. Footer berisi akun dan roda gigi (baris 35). Grep di `w12start.inc` untuk shutdown, restart, power, daya, tidur, dan sleep kosong. | Target: pengguna dan daya di footer (baris 24). |
| 5 | Pengaturan Cepat | 18 ubin (`w12qs.inc:16–33`): Wi-Fi, Bluetooth, Pesawat, Hotspot, VPN, Night light, Mode gelap, Tampilan, Cast, Proyeksi, Audio, Fokus, Aksesibilitas, Berbagi, Perangkat, Penghemat, Mikrofon, Pengaturan. 3 kolom, lebar sama (`w12qs.inc:9`, `:178`). Gulir roda 40 dip per takik (`:61–64`). Indikator gulir (`:187–195`). Label Inggris: Night light (`:21`), Cast (`:24`). | Mockup 15 ubin (baris 41). Hanya di mockup: Lokasi dan Teks langsung. Surface brief baris 41 menyebut hanya di kode: VPN, Tampilan, Audio, Perangkat, Pengaturan. Kode juga punya Mode gelap, Aksesibilitas, dan Mikrofon yang tidak disebut di baris 41; selisih lengkap belum dicocokkan ke mockup. Label mockup / kode: Lampu malam / Night light, Transmisikan / Cast, Jangan ganggu / Fokus, Mode pesawat / Pesawat, Hemat energi / Penghemat, Proyeksikan / Proyeksi, Hotspot seluler / Hotspot, Berbagi sekitar / Berbagi (baris 41). |
| 6 | Ikon aplikasi | Ikon asli Windows lewat `IShellItemImageFactory::GetImage` dengan `SIIGBF_ICONONLY` (`win12shell.cpp:357–367`, panggilan di `:364`). Sumber = `SrcPx()` = ceil(ukuran ikon × 1,28) (`:468`), dipakai di `:480`, `:526`, `:735`. Komentar squircle usang di `:454` dan `:1551`. Cache per ikon: klaim dokumen (`gambaran-desain-desktop.md:92`, `design-brief-opus.md:79`), belum dicek di kode. | Target: ikon asli tanpa squircle (`PRODUCT.md:43`). Selisih: mockup masih memakai squircle (`mockup\desktop.html` baris 57, 541; surface brief baris 42). Ukuran sumber: kode 1,28×, `PRODUCT.md:43` menulis 256 px (keputusan 6). Belum diuji di 100%, 150%, dan 200% (`PRODUCT.md:80`). |
| 7 | Wi-Fi di flyout | Nama adaptor dari `GetAdaptersAddresses` (`win12shell.cpp:851`). WLAN API tidak dipakai karena izin lokasi (`PRODUCT.md:78`). | Target: SSID "RumahKita_5G" di mockup (baris 445, 470; surface brief baris 40). Selisih: kode hanya menampilkan nama adaptor (keputusan 5). |
| 8 | Dok dan cahaya | `GlowUpdate()` ada (`win12shell.cpp:1822`, dipanggil di `:1366`). Nama variabel `g_glow` (surface brief baris 44). | Belum diuji di layar (`PRODUCT.md:74`). Interaksi khas (cahaya di tepi, ikon terangkat) belum diverifikasi di kode maupun di layar (baris 26). |
| 9 | Pil status ponsel di desktop | Belum ada (`PRODUCT.md:74`; surface brief baris 43). | Keputusan pengguna: kondisi HP di Start, bukan di desktop (surface brief baris 13). Tidak ada selisih kecuali keputusan 7. |
| 10 | Panel Files | Belum dibuat (`PRODUCT.md:76`). Explorer bawaan tidak diubah. | Target: panel Files sendiri, dengan Explorer sebagai cadangan (`PRODUCT.md:33`). |
| 11 | Kalender dan cuaca | Kalender grid bulan sudah ada (`PRODUCT.md:74`; baris 39). | Agenda dan cuaca belum ada. Sumbernya belum diputuskan (baris 14; keputusan 12). |
| 12 | Flyout Baterai dan Penghemat | Baterai hanya menampilkan kondisi saat ini, tanpa riwayat (`PRODUCT.md:79`). Audio, Perangkat, dan Penghemat membuka Settings (`PRODUCT.md:78`). | Riwayat baterai belum ada. |
| 13 | Timer saat diam | Prinsip "tidak ada pekerjaan saat diam" (`PRODUCT.md:60`) belum terpenuhi (`PRODUCT.md:82`). Timer yang dipasang: T_FGPOLL 500 ms (`win12shell.cpp:3425`), T_STATUS 10 s (`:3421`), T_MEDIA 3 s (`:3422`), T_CLOCK per menit (`:3110`), T_SYSW 3 s saat widget Sistem tampil (`w12widgets.inc:66`). T_TRIM 4 s sekali jalan (`:3424`). T_MEDIA_FAST 150 atau 350 ms (`:1055–1141`), kondisinya belum dicek. T_ANIM 15 ms saat animasi (`:1460`, `:1861`); apakah berhenti saat diam belum dicek. T_MINANIM 15 ms saat minimize (`:2841`, `:3141`). | Biaya CPU saat diam belum diukur. |
| 14 | Tema | Dibaca dari `[shell] theme`, default dark (`win12shell.cpp:108`), ditulis di `:122`. `win12.ps1:4` `$Theme = 'Dark'` tidak mengatur tema shell. Baris 28 dan 31–32 di `win12.ps1` menyebut `AppsUseLightTheme` dan `SystemUsesLightTheme` (tema Windows). Komentar `win12.ps1:9` usang. | Gelap default, terang opsional. Dunia terang di kode belum dicek. |
| 15 | Opasitas panel dan efek kaca | Belum dicek di kode. | Target: akrilik navy 80–90% (baris 20). Keluhan pengguna: kaca terlalu dominan, efek berlebihan. Ukur dulu sebelum mengubah. |
| 16 | DESIGN.md | Belum ada di root proyek (Glob, 2026-11-06). | Dibuat di akhir (surface brief baris 28). |

## 4. Selisih dengan target (urut prioritas dugaan, belum diukur di layar)

1. Tombol Windows belum membuka Start Win12 (item 1).
2. Kartu Ponsel masih statis, tanpa kondisi HP (item 3).
3. Footer Start belum punya tombol daya (item 4).
4. Pengaturan Cepat: label Inggris dan campuran label dibanding mockup (item 5).
5. Kaca dan efek: opasitas belum diukur (item 15). Dok bercahaya belum diuji (item 8).
6. Wi-Fi hanya menampilkan nama adaptor, bukan SSID (item 7).
7. Mockup masih memakai squircle, jadi mockup tidak lagi menjadi acuan untuk ikon (item 6).
8. Panel Files, agenda, dan cuaca belum ada (item 10, 11).

Langkah pertama sebelum mengubah kode: ambil tangkapan layar build sekarang dengan proses DPI-aware, di 150% (1920×1200, logis 1280×800; memori `display-1920x1200-150pct`). Bandingkan dengan §2, dan catat selisih per area beserta koordinatnya. Jangan menyatakan "sesuai target" tanpa tangkapan layar.

## 5. Keputusan

Nomor di sini = nomor di `gambaran-desain-desktop.md:190–205` dikurangi 1. Saran adalah default dari sesi ini, bukan keputusan pengguna.

| # | Keputusan | Saran | Status |
|---|---|---|---|
| 1 | Kait tombol Windows (`WH_KEYBOARD_LL`) membuka Start Win12 | Ya. Bisa dimatikan lewat `winkey=0` | Perlu jawaban pengguna |
| 2a | NectarLink tahap 1: tombol "Buka NectarLink" dan status tanpa data live | Ya | Konfirmasi |
| 2b | Minta upstream menambah sinyal, Wi-Fi, dan `plugged` ke `/v1/devices` (`design-brief-opus.md:55`) | Tunda | Perlu persetujuan. Ini permintaan ke pihak lain |
| 2c | Mengaktifkan API lokal di PC | Tunda | Perlu persetujuan. Mengubah pengaturan aplikasi lain |
| 3 | Dua backup `.cpp` di folder proyek | Simpan | Hapus hanya dengan persetujuan |
| 4 | Sinkronkan mockup dengan kode | Setelah Opus selesai dan pengguna setuju | Tunggu |
| 5 | Wi-Fi: nama adaptor atau daftar jaringan/SSID | Nama adaptor (sudah di kode) | SSID butuh izin lokasi |
| 6 | Ukuran sumber ikon: 1,28× (kode) atau 256 px (`PRODUCT.md:43`) | 1,28×, lalu uji di 150% | Perlu jawaban pengguna |
| 7 | Kartu Ponsel di Start, tanpa pil atau tab di desktop | Ya (baris 13, 43) | Konfirmasi |
| 8 | Mode terang: WhiteSur atau lilac daylight | Lilac daylight sesuai surface brief baris 20 (panel putih hampir solid). WhiteSur hanya jika pengguna memilihnya; baris 14 masih terbuka | Konfirmasi |
| 9 | Pil atas (jam dan media) saat flyout dok terbuka | Sembunyikan (baris 12) | Konfirmasi |
| 10 | Tombol daya di footer Start | Tidur, Mulai ulang, Matikan. Matikan dan Mulai ulang minta konfirmasi (saran sesi ini; surface brief baris 24 menyebut daya di footer) | Konfirmasi |
| 11 | Label Pengaturan Cepat dalam Bahasa Indonesia | Pakai label mockup (baris 41) | Konfirmasi |
| 12 | Sumber agenda kalender dan cuaca | Grid saja. Cuaca ditunda (baris 14, 39) | Konfirmasi |
| 13 | Git | Folder ini bukan repo. Inisialisasi hanya bila diminta. Commit atas nama pengguna, tanpa atribusi Claude | Tunggu permintaan |

Jawaban yang dibutuhkan dari pengguna: keputusan 1 dan 6. Keputusan 9 cukup dikonfirmasi.

## 6. Jangan dilakukan tanpa persetujuan baru

- Deploy (`deploy-win12.ps1`) atau menghentikan shell yang berjalan. Deploy berikutnya perlu persetujuan baru (`gambaran-desain-desktop.md:192`). `--exit` belum diuji.
- Memasang kait keyboard, atau mengubah `settings.ini` (`winkey`, `theme`).
- Menulis ke NectarLink, mengaktifkan API lokal, atau membaca isi token. Token tidak boleh dibaca atau ditampilkan.
- Commit, push, atau `git init`.
- Menghapus cadangan (`*-before-deploy-*.exe`, `win12shell-before-*.cpp`, cadangan 2026-11-05) atau folder `<USERPROFILE>\Pictures\win12-concept\`. Pertanyaan penghapusan folder itu belum dijawab.
- Mengubah `mockup\desktop.html`, surface brief, `PRODUCT.md`, atau `design-brief-opus.md`. `PRODUCT.md:72` sudah usang, tetapi biarkan sampai pengguna meminta.

## 7. Urutan kerja yang disarankan

1. Tangkapan layar build sekarang (lihat §4). Tidak mengubah apa pun.
2. Perubahan kecil yang tidak butuh keputusan lanjutan. Baca `craft-floor.md` dulu:
   - Tombol daya di footer Start, `w12start.inc` (item 4; keputusan 10).
   - Label Pengaturan Cepat, `w12qs.inc:21, :24` (item 5; keputusan 11).
   - Hapus komentar squircle usang (`win12shell.cpp:454`, `:1551`).
3. Kartu Ponsel tahap 1, setelah keputusan 2a: tombol "Buka NectarLink" dan status tanpa data live. Rincian di `design-brief-opus.md:40–67`.
4. Tombol Windows membuka Start Win12, setelah keputusan 1.
5. Kurangi pekerjaan saat diam (item 13). Ukur CPU dulu.
6. Dok: cahaya tepi dan ikon terangkat (item 8), setelah ada tangkapan layar.
7. Kaca dan efek: ukur opasitas (item 15), lalu bandingkan dengan 80–90% (baris 20).
8. Panel Files: desain dulu (item 10).
9. Build dan deploy hanya setelah pengguna setuju.
10. DESIGN.md dan sinkronisasi mockup, paling akhir.

## 8. Uji di layar (setelah deploy, dengan persetujuan)

- Dok: cahaya mengikuti kursor, ikon terangkat sedikit. Geser ikon lalu lepas (belum diuji; `design-brief-opus.md:38`).
- Klik ikon Start di dok: Start terbuka, kartu Ponsel 272 dip di kanan (`w12start.inc:125`).
- Tekan tombol Windows: catat apa yang terbuka. Dugaan: Start bawaan (belum diuji).
- Pengaturan Cepat: gulir roda mouse. Semua ubin sama lebar (`w12qs.inc:178`).
- Ikon aplikasi pada 100% dan 150%: tajam, tanpa squircle (`PRODUCT.md:80`).
- CPU saat diam: ukur (`PRODUCT.md:82`).
- DPI 100%, 150%, dan 200%.
- Animasi minimize (`win12shell.cpp:2841`, `:3141`): belum diuji.
- Mode terang: setelah keputusan 8.

## 9. Aturan kerja

- Bahasa Indonesia. Nama, identifier, dan kutipan tetap asli.
- Sebelum menyatakan status, cek kode dan sebut nomor barisnya. Yang belum diuji di layar ditulis "belum diuji" (memori `feedback-verifikasi-sebelum-klaim`).
- Sebelum mendesain, tulis ulang permintaan dengan kata sendiri, lalu usulkan.
- Refinement, bukan redesign. Mode Operate: presisi dan konsistensi lebih penting daripada ekspresi (surface brief baris 10; definisi Operate dari skill impeccable).
- Kartu Ponsel tidak boleh berisi data palsu. Angka di mockup hanya contoh.
- PowerShell 5.1: tidak ada `&&` dan `||`.
- Sesi Opus: pencarian luas ke subagent Explore. Log, tes, dan keluaran besar ke Haiku. Penalaran, keputusan, dan edit di sesi utama.
- Kuota pengguna terbatas. Jaga keluaran pendek.

## 10. Berkas

- `handoff-opus.md`: file ini.
- `design-brief-opus.md`: brief lengkap. Baris 5 menyatakan pembaruan 2026-11-05 yang menggantikan isi lama. Bagian 16 (baris 213–224) berisi status.
- `gambaran-desain-desktop.md`: keputusan terbuka (`:190–205`), aturan deploy (`:192`), langkah impeccable (`:120–128`).
- `PRODUCT.md`: konteks produk (baris 11, 30, 33, 43, 48, 54, 60, 68) dan status (`:70–82`).
- `.impeccable\surfaces\mockup-desktop-html.md`: target, batasan, dan status (`:10–45`).
- `mockup\desktop.html`: acuan turunan, belum disinkronkan.
- Kode: `win12shell.cpp`, `w12start.inc`, `w12qs.inc`, `w12flyout.inc`, `w12panel.inc`, `w12widgets.inc`, `win12shell.rc`, `win12.ps1`, `win12guard.c`, `deploy-win12.ps1`.
- Skill impeccable: `<USERPROFILE>\.claude\skills\impeccable\` (`reference\craft-floor.md`).
- Memori: `win12-shell-project`, `feedback-verifikasi-sebelum-klaim`, `display-1920x1200-150pct`.
