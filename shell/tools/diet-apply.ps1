# Fase 8 Task 2: aksi diet yang bisa dibatalkan.
# Pemakaian: .\diet-apply.ps1 -Item <nama|all> -Action Status|Apply|Undo [-Confirmed]
#   Status : baca saja, tidak menulis apa pun. "-Item all" hanya untuk Status.
#   Apply  : menerapkan satu butir. Dijalankan pengguna sendiri setelah menyetujui butir itu.
#   Undo   : mengembalikan keadaan lama dari cadangan HKCU:\Software\Win12Shell\Diet\<nama>.
#   -Confirmed : wajib untuk Apply pada googledrive (keputusan pengguna belum ada) dan suspended-apps (menghentikan proses).
# Tidak menghapus berkas atau aplikasi. Autostart dimatikan lewat StartupApproved (entri tidak dihapus);
# tugas dimatikan lewat Disable-ScheduledTask. Butir admin (radeon, ryzenmaster) berhenti bila tidak elevated.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Item,
    [ValidateSet('Status', 'Apply', 'Undo')][string]$Action = 'Status',
    [switch]$Confirmed
)
$ErrorActionPreference = 'Stop'

$PlanLog       = Join-Path (Split-Path -Parent $PSScriptRoot) 'docs\plans\diet-status.md'
$BackupRoot    = 'HKCU:\Software\Win12Shell\Diet'
$RunKey        = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$ApprovedKey   = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
$SearchKey     = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Search'
$DisabledBytes = [byte[]](0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)
$AllItems      = @('radeon', 'ryzenmaster', 'searchhost-normal', 'roblox-run', 'edge-autolaunch', 'googledrive',
                   'crossdevice', 'onedrive', 'suspended-apps', 'osd', 's20a', 'defender-exclusions')
$AdminItems    = @('radeon', 'ryzenmaster')
$ConfirmItems  = @('googledrive', 'suspended-apps')
# Proses yang dipantau untuk MB privat sebelum aksi
$ProcMap = @{
    'radeon'            = @('RadeonSoftware', 'AMDRSSrcExt')
    'searchhost-normal' = @('SearchHost')
    'roblox-run'        = @('RobloxPlayerBeta')
    'edge-autolaunch'   = @('msedge')
    'googledrive'       = @('GoogleDriveFS')
    'crossdevice'       = @('CrossDeviceService')
    'onedrive'          = @('OneDrive', 'OneDrive.Sync.Service')
    'suspended-apps'    = @('SystemSettings', 'Video.UI')
}

function Test-Admin {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    $wp = New-Object Security.Principal.WindowsPrincipal -ArgumentList $id
    return $wp.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Get-MB([string]$name) {
    if (-not $ProcMap.ContainsKey($name)) { return $null }
    $sum = 0.0
    foreach ($pn in $ProcMap[$name]) {
        foreach ($p in @(Get-Process -Name $pn -ErrorAction SilentlyContinue)) { $sum += $p.PrivateMemorySize64 / 1MB }
    }
    return [math]::Round($sum, 1)
}

function Write-Log([string]$name, [string]$act, [string]$result, $mb) {
    $mbText = if ($null -eq $mb) { '-' } else { [string]$mb }
    $line = '- {0} | {1} | {2} | {3} | MB sebelum: {4}' -f (Get-Date -Format 'yyyy-MM-dd HH:mm'), $name, $act, $result, $mbText
    [IO.File]::AppendAllText($PlanLog, $line + "`r`n", (New-Object Text.UTF8Encoding($false)))
}

# Cadangan: satu nilai per properti di HKCU:\Software\Win12Shell\Diet\<nama>. Cadangan pertama tidak ditimpa
# karena Apply yang kedua melihat keadaan sudah nonaktif dan berhenti.
function Get-Backup([string]$name, [string]$prop) {
    $k = "$BackupRoot\$name"
    if (-not (Test-Path -LiteralPath $k)) { return $null }
    $p = (Get-ItemProperty -LiteralPath $k).PSObject.Properties[$prop]
    if ($null -eq $p) { return $null }
    return [string]$p.Value
}

function Set-Backup([string]$name, [string]$prop, [string]$value) {
    $k = "$BackupRoot\$name"
    if (-not (Test-Path -LiteralPath $k)) { New-Item -Path $k -Force | Out-Null }
    New-ItemProperty -LiteralPath $k -Name $prop -Value $value -PropertyType String -Force | Out-Null
}

function Remove-Backup([string]$name, [string]$prop) {
    $k = "$BackupRoot\$name"
    if (Test-Path -LiteralPath $k) { Remove-ItemProperty -LiteralPath $k -Name $prop -ErrorAction SilentlyContinue }
}

# StartupApproved: byte pertama 0x03 (ganjil) = nonaktif; 0x02 atau tanpa entri = aktif.
function Get-Approved([string]$valueName) {
    if (-not (Test-Path -LiteralPath $ApprovedKey)) { return $null }
    $p = (Get-ItemProperty -LiteralPath $ApprovedKey).PSObject.Properties[$valueName]
    if ($null -eq $p) { return $null }
    return ,[byte[]]$p.Value
}

function Set-Approved([string]$valueName, [byte[]]$bytes) {
    if (-not (Test-Path -LiteralPath $ApprovedKey)) { New-Item -Path $ApprovedKey -Force | Out-Null }
    New-ItemProperty -LiteralPath $ApprovedKey -Name $valueName -Value $bytes -PropertyType Binary -Force | Out-Null
}

function Remove-Approved([string]$valueName) {
    if (Test-Path -LiteralPath $ApprovedKey) { Remove-ItemProperty -LiteralPath $ApprovedKey -Name $valueName -ErrorAction SilentlyContinue }
}

function Test-Disabled($bytes) {
    return ($null -ne $bytes -and $bytes.Length -gt 0 -and (($bytes[0] -band 1) -eq 1))
}

function Get-StateWord($bytes) {
    if ($null -eq $bytes) { return 'aktif (bawaan, tanpa entri)' }
    if (Test-Disabled $bytes) { return 'nonaktif' }
    return 'aktif'
}

function Get-HexText($bytes) {
    if ($null -eq $bytes) { return 'Absent' }
    return (($bytes | ForEach-Object { '{0:X2}' -f $_ }) -join ' ')
}

function Get-BytesFromHex([string]$text) {
    return ,[byte[]](($text -split ' ') | ForEach-Object { [Convert]::ToByte($_, 16) })
}

function Get-RunNames([string]$pattern) {
    if (-not (Test-Path -LiteralPath $RunKey)) { return @() }
    $props = (Get-ItemProperty -LiteralPath $RunKey).PSObject.Properties
    return @($props | Where-Object { $_.Name -like $pattern } | ForEach-Object { $_.Name })
}

# Tugas terjadwal di root (\). Apply: catat keadaan lama lalu Disable. Undo: Enable bila keadaan lama bukan Disabled.
function Invoke-Tasks([string]$name, [string]$act, $tasks) {
    $out = @()
    foreach ($tn in $tasks) {
        $task = Get-ScheduledTask -TaskPath '\' -TaskName $tn -ErrorAction SilentlyContinue
        if (-not $task) { $out += "$tn tidak ada"; continue }
        $state = [string]$task.State
        if ($act -eq 'Status') { $out += "$tn = $state"; continue }
        if ($act -eq 'Apply') {
            if ($state -eq 'Disabled') { $out += "$tn sudah nonaktif"; continue }
            Set-Backup $name "task:$tn" $state
            Disable-ScheduledTask -TaskPath '\' -TaskName $tn | Out-Null
            $out += "$tn nonaktif (keadaan lama: $state)"
            continue
        }
        $saved = Get-Backup $name "task:$tn"
        if ($null -eq $saved) { $out += "$tn tidak ada cadangan"; continue }
        if ($saved -ne 'Disabled') { Enable-ScheduledTask -TaskPath '\' -TaskName $tn | Out-Null }
        Remove-Backup $name "task:$tn"
        $out += "$tn dikembalikan ke $saved"
    }
    return ($out -join '; ')
}

# Kotak pencarian taskbar: SearchboxTaskbarMode = 0 menyembunyikannya (eksperimen, batalkan bila tidak berefek).
function Invoke-Search([string]$name, [string]$act) {
    $cur = $null
    if (Test-Path -LiteralPath $SearchKey) {
        $p = (Get-ItemProperty -LiteralPath $SearchKey).PSObject.Properties['SearchboxTaskbarMode']
        if ($null -ne $p) { $cur = [string]$p.Value }
    }
    $curText = if ($null -eq $cur) { 'Absent' } else { $cur }
    if ($act -eq 'Status') { return "SearchboxTaskbarMode = $curText (0 = kotak pencarian taskbar disembunyikan)" }
    if ($act -eq 'Apply') {
        if ($cur -eq '0') { return 'sudah 0' }
        Set-Backup $name 'SearchboxTaskbarMode' $curText
        if (-not (Test-Path -LiteralPath $SearchKey)) { New-Item -Path $SearchKey -Force | Out-Null }
        New-ItemProperty -LiteralPath $SearchKey -Name 'SearchboxTaskbarMode' -Value 0 -PropertyType DWord -Force | Out-Null
        return "SearchboxTaskbarMode = 0 (keadaan lama: $curText)"
    }
    $saved = Get-Backup $name 'SearchboxTaskbarMode'
    if ($null -eq $saved) { return 'tidak ada cadangan' }
    if ($saved -eq 'Absent') {
        Remove-ItemProperty -LiteralPath $SearchKey -Name 'SearchboxTaskbarMode' -ErrorAction SilentlyContinue
    } else {
        New-ItemProperty -LiteralPath $SearchKey -Name 'SearchboxTaskbarMode' -Value ([int]$saved) -PropertyType DWord -Force | Out-Null
    }
    Remove-Backup $name 'SearchboxTaskbarMode'
    return "SearchboxTaskbarMode dikembalikan ke $saved"
}

# Autostart lewat StartupApproved. Entri Run tidak dihapus. Pola cocok dengan nama nilai di HKCU Run.
function Invoke-RunValues([string]$name, [string]$act, [string]$pattern) {
    $names = Get-RunNames $pattern
    if ($names.Count -eq 0) { return 'entri Run tidak ada' }
    $out = @()
    foreach ($n in $names) {
        $cur = Get-Approved $n
        $prop = "approved:$n"
        if ($act -eq 'Status') { $out += "$n = $(Get-StateWord $cur)"; continue }
        if ($act -eq 'Apply') {
            if (Test-Disabled $cur) { $out += "$n sudah nonaktif"; continue }
            Set-Backup $name $prop (Get-HexText $cur)
            Set-Approved $n $DisabledBytes
            $out += "$n nonaktif (keadaan lama: $(Get-StateWord $cur))"
            continue
        }
        $saved = Get-Backup $name $prop
        if ($null -eq $saved) { $out += "$n tidak ada cadangan"; continue }
        if ($saved -eq 'Absent') { Remove-Approved $n } else { Set-Approved $n (Get-BytesFromHex $saved) }
        Remove-Backup $name $prop
        $out += "$n dikembalikan"
    }
    return ($out -join '; ')
}

# Menghentikan Pengaturan dan Film & TV yang tersuspensi. Hanya dengan -Confirmed (diatur di main).
# Undo tidak otomatis: aplikasi dibuka lagi secara manual.
function Invoke-Suspended([string]$act) {
    $running = @(Get-Process -Name 'SystemSettings', 'Video.UI' -ErrorAction SilentlyContinue)
    if ($act -eq 'Status') {
        if ($running.Count -eq 0) { return 'tidak berjalan' }
        return 'berjalan: ' + (($running | ForEach-Object { $_.ProcessName } | Sort-Object -Unique) -join ', ')
    }
    if ($act -eq 'Apply') {
        if ($running.Count -eq 0) { return 'tidak ada yang berjalan' }
        $names = (($running | ForEach-Object { $_.ProcessName } | Sort-Object -Unique) -join ', ')
        $running | Stop-Process -Force -Confirm:$false -ErrorAction SilentlyContinue
        return "dihentikan: $names"
    }
    return 'tidak ada cadangan; buka lagi Pengaturan atau Film & TV secara manual'
}

# Butir yang belum dikenali (OSD, S20A): hanya status. Apply/Undo tidak mengubah apa pun.
function Invoke-Unknown([string]$name, [string]$act) {
    if ($act -ne 'Status') { return 'belum dikenali; tidak diubah (tentukan setelah biner dikenali)' }
    $run = Get-ItemProperty -LiteralPath 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
    $ada = if ($run -and $null -ne $run.PSObject.Properties[$name]) { 'ada' } else { 'tidak ada' }
    return "entri HKLM Run $ada; belum dikenali, tidak diubah"
}

function Invoke-Butir([string]$name, [string]$act) {
    switch ($name) {
        'radeon'              { return Invoke-Tasks $name $act @('StartCN', 'StartDVR') }
        'ryzenmaster'         { return Invoke-Tasks $name $act @('AMDRyzenMasterSDKTask') }
        'searchhost-normal'   { return Invoke-Search $name $act }
        'roblox-run'          { return Invoke-RunValues $name $act 'RobloxPlayerBeta' }
        'edge-autolaunch'     { return Invoke-RunValues $name $act 'MicrosoftEdgeAutoLaunch_*' }
        'googledrive'         { return Invoke-RunValues $name $act 'GoogleDriveFS' }
        'crossdevice'         { return 'aksi di UI: Pengaturan > Bluetooth & perangkat > Perangkat seluler (tidak diotomatisasi)' }
        'onedrive'            { return 'tidak disarankan; tidak ada aksi otomatis' }
        'suspended-apps'      { return Invoke-Suspended $act }
        'osd'                 { return Invoke-Unknown $name $act }
        's20a'                { return Invoke-Unknown $name $act }
        'defender-exclusions' { return 'opsional; tidak diimplementasikan (menyentuh Defender, di luar izin)' }
    }
}

# ---- main
if ($Item -eq 'all') {
    if ($Action -ne 'Status') { Write-Output 'Untuk -Item all hanya -Action Status yang diizinkan.'; exit 2 }
    $targets = $AllItems
} elseif ($AllItems -contains $Item) {
    $targets = @($Item)
} else {
    Write-Output "Butir tidak dikenal: $Item"; exit 2
}

foreach ($t in $targets) {
    if ($Action -ne 'Status' -and ($AdminItems -contains $t) -and -not (Test-Admin)) {
        Write-Output ("[{0}] Jalankan sebagai administrator. Tidak ada yang diubah." -f $t); continue
    }
    if ($Action -eq 'Apply' -and ($ConfirmItems -contains $t) -and -not $Confirmed) {
        Write-Output ("[{0}] Butuh -Confirmed: butir ini menunggu persetujuan pengguna. Tidak ada yang diubah." -f $t); continue
    }
    $mb = Get-MB $t
    $res = Invoke-Butir $t $Action
    $mbText = if ($null -eq $mb) { '' } else { " | MB privat: $mb" }
    Write-Output ("[{0}] {1}: {2}{3}" -f $t, $Action, $res, $mbText)
    if ($Action -ne 'Status') { Write-Log $t $Action $res $mb }
}
