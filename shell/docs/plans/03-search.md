# Fase 3 — Pencarian File & Lainnya di Start (kedua mode)

> Agen: `executing-plans`. Baca `00-index.md` (Global Constraints). Fase ini berlaku di mode biasa **dan** shell.

**Goal:** Mengetik di Start menemukan file/folder pengguna dalam < 50 ms tanpa layanan Windows Search, plus
kalkulator, perintah `>`, file terbaru, dan baris "Cari di web" — tanpa menaikkan RAM privat lebih dari ±3 MB.

**Fakta mesin (2026-11-11):** layanan `WSearch` **Stopped/Disabled**, kueri `Search.CollatorDSO` gagal 0x80041820 →
`search-ms:` tidak berguna. Desktop/Documents/Downloads/Pictures/Music/Videos/OneDrive = ±61.350 entri, enumerasi
`FindFirstFileExW` 4,1 s. Wallpaper di `OneDrive\Gambar` → folder pengguna kemungkinan dialihkan ke OneDrive.

**Desain yang sudah diputuskan:**
- Indeks sendiri `%LOCALAPPDATA%\Win12Shell\files.idx` (format di Task 1), **di-map read-only** (halaman dibagi/standby,
  bukan memori privat). Hanya nama + induk + waktu ubah; isi file tidak pernah dibaca; file awan OneDrive tidak diunduh
  (`FindFirstFileExW` tidak membuka file).
- Pembangun: thread `THREAD_MODE_BACKGROUND_BEGIN`, memakai heap sendiri (`HeapCreate` → `HeapDestroy` setelah selesai,
  agar RAM benar-benar kembali), menulis `files.idx.new`. BFS (dangkal dulu), kedalaman ≤ 16, ≤ 500.000 entri, prefiks
  `\\?\` bila jalur ≥ 240 karakter.
- Pembaruan: `ReadDirectoryChangesW` (overlapped, subtree, nama file/folder) per akar; perubahan → bangun ulang setelah
  30 s tenang (maks tertunda 5 menit). Saat mulai: buka indeks lama segera; bangun ulang 60 s kemudian bila umurnya
  > 10 menit. Thread pencari adalah satu-satunya pembaca peta dan yang menukar `.new` → `.idx` (tanpa balapan).
- Peringkat: `W12SearchScore` (0–1000) + bonus jenis/umur; aplikasi menang bila skornya sama. Maks 8 hit file
  (20 dalam mode `file:`). Baris terakhir Start = "Cari di web" (menggantikan `search-ms`).
- Menu klik kanan hit file = menu konteks native yang sudah ada untuk aplikasi (pakai jalur file sebagai parsing name),
  lalu `CoFreeUnusedLibraries()` + `TrimSoon()`.

---

### Task 1: Inti indeks `w12files.h/.cpp` + tes

**Files:** Create `w12files.h`, `w12files.cpp`, `tests\w12files_test.cpp`; Modify `w12search.h/.cpp` (ekspor lowercase),
`tests\run-tests.ps1` (`Build-And-Run 'w12files_test' @((Join-Path $PSScriptRoot 'w12files_test.cpp'), (Join-Path $repo 'w12files.cpp'), (Join-Path $repo 'w12search.cpp')) @('-luser32')`).

**Interfaces (Produces):**
```cpp
// w12search.h — rutin yang SAMA dengan yang dipakai W12SearchBuildFields; perilaku fungsi lama tidak berubah
void W12SearchLowerInto(const wchar_t *src, wchar_t *dst, int n);   // dst minimal n+1
// w12files.h
#pragma pack(push, 4)
struct W12FxHeader { uint32_t magic, version, count, chars; uint64_t built; uint32_t roots, reserved; }; // magic 0x31584657 ('WFX1'), version 1; 32 B
struct W12FxEntry { uint32_t parent, name, lower; uint16_t nameLen, flags; uint64_t mtime; };          // 24 B; parent 0xFFFFFFFF = akar
#pragma pack(pop)
enum { W12FX_DIR = 1, W12FX_ROOT = 2, W12FX_RECENT = 4 };
// Berkas: header, entries[count], wchar_t pool[chars]. Akar: name = jalur penuh. Entri Recent: anak akar Recent,
// name = nama .lnk tanpa ".lnk" (lower juga), dibuka dengan menjalankan .lnk-nya.
struct W12FxBuildStats { unsigned dirs, files, skipped; bool truncated; };
bool W12FxBuild(const wchar_t *const *roots, int nroots, const wchar_t *recentDir, const wchar_t *outPath,
                volatile long *cancel, W12FxBuildStats *st);
struct W12FxView { void *file, *map; const W12FxHeader *h; const W12FxEntry *e; const wchar_t *pool; };
bool W12FxOpen(const wchar_t *path, W12FxView *v);   // FILE_SHARE_READ|FILE_SHARE_DELETE; validasi magic/version/ukuran
void W12FxClose(W12FxView *v);
int  W12FxPath(const W12FxView *v, uint32_t idx, wchar_t *out, int cap);    // panjang; 0 bila tidak muat/rantai > 64
int  W12FxSearch(const W12FxView *v, const W12SearchQuery *q, uint64_t now, W12SearchHit *out, int cap);
     // terurut; kind = flags entri, ref = indeks entri, score = max(1, skor + W12FxRankBonus), order = indeks; akar dilewati
int  W12FxRankBonus(uint64_t mtime, uint64_t now, unsigned flags);
     // dasar: RECENT -60, DIR -100, file -120; umur (now-mtime, FILETIME, negatif = 0): ≤1 hari +40, ≤7 hari +25, ≤30 hari +10
bool W12FileSkipEntry(const wchar_t *name, unsigned attrs, unsigned reparseTag, bool isDir);
int  W12FxDedupeRoots(const wchar_t **roots, int n);  // buang akar sama/tersarang (tanpa beda huruf, batas '\'), urutan tetap
void W12FxShortParent(const wchar_t *fullPath, const wchar_t *profile, wchar_t *out, int cap);
```
`W12FileSkipEntry` = true bila: `.`/`..`; atribut HIDDEN (0x2) atau SYSTEM (0x4); folder dengan REPARSE_POINT (0x400)
dan tag name-surrogate (`tag & 0x20000000`, junction/symlink); nama folder (tanpa beda huruf) `node_modules`, `.git`,
`.svn`, `.hg`, `__pycache__`, `.venv`, `$RECYCLE.BIN`; file berawalan `~$` atau berakhiran `.tmp`.
File awan (`0x400` + tag `0x9000xxxA`, bukan name-surrogate) **tidak** dilewati.

- [ ] **Step 1: Tulis tes** (`%TEMP%\w12fx_test\` dibuat ulang tiap jalan, dihapus di akhir):
  pohon `Docs\Laporan Akhir.docx`, `Docs\Proyek\anggaran.xlsx`, `Docs\node_modules\x.js`, `Docs\.git\config`,
  `Docs\rahasia.txt` (atribut HIDDEN), `Docs\Ünïcode ä.txt`, `Docs\~$kunci.docx`, dan 9 folder bertingkat masing-masing
  30 karakter berisi `dalam.txt` (buat dengan prefiks `\\?\`). Lalu:
```cpp
CHECK(W12FxBuild(roots, 1, nullptr, idx, &cancel, &st) && !st.truncated);
CHECK(W12FxOpen(idx, &v));
CHECK(Top(v, L"laporan") == L"Laporan Akhir.docx");           // Top = nama hit pertama
CHECK(PathOf(v, L"laporan") == root + L"\\Docs\\Laporan Akhir.docx");
CHECK(Count(v, L"x.js") == 0 && Count(v, L"config") == 0 && Count(v, L"rahasia") == 0 && Count(v, L"kunci") == 0);
CHECK(Count(v, L"\u00e4") == 1 && Count(v, L"anggaran") == 1);
CHECK(Count(v, L"dalam") == 1 && PathOf(v, L"dalam").size() > 260);
CHECK(W12FileSkipEntry(L"j", 0x410, 0xA0000003, true) && !W12FileSkipEntry(L"c.pdf", 0x400400, 0x9000001A, false));
CHECK(W12FileSkipEntry(L".", 0x10, 0, true) && W12FileSkipEntry(L"NODE_MODULES", 0x10, 0, true));
const uint64_t H = 36000000000ull, D = 864000000000ull, now = 1000 * D;
CHECK(W12FxRankBonus(now - H, now, 0) == -80 && W12FxRankBonus(now - 10 * D, now, W12FX_DIR) == -90);
CHECK(W12FxRankBonus(now - 2 * D, now, W12FX_RECENT) == -35 && W12FxRankBonus(now + D, now, 0) == -80);
CHECK(W12FxRankBonus(now - 40 * D, now, 0) == -120);
const wchar_t *r[4] = { L"C:\\U\\a\\OneDrive", L"C:\\U\\a\\OneDrive\\Dokumen", L"C:\\U\\a\\Desktop", L"c:\\u\\a\\desktop\\" };
CHECK(W12FxDedupeRoots(r, 4) == 2 && !wcscmp(r[0], L"C:\\U\\a\\OneDrive") && !wcscmp(r[1], L"C:\\U\\a\\Desktop"));
const wchar_t *r2[2] = { L"C:\\U\\a\\One", L"C:\\U\\a\\OneDrive" }; CHECK(W12FxDedupeRoots(r2, 2) == 2);
wchar_t sp[260];
W12FxShortParent(L"C:\\Users\\u\\Documents\\Proyek\\a.xlsx", L"C:\\Users\\u", sp, 260); CHECK(!wcscmp(sp, L"Documents\\Proyek"));
W12FxShortParent(L"E:\\Data\\b.txt", L"C:\\Users\\u", sp, 260); CHECK(!wcscmp(sp, L"E:\\Data"));
// berkas rusak: header dipotong → W12FxOpen false, view null
```
- [ ] **Step 2:** Tes → gagal. **Step 3:** Implementasi (tanpa STL; buffer tumbuh dari heap `HeapCreate`).
- [ ] **Step 4:** Tes → `w12files tests passed`; tes lama tetap lulus.

### Task 2: Alat kueri `w12query.h/.cpp` + tes

**Files:** Create `w12query.h`, `w12query.cpp`, `tests\w12query_test.cpp`; Modify `tests\run-tests.ps1`.

**Interfaces (Produces):**
```cpp
enum { W12Q_NORMAL = 0, W12Q_CALC, W12Q_CMD, W12Q_WEB, W12Q_FILES };
int  W12QueryClassify(const wchar_t *q, const wchar_t **rest); // '='→CALC, '>'→CMD, '?'→WEB, "file:" (tanpa beda huruf)→FILES; rest = sisa tanpa spasi depan
bool W12CalcLooksLike(const wchar_t *q);   // ada digit + operator, hanya karakter kalkulator, 'x' hanya di antara angka
bool W12CalcEval(const wchar_t *expr, double *out); // + - * / ^ ( ), unary -, × ÷ ':' (bagi) 'x' (kali), koma/titik desimal, sqrt( ), pi; ^ asosiatif kanan, lebih kuat dari unary -
void W12CalcFormat(double v, wchar_t *out, int cap); // "%.12g", titik desimal jadi koma
int  W12UrlEncode(const wchar_t *s, char *out, int cap); // UTF-8; A-Za-z0-9-_.~ tetap, spasi '+', lain %XX huruf besar; -1 bila tidak muat
```
- [ ] **Step 1: Tes** (`Eq(a,b)` = |a-b| < 1e-9):
```cpp
double r; wchar_t s[64]; char u[64]; const wchar_t *rest;
CHECK(W12CalcEval(L"2+3*4", &r) && Eq(r, 14));   CHECK(W12CalcEval(L"(2+3)*4", &r) && Eq(r, 20));
CHECK(W12CalcEval(L"2^3^2", &r) && Eq(r, 512));  CHECK(W12CalcEval(L"-2^2", &r) && Eq(r, -4));
CHECK(W12CalcEval(L"2,5*2", &r) && Eq(r, 5));    CHECK(W12CalcEval(L"6 x 7", &r) && Eq(r, 42));
CHECK(W12CalcEval(L"8:2", &r) && Eq(r, 4));      CHECK(W12CalcEval(L"sqrt(16)+1", &r) && Eq(r, 5));
CHECK(W12CalcEval(L"10\u00f74", &r) && Eq(r, 2.5));
CHECK(!W12CalcEval(L"1/0", &r) && !W12CalcEval(L"2+", &r) && !W12CalcEval(L"abc", &r));
W12CalcFormat(2.5, s, 64); CHECK(!wcscmp(s, L"2,5"));  W12CalcFormat(0.1 + 0.2, s, 64); CHECK(!wcscmp(s, L"0,3"));
W12CalcFormat(1e21, s, 64); CHECK(!wcscmp(s, L"1e+21"));
CHECK(!W12CalcLooksLike(L"12") && W12CalcLooksLike(L"12+3") && !W12CalcLooksLike(L"kalkulator") && !W12CalcLooksLike(L"x+1"));
CHECK(W12QueryClassify(L"=1+1", &rest) == W12Q_CALC && !wcscmp(rest, L"1+1"));
CHECK(W12QueryClassify(L"> cmd /k", &rest) == W12Q_CMD && !wcscmp(rest, L"cmd /k"));
CHECK(W12QueryClassify(L"FILE:laporan", &rest) == W12Q_FILES && !wcscmp(rest, L"laporan"));
CHECK(W12QueryClassify(L"?cuaca", &rest) == W12Q_WEB && W12QueryClassify(L"laporan", &rest) == W12Q_NORMAL);
CHECK(W12UrlEncode(L"kucing lucu", u, 64) > 0 && !strcmp(u, "kucing+lucu"));
CHECK(W12UrlEncode(L"a&b", u, 64) > 0 && !strcmp(u, "a%26b"));
CHECK(W12UrlEncode(L"\u00e4", u, 64) > 0 && !strcmp(u, "%C3%A4"));  CHECK(W12UrlEncode(L"abcdef", u, 4) == -1);
```
- [ ] **Step 2–4:** gagal → implementasi (parser rekursif menurun) → `w12query tests passed`.

### Task 3: Thread indeks & pencari `w12filesearch.inc`

**Files:** Create `w12filesearch.inc`; Modify `win12shell.cpp` (`#include "w12filesearch.inc"` **sebelum**
`#include "w12start.inc"`; handler pesan di prosedur jendela utama — tiru handler `WM_W12_APPIDX`), `build.ps1`
(tambah `w12files.cpp` dan `w12query.cpp` ke daftar sumber, tiru cara `w12search.cpp` dimasukkan).

**Interfaces (Produces):**
```cpp
#define WM_W12_FXHITS (WM_APP + 23)          // wp = generasi, lp = FsResult* (pemilik baru: UI, free())
enum { FS_MAXHITS = 20, FS_PATH = 1024 };
struct FsResult { int gen, n; W12SearchHit hit[FS_MAXHITS]; unsigned flags[FS_MAXHITS];
                  wchar_t name[FS_MAXHITS][128], sub[FS_MAXHITS][160], path[FS_MAXHITS][FS_PATH]; };
static FsResult *g_fsRes;                    // hasil terakhir (milik UI)
static int g_fsGen;                          // generasi kueri terakhir yang dikirim UI
static void FsStart();                       // idempoten; di kedua mode, dipanggil 60 s setelah mulai + saat ketikan pertama
static void FsStop();                        // saat keluar: event quit, tunggu ≤ 2 s per thread
static void FsQuery(const wchar_t *q, int cap); // ++g_fsGen; q kosong = batalkan; cap 8 atau 20
static bool FsIndexing();                    // true bila belum ada indeks yang terbuka
static Icon *FsIcon(const wchar_t *path, unsigned flags, int px); // cache 32 ekstensi + folder; SHGFI_SYSICONINDEX|SHGFI_USEFILEATTRIBUTES, SHIL_LARGE/EXTRALARGE ≥ px, IconFromHICON
```
- [ ] **Step 1:** Akar: `SHGetKnownFolderPath` Desktop, Documents, Downloads, Pictures, Music, Videos + `%OneDrive%`
  → `W12FxDedupeRoots`; Recent = `%APPDATA%\Microsoft\Windows\Recent` (datar, hanya `*.lnk`). Profil untuk
  `W12FxShortParent` = `%USERPROFILE%`.
- [ ] **Step 2:** Thread pembangun: `THREAD_MODE_BACKGROUND_BEGIN`; jadwal sesuai Desain; setelah
  `W12FxBuild(... ".new")` sukses → set `g_fsSwap = 1` (`InterlockedExchange`) + `SetEvent(queryEvent)`. Watcher RDCW
  dipasang ulang setelah tiap notifikasi; buffer 4 KB per akar (overflow = tetap "berubah").
- [ ] **Step 3:** Thread pencari: tunggu `{quitEvent, queryEvent}`; bila `g_fsSwap`: `W12FxClose` → `MoveFileExW(.new,
  .idx, MOVEFILE_REPLACE_EXISTING)` → `W12FxOpen`. Ambil kueri terbaru (CRITICAL_SECTION), `W12SearchMakeQuery`,
  `W12FxSearch(..., cap)`, isi `FsResult` (jalur > `FS_PATH` dilewati; hit RECENT bernama sama dengan hit file lain →
  buang RECENT, +60 ke hit file), `PostMessageW(g_msg, WM_W12_FXHITS, gen, res)`; gagal post → `free`.
  Bila generasi sudah berganti sebelum post → buang hasil.
- [ ] **Step 4:** Handler `WM_W12_FXHITS` (UI): `gen != g_fsGen` → `free` & selesai; selain itu ganti `g_fsRes`,
  batalkan cache kueri Start (`g_stHitsQ[0] = 0`) dan gambar ulang Start seperti handler `WM_W12_APPIDX`.
- [ ] **Step 5:** `FsStart` dipanggil oleh timer sekali-jalan 60 s setelah inisialisasi (tiru `TrimSoon`/`SetTimer`
  dengan ID timer baru `T_FSSTART` di enum `T_*` ±:92) dan oleh `StSearch` saat belum berjalan. `FsStop` di jalur
  keluar (anchor `KillTimer(g_msg, T_WALLPAPER)` ±:4565).

### Task 4: Integrasi ke Start (`w12start.inc`)

**Files:** Modify `w12start.inc` (anchor: `enum { ST_HIT_APP_INDEX`, `static void StSearch()`, `static void StOpenHit`,
`static const wchar_t *StHitName`, `static Icon &StHitIcon`, `static void StHitIconDraw`, `StHitKind(`,
`L"Cari file untuk`, `L"Cari di File Explorer"`, komentar `Windows' native item menu supplies verbs`).

- [ ] **Step 1:** Enum jadi `ST_HIT_APP_INDEX, ST_HIT_APP_LIST, ST_HIT_SETTING, ST_HIT_FILE, ST_HIT_CALC, ST_HIT_CMD`.
  `StHitIcon` saat ini menganggap selain `kind == 1` adalah indeks → tambahkan cabang `ST_HIT_FILE` (`*FsIcon(...)`)
  **sebelum** akses `g_stIdx`; `StHitIconDraw` gambar glyph untuk CALC `0xE8EF`, CMD `0xE756`, baris web `0xE774`.
- [ ] **Step 2:** `StSearch`: `W12QueryClassify(g_stQuery, &rest)`. CALC (atau NORMAL + `W12CalcLooksLike`) → bila
  `W12CalcEval` ok, simpan teks `"= <hasil>"` di `g_stCalc[64]` dan `StAddHit(ST_HIT_CALC, 0, 1100, -1, 0, -1)`.
  CMD → hanya `StAddHit(ST_HIT_CMD, 0, 1100, -1, 0, -1)` (teks dari `rest`). FILES → lewati aplikasi/pengaturan,
  `FsQuery(rest, 20)`. NORMAL → seperti sekarang + `FsQuery(rest, 8)`. Hit file: dari `g_fsRes` bila
  `g_fsRes->gen == g_fsGen`, `StAddHit(ST_HIT_FILE, i, hit.score, hit.mpos, hit.mlen, 100000 + i)`. `FsQuery` hanya
  dipanggil bila teks kueri berubah (sudah dijaga oleh pemeriksaan `g_stHitsQ` di awal fungsi).
- [ ] **Step 3:** `StHitName`: FILE → `g_fsRes->name[ref]`; CALC → `g_stCalc`; CMD → `"Jalankan: <rest>"` (buffer statis).
  `StHitKind`: FILE → `"Folder · <sub>"`/`"File · <sub>"`/`"Terbaru · <sub>"`; CALC → `"Kalkulator · Enter menyalin"`;
  CMD → `"Perintah · Ctrl+Shift+Enter sebagai admin"`. Bila `FsIndexing()` dan tak ada hit file → sub baris web
  `"Mengindeks file…"`.
- [ ] **Step 4:** `StOpenHit`: FILE → `ShellExecuteW(nullptr, L"open", path, ...)`; CALC → salin hasil (tanpa `"= "`) ke
  papan klip (`CF_UNICODETEXT`) lalu tutup Start; CMD → token pertama (boleh berkutip) = file, sisanya argumen,
  verb `L"runas"` bila Ctrl+Shift ditahan. Baris terakhir (`k == g_stNHits`) → web: URL
  `GetPrivateProfileStringW(L"search", L"web", L"https://www.google.com/search?q=", ..., g_ini)` + `W12UrlEncode(rest)`
  → `PanUri`. Hapus `search-ms`. Label: `L"Cari di web: \x201C%ls\x201D"`, `L"Cari di File Explorer"` → `L"Buka di browser"`;
  perbarui komentar baris 13.
- [ ] **Step 5:** Klik kanan hit FILE → fungsi menu konteks native yang ada (parsing name = jalur penuh), setelahnya
  `CoFreeUnusedLibraries(); TrimSoon();`.
- [ ] **Step 6:** Build TEMP → 0 peringatan; semua tes lulus.

### Task 5: Ukur + laporan

- [ ] **Step 1:** Ukur dengan program sekali-pakai `%TEMP%\fxbench.exe` (sumber di `%TEMP%`, bukan di proyek):
  bangun indeks dari akar nyata (Step 1 Task 3), cetak waktu bangun, ukuran berkas, jumlah entri, dan rata-rata waktu
  `W12FxSearch` untuk kueri `"a"`, `"lap"`, `"laporan akhir"` (100 ulangan). Target: bangun ≤ 10 s, cari ≤ 30 ms.
  Laporkan angka apa adanya (tanpa nama file pengguna).
- [ ] **Step 2:** Laporkan; daftar uji pengguna: ketik nama file di Start → muncul ≤ 1 detik setelah indeks siap;
  file baru di Downloads muncul ≤ ±40 s; `=12*3`, `12*3`, `>notepad`, Ctrl+Shift+Enter `>cmd`; klik kanan file →
  menu Windows; baris web membuka browser; RAM privat `win12shell` naik ≤ 3 MB setelah 20 pencarian.
