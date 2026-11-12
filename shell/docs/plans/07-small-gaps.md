# Fase 7 — Celah Kecil: Kalender & Notifikasi, USB, Baterai Lemah, Snap Seret, Jump List, Progres Dok

> Agen: `executing-plans`. Baca `00-index.md` (Global Constraints). Tugas saling lepas; urutan bebas. Tugas berlabel
> **riset** punya syarat berhenti — patuhi, jangan memaksakan solusi tak terdokumentasi.

**Status (2026-11-12):** Task 1–3 dan Task 5 sudah diimplementasikan dengan TDD (Task 5 tanpa TDD: tidak ada logika murni; hanya build). Build TEMP exit 0, `tests\run-tests.ps1` exit 0 tanpa FAIL. Langkah uji oleh pengguna (flyout, toast, USB, notch baterai, jump list) belum dijalankan. Task 4 tidak dikerjakan (uji Fase 1 belum tercatat). Task 6 dan 7 BLOCKED; lihat `rencana-shell-penuh.md`. Task 8 hanya catatan.

**Fakta (2026-11-12):** klik jam/lonceng (`case IT_TCLOCK: case IT_CLOCK: case IT_BELL:` `win12shell.cpp` ±:2804)
mengirim Win+N ke Windows → tanpa Explorer kemungkinan tidak membuka apa pun. `HSHELL_FLASH` sudah ditangani
(±:4630); `TaskbarButtonCreated`/`ITaskbarList3`, jump list, dan `WM_DEVICECHANGE` belum ada. `g_msg` adalah jendela
`WS_POPUP` tingkat atas (±:4845) → menerima siaran `WM_DEVICECHANGE`. `explorer.exe /factory,{682159d9-...}` =
`CLSID_DesktopExplorerHost` (LocalServer32 explorer.exe) — host jendela File Explorer, digantikan fase 6.

---

### Task 1: Flyout Kalender + Notifikasi Win12 (mode shell)

**Files:** Create `w12calendar.inc`, `w12cal_logic.h`, `tests\w12cal_logic_test.cpp`; Modify `win12shell.cpp`
(include setelah `w12flyout.inc`; cabang `g_shellMode` di `case IT_TCLOCK: case IT_CLOCK: case IT_BELL:`), `tests\run-tests.ps1`.

**Interfaces:**
```cpp
struct W12Day { int y, m, d; bool inMonth; };
void W12MonthGrid(int year, int month, int firstDow, W12Day out[42]); // firstDow seperti LOCALE_IFIRSTDAYOFWEEK: 0 = Senin … 6 = Minggu
int  W12DaysInMonth(int year, int month);
static void CalOpen(); static void CalClose();   // panel berlapis, tiru pola flyout baterai di w12flyout.inc
```
- [ ] **Step 1: Tes:**
```cpp
W12Day g[42];
W12MonthGrid(2026, 11, 0, g); CHECK(g[0].y == 2026 && g[0].m == 10 && g[0].d == 26 && !g[0].inMonth);
CHECK(g[6].m == 11 && g[6].d == 1 && g[6].inMonth && g[17].d == 12);                 // 12 Nov 2026 = Kamis
W12MonthGrid(2026, 11, 6, g); CHECK(g[0].m == 11 && g[0].d == 1);                     // minggu mulai Minggu
W12MonthGrid(2026, 2, 0, g);  CHECK(g[6].d == 1 && g[33].d == 28 && g[34].m == 3 && g[41].d == 8);
CHECK(W12DaysInMonth(2028, 2) == 29 && W12DaysInMonth(2100, 2) == 28 && W12DaysInMonth(2000, 2) == 29);
W12MonthGrid(2026, 1, 0, g);  CHECK(g[0].y == 2025 && g[0].m == 12 && g[0].d == 29);   // lintas tahun
```
- [ ] **Step 2:** Implementasi logika → tes lulus.
- [ ] **Step 3:** Flyout di atas jam (kanan bawah): judul "Kamis, 12 November" (format `GetDateFormatEx` locale
  pengguna), bulan + tahun, ‹ ›, kisi 6×7 (hari ini = lingkaran aksen, di luar bulan = `C.sub2`), tombol "Hari ini";
  bagian atas "Notifikasi": teks "Tidak ada notifikasi baru" (notifikasi aplikasi lain tidak bisa dibaca tanpa identitas
  paket). Hari pertama minggu dari `LOCALE_IFIRSTDAYOFWEEK`. Esc/klik di luar menutup; tutup → `ReleaseMem`+`TrimSoon`.
- [ ] **Step 4:** `tools\test-toast.ps1`: kirim satu toast uji lewat `Windows.UI.Notifications` dengan AUMID PowerShell
  (`{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe`). Pengguna menjalankannya di mode
  shell; hasil (tampil/tidak) dicatat di `rencana-shell-penuh.md`. Tidak tampil → dokumentasikan batasan; jalur
  "identitas paket sparse + sertifikat" (butuh admin) hanya dicatat sebagai opsi masa depan.
- [ ] **Step 5:** Build; laporkan.

### Task 2: USB — keluarkan dengan aman + pemberitahuan sambung (kedua mode)

**Files:** Create `w12usb.inc`; Modify `win12shell.cpp` (`WM_DEVICECHANGE` di prosedur `g_msg`, item tray/flyout),
`build.ps1` (`-lcfgmgr32 -lsetupapi`).

**Interfaces:** `static int UsbList(UsbVol *out, int cap);` (`struct UsbVol { wchar_t letter; wchar_t label[64];
DEVINST inst; };`), `static bool UsbEject(const UsbVol &v, wchar_t *why, int cap);`
- [ ] **Step 1:** `UsbList`: drive `DRIVE_REMOVABLE` atau bus USB (`IOCTL_STORAGE_QUERY_PROPERTY`
  `StorageDeviceProperty.BusType == BusTypeUsb`) → `IOCTL_STORAGE_GET_DEVICE_NUMBER` → cocokkan dengan antarmuka
  `GUID_DEVINTERFACE_DISK` (SetupDi) → `CM_Get_Parent` = `inst`. Tanpa polling: dipanggil saat flyout dibuka dan saat
  `DBT_DEVICEARRIVAL`/`DBT_DEVICEREMOVECOMPLETE` (`DBT_DEVTYP_VOLUME`).
- [ ] **Step 2:** `UsbEject`: `CM_Request_Device_EjectW(inst, &veto, vetoName, MAX_PATH, 0)`; veto →
  `why` = "Perangkat sedang dipakai oleh <vetoName>" (atau "sedang dipakai"). Sukses → HUD notch
  "Aman untuk mencabut <label>".
- [ ] **Step 3:** UI: ikon USB (glyph `0xE88E`) muncul di tray dok hanya bila `UsbList > 0`; klik → menu
  "Keluarkan <label> (E:)" per drive + "Buka" (fase 6: win12files; selain itu explorer). Sambung baru → notch singkat
  "<label> terhubung — klik untuk membuka" (mode shell saja; mode biasa Windows punya AutoPlay sendiri).
- [ ] **Step 4:** Build; uji pengguna dengan flashdisk: muncul, buka, keluarkan saat file terbuka (harus ditolak dengan
  pesan), keluarkan normal.

### Task 3: Peringatan baterai lemah di notch (mode shell)

**Files:** Modify `w12tasks_logic.h` (atau `w12ui_logic.h`), tesnya, dan titik pembaruan status baterai di
`win12shell.cpp` (grep `GetSystemPowerStatus`).

**Interfaces:** `int W12BatteryAlert(int pct, bool charging, int *armed);` → 20/10/5 saat pertama kali turun ke/di bawah
ambang itu ketika tidak mengisi, selain itu 0. `*armed` = ambang terendah yang sudah diperingatkan (awal 100); mengisi
atau `pct >= *armed + 5` → reset ke 100.
- [ ] **Step 1: Tes:** `armed=100`: (25,false)→0; (20,false)→20; (19,false)→0; (10,false)→10; (4,false)→5;
  (4,true)→0 dan `armed==100`; (21,false) setelah reset → 0; (20,false)→20.
- [ ] **Step 2:** Implementasi + panggil di pembaruan status (sudah berkala 10 s, **tanpa** timer baru); hasil ≠ 0 →
  notch tampil 6 s: "Baterai <pct>% — sambungkan pengisi daya" (5% merah). Build; tes lulus.

### Task 4: Snap dengan menyeret ke tepi (kerjakan bila uji fase 1 menunjukkan tidak ada)

**Files:** Create `w12snapdrag.inc`; Modify `win12shell.cpp` (mulai/stop di `ShellModeStart/Stop`). Memakai
`W12SnapRect`/`W12SN_*` dari fase 5 Task 3.
- [ ] **Step 1:** `SetWinEventHook(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND, nullptr, cb, 0, 0,
  WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS)`. START (jendela `IsTaskWindow`, bukan resize: ukuran awal = ukuran
  saat timer pertama) → timer 50 ms **hanya selama seret**: kursor ≤ 8 px dari tepi kiri/kanan/atas monitor → pratinjau
  (jendela berlapis tembus klik, `C.accent` alfa 0,25, sudut 8 dip, rect = `W12SnapRect`). END → bila pratinjau aktif
  terapkan (atas = maximize), hancurkan pratinjau, `KillTimer`.
- [ ] **Step 2 (opsional):** Win+Z → menu tata letak (½|½, ⅔|⅓, ⅓|⅔, empat kuadran) untuk jendela depan; posisi
  dihitung dengan fungsi murni baru `W12LayoutRect(work, layout, cell)` + tes.
- [ ] **Step 3:** Build; uji pengguna.

### Task 5: Jump list "Terbaru" di menu klik kanan dok (kedua mode)

**Files:** Modify fungsi menu klik kanan aplikasi dok di `win12shell.cpp` (grep pemanggil `TogglePin(`).
- [ ] **Step 1:** AUMID app: `g_apps[i].aumid`; kosong & ada jendela → `SHGetPropertyStoreForWindow` →
  `PKEY_AppUserModel_ID`; tetap kosong → lewati. `CoCreateInstance(CLSID_ApplicationDocumentLists)` →
  `SetAppID(aumid)` → `GetList(ADLT_RECENT, 8, IID_IObjectArray)` → nama `SIGDN_NORMALDISPLAY` sebagai item menu di
  bawah judul "Terbaru"; klik → `SHCreateItemFromIDList`/`IShellItem` → `ShellExecuteExW` dengan `SEE_MASK_IDLIST`.
  Semua objek dilepas setelah menu ditutup.
- [ ] **Step 2:** Build; uji pengguna: Word/Notepad/Paint menampilkan file terbaru.

### Task 6 (riset): Progres/overlay ikon dok dari `ITaskbarList3`

- [ ] **Step 1:** Mode shell: kirim pesan terdaftar `RegisterWindowMessageW(L"TaskbarButtonCreated")` ke jendela tugas
  baru (`HSHELL_WINDOWCREATED`) agar aplikasi mau memanggil `ITaskbarList3`.
- [ ] **Step 2:** Build debug sementara yang mencatat semua pesan ke `Shell_TrayWnd` milik Win12 (nama, wParam,
  lParam, `WM_COPYDATA` dwData + ukuran) ke `%TEMP%\w12tray-msgs.log`; program uji kecil di `%TEMP%` memanggil
  `SetProgressValue(hwnd, 50, 100)` dan `SetOverlayIcon`.
- [ ] **Step 3: Syarat berhenti:** bila tidak ada pesan yang bisa ditafsirkan dengan pasti (struktur terdokumentasi),
  hentikan, hapus logging, catat "progres dok: batasan" di `rencana-shell-penuh.md`. Bila ada: rancang usulan dan
  **tanya pengguna** sebelum implementasi.

### Task 7 (riset, opsional): Ikon desktop

- [ ] **Step 1:** Prototipe di **proses terpisah** (`win12files.exe --desktop`): jendela tingkat atas tepat di atas
  `g_desk` (bukan anak; `g_desk` berlapis ULW tidak bisa menampilkan anak) berisi `IShellView` folder Desktop
  (`FWF_DESKTOP | FWF_NOSCROLL | FWF_TRANSPARENT`).
- [ ] **Step 2: Syarat berhenti:** latar tidak bisa tembus ke wallpaper tanpa menyalin wallpaper ke memori proses
  ini, atau privat > 25 MB → hentikan, catat sebagai batasan. Berhasil → tunjukkan tangkapan + angka ke pengguna
  sebelum dijadikan fitur (`settings.ini [shell] desktopicons=0` bawaan mati).

### Task 8: Pengaturan Windows yang bergantung pada Explorer (hanya catatan)

- [ ] Pengguna mencoba di mode shell: Personalisasi > Latar belakang / Warna / Tema, Layar, Bilah tugas, Layar kunci.
  Catat halaman yang gagal atau memicu `explorer.exe /factory` (lihat `tools\check-shell.ps1` fase 5) di
  `rencana-shell-penuh.md`. Wallpaper: arahkan ke menu desktop Win12 "Ganti wallpaper…" (fase 1).
