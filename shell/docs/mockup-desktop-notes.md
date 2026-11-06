---
version: 1
slug: "mockup-desktop-html"
primary_target: "mockup/desktop.html"
related_targets: []
---

# Surface: Win12 desktop, Start, tray flyouts (mockup/desktop.html)

Scope: idle desktop, Start (Windows key), and tray flyouts (Wi-Fi, Pengaturan Cepat, Baterai), dark (default) and light, at 1280x800 logical (1920x1200 at 150%). Mode: Operate. HTML mockup of a native Win32/Direct2D surface.
Audience and task: the owner glances at time, media, calendar, and machine load; opens Start to launch apps and check the phone; adjusts Wi-Fi, sound, and power from the tray.
Constraints: desktop objects show only on the bare desktop (they hide while Start or a flyout is open); nothing animates at idle; only data the shell can really read.
Revision 2 (user feedback 2026-11-05): phone moved from desktop into Start; left side balanced; Windows logo on Start; glass less dominant; fewer effects; Indonesian UI with 24 h WIB.
Unresolved: weather source, calendar agenda source, WhiteSur as the light world, NectarLink API extension for phone signal and Wi-Fi.

## Direction contract

THESIS: A calm night desktop where a few solid, quietly translucent panels float over the owner's own ribbon wallpaper; the dock is the only light source. Refuses the edge-to-edge Windows 11 taskbar, the macOS menu bar, and glass as decoration.

OWN-WORLD: Night-indigo ground from win12-night; near-solid navy acrylic panels (80-90 percent) with a hairline edge and one soft shadow; accent #0078D4 only for live state; the real Windows app icons drawn as-is; Segoe UI Variable, tabular numerals. Light: lilac daylight on win12-purple with near-solid white panels.

STORY: One glance gives time, media, calendar, and load; the Windows key opens Start with apps, recent files, and the phone's condition and actions; the tray opens precise flyouts.

FIRST VIEWPORT: Desktop: clock top-left, media top-right, Sistem under media, Kalender mid-left, capsule dock bottom-centre (Windows logo, search, Task View, nine apps, tray). Start: 780 x 618 centred above the dock; search on top, Disematkan 6x3 and Terbaru 2x2 on the left, Ponsel panel 272 wide on the right, user and power in the footer.

FORM: Luminous desktop from the user's reference images, position 1 of 1 (brief-pinned). seed: none (brief-pinned world; roll not run). Signature interaction: a light spot travels along the dock rim under the cursor; icons lift slightly; nothing moves at idle.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance

## Status implementasi (2026-11-06)

Perbandingan mockup ini dengan kode. Detail ada di `gambaran-desain-desktop.md` bagian 10.

- Start belum dibuka tombol Windows. Opsi `winkey` ada (`win12shell.cpp:94`) tetapi tidak dipakai. Start dibuka dari ikon dok.
- Footer Start di kode hanya berisi akun dan ikon roda gigi (pengaturan). Tombol daya belum ada, padahal mockup menaruh "user and power in the footer".
- Disematkan: mockup 6x3, kode maksimal 12 (`START_PINS = 12`, `w12start.inc:7`).
- Terbaru: mockup 2x2. Kode berisi aplikasi yang sedang berjalan.
- Kartu Ponsel: lebar 272 sudah sesuai (`w12start.inc:3`), tetapi isinya statis. Mockup menampilkan Galaxy A35, 78%, 4G, dan Wi-Fi HP (baris 409–418). API NectarLink belum mengekspos sinyal, Wi-Fi, dan jenis jaringan, jadi bagian itu belum bisa diisi.
- Kalender sudah grid bulan. Sumber agenda belum diputuskan. Cuaca belum ada, dan sumbernya juga belum diputuskan.
- Wi-Fi: mockup menampilkan "RumahKita_5G" (baris 445, 470). Kode menampilkan nama adaptor, bukan SSID.
- Pengaturan Cepat: mockup 15 ubin, kode 18 ubin. Hanya di mockup: Lokasi dan Teks langsung. Hanya di kode: VPN, Tampilan, Audio, Perangkat, dan Pengaturan. Label berbeda: Lampu malam/Night light, Transmisikan/Cast, Jangan ganggu/Fokus, Mode pesawat/Pesawat, Hemat energi/Penghemat, Proyeksikan/Proyeksi, Hotspot seluler/Hotspot, Berbagi sekitar/Berbagi. Kode masih memakai Night light dan Cast (`w12qs.inc:21, 24`).
- Ikon: mockup memakai `.sq` (baris 57) dan `--squircle` (baris 541), padahal squircle sudah ditolak. Kode memakai ikon Windows asli.
- Pil status ponsel di desktop belum ada. Keputusan 2026-11-05 memindahkan kondisi HP ke Start.
- Dok bercahaya sudah ada di kode (`g_glow`, `GlowUpdate()`), tetapi belum diuji di layar. Interaksi khas (cahaya di tepi dok, ikon terangkat) belum diverifikasi di kode maupun di layar.
- Mockup belum disinkronkan dengan kode. Sinkronisasi menunggu persetujuan pengguna.
