# Penjaga sumber daya Windows (padanan "systemd" di Linux): mengatur CPU, RAM, dan GPU
# otomatis saat banyak aplikasi terbuka. Tanpa admin: hanya proses milik akun ini yang diubah.
# Proses sistem ditolak Windows dan dilewati.
#
# Aksi:
#   Status     ringkasan RAM, jumlah jendela, tingkat, status tugas (tidak mengubah apa pun)
#   Scan       proses teratas dan perannya (tidak mengubah apa pun)
#   Test       uji mekanisme pada satu proses dummy milik sendiri, lalu dihentikan
#   Apply      satu putaran penyesuaian (untuk mencoba)
#   Restore    kembalikan semua proses milik akun ini ke default Windows
#   Run        loop terus-menerus (dipakai tugas terjadwal saat logon)
#   Install    daftarkan tugas saat logon untuk akun ini (tanpa admin)
#   Uninstall  hapus tugas, hentikan loop, lalu Restore
# Log: Documents\optimasi-backup\governor-log.txt

param(
    [ValidateSet('Status','Scan','Test','Apply','Restore','Run','Install','Uninstall')]
    [string]$Action = 'Status'
)

$ErrorActionPreference = 'Stop'
$dir   = Join-Path $env:USERPROFILE 'Documents\optimasi-backup'
$log   = Join-Path $dir 'governor-log.txt'
$tugas = 'Andro-Penjaga-Sumber-Daya'
if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir | Out-Null }

$AmbangTekanan = 2.5GB   # RAM tersedia (termasuk standby) di bawah ini = tekanan
$AmbangDarurat = 1.2GB   # di bawah ini = darurat (hanya dicatat; tidak ada proses dihentikan)
$AmbangJendela = 12      # jumlah jendela terbuka yang dianggap "banyak aplikasi"
$TurunSetelah  = 3       # putaran tenang berturut-turut sebelum tingkat diturunkan
$DetikPutaran  = 5
$NamaTingkat   = @('normal','tekanan','darurat')

# Tidak pernah dibatasi (nama proses huruf kecil tanpa .exe)
$Kebal = @('explorer','shellexperiencehost','startmenuexperiencehost','searchhost','textinputhost',
           'applicationframehost','sihost','ctfmon','audiodg','win12shell','suhuaman',
           'robloxplayerbeta','minecraft.windows','powershell','pwsh','conhost','windowsterminal')

$ACCESS    = 0x1600   # PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION
$KELAS_PPT = 4        # ProcessPowerThrottling (EcoQoS)
$KELAS_MEM = 0        # ProcessMemoryPriority
$UK_PPT    = [uint32]12
$UK_MEM    = [uint32]4
$script:Cache      = @{}
$script:Tingkat    = 0
$script:Tenang     = 0
$script:GalatAkhir = ''

$cs = @'
using System;
using System.Runtime.InteropServices;
public struct GovPerf { public uint cb; public IntPtr CommitTotal, CommitLimit, CommitPeak, PhysicalTotal, PhysicalAvailable, SystemCache, KernelTotal, KernelPaged, KernelNonpaged, PageSize; public uint HandleCount, ProcessCount, ThreadCount; }
public struct GovPpt { public uint Version, ControlMask, StateMask; }
public static class GovNative {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
  [DllImport("kernel32.dll", SetLastError=true)] public static extern IntPtr OpenProcess(uint access, bool inherit, uint pid);
  [DllImport("kernel32.dll", SetLastError=true)] public static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll", SetLastError=true, EntryPoint="SetProcessInformation")] public static extern bool SetPpt(IntPtr h, int cls, ref GovPpt info, uint size);
  [DllImport("kernel32.dll", SetLastError=true, EntryPoint="SetProcessInformation")] public static extern bool SetMem(IntPtr h, int cls, ref uint info, uint size);
  [DllImport("kernel32.dll", SetLastError=true, EntryPoint="GetProcessInformation")] public static extern bool GetPpt(IntPtr h, int cls, ref GovPpt info, uint size);
  [DllImport("kernel32.dll", SetLastError=true, EntryPoint="GetProcessInformation")] public static extern bool GetMem(IntPtr h, int cls, ref uint info, uint size);
  [DllImport("psapi.dll", SetLastError=true)] public static extern bool GetPerformanceInfo(ref GovPerf pi, uint cb);
  [DllImport("gdi32.dll")] public static extern int D3DKMTSetProcessSchedulingPriorityClass(IntPtr h, int cls);
  [DllImport("gdi32.dll")] public static extern int D3DKMTGetProcessSchedulingPriorityClass(IntPtr h, ref int cls);
}
'@
if (-not ('GovNative' -as [type])) { Add-Type -TypeDefinition $cs -Language CSharp }

function Write-Log([string]$teks) {
    "$(Get-Date -Format 'yyyy-MM-dd HH:mm:ss') | $teks" | Add-Content -Path $log -Encoding UTF8
}

# RAM tersedia = Standby + Free + Zero (sama dengan yang dihitung Task Manager sebagai "Tersedia")
function Get-Tersedia {
    $pi = New-Object GovPerf
    $pi.cb = [uint32][System.Runtime.InteropServices.Marshal]::SizeOf([type]'GovPerf')
    if (-not [GovNative]::GetPerformanceInfo([ref]$pi, $pi.cb)) { throw 'GetPerformanceInfo gagal' }
    return [int64]$pi.PhysicalAvailable.ToInt64() * [int64]$pi.PageSize.ToInt64()
}

function Get-Jendela {
    return @(Get-Process | Where-Object { $_.Id -gt 4 -and $_.MainWindowHandle -ne [IntPtr]::Zero }).Count
}

function Get-Tingkat([int64]$tersediaB, [int]$jendela) {
    if ($tersediaB -lt $AmbangDarurat) { return 2 }
    if ($tersediaB -lt $AmbangTekanan -or $jendela -ge $AmbangJendela) { return 1 }
    return 0
}

function Get-FgNama {
    $hw = [GovNative]::GetForegroundWindow()
    [uint32]$fp = 0
    [void][GovNative]::GetWindowThreadProcessId($hw, [ref]$fp)
    $p = Get-Process -Id ([int]$fp) -ErrorAction SilentlyContinue
    if ($null -eq $p) { return '' }
    return $p.ProcessName.ToLower()
}

# peran: 'latar' = dibatasi | 'aktif' = fokus/kebal, tidak dibatasi | 'pulih' = kembali ke default Windows
function Set-Keadaan([IntPtr]$h, [string]$peran, [int]$tingkat) {
    $ppt = New-Object GovPpt
    $ppt.Version = 1
    switch ($peran) {
        'latar' { $ppt.ControlMask = 1; $ppt.StateMask = 1; $mem = $(if ($tingkat -ge 1) { 1 } else { 3 }); $gpu = 1 }
        'aktif' { $ppt.ControlMask = 1; $ppt.StateMask = 0; $mem = 5; $gpu = 2 }
        default { $ppt.ControlMask = 0; $ppt.StateMask = 0; $mem = 5; $gpu = 2 }
    }
    [uint32]$m = $mem
    if (-not [GovNative]::SetPpt($h, $KELAS_PPT, [ref]$ppt, $UK_PPT)) { return $false }
    [void][GovNative]::SetMem($h, $KELAS_MEM, [ref]$m, $UK_MEM)
    [void][GovNative]::D3DKMTSetProcessSchedulingPriorityClass($h, $gpu)
    return $true
}

function Get-Baris([IntPtr]$h, [string]$tahap, $set) {
    $ppt = New-Object GovPpt
    $ppt.Version = 1   # wajib diisi saat membaca, jika tidak Windows menolak (ERROR_INVALID_PARAMETER)
    $okP = [GovNative]::GetPpt($h, $KELAS_PPT, [ref]$ppt, $UK_PPT)
    [uint32]$m = 0
    [void][GovNative]::GetMem($h, $KELAS_MEM, [ref]$m, $UK_MEM)
    [int]$g = -1
    $rc = [GovNative]::D3DKMTGetProcessSchedulingPriorityClass($h, [ref]$g)
    $eco = if ($okP) { "$($ppt.ControlMask)/$($ppt.StateMask)" } else { 'gagal' }
    $gpuTeks = if ($rc -eq 0) { [string]$g } else { 'rc=0x{0:X8}' -f $rc }
    [pscustomobject]@{ Tahap = $tahap; Set = $set; EcoQoS = $eco; Memori = $m; GPU = $gpuTeks }
}

function Invoke-Putaran([int]$tingkat) {
    $fgNama = Get-FgNama
    $baru = @{}; $diatur = 0; $ditolak = 0
    foreach ($p in @(Get-Process | Where-Object { $_.Id -gt 4 -and $_.Id -ne $PID })) {
        try { $kunci = "$($p.Id):$($p.StartTime.Ticks)" } catch { continue }
        $nama  = $p.ProcessName.ToLower()
        # Semua proses dengan nama sama dengan jendela fokus dianggap satu aplikasi (mis. proses konten Zen)
        $peran = if ($nama -eq $fgNama -or $Kebal -contains $nama) { 'aktif' } else { 'latar' }
        $cek   = "$peran|$tingkat"
        $baru[$kunci] = $cek
        if ($script:Cache[$kunci] -eq $cek) { continue }
        $h = [GovNative]::OpenProcess($ACCESS, $false, [uint32]$p.Id)
        if ($h -eq [IntPtr]::Zero) { $ditolak++; continue }
        try { if (Set-Keadaan $h $peran $tingkat) { $diatur++ } else { $ditolak++ } }
        finally { [void][GovNative]::CloseHandle($h) }
    }
    $script:Cache = $baru
    return [pscustomobject]@{ Diatur = $diatur; Ditolak = $ditolak }
}

function Invoke-Restore {
    $n = 0
    foreach ($p in @(Get-Process | Where-Object { $_.Id -gt 4 -and $_.Id -ne $PID })) {
        $h = [GovNative]::OpenProcess($ACCESS, $false, [uint32]$p.Id)
        if ($h -eq [IntPtr]::Zero) { continue }
        try { if (Set-Keadaan $h 'pulih' 0) { $n++ } } finally { [void][GovNative]::CloseHandle($h) }
    }
    $script:Cache = @{}
    return $n
}

function Invoke-Status {
    $tersedia = Get-Tersedia
    $jendela  = Get-Jendela
    $t        = Get-Tingkat $tersedia $jendela
    $gb       = [math]::Round($tersedia / 1GB, 2)
    $tk       = Get-ScheduledTask -TaskName $tugas -ErrorAction SilentlyContinue
    $statusTugas = if ($tk) { [string]$tk.State } else { 'belum dipasang' }
    "RAM tersedia (incl. standby): $gb GB"
    "Jendela terbuka            : $jendela (ambang $AmbangJendela)"
    "Tingkat sekarang           : $($NamaTingkat[$t])"
    "Tugas saat logon           : $statusTugas"
    $baris = Get-Content -Path $log -Tail 5 -ErrorAction SilentlyContinue
    if ($baris) { 'Log terakhir:'; $baris }
}

function Invoke-Scan {
    $fgNama = Get-FgNama
    $rows = Get-Process | Where-Object { $_.Id -gt 4 } | Sort-Object PrivateMemorySize64 -Descending | Select-Object -First 25
    $hasil = foreach ($p in $rows) {
        $n = $p.ProcessName.ToLower()
        $mb = [math]::Round($p.PrivateMemorySize64 / 1MB)
        $jw = if ($p.MainWindowHandle -ne [IntPtr]::Zero) { 'ya' } else { '-' }
        $perann = if ($n -eq $fgNama) { 'fokus' } elseif ($Kebal -contains $n) { 'kebal' } else { 'latar' }
        [pscustomobject]@{ Nama = $p.ProcessName; PID = $p.Id; MB = $mb; Jendela = $jw; Peran = $perann }
    }
    $hasil | Format-Table -AutoSize | Out-String -Width 160
}

function Invoke-Uji {
    $dummy = Start-Process -FilePath 'powershell.exe' -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 120' -WindowStyle Hidden -PassThru
    try {
        Start-Sleep -Milliseconds 1500
        $h = [GovNative]::OpenProcess($ACCESS, $false, [uint32]$dummy.Id)
        if ($h -eq [IntPtr]::Zero) { throw 'OpenProcess ditolak untuk proses uji' }
        try {
            $rows = @()
            $rows += Get-Baris $h 'awal' '-'
            $rows += Get-Baris $h 'latar' (Set-Keadaan $h 'latar' 1)
            $rows += Get-Baris $h 'aktif' (Set-Keadaan $h 'aktif' 1)
            $rows += Get-Baris $h 'pulih' (Set-Keadaan $h 'pulih' 1)
            'Harapan: latar 1/1, 1, 1 | aktif 1/0, 5, 2 | pulih 0/0, 5, 2 (EcoQoS, Memori, GPU)'
            $rows | Format-Table -AutoSize | Out-String -Width 160
        } finally { [void][GovNative]::CloseHandle($h) }
    } finally {
        Stop-Process -Id $dummy.Id -Force -ErrorAction SilentlyContinue
    }
}

function Invoke-Run {
    Write-Log "Run mulai (PID $PID)"
    while ($true) {
        try {
            $tersedia = Get-Tersedia
            $jendela  = Get-Jendela
            $mentah   = Get-Tingkat $tersedia $jendela
            $gb       = [math]::Round($tersedia / 1GB, 2)
            if ($mentah -gt $script:Tingkat) {
                $script:Tingkat = $mentah; $script:Tenang = 0
                Write-Log "tingkat naik: $($NamaTingkat[$mentah]) (tersedia $gb GB, jendela $jendela)"
            } elseif ($mentah -lt $script:Tingkat) {
                $script:Tenang++
                if ($script:Tenang -ge $TurunSetelah) {
                    $script:Tingkat = $mentah; $script:Tenang = 0
                    Write-Log "tingkat turun: $($NamaTingkat[$mentah]) (tersedia $gb GB, jendela $jendela)"
                }
            } else { $script:Tenang = 0 }
            [void](Invoke-Putaran $script:Tingkat)
        } catch {
            $pesan = $_.Exception.Message
            if ($pesan -ne $script:GalatAkhir) { Write-Log "galat: $pesan"; $script:GalatAkhir = $pesan }
        }
        Start-Sleep -Seconds $DetikPutaran
    }
}

function Invoke-Install {
    $argumen = "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$PSCommandPath`" -Action Run"
    $aksi    = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument $argumen
    $pemicu  = New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME
    $set     = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
                   -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1) `
                   -MultipleInstances IgnoreNew
    $prin    = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive -RunLevel Limited
    Register-ScheduledTask -TaskName $tugas -Action $aksi -Trigger $pemicu -Settings $set -Principal $prin -Force | Out-Null
    Write-Log "Install: tugas $tugas didaftarkan (akun $env:USERNAME)"
    "Tugas $tugas didaftarkan. Berjalan otomatis saat logon berikutnya; untuk sekarang: Start-ScheduledTask -TaskName $tugas"
}

function Invoke-Uninstall {
    if (Get-ScheduledTask -TaskName $tugas -ErrorAction SilentlyContinue) {
        Unregister-ScheduledTask -TaskName $tugas -Confirm:$false
    }
    Get-CimInstance Win32_Process -Filter "Name = 'powershell.exe'" |
        Where-Object { $_.CommandLine -like '*ram-governor.ps1*-Action Run*' } |
        ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    $n = Invoke-Restore
    Write-Log "Uninstall: tugas dihapus, loop dihentikan, $n proses dikembalikan"
    "Tugas dihapus, loop dihentikan, $n proses dikembalikan ke default."
}

switch ($Action) {
    'Status'    { Invoke-Status }
    'Scan'      { Invoke-Scan }
    'Test'      { Invoke-Uji }
    'Apply'     {
        $t = Get-Tingkat (Get-Tersedia) (Get-Jendela)
        $r = Invoke-Putaran $t
        "Tingkat: $($NamaTingkat[$t]) | diatur: $($r.Diatur) | ditolak/dilewati: $($r.Ditolak)"
    }
    'Restore'   { "Dikembalikan: $(Invoke-Restore) proses"; Write-Log 'Restore manual' }
    'Run'       { Invoke-Run }
    'Install'   { Invoke-Install }
    'Uninstall' { Invoke-Uninstall }
}
