# Win12 Shell Penuh (tanpa Explorer) — Rencana Implementasi Induk

> **Untuk agen (Haiku 5.5):** gunakan skill `executing-plans` (Native). Kerjakan **satu fase per sesi**, satu tugas
> per giliran, centang `- [ ]` saat selesai. Baca berkas ini (bagian Global Constraints) + berkas fase yang dikerjakan
> saja. Jangan membaca berkas fase lain.

**Goal:** Mode shell Win12 (`--shell`, tanpa explorer.exe) yang terasa lengkap — wallpaper, desktop virtual, Alt+Tab,
Task View, gestur touchpad, pencarian file cepat, dan pintasan Windows yang biasanya dilayani Explorer — dengan total
RAM shell jauh di bawah Explorer (diukur 2026-11-11: 683 MB → 111 MB private).

**Architecture:** Satu proses `win12shell.exe` (UI thread tunggal untuk Direct2D) + thread pekerja khusus (kait
keyboard, wallpaper, touchpad, indeks file). Thread pekerja hanya `PostMessage` ke jendela pesan di UI thread.
Logika yang bisa diuji tanpa jendela ditaruh di header murni (`w12*_logic.h`) dengan tes `tests\*_test.cpp`.
Overlay dibuat saat dibuka dan dihancurkan saat ditutup; konten jendela/wallpaper dirender DWM (thumbnail).

**Tech Stack:** C++17 Win32, Direct2D (render target DC mode software), DirectWrite, WIC, DWM; C11 untuk
`win12boot.c`; MSYS2 UCRT64 `C:\msys64\ucrt64\bin\g++.exe`/`gcc.exe`, `-static`. PowerShell 5.1 untuk skrip.

**Spec:** `<USERPROFILE>\Pictures\win12-shell\rencana-shell-penuh.md` (tujuan, cara kerja mode shell, hal belum
terverifikasi). Draf kode Opus: `w12tasks.inc` (wallpaper + desktop virtual), `w12overlay.inc` (Alt+Tab + Task View).

## Urutan fase

| Fase | Berkas | Isi | Bergantung |
|---|---|---|---|
| 1 | `01-desktop-tasks.md` | wallpaper, desktop virtual, Alt+Tab, Task View, penyambungan ke `win12shell.cpp` | — |
| 2 | `02-gestures.md` | gestur precision touchpad 3/4 jari | 1 |
| 3 | `03-search.md` | indeks file sendiri, file terbaru, kalkulator, perintah, web | — (boleh paralel dgn 2) |
| 4 | `04-optimize.md` | RAM/handle/DLL lazy-load, ganti polling dengan event | 1–3 |
| 5 | `05-explorer-gaps.md` | Win+X, Snap Win+panah, OSD kecerahan, Win+Shift+S, bug FindWindow Progman, temuan uji | 1 |
| 6 | `06-file-manager.md` | `win12files.exe`: pengganti jendela File Explorer (IExplorerBrowser + bingkai Win12, tab, cari via indeks) | 3 |
| 7 | `07-small-gaps.md` | kalender/notifikasi mode shell, USB aman dicabut, baterai lemah, Snap seret, jump list, riset progres dok & ikon desktop | 1, 5 |
| 8 | `08-diet-windows.md` | diet proses berat non-shell (Radeon ±500 MB, autostart, eksperimen SearchHost) — tiap butir disetujui pengguna | — |

**Peta RAM 2026-11-12 (mode biasa):** host shell Windows ±805 MB (explorer 373, SearchHost+WebView2 240,
StartMenuExperienceHost 91, TextInputHost 39, ShellExperienceHost 35, ShellHost 27) → fase 1–7; `explorer /factory`
(`CLSID_DesktopExplorerHost`, jendela File Explorer, ±115 MB) → fase 6; proses non-shell berat → fase 8.
win12shell sendiri 54,7 MB (26–28 MB 60 s setelah mulai) → uji kebocoran fase 4 Task 2 diprioritaskan.

Setelah tiap fase: build TEMP lulus + tes lulus → laporkan ke pengguna → **pengguna** yang memasang (deploy) dan
menguji mode shell (lihat "Uji oleh pengguna" di tiap fase).

## Global Constraints

- Folder proyek: `<USERPROFILE>\Pictures\win12-shell` (bukan repo git). Teks UI: **Bahasa Indonesia**.
- Build: `powershell -NoProfile -ExecutionPolicy Bypass -File .\build.ps1 -OutputDirectory "$env:TEMP\win12build"`
  → harus **0 peringatan** dan mencetak ukuran `win12shell.exe` + `win12boot.exe`.
- Tes: `powershell -NoProfile -ExecutionPolicy Bypass -File .\tests\run-tests.ps1` → semua baris `... tests passed`.
  Tes baru ditambahkan sebagai baris `Build-And-Run '<nama>' @((Join-Path $PSScriptRoot '<nama>.cpp'), ...)`.
  Pola tes: `#define CHECK(expr) do { if (!(expr)) { std::fprintf(stderr, "FAIL: %s\n", #expr); return false; } } while (0)`,
  fungsi `static bool TestXxx()`, `main` mengembalikan 1 bila ada yang gagal lalu `std::puts("<nama> tests passed")`.
- Fitur mode shell **wajib** dibungkus `g_shellMode` (variabel di `win12shell.cpp:117`). Mode biasa (Explorer jalan)
  tidak boleh berubah perilakunya kecuali fase menyebutkannya (fase 3 dan 4 berlaku di kedua mode).
- Hemat sumber daya: tanpa timer berkala baru saat diam; overlay = buat saat buka, `DestroyWindow` + `ReleaseMem()` +
  `TrimSoon()` saat tutup; kerja berat di thread pekerja ber-prioritas latar (`THREAD_MODE_BACKGROUND_BEGIN`).
- Thread selain UI **tidak boleh** menyentuh `g_rt`, `g_br`, format teks, atau jendela UI; hanya `PostMessageW`.
- Warna: pakai `C.*` (mis. `C.accent`, `C.text`, `C.sub`, `C.line`, `C.accentSoft`) dan `g_light`; jangan menulis warna
  aksen baru. Skala DPI: `S(px)` (int) / `SF(px)` (float). Ikon glyph: font Segoe Fluent Icons via `g_tfGlyph*`.
- Gambar: `EnsureMem(w,h)` → `g_rt->BindDC(g_memdc,&rc)` → `BeginDraw` … `EndDraw` → `LayerPresent(hwnd, rcLayar)`.
- Dilarang: menulis `HKCU\...\Winlogon\Shell` (hanya pengguna, lewat `win12-startup.ps1`); deploy/mengganti exe
  terpasang tanpa persetujuan pengguna; dependensi pihak ketiga baru; menghapus berkas pengguna; menambah atribusi
  Claude/Anthropic di mana pun.
- Pustaka sistem baru yang diizinkan: `-lhid` (fase 2), `-lcfgmgr32 -lsetupapi` (fase 7), `-luxtheme` (fase 6,
  hanya `win12files.exe`). Tambahkan ke daftar `-l...` di `build.ps1` (±baris 22–24) atau ke target exe-nya.
- Fase 8 punya aturan tambahan: agen hanya membaca dan menulis skrip; aksi dijalankan setelah persetujuan per butir.
- Cara kerja hemat token (Haiku): cari dulu dengan Grep/`rg -n` memakai **pola anchor** yang ditulis di tugas (nomor
  baris hanya perkiraan dan bergeser), lalu Read dengan offset/limit ±200 baris; maksimal 1–2 berkas ditulis per
  giliran; satu Write ≤ ±300 baris (lebih besar: kerangka dulu lalu Edit); jangan `allow_large`.
- Cadangan sebelum tiap fase (tidak ada git): salin berkas yang akan diubah ke
  `$env:TEMP\win12bak\<fase>-<yyyyMMdd-HHmm>\`. Laporkan jalurnya di akhir fase.
- Bila build gagal: perbaiki maksimal 3 putaran; bila masih gagal, berhenti dan laporkan pesan galat persis.

## Review Focus

1. **Shell keluar/crash saat ada jendela tersembunyi di desktop virtual lain** → jendela itu harus muncul lagi
   (`vdesk-hidden.txt`: dipulihkan `VdRecover` saat shell mulai dan oleh `win12boot` sebelum Explorer cadangan).
   Tes: parser baris berkas di fase 1 Task 1.
2. **Alt dilepas sebelum overlay tampil, Alt+Shift+Tab, Esc, 0/1 jendela** → tidak ada Alt "macet", tidak ada bilah
   menu aplikasi yang aktif sendiri, fokus pindah benar. Tes: mesin status Alt+Tab di fase 1 Task 1.
3. **Wallpaper rasio berbeda / multi-monitor / berkas hilang / gambar 8K** → tidak crash, Isi/Paskan benar, warna
   latar sebagai cadangan, bitmap dilepas. Tes: `W12WallRect` di fase 1 Task 1.
4. **Indeks file pada OneDrive (file awan), junction berulang, jalur > 260, nama non-ASCII** → tidak mengunduh file
   awan, tidak loop, tidak macet. Tes: `W12FileSkipEntry` di fase 3 Task 1.
5. **Gestur saat scroll 2 jari, telapak tangan, laporan hybrid (kontak terpecah)** → tidak memicu palsu. Tes:
   pengklasifikasi gestur di fase 2 Task 1.

## Templat prompt untuk Haiku (satu fase)

```
Baca <USERPROFILE>\Pictures\win12-shell\docs\plans\00-index.md (Global Constraints saja) dan
docs\plans\0N-<fase>.md. Pakai skill executing-plans. Kerjakan Task <n> saja, ikuti pola anchor (Grep dulu,
Read ±200 baris). Setelah selesai: build TEMP + run-tests, centang langkah, laporkan ringkas (berkas, hasil
build/tes, yang belum diuji). Jangan deploy.
```

## Status (perbarui saat fase selesai)

- [x] Fase 1  - [x] Fase 2  - [ ] Fase 3  - [ ] Fase 4  - [ ] Fase 5  - [ ] Fase 6  - [ ] Fase 7  - [ ] Fase 8

Sengaja **tidak** diganti: TextInputHost (keyboard sentuh/emoji/riwayat papan klip, jalan sesuai kebutuhan),
aplikasi Pengaturan, dialog Buka/Simpan aplikasi lain (berjalan di proses aplikasi itu), Defender, dwm, layanan inti.
