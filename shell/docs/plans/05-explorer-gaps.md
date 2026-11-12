# Fase 5 — Celah Tanpa Explorer: Win+X, Snap, OSD Kecerahan, Pintasan, Diagnostik (mode shell)

> Agen: `executing-plans`. Baca `00-index.md` (Global Constraints). Semua fitur di sini **hanya** saat `g_shellMode`.
> Task 1 dan 6 dulu: hasilnya menentukan apakah Task 3/5 perlu dikerjakan.

**Goal:** Pintasan dan elemen yang biasanya dilayani Explorer tetap ada di mode shell, tanpa menambah proses.

**Fakta:** pintasan mode shell saat ini di `KbHookProc` (`win12shell.cpp` ±:4408: Win+E/R/I/D/A tanpa pengubah →
`WM_W12_SHELLKEY`) dan `static void ShellKey(int vk)` (±:3582). Aksi daya: `StartPowerDo(int what)` (`w12start.inc`
±:668, kode sama dengan menu daya Start `StartPowerMenu`). HUD notch: `NtShowTemp(int st, UINT ms)`, `NtDrawHud`,
`NotchVolume` (`w12notch.inc`). Bug terbuka 2026-11-11: `FindWindowW("Progman")` = 0 padahal `GetShellWindow()`
berkelas Progman — kemungkinan artefak uji (P/Invoke PowerShell tanpa `CharSet.Unicode`).

---

### Task 1: Skrip pemeriksa mode shell `tools\check-shell.ps1`

**Files:** Create `tools\check-shell.ps1` (dijalankan pengguna saat mode shell).

- [x] **Step 1:** Add-Type C# dengan `[DllImport("user32.dll", CharSet = CharSet.Unicode)]` untuk `FindWindowW`,
  `GetShellWindow`, `GetClassNameW`, `GetWindowThreadProcessId`. Cetak:
  kelas+PID `GetShellWindow()`, hasil `FindWindowW("Progman", null)`, `FindWindowW(null, "Program Manager")`,
  `FindWindowW("Shell_TrayWnd", null)` + PID, apakah PID = `win12shell`. Juga daftar proses shell (nama, privat MB).
- [ ] **Step 2:** Bila Progman ditemukan dengan P/Invoke Unicode → tutup bug sebagai artefak uji (catat di
  `rencana-shell-penuh.md`). Bila tetap 0 → laporkan; jangan menebak perbaikan.

### Task 2: Menu Win+X (dan klik kanan tombol Start)

**Files:** Modify `win12shell.cpp` (`KbHookProc` daftar huruf ±:4408 tambah `'X'`; `ShellKey` tambah `case 'X'`;
klik kanan `IT_START` — grep `IT_START` di handler klik kanan, hanya cabang `g_shellMode`).

**Interfaces:** `static void WinXMenu(POINT anchor);` — `TrackMenu(m, g_msg, anchor, false)` di atas tombol Start.
- [x] **Step 1:** Item (urutan dan perintah tetap):
  `Aplikasi terinstal` ms-settings:appsfeatures · `Opsi daya` ms-settings:powersleep · `Penampil Peristiwa` eventvwr.msc ·
  `Sistem` ms-settings:about · `Pengelola Perangkat` devmgmt.msc · `Koneksi jaringan` ms-settings:network ·
  `Manajemen Disk` diskmgmt.msc · `Manajemen Komputer` compmgmt.msc · separator · `Terminal` wt.exe (tidak ada di
  `SearchPathW`/App Paths → powershell.exe) · `Terminal (Admin)` sama dengan verb `runas` · separator ·
  `Pengelola Tugas` taskmgr.exe · `Pengaturan` ms-settings: · `File Explorer` explorer.exe · `Cari` (buka Start mode
  cari, sama dengan Win+S) · `Jalankan` (sama dengan `ShellKey('R')`) · separator · submenu `Matikan atau keluar`
  (Keluar, Tidur, Mulai ulang, Matikan → `StartPowerDo` dengan kode yang sama seperti `StartPowerMenu`) · `Desktop`
  (`ShowDesktopToggle()`).
- [x] **Step 2:** Build (TEMP exit 0; uji manual belum dijalankan); Win+X dan klik kanan Start membuka menu; mode biasa tidak berubah (Explorer tetap melayani Win+X).

### Task 3: Snap Win+panah (kerjakan bila uji fase 1 menunjukkan Win+panah tidak bekerja)

**Files:** Create/Modify `w12tasks_logic.h` (logika), `tests\w12tasks_logic_test.cpp`; Modify `win12shell.cpp`
(hook: Win+←/→/↑/↓ tanpa Ctrl/Alt/Shift → `WM_W12_SHELLKEY` vk; `ShellKey` memanggil `SnapKey(vk)`).

**Interfaces:**
```cpp
enum { W12SN_RESTORED = 0, W12SN_LEFT, W12SN_RIGHT, W12SN_MAX, W12SN_MIN };
enum { W12SK_LEFT = 0, W12SK_RIGHT, W12SK_UP, W12SK_DOWN };
int W12SnapNext(int state, int key); // tabel di bawah
struct W12RectI { int l, t, r, b; };
W12RectI W12SnapRect(W12RectI work, int state, W12RectI frameInset); // LEFT/RIGHT = separuh area kerja (lebar ganjil: sisa ke kanan), dikoreksi inset bingkai tak terlihat
```
Tabel `W12SnapNext`: RESTORED+←=LEFT, +→=RIGHT, +↑=MAX, +↓=MIN; LEFT+→=RESTORED, LEFT+←=LEFT, LEFT+↑=MAX,
LEFT+↓=RESTORED; RIGHT+←=RESTORED, RIGHT+→=RIGHT, RIGHT+↑=MAX, RIGHT+↓=RESTORED; MAX+↓=RESTORED, MAX+←=LEFT,
MAX+→=RIGHT, MAX+↑=MAX.
- [x] **Step 1: Tes** semua 16 baris tabel + `W12SnapRect({0,0,1921,1150}, LEFT, {7,0,7,7})` = `{-7,0,960+7,1150+7}` dan
  RIGHT = `{960-7,0,1921+7,1157}`.
- [x] **Step 2:** Implementasi + `SnapKey(int vk)` di UI: jendela depan `IsTaskWindow`; status per jendela di tabel
  kecil (maks 32: hwnd, state, rect pulih); inset = selisih `GetWindowRect` vs `DwmGetWindowAttribute(
  DWMWA_EXTENDED_FRAME_BOUNDS)`; MAX/MIN/RESTORED pakai `ShowWindow(SW_MAXIMIZE/SW_MINIMIZE/SW_RESTORE)`; LEFT/RIGHT:
  restore bila maximized lalu `SetWindowPos(... SWP_NOZORDER | SWP_NOACTIVATE)`; area kerja dari monitor jendela.
- [x] **Step 3:** Tes + build lulus. Seret ke tepi layar **tidak** termasuk tugas ini.

### Task 4: OSD kecerahan di notch

**Files:** Modify `win12shell.cpp` (registrasi di `ShellModeStart`, `WM_POWERBROADCAST`), `w12notch.inc`.

- [x] **Step 1:** Di `ShellModeStart`: `RegisterPowerSettingNotification(g_msg, &GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS,
  DEVICE_NOTIFY_WINDOW_HANDLE)` (simpan handle; `UnregisterPowerSettingNotification` di `ShellModeStop`). Bila GUID
  tidak terdefinisi di header MinGW, definisikan `{8FFEE2C6-2D01-46BE-ADB9-398ADDC5B4FF}` dengan nama `kW12BrightGuid`.
- [x] **Step 2:** `WM_POWERBROADCAST` + `PBT_POWERSETTINGCHANGE` dengan GUID itu → `DWORD` persen →
  `NotchBrightness(int pct)` (baru, tiru `NotchVolume`: status HUD baru, glyph `0xE706`, bilah persen, tampil ±1,5 s).
  Notifikasi pertama setelah registrasi (nilai awal) **tidak** menampilkan HUD.
- [ ] **Step 3:** Build; uji pengguna: tombol kecerahan → HUD notch; geser kecerahan di QS juga menampilkan HUD (wajar).

### Task 5: Pintasan sistem lain (kerjakan sesuai hasil uji pengguna)

- [x] **Step 1:** Minta/ambil hasil uji pengguna untuk: Win+Shift+S, Win+V, Win+., Win+L, Ctrl+Shift+Esc, Win+P,
  Win+K, Win+H, notifikasi toast. Catat di `rencana-shell-penuh.md` bagian "Belum terverifikasi".
- [x] **Step 2:** Bila Win+Shift+S tidak bekerja: di `KbHookProc` (sebelum penanganan `'S'` yang ada) untuk
  `g_shellMode && g_winDown && vk=='S' && shift && !ctrl && !alt` → `ShellExecuteW(nullptr, nullptr,
  L"ms-screenclip:", ...)`, `g_winCombo = true`, telan. Win+P → `ms-settings:display`? **Tidak** — biarkan bila sistem
  sudah menangani. Lainnya: hanya dokumentasikan.
- [x] **Step 3:** Toast tidak tampil → dokumentasikan sebagai batasan (aplikasi unpackaged tidak bisa memakai
  `UserNotificationListener`); jangan diimplementasikan.

### Task 6: Win+angka (kerjakan bila uji fase 1 menunjukkan Win+1..9 tidak bekerja)

**Files:** Modify `win12shell.cpp` (hook: Win+'1'..'9' tanpa pengubah → `WM_W12_SHELLKEY`; `ShellKey`).

- [x] **Step 1:** `ShellKey('1'..'9')` → aplikasi dok ke-n (urutan sama dengan dok): ada jendela → aktifkan
  (`ActivateWindow`; ditekan lagi saat sudah aktif → jendela berikutnya milik app itu, atau minimize bila hanya satu),
  tidak ada jendela → `LaunchApp(g_apps[n])`.
- [x] **Step 2:** Build; laporkan. (build TEMP exit 0; uji manual Win+1..9 di mode shell belum dijalankan)
