# Fase 8 Task 1: inventaris diet Windows. BACA SAJA: tidak mengubah registri, layanan, tugas, atau proses.
# Keluaran ringkas. Jalur profil dan nama pengguna disamarkan (%USERPROFILE%, <user>).
$ErrorActionPreference = 'SilentlyContinue'

function Mask([string]$s) {
    if (-not $s) { return '' }
    $s = $s.Replace($env:USERPROFILE, '%USERPROFILE%')
    $s = $s.Replace($env:USERNAME, '<user>')
    return $s
}

function Get-ExePath([string]$cmd) {
    if ($cmd -match '^"([^"]+)"') { return $matches[1] }
    if ($cmd -match '^(.+?\.exe)') { return $matches[1] }
    return $cmd
}

# 1. Proses teratas (memori privat MB). WebView2 dikelompokkan per induk.
Write-Output '== Proses teratas (privat MB)'
$cim = @{}
Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name | ForEach-Object { $cim[[int]$_.ProcessId] = $_ }
$groups = @{}
foreach ($p in Get-Process) {
    $key = $p.ProcessName
    if ($key -eq 'msedgewebview2') {
        $pn = ''
        $self = $cim[[int]$p.Id]
        if ($self) {
            $par = $cim[[int]$self.ParentProcessId]
            if ($par) { $pn = $par.Name }
        }
        $key = 'msedgewebview2 <- ' + $pn
    }
    if (-not $groups.ContainsKey($key)) { $groups[$key] = [pscustomobject]@{ Name = $key; Count = 0; MB = 0.0 } }
    $groups[$key].Count++
    $groups[$key].MB += $p.PrivateMemorySize64 / 1MB
}
$groups.Values | Sort-Object MB -Descending | Select-Object -First 25 | ForEach-Object {
    Write-Output ('{0,8:N1}  x{1,-3} {2}' -f $_.MB, $_.Count, $_.Name)
}

# 2. Entri Run beserta status StartupApproved (aktif/nonaktif; tanpa entri = aktif bawaan)
Write-Output '== Entri Run'
$runKeys = @(
    @{ Hive = 'HKCU'; Run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'; Approved = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run' },
    @{ Hive = 'HKLM'; Run = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Run'; Approved = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run' },
    @{ Hive = 'HKLM32'; Run = 'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run'; Approved = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32' }
)
foreach ($k in $runKeys) {
    $entries = Get-ItemProperty -Path $k.Run
    if (-not $entries) { continue }
    foreach ($prop in $entries.PSObject.Properties) {
        if ($prop.Name -like 'PS*') { continue }
        $bytes = (Get-ItemProperty -Path $k.Approved -Name $prop.Name).($prop.Name)
        $status = 'aktif (bawaan)'
        if ($bytes -is [byte[]] -and $bytes.Length -gt 0) {
            if (($bytes[0] -band 1) -eq 1) { $status = 'nonaktif' } else { $status = 'aktif' }
        }
        Write-Output ('{0} {1} | {2} | {3}' -f $k.Hive, $prop.Name, $status, (Mask ([string]$prop.Value)).Substring(0, [Math]::Min(70, (Mask ([string]$prop.Value)).Length)))
    }
}

# 3. Folder Startup pengguna dan umum (nama berkas saja)
Write-Output '== Folder Startup'
foreach ($d in @("$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Startup", "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\StartUp")) {
    $names = (Get-ChildItem -LiteralPath $d -Force | ForEach-Object { $_.Name }) -join ', '
    Write-Output ('{0}: {1}' -f (Mask $d), $names)
}

# 4. Tugas terjadwal non-Microsoft yang aktif dengan pemicu logon/boot (atau nama yang sudah dikenal)
Write-Output '== Tugas terjadwal (non-Microsoft, aktif)'
Get-ScheduledTask | Where-Object {
    $_.State -ne 'Disabled' -and $_.TaskPath -notlike '\Microsoft\*' -and (
        ($_.Triggers | Where-Object { $_.CimClass.CimClassName -match 'Logon|Boot' }) -or
        ($_.TaskName -match '^(OneDrive|StartCN|StartDVR|AMDRyzenMasterSDKTask)')
    )
} | ForEach-Object {
    $act = (($_.Actions | ForEach-Object { $_.Execute }) -join ' ')
    Write-Output ('{0}{1} | {2} | {3}' -f $_.TaskPath, $_.TaskName, $_.Author, (Mask $act))
}

# 5. Layanan non-Microsoft Automatic (nama, status, penerbit biner)
Write-Output '== Layanan non-Microsoft (Automatic)'
Get-CimInstance Win32_Service -Filter "StartMode='Auto'" | Sort-Object Name | ForEach-Object {
    $path = $_.PathName
    if (-not $path) { return }
    $exe = Get-ExePath $path
    $company = ''
    if (Test-Path -LiteralPath $exe) { $company = (Get-Item -LiteralPath $exe).VersionInfo.CompanyName }
    if ($company -match '^Microsoft') { return }
    Write-Output ('{0} | {1} | {2} | {3}' -f $_.Name, $_.State, $company, (Mask $exe))
} | Select-Object -First 12

# 6. OSD dan S20A: jalur biner dan identitas agar bisa dikenali
Write-Output '== OSD dan S20A (HKLM Run)'
foreach ($n in 'OSD', 'S20A') {
    $cmd = (Get-ItemProperty -Path 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Run' -Name $n).$n
    if (-not $cmd) { Write-Output ($n + ': tidak ada di HKLM Run'); continue }
    $exe = Get-ExePath $cmd
    if (Test-Path -LiteralPath $exe) {
        $vi = (Get-Item -LiteralPath $exe).VersionInfo
        Write-Output ('{0}: {1} | {2} | {3}' -f $n, (Mask $exe), $vi.CompanyName, $vi.FileDescription)
    } else {
        Write-Output ('{0}: biner tidak ditemukan: {1}' -f $n, (Mask $cmd))
    }
}
