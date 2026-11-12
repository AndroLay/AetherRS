# Fase 1 — Wallpaper, Desktop Virtual, Alt+Tab, Task View (mode shell)

> Agen: `executing-plans`. Baca dulu `00-index.md` (Global Constraints). Kode draf sudah ada:
> `w12tasks.inc` (wallpaper + desktop virtual, belum dikompilasi) dan `w12overlay.inc` (Alt+Tab + Task View,
> belum dikompilasi). Tugas fase ini: logika murni + tes, menyelesaikan host, menyambungkan, membangun.

**Goal:** Di mode shell, desktop menampilkan wallpaper Windows, Alt+Tab/Task View Win12 berfungsi dengan thumbnail
DWM langsung, dan desktop virtual (maks 9) bisa dibuat/ditutup/dipindah lewat pintasan Windows yang sama.

**Desain yang sudah diputuskan (jangan diubah):**
- Wallpaper: `g_desk` (kelas `Progman`) menjadi `WS_EX_LAYERED`; thread `WallThread` mendekode lewat WIC, hasil
  `HBITMAP` di-`PostMessage` (`WM_W12_WALL`) lalu `DeskWallApply` → `UpdateLayeredWindow`, bitmap langsung dibuang
  (piksel disimpan DWM, bukan memori privat). Gaya dari `HKCU\Control Panel\Desktop` `WallpaperStyle`/`TileWallpaper`.
- Desktop virtual = menyembunyikan jendela (`ShowWindowAsync SW_HIDE`), dicatat di `vdesk-hidden.txt` (folder exe)
  agar bisa dipulihkan setelah crash. Tanpa polling: `VdScan()` hanya saat pindah desktop/Task View dibuka.
- Alt+Tab cepat (Alt dilepas < 110 ms) berpindah tanpa menggambar overlay; ditahan → kartu thumbnail DWM.
- Jendela overlay (`g_ovBg`, `g_ovUi`, `g_ovTh`, `g_hud`) memakai kelas `Win12Tasks` dan dihancurkan saat ditutup.
- Kait keyboard (thread kait) hanya `PostMessageW(g_tkMsg, WM_W12_TASK, TK_*, arg)`; semua UI di thread UI.

---

### Task 1: Logika murni + tes

**Files:**
- Create: `w12tasks_logic.h` (C++ header-only, `inline`, tanpa `<windows.h>`)
- Create: `w12vdfile.h` (C **dan** C++, `static inline`, hanya `<stdlib.h>`; dipakai juga oleh `win12boot.c`)
- Create: `tests\w12tasks_logic_test.cpp`; Modify: `tests\run-tests.ps1` (tambah `Build-And-Run 'w12tasks_logic_test' @((Join-Path $PSScriptRoot 'w12tasks_logic_test.cpp'))`)

**Interfaces (Produces):**
```cpp
// w12tasks_logic.h
struct W12RectF { float l, t, r, b; };
enum { W12AT_PASS = 0, W12AT_SWALLOW, W12AT_STEP_FWD, W12AT_STEP_BACK, W12AT_COMMIT, W12AT_CANCEL };
struct W12AltTab { int state; unsigned altVk; };          // state: 0 diam, 1 aktif, 2 dibatalkan (tunggu Alt dilepas)
int W12AltTabKey(W12AltTab *s, unsigned vk, bool down, bool altHeld, bool shiftHeld, bool ctrlHeld);
enum { W12WK_NONE = 0, W12WK_TASKVIEW, W12WK_DESK_PREV, W12WK_DESK_NEXT, W12WK_DESK_NEW, W12WK_DESK_CLOSE,
       W12WK_MOVE_PREV, W12WK_MOVE_NEXT };
int W12WinTaskKey(unsigned vk, bool ctrl, bool shift, bool alt);   // dipanggil hanya saat tombol Win ditahan
int W12VdStep(int cur, int count, int dir);        // tanpa putar balik: clamp ke [0, count-1]
int W12VdCloseDest(int n, int count);              // tujuan jendela desktop n: n>0 ? n-1 : 1; count<2 → -1
int W12VdIndexAfterClose(int idx, int n);          // idx>n ? idx-1 : (idx==n ? (n>0 ? n-1 : 0) : idx)
void W12WallRect(int style, int imgW, int imgH, int monW, int monH, int *dw, int *dh, int *dx, int *dy);
struct W12FlowParams { float maxW, maxH, th0, header, pad, gap, minTh, shrink; };
void W12FlowLayout(const float *aspect, int n, const W12FlowParams *p, W12RectF *card, W12RectF *thumb,
                   float *outW, float *outH);
// w12vdfile.h — baris "<hwnd heksadesimal> <pid desimal>\r\n" (format VdSave di w12tasks.inc)
static inline int W12VdParseNext(const char **cur, unsigned long long *hwnd, unsigned long *pid); // 1 = satu entri, 0 = habis/rusak
```

Aturan `W12AltTabKey` (vk: Tab 0x09, Esc 0x1B, ←0x25, →0x27, Alt 0x12/0xA4/0xA5):
1. Alt turun & state 0 → simpan `altVk` (0x12 disimpan sebagai 0xA4), `PASS`. Alt turun (ulangan) & state≠0 → `SWALLOW`.
2. Tab turun & `altHeld` & `!ctrlHeld` → state=1, kembalikan `shiftHeld ? STEP_BACK : STEP_FWD` (juga dari state 2).
3. state 1: ← turun → `STEP_BACK`; → turun → `STEP_FWD`; Esc turun → state=2, `CANCEL`.
4. state≠0 & Alt naik → state=0, `COMMIT` (UI menyuntik pelepasan Alt; lihat `SwCommit`).
5. state≠0 & tombol turun tanpa `altHeld` (pelepasan Alt hilang, mis. Ctrl+Alt+Del) → state=0, `COMMIT`.
6. state≠0 & tombol lain (turun/naik) → `SWALLOW`. state 0 & bukan kasus di atas → `PASS`.

Aturan `W12WinTaskKey`: Tab tanpa Ctrl/Alt → `TASKVIEW`; Ctrl saja + ←/→/`'D'`/F4(0x73) → `DESK_PREV`/`DESK_NEXT`/
`DESK_NEW`/`DESK_CLOSE`; Ctrl+Shift + ←/→ → `MOVE_PREV`/`MOVE_NEXT`; selain itu `NONE`.

`W12WallRect`: style 2 → (monW, monH); style 0 → ukuran gambar; style 6 skala = min(monW/imgW, monH/imgH), selain
itu (10, 22, lainnya) skala = max(...); `dw = (int)(imgW*sc + 0.5)` minimal 1 (sama untuk dh); `dx = (monW-dw)/2`,
`dy = (monH-dh)/2` (pembagian int C). `W12FlowLayout`: pindahkan algoritma `OvLayout` dari `w12overlay.inc`
(anchor `static void OvLayout`) apa adanya, ganti `SF(34)/SF(6)/SF(14)/SF(56)/0.88f` dengan
`p->header/p->pad/p->gap/p->minTh/p->shrink`, `maxW/maxH/th0` dari `p`, dan `OV_MAX` dengan `n` (array lokal
`std::vector` dilarang — pakai batas tetap 64, `n` dipotong ke 64).

- [ ] **Step 1: Tulis tes** di `tests\w12tasks_logic_test.cpp` (pola CHECK dari `00-index.md`), minimal:
```cpp
// Alt+Tab
W12AltTab s = {};
CHECK(W12AltTabKey(&s, 0xA4, true, true, false, false) == W12AT_PASS && s.altVk == 0xA4);
CHECK(W12AltTabKey(&s, 0x09, true, true, false, false) == W12AT_STEP_FWD && s.state == 1);
CHECK(W12AltTabKey(&s, 0x09, false, true, false, false) == W12AT_SWALLOW);
CHECK(W12AltTabKey(&s, 0x09, true, true, true, false) == W12AT_STEP_BACK);
CHECK(W12AltTabKey(&s, 0x1B, true, true, false, false) == W12AT_CANCEL && s.state == 2);
CHECK(W12AltTabKey(&s, 0x41, true, true, false, false) == W12AT_SWALLOW);
CHECK(W12AltTabKey(&s, 0xA4, false, false, false, false) == W12AT_COMMIT && s.state == 0);
CHECK(W12AltTabKey(&s, 0x09, true, true, false, true) == W12AT_PASS);          // Ctrl+Alt+Tab milik Windows
W12AltTab t = { 1, 0xA4 };
CHECK(W12AltTabKey(&t, 0x41, true, false, false, false) == W12AT_COMMIT && t.state == 0); // Alt hilang
W12AltTab u = {};
CHECK(W12AltTabKey(&u, 0x12, true, true, false, false) == W12AT_PASS && u.altVk == 0xA4);
// Win+…
CHECK(W12WinTaskKey(0x09, false, false, false) == W12WK_TASKVIEW);
CHECK(W12WinTaskKey(0x27, true, false, false) == W12WK_DESK_NEXT);
CHECK(W12WinTaskKey('D', true, false, false) == W12WK_DESK_NEW);
CHECK(W12WinTaskKey(0x73, true, false, false) == W12WK_DESK_CLOSE);
CHECK(W12WinTaskKey(0x25, true, true, false) == W12WK_MOVE_PREV);
CHECK(W12WinTaskKey('D', false, false, false) == W12WK_NONE);
// desktop
CHECK(W12VdStep(0, 3, -1) == 0 && W12VdStep(2, 3, 1) == 2 && W12VdStep(1, 3, 1) == 2);
CHECK(W12VdCloseDest(0, 3) == 1 && W12VdCloseDest(2, 3) == 1 && W12VdCloseDest(0, 1) == -1);
CHECK(W12VdIndexAfterClose(3, 1) == 2 && W12VdIndexAfterClose(0, 1) == 0 && W12VdIndexAfterClose(1, 1) == 0);
// wallpaper 1920x1080 di 1920x1200
int dw, dh, dx, dy;
W12WallRect(10, 1920, 1080, 1920, 1200, &dw, &dh, &dx, &dy); CHECK(dw == 2133 && dh == 1200 && dx == -106 && dy == 0);
W12WallRect(6, 1920, 1080, 1920, 1200, &dw, &dh, &dx, &dy);  CHECK(dw == 1920 && dh == 1080 && dx == 0 && dy == 60);
W12WallRect(2, 800, 600, 1920, 1200, &dw, &dh, &dx, &dy);    CHECK(dw == 1920 && dh == 1200 && dx == 0 && dy == 0);
W12WallRect(0, 800, 600, 1920, 1200, &dw, &dh, &dx, &dy);    CHECK(dw == 800 && dh == 600 && dx == 560 && dy == 300);
// tata letak kartu
W12FlowParams p = { 1000, 1000, 150, 34, 6, 14, 56, 0.88f };
float a1[1] = { 1.6f }, W, H; W12RectF c[64], th[64];
W12FlowLayout(a1, 1, &p, c, th, &W, &H);
CHECK(W == 252 && H == 196 && th[0].l == 6 && th[0].t == 34 && th[0].r == 246 && th[0].b == 184);
W12FlowLayout(a1, 0, &p, c, th, &W, &H); CHECK(W == 0 && H == 0);
float a40[40]; for (float &x : a40) x = 1.6f;
W12FlowParams q = { 1200, 600, 150, 34, 6, 14, 56, 0.88f };
W12FlowLayout(a40, 40, &q, c, th, &W, &H);
CHECK(W <= 1200.01f); for (int i = 0; i < 40; i++) CHECK(c[i].r <= W + 0.01f);
// berkas vdesk
const char *f = "1a2b 345\r\nff 7\r\n", *cur = f; unsigned long long hw; unsigned long pid;
CHECK(W12VdParseNext(&cur, &hw, &pid) == 1 && hw == 0x1a2b && pid == 345);
CHECK(W12VdParseNext(&cur, &hw, &pid) == 1 && hw == 0xff && pid == 7);
CHECK(W12VdParseNext(&cur, &hw, &pid) == 0);
const char *bad = "zz\r\n", *b2 = "12\r\n"; CHECK(W12VdParseNext(&bad, &hw, &pid) == 0 && W12VdParseNext(&b2, &hw, &pid) == 0);
```
- [ ] **Step 2:** `.\tests\run-tests.ps1` → gagal kompilasi (header belum ada).
- [ ] **Step 3:** Tulis `w12tasks_logic.h` dan `w12vdfile.h` sesuai Interfaces/aturan di atas.
- [ ] **Step 4:** `.\tests\run-tests.ps1` → `w12tasks_logic tests passed` dan semua tes lama tetap lulus.

### Task 2: Pakai logika murni di draf + host tugas

**Files:** Modify `w12tasks.inc`, `w12overlay.inc`.

**Interfaces (Produces, dipakai Task 3 dan fase 2):**
```cpp
static void TasksStart();   // UI thread; dipanggil di akhir ShellModeStart
static void TasksStop();    // UI thread; dipanggil di awal ShellModeStop
static int TasksKey(const KBDLLHOOKSTRUCT *k, WPARAM wp, bool winDown); // thread kait: 0 lewatkan, 1 telan, 2 telan + g_winCombo
// TK_TASKVIEW: lp 0 toggle, 1 buka, 2 tutup.  TK_DESK_GO / TK_MOVE_WIN: lp = -1/+1.  TK_SW_STEP: lp = -1/+1.
// TK_SW_COMMIT: lp = vk Alt yang harus disuntik naik (0 = tanpa suntik).  TK_GEST_UP/DOWN: dipakai fase 2.
```

- [ ] **Step 1:** Di `w12tasks.inc` setelah `#include <hidpi.h>`: `#include "w12tasks_logic.h"` dan `#include "w12vdfile.h"`.
  Ganti hitungan ukuran di `WallPlace` (anchor `static void WallPlace`, baris `const int mw = ...` s.d. `const int dx`)
  dengan `W12WallRect(style, sw, sh, mw, mh, &dw, &dh, &dx, &dy)`. Ganti parser di `VdRecover` dengan loop
  `W12VdParseNext`. Di `VdClose` pakai `W12VdCloseDest`/`W12VdIndexAfterClose` (perilaku harus sama).
  Pastikan `WallThread` **selalu** mem-post bitmap (isi warna `Colors\Background` bila dekode gagal) dan
  `DeleteObject` bitmap bila `PostMessageW` gagal atau `g_desk` sudah null di `DeskWallApply`.
- [ ] **Step 2:** Di `w12overlay.inc` ubah `OvLayout` menjadi pembungkus `W12FlowLayout` (params
  `{maxW, maxH, th0, SF(34), SF(6), SF(14), SF(56), 0.88f}`, konversi ke `RECT` dengan cast `(int)` seperti semula).
- [ ] **Step 3:** Tambah bagian akhir `w12overlay.inc` "// ---- host tugas": `static LRESULT CALLBACK TkProc(...)`,
  `TasksStart`, `TasksStop`, `TasksKey`, `static W12AltTab g_atState;` (khusus thread kait). Isi `TkProc`:
  - `WM_NCHITTEST`: `g_ovTh`, `g_ovBg`, `g_hud` → `HTTRANSPARENT` (bukan berlapis; klik harus tembus ke `g_ovUi`).
  - `WM_ERASEBKGND` → 1; `WM_PAINT` → `ValidateRect` lalu 0.
  - `g_ovUi`: `WM_MOUSEMOVE/WM_LBUTTONUP/WM_MBUTTONUP/WM_RBUTTONUP` → `OvMouse(m, GET_X_LPARAM(lp), GET_Y_LPARAM(lp))`;
    `WM_MOUSELEAVE` → `g_ovTrack=false; g_ovHot=g_ovDkHot=-1; OvRender()`; `WM_KEYDOWN/WM_SYSKEYDOWN` → `TvKey(wp)`;
    `WM_ACTIVATE` `WA_INACTIVE` saat `g_ovMode==OV_TV` → `PostMessageW(g_tkMsg, WM_W12_TASK, TK_TASKVIEW, 2)`.
  - `WM_W12_WALL` → `DeskWallApply(wp, (HBITMAP)lp)`.
  - `WM_TIMER`: selalu `KillTimer` dulu; `TKT_SWSHOW`→`SwShow()`; `TKT_FOCUS`→`VdFocusNow()`; `TKT_HUD`→ hancurkan
    `g_hud` (=nullptr) lalu bila `g_ovMode==OV_NONE`: `ReleaseMem(); TrimSoon();`; `TKT_TVREBUILD`→`TvRelayout()`.
  - `WM_W12_TASK` (wp): `TK_SW_STEP`→`SwStep((int)lp,true)`; `TK_SW_COMMIT`→`SwCommit((WPARAM)lp)`;
    `TK_SW_CANCEL`→ tutup bila `OV_SWITCH`; `TK_TASKVIEW`→ lp 0 `TvToggle()`, 1 `TvOpen()`, 2 `TvClose(nullptr)` bila terbuka;
    `TK_DESK_GO`→ `n=W12VdStep(g_vdCur,g_vdCount,(int)lp)`; bila Task View terbuka `VdGo(n,false); TvRelayout();`
    selain itu `n!=g_vdCur ? VdGo(n,true) : VdHud()`; `TK_DESK_NEW`→ di Task View `VdNew(false); TvRelayout();`
    selain itu `VdNew(true)`; `TK_DESK_CLOSE`→ `if (g_vdCount>1) VdClose(g_vdCur)` (+`TvRelayout()` bila terbuka);
    `TK_MOVE_WIN`→ jendela depan `IsTaskWindow`, `n=g_vdCur+lp`; n<0 abaikan; n>=g_vdCount → `g_vdCount<VD_MAX ? g_vdCount : abaikan`;
    `VdMove(fg,n); VdGo(n,true);` (jendela ikut, desktop pindah); `TK_GEST_UP`→`TvOpen()`;
    `TK_GEST_DOWN`→ Task View terbuka ? `TvClose(nullptr)` : `PostMessageW(g_msg, WM_W12_SHELLKEY, 'D', 0)`.
  - `TasksStart`: daftar kelas `Win12Tasks` (cursor panah), `g_tkMsg = CreateWindowExW(0, L"Win12Tasks", L"", 0,0,0,0,0,
    HWND_MESSAGE, nullptr, g_hi, nullptr)`, lalu `VdRecover(); VdScan(); DeskWallLoad();` (fase 2 menambah `GestStart()`).
  - `TasksStop`: `OvClose()`; tampilkan semua `g_vd[i].hid` (`ShowWindowAsync SW_SHOWNA`), `g_vdN=0; g_vdCount=1;
    g_vdCur=0; VdSave();` (menghapus berkas), naikkan `g_wallGen` (hasil wallpaper telat diabaikan), hancurkan `g_hud`
    dan `g_tkMsg` (=nullptr).
  - `TasksKey`: `!g_tkMsg` → 0. `down = wp==WM_KEYDOWN||wp==WM_SYSKEYDOWN`; ctrl/shift dari `GetAsyncKeyState(...)<0`,
    alt = `(k->flags & LLKHF_ALTDOWN)!=0`. Bila `winDown && down`: `a=W12WinTaskKey(vk,ctrl,shift,alt)`; a≠NONE →
    post (TASKVIEW→`TK_TASKVIEW,0`; DESK_PREV/NEXT→`TK_DESK_GO,-1/+1`; DESK_NEW; DESK_CLOSE; MOVE_PREV/NEXT→`TK_MOVE_WIN,-1/+1`)
    dan kembalikan 2. Lalu `a=W12AltTabKey(&g_atState, vk, down, alt, shift, ctrl)`: STEP_FWD/BACK→`TK_SW_STEP,±1`;
    CANCEL→`TK_SW_CANCEL`; COMMIT→`TK_SW_COMMIT, g_atState.altVk` (ambil altVk **sebelum** memanggil, karena state direset);
    kembalikan `a==W12AT_PASS ? 0 : 1`.
- [ ] **Step 4:** Belum bisa dikompilasi sendiri (di-include oleh `win12shell.cpp`) → lanjut Task 3.

### Task 3: Sambungkan ke `win12shell.cpp`, build

**Files:** Modify `win12shell.cpp` (anchor dalam backtick; nomor baris perkiraan 2026-11-12).

- [ ] **Step 1:** Setelah `#define WM_W12_SHELLKEY` (±:118) tambah deklarasi maju:
  `static void TasksStart(); static void TasksStop(); static void TvToggle(); static void DeskWallLoad();`
  `static void DeskWallMenuAdd(HMENU m); static bool DeskWallCmd(int c);`
- [ ] **Step 2:** Setelah `#include "w12start.inc"` (±:4075): `#include "w12tasks.inc"` lalu `#include "w12overlay.inc"`.
- [ ] **Step 3:** `case IT_TASKVIEW: QuietStart(); SendKeys(VK_LWIN, VK_TAB); break;` (±:2800) →
  `case IT_TASKVIEW: if (g_shellMode) TvToggle(); else { QuietStart(); SendKeys(VK_LWIN, VK_TAB); } break;`
- [ ] **Step 4:** `static void DeskMenu` (±:3475): sebelum item "Personalisasi" panggil `DeskWallMenuAdd(m);` +
  separator; setelah `TrackMenu` dan `DestroyMenu`: `if (DeskWallCmd(c)) return;`.
  `DeskProc`: `WM_SETTINGCHANGE` dengan `SPI_SETDESKWALLPAPER` dan `WM_DISPLAYCHANGE` juga memanggil `DeskWallLoad()`.
- [ ] **Step 5:** `ShellModeStart` (±:3508): `CreateWindowExW(WS_EX_TOOLWINDOW, L"Progman", ...)` →
  `WS_EX_TOOLWINDOW | WS_EX_LAYERED`; setelah `ShellWorkArea(true);` panggil `TasksStart();` lalu tulis ke log
  bila `GetShellWindow() != g_desk` (pakai fungsi log yang sudah ada; grep `boot.log` atau `LogLine`). `ShellModeStop`:
  `TasksStop();` sebagai baris pertama.
- [ ] **Step 6:** `KbHookProc` (±:4343): tepat setelah `const bool down = wp == WM_KEYDOWN || wp == WM_SYSKEYDOWN;` tambah
  `if (g_shellMode) { const int r = TasksKey(k, wp, g_winDown); if (r == 2) { g_winCombo = true; g_winSearch = false; } if (r) return 1; }`.
  `KbHookStart` (±:4432): kondisi `g_winKey && !g_kbThread` → `(g_winKey || g_shellMode) && !g_kbThread`; pastikan
  `g_shellMode` sudah di-set sebelum `KbHookStart();` dipanggil (grep `KbHookStart();` dan `g_shellMode = true`).
- [ ] **Step 7:** Build TEMP (perintah di `00-index.md`) → 0 peringatan. Tes → lulus. Bila ada simbol tak dikenal,
  cek nama di Interfaces/`00-index.md`, jangan membuat fungsi pengganti dengan nama baru.

### Task 4: `win12boot.c` memulihkan jendela tersembunyi

**Files:** Modify `win12boot.c` (anchor `StartExplorer`).

- [ ] **Step 1:** `#include "w12vdfile.h"`; tambah `static void RestoreHiddenWindows(void)`: baca
  `<folder exe>\vdesk-hidden.txt` (maks 16 KB), loop `W12VdParseNext`, untuk tiap entri: `IsWindow` + pid cocok
  (`GetWindowThreadProcessId`) + `!IsWindowVisible` → `ShowWindowAsync(h, SW_SHOWNA)`; lalu `DeleteFileW`.
- [ ] **Step 2:** Panggil di awal `StartExplorer` dan sebelum `win12boot` keluar karena shell selesai.
- [ ] **Step 3:** Build TEMP → `win12boot.exe` 0 peringatan; `tests\startup_autostart_test.ps1` tetap lulus.

### Task 5: Laporan + uji oleh pengguna

- [ ] **Step 1:** Laporkan: berkas diubah, ukuran exe, hasil tes, jalur cadangan. Status semua fitur: **belum diuji
  di mode shell**. Jangan deploy.
- [ ] **Step 2:** Serahkan daftar uji ini ke pengguna (dijalankan pengguna setelah deploy + masuk mode shell):
  1. Wallpaper tampil sesuai gaya Pengaturan; klik kanan desktop → "Ganti wallpaper…" dan "Gaya" bekerja.
  2. Alt+Tab ketuk cepat bergantian 2 jendela tanpa kilatan; Alt+Tab ditahan → kartu + thumbnail hidup;
     Alt+Shift+Tab mundur; Esc batal; tidak ada bilah menu aplikasi yang aktif setelah Alt dilepas.
  3. Tombol Task View / Win+Tab membuka Task View; klik kartu = aktifkan; klik tengah/X = tutup; klik kanan →
     "Pindahkan ke"; "Desktop baru"; Esc menutup.
  4. Win+Ctrl+←/→ (HUD "Desktop N"), Win+Ctrl+D, Win+Ctrl+F4, Win+Ctrl+Shift+→ (jendela ikut pindah).
  5. Buka jendela di Desktop 2, lalu `win12shell.exe --exit` → jendela itu muncul lagi.
  6. RAM: `Get-Process win12shell | Select PrivateMemorySize64,HandleCount` sebelum dan 5 s setelah menutup
     Task View — selisih ≤ 2 MB dan handle kembali ke ±10 dari semula.
