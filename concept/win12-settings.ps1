param([ValidateSet('On', 'Off', 'Status')][string]$Mode = 'Status')
# win12-settings.ps1 - tampilan gaya "Windows 12 concept" memakai pengaturan native Windows.
#   On     : simpan nilai asli ke win12-state.json (hanya bila belum ada), terapkan tema gelap,
#            wallpaper gelap, lalu jalankan win12-dock.exe.
#   Off    : kembalikan semua nilai dari state file, hentikan dock, hapus state file.
#   Status : tampilkan kondisi saat ini.
# Catatan: Widgets (TaskbarDa) tidak diubah di sini karena sistem menolaknya; atur manual.

$ErrorActionPreference = 'Stop'
$dir       = $PSScriptRoot
$state     = Join-Path $dir 'win12-state.json'
$dockExe   = Join-Path $dir 'win12-dock.exe'
$wallpaper = Join-Path $dir 'wallpaper-win12.png'

$targets = @(
    @{ Path = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'; Name = 'AppsUseLightTheme';     Value = 0 },
    @{ Path = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'; Name = 'SystemUsesLightTheme';   Value = 0 },
    @{ Path = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'; Name = 'EnableTransparency';     Value = 1 },
    @{ Path = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced'; Name = 'ShowTaskViewButton';      Value = 0 },
    @{ Path = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced'; Name = 'ShowCopilotButton';       Value = 0 },
    @{ Path = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced'; Name = 'TaskbarAl';               Value = 1 },
    @{ Path = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Search';           Name = 'SearchboxTaskbarMode';   Value = 0 }
)
$wallPath = 'HKCU:\Control Panel\Desktop'

function Set-WallpaperNative([string]$file) {
    Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
public static class Win12Native {
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern bool SystemParametersInfo(uint uiAction, uint uiParam, string pvParam, uint fWinIni);
}
'@
    # SPI_SETDESKWALLPAPER (0x14), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE
    [void][Win12Native]::SystemParametersInfo(0x14, 0, $file, 0x03)
}

function New-DarkWallpaper {
    Add-Type -AssemblyName System.Drawing
    $w = 1920; $h = 1200
    $bmp = New-Object System.Drawing.Bitmap -ArgumentList $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    try {
        $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
        $rect = New-Object System.Drawing.Rectangle -ArgumentList 0, 0, $w, $h
        $c1 = [System.Drawing.Color]::FromArgb(255, 12, 14, 22)
        $c2 = [System.Drawing.Color]::FromArgb(255, 28, 24, 44)
        $bg = New-Object System.Drawing.Drawing2D.LinearGradientBrush -ArgumentList $rect, $c1, $c2, 65.0
        $g.FillRectangle($bg, $rect)
        $path = New-Object System.Drawing.Drawing2D.GraphicsPath
        $path.AddEllipse(-300, 500, 2500, 1100)
        $glow = New-Object System.Drawing.Drawing2D.PathGradientBrush -ArgumentList $path
        $glow.CenterColor = [System.Drawing.Color]::FromArgb(110, 10, 132, 255)
        $glow.SurroundColors = [System.Drawing.Color[]]@([System.Drawing.Color]::FromArgb(0, 10, 132, 255))
        $g.FillPath($glow, $path)
        $bmp.Save($wallpaper, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $g.Dispose(); $bmp.Dispose()
    }
}

function Restart-Shell {
    Stop-Process -Name explorer -Force -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 3   # beri waktu explorer membangun ulang taskbar dan work area
}

function Start-Dock {
    if (-not (Test-Path $dockExe)) { Write-Output 'win12-dock.exe tidak ditemukan. Kompilasi dulu.'; return }
    if (-not (Get-Process -Name win12-dock -ErrorAction SilentlyContinue)) {
        Start-Process -FilePath $dockExe -WindowStyle Hidden
    }
}

function Stop-Dock {
    Get-Process -Name win12-dock -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}

switch ($Mode) {
    'On' {
        if (Test-Path $state) {
            Write-Output 'State lama ditemukan; nilai asli tidak ditimpa.'
        } else {
            $items = foreach ($t in $targets) {
                $p = Get-ItemProperty -LiteralPath $t.Path -Name $t.Name -ErrorAction SilentlyContinue
                [pscustomobject]@{ Path = $t.Path; Name = $t.Name; Existed = ($null -ne $p); Value = $(if ($p) { $p.($t.Name) } else { $null }) }
            }
            $wp = (Get-ItemProperty -LiteralPath $wallPath -Name Wallpaper -ErrorAction SilentlyContinue).Wallpaper
            $obj = [pscustomobject]@{ Items = @($items); Wallpaper = $wp; Saved = (Get-Date).ToString('s') }
            $obj | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $state -Encoding UTF8
            Write-Output "Nilai asli disimpan ke $state"
        }
        foreach ($t in $targets) {
            if (-not (Test-Path -LiteralPath $t.Path)) { New-Item -Path $t.Path -Force | Out-Null }
            Set-ItemProperty -LiteralPath $t.Path -Name $t.Name -Value $t.Value -Type DWord
        }
        New-DarkWallpaper
        Set-WallpaperNative $wallpaper
        Restart-Shell
        Start-Dock
        Write-Output 'Win12 ON: tema gelap, taskbar tengah, dock aktif.'
    }
    'Off' {
        Stop-Dock
        if (Test-Path $state) {
            $s = Get-Content -LiteralPath $state -Raw -Encoding UTF8 | ConvertFrom-Json
            foreach ($e in $s.Items) {
                if ($e.Existed) {
                    Set-ItemProperty -LiteralPath $e.Path -Name $e.Name -Value ([int]$e.Value) -Type DWord
                } else {
                    Remove-ItemProperty -LiteralPath $e.Path -Name $e.Name -ErrorAction SilentlyContinue
                }
            }
            Set-WallpaperNative ([string]$s.Wallpaper)
            Remove-Item -LiteralPath $state -Force
            Restart-Shell
            Write-Output 'Win12 OFF: pengaturan asli dipulihkan, state dihapus.'
        } else {
            Write-Output 'Tidak ada state file; pengaturan tidak diubah.'
        }
    }
    'Status' {
        $d = Get-Process -Name win12-dock -ErrorAction SilentlyContinue
        if ($d) {
            Write-Output ("Dock   : ON  PID={0}  private={1:N1} MB  working={2:N1} MB" -f $d.Id, ($d.PrivateMemorySize64 / 1MB), ($d.WorkingSet64 / 1MB))
        } else {
            Write-Output 'Dock   : OFF'
        }
        Write-Output ("State  : {0}" -f (Test-Path $state))
        foreach ($t in $targets) {
            $p = Get-ItemProperty -LiteralPath $t.Path -Name $t.Name -ErrorAction SilentlyContinue
            $v = if ($p) { $p.($t.Name) } else { '(tidak ada)' }
            Write-Output ("{0} = {1}" -f $t.Name, $v)
        }
        Write-Output ("Wallpaper = {0}" -f (Get-ItemProperty -LiteralPath $wallPath -Name Wallpaper).Wallpaper)
    }
}
