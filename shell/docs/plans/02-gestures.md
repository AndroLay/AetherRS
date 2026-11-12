# Fase 2 — Gestur Precision Touchpad (mode shell)

> Agen: `executing-plans`. Baca `00-index.md` (Global Constraints). Butuh fase 1 selesai (`TK_*`, `g_tkMsg`,
> `TasksStart/TasksStop` di `w12overlay.inc`).

**Goal:** Tanpa Explorer, gestur 3/4 jari bekerja seperti bawaan Windows: 3 jari kiri/kanan = Alt+Tab interaktif
(lepas = pilih), 4 jari kiri/kanan = pindah desktop virtual (kiri → desktop berikutnya), 3/4 jari ke atas = Task View,
ke bawah = tutup Task View atau tampilkan desktop.

**Desain yang sudah diputuskan:**
- Raw Input HID: usage page `0x0D` (Digitizer), usage `0x05` (Touch Pad), `RIDEV_INPUTSINK | RIDEV_DEVNOTIFY`, ke
  jendela `HWND_MESSAGE` kelas `Win12Gest` di **thread sendiri** (prioritas normal). Tidak mengganggu kursor/scroll
  Windows (tidak memakai `RIDEV_NOLEGACY`).
- Thread hanya dibuat bila ada perangkat PTP (`GetRawInputDeviceList` + `RIDI_DEVICEINFO` page/usage di atas) dan
  `settings.ini` `[gestures] enabled=1` (bawaan 1). Bila tidak, tidak ada thread.
- Parsing per laporan: contact count (page 0x0D usage 0x54) di link collection miliknya; per link collection jari:
  tip switch 0x42, confidence 0x47 (0 = telapak → abaikan), X `0x01/0x30`, Y `0x01/0x31`, logical min/max dari
  `HidP_GetValueCaps`. Mode hybrid: laporan dengan contact count > 0 memulai bingkai baru; laporan count 0 = lanjutan.
- Keputusan gestur di header murni (`w12gesture_logic.h`), thread hanya `PostMessageW(g_tkMsg, WM_W12_TASK, ...)`.
- Timer angkat 250 ms di jendela gestur (dipasang ulang tiap bingkai berisi ≥ 1 jari) — bukan timer berkala.

---

### Task 1: Logika gestur murni + tes

**Files:** Create `w12gesture_logic.h`, `tests\w12gesture_logic_test.cpp`; Modify `tests\run-tests.ps1`
(`Build-And-Run 'w12gesture_logic_test' @((Join-Path $PSScriptRoot 'w12gesture_logic_test.cpp'))`).

**Interfaces (Produces):**
```cpp
struct W12GestCfg { float startDist, stepDist, vertDist, axisRatio; unsigned liftMs; };
static const W12GestCfg kW12GestDefault = { 0.06f, 0.14f, 0.10f, 1.5f, 250 };   // jarak dalam pecahan lebar/tinggi pad
enum { W12G_NONE = 0, W12G_SW_STEP_FWD, W12G_SW_STEP_BACK, W12G_SW_COMMIT, W12G_DESK_NEXT, W12G_DESK_PREV,
       W12G_UP, W12G_DOWN };
struct W12Gest { int fingers, mode; float x0, y0, lastStepX; };   // mode 0 belum, 1 alih aplikasi, 2 desktop, 3 vertikal
int W12GestFeed(W12Gest *g, const W12GestCfg *c, int fingers, float cx, float cy); // cx,cy = rata-rata 0..1 (y ke bawah)
int W12GestLift(W12Gest *g);                                                     // semua jari diangkat / timeout
struct W12PtpContact { int x, y; bool tip, confident; };
struct W12PtpFrame { int expected, got, fingers; long long sx, sy; };
// 1 = bingkai lengkap (fingers, sx, sy = jumlah koordinat kontak tip&&confident), 0 = tunggu laporan lanjutan
int W12PtpAdd(W12PtpFrame *f, int contactCountField, const W12PtpContact *c, int n);
```
Aturan `W12GestFeed` (satu event per panggilan):
1. `fingers < 3`: bila `g->fingers >= 3` → kembalikan `W12GestLift(g)`; selain itu `NONE`.
2. `fingers >= 3` dan (`g->fingers == 0` atau (`g->mode == 0` dan `fingers != g->fingers`)) → mulai ulang:
   `fingers`, `x0=cx`, `y0=cy`, `mode=0`, `NONE`. Jumlah jari berubah setelah mode ditentukan → diabaikan.
3. mode 0: `dx=cx-x0, dy=cy-y0`. `|dx| >= startDist && |dx| >= axisRatio*|dy|` → 3 jari: mode 1, `lastStepX=cx`,
   `dx>0 ? SW_STEP_FWD : SW_STEP_BACK`; ≥ 4 jari: mode 2, `dx<0 ? DESK_NEXT : DESK_PREV`.
   Selain itu `|dy| >= vertDist && |dy| >= axisRatio*|dx|` → mode 3, `dy<0 ? UP : DOWN`.
4. mode 1: `cx-lastStepX >= stepDist` → `lastStepX += stepDist`, `SW_STEP_FWD`; `<= -stepDist` → `lastStepX -= stepDist`,
   `SW_STEP_BACK`. mode 2/3: `NONE` (sekali per gestur).
`W12GestLift`: hasil `mode==1 ? SW_COMMIT : NONE`, lalu reset semua field ke 0.
`W12PtpAdd`: `contactCountField > 0` → bingkai baru (`expected=field, got=0, fingers=0, sx=sy=0`); tambahkan `n` kontak
(`got += n`; yang `tip && confident` menambah `fingers`, `sx`, `sy`); `expected > 0 && got >= expected` → 1 lalu
`expected=0`. `expected == 0` dan field 0 (laporan yatim) → 0 tanpa perubahan.

- [ ] **Step 1: Tulis tes**, minimal:
```cpp
W12Gest g = {}; const W12GestCfg *c = &kW12GestDefault;
CHECK(W12GestFeed(&g, c, 3, 0.50f, 0.50f) == W12G_NONE);
CHECK(W12GestFeed(&g, c, 3, 0.57f, 0.51f) == W12G_SW_STEP_FWD && g.mode == 1);
CHECK(W12GestFeed(&g, c, 3, 0.70f, 0.51f) == W12G_NONE);
CHECK(W12GestFeed(&g, c, 3, 0.72f, 0.52f) == W12G_SW_STEP_FWD);
CHECK(W12GestFeed(&g, c, 3, 0.56f, 0.52f) == W12G_SW_STEP_BACK);
CHECK(W12GestFeed(&g, c, 0, 0, 0) == W12G_SW_COMMIT && g.mode == 0 && g.fingers == 0);
W12Gest d = {};
W12GestFeed(&d, c, 4, 0.5f, 0.5f);
CHECK(W12GestFeed(&d, c, 4, 0.40f, 0.5f) == W12G_DESK_NEXT);
CHECK(W12GestFeed(&d, c, 4, 0.20f, 0.5f) == W12G_NONE);          // sekali per gestur
CHECK(W12GestLift(&d) == W12G_NONE);
W12Gest v = {};
W12GestFeed(&v, c, 3, 0.5f, 0.5f);
CHECK(W12GestFeed(&v, c, 3, 0.52f, 0.38f) == W12G_UP);
W12Gest diag = {};
W12GestFeed(&diag, c, 3, 0.5f, 0.5f);
CHECK(W12GestFeed(&diag, c, 3, 0.57f, 0.56f) == W12G_NONE);       // diagonal: belum ada sumbu dominan
W12Gest two = {};
CHECK(W12GestFeed(&two, c, 2, 0.5f, 0.5f) == W12G_NONE && W12GestFeed(&two, c, 2, 0.9f, 0.5f) == W12G_NONE); // scroll 2 jari
W12Gest grow = {};
W12GestFeed(&grow, c, 3, 0.5f, 0.5f);
W12GestFeed(&grow, c, 4, 0.5f, 0.5f);                              // 3→4 sebelum mode: mulai ulang sebagai 4 jari
CHECK(grow.fingers == 4 && W12GestFeed(&grow, c, 4, 0.62f, 0.5f) == W12G_DESK_PREV);
// bingkai hybrid: 4 kontak dalam 2 laporan, satu telapak
W12PtpFrame f = {};
W12PtpContact a[2] = { { 100, 200, true, true }, { 300, 200, true, true } };
W12PtpContact b[2] = { { 500, 200, true, true }, { 700, 900, true, false } };
CHECK(W12PtpAdd(&f, 4, a, 2) == 0);
CHECK(W12PtpAdd(&f, 0, b, 2) == 1 && f.fingers == 3 && f.sx == 900 && f.sy == 600);
CHECK(W12PtpAdd(&f, 0, b, 2) == 0);                                // laporan yatim diabaikan
```
- [ ] **Step 2:** Jalankan tes → gagal (header belum ada). **Step 3:** Tulis `w12gesture_logic.h`.
- [ ] **Step 4:** Jalankan tes → `w12gesture_logic tests passed`.

### Task 2: Thread Raw Input `w12gesture.inc`

**Files:** Create `w12gesture.inc`; Modify `w12tasks.inc` (pindahkan `#include <hidusage.h>`/`<hidpi.h>` ke
`w12gesture.inc`), `w12overlay.inc` (`TasksStart`/`TasksStop`, `TK_SW_STEP`), `win12shell.cpp` (include), `build.ps1` (`-lhid`).

**Interfaces:** Consumes `g_tkMsg`, `WM_W12_TASK`, `TK_SW_STEP`, `TK_SW_COMMIT`, `TK_DESK_GO`, `TK_GEST_UP`,
`TK_GEST_DOWN`, `g_ini` (path settings.ini). Produces `static void GestStart(); static void GestStop();`.

- [ ] **Step 1:** `w12gesture.inc`: `struct GestDev { HANDLE dev; PHIDP_PREPARSED_DATA pp; USHORT ccLink; bool hasCc;
  USHORT link[10]; LONG minX[10], maxX[10], minY[10], maxY[10]; int nLink; };` maks 4 perangkat (`g_gdev[4]`), dibangun
  saat laporan pertama dari `hDevice` itu (`GetRawInputDeviceInfoW(RIDI_PREPARSEDDATA)` → `malloc`; `HidP_GetCaps`;
  `HidP_GetValueCaps(HidP_Input, ...)`: X/Y menentukan link collection jari + logical min/max, usage 0x54 → `ccLink`).
- [ ] **Step 2:** `GestProc`: `WM_INPUT` → `GetRawInputData(RID_INPUT)` ke buffer statis 4 KB (lebih besar: abaikan);
  untuk tiap laporan (`dwCount`, `dwSizeHid`): baca contact count (`HidP_GetUsageValue`, gagal = 0), kumpulkan kontak
  per link (`HidP_GetUsages` page 0x0D untuk 0x42 dan 0x47 — bila perangkat tidak punya 0x47 anggap confident;
  `HidP_GetUsageValue` X/Y), `W12PtpAdd`; bingkai lengkap → `cx=(sx/fingers - minX)/(maxX-minX)` (sama untuk y; bila
  `fingers==0` panggil `W12GestFeed(...,0,0,0)`), `W12GestFeed`, `Post(ev)`; `SetTimer(h, 1, liftMs)` bila
  fingers ≥ 1. `WM_TIMER` → `KillTimer`, `Post(W12GestLift(&g))`. `WM_INPUT_DEVICE_CHANGE` `GIDC_REMOVAL` → bebaskan
  entri perangkat. `Post(ev)`: `SW_STEP_FWD/BACK` → `TK_SW_STEP, +2/-2`; `SW_COMMIT` → `TK_SW_COMMIT, 0`;
  `DESK_NEXT/PREV` → `TK_DESK_GO, +1/-1`; `UP` → `TK_GEST_UP`; `DOWN` → `TK_GEST_DOWN`.
- [ ] **Step 3:** `GestThread`: daftar kelas + jendela `HWND_MESSAGE`, `RegisterRawInputDevices`, loop pesan; saat
  `WM_QUIT`: `RIDEV_REMOVE`, `DestroyWindow`, bebaskan `pp`. `GestStart`: keluar bila `[gestures] enabled=0`
  (`GetPrivateProfileIntW(L"gestures", L"enabled", 1, g_ini)`) atau tidak ada PTP; buat thread. `GestStop`:
  `PostThreadMessageW(tid, WM_QUIT)`, tunggu ≤ 1000 ms, tutup handle.
- [ ] **Step 4:** `w12overlay.inc`: `TK_SW_STEP` → `SwStep(lp > 0 ? 1 : -1, lp == 1 || lp == -1)` (±2 = gestur,
  langsung tampil); `TasksStart` memanggil `GestStart()` di akhir, `TasksStop` memanggil `GestStop()` di awal.
- [ ] **Step 5:** `win12shell.cpp`: `#include "w12gesture.inc"` **sebelum** `#include "w12overlay.inc"`.
  `build.ps1`: tambah `'-lhid'` ke daftar pustaka. Build TEMP → 0 peringatan; tes lulus.

### Task 3: Laporan + uji oleh pengguna

- [ ] Laporkan (belum diuji di perangkat). Daftar uji pengguna di mode shell: 3 jari geser pelan kanan → overlay
  Alt+Tab muncul dan pilihan maju tiap ±14% lebar pad, angkat = pindah; 4 jari kiri/kanan = desktop berikutnya/
  sebelumnya + HUD; 3 jari atas = Task View, bawah = tutup Task View / tampilkan desktop; scroll 2 jari, zoom, dan
  ketuk tidak memicu apa pun; CPU `win12shell` saat diam tetap ±0% (gestur tidak berjalan tanpa sentuhan).
