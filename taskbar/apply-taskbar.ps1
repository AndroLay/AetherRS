# Tampilan custom taskbar memakai fitur bawaan Windows + TranslucentTB yang sudah terpasang. Tanpa aplikasi baru.
$ErrorActionPreference = 'Stop'
$dir = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Ui {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool SystemParametersInfo(uint a, uint b, string c, uint d);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, string l, uint f, uint t, out IntPtr r);
}
'@

$kAdv    = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced'
$kSearch = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Search'
$kAccent = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Accent'
$kDwm    = 'HKCU:\Software\Microsoft\Windows\DWM'
$kCur    = 'HKCU:\Control Panel\Cursors'
$kDesk   = 'HKCU:\Control Panel\Desktop'
$ttb = Get-ChildItem "$env:LOCALAPPDATA\Packages" -Directory | Where-Object Name -like '*TranslucentTB*' | Select-Object -First 1
$ttbCfg = if ($ttb) { Join-Path $ttb.FullName 'RoamingState\settings.json' }
$curNames = 'Arrow','Help','AppStarting','Wait','Crosshair','IBeam','NWPen','No','SizeNS','SizeWE','SizeNWSE','SizeNESW','SizeAll','UpArrow','Hand','Pin','Person'

# 1. Cadangan (hanya dibuat sekali agar nilai asli tidak tertimpa saat dijalankan ulang).
$bk = Join-Path $dir 'backup.json'
if (-not (Test-Path $bk)) {
    function V($k, $n) { $p = Get-ItemProperty $k -Name $n -ErrorAction SilentlyContinue; if ($p) { $v = $p.$n; if ($v -is [byte[]]) { 'b64:' + [Convert]::ToBase64String($v) } else { $v } } else { $null } }
    $b = [ordered]@{
        Wallpaper = V $kDesk 'WallPaper'; SearchboxTaskbarMode = V $kSearch 'SearchboxTaskbarMode'; ShowCopilotButton = V $kAdv 'ShowCopilotButton'
        AccentPalette = V $kAccent 'AccentPalette'; AccentColorMenu = V $kAccent 'AccentColorMenu'; StartColorMenu = V $kAccent 'StartColorMenu'
        DwmAccentColor = V $kDwm 'AccentColor'; ColorizationColor = V $kDwm 'ColorizationColor'; CursorScheme = V $kCur '(default)'
        Cursors = [ordered]@{}
    }
    foreach ($n in $curNames) { $b.Cursors[$n] = V $kCur $n }
    $b | ConvertTo-Json -Depth 3 | Set-Content $bk -Encoding utf8
    if ($ttbCfg -and (Test-Path $ttbCfg)) { Copy-Item $ttbCfg (Join-Path $dir 'translucenttb-settings.backup.json') -Force }
    "Cadangan dibuat: $bk"
}

# 2. Wallpaper abstrak custom taskbar (digambar sendiri, ukuran sesuai layar).
$w = 1920; $h = 1200
$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = 'AntiAlias'; $g.InterpolationMode = 'HighQualityBicubic'
$base = New-Object System.Drawing.Drawing2D.LinearGradientBrush (New-Object System.Drawing.Rectangle 0, 0, $w, $h), ([System.Drawing.Color]::FromArgb(255, 12, 18, 52)), ([System.Drawing.Color]::FromArgb(255, 38, 10, 58)), 35
$g.FillRectangle($base, 0, 0, $w, $h)
function Glow($cx, $cy, $r, $a, $cr, $cg, $cb) {
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $path.AddEllipse([float]($cx - $r), [float]($cy - $r), [float](2 * $r), [float](2 * $r))
    $br = New-Object System.Drawing.Drawing2D.PathGradientBrush $path
    $br.CenterColor = [System.Drawing.Color]::FromArgb($a, $cr, $cg, $cb)
    $br.SurroundColors = @([System.Drawing.Color]::FromArgb(0, $cr, $cg, $cb))
    $g.FillPath($br, $path); $br.Dispose(); $path.Dispose()
}
Glow ($w * 0.22) ($h * 0.80) ($w * 0.55) 210 255 106 61
Glow ($w * 0.82) ($h * 0.28) ($w * 0.50) 200 122 60 255
Glow ($w * 0.55) ($h * 0.58) ($w * 0.38) 170 45 123 255
Glow ($w * 0.08) ($h * 0.12) ($w * 0.30) 120 0 194 255
Glow ($w * 0.95) ($h * 0.95) ($w * 0.30) 150 255 64 129
function Wave($y0, $amp, $a) {
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $p.AddBezier([float]0, [float]$y0, [float]($w * 0.30), [float]($y0 - $amp), [float]($w * 0.65), [float]($y0 + $amp), [float]$w, [float]($y0 - $amp * 0.4))
    $p.AddLine([float]$w, [float]($y0 - $amp * 0.4), [float]$w, [float]$h); $p.AddLine([float]$w, [float]$h, [float]0, [float]$h); $p.CloseFigure()
    $br = New-Object System.Drawing.Drawing2D.LinearGradientBrush (New-Object System.Drawing.Rectangle 0, ([int]($y0 - $amp)), $w, ([int]($h - $y0 + $amp))), ([System.Drawing.Color]::FromArgb($a, 255, 255, 255)), ([System.Drawing.Color]::FromArgb(0, 255, 255, 255)), 90
    $g.FillPath($br, $p); $br.Dispose(); $p.Dispose()
}
Wave ($h * 0.62) ($h * 0.18) 34
Wave ($h * 0.74) ($h * 0.14) 26
Wave ($h * 0.86) ($h * 0.10) 18
$g.Dispose()
$wpDir = Join-Path $env:USERPROFILE 'Pictures\custom-taskbar'; New-Item -ItemType Directory -Force $wpDir | Out-Null
$wp = Join-Path $wpDir 'wallpaper-taskbar.png'
$bmp.Save($wp, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
Set-ItemProperty $kDesk -Name WallpaperStyle -Value '10'; Set-ItemProperty $kDesk -Name TileWallpaper -Value '0'
[void][Ui]::SystemParametersInfo(0x0014, 0, $wp, 3)
"Wallpaper: $wp"

# 3. Taskbar bersih seperti Dock: search box disembunyikan (Win+S tetap jalan, setara Spotlight), tombol Copilot disembunyikan.
Set-ItemProperty $kSearch -Name SearchboxTaskbarMode -Value 0 -Type DWord
Set-ItemProperty $kAdv -Name ShowCopilotButton -Value 0 -Type DWord

# 4. Aksen biru aksen (#007AFF), mode gelap & transparansi tetap.
$pal = [byte[]](0x99,0xCB,0xFF,0x00, 0x66,0xB0,0xFF,0x00, 0x33,0x95,0xFF,0x00, 0x00,0x7A,0xFF,0x00, 0x00,0x62,0xCC,0x00, 0x00,0x4A,0x99,0x00, 0x00,0x31,0x66,0x00, 0xFF,0x95,0x00,0x00)
if (-not (Test-Path $kAccent)) { New-Item $kAccent -Force | Out-Null }
Set-ItemProperty $kAccent -Name AccentPalette -Value $pal -Type Binary
Set-ItemProperty $kAccent -Name AccentColorMenu -Value 0xFFFF7A00 -Type DWord   # ABGR
Set-ItemProperty $kAccent -Name StartColorMenu  -Value 0xFFCC6200 -Type DWord
Set-ItemProperty $kDwm -Name AccentColor -Value 0xFFFF7A00 -Type DWord
Set-ItemProperty $kDwm -Name ColorizationColor -Value 0xC4007AFF -Type DWord    # ARGB
Set-ItemProperty $kDesk -Name AutoColorization -Value 0 -Type DWord

# 5. Kursor sengaja tidak diubah (pengguna memilih kursor bawaan Windows).

# 6. TranslucentTB: kaca buram (acrylic) bergaya floating dock, juga saat jendela dimaksimalkan.
if ($ttbCfg -and (Test-Path $ttbCfg)) {
    $txt = Get-Content $ttbCfg -Raw
    $json = ($txt -split "`n" | Where-Object { $_ -notmatch '^\s*//' }) -join "`n" | ConvertFrom-Json
    $json.desktop_appearance.accent = 'acrylic'; $json.desktop_appearance.color = '#1A1A2E55'; $json.desktop_appearance.blur_radius = 12.0
    $json.maximized_window_appearance.enabled = $true; $json.maximized_window_appearance.accent = 'acrylic'
    $json.maximized_window_appearance.color = '#14141CB0'; $json.maximized_window_appearance.show_line = $false
    $out = "// See https://TranslucentTB.github.io/config for more information`n" + ($json | ConvertTo-Json -Depth 6)
    [IO.File]::WriteAllText($ttbCfg, $out, (New-Object System.Text.UTF8Encoding $false))
    "TranslucentTB: acrylic diterapkan"
}

# 7. Muat ulang Explorer agar aksen & taskbar langsung berlaku.
$r = [IntPtr]::Zero
[void][Ui]::SendMessageTimeout([IntPtr]0xFFFF, 0x001A, [IntPtr]::Zero, 'ImmersiveColorSet', 2, 3000, [ref]$r)
Stop-Process -Name explorer -Force
Start-Sleep -Seconds 3
if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer.exe }
"Selesai."
