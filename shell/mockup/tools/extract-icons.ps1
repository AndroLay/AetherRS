# Extract 256 px app icons via IShellItemImageFactory (same API the native shell will use).
# Writes PNG files plus icons.json (average color, alpha bounding box, edge coverage).
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File extract-icons.ps1
param([int]$Size = 256)
$ErrorActionPreference = 'Stop'
$outDir = Join-Path (Split-Path -Parent $PSScriptRoot) 'icons'
New-Item -ItemType Directory -Force $outDir | Out-Null

$src = @'
using System;
using System.Runtime.InteropServices;
using System.Drawing;
using System.Drawing.Imaging;

public static class IconGrab {
    [ComImport, Guid("bcc18b79-ba16-442f-80c4-8a59c30c463b"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellItemImageFactory { [PreserveSig] int GetImage(SIZE size, int flags, out IntPtr phbm); }
    [StructLayout(LayoutKind.Sequential)] struct SIZE { public int cx; public int cy; }
    [StructLayout(LayoutKind.Sequential)] struct BITMAP { public int bmType, bmWidth, bmHeight, bmWidthBytes; public short bmPlanes, bmBitsPixel; public IntPtr bmBits; }
    [StructLayout(LayoutKind.Sequential)] struct BIH { public int biSize, biWidth, biHeight; public short biPlanes, biBitCount; public int biCompression, biSizeImage, biX, biY, biClrUsed, biClrImportant; }
    [StructLayout(LayoutKind.Sequential)] struct DIBSECTION { public BITMAP dsBm; public BIH dsBmih; public int f0, f1, f2; public IntPtr dshSection; public int dsOffset; }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
    static extern void SHCreateItemFromParsingName(string path, IntPtr pbc, ref Guid riid, [MarshalAs(UnmanagedType.Interface)] out IShellItemImageFactory ppv);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr h);
    [DllImport("gdi32.dll")] static extern int GetObject(IntPtr h, int c, ref DIBSECTION ds);

    public static string Save(string parsing, string outPng, int px) {
        Guid iid = typeof(IShellItemImageFactory).GUID;
        IShellItemImageFactory f;
        SHCreateItemFromParsingName(parsing, IntPtr.Zero, ref iid, out f);
        IntPtr hbm;
        SIZE s; s.cx = px; s.cy = px;
        int hr = f.GetImage(s, 0x4 /* SIIGBF_ICONONLY */, out hbm);
        if (hr != 0) throw new Exception("GetImage failed 0x" + hr.ToString("X8"));
        try {
            DIBSECTION ds = new DIBSECTION();
            GetObject(hbm, Marshal.SizeOf(typeof(DIBSECTION)), ref ds);
            int w = ds.dsBm.bmWidth, h = ds.dsBm.bmHeight, stride = ds.dsBm.bmWidthBytes;
            bool bottomUp = ds.dsBmih.biHeight > 0;
            byte[] buf = new byte[stride * h];
            Marshal.Copy(ds.dsBm.bmBits, buf, 0, buf.Length);

            bool premul = true;
            for (int i = 0; i < buf.Length; i += 4) {
                byte a = buf[i + 3];
                if (buf[i] > a || buf[i + 1] > a || buf[i + 2] > a) { premul = false; break; }
            }

            Bitmap bmp = new Bitmap(w, h, PixelFormat.Format32bppArgb);
            BitmapData bd = bmp.LockBits(new Rectangle(0, 0, w, h), ImageLockMode.WriteOnly, PixelFormat.Format32bppArgb);
            byte[] ob = new byte[bd.Stride * h];
            double sr = 0, sg = 0, sb = 0, sw = 0;
            int minX = w, minY = h, maxX = -1, maxY = -1;
            for (int y = 0; y < h; y++) {
                int sy = bottomUp ? (h - 1 - y) : y;
                for (int x = 0; x < w; x++) {
                    int i = sy * stride + x * 4, o = y * bd.Stride + x * 4;
                    int b = buf[i], g = buf[i + 1], r = buf[i + 2], a = buf[i + 3];
                    if (premul && a > 0 && a < 255) { r = r * 255 / a; g = g * 255 / a; b = b * 255 / a; }
                    ob[o] = (byte)b; ob[o + 1] = (byte)g; ob[o + 2] = (byte)r; ob[o + 3] = (byte)a;
                    if (a > 32) {
                        if (x < minX) minX = x; if (x > maxX) maxX = x;
                        if (y < minY) minY = y; if (y > maxY) maxY = y;
                    }
                    if (a > 128) { double wt = a / 255.0; sr += r * wt; sg += g * wt; sb += b * wt; sw += wt; }
                }
            }
            Marshal.Copy(ob, 0, bd.Scan0, ob.Length);
            bmp.UnlockBits(bd);
            bmp.Save(outPng, ImageFormat.Png);

            // Edge coverage: share of opaque pixels on the 4 lines at 3% inset from the alpha bbox.
            int edgeHits = 0, edgeTotal = 0;
            if (maxX >= 0) {
                int ix = (int)((maxX - minX) * 0.03), iy = (int)((maxY - minY) * 0.03);
                int[] rows = { minY + iy, maxY - iy };
                int[] cols = { minX + ix, maxX - ix };
                foreach (int yy in rows) for (int xx = minX; xx <= maxX; xx++) { edgeTotal++; if (ob[yy * bd.Stride + xx * 4 + 3] > 200) edgeHits++; }
                foreach (int xx in cols) for (int yy = minY; yy <= maxY; yy++) { edgeTotal++; if (ob[yy * bd.Stride + xx * 4 + 3] > 200) edgeHits++; }
            }
            bmp.Dispose();
            string avg = sw > 0 ? string.Format("#{0:X2}{1:X2}{2:X2}", (int)(sr / sw), (int)(sg / sw), (int)(sb / sw)) : "#808080";
            return string.Format("{{\"w\":{0},\"h\":{1},\"premul\":{2},\"bbox\":[{3},{4},{5},{6}],\"edge\":{7:0.00},\"avg\":\"{8}\"}}",
                w, h, premul ? "true" : "false", minX, minY, maxX, maxY, edgeTotal > 0 ? (double)edgeHits / edgeTotal : 0, avg);
        } finally { DeleteObject(hbm); }
    }
}
'@
Add-Type -TypeDefinition $src -ReferencedAssemblies System.Drawing

$apps = [ordered]@{
    explorer   = 'Microsoft.Windows.Explorer'
    brave      = 'Brave'
    spotify    = 'SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify'
    whatsapp   = '5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App'
    discord    = 'com.squirrel.Discord.Discord'
    vscode     = 'Microsoft.VisualStudioCode'
    terminal   = 'Microsoft.WindowsTerminal_8wekyb3d8bbwe!App'
    roblox     = 'ROBLOXCorporation.RobloxGDK_55nm5eh3cm0pr!Game'
    nectarlink = '{6D809377-6AF0-444B-8957-A3773F02200E}\Nectarlink\nectarlink-desktop.exe'
    settings   = 'windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel'
    steam      = '{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\Steam\steam.exe'
    telegram   = 'TelegramMessengerLLP.TelegramDesktop_t4vj0pshhgkwm!Telegram.TelegramDesktop.Store'
    obsidian   = 'md.obsidian'
    calculator = 'Microsoft.WindowsCalculator_8wekyb3d8bbwe!App'
    notepad    = 'Microsoft.WindowsNotepad_8wekyb3d8bbwe!App'
    photos     = 'Microsoft.Windows.Photos_8wekyb3d8bbwe!App'
    store      = 'Microsoft.WindowsStore_8wekyb3d8bbwe!App'
    word       = 'Microsoft.Office.WINWORD.EXE.15'
    excel      = 'Microsoft.Office.EXCEL.EXE.15'
}

$meta = @()
foreach ($k in $apps.Keys) {
    $png = Join-Path $outDir "$k.png"
    try {
        $j = [IconGrab]::Save("shell:AppsFolder\" + $apps[$k], $png, $Size)
        $meta += "  `"$k`": $j"
        Write-Output ("{0,-11} {1}" -f $k, $j)
    } catch {
        Write-Output ("{0,-11} FAILED: {1}" -f $k, $_.Exception.Message)
    }
}

# File-type icons: the shell's real association icons, read from empty temp files of each type.
$ftDir = Join-Path $env:TEMP 'w12-filetypes'
New-Item -ItemType Directory -Force $ftDir | Out-Null
New-Item -ItemType Directory -Force (Join-Path $ftDir 'folder') | Out-Null
foreach ($ext in 'txt', 'pdf', 'docx', 'xlsx', 'png', 'zip', 'mp4') {
    $f = Join-Path $ftDir "sample.$ext"
    if (-not (Test-Path $f)) { New-Item -ItemType File $f | Out-Null }
}
$types = [ordered]@{}
foreach ($ext in 'txt', 'pdf', 'docx', 'xlsx', 'png', 'zip', 'mp4') { $types["ft-$ext"] = Join-Path $ftDir "sample.$ext" }
$types['ft-folder'] = Join-Path $ftDir 'folder'
foreach ($k in $types.Keys) {
    $png = Join-Path $outDir "$k.png"
    try {
        $j = [IconGrab]::Save($types[$k], $png, $Size)
        $meta += "  `"$k`": $j"
        Write-Output ("{0,-11} {1}" -f $k, $j)
    } catch {
        Write-Output ("{0,-11} FAILED: {1}" -f $k, $_.Exception.Message)
    }
}

$body = "{`n" + ($meta -join ",`n") + "`n}"
Set-Content -Encoding ascii -Path (Join-Path $outDir 'icons.json') -Value $body
# icons.js lets the mockup read the metadata from file:// without fetch.
Set-Content -Encoding ascii -Path (Join-Path $outDir 'icons.js') -Value ("window.ICONS = " + $body + ";")
