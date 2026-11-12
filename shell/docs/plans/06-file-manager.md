# Fase 6 — Win12 Files: Pengganti Jendela File Explorer

> Agen: `executing-plans`. Baca `00-index.md` (Global Constraints). Butuh fase 3 (indeks `w12files.h`) untuk
> pencarian. Proyek terbesar; kerjakan satu Task per sesi.

**Goal:** Membuka folder (Win+E, folder dari Start/dok, opsional semua "Buka folder" Windows) memakai `win12files.exe`
yang ringan dan berhenti total saat jendela terakhir ditutup, bukan `explorer.exe /factory,{682159d9-...}`
(±115 MB privat, diukur 2026-11-11, tetap hidup setelah jendela ditutup).

**Desain yang sudah diputuskan:**
- **Proses terpisah** `win12files.exe` (bukan di dalam win12shell): ekstensi shell pihak ketiga yang crash tidak
  menjatuhkan dok/desktop, dan RAM kembali 100% saat ditutup. Satu proses untuk semua jendela (mutex
  `Win12FilesSingleInstance`; instans kedua mengirim `WM_COPYDATA` berisi jalur ke jendela pesan `Win12FilesMsg`
  lalu keluar). Keluar ≤ 2 s setelah jendela terakhir ditutup.
- Isi folder = **`IExplorerBrowser`** (`CLSID_ExplorerBrowser`, in-proc shell32/ExplorerFrame) dengan
  `EBO_SHOWFRAMES | EBO_NOBORDER | EBO_ALWAYSNAVIGATE`: tampilan, thumbnail, seret-lepas, ganti nama, menu konteks
  asli, salin/pindah dengan dialog progres Windows, panel navigasi, panel pratinjau/detail — semuanya dari Windows,
  bukan ditulis ulang. Thread STA dengan `OleInitialize` (wajib untuk seret-lepas).
- Bingkai Win12 digambar sendiri dengan **GDI** (bukan D2D, agar exe kecil): baris tab (tinggi 36 dip) + baris
  navigasi (40 dip: ←, →, ↑, segarkan, alamat `Edit`, kotak cari `Edit`) + bilah perintah (40 dip: Baru folder, Potong,
  Salin, Tempel, Ganti nama, Hapus, Urutkan ▾, Tampilan ▾). Glyph Segoe Fluent Icons; warna gelap `#202020`/panel
  `#2B2B2B`/teks `#FFFFFF`, terang `#F3F3F3`/`#FFFFFF`/`#1A1A1A`, aksen dari `DwmGetColorizationColor`. Tema ikut
  `settings.ini [shell] theme` seperti win12shell. Bilah judul: `DWMWA_USE_IMMERSIVE_DARK_MODE` (20) + backdrop
  `DWMWA_SYSTEMBACKDROP_TYPE` (38) = 2 (Mica) bila tersedia.
- Mode gelap isi DefView: `uxtheme` ordinal 135 `SetPreferredAppMode(1 /*AllowDark*/)`, ordinal 133
  `AllowDarkModeForWindow(hwnd, TRUE)`, `SetWindowTheme(hwndAlamat, L"DarkMode_CFD", nullptr)`. Best effort: bila isi
  tetap terang, catat — jangan meretas lebih jauh.
- Tab: maks 12; tiap tab punya `IExplorerBrowser` sendiri (riwayat ←/→ milik browser itu, `SBSP_NAVIGATEBACK/
  FORWARD/PARENT`); tab tidak aktif `ShowWindow(SW_HIDE)` (tidak dihancurkan, agar riwayat tetap).
- Pencarian di kotak cari = indeks fase 3 (`W12FxOpen` + `W12FxSearch`, maks 500 hit, disaring berawalan jalur folder
  aktif) → `SHCreateShellItemArrayFromIDLists` → `IExplorerBrowser::FillFromObject(array, EBF_NONE)`. Indeks belum ada →
  teks status "Indeks belum siap" (tanpa `search-ms`, WSearch mati).
- Perintah bilah: seleksi `IFolderView2::GetSelection` → `BHID_SFUIObject` `IContextMenu` → `InvokeCommand` verb
  kanonis `cut`/`copy`/`paste`/`rename`/`delete`/`properties`; Baru folder = menu latar
  (`IShellView::GetItemObject(SVGIO_BACKGROUND)`) verb `NewFolder`; Tampilan = `IFolderView2::SetViewModeAndIconSize`
  (Detail, Daftar, Ikon sedang 48, Ikon besar 96, Ubin); Urutkan = `SetSortColumns` (`PKEY_ItemNameDisplay`,
  `PKEY_DateModified`, `PKEY_Size`, `PKEY_ItemTypeText`; klik ulang = balik arah).

---

### Task 1: Logika murni `w12fm_logic.h` + tes

**Files:** Create `w12fm_logic.h`, `tests\w12fm_logic_test.cpp`; Modify `tests\run-tests.ps1`.

**Interfaces (Produces):**
```cpp
enum { W12FM_MAXTABS = 12 };
struct W12Tabs { int n, active; int id[W12FM_MAXTABS]; int nextId; };
int  W12TabsAdd(W12Tabs *t, bool afterActive);   // id baru atau -1 bila penuh; tab baru jadi aktif; afterActive = sisip kanan tab aktif
int  W12TabsClose(W12Tabs *t, int index);        // aktif baru: tetangga kanan, bila tidak ada kiri; n==0 → -1 (jendela ditutup)
void W12TabsCycle(W12Tabs *t, int dir);          // Ctrl+Tab / Ctrl+Shift+Tab, berputar
void W12TabsMove(W12Tabs *t, int from, int to);  // seret tab; aktif ikut tab yang dipindah
enum { W12FA_NONE = 0, W12FA_BACK, W12FA_FORWARD, W12FA_UP, W12FA_REFRESH, W12FA_FOCUS_ADDRESS, W12FA_FOCUS_SEARCH,
       W12FA_NEW_TAB, W12FA_CLOSE_TAB, W12FA_NEXT_TAB, W12FA_PREV_TAB, W12FA_NEW_WINDOW, W12FA_NEW_FOLDER, W12FA_TAB_N };
int W12FmAccel(unsigned vk, bool ctrl, bool shift, bool alt, bool focusInEdit, int *tabN);
int W12FmNormalizeAddress(const wchar_t *in, wchar_t *out, int cap); // trim spasi, buang kutip luar, '/'→'\', buang '\' akhir kecuali "C:\"; 0 = kosong
int W12FmParseArgs(const wchar_t *cmdLine, wchar_t *path, int cap, bool *select); // "<exe> [/select,]<jalur>"; tanpa jalur → path kosong
```
Tabel `W12FmAccel`: Alt+← BACK, Alt+→ FORWARD, Alt+↑ UP; Backspace UP **hanya** bila `!focusInEdit`; F5 REFRESH;
Ctrl+L / Alt+D / F4 FOCUS_ADDRESS; Ctrl+F / Ctrl+E / F3 FOCUS_SEARCH; Ctrl+T NEW_TAB; Ctrl+W / Ctrl+F4 CLOSE_TAB;
Ctrl+Tab NEXT_TAB, Ctrl+Shift+Tab PREV_TAB; Ctrl+N NEW_WINDOW; Ctrl+Shift+N NEW_FOLDER; Ctrl+1..9 TAB_N (`*tabN` =
0..8, Ctrl+9 = tab terakhir → `*tabN = -1`). Lainnya NONE (diteruskan ke DefView).

- [x] **Step 1: Tes**, minimal:
```cpp
W12Tabs t = {};
CHECK(W12TabsAdd(&t, false) == 0 && W12TabsAdd(&t, false) == 1 && W12TabsAdd(&t, false) == 2 && t.active == 2);
t.active = 0; CHECK(W12TabsAdd(&t, true) == 3 && t.id[1] == 3 && t.active == 1);         // sisip kanan tab aktif
CHECK(W12TabsClose(&t, 1) == 1 && t.n == 3 && t.id[1] == 1);                             // aktif → tetangga kanan
t.active = 2; CHECK(W12TabsClose(&t, 2) == 1 && t.n == 2);                                // aktif paling kanan → kiri
W12TabsCycle(&t, 1); CHECK(t.active == 0); W12TabsCycle(&t, -1); CHECK(t.active == 1);
W12TabsMove(&t, 1, 0); CHECK(t.id[0] == 1 && t.active == 0);
W12Tabs full = {}; for (int i = 0; i < 12; i++) W12TabsAdd(&full, false); CHECK(W12TabsAdd(&full, false) == -1);
W12Tabs one = {}; W12TabsAdd(&one, false); CHECK(W12TabsClose(&one, 0) == -1 && one.n == 0);
int n;
CHECK(W12FmAccel(0x25, false, false, true, false, &n) == W12FA_BACK);
CHECK(W12FmAccel(0x08, false, false, false, true, &n) == W12FA_NONE && W12FmAccel(0x08, false, false, false, false, &n) == W12FA_UP);
CHECK(W12FmAccel('N', true, true, false, false, &n) == W12FA_NEW_FOLDER && W12FmAccel('N', true, false, false, false, &n) == W12FA_NEW_WINDOW);
CHECK(W12FmAccel('3', true, false, false, false, &n) == W12FA_TAB_N && n == 2);
CHECK(W12FmAccel('9', true, false, false, false, &n) == W12FA_TAB_N && n == -1);
CHECK(W12FmAccel('C', true, false, false, false, &n) == W12FA_NONE);                     // salin = milik DefView
wchar_t o[260];
CHECK(W12FmNormalizeAddress(L"  \"C:/Users/u/\"  ", o, 260) && !wcscmp(o, L"C:\\Users\\u"));
CHECK(W12FmNormalizeAddress(L"C:\\", o, 260) && !wcscmp(o, L"C:\\"));
CHECK(W12FmNormalizeAddress(L"shell:Downloads", o, 260) && !wcscmp(o, L"shell:Downloads"));
CHECK(W12FmNormalizeAddress(L"   ", o, 260) == 0);
bool sel;
CHECK(W12FmParseArgs(L"\"C:\\x\\win12files.exe\" /select,\"C:\\a b\\c.txt\"", o, 260, &sel) && sel && !wcscmp(o, L"C:\\a b\\c.txt"));
CHECK(W12FmParseArgs(L"win12files.exe D:\\Data", o, 260, &sel) && !sel && !wcscmp(o, L"D:\\Data"));
CHECK(W12FmParseArgs(L"win12files.exe", o, 260, &sel) == 0 && o[0] == 0);
```
- [x] **Step 2–4:** gagal → implementasi → `w12fm_logic tests passed`.

### Task 2: Kerangka exe — jendela, satu instans, satu tab

**Files:** Create `win12files.cpp`; Modify `build.ps1` (target kedua seperti `win12boot.exe`:
`g++ -std=c++17 -O2 -Wall -municode -mwindows -static -s win12files.cpp w12files.cpp w12search.cpp -o win12files.exe
-lole32 -loleaut32 -lshell32 -lshlwapi -luuid -lcomctl32 -luxtheme -ldwmapi -lgdi32 -luser32 -lpropsys`, cetak ukurannya).

**Interfaces (Produces):** `struct FmTab { IExplorerBrowser *eb; DWORD cookie; wchar_t title[128]; PIDLIST_ABSOLUTE cur; };`
`struct FmWin { HWND h, addr, search; W12Tabs tabs; FmTab tab[W12FM_MAXTABS]; };` maks 16 jendela;
`static FmWin *FmOpen(const wchar_t *path, bool select);` `static void FmNavigate(FmWin *w, const wchar_t *text);`
`static FmTab *FmActive(FmWin *w);`

- [x] **Step 1:** `wWinMain`: `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)`, `OleInitialize`, mutex/
  `WM_COPYDATA` (dwData `0x57314631`), kelas `Win12Files` (jendela) dan `Win12FilesMsg` (`HWND_MESSAGE`). Tanpa jalur →
  buka "Beranda" (`shell:::{f874310e-b6b7-47dc-bc84-b9e6b38f5903}`; gagal → `FOLDERID_Profile`).
- [x] **Step 2:** Satu tab: `CoCreateInstance(CLSID_ExplorerBrowser)`, `Initialize(h, &rcIsi, {FVM_DETAILS, 0})`,
  `SetOptions(EBO_SHOWFRAMES | EBO_NOBORDER | EBO_ALWAYSNAVIGATE)`, `Advise(IExplorerBrowserEvents)` →
  `OnNavigationComplete` memperbarui alamat (`SHGetNameFromIDList(SIGDN_DESKTOPABSOLUTEEDITING)`), judul tab
  (`SIGDN_NORMALDISPLAY`), judul jendela, ikon jendela. `FmNavigate`: `W12FmNormalizeAddress` → `ExpandEnvironmentStringsW`
  → `SHParseDisplayName` → `BrowseToIDList(pidl, SBSP_ABSOLUTE)`; gagal → teks status merah
  "Windows tidak dapat menemukan '<teks>'". `/select,` → navigasi ke induk lalu
  `IFolderView2::SelectItem` + `SVSI_SELECT|SVSI_ENSUREVISIBLE|SVSI_FOCUSED`.
- [x] **Step 3:** Loop pesan: `W12FmAccel` dulu (fokus edit = `GetFocus()` adalah `addr`/`search`); bila NONE dan
  fokus bukan edit → `IInputObject` dari `GetCurrentView` → `TranslateAcceleratorIO(&msg) == S_OK` dilewati.
  `WM_SIZE` → `SetRect` browser aktif. `WM_DPICHANGED` → `SetWindowPos` ke rect saran + hitung ulang tata letak.
- [x] **Step 4:** Tutup jendela: `Unadvise`, `Destroy`, `Release` semua tab, `CoTaskMemFree(cur)`; jendela terakhir →
  `PostQuitMessage(0)`; `OleUninitialize`; keluar.
- [ ] **Step 5:** Build TEMP (0 peringatan); jalankan `%TEMP%\win12build\win12files.exe C:\Windows` sekali, cek
  jendela muncul lalu tutup, dan proses hilang ≤ 2 s (`Get-Process win12files`). Laporkan privat MB saat terbuka.
  > Status: build TEMP exit 0, stderr 0, 0 peringatan (`win12files.exe` 263.168 byte). **BLOCKED:** menjalankan exe adalah tes GUI, tidak diizinkan tanpa izin; diserahkan ke pengguna.

### Task 3: Bingkai Win12 — tab, navigasi, bilah perintah, tema

**Files:** Modify `win12files.cpp`.
- [ ] **Step 1:** Gambar baris tab/navigasi/perintah (GDI, `WM_PAINT` dengan DC memori seukuran area bingkai saja),
  hover/tekan per tombol, tooltip (`TOOLTIPS_CLASS`). Tab: klik = aktif, klik tengah/× = tutup, `+` = tab baru,
  seret = `W12TabsMove`, klik ganda area kosong = tab baru. ←/→ nonaktif (abu) sesuai riwayat
  (`IExplorerBrowser` → `IServiceProvider` `SID_STopLevelBrowser` → `ITravelLogStg` hitung entri; gagal → selalu aktif).
- [ ] **Step 2:** Bilah perintah sesuai Desain; tombol yang butuh seleksi (Potong, Salin, Ganti nama, Hapus) abu bila
  `GetSelection` kosong — dicek saat bilah digambar ulang (hover, klik, `OnNavigationComplete`); boleh terlambat,
  tanpa timer.
- [ ] **Step 3:** Tema gelap/terang + mode gelap DefView (Desain). Build; tangkapan layar DPI-aware gelap & terang
  untuk laporan (lihat memori layar 150%).

### Task 4: Pencarian dengan indeks Win12

**Files:** Modify `win12files.cpp`.
- [x] **Step 1:** Enter di kotak cari → `W12FxOpen(%LOCALAPPDATA%\Win12Shell\files.idx)` (buka sekali, simpan view;
  tutup saat proses keluar), `W12SearchMakeQuery`, `W12FxSearch` cap 500 di **thread pekerja** (UI tidak membeku),
  saring berawalan jalur folder aktif (tanpa beda huruf, batas `\`), hasil → `SHCreateShellItemArrayFromIDLists` →
  `FillFromObject`. Placeholder kotak cari: `Cari di <nama folder>`. Esc di kotak cari → kembali ke folder.
- [ ] **Step 2:** Build; uji: cari nama file yang ada di Documents dari folder Documents → muncul; dari `C:\Windows`
  → kosong/"tidak ada hasil" (di luar indeks).

### Task 5: Sambungkan ke win12shell (mode shell) + opsi asosiasi folder

**Files:** Modify `win12shell.cpp` (`ShellKey` `case 'E'`), `w12start.inc` (buka hit FILE folder / "Buka lokasi"),
`deploy-win12.ps1` (pasang `win12files.exe`, ganti nama bila sedang berjalan), `uninstall-win12.ps1`,
`win12-startup.ps1` atau skrip baru `win12-files-assoc.ps1`.
- [x] **Step 1:** Mode shell + `settings.ini [files] own=1` (bawaan 1): Win+E dan folder dari Start/dok →
  `win12files.exe "<jalur>"`; exe tidak ada → `explorer.exe` seperti sekarang. Mode biasa tidak berubah.
- [x] **Step 2:** `win12-files-assoc.ps1 -Action Enable|Disable|Status` (HKCU saja): cadangkan lalu set
  `HKCU\Software\Classes\Folder\shell\open\command` (Default) = `"<dir>\win12files.exe" "%1"` tanpa nilai
  `DelegateExecute`, sama untuk `Directory\shell\open` dan `Drive\shell\open`; Disable memulihkan cadangan
  (`HKCU\Software\Win12Shell\FilesAssocBackup`). `uninstall-win12.ps1` memanggil Disable. **Agen tidak menjalankan
  Enable** — hanya pengguna. Status mencetak nilai gabungan `HKCR\Folder\shell\open\command`.
- [x] **Step 3:** Pengaman putaran: bila win12files gagal inisialisasi browser, jalankan `explorer.exe "<jalur>"`
  langsung (explorer dengan argumen jalur tidak lewat asosiasi) dan keluar.
- [x] **Step 4:** Build; tes struktur (`tests\startup_autostart_test.ps1` atau tes skrip baru yang mem-parse skrip dan
  mengecek uninstall memanggil Disable).

### Task 6: Ukur + laporan

- [ ] `tools\measure-win12.ps1`-gaya untuk `win12files`: privat MB 1 tab / 5 tab / setelah 50 navigasi; waktu buka
  pertama (`Measure-Command` start → jendela muncul). Target: 1 tab ≤ 45 MB, keluar penuh setelah tutup.
  Daftar uji pengguna: salin/tempel antar tab, seret ke dok/desktop, ganti nama (F2), Hapus ke Recycle Bin, klik kanan
  → menu lengkap (7-Zip dll.), pratinjau (Alt+P), OneDrive status ikon, jalur jaringan `\\server`, drive USB, ZIP
  dibuka sebagai folder, Ctrl+Z.
