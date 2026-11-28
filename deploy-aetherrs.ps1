# deploy-aetherrs.ps1 - Build release AetherRS binaries into TEMP, stop the running shell
# gracefully via --exit (never force-killed), install into the target directory, and start the new shell.
#
# Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -File ".\deploy-aetherrs.ps1"
#   -SkipBuild   : install existing release binaries without running cargo build.
#   -InstallDir  : target directory for Rust binaries. Default: AetherRS\install.
#                  This script only manages processes from that directory; if another shell build
#                  is running from a different directory, it exits without touching it.
#   -Shell       : start the new shell with --shell (full shell mode) even if aetherboot is not running.
#                  Requires Progman (Explorer desktop) to be absent.
param(
    [switch]$SkipBuild,
    [switch]$Shell,
    [string]$InstallDir = (Join-Path $PSScriptRoot 'install'),
    [int]$KeepBackups = 5,
    [switch]$RestorePoint
)

$ErrorActionPreference = 'Stop'
$proj      = $PSScriptRoot
$dir       = $InstallDir
$src       = Join-Path $env:TEMP 'aetherrs-build'
$ts        = Get-Date -Format 'yyyyMMdd-HHmmss'
$shellPath = Join-Path $dir 'aethershell.exe'
$newShell  = Join-Path $src 'aethershell.exe'
$bootPath  = Join-Path $dir 'aetherboot.exe'
$newBoot   = Join-Path $src 'aetherboot.exe'
$filesPath = Join-Path $dir 'aetherfiles.exe'
$newFiles  = Join-Path $src 'aetherfiles.exe'
$setPath   = Join-Path $dir 'aethersettings.exe'
$newSet    = Join-Path $src 'aethersettings.exe'
# AetherRS replacements for Windows apps (installed side by side; each can be switched off in AetherRS Settings).
$appExes   = @('aethergov.exe', 'aetherguard.exe', 'aethertaskmgr.exe', 'aetherphotos.exe', 'aethermedia.exe', 'aethercleanup.exe', 'aethernotepad.exe', 'aethercalc.exe', 'aetherclock.exe', 'aethersnip.exe', 'aetherpaint.exe', 'aethervolmixer.exe', 'aethercopy.exe', 'aetheradmin.exe', 'aethersearch.exe', 'aethercam.exe', 'aethersetup.exe')
$ourKey    = 'HKCU:\Software\AetherRS'
$stage     = 'init'
# Full shell mode: aetherboot.exe is the login shell and launches "aethershell.exe --shell".
$pasangPrefix = [System.IO.Path]::GetFullPath($dir).TrimEnd('\') + '\'
$shellMode = @(Get-CimInstance Win32_Process -Filter "Name='aetherboot.exe'" -ErrorAction SilentlyContinue | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($pasangPrefix, [System.StringComparison]::OrdinalIgnoreCase) }).Count -gt 0

# Deploy marker: registry + install\updating.flag (aetherboot checks both as fallback).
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

function Get-AetherRS {
    # Only processes from this Rust install directory ($pasangPrefix).
    @(Get-CimInstance Win32_Process -Filter "Name='aethershell.exe' OR Name='aetherguard.exe'" | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($pasangPrefix, [System.StringComparison]::OrdinalIgnoreCase) })
}

function Get-AetherRSForeign {
    # AetherRS processes (shell, guard, boot) NOT from this install directory.
    @(Get-CimInstance Win32_Process -Filter "Name='aethershell.exe' OR Name='aetherguard.exe' OR Name='aetherboot.exe'" | Where-Object { -not ($_.ExecutablePath -and $_.ExecutablePath.StartsWith($pasangPrefix, [System.StringComparison]::OrdinalIgnoreCase)) })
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
        foreach ($n in @('aethershell.exe', 'aetherboot.exe', 'aetherfiles.exe', 'aethersettings.exe') + $appExes) {
            Copy-Item (Join-Path $proj "target\release\$n") (Join-Path $src $n) -Force
        }
        $warn = @(Select-String -Path $cargoLog -Pattern '^warning' -ErrorAction SilentlyContinue).Count
        "Build OK (compiler warnings: $warn). Log: $cargoLog"
    }
    # target\release is the source of truth; refresh TEMP copies from it so stale TEMP copies are never deployed.
    New-Item -ItemType Directory -Force -Path $src | Out-Null
    foreach ($n in @('aethershell.exe', 'aetherboot.exe', 'aetherfiles.exe', 'aethersettings.exe') + $appExes) {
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
        (Join-Path $proj 'aethershell.rc'),
        (Join-Path $proj 'aethershell.manifest')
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
    $foreign = @(Get-AetherRSForeign)
    if ($foreign.Count -gt 0) {
        $foreign | ForEach-Object { "  process from another directory: $($_.Name) pid=$($_.ProcessId)" }
        throw 'A AetherRS process from another directory is still running. Close it normally first, then re-run.'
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
    $legacyBoot = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
        $_.ExecutablePath -and $_.ExecutablePath.StartsWith($pasangPrefix, [System.StringComparison]::OrdinalIgnoreCase) -and
        $_.Name -like '*boot.exe' -and $_.Name -ne 'aetherboot.exe'
    })
    $legacyShell = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
        $_.ExecutablePath -and $_.ExecutablePath.StartsWith($pasangPrefix, [System.StringComparison]::OrdinalIgnoreCase) -and
        $_.Name -like '*shell.exe' -and $_.Name -ne 'aethershell.exe'
    })
    $wasLegacyFullShell = ($legacyBoot.Count -gt 0)
    if ($legacyShell.Count -gt 0) {
        $ls = $legacyShell[0]
        "Stopping previous shell ($($ls.Name), pid $($ls.ProcessId)) via --exit ..."
        $p = Start-Process -FilePath $ls.ExecutablePath -ArgumentList '--exit' -PassThru
        if (-not $p.WaitForExit(15000)) { throw 'Previous shell --exit did not finish within 15 seconds.' }
        if (-not (Wait-Until {
            @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
                $_.ExecutablePath -and $_.ExecutablePath.StartsWith($pasangPrefix, [System.StringComparison]::OrdinalIgnoreCase) -and
                (($_.Name -like '*shell.exe' -and $_.Name -ne 'aethershell.exe') -or ($_.Name -like '*boot.exe' -and $_.Name -ne 'aetherboot.exe'))
            }).Count -eq 0
        } 20000)) {
            throw 'Previous shell/boot process did not exit within 20 seconds.'
        }
        'Previous shell/boot stopped cleanly.'
    }
    if ($shellMode) {
        'Full shell mode active: aetherboot will wait until new binaries are installed.'
        $deployStart = Get-Date -Format 'yyyy-MM-dd HH:mm:ss'
        Set-Updating
    }
    $old = Get-AetherRS | Where-Object { $_.Name -eq 'aethershell.exe' } | Select-Object -First 1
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
    if (-not (Wait-Until { (Get-AetherRS).Count -eq 0 } 5000)) {
        Get-AetherRS | ForEach-Object { "  still running: $($_.Name) pid=$($_.ProcessId)" }
        throw 'Previous shell or guard did not stop.'
    }
    'Previous shell and guard stopped.'

    # 4. Back up the currently installed shell for rollback.
    $stage = 'backup'
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    if (Test-Path $shellPath) { Copy-Item $shellPath (Join-Path $dir "aethershell-before-deploy-rust-${ts}.exe") }
    "Shell backup created with timestamp $ts (if a previous version existed)."

    # 5. Install and verify SHA-256 hashes.
    $stage = 'install'
    Copy-Item $newShell $shellPath -Force
    if ((Get-FileHash $shellPath -Algorithm SHA256).Hash -ne $hashShell) { throw 'aethershell.exe copy does not match the build.' }
    'aethershell.exe installed and verified.'
    # aetherfiles.exe may be running: rename aside first so the new build takes effect on next open.
    if (-not (Test-Path $filesPath) -or (Get-FileHash $filesPath -Algorithm SHA256).Hash -ne $hashFiles) {
        if (Test-Path $filesPath) {
            Move-Item $filesPath (Join-Path $dir "aetherfiles-before-deploy-rust-${ts}.exe") -Force
        }
        Copy-Item $newFiles $filesPath -Force
        if ((Get-FileHash $filesPath -Algorithm SHA256).Hash -ne $hashFiles) { throw 'aetherfiles.exe copy does not match the build.' }
        'aetherfiles.exe installed.'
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
            # Running aetherboot.exe cannot be overwritten directly; rename aside for next login.
            Move-Item $bootPath (Join-Path $dir "aetherboot-before-deploy-rust-${ts}.exe") -Force
        }
        Copy-Item $newBoot $bootPath -Force
        if ((Get-FileHash $bootPath -Algorithm SHA256).Hash -ne $hashBoot) { throw 'aetherboot.exe copy does not match the build.' }
        if ($shellMode) { 'New aetherboot.exe installed; takes effect on next sign-in.' } else { 'aetherboot.exe installed.' }
    }

    # 5a. Ensure Run\AetherRS points to the current aetherboot.exe in this install directory.
    $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    $curRun = (Get-ItemProperty -LiteralPath $runKey -Name 'AetherRS' -ErrorAction SilentlyContinue).AetherRS
    if ($curRun -and $curRun -like "*$dir*boot.exe*" -and $curRun -notlike '*aetherboot.exe*') {
        New-ItemProperty -LiteralPath $runKey -Name 'AetherRS' -Value "`"$bootPath`" --switch --login" -PropertyType String -Force | Out-Null
        'Updated Run\AetherRS startup entry to aetherboot.exe.'
    }

    # 5a2. Start menu folder "AetherRS": AetherRS Settings and the on/off switches.
    $programs = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
    $menuDir = Join-Path $programs 'AetherRS'
    try {
        if (-not (Test-Path -LiteralPath $menuDir)) { New-Item -ItemType Directory -Path $menuDir -Force | Out-Null }
        $wsh = New-Object -ComObject WScript.Shell
        foreach ($s in @(
                @{ Name = 'AetherRS Settings'; Exe = $setPath; Args = ''; Desc = 'Settings for the AetherRS shell' },
                @{ Name = 'AetherRS On'; Exe = $bootPath; Args = '--switch'; Desc = 'Switch to the full AetherRS shell' },
                @{ Name = 'AetherRS Off'; Exe = $shellPath; Args = '--exit'; Desc = 'Close AetherRS and return to Windows Explorer' }
            )) {
            if (-not (Test-Path -LiteralPath $s.Exe)) { continue }
            $lnkPath = Join-Path $menuDir ($s.Name + '.lnk')
            try {
                if (Test-Path -LiteralPath $lnkPath) {
                    Remove-Item -LiteralPath $lnkPath -Force -ErrorAction SilentlyContinue
                }
                $lnk = $wsh.CreateShortcut($lnkPath)
                $lnk.TargetPath = $s.Exe
                $lnk.Arguments = $s.Args
                $lnk.WorkingDirectory = $dir
                $lnk.IconLocation = "$($s.Exe),0"
                $lnk.Description = $s.Desc
                $lnk.Save()
            } catch {
                "Warning: skipped Start Menu shortcut '$($s.Name)' ($($_.Exception.Message))."
            }
        }
    } catch {
        "Warning: skipped Start Menu shortcuts ($($_.Exception.Message))."
    }

    # 5b. Rotate old backups (keep the newest $KeepBackups per binary; files still in use are skipped).
    if ($KeepBackups -gt 0) {
        foreach ($pfx in @('aethershell-before-deploy-rust-*.exe', 'aetherfiles-before-deploy-rust-*.exe', 'aetherboot-before-deploy-rust-*.exe', 'aethersettings-before-deploy-rust-*.exe', 'aethertaskmgr-before-deploy-rust-*.exe', 'aetherphotos-before-deploy-rust-*.exe', 'aethermedia-before-deploy-rust-*.exe', 'aethercleanup-before-deploy-rust-*.exe', 'aethernotepad-before-deploy-rust-*.exe', 'aethercalc-before-deploy-rust-*.exe', 'aetherclock-before-deploy-rust-*.exe', 'aethersnip-before-deploy-rust-*.exe', 'aetherpaint-before-deploy-rust-*.exe', 'aethervolmixer-before-deploy-rust-*.exe', 'aethercopy-before-deploy-rust-*.exe', 'aetheradmin-before-deploy-rust-*.exe', 'aethersearch-before-deploy-rust-*.exe', 'aethercam-before-deploy-rust-*.exe', 'aethersetup-before-deploy-rust-*.exe')) {
            Get-ChildItem -LiteralPath $dir -Filter $pfx -File -ErrorAction SilentlyContinue |
                Sort-Object LastWriteTime -Descending |
                Select-Object -Skip $KeepBackups |
                ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue }
        }
    }

    # 6. Start the new shell. In full shell mode, aetherboot restarts it with --shell.
    $stage = 'start'
    if ($shellMode) {
        $bootLog = Join-Path $dir 'boot.log'
        $seen = Wait-Until { @(Get-Content -LiteralPath $bootLog -Tail 8 -ErrorAction SilentlyContinue | Where-Object { ($_ -like '*deploy: menunggu shell baru*' -or $_ -like '*deploy: waiting*') -and $_ -ge $deployStart }).Count -gt 0 } 5000
        if (-not $seen) { 'Note: aetherboot did not log deploy pause within 5 s.' }
        Clear-Updating
    }
    elseif ($wasLegacyFullShell) {
        'Restoring Full Shell mode under aetherboot.exe + aethershell.exe --shell ...'
        Start-Process -FilePath $bootPath -ArgumentList '--switch' -WorkingDirectory $dir
    }
    else {
        $shellCmd = if ($Shell) { "`"$shellPath`" --shell" } else { $shellPath }
        $cimRes = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{CommandLine=$shellCmd} -ErrorAction SilentlyContinue
        if (-not $cimRes -or $cimRes.ReturnValue -ne 0) {
            if ($Shell) { Start-Process -FilePath $shellPath -ArgumentList '--shell' } else { Start-Process -FilePath $shellPath }
        }
    }
    if (-not (Wait-Until { @(Get-AetherRS | Where-Object { $_.Name -eq 'aethershell.exe' }).Count -gt 0 } 30000)) { throw 'New shell did not start within 30 seconds.' }
    $pillUp = Wait-Until { [W12.Native]::FindWindow('AetherRSShellPill', $null).ToInt64() -ne 0 } 8000

    # 7. Summary.
    $stage = 'summary'
    $sp = Get-AetherRS | Where-Object { $_.Name -eq 'aethershell.exe' } | Select-Object -First 1
    "Shell running: pid $($sp.ProcessId) from $($sp.ExecutablePath)"
    if ($sp -and $sp.ExecutablePath -and (Get-FileHash $sp.ExecutablePath -Algorithm SHA256).Hash -eq $hashShell) {
        'Running process matches the deployed build (SHA256 OK).'
    } else {
        'WARNING: running process does NOT match the newly deployed build. Check manually.'
    }
    if ($pillUp) { 'Dock pill detected (UI active).' } else { 'WARNING: dock pill not detected yet. Check the display.' }
    $startup = Join-Path $dir 'aether-startup.ps1'
    if (Test-Path $startup) {
        & $startup -Action Status | Where-Object { $_ -like 'Autostart*' -or $_ -like 'WARNING*' -or $_ -like 'PERINGATAN*' }
    }
    "DONE. Deployed build: shell $($hashShell.Substring(0,16)), boot $($hashBoot.Substring(0,16))"
    exit 0
}
catch {
    "FAILED at stage '$stage': $($_.Exception.Message)"
    if ($shellMode) { Clear-Updating; 'Full shell mode: aetherboot will restart aethershell.exe from the install directory.' }
    if ($Shell -and -not $shellMode -and $stage -eq 'start') { 'Full shell mode (-Shell) failed to start. Check boot.log.' }
    if ($stage -eq 'build' -or $stage -eq 'verify-build') {
        'Running shell was not touched and installed files were not replaced.'
    }
    elseif ($stage -eq 'stop-shell') {
        'Installed files were not replaced. Running shell was not force-stopped.'
    }
    else {
        if (Test-Path (Join-Path $dir "aethershell-before-deploy-rust-${ts}.exe")) {
            "To roll back: copy aethershell-before-deploy-rust-${ts}.exe over aethershell.exe and launch aethershell.exe."
        }
        'If the shell is not running, launch aethershell.exe from the install directory.'
    }
    exit 1
}
