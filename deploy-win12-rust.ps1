# deploy-win12-rust.ps1 - build release AetherRS ke folder TEMP, hentikan shell lama
# lewat --exit (tanpa paksa), salin ke folder pasang, lalu jalankan shell baru.
#
# Perbedaan dari versi C++:
#  - build lewat cargo (keluaran ke TEMP\win12build-rust);
#  - tanpa Stop-Process;
#  - win12guard.exe tidak dipasang, hanya proses guard lama yang ditunggu berhenti.
#
# Cara pakai:
#   powershell -NoProfile -ExecutionPolicy Bypass -File "C:\Users\andro\Pictures\win12-shell-rust\deploy-win12-rust.ps1"
#   -SkipBuild   : pasang build yang sudah ada di folder TEMP tanpa cargo build.
#   -InstallDir  : folder tempat exe Rust dipasang. Default: win12-shell-rust\install (terpisah dari folder C++).
#                  Skrip ini hanya mengelola proses dari folder pasang itu; bila build C++ masih berjalan dari
#                  folder lain, skrip berhenti tanpa menyentuh apa pun dan meminta Anda menutupnya dulu.
# -Shell: jalankan shell baru dengan --shell (mode shell penuh) walau win12boot belum berjalan.
# Syarat: Progman (desktop Explorer) sudah tidak ada; --shell diabaikan bila masih ada.
param(
    [switch]$SkipBuild,
    [switch]$Shell,
    [string]$InstallDir = 'C:\Users\andro\Pictures\win12-shell-rust\install',
    [int]$KeepBackups = 5,
    [switch]$RestorePoint
)

$ErrorActionPreference = 'Stop'
$proj      = 'C:\Users\andro\Pictures\win12-shell-rust'
$dir       = $InstallDir
$src       = Join-Path $env:TEMP 'win12build-rust'
$ts        = Get-Date -Format 'yyyyMMdd-HHmmss'
$shellPath = Join-Path $dir 'win12shell.exe'
$newShell  = Join-Path $src 'win12shell.exe'
$bootPath  = Join-Path $dir 'win12boot.exe'
$newBoot   = Join-Path $src 'win12boot.exe'
$filesPath = Join-Path $dir 'win12files.exe'
$newFiles  = Join-Path $src 'win12files.exe'
$setPath   = Join-Path $dir 'aethersettings.exe'
$newSet    = Join-Path $src 'aethersettings.exe'
# AetherRS replacements for Windows apps (installed side by side; each can be switched off in AetherRS Settings).
$appExes   = @('aethertaskmgr.exe', 'aetherphotos.exe', 'aethermedia.exe')
$ourKey    = 'HKCU:\Software\Win12Shell'
$stage     = 'awal'
# Mode shell penuh: win12boot.exe adalah shell login dan menjalankan "win12shell.exe --shell".
$pasangPrefix = [System.IO.Path]::GetFullPath($dir).TrimEnd('\') + '\'
$shellMode = @(Get-CimInstance Win32_Process -Filter "Name='win12boot.exe'" -ErrorAction SilentlyContinue | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($pasangPrefix, [System.StringComparison]::OrdinalIgnoreCase) }).Count -gt 0

# Penanda deploy: registri + berkas install\updating.flag (win12boot membaca keduanya sebagai cadangan).
$updFlag = Join-Path $dir 'updating.flag'
function Set-Updating {
    if (-not (Test-Path $ourKey)) { New-Item -Path $ourKey -Force | Out-Null }
    Set-ItemProperty -LiteralPath $ourKey -Name Updating -Value 1 -Type DWord
    Set-Content -LiteralPath $updFlag -Value (Get-Date -Format o) -Encoding ascii
}
function Clear-Updating {
    Remove-ItemProperty -LiteralPath $ourKey -Name Updating -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $updFlag -Force -ErrorAction SilentlyContinue
}

Add-Type -Name Native -Namespace W12 -MemberDefinition '[System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)] public static extern IntPtr FindWindow(string lpClassName, string lpWindowName);'

function Get-Win12 {
    # Hanya proses dari folder pasang Rust ($pasangPrefix); build C++ di folder lain tidak disentuh.
    @(Get-CimInstance Win32_Process -Filter "Name='win12shell.exe' OR Name='win12guard.exe'" | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($pasangPrefix, [System.StringComparison]::OrdinalIgnoreCase) })
}

function Get-Win12Asing {
    # Proses Win12 (shell, guard, boot) yang BUKAN dari folder pasang ini, termasuk yang path-nya tidak terbaca.
    @(Get-CimInstance Win32_Process -Filter "Name='win12shell.exe' OR Name='win12guard.exe' OR Name='win12boot.exe'" | Where-Object { -not ($_.ExecutablePath -and $_.ExecutablePath.StartsWith($pasangPrefix, [System.StringComparison]::OrdinalIgnoreCase)) })
}

function Wait-Until([scriptblock]$cond, [int]$maxMs) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($true) {
        if (& $cond) { return $true }
        if ($sw.ElapsedMilliseconds -ge $maxMs) { return $false }
        Start-Sleep -Milliseconds 300
    }
}

try {
    # 1. Bangun ke folder TEMP. Shell lama belum disentuh pada tahap ini.
    $stage = 'build'
    if (-not $SkipBuild) {
        'Membangun (cargo build --release -j 2) ...'
        New-Item -ItemType Directory -Force -Path $src | Out-Null
        $env:Path = 'C:\msys64\ucrt64\bin;' + $env:Path
        $cargoLog = Join-Path $env:TEMP 'w12_release_build.log'
        Push-Location $proj
        try {
            cmd /c "cargo build --release -j 2 --bins > $cargoLog 2>&1"
            if ($LASTEXITCODE -ne 0) { throw "cargo build --release gagal. Lihat $cargoLog" }
        }
        finally { Pop-Location }
        foreach ($n in @('win12shell.exe', 'win12boot.exe', 'win12files.exe', 'aethersettings.exe') + $appExes) {
            Copy-Item (Join-Path $proj "target\release\$n") (Join-Path $src $n) -Force
        }
        $warn = @(Select-String -Path $cargoLog -Pattern '^warning' -ErrorAction SilentlyContinue).Count
        "Build OK (peringatan kompiler: $warn). Log: $cargoLog"
    }
    # Sumber kebenaran adalah target\release. Salinan TEMP selalu diambil ulang dari sana, agar build lama
    # di TEMP tidak pernah ikut terpasang (sebelumnya -SkipBuild memakai TEMP apa adanya).
    foreach ($n in @('win12shell.exe', 'win12boot.exe', 'win12files.exe', 'aethersettings.exe') + $appExes) {
        $fromTarget = Join-Path $proj "target\release\$n"
        if (Test-Path $fromTarget) { Copy-Item $fromTarget (Join-Path $src $n) -Force }
    }

    # 2. Periksa build di TEMP ada dan tidak lebih lama daripada kode sumber.
    $stage = 'cek build'
    foreach ($p in @($newShell, $newBoot, $newFiles)) {
        if (-not (Test-Path $p)) { throw "Build tidak ditemukan: $p. Jalankan tanpa -SkipBuild." }
    }
    # Semua bin harus tidak lebih lama daripada sumber terbaru (src termasuk aset, Cargo.toml, Cargo.lock, resource).
    $srcList = @(Get-ChildItem -Path (Join-Path $proj 'src') -Recurse -File | ForEach-Object { $_.FullName })
    $srcList += @(
        (Join-Path $proj 'build.rs'),
        (Join-Path $proj 'Cargo.toml'),
        (Join-Path $proj 'Cargo.lock'),
        (Join-Path $proj 'win12shell.rc'),
        (Join-Path $proj 'win12shell.manifest')
    )
    $srcList = @($srcList | Where-Object { Test-Path $_ })
    $tSrc = @($srcList | ForEach-Object { (Get-Item $_).LastWriteTime } | Sort-Object | Select-Object -Last 1)[0]
    # Hanya untuk -SkipBuild: setelah cargo build, bin yang tidak di-link ulang (sumbernya tidak berubah) memang
    # lebih lama daripada sumber terbaru, tetapi tetap mutakhir menurut cargo (2026-11-19: salah tolak).
    if ($SkipBuild) {
        foreach ($p in @($newShell, $newBoot, $newFiles)) {
            if ((Get-Item $p).LastWriteTime -lt $tSrc) { throw "$(Split-Path $p -Leaf) di TEMP lebih lama daripada sumber. Jalankan tanpa -SkipBuild." }
        }
    }
    $hashShell = (Get-FileHash $newShell -Algorithm SHA256).Hash
    $hashBoot  = (Get-FileHash $newBoot -Algorithm SHA256).Hash
    $hashFiles = (Get-FileHash $newFiles -Algorithm SHA256).Hash
    "Siap dipasang: shell $($hashShell.Substring(0,16)), boot $($hashBoot.Substring(0,16)), files $($hashFiles.Substring(0,16))"

    # 2b. Tolak bila ada shell/guard/boot dari folder lain (mis. build C++) yang masih berjalan. Dicek sebelum
    #     flag Updating ditulis, jadi berhenti di sini tidak meninggalkan state. Skrip ini tidak menutup proses itu.
    $asing = @(Get-Win12Asing)
    if ($asing.Count -gt 0) {
        $asing | ForEach-Object { "  proses dari folder lain: $($_.Name) pid=$($_.ProcessId)" }
        throw 'Ada proses Win12 dari folder lain yang masih berjalan. Tutup dulu lewat cara biasanya (skrip ini tidak memaksa), lalu jalankan ulang.'
    }

    # 2c. -Shell hanya valid bila Progman (desktop Explorer) tidak ada. Diperiksa sebelum shell lama dihentikan.
    $stage = 'cek mode shell'
    if ($Shell -and [W12.Native]::FindWindow('Progman', $null).ToInt64() -ne 0) {
        throw 'mode shell diminta, tetapi Progman (desktop Explorer) masih ada; --shell akan diabaikan. Shell lama tidak disentuh.'
    }

    # 2d. Opsional: buat System Restore Point sebelum menyentuh instalasi (butuh Administrator).
    if ($RestorePoint) {
        $stage = 'restore point'
        $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
        if ($isAdmin) {
            try {
                Checkpoint-Computer -Description "AetherRS deploy $ts" -RestorePointType MODIFY_SETTINGS -ErrorAction Stop
                'System Restore Point berhasil dibuat.'
            } catch {
                "Peringatan: gagal membuat Restore Point ($($_.Exception.Message)); lanjutkan deploy."
            }
        } else {
            'Peringatan: -RestorePoint dilewati (butuh PowerShell Administrator).'
        }
    }

    # 3. Hentikan shell lama lewat --exit (tanpa paksa).
    $stage = 'hentikan shell lama'
    if ($shellMode) {
        'Mode shell penuh aktif: win12boot menunggu sampai file baru terpasang.'
        $deployStart = Get-Date -Format 'yyyy-MM-dd HH:mm:ss'
        Set-Updating
    }
    $old = Get-Win12 | Where-Object { $_.Name -eq 'win12shell.exe' } | Select-Object -First 1
    if ($old) {
        $oldExe = if ($old.ExecutablePath) { $old.ExecutablePath } else { $shellPath }
        "Menghentikan shell lama (pid $($old.ProcessId)) lewat --exit ..."
        # Pegang handle proses lama SEBELUM --exit: proses bisa tetap ada (sedang ditutup) setelah path exe-nya
        # tidak terbaca lagi oleh CIM. 2026-11-19: win12boot baru melihat shell keluar ~60 dtk kemudian, saat
        # Updating sudah dihapus, lalu menjalankan Explorer cadangan. Kini ditunggu sampai proses benar-benar hilang.
        $oldProc = Get-Process -Id $old.ProcessId -ErrorAction SilentlyContinue
        $swExit = [System.Diagnostics.Stopwatch]::StartNew()
        $p = Start-Process -FilePath $oldExe -ArgumentList '--exit' -PassThru
        if (-not $p.WaitForExit(15000)) { throw '--exit belum selesai dalam 15 detik.' }
        if ($oldProc -and -not $oldProc.WaitForExit(120000)) { throw "shell lama (pid $($old.ProcessId)) belum keluar dalam 120 detik (skrip ini tidak memaksa)." }
        "Shell lama keluar setelah $([math]::Round($swExit.Elapsed.TotalSeconds,1)) dtk."
    }
    if (-not (Wait-Until { (Get-Win12).Count -eq 0 } 5000)) {
        Get-Win12 | ForEach-Object { "  masih jalan: $($_.Name) pid=$($_.ProcessId)" }
        throw 'shell atau pengawas lama belum berhenti (skrip ini tidak memaksa).'
    }
    'Shell dan pengawas lama sudah berhenti.'

    # 4. Cadangan versi yang terpasang sekarang (untuk kembali bila perlu).
    $stage = 'cadangan'
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    if (Test-Path $shellPath) { Copy-Item $shellPath (Join-Path $dir "win12shell-before-deploy-rust-${ts}.exe") }
    "Cadangan shell dibuat dengan stempel $ts (jika versi lama ada)."

    # 5. Pasang dan verifikasi salinan.
    $stage = 'pasang'
    Copy-Item $newShell $shellPath -Force
    if ((Get-FileHash $shellPath -Algorithm SHA256).Hash -ne $hashShell) { throw 'salinan win12shell.exe tidak cocok dengan build.' }
    'win12shell.exe terpasang dan cocok dengan build.'
    # win12files.exe bisa sedang berjalan: diganti nama dulu; versi baru berlaku saat File Explorer dibuka lagi.
    if (-not (Test-Path $filesPath) -or (Get-FileHash $filesPath -Algorithm SHA256).Hash -ne $hashFiles) {
        if (Test-Path $filesPath) {
            Move-Item $filesPath (Join-Path $dir "win12files-before-deploy-rust-${ts}.exe") -Force
        }
        Copy-Item $newFiles $filesPath -Force
        if ((Get-FileHash $filesPath -Algorithm SHA256).Hash -ne $hashFiles) { throw 'salinan win12files.exe tidak cocok dengan build.' }
        'win12files.exe terpasang.'
    }
    # aethersettings.exe (AetherRS Settings) opsional; bisa sedang terbuka, jadi diganti nama dulu.
    if (Test-Path $newSet) {
        $hashSet = (Get-FileHash $newSet -Algorithm SHA256).Hash
        if (-not (Test-Path $setPath) -or (Get-FileHash $setPath -Algorithm SHA256).Hash -ne $hashSet) {
            if (Test-Path $setPath) {
                Move-Item $setPath (Join-Path $dir "aethersettings-before-deploy-rust-${ts}.exe") -Force
            }
            Copy-Item $newSet $setPath -Force
            if ((Get-FileHash $setPath -Algorithm SHA256).Hash -ne $hashSet) { throw 'salinan aethersettings.exe tidak cocok dengan build.' }
            'aethersettings.exe terpasang.'
        }
    }
    # AetherRS apps (Task Manager, Photos, ...) are optional and may be open, so each is renamed first.
    foreach ($app in $appExes) {
        $newApp = Join-Path $src $app
        $appPath = Join-Path $dir $app
        if (-not (Test-Path $newApp)) { continue }
        $hashApp = (Get-FileHash $newApp -Algorithm SHA256).Hash
        if (-not (Test-Path $appPath) -or (Get-FileHash $appPath -Algorithm SHA256).Hash -ne $hashApp) {
            if (Test-Path $appPath) {
                $base = [System.IO.Path]::GetFileNameWithoutExtension($app)
                Move-Item $appPath (Join-Path $dir "$base-before-deploy-rust-${ts}.exe") -Force
            }
            Copy-Item $newApp $appPath -Force
            if ((Get-FileHash $appPath -Algorithm SHA256).Hash -ne $hashApp) { throw "$app copy does not match the build." }
            "$app installed."
        }
    }
    if (-not (Test-Path $bootPath) -or (Get-FileHash $bootPath -Algorithm SHA256).Hash -ne $hashBoot) {
        if (Test-Path $bootPath) {
            # win12boot.exe yang sedang berjalan tidak bisa ditimpa, tetapi bisa diganti nama; versi baru berlaku login berikutnya.
            Move-Item $bootPath (Join-Path $dir "win12boot-before-deploy-rust-${ts}.exe") -Force
        }
        Copy-Item $newBoot $bootPath -Force
        if ((Get-FileHash $bootPath -Algorithm SHA256).Hash -ne $hashBoot) { throw 'salinan win12boot.exe tidak cocok dengan build.' }
        if ($shellMode) { 'win12boot.exe baru terpasang; berlaku mulai login berikutnya.' } else { 'win12boot.exe terpasang.' }
    }

    # 5a. Startup entry name: startup lists can show the Run value name, so the old "Win12Shell" becomes
    #     "AetherRS" (same command and value type; its on/off state in StartupApproved moves with it).
    $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    $oldRun = (Get-ItemProperty -LiteralPath $runKey -Name 'Win12Shell' -ErrorAction SilentlyContinue).Win12Shell
    if ($oldRun -and $oldRun -match 'win12boot\.exe') {
        $kind = (Get-Item -LiteralPath $runKey).GetValueKind('Win12Shell')
        New-ItemProperty -LiteralPath $runKey -Name 'AetherRS' -Value $oldRun -PropertyType $kind -Force | Out-Null
        Remove-ItemProperty -LiteralPath $runKey -Name 'Win12Shell'
        $approvedKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
        $state = (Get-ItemProperty -LiteralPath $approvedKey -Name 'Win12Shell' -ErrorAction SilentlyContinue).Win12Shell
        if ($state) {
            New-ItemProperty -LiteralPath $approvedKey -Name 'AetherRS' -Value ([byte[]]$state) -PropertyType Binary -Force | Out-Null
            Remove-ItemProperty -LiteralPath $approvedKey -Name 'Win12Shell'
        }
        'Startup entry renamed: Win12Shell -> AetherRS.'
    }

    # 5a2. Start menu folder "AetherRS": AetherRS Settings and the on/off switches as apps, so Start search and
    #      the app list find them. Replaces the "Win12 Shell" folder made by earlier versions.
    $programs = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
    $menuDir = Join-Path $programs 'AetherRS'
    if (-not (Test-Path -LiteralPath $menuDir)) { New-Item -ItemType Directory -Path $menuDir | Out-Null }
    $wsh = New-Object -ComObject WScript.Shell
    foreach ($s in @(
            @{ Name = 'AetherRS Settings'; Exe = $setPath; Args = ''; Desc = 'Settings for the AetherRS shell' },
            @{ Name = 'AetherRS On'; Exe = $bootPath; Args = '--switch'; Desc = 'Switch to the full AetherRS shell' },
            @{ Name = 'AetherRS Off'; Exe = $shellPath; Args = '--exit'; Desc = 'Close AetherRS and return to Windows Explorer' }
        )) {
        if (-not (Test-Path -LiteralPath $s.Exe)) { continue }
        $lnk = $wsh.CreateShortcut((Join-Path $menuDir ($s.Name + '.lnk')))
        $lnk.TargetPath = $s.Exe
        $lnk.Arguments = $s.Args
        $lnk.WorkingDirectory = $dir
        $lnk.IconLocation = "$($s.Exe),0"
        $lnk.Description = $s.Desc
        $lnk.Save()
    }
    $oldMenu = Join-Path $programs 'Win12 Shell'
    if (Test-Path -LiteralPath $oldMenu) {
        foreach ($n in @('Win12 On.lnk', 'Win12 Off.lnk')) {
            Remove-Item -LiteralPath (Join-Path $oldMenu $n) -ErrorAction SilentlyContinue
        }
        if (-not (Get-ChildItem -LiteralPath $oldMenu -Force)) { Remove-Item -LiteralPath $oldMenu }
    }

    # 5b. Rotasi cadangan lama (simpan $KeepBackups terbaru per binary; file yang masih dipakai proses dilewati).
    if ($KeepBackups -gt 0) {
        foreach ($pfx in @('win12shell-before-deploy-rust-*.exe', 'win12files-before-deploy-rust-*.exe', 'win12boot-before-deploy-rust-*.exe', 'aethersettings-before-deploy-rust-*.exe', 'aethertaskmgr-before-deploy-rust-*.exe', 'aetherphotos-before-deploy-rust-*.exe', 'aethermedia-before-deploy-rust-*.exe')) {
            Get-ChildItem -LiteralPath $dir -Filter $pfx -File -ErrorAction SilentlyContinue |
                Sort-Object LastWriteTime -Descending |
                Select-Object -Skip $KeepBackups |
                ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue }
        }
    }

    # 6. Jalankan shell baru. Mode shell penuh: win12boot yang menjalankannya dengan --shell.
    $stage = 'jalankan'
    if ($shellMode) {
        # Hapus penanda hanya setelah win12boot mencatat "deploy: menunggu shell baru" (maks 5 dtk), agar
        # pemasangan yang cepat tidak mendahului pemeriksaan win12boot (2026-11-19).
        $bootLog = Join-Path $dir 'boot.log'
        $seen = Wait-Until { @(Get-Content -LiteralPath $bootLog -Tail 8 -ErrorAction SilentlyContinue | Where-Object { $_ -like '*deploy: menunggu shell baru*' -and $_ -ge $deployStart }).Count -gt 0 } 5000
        if (-not $seen) { 'Catatan: win12boot belum mencatat jeda deploy dalam 5 dtk.' }
        Clear-Updating
    }
    else {
        $shellCmd = if ($Shell) { "`"$shellPath`" --shell" } else { $shellPath }
        $cimRes = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{CommandLine=$shellCmd} -ErrorAction SilentlyContinue
        if (-not $cimRes -or $cimRes.ReturnValue -ne 0) {
            if ($Shell) { Start-Process -FilePath $shellPath -ArgumentList '--shell' } else { Start-Process -FilePath $shellPath }
        }
    }
    # 30 dtk: bila Explorer sempat mengambil alih desktop, win12boot menutupnya dulu (terukur 16 dtk, 2026-11-24).
    if (-not (Wait-Until { @(Get-Win12 | Where-Object { $_.Name -eq 'win12shell.exe' }).Count -gt 0 } 30000)) { throw 'shell baru tidak berjalan dalam 30 detik.' }
    $pillUp = Wait-Until { [W12.Native]::FindWindow('Win12ShellPill', $null).ToInt64() -ne 0 } 8000

    # 7. Ringkasan.
    $stage = 'ringkasan'
    $sp = Get-Win12 | Where-Object { $_.Name -eq 'win12shell.exe' } | Select-Object -First 1
    "Shell berjalan: pid $($sp.ProcessId) dari $($sp.ExecutablePath)"
    # Pastikan proses yang berjalan memang build yang baru dipasang (bukan sisa proses lama).
    if ($sp -and $sp.ExecutablePath -and (Get-FileHash $sp.ExecutablePath -Algorithm SHA256).Hash -eq $hashShell) {
        'Proses yang berjalan cocok dengan build (SHA256 OK).'
    } else {
        'PERINGATAN: proses yang berjalan BUKAN build yang baru dipasang. Cek manual.'
    }
    if ($pillUp) { 'Pil dok terdeteksi (UI aktif).' } else { 'PERINGATAN: pil dok belum terdeteksi. Cek layar.' }
    $startup = Join-Path $dir 'win12-startup.ps1'
    if (Test-Path $startup) {
        & $startup -Action Status | Where-Object { $_ -like 'Autostart*' -or $_ -like 'PERINGATAN*' }
    }
    "SELESAI. Build terpasang: shell $($hashShell.Substring(0,16)), boot $($hashBoot.Substring(0,16))"
    'Uji di dok: geser ikon lalu lepas, klik Task View, tekan Win+D, lalu klik sebuah aplikasi.'
    exit 0
}
catch {
    "GAGAL pada tahap '$stage': $($_.Exception.Message)"
    if ($shellMode) { Clear-Updating; 'Mode shell penuh: win12boot menjalankan lagi win12shell.exe yang ada di folder pasang.' }
    if ($Shell -and -not $shellMode -and $stage -eq 'jalankan') { 'Mode shell (-Shell) gagal dijalankan. Shell belum aktif; cek boot.log.' }
    if ($stage -eq 'build' -or $stage -eq 'cek build') {
        'Shell lama tidak disentuh dan file terpasang belum diganti.'
    }
    elseif ($stage -eq 'hentikan shell lama') {
        'File terpasang belum diganti. Shell lama tidak dipaksa berhenti.'
    }
    else {
        if (Test-Path (Join-Path $dir "win12shell-before-deploy-rust-${ts}.exe")) {
            "Untuk kembali ke versi lama: salin win12shell-before-deploy-rust-${ts}.exe ke win12shell.exe, lalu jalankan win12shell.exe dari folder pasang."
        }
        'Bila shell belum berjalan: jalankan win12shell.exe dari folder pasang.'
    }
    exit 1
}
