# Fase 4 — Optimasi RAM, Handle, DLL, dan Wakeup (kedua mode)

> Agen: `executing-plans`. Baca `00-index.md` (Global Constraints). Kerjakan setelah fase 1–3 agar pengukuran
> mencakup fitur baru. **Ukur sebelum dan sesudah tiap tugas**; perubahan tanpa perbaikan terukur dibatalkan.

**Goal:** Turunkan memori privat diam dan jumlah modul tanpa kehilangan fitur, dan buktikan tidak ada kebocoran
handle/GDI/USER saat komponen dibuka-tutup berulang.

**Titik awal (diukur 2026-11-11, build B324F217):** mode biasa (40–60 s setelah mulai) privat 26,6–28,7 MB,
757 handle, 29 thread, 121 modul, CPU diam 0,01%. Mode shell: win12shell 25,1 MB / 584 handle; total proses shell
111 MB (tersisa SearchHost 58,3 MB, ShellHost 26,3 MB). Riwayat: 2026-11-05 571–675 handle; 2026-11-11 19.15
1.083 handle / 56,2 MB (build lama).

**Target (bukan janji — laporkan angka sebenarnya):** privat diam ≤ 24 MB, modul ≤ 110, Δhandle ≤ 20 dan
ΔGDI/USER ≤ 5 setelah 20 siklus buka-tutup tiap komponen, tanpa timer 1 s saat diam.

**Keputusan lama yang dipertahankan:** `T_FGPOLL` 500 ms sengaja polling ("cek ringan, bukan hook per gerakan",
`win12shell.cpp` ±:4903) — jangan diganti hook. Render Direct2D tetap mode software kecuali Task 6 membuktikan lain.

---

### Task 1: Alat ukur `tools\measure-win12.ps1`

**Files:** Create `tools\measure-win12.ps1`, `docs\plans\measurements.md` (tabel: tanggal, build, mode, privat MB,
WS MB, handle, thread, modul, GDI, USER, catatan).

- [ ] **Step 1:** Skrip: parameter `-Label <teks>`, `-Watch -Minutes N -IntervalSec S` (CSV ke `$env:TEMP`),
  `-Modules` (cetak nama modul diurutkan). Data: `Get-Process win12shell` (PrivateMemorySize64, WorkingSet64,
  PeakWorkingSet64, HandleCount, Threads.Count, Modules.Count), GDI/USER lewat `GetGuiResources(hProcess, 0/1)`
  (Add-Type C# kecil, `CharSet.Unicode`), ditambah total privat proses `explorer, SearchHost, ShellHost,
  StartMenuExperienceHost, TextInputHost, ShellExperienceHost` bila ada, plus `msedgewebview2` yang induknya (rantai
  `ParentProcessId`) SearchHost — dilaporkan sebagai "SearchHost+WebView2". Keluaran satu baris ringkas + `-Append`
  ke `measurements.md`.
- [ ] **Step 2:** Jalankan sekali pada shell yang sedang berjalan (`-Label baseline`), simpan baris.

### Task 2: Perintah diagnostik siklus (deteksi kebocoran)

**Files:** Modify `win12shell.cpp` (tiru jalur argumen `--exit` untuk mengirim perintah ke instans yang berjalan).

**Interfaces:** `win12shell.exe --diag-cycle <start|panel|qs|flyout|taskview> <N>` → instans berjalan membuka lalu
menutup komponen N kali (jeda 300 ms, lewat timer, bukan `Sleep` di UI), lalu menulis
`diag <komponen> N handle a→b gdi a→b user a→b privat a→b` ke `boot.log` (atau log yang ada) dan memanggil `TrimSoon()`.

- [ ] **Step 1:** Implementasi memakai fungsi buka/tutup yang sudah ada (cari: `PanelClose`, `ShellOpenQs`, fungsi buka
  Start dari `WM_WINKEY`, flyout baterai/Wi-Fi, `TvToggle` hanya di mode shell). Komponen tak tersedia → tulis `diag
  <komponen> tidak tersedia`.
- [ ] **Step 2:** Build TEMP. Pengguna (atau agen bila pengguna mengizinkan menjalankan build TEMP) menjalankan 20
  siklus tiap komponen; catat hasil di `measurements.md`.
- [ ] **Step 3:** Kebocoran nyata (Δ > ambang Target) → cari pasangan yang hilang (`DestroyIcon`, `DeleteObject`,
  `DeleteDC`, `CloseHandle`, `Release`, `DestroyMenu`, `UnhookWinEvent`) di jalur komponen itu; perbaiki hanya yang
  jelas; ulangi siklus untuk bukti. Tidak jelas → laporkan komponen + angka.

### Task 3: DLL dimuat saat dipakai

**Files:** Create `w12lazy.h`; Modify pemakai API terkait, `build.ps1` (hapus `-l...` yang sudah tidak dirujuk statis).

**Interfaces:** pola per DLL, contoh:
```cpp
// w12lazy.h
static HMODULE W12LazyLoad(HMODULE *slot, const wchar_t *dll) // LoadLibraryExW(dll, nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32)
#define W12_LAZY(slot, dll, ret, name, params, args, fail) \
    static ret name##_L params { typedef ret (WINAPI *P) params; static P p; \
        if (!p) { HMODULE m = W12LazyLoad(&slot, dll); p = m ? (P)(void *)GetProcAddress(m, #name) : nullptr; } \
        return p ? p args : fail; }
```
- [ ] **Step 1:** `tools\measure-win12.ps1 -Modules` 60 s setelah mulai (tanpa membuka flyout) → catat modul.
- [ ] **Step 2:** Untuk `wlanapi.dll`, `winhttp.dll`, `pdh.dll` (dan `taskschd`/`iphlpapi` bila muncul di daftar):
  grep semua pemanggilan API-nya; tandai **on-demand** (hanya saat flyout/panel/widget terbuka) atau **berkala**.
  Hanya yang on-demand yang diubah ke `W12_LAZY` (nama fungsi `XxxW_L`), nilai gagal = kode galat API itu.
- [ ] **Step 3:** Hapus `-lwlanapi`/`-lwinhttp`/`-lpdh` dari `build.ps1` hanya bila link tetap sukses. Build 0 peringatan.
- [ ] **Step 4:** Ukur ulang (`-Modules`): DLL yang diubah tidak termuat saat diam; fitur flyout Wi-Fi/NectarLink/
  widget tetap bekerja (uji pengguna).

### Task 4: Pangkas heap bersama working set

**Files:** Modify `win12shell.cpp` (handler `case T_TRIM`).

- [ ] **Step 1:** Sebelum pemangkasan working set yang ada, panggil `HeapCompact(GetProcessHeap(), 0);` dan `_heapmin();`.
- [ ] **Step 2:** Ukur: buka-tutup Start 5× (Task 2), bandingkan privat 10 s kemudian dengan sebelum perubahan. Tidak
  turun ≥ 0,5 MB → batalkan perubahan dan catat.

### Task 5: Wakeup — wallpaper dan media

**Files:** Modify `win12shell.cpp` (anchor `SetTimer(g_msg, T_WALLPAPER, 1000`, `case T_WALLPAPER:`,
`SetTimer(g_msg, T_MEDIA, 3000`, handler `case T_MEDIA:`).

- [ ] **Step 1:** Wallpaper: `RegNotifyChangeKeyValue(HKCU\Control Panel\Desktop, FALSE, REG_NOTIFY_CHANGE_LAST_SET,
  ev, TRUE)` + `RegisterWaitForSingleObject` → callback `PostMessageW(g_msg, WM_W12_WALLCHG, 0, 0)` (nilai `WM_APP + 24`)
  → `MicaReloadWallpaperIfChanged(false, true)` dan daftar ulang notifikasi. Juga panggil saat `WM_SETTINGCHANGE` dengan
  `SPI_SETDESKWALLPAPER`. Interval `T_WALLPAPER` 1000 → 15000 sebagai cadangan (slideshow).
- [ ] **Step 2:** Media: baca handler `T_MEDIA`. Bila event GSMTC aktif (`g_mediaEv`) sudah menangani perubahan sesi/
  status/judul, jangan pasang ulang `T_MEDIA` 3 s berkala selama `g_mediaEv` (tetap untuk mode tanpa event). Ragu →
  lewati langkah ini dan laporkan alasannya.
- [ ] **Step 3:** Build; uji pengguna: ganti wallpaper via Pengaturan → Mica dok ikut ≤ 2 s; putar/jeda media → notch
  ikut berubah.

### Task 6: (Opsional, hanya ukur) Direct2D software vs hardware

- [ ] Buat build TEMP sementara dengan `D2D1_RENDER_TARGET_TYPE_DEFAULT` (grep `D2D1_RENDER_TARGET_TYPE_SOFTWARE`),
  ukur privat/modul diam dan saat Start terbuka, lalu **kembalikan** ke software. Catat di `measurements.md`; ubah
  permanen hanya bila pengguna setuju setelah melihat angka.

### Task 7: Host Windows yang tersisa — SearchHost + WebView2, StartMenuExperienceHost, ShellHost

**Fakta 2026-11-12 (mode biasa):** SearchHost 56,5 MB + **6 proses msedgewebview2 = 184,5 MB** (akar WebView2
ber-induk SearchHost) = ±240 MB untuk UI pencarian Windows yang tidak dipakai (Start/pencarian = Win12).
StartMenuExperienceHost 91,3 MB, ShellExperienceHost 34,6 MB, ShellHost 26,6 MB. Angka "111 MB total" uji mode shell
2026-11-11 belum menghitung WebView2 → ukur ulang dengan `tools\measure-win12.ps1` (Task 1 wajib menjumlahkan
msedgewebview2 yang induknya SearchHost).

- [ ] **Step 1 (laporan):** Di mode shell, catat `ParentProcessId`, `CreationDate`, `CommandLine` SearchHost, ShellHost,
  msedgewebview2, dan `explorer.exe /factory,{682159d9-...}` (= `CLSID_DesktopExplorerHost`, host jendela File
  Explorer) lewat `Get-CimInstance Win32_Process`; korelasikan dengan aksi (login, Pengaturan, Win+E, dialog file).
- [ ] **Step 2:** Opsi `settings.ini [shell] stopHosts=` (bawaan **kosong** = tidak melakukan apa pun; pengguna yang
  mengisi, mis. `SearchHost.exe`). Hanya di mode shell. Diperiksa di tick status 10 s yang **sudah ada** (tanpa timer
  baru) dan hanya bila daftar tidak kosong: `CreateToolhelp32Snapshot`, proses bernama sama di sesi yang sama →
  `TerminateProcess` (WebView2 anaknya ikut keluar — verifikasi). Backoff: muncul lagi ≥ 3× dalam 10 menit → berhenti
  menangani nama itu sampai login berikutnya, catat di log. Jangan pernah menyentuh nama di luar daftar; daftar yang
  diizinkan dikodekan: `SearchHost.exe`, `StartMenuExperienceHost.exe`, `ShellHost.exe`, `ShellExperienceHost.exe`.
- [ ] **Step 3:** Mode biasa **tidak** memakai `stopHosts` (Explorer langsung menjalankannya lagi → boros CPU).
  Untuk mode biasa lihat eksperimen di `08-diet-windows.md`.
- [ ] **Step 4:** Build; laporkan angka sebelum/sesudah dari pengguna (dengan `stopHosts=SearchHost.exe`), termasuk
  apakah Win+S, pencarian di Pengaturan, dan kotak cari aplikasi lain tetap bekerja.
