// taskbar-bar.cs - shell custom taskbar memakai Win32 native (tanpa pihak ketiga):
//   1) top bar : AppBar, mereservasi area atas layar
//   2) dock    : jendela membulat di bawah, ikon dari dock.txt (klik untuk membuka)
//   3) widget  : panel kanan: jam, tanggal, CPU/RAM, kalender bulan ini
// Kompilasi (csc bawaan Windows, tanpa install):
//   csc /nologo /target:winexe /optimize+ /platform:x64 /out:taskbar-bar.exe taskbar-bar.cs
// Berhenti: Stop-Process -Name taskbar-bar  (AppBar dilepas otomatis)
using System;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;

static class MacBar
{
    delegate IntPtr WndProc(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);

    [StructLayout(LayoutKind.Sequential)] struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct MSG { public IntPtr hwnd; public uint message; public IntPtr wParam; public IntPtr lParam; public uint time; public POINT pt; }
    [StructLayout(LayoutKind.Sequential)] struct APPBARDATA { public int cbSize; public IntPtr hWnd; public uint uCallbackMessage; public uint uEdge; public RECT rc; public IntPtr lParam; }
    [StructLayout(LayoutKind.Sequential)] struct PAINTSTRUCT { public IntPtr hdc; public int fErase; public RECT rcPaint; public int fRestore; public int fIncUpdate; [MarshalAs(UnmanagedType.ByValArray, SizeConst = 32)] public byte[] rgbReserved; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct WNDCLASSEX { public uint cbSize; public uint style; public IntPtr lpfnWndProc; public int cbClsExtra; public int cbWndExtra; public IntPtr hInstance; public IntPtr hIcon; public IntPtr hCursor; public IntPtr hbrBackground; public string lpszMenuName; public string lpszClassName; public IntPtr hIconSm; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct MEMORYSTATUSEX { public uint dwLength; public uint dwMemoryLoad; public ulong ullTotalPhys; public ulong ullAvailPhys; public ulong ullTotalPageFile; public ulong ullAvailPageFile; public ulong ullTotalVirtual; public ulong ullAvailVirtual; public ulong ullAvailExtendedVirtual; }
    [StructLayout(LayoutKind.Sequential)] struct FILETIME { public uint lo; public uint hi; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct SHFILEINFO { public IntPtr hIcon; public int iIcon; public uint dwAttributes; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string szDisplayName; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 80)] public string szTypeName; }

    [DllImport("user32.dll", EntryPoint = "RegisterClassExW", CharSet = CharSet.Unicode)] static extern ushort RegisterClassEx(ref WNDCLASSEX wc);
    [DllImport("user32.dll", EntryPoint = "CreateWindowExW", CharSet = CharSet.Unicode)] static extern IntPtr CreateWindowEx(uint ex, string cls, string title, uint style, int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr inst, IntPtr param);
    [DllImport("user32.dll", EntryPoint = "DefWindowProcW")] static extern IntPtr DefWindowProc(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll")] static extern bool MoveWindow(IntPtr hwnd, int x, int y, int w, int h, bool repaint);
    [DllImport("user32.dll", EntryPoint = "GetMessageW")] static extern int GetMessage(out MSG msg, IntPtr hwnd, uint min, uint max);
    [DllImport("user32.dll")] static extern bool TranslateMessage(ref MSG msg);
    [DllImport("user32.dll", EntryPoint = "DispatchMessageW")] static extern IntPtr DispatchMessage(ref MSG msg);
    [DllImport("user32.dll")] static extern void PostQuitMessage(int code);
    [DllImport("user32.dll")] static extern IntPtr BeginPaint(IntPtr hwnd, out PAINTSTRUCT ps);
    [DllImport("user32.dll")] static extern bool EndPaint(IntPtr hwnd, ref PAINTSTRUCT ps);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out RECT rc);
    [DllImport("user32.dll")] static extern int FillRect(IntPtr hdc, ref RECT rc, IntPtr brush);
    [DllImport("user32.dll", EntryPoint = "DrawTextW", CharSet = CharSet.Unicode)] static extern int DrawText(IntPtr hdc, string text, int len, ref RECT rc, uint flags);
    [DllImport("user32.dll")] static extern bool DrawIconEx(IntPtr hdc, int x, int y, IntPtr icon, int cx, int cy, uint step, IntPtr brush, uint flags);
    [DllImport("user32.dll")] static extern IntPtr SetTimer(IntPtr hwnd, IntPtr id, uint ms, IntPtr fn);
    [DllImport("user32.dll")] static extern bool InvalidateRect(IntPtr hwnd, IntPtr rc, bool erase);
    [DllImport("user32.dll")] static extern uint GetDpiForSystem();
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int idx);
    [DllImport("user32.dll", EntryPoint = "SystemParametersInfoW")] static extern bool SystemParametersInfo(uint action, uint param, ref RECT rc, uint winIni);
    [DllImport("user32.dll")] static extern int SetWindowRgn(IntPtr hwnd, IntPtr rgn, bool redraw);
    [DllImport("gdi32.dll", EntryPoint = "CreateFontW", CharSet = CharSet.Unicode)] static extern IntPtr CreateFont(int h, int w, int esc, int ori, int weight, uint italic, uint underline, uint strike, uint charset, uint outPrec, uint clipPrec, uint quality, uint pitch, string face);
    [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr hdc, IntPtr obj);
    [DllImport("gdi32.dll")] static extern uint SetTextColor(IntPtr hdc, uint color);
    [DllImport("gdi32.dll")] static extern int SetBkMode(IntPtr hdc, int mode);
    [DllImport("gdi32.dll")] static extern IntPtr CreateSolidBrush(uint color);
    [DllImport("gdi32.dll")] static extern IntPtr CreateRoundRectRgn(int l, int t, int r, int b, int w, int h);
    [DllImport("shell32.dll")] static extern IntPtr SHAppBarMessage(uint msg, ref APPBARDATA data);
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern uint ExtractIconEx(string file, int index, out IntPtr large, out IntPtr small, uint count);
    [DllImport("user32.dll")] static extern bool DestroyIcon(IntPtr icon);
    [DllImport("shell32.dll", EntryPoint = "ShellExecuteW", CharSet = CharSet.Unicode)] static extern IntPtr ShellExecute(IntPtr hwnd, string op, string file, string args, string dir, int show);
    [DllImport("kernel32.dll")] static extern bool GetSystemTimes(out FILETIME idle, out FILETIME kernel, out FILETIME user);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool GlobalMemoryStatusEx(ref MEMORYSTATUSEX m);

    const uint WM_DESTROY = 0x0002, WM_PAINT = 0x000F, WM_TIMER = 0x0113, WM_LBUTTONUP = 0x0202, WM_APP = 0x8000;
    const uint WS_POPUP = 0x80000000, WS_VISIBLE = 0x10000000, WS_EX_TOOLWINDOW = 0x00000080;
    const uint ABM_NEW = 0, ABM_REMOVE = 1, ABM_QUERYPOS = 2, ABM_SETPOS = 3, ABE_TOP = 1;
    const uint DT_LEFT = 0x0, DT_CENTER = 0x1, DT_RIGHT = 0x2, DT_VCENTER = 0x4, DT_SINGLELINE = 0x20, DT_NOPREFIX = 0x800;
    const uint SPI_GETWORKAREA = 0x0030, SHGFI_ICON = 0x100, DI_NORMAL = 0x3;
    const uint BG_BAR = 0x001E1C1C, FG = 0x00E6E6E6, DIM = 0x009B9B96, WHITE = 0x00FFFFFF;
    const int DOCK_PAD = 10, DOCK_ITEM = 56, DOCK_ICON = 32, DOCK_H = 68;

    static IntPtr hBar, hDock, hWidget, fBig, fMid, fSmall;
    static IntPtr brBar, brDock, brPanel, brTrack, brAccent;
    static readonly CultureInfo IdCulture = CultureInfo.GetCultureInfo("id-ID");
    static int dpi, barH, dockW, dockH, panelW, panelH;
    static int cpuPct, ramPct;
    static string[] dockPaths = new string[0];
    static IntPtr[] dockIcons = new IntPtr[0];
    static ulong pIdle, pTotal;
    static bool havePrev;
    static WndProc proc; // disimpan agar tidak di-GC

    static int S(double px) { return (int)Math.Round(px * dpi / 96.0); }
    static ulong Ft(FILETIME f) { return ((ulong)f.hi << 32) | f.lo; }
    static RECT Box(int x, int y, int w, int h) { RECT r; r.Left = x; r.Top = y; r.Right = x + w; r.Bottom = y + h; return r; }

    static void Refresh()
    {
        FILETIME i, k, u;
        if (GetSystemTimes(out i, out k, out u))
        {
            ulong idle = Ft(i), total = Ft(k) + Ft(u); // kernel sudah mencakup idle
            if (havePrev && total > pTotal)
            {
                double dt = total - pTotal, di = idle - pIdle;
                cpuPct = Math.Max(0, Math.Min(100, (int)Math.Round(100.0 * (1.0 - di / dt))));
            }
            pIdle = idle; pTotal = total; havePrev = true;
        }
        var m = new MEMORYSTATUSEX();
        m.dwLength = (uint)Marshal.SizeOf(typeof(MEMORYSTATUSEX));
        GlobalMemoryStatusEx(ref m);
        ramPct = (int)m.dwMemoryLoad;
    }

    static void Text(IntPtr dc, string s, IntPtr font, uint color, RECT rc, uint flags)
    {
        IntPtr old = SelectObject(dc, font);
        SetTextColor(dc, color);
        DrawText(dc, s, -1, ref rc, flags | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(dc, old);
    }

    // ---------- top bar ----------
    static APPBARDATA AbData(IntPtr h)
    {
        var d = new APPBARDATA();
        d.cbSize = Marshal.SizeOf(typeof(APPBARDATA));
        d.hWnd = h;
        d.uCallbackMessage = WM_APP + 1;
        return d;
    }

    static void RegisterBar(IntPtr h)
    {
        var d = AbData(h);
        SHAppBarMessage(ABM_NEW, ref d);
        d.uEdge = ABE_TOP;
        d.rc = Box(0, 0, GetSystemMetrics(0), barH);
        SHAppBarMessage(ABM_QUERYPOS, ref d);
        d.rc.Bottom = d.rc.Top + barH;
        SHAppBarMessage(ABM_SETPOS, ref d);
        MoveWindow(h, d.rc.Left, d.rc.Top, d.rc.Right - d.rc.Left, barH, true);
    }

    static void PaintBar(IntPtr h)
    {
        PAINTSTRUCT ps;
        IntPtr dc = BeginPaint(h, out ps);
        RECT rc;
        GetClientRect(h, out rc);
        FillRect(dc, ref rc, brBar);
        int pad = S(12);
        Text(dc, "CPU " + cpuPct + "%    RAM " + ramPct + "%", fSmall, FG, Box(pad, 0, rc.Right / 2 - pad, rc.Bottom), DT_LEFT | DT_VCENTER);
        Text(dc, DateTime.Now.ToString("ddd d MMM  HH:mm", IdCulture), fSmall, FG, Box(rc.Right / 2, 0, rc.Right - pad - rc.Right / 2, rc.Bottom), DT_RIGHT | DT_VCENTER);
        EndPaint(h, ref ps);
    }

    // ---------- dock ----------
    static void LoadDock()
    {
        string cfg = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "dock.txt");
        if (!File.Exists(cfg))
        {
            File.WriteAllLines(cfg, new string[] {
                "# Satu path aplikasi per baris. Baris diawali # diabaikan. Setelah diubah, jalankan ulang taskbar-bar.",
                @"C:\Windows\explorer.exe",
                @"C:\Windows\System32\notepad.exe",
                @"C:\Windows\System32\calc.exe",
                @"C:\Windows\System32\mspaint.exe" });
        }
        var paths = new System.Collections.Generic.List<string>();
        foreach (string line in File.ReadAllLines(cfg))
        {
            string t = line.Trim();
            if (t.Length > 0 && t[0] != '#') paths.Add(t);
        }
        dockPaths = paths.ToArray();
        dockIcons = new IntPtr[dockPaths.Length];
        for (int i = 0; i < dockPaths.Length; i++)
        {
            IntPtr large, small;
            ExtractIconEx(dockPaths[i], 0, out large, out small, 1); // ringan: tanpa inisialisasi Shell COM
            dockIcons[i] = large;
            if (small != IntPtr.Zero) DestroyIcon(small);
        }
    }

    static void PaintDock(IntPtr h)
    {
        PAINTSTRUCT ps;
        IntPtr dc = BeginPaint(h, out ps);
        RECT rc;
        GetClientRect(h, out rc);
        FillRect(dc, ref rc, brDock);
        int pad = S(DOCK_PAD), item = S(DOCK_ITEM), icon = S(DOCK_ICON);
        for (int i = 0; i < dockIcons.Length; i++)
        {
            if (dockIcons[i] == IntPtr.Zero) continue;
            DrawIconEx(dc, pad + i * item + (item - icon) / 2, (dockH - icon) / 2, dockIcons[i], icon, icon, 0, IntPtr.Zero, DI_NORMAL);
        }
        EndPaint(h, ref ps);
    }

    static void DockClick(int x)
    {
        int pad = S(DOCK_PAD), item = S(DOCK_ITEM);
        if (x < pad) return;
        int i = (x - pad) / item;
        if (i < dockPaths.Length) ShellExecute(IntPtr.Zero, "open", dockPaths[i], null, null, 1);
    }

    static void MakeDock()
    {
        RECT wa = new RECT();
        SystemParametersInfo(SPI_GETWORKAREA, 0, ref wa, 0);
        dockW = S(DOCK_PAD) * 2 + dockIcons.Length * S(DOCK_ITEM);
        dockH = S(DOCK_H);
        int x = (GetSystemMetrics(0) - dockW) / 2;
        int y = wa.Bottom - dockH - S(8); // mengambang di atas taskbar/tepi bawah
        hDock = Win("MacDock", WS_EX_TOOLWINDOW, x, y, dockW, dockH);
        SetWindowRgn(hDock, CreateRoundRectRgn(0, 0, dockW + 1, dockH + 1, S(22), S(22)), true);
    }

    // ---------- widget panel (kanan) ----------
    static void PaintPanel(IntPtr h)
    {
        PAINTSTRUCT ps;
        IntPtr dc = BeginPaint(h, out ps);
        RECT rc;
        GetClientRect(h, out rc);
        FillRect(dc, ref rc, brPanel);
        int pad = S(18), w = panelW - pad * 2, y = S(12);
        DateTime now = DateTime.Now;
        Text(dc, now.ToString("HH:mm"), fBig, FG, Box(pad, y, w, S(52)), DT_LEFT | DT_VCENTER);
        y += S(54);
        Text(dc, now.ToString("dddd, d MMMM yyyy", IdCulture), fMid, DIM, Box(pad, y, w, S(20)), DT_LEFT | DT_VCENTER);
        y += S(30);
        Gauge(dc, "CPU", cpuPct, pad, y, w); y += S(34);
        Gauge(dc, "RAM", ramPct, pad, y, w); y += S(42);
        MonthGrid(dc, now, pad, y, w);
        EndPaint(h, ref ps);
    }

    static void Gauge(IntPtr dc, string label, int pct, int x, int y, int w)
    {
        Text(dc, label, fSmall, DIM, Box(x, y, w, S(16)), DT_LEFT | DT_VCENTER);
        Text(dc, pct + "%", fSmall, FG, Box(x, y, w, S(16)), DT_RIGHT | DT_VCENTER);
        RECT track = Box(x, y + S(18), w, S(6));
        FillRect(dc, ref track, brTrack);
        RECT fill = Box(x, y + S(18), w * pct / 100, S(6));
        FillRect(dc, ref fill, brAccent);
    }

    static void MonthGrid(IntPtr dc, DateTime now, int x, int y, int w)
    {
        Text(dc, now.ToString("MMMM yyyy", IdCulture), fMid, FG, Box(x, y, w, S(20)), DT_LEFT | DT_VCENTER);
        y += S(26);
        int cw = w / 7, ch = S(20);
        for (int i = 0; i < 7; i++)
        {
            string name = new DateTime(2024, 1, 1).AddDays(i).ToString("ddd", IdCulture); // 1 Jan 2024 = Senin
            Text(dc, name, fSmall, DIM, Box(x + i * cw, y, cw, ch), DT_CENTER | DT_VCENTER);
        }
        y += ch;
        int offset = ((int)new DateTime(now.Year, now.Month, 1).DayOfWeek + 6) % 7; // kolom pertama = Senin
        int days = DateTime.DaysInMonth(now.Year, now.Month);
        for (int d = 1; d <= days; d++)
        {
            int idx = offset + d - 1, col = idx % 7, row = idx / 7;
            RECT cell = Box(x + col * cw, y + row * ch, cw, ch);
            bool today = d == now.Day;
            if (today)
            {
                RECT pill = Box(cell.Left + S(3), cell.Top + S(1), cw - S(6), ch - S(2));
                FillRect(dc, ref pill, brAccent);
            }
            Text(dc, d.ToString(CultureInfo.InvariantCulture), fSmall, today ? WHITE : FG, cell, DT_CENTER | DT_VCENTER);
        }
    }

    static void MakePanel()
    {
        RECT wa = new RECT();
        SystemParametersInfo(SPI_GETWORKAREA, 0, ref wa, 0);
        panelW = S(300);
        panelH = S(350);
        int x = GetSystemMetrics(0) - panelW - S(12);
        int y = wa.Top + S(12);
        hWidget = Win("MacWidget", WS_EX_TOOLWINDOW, x, y, panelW, panelH);
        SetWindowRgn(hWidget, CreateRoundRectRgn(0, 0, panelW + 1, panelH + 1, S(20), S(20)), true);
    }

    // ---------- plumbing ----------
    static IntPtr Font(int h, int weight) { return CreateFont(h, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, "Segoe UI"); }

    static void RegisterClass(string name)
    {
        var wc = new WNDCLASSEX();
        wc.cbSize = (uint)Marshal.SizeOf(typeof(WNDCLASSEX));
        wc.lpfnWndProc = Marshal.GetFunctionPointerForDelegate(proc);
        wc.hInstance = Marshal.GetHINSTANCE(typeof(MacBar).Module);
        wc.lpszClassName = name;
        RegisterClassEx(ref wc);
    }

    static IntPtr Win(string cls, uint ex, int x, int y, int w, int h)
    {
        return CreateWindowEx(ex, cls, "", WS_POPUP | WS_VISIBLE, x, y, w, h, IntPtr.Zero, IntPtr.Zero, Marshal.GetHINSTANCE(typeof(MacBar).Module), IntPtr.Zero);
    }

    static IntPtr Wnd(IntPtr h, uint msg, IntPtr wp, IntPtr lp)
    {
        switch (msg)
        {
            case WM_PAINT:
                if (h == hBar) PaintBar(h);
                else if (h == hDock) PaintDock(h);
                else PaintPanel(h);
                return IntPtr.Zero;
            case WM_TIMER:
                Refresh();
                InvalidateRect(hBar, IntPtr.Zero, false);
                InvalidateRect(hWidget, IntPtr.Zero, false);
                return IntPtr.Zero;
            case WM_LBUTTONUP:
                if (h == hDock) DockClick(lp.ToInt32() & 0xFFFF);
                return IntPtr.Zero;
            case WM_DESTROY:
                if (h == hBar)
                {
                    var d = AbData(h);
                    SHAppBarMessage(ABM_REMOVE, ref d);
                    PostQuitMessage(0);
                }
                return IntPtr.Zero;
        }
        return DefWindowProc(h, msg, wp, lp);
    }

    static void Main()
    {
        SetProcessDpiAwarenessContext(new IntPtr(-4)); // PER_MONITOR_AWARE_V2: teks dan ikon tajam
        dpi = (int)GetDpiForSystem();
        barH = S(28);
        fBig = Font(-S(44), 300);
        fMid = Font(-S(14), 400);
        fSmall = Font(-S(12), 400);
        brBar = CreateSolidBrush(BG_BAR);
        brDock = CreateSolidBrush(0x00282626);
        brPanel = CreateSolidBrush(0x00201E1E);
        brTrack = CreateSolidBrush(0x00444440);
        brAccent = CreateSolidBrush(0x00FF840A); // biru aksen RGB(10,132,255)

        proc = Wnd;
        RegisterClass("MacBar");
        RegisterClass("MacDock");
        RegisterClass("MacWidget");

        hBar = Win("MacBar", WS_EX_TOOLWINDOW, 0, 0, 100, barH);
        RegisterBar(hBar);
        LoadDock();
        MakeDock();
        MakePanel();
        Refresh();
        SetTimer(hBar, new IntPtr(1), 1000, IntPtr.Zero);

        MSG msg;
        while (GetMessage(out msg, IntPtr.Zero, 0, 0) > 0)
        {
            TranslateMessage(ref msg);
            DispatchMessage(ref msg);
        }
    }
}
