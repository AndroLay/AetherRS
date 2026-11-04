# desktop-look.ps1 - toggle pengaturan native custom taskbar (taskbar + ikon desktop).
# Pakai:
#   powershell -NoProfile -ExecutionPolicy Bypass -File desktop-look.ps1 -Mode On
#   powershell -NoProfile -ExecutionPolicy Bypass -File desktop-look.ps1 -Mode Off
#   powershell -NoProfile -ExecutionPolicy Bypass -File desktop-look.ps1 -Mode Status
# On     : simpan nilai lama ke desktop-look-state.json (hanya saat pertama kali), lalu terapkan.
# Off    : kembalikan nilai lama dari desktop-look-state.json, lalu hapus file state.
# Catatan: explorer.exe di-restart agar perubahan langsung terlihat; jendela File Explorer yang terbuka akan tertutup.

param([ValidateSet('On', 'Off', 'Status')][string]$Mode = 'Status')

$ErrorActionPreference = 'Stop'
$stateFile = Join-Path $PSScriptRoot 'desktop-look-state.json'
$adv  = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced'
$srch = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Search'
$nsp  = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\HideDesktopIcons\NewStartPanel'
$gagal = @()

$changes = @(
    [pscustomobject]@{ Path = $adv;  Name = 'TaskbarDa';                              On = 0 }  # sembunyikan tombol Widgets
    [pscustomobject]@{ Path = $adv;  Name = 'TaskbarMn';                              On = 0 }  # sembunyikan tombol Chat
    # SearchboxTaskbarMode dan HideIcons sengaja tidak dikelola lagi: diatur pengguna lewat Settings/klik kanan desktop.
    [pscustomobject]@{ Path = $nsp;  Name = '{20D04FE0-3AEA-1069-A2D8-08002B30309D}'; On = 0 }  # This PC
    [pscustomobject]@{ Path = $nsp;  Name = '{59031a47-3f72-44a7-89c5-5595fe6b30ee}'; On = 0 }  # Home (folder user)
    [pscustomobject]@{ Path = $nsp;  Name = '{645FF040-5081-101B-9F08-00AA002F954E}'; On = 0 }  # Recycle Bin
)

function Get-Current($c) {
    $item = Get-ItemProperty -Path $c.Path -Name $c.Name -ErrorAction SilentlyContinue
    if ($null -eq $item) { return [pscustomobject]@{ Existed = $false; Value = $null } }
    return [pscustomobject]@{ Existed = $true; Value = $item.($c.Name) }
}

if ($Mode -eq 'Status') {
    foreach ($c in $changes) {
        $cur = Get-Current $c
        $shown = if ($cur.Existed) { $cur.Value } else { '(tidak ada)' }
        '{0,-42} {1}' -f $c.Name, $shown
    }
    if (Test-Path $stateFile) { 'Status: ON (state lama tersimpan)' } else { 'Status: OFF' }
    return
}

if ($Mode -eq 'On') {
    if (-not (Test-Path $stateFile)) {
        $saved = foreach ($c in $changes) {
            $cur = Get-Current $c
            [pscustomobject]@{ Path = $c.Path; Name = $c.Name; Existed = $cur.Existed; Value = $cur.Value }
        }
        ConvertTo-Json -InputObject @($saved) -Depth 3 | Set-Content -Path $stateFile -Encoding utf8
    }
    foreach ($c in $changes) {
        try {
            if (-not (Test-Path $c.Path)) { New-Item -Path $c.Path -Force | Out-Null }
            Set-ItemProperty -Path $c.Path -Name $c.Name -Value $c.On -Type DWord -ErrorAction Stop
        } catch {
            $gagal += $c.Name
        }
    }
}

if ($Mode -eq 'Off') {
    if (-not (Test-Path $stateFile)) { 'Tidak ada state tersimpan; tidak ada yang dikembalikan.'; return }
    $saved = Get-Content -Path $stateFile -Raw | ConvertFrom-Json
    foreach ($s in $saved) {
        try {
            if ($s.Existed) {
                Set-ItemProperty -Path $s.Path -Name $s.Name -Value ([int]$s.Value) -Type DWord -ErrorAction Stop
            } else {
                Remove-ItemProperty -Path $s.Path -Name $s.Name -ErrorAction SilentlyContinue
            }
        } catch {
            $gagal += $s.Name
        }
    }
    Remove-Item -Path $stateFile -Force
}

Stop-Process -Name explorer -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 800
if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer.exe }
"Selesai: $Mode"
if ($gagal) {
    "Dilewati (ditolak sistem): " + ($gagal -join ', ')
    "Atur manual: Settings > Personalization > Taskbar > matikan 'Widgets' (dan Chat bila perlu)."
}
