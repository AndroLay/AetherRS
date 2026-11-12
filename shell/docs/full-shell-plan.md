# Rencana: Win12 sebagai shell Windows sungguhan (tanpa Explorer)

Keputusan pengguna 2026-11-11: "shell sungguhan, bertahap". Tujuan: seringan mungkin dan menggantikan shell
bawaan sepenuhnya, bukan menumpang di atasnya.

## Titik awal (diukur 2026-11-11 19.15, build terpasang 399C2944)
- Shell bawaan yang masih berjalan: explorer 289,9 MB private, StartMenuExperienceHost 101, SearchHost 59,
  TextInputHost 38,8, ShellExperienceHost 35,8, ShellHost 26,3 = +-556 MB private.
- win12shell.exe: private 56,2 MB, puncak WS 105,6 MB, 1.083 handle (2026-11-05: 571-675), 19 thread, 136 modul
  (termasuk d3d11/dxgi/d3d10warp walau render Direct2D mode software).
- Winlogon HKLM: Shell=explorer.exe, AutoRestartShell=1. HKCU Shell belum ada.

## Cara kerja mode shell
- Nilai per pengguna `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon\Shell` = `win12boot.exe`.
  Tanpa admin; dihapus = Explorer kembali saat masuk berikutnya. Belum terbukti dihormati Windows 11 Home.
- `win12boot.exe` (C, kecil, nyaris tidak mungkin crash): menjalankan `win12shell.exe --shell`, menjalankan aplikasi
  Startup/Run sekali per login (menghormati StartupApproved), memulai ulang shell bila crash (maks 3x/2 menit),
  lalu jatuh kembali ke `explorer.exe` bila gagal terus atau bila pengguna keluar dari Win12.
- Uji sekali login: `win12-startup.ps1 -Action Enable -Method Shell -Once`. win12boot menghapus nilai Shell
  begitu mulai, jadi login berikutnya otomatis Explorer lagi.
- Darurat: Ctrl+Alt+Del > Pengelola Tugas > Jalankan tugas baru > `explorer.exe`; hapus permanen:
  `.\win12-startup.ps1 -Action Remove` atau `.\uninstall-win12.ps1`.
- Explorer cadangan: win12boot melepas sementara nilai Shell (salinan di HKCU\Software\Win12Shell `ShellPending`)
  agar Explorer mau menjadi shell, lalu memulihkannya setelah Shell_TrayWnd muncul (maks 20 s). Disable/Remove
  menghapus `ShellPending`, jadi uninstall di tengah proses tidak dibatalkan oleh pemulihan itu.
- Deploy dalam mode shell: flag `Updating`=1 sebelum `--exit`, dihapus setelah salin (juga saat gagal); win12boot
  menunggu maks 2 menit lalu menjalankan `win12shell.exe --shell`. win12boot.exe yang sedang jalan diganti nama
  (cadangan) lalu disalin baru; berlaku login berikutnya.
- `win12.ps1` Stop-Shell menunggu 5 s setelah `--exit` sebelum memaksa: paksa = kode bukan 0 = terbaca crash.

## Tahapan
### 2a. Fondasi (dikerjakan 2026-11-11)
- [x] win12boot.c: pengawas + peluncur Startup/Run + fallback Explorer + mode uji sekali + jeda saat deploy.
- [x] `--shell` di win12shell: jendela desktop kelas Progman (PaintDesktop, selalu paling bawah, SetShellWindow,
      SetTaskmanWindow), jendela minimize disembunyikan (ARW_HIDE), area kerja lewat SPI_SETWORKAREA (tanpa appbar
      Explorer), tombol volume/media lewat HSHELL_APPCOMMAND, Win+E/R/I/D/A, HUD volume notch aktif.
- [x] win12-startup.ps1 `-Method Shell [-Once]`; Remove/uninstall juga menghapus nilai Shell.
- [x] build.ps1 dan deploy-win12.ps1 ikut membangun/memasang win12boot.exe; deploy dalam mode shell tidak memicu
      fallback Explorer.
- [x] Build TEMP 2026-11-11: win12shell B324F217DD65D089 (553.984 B, termasuk ikon jaringan LAN saja), win12boot FBB4BE126FBF1151 (29.184 B),
      0 peringatan (boot juga bersih dengan -Wextra); skrip lolos parse; tes struktur autostart lulus.
- [ ] Deploy oleh pengguna (memasang win12boot.exe ke folder proyek).
- [ ] Uji login sekali oleh pengguna, catat yang rusak.

- [x] Uji mode shell di tengah sesi 2026-11-11 19.58–20.26: total proses shell 683 → 111 MB privat. Keluhan:
      wallpaper hilang, Alt+Tab tanpa tampilan, tombol Task View diam, gestur touchpad tidak jalan, File Explorer
      tetap milik Windows. Mode shell DIJEDA; kembali ke Explorer + shortcut Startup.

### 2b. Melengkapi yang hilang tanpa Explorer — rencana rinci di `docs\plans\` (2026-11-12)
- `docs\plans\00-index.md` (induk + Global Constraints + Review Focus), lalu satu berkas per fase:
  01 wallpaper/desktop virtual/Alt+Tab/Task View (draf `w12tasks.inc` + `w12overlay.inc`), 02 gestur touchpad,
  03 pencarian file sendiri + kalkulator/perintah/web (kedua mode), 04 optimasi RAM/handle/DLL/wakeup,
  05 Win+X, Snap, OSD kecerahan, Win+angka, pemeriksa Progman.
- Ditambah 2026-11-12 atas permintaan pengguna ("tambahkan itu semua"): 06 `win12files.exe` pengganti jendela File
  Explorer, 07 celah kecil (kalender/notifikasi, USB, baterai lemah, Snap seret, jump list, riset progres dok & ikon
  desktop), 08 diet proses non-shell (tiap butir disetujui pengguna); fase 4 Task 7 menangani SearchHost+WebView2.
- Batasan yang tersisa: notifikasi toast aplikasi lain tidak bisa dibaca tanpa identitas paket (opsi sparse package
  butuh admin + sertifikat); progres `ITaskbarList3` dan ikon desktop masih riset dengan syarat berhenti.

### 2c. Perampingan Win12 sendiri
- Toggle "Start with Windows" native (tanpa PowerShell).
- Cari sumber 56 MB private dan kenaikan handle; muat wlanapi/pdh/winhttp/taskschd hanya saat dipakai.
- Ukur Direct2D software (WARP) vs alternatif; DirectComposition hanya bila angka membuktikan perlu.

## Belum terverifikasi
- Windows 11 Home menghormati HKCU Winlogon\Shell.
- Explorer cadangan benar-benar menjadi shell setelah nilai Shell dilepas sementara (belum pernah dijalankan).
- `explorer.exe` yang dibuka lewat Win+E saat mode shell berjalan sebagai jendela file saja, bukan shell kedua.
- Toast notifikasi, Win+V (riwayat papan klip), Win+. (emoji), Win+Shift+S, Snap tanpa Explorer.
- Win+L, Ctrl+Shift+Esc, Win+P, Win+K, Win+H: belum diuji (uji pengguna belum ada; Fase 5 Task 5 Step 1).
- Win+Shift+S: sudah dikodekan untuk mode shell (Fase 5 Task 5 Step 2, ruling 5m: kait memposting `'S'` ke `ShellKey`, yang menjalankan `ms-screenclip:`); belum diuji di GUI.
- Win+X (Fase 5 Task 2), Win+panah snap (Fase 5 Task 3), Win+1..9 (Fase 5 Task 6), dan OSD kecerahan di notch (Fase 5 Task 4): kode sudah ada; belum diuji manual.
- Tombol Win yang dilepas setelah kait menelan tombol lain (Win+E/R/I/D/A, Win+Shift+S, Win+panah, Win+1..9): belum diuji apakah Start OS ikut terbuka. Pola kait ini sama dengan jalur Win+huruf yang sudah ada di `KbHookProc`.
- Notifikasi toast: tidak diimplementasikan (Fase 5 Task 5 Step 3, ruling 5n). Batasan: `UserNotificationListener` tidak tersedia untuk aplikasi unpackaged, sedangkan win12shell tidak berpaket.

## Catatan Fase 7 dan 8 (2026-11-12)

- Fase 7 Task 6 (riset progres/overlay ikon dok) BLOCKED: butuh build debug sementara yang mencatat pesan Shell_TrayWnd dan tes GUI dengan Word/Excel. Belum dikerjakan; tidak ada solusi tak terdokumentasi yang dipaksakan.
- Fase 7 Task 7 (riset ikon desktop) BLOCKED: butuh prototipe proses terpisah dan tes GUI. Keputusan lanjut ada di pengguna.
- Fase 7 Task 4 (snap seret) tidak dikerjakan: hasil uji Fase 1 tidak tercatat.
- Fase 7 Task 8 hanya catatan. Uji Personalisasi, Layar, dan Bilah tugas di mode shell dilakukan pengguna.
- Fase 8: Apply belum dijalankan. Setiap butir menunggu persetujuan pengguna (lihat docs\plans\diet-status.md).
