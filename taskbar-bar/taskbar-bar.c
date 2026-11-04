// taskbar-bar.c - shell custom taskbar, Win32 native murni (tanpa .NET, RAM kecil).
//   1) top bar : AppBar, mereservasi area atas layar (CPU, RAM, tanggal, jam)
//   2) dock    : jendela membulat di bawah, ikon dari dock.txt (klik untuk membuka)
//   3) widget  : panel kanan: jam, tanggal, CPU/RAM, kalender bulan ini
// Build (gcc bawaan MinGW):
//   gcc -O2 -municode -mwindows -o taskbar-bar.exe taskbar-bar.c -lgdi32 -luser32 -lshell32 -lkernel32
// Berhenti: Stop-Process -Name taskbar-bar   (AppBar dilepas otomatis)

#define WIN32_LEAN_AND_MEAN
#define _WIN32_WINNT 0x0A00
#define WINVER 0x0A00
#include <windows.h>
#include <shellapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define RGBC(r, g, b) ((COLORREF)((r) | ((g) << 8) | ((b) << 16)))
#define C_BAR    RGBC(28, 28, 30)
#define C_DOCK   RGBC(38, 38, 40)
#define C_PANEL  RGBC(30, 30, 32)
#define C_TRACK  RGBC(64, 68, 68)
#define C_ACCENT RGBC(10, 132, 255)
#define C_FG     RGBC(230, 230, 230)
#define C_DIM    RGBC(150, 155, 155)
#define C_WHITE  RGBC(255, 255, 255)

#define DOCK_PAD   10
#define DOCK_ITEM  56
#define DOCK_ICON  32
#define DOCK_H     68
#define MAX_ITEMS  32
#define WM_APPBAR  (WM_APP + 1)
#define TIMER_ID   1

#define FT(f) (((ULONGLONG)(f).dwHighDateTime << 32) | (ULONGLONG)(f).dwLowDateTime)

static HWND hBar, hDock, hPanel;
static HFONT fBig, fMid, fSmall;
static HBRUSH brBar, brDock, brPanel, brTrack, brAccent;
static int dpi = 96, barH, dockW, dockH, panelW, panelH;
static int cpuPct, ramPct;
static int nItems;
static HICON icons[MAX_ITEMS];
static wchar_t paths[MAX_ITEMS][MAX_PATH];
static ULONGLONG pIdle, pTotal;
static BOOL havePrev;
static wchar_t exeDir[MAX_PATH];

static const wchar_t *DAY_LONG[] = { L"Minggu", L"Senin", L"Selasa", L"Rabu", L"Kamis", L"Jumat", L"Sabtu" };
static const wchar_t *DAY_SHORT[] = { L"Min", L"Sen", L"Sel", L"Rab", L"Kam", L"Jum", L"Sab" };
static const wchar_t *MON_LONG[] = { L"Januari", L"Februari", L"Maret", L"April", L"Mei", L"Juni", L"Juli", L"Agustus", L"September", L"Oktober", L"November", L"Desember" };
static const wchar_t *MON_SHORT[] = { L"Jan", L"Feb", L"Mar", L"Apr", L"Mei", L"Jun", L"Jul", L"Agu", L"Sep", L"Okt", L"Nov", L"Des" };

static int S(int px) { return MulDiv(px, dpi, 96); }
static RECT R(int x, int y, int w, int h) { RECT r; r.left = x; r.top = y; r.right = x + w; r.bottom = y + h; return r; }

static void Refresh(void)
{
    FILETIME idle, kernel, user;
    if (GetSystemTimes(&idle, &kernel, &user)) {
        ULONGLONG i = FT(idle), t = FT(kernel) + FT(user); // kernel sudah mencakup idle
        if (havePrev && t > pTotal) {
            double dt = (double)(t - pTotal), di = (double)(i - pIdle);
            int v = (int)(100.0 * (1.0 - di / dt) + 0.5);
            cpuPct = v < 0 ? 0 : (v > 100 ? 100 : v);
        }
        pIdle = i; pTotal = t; havePrev = TRUE;
    }
    MEMORYSTATUSEX m;
    m.dwLength = sizeof(m);
    if (GlobalMemoryStatusEx(&m)) ramPct = (int)m.dwMemoryLoad;
}

static void Text(HDC dc, const wchar_t *s, HFONT f, COLORREF c, RECT rc, UINT flags)
{
    HGDIOBJ old = SelectObject(dc, f);
    SetTextColor(dc, c);
    SetBkMode(dc, TRANSPARENT);
    DrawTextW(dc, s, -1, &rc, flags | DT_SINGLELINE | DT_NOPREFIX);
    SelectObject(dc, old);
}

// ---------- top bar ----------
static void RegisterBar(HWND h)
{
    APPBARDATA d;
    memset(&d, 0, sizeof(d));
    d.cbSize = sizeof(d);
    d.hWnd = h;
    d.uCallbackMessage = WM_APPBAR;
    SHAppBarMessage(ABM_NEW, &d);
    d.uEdge = ABE_TOP;
    d.rc = R(0, 0, GetSystemMetrics(SM_CXSCREEN), barH);
    SHAppBarMessage(ABM_QUERYPOS, &d);
    d.rc.bottom = d.rc.top + barH;
    SHAppBarMessage(ABM_SETPOS, &d);
    MoveWindow(h, d.rc.left, d.rc.top, d.rc.right - d.rc.left, barH, TRUE);
}

static void PaintBar(HWND h)
{
    PAINTSTRUCT ps;
    HDC dc = BeginPaint(h, &ps);
    RECT rc;
    GetClientRect(h, &rc);
    FillRect(dc, &rc, brBar);
    SYSTEMTIME st;
    GetLocalTime(&st);
    wchar_t left[64], right[64];
    _snwprintf(left, 64, L"CPU %d%%    RAM %d%%", cpuPct, ramPct);
    _snwprintf(right, 64, L"%ls %d %ls  %02d:%02d", DAY_SHORT[st.wDayOfWeek], st.wDay, MON_SHORT[st.wMonth - 1], st.wHour, st.wMinute);
    int pad = S(12), half = rc.right / 2;
    Text(dc, left, fSmall, C_FG, R(pad, 0, half - pad, rc.bottom), DT_LEFT | DT_VCENTER);
    Text(dc, right, fSmall, C_FG, R(half, 0, rc.right - half - pad, rc.bottom), DT_RIGHT | DT_VCENTER);
    EndPaint(h, &ps);
}

// ---------- dock ----------
static const char DEFAULT_CFG[] =
    "# Satu path aplikasi per baris. Baris diawali # diabaikan. Setelah diubah, jalankan ulang taskbar-bar.\r\n"
    "C:\\Windows\\explorer.exe\r\n"
    "C:\\Windows\\System32\\notepad.exe\r\n"
    "C:\\Windows\\System32\\calc.exe\r\n"
    "C:\\Windows\\System32\\mspaint.exe\r\n";

static void LoadDock(void)
{
    wchar_t cfg[MAX_PATH];
    _snwprintf(cfg, MAX_PATH, L"%ls\\dock.txt", exeDir);
    char *text = NULL;
    HANDLE f = CreateFileW(cfg, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (f != INVALID_HANDLE_VALUE) {
        DWORD size = GetFileSize(f, NULL);
        if (size > 0 && size < 65536) {
            text = (char *)malloc(size + 1);
            DWORD rd = 0;
            if (text && ReadFile(f, text, size, &rd, NULL)) text[rd] = 0;
            else { free(text); text = NULL; }
        }
        CloseHandle(f);
    } else {
        f = CreateFileW(cfg, GENERIC_WRITE, 0, NULL, CREATE_NEW, 0, NULL);
        if (f != INVALID_HANDLE_VALUE) {
            DWORD wr = 0;
            WriteFile(f, DEFAULT_CFG, (DWORD)(sizeof(DEFAULT_CFG) - 1), &wr, NULL);
            CloseHandle(f);
        }
        text = _strdup(DEFAULT_CFG);
    }
    if (!text) return;

    char *p = text;
    while (*p && nItems < MAX_ITEMS) {
        char *eol = strchr(p, '\n');
        if (eol) *eol = 0;
        char *s = p;
        while (*s == ' ' || *s == '\t' || *s == '\r') s++;
        char *e = s + strlen(s);
        while (e > s && (e[-1] == ' ' || e[-1] == '\t' || e[-1] == '\r')) e--;
        *e = 0;
        if (*s && *s != '#') {
            MultiByteToWideChar(CP_UTF8, 0, s, -1, paths[nItems], MAX_PATH);
            nItems++;
        }
        if (!eol) break;
        p = eol + 1;
    }
    free(text);

    for (int i = 0; i < nItems; i++) {
        HICON large = NULL, small = NULL;
        ExtractIconExW(paths[i], 0, &large, &small, 1); // ringan: tanpa inisialisasi Shell COM
        icons[i] = large;
        if (small) DestroyIcon(small);
    }
}

static void PaintDock(HWND h)
{
    PAINTSTRUCT ps;
    HDC dc = BeginPaint(h, &ps);
    RECT rc;
    GetClientRect(h, &rc);
    FillRect(dc, &rc, brDock);
    int pad = S(DOCK_PAD), item = S(DOCK_ITEM), ic = S(DOCK_ICON);
    for (int i = 0; i < nItems; i++) {
        if (!icons[i]) continue;
        DrawIconEx(dc, pad + i * item + (item - ic) / 2, (dockH - ic) / 2, icons[i], ic, ic, 0, NULL, DI_NORMAL);
    }
    EndPaint(h, &ps);
}

static void DockClick(int x)
{
    int pad = S(DOCK_PAD), item = S(DOCK_ITEM);
    if (x < pad) return;
    int i = (x - pad) / item;
    if (i < nItems) ShellExecuteW(NULL, L"open", paths[i], NULL, NULL, SW_SHOWNORMAL);
}

// ---------- widget panel (kanan) ----------
static void Gauge(HDC dc, const wchar_t *label, int pct, int x, int y, int w)
{
    wchar_t v[16];
    _snwprintf(v, 16, L"%d%%", pct);
    Text(dc, label, fSmall, C_DIM, R(x, y, w, S(16)), DT_LEFT | DT_VCENTER);
    Text(dc, v, fSmall, C_FG, R(x, y, w, S(16)), DT_RIGHT | DT_VCENTER);
    RECT track = R(x, y + S(18), w, S(6));
    FillRect(dc, &track, brTrack);
    RECT fill = R(x, y + S(18), w * pct / 100, S(6));
    FillRect(dc, &fill, brAccent);
}

static int DaysInMonth(int y, int m)
{
    static const int d[] = { 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31 };
    if (m == 2 && ((y % 4 == 0 && y % 100 != 0) || y % 400 == 0)) return 29;
    return d[m - 1];
}

static void MonthGrid(HDC dc, const SYSTEMTIME *st, int x, int y, int w)
{
    wchar_t title[64];
    _snwprintf(title, 64, L"%ls %d", MON_LONG[st->wMonth - 1], st->wYear);
    Text(dc, title, fMid, C_FG, R(x, y, w, S(20)), DT_LEFT | DT_VCENTER);
    y += S(26);
    int cw = w / 7, ch = S(20);
    for (int i = 0; i < 7; i++) // kolom pertama = Senin
        Text(dc, DAY_SHORT[(i + 1) % 7], fSmall, C_DIM, R(x + i * cw, y, cw, ch), DT_CENTER | DT_VCENTER);
    y += ch;
    int dow1 = ((st->wDayOfWeek - (st->wDay - 1)) % 7 + 7) % 7; // hari 1 bulan ini (0 = Minggu)
    int off = (dow1 + 6) % 7;                                    // offset dengan Senin = 0
    int days = DaysInMonth(st->wYear, st->wMonth);
    for (int d = 1; d <= days; d++) {
        int idx = off + d - 1, col = idx % 7, row = idx / 7;
        RECT cell = R(x + col * cw, y + row * ch, cw, ch);
        BOOL today = (d == st->wDay);
        if (today) {
            RECT pill = R(cell.left + S(3), cell.top + S(1), cw - S(6), ch - S(2));
            FillRect(dc, &pill, brAccent);
        }
        wchar_t n[4];
        _snwprintf(n, 4, L"%d", d);
        Text(dc, n, fSmall, today ? C_WHITE : C_FG, cell, DT_CENTER | DT_VCENTER);
    }
}

static void PaintPanel(HWND h)
{
    PAINTSTRUCT ps;
    HDC dc = BeginPaint(h, &ps);
    RECT rc;
    GetClientRect(h, &rc);
    FillRect(dc, &rc, brPanel);
    SYSTEMTIME st;
    GetLocalTime(&st);
    int pad = S(18), w = panelW - pad * 2, y = S(12);
    wchar_t tm[16], dt[64];
    _snwprintf(tm, 16, L"%02d:%02d", st.wHour, st.wMinute);
    _snwprintf(dt, 64, L"%ls, %d %ls %d", DAY_LONG[st.wDayOfWeek], st.wDay, MON_LONG[st.wMonth - 1], st.wYear);
    Text(dc, tm, fBig, C_FG, R(pad, y, w, S(52)), DT_LEFT | DT_VCENTER);
    y += S(54);
    Text(dc, dt, fMid, C_DIM, R(pad, y, w, S(20)), DT_LEFT | DT_VCENTER);
    y += S(30);
    Gauge(dc, L"CPU", cpuPct, pad, y, w); y += S(34);
    Gauge(dc, L"RAM", ramPct, pad, y, w); y += S(42);
    MonthGrid(dc, &st, pad, y, w);
    EndPaint(h, &ps);
}

// ---------- plumbing ----------
static LRESULT CALLBACK WndProc(HWND h, UINT msg, WPARAM wp, LPARAM lp)
{
    switch (msg) {
    case WM_PAINT:
        if (h == hBar) PaintBar(h);
        else if (h == hDock) PaintDock(h);
        else PaintPanel(h);
        return 0;
    case WM_TIMER:
        Refresh();
        InvalidateRect(hBar, NULL, FALSE);
        InvalidateRect(hPanel, NULL, FALSE);
        return 0;
    case WM_LBUTTONUP:
        if (h == hDock) DockClick((int)(short)LOWORD(lp));
        return 0;
    case WM_DESTROY:
        if (h == hBar) {
            APPBARDATA d;
            memset(&d, 0, sizeof(d));
            d.cbSize = sizeof(d);
            d.hWnd = h;
            SHAppBarMessage(ABM_REMOVE, &d);
            PostQuitMessage(0);
        }
        return 0;
    }
    return DefWindowProcW(h, msg, wp, lp);
}

static void RegClass(LPCWSTR name)
{
    WNDCLASSEXW wc;
    memset(&wc, 0, sizeof(wc));
    wc.cbSize = sizeof(wc);
    wc.lpfnWndProc = WndProc;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.hCursor = LoadCursorW(NULL, IDC_ARROW);
    wc.lpszClassName = name;
    RegisterClassExW(&wc);
}

static HWND MakeWin(LPCWSTR cls, int x, int y, int w, int h)
{
    return CreateWindowExW(WS_EX_TOOLWINDOW, cls, L"", WS_POPUP | WS_VISIBLE, x, y, w, h,
                           NULL, NULL, GetModuleHandleW(NULL), NULL);
}

int WINAPI wWinMain(HINSTANCE hi, HINSTANCE hp, PWSTR cmd, int show)
{
    (void)hi; (void)hp; (void)cmd; (void)show;
    SetProcessDpiAwarenessContext((DPI_AWARENESS_CONTEXT)(LONG_PTR)-4); // PER_MONITOR_AWARE_V2: teks dan ikon tajam
    dpi = (int)GetDpiForSystem();

    GetModuleFileNameW(NULL, exeDir, MAX_PATH);
    wchar_t *slash = wcsrchr(exeDir, L'\\');
    if (slash) *slash = 0;

    fBig = CreateFontW(-S(44), 0, 0, 0, 300, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
    fMid  = CreateFontW(-S(14), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
    fSmall = CreateFontW(-S(12), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
    brBar = CreateSolidBrush(C_BAR);
    brDock = CreateSolidBrush(C_DOCK);
    brPanel = CreateSolidBrush(C_PANEL);
    brTrack = CreateSolidBrush(C_TRACK);
    brAccent = CreateSolidBrush(C_ACCENT);

    LoadDock();
    RegClass(L"MacBar");
    RegClass(L"MacDock");
    RegClass(L"MacPanel");

    int sw = GetSystemMetrics(SM_CXSCREEN);
    barH = S(28);
    hBar = MakeWin(L"MacBar", 0, 0, sw, barH);
    RegisterBar(hBar);

    RECT wa; // work area setelah AppBar mereservasi bar
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &wa, 0);

    dockW = S(DOCK_PAD) * 2 + nItems * S(DOCK_ITEM);
    dockH = S(DOCK_H);
    hDock = MakeWin(L"MacDock", (sw - dockW) / 2, wa.bottom - dockH - S(8), dockW, dockH);
    SetWindowRgn(hDock, CreateRoundRectRgn(0, 0, dockW + 1, dockH + 1, S(22), S(22)), TRUE);

    panelW = S(300);
    panelH = S(350);
    hPanel = MakeWin(L"MacPanel", sw - panelW - S(12), wa.top + S(12), panelW, panelH);
    SetWindowRgn(hPanel, CreateRoundRectRgn(0, 0, panelW + 1, panelH + 1, S(20), S(20)), TRUE);

    Refresh();
    SetTimer(hBar, TIMER_ID, 1000, NULL);

    MSG m;
    while (GetMessageW(&m, NULL, 0, 0) > 0) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    return (int)m.wParam;
}
