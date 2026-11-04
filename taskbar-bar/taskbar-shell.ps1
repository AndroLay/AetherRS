# taskbar-shell.ps1 - nyalakan / matikan bar custom taskbar (taskbar-bar-c.exe, Win32 native).
# Pakai:
#   powershell -NoProfile -ExecutionPolicy Bypass -File taskbar-shell.ps1 -Mode On
#   powershell -NoProfile -ExecutionPolicy Bypass -File taskbar-shell.ps1 -Mode Off
#   powershell -NoProfile -ExecutionPolicy Bypass -File taskbar-shell.ps1 -Mode Status
# On     : jalankan taskbar-bar-c.exe (bar, dock, panel widget). Versi .NET lama (taskbar-bar.exe) dihentikan bila masih jalan.
# Off    : hentikan proses. AppBar melepas area atas secara otomatis, work area kembali penuh.
# Catatan: tidak mengubah pengaturan registry. Untuk taskbar/ikon desktop pakai desktop-look.ps1.

param([ValidateSet('On', 'Off', 'Status')][string]$Mode = 'Status')

$ErrorActionPreference = 'Stop'
$exe    = Join-Path $PSScriptRoot 'taskbar-bar-c.exe'
$name   = 'taskbar-bar-c'
$legacy = 'taskbar-bar'

function Get-Bar { Get-Process -Name $name -ErrorAction SilentlyContinue }

if ($Mode -eq 'Status') {
    $p = Get-Bar
    if ($p) { 'Status: ON  (PID {0}, private {1:N1} MB)' -f $p.Id, ($p.PrivateMemorySize64 / 1MB) }
    else    { 'Status: OFF' }
    return
}

if ($Mode -eq 'Off') {
    Get-Process -Name $legacy -ErrorAction SilentlyContinue | Stop-Process -Force
    Get-Bar | Stop-Process -Force
    Start-Sleep -Milliseconds 300
    'Selesai: Off'
    return
}

if ($Mode -eq 'On') {
    if (-not (Test-Path $exe)) { throw "Tidak ditemukan: $exe" }
    Get-Process -Name $legacy -ErrorAction SilentlyContinue | Stop-Process -Force
    if (Get-Bar) { 'Sudah berjalan.'; return }
    Start-Process -FilePath $exe | Out-Null
    Start-Sleep -Milliseconds 800
    if (-not (Get-Bar)) { throw 'Gagal menjalankan taskbar-bar-c.exe' }
    'Selesai: On'
}
