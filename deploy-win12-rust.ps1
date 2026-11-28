# deploy-win12-rust.ps1 - Build release AetherRS binaries into TEMP, stop the running shell
# gracefully via --exit (never force-killed), install into the target directory, and start the new shell.
#
# Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -File "C:\Users\andro\Pictures\win12-shell-rust\deploy-win12-rust.ps1"
#   -SkipBuild   : install existing release binaries without running cargo build.
#   -InstallDir  : target directory for Rust binaries. Default: win12-shell-rust\install.
#                  This script only manages processes from that directory; if another shell build
#                  is running from a different directory, it exits without touching it.
#   -Shell       : start the new shell with --shell (full shell mode) even if win12boot is not running.
#                  Requires Progman (Explorer desktop) to be absent.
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
$appExes   = @('aethertaskmgr.exe', 'aetherphotos.exe', 'aethermedia.exe', 'aethercleanup.exe', 'aethernotepad.exe', 'aethercalc.exe', 'aetherclock.exe', 'aethersnip.exe', 'aetherpaint.exe', 'aethervolmixer.exe', 'aethercopy.exe', 'aetheradmin.exe', 'aethersearch.exe', 'aethercam.exe', 'aethersetup.exe')
$ourKey    = 'HKCU:\Software\Win12Shell'
$stage     = 'init'
# Full shell mode: win12boot.exe is the login shell and launches "win12shell.exe --shell".
$pasangPrefix = [System.IO.Path]::GetFullPath($dir).TrimEnd('\') + '\'
$shellMode = @(Get-CimInstance Win32_Process -Filter "Name='win12boot.exe'" -ErrorAction SilentlyContinue | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($pasangPrefix, [System.StringComparison]::OrdinalIgnoreCase) }).Count -gt 0

# Deploy marker: registry + install\updating.flag (win12boot checks both as fallback).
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
    # Only processes from this Rust install directory ($pasangPrefix).
    @(Get-CimInstance Win32_Process -Filter "Name='win12shell.exe' OR Name='win12guard.exe'" | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($pasangPrefix, [System.StringComparison]::OrdinalIgnoreCase) })
}

function Get-Win12Foreign {
    # Win12 processes (shell, guard, boot) NOT from this install directory.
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
    # 1. Build into TEMP. The running shell is untouched during this stage.
    $stage = 'build'
    if (-not $SkipBuild) {
        'Building (cargo build --release -j 2 --bins) ...'
        New-Item -ItemType Directory -Force -Path $src | Out-Null
        $env:Path = 'C:\msys64\ucrt64\bin;' + $env:Path
        $cargoLog = Join-Path $env:TEMP 'w12_release_build.log'
        Push-Location $proj
        try {
            cmd /c "cargo build --release -j 2 --bins > $cargoLog 2>&1"
            if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed. See $cargoLog" }
        }
        finally { Pop-Location }
        foreach ($n in @('win12shell.exe', 'win12boot.exe', 'win12files.exe', 'aethersettings.exe') + $appExes) {
            Copy-Item (Join-Path $proj "target\release\$n") (Join-Path $src $n) -Force
        }
        $warn = @(Select-String -Path $cargoLog -Pattern '^warning' -ErrorAction SilentlyContinue).Count
        "Build OK (compiler warnings: $warn). Log: $cargoLog"
    }
    # target\release is the source of truth; refresh TEMP copies from it so stale TEMP copies are never deployed.
    New-Item -ItemType Directory -Force -Path $src | Out-Null
    foreach ($n in @('win12shell.exe', 'win12boot.exe', 'win12files.exe', 'aethersettings.exe') + $appExes) {
        $fromTarget = Join-Path $proj "target\release\$n"
        if (Test-Path $fromTarget) { Copy-Item $fromTarget (Join-Path $src $n) -Force }
    }

    # 2. Verify build artifacts exist in TEMP and are up to date with sources.
    $stage = 'verify-build'
    foreach ($p in @($newShell, $newBoot, $newFiles)) {
        if (-not (Test-Path $p)) { throw "Build artifact not found: $p. Run without -SkipBuild." }
    }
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
    if ($SkipBuild) {
        foreach ($p in @($newShell, $newBoot, $newFiles)) {
            if ((Get-Item $p).LastWriteTime -lt $tSrc) { throw "$(Split-Path $p -Leaf) in TEMP is older than source files. Run without -SkipBuild." }
        }
    }
    $hashShell = (Get-FileHash $newShell -Algorithm SHA256).Hash
    $hashBoot  = (Get-FileHash $newBoot -Algorithm SHA256).Hash
    $hashFiles = (Get-FileHash $newFiles -Algorithm SHA256).Hash
    "Ready to install: shell $($hashShell.Substring(0,16)), boot $($hashBoot.Substring(0,16)), files $($hashFiles.Substring(0,16))"

    # 2b. Abort if a shell/guard/boot from another directory is running.
    $foreign = @(Get-Win12Foreign)
    if ($foreign.Count -gt 0) {
        $foreign | ForEach-Object { "  process from another directory: $($_.Name) pid=$($_.ProcessId)" }
        throw 'A Win12 process from another directory is still running. Close it normally first, then re-run.'
    }

    # 2c. -Shell is only valid when Progman (Explorer desktop) is absent.
    $stage = 'check-shell-mode'
    if ($Shell -and [W12.Native]::FindWindow('Progman', $null).ToInt64() -ne 0) {
        throw 'Full shell mode (-Shell) requested, but Progman (Explorer desktop) is still present. Running shell untouched.'
    }

    # 2d. Optional System Restore Point before touching the installation (requires Administrator).
    if ($RestorePoint) {
        $stage = 'restore-point'
        $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
        if ($isAdmin) {
            try {
                Checkpoint-Computer -Description "AetherRS deploy $ts" -RestorePointType MODIFY_SETTINGS -ErrorAction Stop
                'System Restore Point created.'
            } catch {
                "Warning: failed to create Restore Point ($($_.Exception.Message)); continuing deploy."
            }
        } else {
            'Warning: -RestorePoint skipped (requires Administrator PowerShell).'
        }
    }

    # 3. Stop the running shell gracefully via --exit (never force-killed).
    $stage = 'stop-shell'
    if ($shellMode) {
        'Full shell mode active: win12boot will wait until new binaries are installed.'
        $deployStart = Get-Date -Format 'yyyy-MM-dd HH:mm:ss'
        Set-Updating
    }
    $old = Get-Win12 | Where-Object { $_.Name -eq 'win12shell.exe' } | Select-Object -First 1
    if ($old) {
        $oldExe = if ($old.ExecutablePath) { $old.ExecutablePath } else { $shellPath }
        "Stopping running shell (pid $($old.ProcessId)) via --exit ..."
        $oldProc = Get-Process -Id $old.ProcessId -ErrorAction SilentlyContinue
        $swExit = [System.Diagnostics.Stopwatch]::StartNew()
        $p = Start-Process -FilePath $oldExe -ArgumentList '--exit' -PassThru
        if (-not $p.WaitForExit(15000)) { throw '--exit did not finish within 15 seconds.' }
        if ($oldProc -and -not $oldProc.WaitForExit(120000)) { throw "Running shell (pid $($old.ProcessId)) did not exit within 120 seconds." }
        "Previous shell exited after $([math]::Round($swExit.Elapsed.TotalSeconds,1)) s."
    }
    if (-not (Wait-Until { (Get-Win12).Count -eq 0 } 5000)) {
        Get-Win12 | ForEach-Object { "  still running: $($_.Name) pid=$($_.ProcessId)" }
        throw 'Previous shell or guard did not stop.'
    }
    'Previous shell and guard stopped.'

    # 4. Back up the currently installed shell for rollback.
    $stage = 'backup'
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    if (Test-Path $shellPath) { Copy-Item $shellPath (Join-Path $dir "win12shell-before-deploy-rust-${ts}.exe") }
    "Shell backup created with timestamp $ts (if a previous version existed)."

    # 5. Install and verify SHA-256 hashes.
    $stage = 'install'
    Copy-Item $newShell $shellPath -Force
    if ((Get-FileHash $shellPath -Algorithm SHA256).Hash -ne $hashShell) { throw 'win12shell.exe copy does not match the build.' }
    'win12shell.exe installed and verified.'
    # win12files.exe may be running: rename aside first so the new build takes effect on next open.
    if (-not (Test-Path $filesPath) -or (Get-FileHash $filesPath -Algorithm SHA256).Hash -ne $hashFiles) {
        if (Test-Path $filesPath) {
            Move-Item $filesPath (Join-Path $dir "win12files-before-deploy-rust-${ts}.exe") -Force
        }
        Copy-Item $newFiles $filesPath -Force
        if ((Get-FileHash $filesPath -Algorithm SHA256).Hash -ne $hashFiles) { throw 'win12files.exe copy does not match the build.' }
        'win12files.exe installed.'
    }
    # aethersettings.exe is optional and may be open, so rename aside first.
    if (Test-Path $newSet) {
        $hashSet = (Get-FileHash $newSet -Algorithm SHA256).Hash
        if (-not (Test-Path $setPath) -or (Get-FileHash $setPath -Algorithm SHA256).Hash -ne $hashSet) {
            if (Test-Path $setPath) {
                Move-Item $setPath (Join-Path $dir "aethersettings-before-deploy-rust-${ts}.exe") -Force
            }
            Copy-Item $newSet $setPath -Force
            if ((Get-FileHash $setPath -Algorithm SHA256).Hash -ne $hashSet) { throw 'aethersettings.exe copy does not match the build.' }
            'aethersettings.exe installed.'
        }
    }
    # AetherRS apps (Task Manager, Photos, Media Player, ...) are optional and may be open, so each is renamed first.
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
            # Running win12boot.exe cannot be overwritten directly; rename aside for next login.
            Move-Item $bootPath (Join-Path $dir "win12boot-before-deploy-rust-${ts}.exe") -Force
        }
        Copy-Item $newBoot $bootPath -Force
        if ((Get-FileHash $bootPath -Algorithm SHA256).Hash -ne $hashBoot) { throw 'win12boot.exe copy does not match the build.' }
        if ($shellMode) { 'New win12boot.exe installed; takes effect on next sign-in.' } else { 'win12boot.exe installed.' }
    }

    # 5a. Startup entry name: rename legacy "Win12Shell" Run entry to "AetherRS".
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

    # 5a2. Start menu folder "AetherRS": AetherRS Settings and the on/off switches.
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

    # 5b. Rotate old backups (keep the newest $KeepBackups per binary; files still in use are skipped).
    if ($KeepBackups -gt 0) {
        foreach ($pfx in @('win12shell-before-deploy-rust-*.exe', 'win12files-before-deploy-rust-*.exe', 'win12boot-before-deploy-rust-*.exe', 'aethersettings-before-deploy-rust-*.exe', 'aethertaskmgr-before-deploy-rust-*.exe', 'aetherphotos-before-deploy-rust-*.exe', 'aethermedia-before-deploy-rust-*.exe', 'aethercleanup-before-deploy-rust-*.exe', 'aethernotepad-before-deploy-rust-*.exe', 'aethercalc-before-deploy-rust-*.exe', 'aetherclock-before-deploy-rust-*.exe', 'aethersnip-before-deploy-rust-*.exe', 'aetherpaint-before-deploy-rust-*.exe', 'aethervolmixer-before-deploy-rust-*.exe', 'aethercopy-before-deploy-rust-*.exe', 'aetheradmin-before-deploy-rust-*.exe', 'aethersearch-before-deploy-rust-*.exe', 'aethercam-before-deploy-rust-*.exe', 'aethersetup-before-deploy-rust-*.exe')) {
            Get-ChildItem -LiteralPath $dir -Filter $pfx -File -ErrorAction SilentlyContinue |
                Sort-Object LastWriteTime -Descending |
                Select-Object -Skip $KeepBackups |
                ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue }
        }
    }

    # 6. Start the new shell. In full shell mode, win12boot restarts it with --shell.
    $stage = 'start'
    if ($shellMode) {
        $bootLog = Join-Path $dir 'boot.log'
        $seen = Wait-Until { @(Get-Content -LiteralPath $bootLog -Tail 8 -ErrorAction SilentlyContinue | Where-Object { ($_ -like '*deploy: menunggu shell baru*' -or $_ -like '*deploy: waiting*') -and $_ -ge $deployStart }).Count -gt 0 } 5000
        if (-not $seen) { 'Note: win12boot did not log deploy pause within 5 s.' }
        Clear-Updating
    }
    else {
        $shellCmd = if ($Shell) { "`"$shellPath`" --shell" } else { $shellPath }
        $cimRes = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{CommandLine=$shellCmd} -ErrorAction SilentlyContinue
        if (-not $cimRes -or $cimRes.ReturnValue -ne 0) {
            if ($Shell) { Start-Process -FilePath $shellPath -ArgumentList '--shell' } else { Start-Process -FilePath $shellPath }
        }
    }
    if (-not (Wait-Until { @(Get-Win12 | Where-Object { $_.Name -eq 'win12shell.exe' }).Count -gt 0 } 30000)) { throw 'New shell did not start within 30 seconds.' }
    $pillUp = Wait-Until { [W12.Native]::FindWindow('Win12ShellPill', $null).ToInt64() -ne 0 } 8000

    # 7. Summary.
    $stage = 'summary'
    $sp = Get-Win12 | Where-Object { $_.Name -eq 'win12shell.exe' } | Select-Object -First 1
    "Shell running: pid $($sp.ProcessId) from $($sp.ExecutablePath)"
    if ($sp -and $sp.ExecutablePath -and (Get-FileHash $sp.ExecutablePath -Algorithm SHA256).Hash -eq $hashShell) {
        'Running process matches the deployed build (SHA256 OK).'
    } else {
        'WARNING: running process does NOT match the newly deployed build. Check manually.'
    }
    if ($pillUp) { 'Dock pill detected (UI active).' } else { 'WARNING: dock pill not detected yet. Check the display.' }
    $startup = Join-Path $dir 'win12-startup.ps1'
    if (Test-Path $startup) {
        & $startup -Action Status | Where-Object { $_ -like 'Autostart*' -or $_ -like 'WARNING*' -or $_ -like 'PERINGATAN*' }
    }
    "DONE. Deployed build: shell $($hashShell.Substring(0,16)), boot $($hashBoot.Substring(0,16))"
    exit 0
}
catch {
    "FAILED at stage '$stage': $($_.Exception.Message)"
    if ($shellMode) { Clear-Updating; 'Full shell mode: win12boot will restart win12shell.exe from the install directory.' }
    if ($Shell -and -not $shellMode -and $stage -eq 'start') { 'Full shell mode (-Shell) failed to start. Check boot.log.' }
    if ($stage -eq 'build' -or $stage -eq 'verify-build') {
        'Running shell was not touched and installed files were not replaced.'
    }
    elseif ($stage -eq 'stop-shell') {
        'Installed files were not replaced. Running shell was not force-stopped.'
    }
    else {
        if (Test-Path (Join-Path $dir "win12shell-before-deploy-rust-${ts}.exe")) {
            "To roll back: copy win12shell-before-deploy-rust-${ts}.exe over win12shell.exe and launch win12shell.exe."
        }
        'If the shell is not running, launch win12shell.exe from the install directory.'
    }
    exit 1
}
