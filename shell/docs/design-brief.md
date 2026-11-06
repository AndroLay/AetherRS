# Brief desain Win12 Shell untuk Opus (draf 1)

Status: catatan. Implementasi sebagian per 2026-11-06, lihat bagian 16. Dibuat 2026-11-05.

> **Pembaruan 2026-11-05 (lebih baru dari isi di bawah):** sumber keputusan terbaru adalah `PRODUCT.md` dan mockup `mockup/desktop.html` (revisi 2). Ringkasnya: ikon asli Windows (bukan squircle); kondisi HP tampil di panel Start, bukan di desktop atau tab; tombol Start memakai logo Windows; kaca tidak dominan; UI bahasa Indonesia dengan `21.41 WIB`; panel Files sendiri dengan acuan gambar Explorer dari user. Bila isi di bawah bertentangan, ikuti pembaruan ini.
PRODUCT.md belum ada. Setiap butir yang bersifat asumsi diberi tanda **[asumsi]**.

## 1. Tujuan

Win12 Shell menjadi lapisan desktop native Windows (Win32, Direct2D, DWM) yang terasa seperti konsep Windows 12: kaca lembut, kartu widget, dok mengambang, Start yang lebih kaya dari Phone Link, dan Explorer dengan bahasa visual yang sama. Tetap ringan, dan tidak rusak oleh Windows Update.

## 2. Sumber referensi dan batasannya

- **Gambar "Luminous Windows 11 Glass Desktop"** (Downloads): acuan utama. Diambil: wallpaper lavender-biru dengan garis cahaya, pil jam kiri atas, pil media kanan atas, kartu cuaca, ring CPU/RAM/GPU, kalender dan agenda, dok mengambang dengan tray, Explorer dengan sidebar dan kartu Quick access. Tidak diambil: logo Windows, ikon bawaan Windows, dan proporsi yang bertentangan dengan aturan pil atas (hanya di desktop).
- **Diskusi Microsoft Tech Community "My Vision of the Windows 12 UI"** (7 Maret 2026, kikero_exe): konsep pribadi, bukan pengumuman resmi. Teks menyebut inspirasi dari Ubuntu (animasi halus), serta Android dan macOS untuk lock screen, widget, top bar, dan animasi. Enam gambar lampirannya belum terbaca. Opus perlu membukanya di browser dan mencatat detail taskbar, Start, Explorer, dan ikon.
- **Tiga video YouTube** (7oK2T5HEXdo, 1k1vz9PD7O4, 7ZEYQ30iBTc): tidak bisa dianalisis. Ketiga halaman hanya memberi respons stub yang identik dengan judul "Introducing Windows 12 (Concept)", tanpa deskripsi atau bab. Belum terverifikasi apakah ketiganya memang video berbeda, karena responsnya sama persis. Tidak ada frame, transkrip, atau aset yang diambil dari video. Untuk pemetaan per bagian dibutuhkan daftar bab atau deskripsi dari user.
- **macOS**, diadopsi sebagai prinsip, bukan aset: bar menu atas yang ringkas; Control Center yang dikelompokkan; Notification Center dengan widget; pencarian ala Spotlight; Task View ala Mission Control; transisi jendela yang berkelanjutan dan konsisten.
- **Aturan hak:** tidak menyalin logo, ikon, font, atau wallpaper pihak lain. Ikon dan wallpaper dibuat orisinal. Font yang dipakai adalah font sistem yang sudah terpasang.

## 3. Mode dan kerangka impeccable

- **Mode: Operate** untuk dok, Start, Explorer, dan flyout. Kejelasan, konsistensi, dan kebiasaan native lebih penting daripada ekspresi. Ambisi ditunjukkan lewat presisi, material, dan gerak. Widget di desktop boleh diperlakukan sebagai permukaan yang dilihat sekilas.
- **Penggantian dunia visual:** dari WhiteSur terang dengan aksen #0078D4 (catatan memori proyek) ke dunia "Luminous Glass". Ini penggantian, bukan perbaikan: gaya lama diperlakukan sebagai anti-referensi. **Mode gelap menjadi default, dan mode terang juga dirancang dalam dunia yang sama. Aksen #0078D4 sudah dikonfirmasi user. Penggantian WhiteSur sebagai dunia terang belum dikonfirmasi eksplisit** (lihat bagian 10).
- **Langkah wajib sebelum desain final:** jalankan `init` (`reference/init.md`) untuk menulis PRODUCT.md. Setelah itu ikuti `reference/new-work.md` langkah 4 (komit dunia visual) dan langkah 5 (catat keputusan di DESIGN.md).

## 4. Komponen

### 4.1 Desktop dan wallpaper
- Wallpaper orisinal dengan nuansa lavender-biru dan garis cahaya halus. Versi gelap adalah default, dan versi terang tersedia sebagai pilihan.
- Pil jam kiri atas (jam dan tanggal) dan pil media kanan atas. **Aturan user:** keduanya hanya tampil di desktop. Tidak tampil saat jendela app, popup sistem, atau flyout dok aktif.
- Kolom widget kanan: cuaca, ring CPU/RAM/GPU, kalender dengan agenda, kartu media besar.
- Ikon desktop: **[asumsi]** tidak ditampilkan secara default. Belum diputuskan.

### 4.2 Dok dan tray
- Pil mengambang di tengah bawah, kaca dengan radius penuh.
- Ikon app dengan titik indikator aktif. Efek magnify tetap seperti sekarang. Ikon app memakai ikon asli Windows (lihat 4.6).
- Tray: chevron, Wi-Fi, volume, baterai dengan persen, jam dan tanggal, bel notifikasi.
- Drag ikon: animasi halus dan tanpa patah-patah. Ini sudah diperbaiki di kode, tetapi belum diuji di layar.

### 4.3 Start
- Panel dari dok, dengan kolom kiri berisi pencarian di atas, Pinned grid, dan Recommended atau Recent.
- Kartu **Ponsel** di kolom kanan panel Start (panel tetap, bukan tab): status dan aksi dari ponsel, seperti Phone Link di Start, dengan tombol buka NectarLink untuk fitur yang belum ada di sini. Target user: selengkap mungkin.
- **NectarLink terpasang** di `C:\Program Files\Nectarlink\nectarlink-desktop.exe` dan sedang berjalan saat diperiksa. Sumber: `github.com/thtbee/nectarlink`, versi terbaru v0.1.4.
  - **Status yang sudah bisa dibaca lewat API** (saat API aktif): `GET /v1/devices` memberi `id`, `name`, `platform`, `online`, `link` (lan, usb, relay, connecting, offline), dan `battery` (`level`, `charging`). `GET /v1/clipboard` memberi teks dan 20 riwayat terakhir. `GET /v1/timeline?limit=&q=` memberi item bertipe file, clip, link, photo, recording, session. Tidak ada pesan atau notifikasi di timeline.
  - **Aksi lewat API:** `POST /v1/send`, `/v1/clipboard`, `/v1/notify`, `/v1/ring`, `/v1/play-on-phone`, `/v1/camera`.
  - **Ada di data, tidak diekspos API:** `cell_bars` (0-4), `cell_type` (5G, LTE, 4G, 3G, 2G), `wifi_bars` (0-4), `plugged` (ac, usb, wireless), dan `full_in` (menit). Sumber: struct `Battery` di `core/nectarlink-protocol/src/messages.rs`. Desktop memakainya di `desktop/app/src/bridge/devices.rs` (role cellBars, cellType, wifiBars, plugged, fullIn). Handler `handle_get_devices` di `desktop/app/src/local_api.rs` hanya memetakan `level` dan `charging`.
  - **Ada di protokol dan desktop, tidak diekspos API:** notifikasi (notify.snapshot, posted, removed), SMS dan chat (sms.threads, sms.messages), panggilan (call.state, call.log, call.sims), media (media.state), foto (photos.*), dan toggle ponsel (phone.toggles). Database lokal app berisi 1 perangkat tepasang, 32 thread chat, 143 pesan, dan 15 item timeline. Yang dihitung hanya jumlah baris. Isi tidak dibaca dan tidak boleh ditampilkan.
  - **Aktivasi:** API default mati. Saat diperiksa, `desktop-settings.json` berisi `"localApiEnabled": false` dan `localApiPort: 53320`, dan `api-token.json` belum ada. Nama key sudah dikonfirmasi. API hanya listen di 127.0.0.1, wajib `Authorization: Bearer <token>`, dan request yang membawa header `Origin` ditolak 403.
  - **Dokumentasi (dikoreksi):** `docs/api.md` ada dan memuat 9 endpoint, sesuai route di `local_api.rs`. Protokol ada di `docs/protocol/v0.md` dan `docs/protocol/notifications.md`. Model keamanan ada di `docs/technical/security-model.md`. Catatan sebelumnya yang menyebut dokumentasi tidak ada sudah tidak berlaku. Dokumen PLAN lama bisa berbeda dari kode. Ikuti `local_api.rs` dan `docs/api.md`.
  - **Port 54586 (dikoreksi):** hanya loopback (127.0.0.1), tersambung ke server ADB di 5037. Catatan sebelumnya yang menyebut 0.0.0.0 keliru.
  - **Lisensi (dikoreksi):** `desktop/` GPL-3.0-or-later. `core/`, `protocol/`, `ffi/`, dan `adb/` MPL-2.0. Memanggil API dari proses terpisah tidak menyalin kode. Menyalin kode dari `local_api.rs` membuat proyek ini tunduk GPL-3.0. Lisensi proyek ini belum diputuskan.
  - **Windows:** README menyebut Windows 10 (2004+) atau 11. Fitur Phone as webcam butuh Windows 11.
  - **Pilihan integrasi** (perlu keputusan user, lihat bagian 15):
    - (a) Tahap 1 (usulan, belum ada di kode): kartu Ponsel menampilkan tombol buka NectarLink dan status "NectarLink belum diaktifkan", tanpa data live. Tidak butuh persetujuan tambahan. Kode saat ini: teks "NectarLink belum diaktifkan" (w12start.inc:168) dan tombol "Atur ponsel" (:174, membuka ms-settings:mobile-devices di :95). Tombol buka NectarLink belum ada.
    - (b) Minta upstream menambahkan field sinyal, Wi-Fi, dan plugged ke `/v1/devices`. Perubahannya kecil, sekitar 10 baris. Ini keluar ke pihak lain dan butuh persetujuan.
    - (c) Aktifkan API lokal, lalu baca `/v1/devices` setiap 30-60 detik saat panel Start terbuka. Ini mengubah pengaturan aplikasi pihak ketiga dan butuh persetujuan.
    - Rekomendasi: (a) sekarang, lalu (c) setelah disetujui. (b) hanya bila user ingin sinyal dan Wi-Fi.
  - **Rencana untuk Opus (kartu Ponsel):**
    1. Tahap 1, tanpa persetujuan: kartu Ponsel hanya membaca status. Cek `localApiEnabled` dan keberadaan `api-token.json`, lalu tampilkan keadaan kosong dan tombol buka NectarLink. Tidak ada perubahan pada NectarLink.
    2. Tahap 2, setelah (c) disetujui: polling `GET /v1/devices` setiap 30-60 detik, hanya saat panel terbuka. Timeout 1 detik. Jika gagal, diam-diam tampilkan "tidak terhubung". Token dibaca dari `api-token.json`, disimpan di memori saja, tidak ditulis ke settings.ini atau log, dan tidak ditampilkan.
    3. Tampilkan nama, online, link, baterai, dan status charging. Tambahkan aksi Ring, Send, dan Clipboard. Tampilkan 5 item terbaru dari `/v1/timeline`.
    4. Tahap 3, setelah (b) disetujui dan upstream merilisnya: isi bar sinyal, Wi-Fi, dan tipe jaringan. Layout sudah harus disiapkan sejak tahap 2 agar tidak perlu diubah.
    5. Tahap 4, tidak direkomendasikan sekarang: notifikasi, SMS, panggilan, dan foto. Tidak ada endpoint, dan butuh perubahan besar di upstream. Jangan membaca file database atau JSON NectarLink secara langsung.
    6. Perilaku: idle nol saat panel tertutup, tanpa timer saat tidak terlihat, cache hasil terakhir beserta waktunya, dan batas ukuran respons.
    7. Uji: API mati (status kosong), API aktif (data muncul), token salah (401 ditangani), dan request tidak mengirim header `Origin`.
- **Jangan** memakai kode atau aset Phone Link. Opus perlu membandingkan data yang ditampilkan Start bawaan dengan daftar di atas.

### 4.4 Explorer
- **Keputusan user:** Explorer yang sekarang disukai dijadikan dasar, lalu dikembangkan lebih jauh. [asumsi] Yang dimaksud adalah File Explorer bawaan Windows 11 yang dipakai user saat ini. Pendekatannya: aplikasi file pendamping native Win32 dan Direct2D yang meniru tata letak itu, lalu menambah fitur. Explorer bawaan tetap dipakai untuk fungsi yang belum diganti.
- **Tidak disarankan:** memodifikasi `explorer.exe`. Ini rapuh terhadap Windows Update dan berisiko merusak shell.
- Elemen dari gambar: sidebar (Home, Gallery, OneDrive, folder yang di-pin, This PC, Network), command bar dengan ikon, kartu Quick access berwarna, daftar Recent files dengan lokasi dan waktu, panel detail dengan pratinjau dan bar penyimpanan.

### 4.5 Flyout dan panel
- Quick Settings (Wi-Fi, suara, baterai), kalender, dan notifikasi. Mengikuti rencana P3 (`win12panels.inc`, maksimal 300 baris).
- Kartu kaca dengan pengelompokan dan toggle yang jelas.

### 4.6 Ikon
- **Keputusan user (2026-11-05, menggantikan keputusan squircle): ikon app memakai ikon asli Windows apa adanya.** Tanpa squircle, masker, pelat, atau bayangan. Berlaku di dok, Start, Task View, dan panel Files. Panel Files memakai ikon File Explorer. Alasan user: contoh squircle terlalu jauh dari WhiteSur.
- **Teknik:** ambil ikon lewat `IShellItemImageFactory` (API terdokumentasi), skalakan sekali ke ukuran fisik (ukuran logis × skala DPI), lalu simpan di cache per ikon. Tidak ada pekerjaan per frame. Rencana awal: 256 px, Direct2D, dan LRU 64. Kode saat ini: sumber `SrcPx()` = 1,28 × ukuran ikon, skala WIC Fant, dan cache tanpa LRU (`win12shell.cpp:468`, `:1568`). Mockup HTML tidak memanggil API ikon, jadi ukuran 256 px belum pernah diuji.
- **Ukuran:** dok 34 px logis, grid Start 36 px, daftar file 32 px. Hover memberi latar sorot membulat seperti taskbar Windows.
- **Ikon UI shell** (tray, kontrol, Start, Task View): set orisinal dengan garis 1,5–2 px pada ukuran 16, 20, 24, dan 32 px, sudut membulat. Tombol Start memakai logo Windows (permintaan user).

### 4.7 Task View
- Bentuk ala Mission Control. Tampilan lama sudah ditolak user, jadi harus didesain ulang.

### 4.8 Lock screen dan pengalaman pertama (opsional)
- Diambil dari referensi Tech Community dan macOS. **Tidak wajib** di draf 1 kecuali user memintanya.

## 5. Gaya visual (token awal, perlu diuji)

- **Kaca:** fill putih 60–70% alpha dengan blur, dan fallback solid saat hemat daya atau transparansi dimatikan di Windows.
- **Radius:** pil penuh. Kartu 16–20 px pada 100%. Kontrol 8–10 px.
- **Bayangan:** satu lapis lembut.
- **Aksen:** #0078D4, sudah dikonfirmasi user.
- **Tipografi:** Segoe UI Variable, font sistem.
- **Warna teks:** hampir putih pada mode gelap (default), hampir hitam pada mode terang. Kontras kedua mode diuji.
- **Spasi:** grid 4 px.

## 6. Gerak

- Durasi 120–240 ms. Ease-out untuk kemunculan. Spring halus untuk drag dan dok.
- Tidak ada animasi yang menghalangi input.
- Tidak ada animasi saat idle. Timer berhenti ketika tidak ada yang bergerak.
- Hormati pengaturan **Reduce motion** Windows (`SPI_GETCLIENTAREAANIMATION`).

## 7. Performa dan RAM

- **Baseline terukur** (2026-11-05): `win12shell.exe` 13,6 MB working set, `win12guard.exe` 0,8 MB, `explorer.exe` 545 MB. Explorer bukan milik proyek.
- **Usulan target** (perlu diukur ulang): shell dan guard di bawah 30 MB saat idle dengan panel tertutup, dan di bawah 80 MB saat panel terbuka. CPU idle mendekati 0%.
- Blur dan kaca di-cache sebagai bitmap, dan hanya digambar ulang saat berubah.
- Ikon app: cache bitmap per ikon. Target: cache ikon di bawah 5 MB, dan tidak ada pekerjaan ikon saat idle. Diukur sebelum dan sesudah.
- **Batasan jujur:** RAM `explorer.exe` tidak bisa dikurangi tanpa mengubah Windows. Yang bisa diukur dan dikendalikan adalah komponen kita, pemakaian CPU saat idle, dan biaya render kaca.

## 8. Aman terhadap Windows Update

- Hanya API Win32, DWM, dan Direct2D yang terdokumentasi. Tidak ada API tidak terdokumentasi, tidak ada patch DLL, dan tidak ada perubahan di folder sistem.
- Registri hanya di HKCU (Run key). Tidak ada perubahan di HKLM.
- Taskbar bawaan disembunyikan lewat hook. Bila Explorer restart atau update memunculkannya lagi, hook `EVENT_OBJECT_SHOW` menyembunyikannya kembali.
- Guard me-restart shell yang crash. `win12.ps1 Off` mengembalikan taskbar bawaan.
- **Wajib diuji** setelah setiap Windows Update besar: taskbar bawaan tidak muncul, dok tetap berfungsi, dan pil atas tetap mengikuti aturan desktop.

## 9. Draf yang diminta dari Opus (satu dokumen dengan gambar)

1. Desktop penuh pada 1920×1200 dengan skala 150%, dua varian: gelap (default) dan terang. (2 gambar)
2. Close-up dok dan tray. (1 gambar)
3. Panel Start, termasuk kartu Ponsel dengan data yang tersedia dan yang belum. (1 gambar)
4. Widget dan flyout: kalender, notifikasi, Quick Settings. (2 gambar)
5. Explorer yang dikembangkan dari tampilan yang disukai user. (1 gambar)
6. Task View. (1 gambar)
7. Lembar ikon: ikon asli Windows pada 100% dan 150%. (1 gambar)
8. Ringkasan token dan gerak.

**Cara membuat gambar:** mockup HTML lalu di-screenshot dengan `playwright-cli`. Alternatifnya Figma MCP, bila user ingin file Figma.

## 10. Keputusan user (sudah dijawab)

1. **Explorer:** Explorer yang sekarang disukai user dijadikan dasar, lalu dikembangkan lebih jauh. [asumsi] Maksudnya File Explorer bawaan Windows 11 yang dipakai sekarang. Lihat bagian 4.4.
2. **Aksen:** tetap #0078D4.
3. **Mode default:** gelap. Mode terang juga harus dirancang dengan kualitas yang sama.
4. **NectarLink:** user ingin integrasi selengkap mungkin, seperti Phone Link di Start. Hasil pemeriksaan repo: API lokal ada, tetapi untuk status ponsel hanya baterai yang bisa dibaca. Lihat bagian 4.3. Keputusan lanjutan masih dibutuhkan.
5. **Ikon:** ikon asli Windows apa adanya (keputusan 2026-11-05, menggantikan squircle). Tetap tajam, tanpa beban performa tambahan. Lihat bagian 4.6.
6. **Video:** belum ada daftar bab dari user. Pemetaan per bagian belum dikerjakan.

## 11. Langkah untuk Opus

1. Jalankan `init` dan tulis PRODUCT.md. Interview dengan user bila perlu.
2. Ikuti `new-work.md` langkah 4 dan 5: tulis DESIGN.md dan surface brief untuk tiap permukaan.
3. Buat draf sesuai bagian 9.
4. Verifikasi gambar pada 100% dan 150%.
5. Implementasi hanya setelah user menyetujui draf.

## 12. Checklist permintaan asli user

Status per 2026-11-05. "Ada di kode" berarti ada di `win12shell.cpp`, belum tentu sudah diuji di layar.

| No | Permintaan | Status |
|---|---|---|
| 1 | Gaya gelap | Default gelap (`g_themePref` = 1) sesuai jawaban user. Tema shell dibaca dari `[shell] theme` di settings.ini, bukan dari `-Theme`. Mode terang juga dirancang (bagian 10 no. 3). |
| 2 | Dok bercahaya | **Belum ada.** Kata "glow" tidak ditemukan di kode. Perlu desain dan implementasi baru. |
| 3 | Animasi minimize ala macOS | Ada (`T_MINANIM`, `MinAnimStep`). Belum diuji di layar. |
| 4 | Jam dengan tanggal | Ada (pil jam kiri atas, format "ddd, MMM d"). |
| 5 | Ikon tray tersembunyi | Perlu diperiksa di kode. Brief menargetkan chevron (bagian 4.2). |
| 6 | Setiap perubahan bisa dibatalkan | Ada. Deploy membuat cadangan `*-before-deploy-<ts>.exe`, dan `win12.ps1 Off` mengembalikan taskbar bawaan. |
| 7 | Win12 aktif dengan taskbar bawaan tersembunyi | Ada. Taskbar disembunyikan lewat `SW_HIDE`, dan `EVENT_OBJECT_SHOW` menyembunyikannya kembali. |
| 8 | Warna WhiteSur | Aksen #0078D4 tetap. Default gelap. Penggantian WhiteSur sebagai dunia terang belum dikonfirmasi eksplisit. |
| 9 | Manajemen RAM | Sebagian. Baseline sudah diukur. Target di bagian 7 belum diukur ulang. RAM `explorer.exe` di luar kendali proyek. |
| 10 | Ikon mirip macOS tanpa mengganggu performa | Diganti oleh keputusan user 2026-11-05: ikon asli Windows, tajam, dan di-cache (bagian 4.6 dan 7). Squircle sudah dicoba di mockup lalu ditolak. |
| 11 | Start muncul seperti Phone Link, tapi lebih bagus | Ditafsirkan sebagai kartu Ponsel di Start (bagian 4.3). Lihat bagian 13. |

## 13. Jawaban user yang sudah ada

Jawaban ini diambil dari transkrip pertanyaan pilihan di sesi sebelumnya. Opus tidak perlu bertanya ulang kecuali ada alasan kuat.

- **Gerak dok dan popup:** "Halus, presisi (Recommended)". Alternatif yang tidak dipilih: "Minimal".
- **Notifikasi:** "Balon dari aplikasi (Recommended)". Alternatif yang tidak dipilih tidak tercatat di hasil.
- **Panel Wi-Fi:** "Tidak, status adaptor saja (Recommended)". Artinya SSID dan kekuatan sinyal tidak ditampilkan. Alternatifnya "Ya, tampilkan SSID dan sinyal" lewat WLAN API dengan izin lokasi.
- **Ikon app:** ikon asli Windows apa adanya (keputusan terakhir 2026-11-05, setelah user melihat mockup squircle). Lihat bagian 4.6.
- **Panel Wi-Fi:** jawaban lama di atas memilih status adaptor saja, tetapi gambar contoh user 2026-11-05 menampilkan daftar jaringan. Mockup mengikuti contoh terbaru. Daftar jaringan lewat WLAN API butuh izin lokasi Windows; konfirmasi ke user sebelum implementasi.
- **Koreksi user soal pil dan jam:** jam kiri atas dan pil media kanan atas hanya tampil di desktop. Tidak tampil saat app dibuka, ditutup, atau flyout dok aktif. Kasus Brave sudah ditangani di kode tetapi belum diuji.
- **Koreksi user soal Win+D:** dok tidak boleh ikut turun. Diperbaiki di kode, belum diuji.
- **Koreksi user soal drag ikon:** harus halus, tidak patah-patah. Diperbaiki di kode, belum diuji.
- **Task View:** tampilan lama ditolak user. Harus didesain ulang.

**Interpretasi yang perlu dikonfirmasi user:** "Start muncul seperti phone link tapi lebih bagus" dibaca sebagai kartu Ponsel di dalam panel Start (bagian 4.3). Ini [asumsi] sampai user membenarkan.

## 14. Fungsi yang harus dipertahankan

Ini perilaku yang harus dipertahankan dan tidak boleh rusak oleh redesign. **Status di kode belum terbukti.** Di `win12shell.cpp` dan `w12*.inc` tidak ada kait keyboard atau `RegisterHotKey`, dan `GetAsyncKeyState` hanya dipakai untuk Win+D dan Win+M (`win12shell.cpp:2814–2815`). Jadi tombol Windows dan kombinasinya dikelola Windows, bukan Win12 Shell. Belum diuji di layar. Lihat bagian 16 butir 10.

- **Win+A**: panel cepat dengan IT_NET, IT_VOL, dan IT_BAT. Tombol ini belum ditangani Win12 Shell.
- **Win+N**: panel kalender dan notifikasi dengan IT_TCLOCK, IT_CLOCK, dan IT_BELL. Tombol ini belum ditangani Win12 Shell. Ikon jam dan lonceng di dok mengirim Win+N ke Windows (`win12shell.cpp:2080`).
- **Win+S**: pencarian (IT_SEARCH). Tombol ini belum ditangani Win12 Shell.
- **Win**: Start (IT_START). Tombol ini belum ditangani Win12 Shell.
- **Win+Tab**: Task View (IT_TASKVIEW). Tombol ini belum ditangani Win12 Shell. Ikon Task View di dok mengirim Win+Tab ke Windows (`win12shell.cpp:2076`).
- **IT_NOTE**: membuka NOTE_APP.
- **Klik ikon app di dok**: `ClickApp` dan `LaunchApp`, termasuk perilaku minimize atau restore.
- **Guard**: `win12guard.exe` me-restart shell yang crash, maksimal 3 kali dalam 120000 ms. Jangan dihapus atau dilemahkan.
- **Deploy dan rollback**: `deploy-win12.ps1` tidak memakai `Stop-Process`. Jangan diubah tanpa alasan.

## 15. Pekerjaan lama yang masih terbuka

- **P2, jalur klik dok untuk IT_VOL, IT_NET, IT_BAT:** usang. Dispatch sudah ada di `win12shell.cpp:2077–2079` dan membuka panel Wi-Fi, Pengaturan Cepat, dan Baterai lewat `PanelToggle`. Belum diuji di layar.
- **P3, panel:** `win12panels.inc` (file ini belum ada; kode panel saat ini ada di `w12start.inc`, `w12panel.inc`, dan `w12*.inc` lain), maksimal 300 baris, berakhir dengan penanda `// @@END@@`. Baca `craft-floor.md` sebelum edit UI. Belum dimulai.
- **Bug Brave dan app baru:** diperbaiki lewat `IsNewAppWindow` dan `PillsHideFor()`. Belum diuji di layar.
- **Drag ikon, Win+D, dan Task View:** sudah diperbaiki di kode. Belum diuji di layar.
- **Pil atas saat flyout dok terbuka:** perlu konfirmasi user.
- **Trade-off yang diterima:** app lain yang muncul di latar saat desktop aktif menyembunyikan pil selama 2,5 detik. Bisa dipersempit jika mengganggu.
- **Hash guard berubah antar build walau sumber tidak berubah:** hipotesis timestamp PE, belum dibuktikan.
- **Tiga video YouTube:** tidak bisa dianalisis, lihat bagian 2. Tidak ada aset yang diambil dari video.
- **Integrasi NectarLink:** pilihan (a), (b), atau (c) di bagian 4.3 belum diputuskan. Opsi (b) mengirim issue ke pihak lain, dan opsi (c) mengubah pengaturan aplikasi pihak ketiga. Keduanya butuh persetujuan eksplisit.
- **Ikon app (asli Windows):** rencana ambil 256 px belum dipakai di kode. Sumbernya `SrcPx()` = 1,28 × ukuran ikon (`win12shell.cpp:468`), lihat bagian 16 item 8. Biaya cache di shell native dan tampilan di 100%, 150%, dan 200% belum diukur.

## 16. Status implementasi (2026-11-06)

Bagian ini mencatat keadaan kode saat ini. Nilai aktual ada di `w12panel.inc`, `w12start.inc`, `w12qs.inc`, `w12flyout.inc`, dan `win12shell.cpp`. Bagian 4 sampai 7 tetap rencana awal. Deviasi yang sudah diketahui:

1. **Start dibuka dari ikon Start di dok** (`IT_START`), belum dari tombol Windows. Kode tidak memasang kait keyboard (`WH_KEYBOARD_LL`) atau `RegisterHotKey`. Opsi `winkey` (default 1, `win12shell.cpp:94`) sudah ada, tetapi hanya dibaca dan ditulis; tidak ada kode yang memakainya. Kait itu menunggu persetujuan user, karena hook level rendah dapat mengganggu pintasan Win+ lain.
2. **Kolom Ponsel** (4.3) berupa kartu di kolom kanan Start (272 dip), tanpa tab. Isinya teks statis "NectarLink belum diaktifkan" dan tombol "Atur ponsel" yang membuka `ms-settings:mobile-devices` (asumsi), bukan NectarLink. **Tahap 1 belum dikerjakan:** kartu belum membaca `localApiEnabled` atau `api-token.json`, dan belum ada tombol buka NectarLink. Tidak ada panggilan jaringan.
3. **Pengaturan Cepat** (4.5 Flyout dan panel) berupa panel tersendiri: 18 ubin berlebar sama (3 kolom), viewport gulir 268 dip (konten 472 dip, gulir maksimum 204 dip), gulir lewat roda mouse. Scrollbar hanya indikator dan belum bisa diseret. Ubin Penghemat hanya membuka pengaturan dan belum mengubah status. Kecerahan belum ada. Ubin Mode gelap menulis `AppsUseLightTheme` dan `SystemUsesLightTheme` di HKCU, tetapi tema shell tidak ikut berubah, karena diatur `[shell] theme` di settings.ini (bawaan dark), bukan `-Theme`. `-Theme` hanya menentukan nilai `AppsUseLightTheme` dan `SystemUsesLightTheme`; kunci lain di `win12.ps1` (misalnya `ColorPrevalence`) tidak bergantung pada `-Theme`.
4. **Wi-Fi** menampilkan nama adaptor, bukan daftar jaringan. Ini mengikuti jawaban lama di bagian 13 (status adaptor saja). Gambar contoh 2026-11-05 menampilkan daftar jaringan, dan daftar itu butuh izin lokasi Windows. Perlu konfirmasi user. **Baterai** menampilkan persen, sisa waktu, dan tautan pengaturan, tanpa mode daya.
5. **Radius** aktual: panel 24 dip (`PAN_RADIUS`), kartu Ponsel 18 dip. Nilai ini di atas kisaran 16 sampai 20 px di bagian 5.
6. **Dok bercahaya** (bagian 12 no. 2) sudah ada di kode: `g_glow` (`win12shell.cpp:1164`) dibuat di `:3392`, dan `GlowUpdate()` (`:1822`) dipanggil dari `:1366`. Belum diuji di layar. Entri bagian 12 no. 2 sudah usang, dan tabel bagian 12 sengaja tidak diubah.
7. **Ikon UI** memakai Segoe Fluent Icons. Glyph yang dipakai sudah dirender dan tampil di mesin ini: E701, E702, E704, E705, E708, E709, E713, E720, E721, E72D, E74F, E770, E776, E793, E7C1, E7F3, E7F4, E7F5, E7F8, E83E, E83F, E850 sampai E862, E992 sampai E995, dan EA93. E7F8 (Proyeksi) dan E770 (Perangkat) terlihat mirip, dan E793 (Mode gelap) berupa lingkaran setengah isi dengan sinar. Keduanya perlu dinilai di layar.
8. **Ikon app** belum diuji di layar. Jalur ikon sudah diperiksa: `IconFromShellItem` (`win12shell.cpp:357`) memakai `SIIGBF_ICONONLY`, dan sumbernya `SrcPx()` = 1,28 × ukuran ikon (`:468`), bukan 256 px. Komentar di `:454` masih menyebut tile squircle (sisa lama). Cache per ikon tanpa LRU.
9. **Mockup** `mockup/desktop.html` belum disinkronkan. Mockup memuat 15 ubin dengan daftar berbeda, tanpa ubin Tampilan. Satu elemen masih memakai kelas `.sq` (squircle mask).
10. **Bagian 14 belum terbukti di kode.** Bagian itu sebelumnya menyebut Win, Win+A, Win+N, dan Win+S sebagai perilaku yang sudah jalan. Di folder proyek tidak ada kait keyboard atau `RegisterHotKey`. Yang ada: ikon dok Task View dan jam mengirim Win+Tab atau Win+N lewat `SendKeys` (sekitar baris 2076 dan 2080), dan tombol Windows dibaca lewat `GetAsyncKeyState` di logika `showDesk` (baris 2814). Bagian 14 sudah diubah pada 2026-11-06 dan kini memberi status per tombol.

**DESIGN.md** tidak dibuat. Token sudah ada di bagian 5 dan nilai aktual di bagian ini. Pembuatannya menunggu keputusan user.

**Build:** dibangun ulang dari sumber lalu dipasang lewat `deploy-win12.ps1`, mulai pukul 10:49:24. Build tanpa peringatan kompiler. Versi lama disimpan sebagai `win12shell-before-deploy-20261106-104924.exe` dan `win12guard-before-deploy-20261106-104924.exe`. Shell dan pengawas baru berjalan dari folder proyek, pil dok terdeteksi, dan autostart terdaftar.

**Belum diverifikasi:** tampilan dan interaksi di layar (proses dan pil dok terdeteksi sesudah deploy, tetapi belum dilihat), gulir Pengaturan Cepat, mode gelap, Penghemat, kait tombol Windows, dan ikon app pada 100% dan 150%.
