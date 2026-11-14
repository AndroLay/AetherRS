# HAGS (Hardware-accelerated GPU scheduling) - Status / Apply / Undo
# Apply dan Undo butuh PowerShell sebagai Administrator. Status tidak butuh admin.
# Cadangan keadaan awal: Documents\optimasi-backup\hags-backup.json
# Log: Documents\optimasi-backup\hags-log.txt
# Setelah Apply/Undo, restart Windows agar berlaku.

param(
    [ValidateSet('Status','Apply','Undo')]
    [string]$Action = 'Status'
)

$ErrorActionPreference = 'Stop'
$key  = 'HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers'
$name = 'HwSchMode'
$dir  = Join-Path $env:USERPROFILE 'Documents\optimasi-backup'
$bak  = Join-Path $dir 'hags-backup.json'
$log  = Join-Path $dir 'hags-log.txt'

if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir | Out-Null }

function Test-Admin {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    return ([Security.Principal.WindowsPrincipal]$id).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Get-Nilai {
    $p = Get-ItemProperty -Path $key -Name $name -ErrorAction SilentlyContinue
    if ($null -eq $p) { return $null }
    return $p.$name
}

function Write-Log([string]$teks) {
    "$(Get-Date -Format 'yyyy-MM-dd HH:mm') | $teks" | Add-Content -Path $log -Encoding UTF8
}

$now   = Get-Nilai
$build = (Get-CimInstance Win32_OperatingSystem).BuildNumber
$drv   = (Get-CimInstance Win32_VideoController | Select-Object -First 1).DriverVersion

if ($Action -eq 'Status') {
    $tampil = if ($null -eq $now) { 'tidak ada (default = mati)' } else { $now }
    "HwSchMode saat ini : $tampil  (2 = aktif)"
    "Build Windows      : $build  (HAGS butuh >= 19041)"
    "Driver GPU         : $drv"
    return
}

if (-not (Test-Admin)) {
    throw 'Jalankan dari PowerShell sebagai Administrator, lalu ulangi perintah ini.'
}

if ($Action -eq 'Apply') {
    if ($now -eq 2) {
        'HAGS sudah aktif (HwSchMode = 2). Tidak ada perubahan.'
        Write-Log 'Apply: sudah aktif, tidak diubah'
        return
    }
    if (-not (Test-Path $bak)) {
        [pscustomobject]@{ ada = ($null -ne $now); nilai = $now } | ConvertTo-Json | Set-Content -Path $bak -Encoding UTF8
    }
    Set-ItemProperty -Path $key -Name $name -Value 2 -Type DWord
    "HwSchMode = 2 (aktif). Restart Windows agar berlaku."
    Write-Log "Apply: HwSchMode $(if ($null -eq $now) {'(tidak ada)'} else {$now}) -> 2"
    return
}

if ($Action -eq 'Undo') {
    if (-not (Test-Path $bak)) {
        throw 'Cadangan tidak ditemukan. Keadaan awal tidak diketahui, jadi tidak ada yang diubah.'
    }
    $b = Get-Content -Path $bak -Raw | ConvertFrom-Json
    if ($b.ada) {
        Set-ItemProperty -Path $key -Name $name -Value ([int]$b.nilai) -Type DWord
    } else {
        Remove-ItemProperty -Path $key -Name $name -ErrorAction SilentlyContinue
    }
    Remove-Item -Path $bak
    'Dikembalikan ke keadaan awal. Restart Windows agar berlaku.'
    Write-Log "Undo: dikembalikan (ada=$($b.ada), nilai=$($b.nilai))"
}
