// win12-dock.c - dock melayang di bawah tengah, gaya "Windows 12 concept". Win32 native murni.
//   Ikon dari dock.txt (satu path per baris, baris diawali # diabaikan).
//   Klik kiri  : buka aplikasi.
//   Klik kanan : tutup dock.
//   Titik di bawah ikon : aplikasi itu sedang berjalan (cek daftar proses tiap 1,5 detik).
// Build:
//   gcc -O2 -Wall -municode -mwindows -o win12-dock.exe win12-dock.c -lgdi32 -luser32 -lshell32 -lkernel32
// Berhenti: klik kanan dock, atau Stop-Process -Name win12-dock

#define WIN32_LEAN_AND_MEAN
#define _WIN32_WINNT 0x0A00
#define WINVER 0x0A00
#include <windows.h>
#include <shellapi.h>
#include <tlhelp32.h>
#include <string.h>
#include <stdlib.h>
#include <wchar.h>

#define RGBC(r,g,b)  ((COLORREF)((r) | ((g) << 8) | ((b) << 16)))
#define C_DOCK       RGBC(28,28,30)
#define C_HOVER      RGBC(72,72,76)
#define C_DOT        RGBC(235,235,235)

#define PAD          8     // jarak tepi kiri/kanan dock (px pada 96 DPI)
#define ITEM         56    // lebar satu slot ikon
#define ICON         32    // ukuran ikon
#define DOCK_H       64    // tinggi dock; sekaligus diameter sudut (bentuk kapsul)
#define MAX_ITEMS    16
#define ALPHA        235   // 0-255, sedikit transparan
#define CHECK_MS     1500
#define TIMER_ID     1
#define MUTEX_NAME   L"Win12DockSingleInstance"

static HWND hDock;
static HDC memDC;
static HBITMAP memBmp;
static HBRUSH brDock, brHover, brDot;
static int dpi = 96, dockW, dockH, nItems, hover = -1;
static BOOL tracking;
static HICON icons[MAX_ITEMS];
static wchar_t paths[MAX_ITEMS][MAX_PATH];
static wchar_t bases[MAX_ITEMS][MAX_PATH];   // nama file saja, untuk cek proses
static BOOL running[MAX_ITEMS];
static wchar_t exeDir[MAX_PATH];

static int S(int px) { return MulDiv(px, dpi, 96); }

// Terima baris dari dock.txt / default; salinan lokal agar aman untuk string literal.
static void AddItem(const char *src)
{
    char buf[1024];
    size_t n = strlen(src);
    if (n >= sizeof(buf)) return;
    memcpy(buf, src, n + 1);

    char *s = buf;
    while (*s == ' ' || *s == '\t' || *s == '\r') s++;
    char *e = s + strlen(s);
    while (e > s && (e[-1] == ' ' || e[-1] == '\t' || e[-1] == '\r')) e--;
    *e = 0;
    if (!*s || *s == '#' || nItems >= MAX_ITEMS) return;

    MultiByteToWideChar(CP_UTF8, 0, s, -1, paths[nItems], MAX_PATH);
    const wchar_t *b = wcsrchr(paths[nItems], L'\\');
    wcscpy(bases[nItems], b ? b + 1 : paths[nItems]);
    nItems++;
}

static void LoadItems(void)
{
    wchar_t cfg[MAX_PATH];
    _snwprintf(cfg, MAX_PATH, L"%ls\\dock.txt", exeDir);
    HANDLE f = CreateFileW(cfg, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (f != INVALID_HANDLE_VALUE) {
        DWORD size = GetFileSize(f, NULL);
        if (size > 0 && size < 65536) {
            char *text = (char *)malloc(size + 1);
            DWORD rd = 0;
            if (text && ReadFile(f, text, size, &rd, NULL)) {
                char *p = text;
                text[rd] = 0;
                if (rd >= 3 && (unsigned char)p[0] == 0xEF && (unsigned char)p[1] == 0xBB && (unsigned char)p[2] == 0xBF)
                    p += 3; // lewati BOM UTF-8
                while (p && *p) {
                    char *eol = strchr(p, '\n');
                    if (eol) *eol = 0;
                    AddItem(p);
                    p = eol ? eol + 1 : NULL;
                }
            }
            free(text);
        }
        CloseHandle(f);
    }
    if (nItems == 0) { // fallback bila dock.txt tidak ada atau kosong
        AddItem("C:\\Windows\\explorer.exe");
        AddItem("C:\\Windows\\System32\\notepad.exe");
        AddItem("C:\\Windows\\System32\\calc.exe");
        AddItem("C:\\Windows\\System32\\mspaint.exe");
    }
    for (int i = 0; i < nItems; i++) {
        HICON large = NULL, small = NULL;
        ExtractIconExW(paths[i], 0, &large, &small, 1); // ringan: tanpa Shell COM
        icons[i] = large;
        if (small) DestroyIcon(small);
    }
}

// Cek proses berjalan. Hanya repaint bila ada perubahan, agar CPU dan RAM tetap kecil.
static void CheckRunning(void)
{
    BOOL now[MAX_ITEMS] = {0};
    HANDLE snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (snap == INVALID_HANDLE_VALUE) return;
    PROCESSENTRY32W pe;
    pe.dwSize = sizeof(pe);
    if (Process32FirstW(snap, &pe)) {
        do {
            for (int i = 0; i < nItems; i++)
                if (!now[i] && _wcsicmp(pe.szExeFile, bases[i]) == 0) now[i] = TRUE;
        } while (Process32NextW(snap, &pe));
    }
    CloseHandle(snap);
    BOOL changed = memcmp(now, running, sizeof(now)) != 0;
    memcpy(running, now, sizeof(now));
    if (changed && hDock) InvalidateRect(hDock, NULL, FALSE);
}

static void PaintDock(HWND h)
{
    PAINTSTRUCT ps;
    HDC dc = BeginPaint(h, &ps);
    RECT rc = {0, 0, dockW, dockH};
    FillRect(memDC, &rc, brDock);

    int pad = S(PAD), item = S(ITEM), ic = S(ICON), r = S(2);
    SelectObject(memDC, GetStockObject(NULL_PEN));

    if (hover >= 0 && hover < nItems) {
        SelectObject(memDC, brHover);
        int x = pad + hover * item;
        RoundRect(memDC, x + S(3), S(6), x + item - S(3), dockH - S(6), S(14), S(14));
    }
    for (int i = 0; i < nItems; i++) {
        if (icons[i])
            DrawIconEx(memDC, pad + i * item + (item - ic) / 2, (dockH - ic) / 2 - S(3),
                       icons[i], ic, ic, 0, NULL, DI_NORMAL);
    }
    SelectObject(memDC, brDot);
    for (int i = 0; i < nItems; i++) {
        if (!running[i]) continue;
        int cx = pad + i * item + item / 2, cy = dockH - S(6);
        Ellipse(memDC, cx - r, cy - r, cx + r, cy + r);
    }

    BitBlt(dc, 0, 0, dockW, dockH, memDC, 0, 0, SRCCOPY);
    EndPaint(h, &ps);
}

static int HitItem(int x)
{
    int pad = S(PAD), item = S(ITEM);
    if (x < pad) return -1;
    int i = (x - pad) / item;
    return i < nItems ? i : -1;
}

static LRESULT CALLBACK WndProc(HWND h, UINT msg, WPARAM wp, LPARAM lp)
{
    switch (msg) {
    case WM_ERASEBKGND:
        return 1;
    case WM_PAINT:
        PaintDock(h);
        return 0;
    case WM_TIMER:
        CheckRunning();
        return 0;
    case WM_MOUSEACTIVATE:
        return MA_NOACTIVATE; // klik dock tidak mencuri fokus dari aplikasi aktif
    case WM_MOUSEMOVE: {
        if (!tracking) {
            TRACKMOUSEEVENT tme;
            memset(&tme, 0, sizeof(tme));
            tme.cbSize = sizeof(tme);
            tme.dwFlags = TME_LEAVE;
            tme.hwndTrack = h;
            TrackMouseEvent(&tme);
            tracking = TRUE;
        }
        int idx = HitItem((int)(short)LOWORD(lp));
        if (idx != hover) {
            hover = idx;
            InvalidateRect(h, NULL, FALSE);
        }
        return 0;
    }
    case WM_MOUSELEAVE:
        tracking = FALSE;
        if (hover != -1) {
            hover = -1;
            InvalidateRect(h, NULL, FALSE);
        }
        return 0;
    case WM_LBUTTONUP: {
        int idx = HitItem((int)(short)LOWORD(lp));
        if (idx >= 0) ShellExecuteW(NULL, L"open", paths[idx], NULL, NULL, SW_SHOWNORMAL);
        return 0;
    }
    case WM_RBUTTONUP:
        DestroyWindow(h);
        return 0;
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, msg, wp, lp);
}

int WINAPI wWinMain(HINSTANCE hi, HINSTANCE hp, PWSTR cmd, int show)
{
    (void)hp; (void)cmd; (void)show;

    HANDLE mtx = CreateMutexW(NULL, FALSE, MUTEX_NAME);
    if (GetLastError() == ERROR_ALREADY_EXISTS) return 0; // sudah berjalan

    SetProcessDpiAwarenessContext((DPI_AWARENESS_CONTEXT)(LONG_PTR)-4); // PER_MONITOR_AWARE_V2
    dpi = (int)GetDpiForSystem();

    GetModuleFileNameW(NULL, exeDir, MAX_PATH);
    wchar_t *slash = wcsrchr(exeDir, L'\\');
    if (slash) *slash = 0;

    LoadItems();
    dockW = S(PAD) * 2 + nItems * S(ITEM);
    dockH = S(DOCK_H);

    HDC scr = GetDC(NULL);
    memDC = CreateCompatibleDC(scr);
    memBmp = CreateCompatibleBitmap(scr, dockW, dockH);
    ReleaseDC(NULL, scr);
    SelectObject(memDC, memBmp);

    brDock = CreateSolidBrush(C_DOCK);
    brHover = CreateSolidBrush(C_HOVER);
    brDot = CreateSolidBrush(C_DOT);

    WNDCLASSEXW wc;
    memset(&wc, 0, sizeof(wc));
    wc.cbSize = sizeof(wc);
    wc.lpfnWndProc = WndProc;
    wc.hInstance = hi;
    wc.hCursor = LoadCursorW(NULL, IDC_HAND);
    wc.lpszClassName = L"Win12Dock";
    RegisterClassExW(&wc);

    int sw = GetSystemMetrics(SM_CXSCREEN);
    RECT wa;
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &wa, 0); // batas atas taskbar
    int x = (sw - dockW) / 2;
    int y = wa.bottom - dockH - S(10);

    CheckRunning();
    hDock = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                            L"Win12Dock", L"", WS_POPUP, x, y, dockW, dockH,
                            NULL, NULL, hi, NULL);
    if (!hDock) return 1;
    SetLayeredWindowAttributes(hDock, 0, ALPHA, LWA_ALPHA);
    SetWindowRgn(hDock, CreateRoundRectRgn(0, 0, dockW + 1, dockH + 1, dockH, dockH), TRUE);
    ShowWindow(hDock, SW_SHOWNOACTIVATE);
    SetTimer(hDock, TIMER_ID, CHECK_MS, NULL);

    MSG m;
    while (GetMessageW(&m, NULL, 0, 0) > 0) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }

    DeleteObject(brDock); DeleteObject(brHover); DeleteObject(brDot);
    DeleteObject(memBmp); DeleteDC(memDC);
    for (int i = 0; i < nItems; i++) if (icons[i]) DestroyIcon(icons[i]);
    CloseHandle(mtx);
    return (int)m.wParam;
}
