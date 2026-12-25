# uninstall-aetherrs.ps1 - gracefully stop AetherRS and restore folder associations,
# autostart entries, Winlogon\Shell (if pointing to AetherRS), and native Windows Explorer.
#
# Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -File ".\uninstall-aetherrs.ps1" -DryRun
#   powershell -NoProfile -ExecutionPolicy Bypass -File ".\uninstall-aetherrs.ps1"
param(
    [string]$InstallDir = (Join-Path $PSScriptRoot 'install'),
    [switch]$DryRun,
    [switch]$KeepSettings = $true
)

$ErrorActionPreference = 'Stop'
$proj = Split-Path -Parent $MyInvocation.MyCommand.Path
$installPrefix = [System.IO.Path]::GetFullPath($InstallDir).TrimEnd('\') + '\'
$shellPath = Join-Path $InstallDir 'aethershell.exe'
$assocScript = Join-Path $proj 'aether-files-assoc.ps1'

function Log-Step([string]$msg) {
    if ($DryRun) { Write-Output "[DRY-RUN] $msg" } else { Write-Output $msg }
}

function Is-Admin {
    ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator
    )
}

Add-Type -Name NativeUninst -Namespace W12 -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
public static extern System.IntPtr FindWindow(string lpClassName, string lpWindowName);
[System.Runtime.InteropServices.DllImport("user32.dll")]
public static extern bool ShowWindowAsync(System.IntPtr hWnd, int nCmdShow);
'@

# 1. Stop running aethershell.exe from the install folder gracefully via --exit.
$runningShell = @(Get-CimInstance Win32_Process -Filter "Name='aethershell.exe'" -ErrorAction SilentlyContinue |
    Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($installPrefix, [System.StringComparison]::OrdinalIgnoreCase) })
if ($runningShell.Count -gt 0) {
    Log-Step "Stopping aethershell.exe (pid $($runningShell[0].ProcessId)) via --exit ..."
    if (-not $DryRun -and (Test-Path -LiteralPath $shellPath)) {
        $p = Start-Process -FilePath $shellPath -ArgumentList '--exit' -PassThru
        [void]$p.WaitForExit(15000)
    }
} else {
    Log-Step 'No active aethershell.exe found in install directory.'
}

# 2. Restore HKCU folder associations.
if (Test-Path -LiteralPath $assocScript) {
    Log-Step 'Disabling folder associations (aether-files-assoc.ps1 -Action Disable) ...'
    if (-not $DryRun) {
        & $assocScript -Action Disable
    }
}

# 3. Remove HKCU Run autostart entries owned by AetherRS.
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
foreach ($name in @('AetherRS', 'AetherRSShell', 'AetherRSBoot')) {
    $val = (Get-ItemProperty -LiteralPath $runKey -Name $name -ErrorAction SilentlyContinue).$name
    if ($val) {
        Log-Step "Removing HKCU Run\$name ($val)"
        if (-not $DryRun) {
            Remove-ItemProperty -LiteralPath $runKey -Name $name -ErrorAction SilentlyContinue
        }
    }
}

# 3a. Remove the Start menu shortcuts made by deploy-aetherrs.ps1 (and the older "AetherRS" folder).
# "Back to AetherRS" on the desktop and in the Start menu, left there while Windows was the desktop
$back = (Get-ItemProperty -Path 'HKCU:\Software\AetherRS' -Name BackLinks -ErrorAction SilentlyContinue).BackLinks
foreach ($l in ("$back" -split '\|')) {
    if ($l -like '*.lnk' -and (Test-Path -LiteralPath $l)) { Remove-Item -LiteralPath $l -Force -Confirm:$false }
}
$programs = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
foreach ($folder in @('AetherRS')) {
    $p = Join-Path $programs $folder
    if (Test-Path -LiteralPath $p) {
        Log-Step "Removing Start menu folder $folder"
        if (-not $DryRun) {
            Get-ChildItem -LiteralPath $p -Filter '*.lnk' | Where-Object { $_.BaseName -match '^AetherRS ' } |
                Remove-Item -ErrorAction SilentlyContinue
            if (-not (Get-ChildItem -LiteralPath $p -Force)) { Remove-Item -LiteralPath $p -ErrorAction SilentlyContinue }
        }
    }
}

# 3a2. Remove the file-handler registration of the AetherRS apps (Photos, Media Player, Notepad): ProgIDs, Open with entries,
#      Default apps capabilities. Files whose default was an AetherRS app go back to asking Windows.
$classes = 'HKCU:\Software\Classes'
foreach ($k in @('AetherRS.Photos.Image', 'Applications\aetherphotos.exe', 'AetherRS.MediaPlayer.Audio', 'AetherRS.MediaPlayer.Video', 'Applications\aethermedia.exe', 'AetherRS.Notepad.Text', 'Applications\aethernotepad.exe')) {
    if (Test-Path -LiteralPath "$classes\$k") {
        Log-Step "Removing file handler $k"
        if (-not $DryRun) { Remove-Item -LiteralPath "$classes\$k" -Recurse -Force -ErrorAction SilentlyContinue }
    }
}
Get-ChildItem -LiteralPath $classes -ErrorAction SilentlyContinue | Where-Object { $_.PSChildName -like '.*' } | ForEach-Object {
    $owp = Join-Path $_.PSPath 'OpenWithProgids'
    $props = Get-ItemProperty -LiteralPath $owp -ErrorAction SilentlyContinue
    if ($props) {
        foreach ($n in @($props.PSObject.Properties.Name | Where-Object { $_ -like 'AetherRS.*' })) {
            if (-not $DryRun) { Remove-ItemProperty -LiteralPath $owp -Name $n -ErrorAction SilentlyContinue }
        }
    }
}
$regApps = 'HKCU:\Software\RegisteredApplications'
foreach ($n in @('AetherRS Photos', 'AetherRS Media Player', 'AetherRS Notepad')) {
    if ((Get-ItemProperty -LiteralPath $regApps -Name $n -ErrorAction SilentlyContinue).$n) {
        Log-Step "Removing Default apps entry $n"
        if (-not $DryRun) { Remove-ItemProperty -LiteralPath $regApps -Name $n -ErrorAction SilentlyContinue }
    }
}
if (Test-Path -LiteralPath 'HKCU:\Software\AetherRS') {
    if (-not $DryRun) { Remove-Item -LiteralPath 'HKCU:\Software\AetherRS' -Recurse -Force -ErrorAction SilentlyContinue }
}
if (-not $DryRun) { Remove-ItemProperty -LiteralPath 'HKCU:\Software\AetherRS' -Name 'AppsRegistered' -ErrorAction SilentlyContinue }

# 3b. Restore Windows notification banners that AetherRS redirected to the notch.
#     The shell keeps the original ShowBanner value per app in BannerBackup (2 = value did not exist).
$bannerBackup = 'HKCU:\Software\AetherRS\BannerBackup'
$notifSettings = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings'
if (Test-Path -LiteralPath $bannerBackup) {
    $bk = Get-Item -LiteralPath $bannerBackup
    foreach ($app in $bk.GetValueNames()) {
        if (-not $app -or $app.Contains('\')) { continue }
        $orig = [int]$bk.GetValue($app)
        $appKey = Join-Path $notifSettings $app
        Log-Step "Restoring notification banner for $app (original: $(if ($orig -eq 2) { 'unset' } else { $orig }))"
        if (-not $DryRun) {
            if ($orig -eq 2) {
                if (Test-Path -LiteralPath $appKey) {
                    Remove-ItemProperty -LiteralPath $appKey -Name ShowBanner -ErrorAction SilentlyContinue
                }
            } else {
                if (-not (Test-Path -LiteralPath $appKey)) { New-Item -Path $appKey -Force | Out-Null }
                Set-ItemProperty -LiteralPath $appKey -Name ShowBanner -Value $orig -Type DWord
            }
            Remove-ItemProperty -LiteralPath $bannerBackup -Name $app -ErrorAction SilentlyContinue
        }
    }
}

# 4. Remove scheduled tasks owned by AetherRS (if present).
foreach ($taskName in @('AetherRSShell', 'Andro-Penjaga-Sumber-Daya')) {
    $t = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
    if ($t) {
        Log-Step "Removing scheduled task: $taskName"
        if (-not $DryRun) {
            Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction SilentlyContinue
        }
    }
}

# 5. Check HKCU and HKLM Winlogon\Shell; restore to explorer.exe if pointing to AetherRS.
$wlPaths = @(
    @{ Path = 'HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon'; NeedsAdmin = $false; RemoveIfOurs = $true },
    @{ Path = 'HKLM:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon'; NeedsAdmin = $true;  RemoveIfOurs = $false }
)
foreach ($wl in $wlPaths) {
    $cur = (Get-ItemProperty -LiteralPath $wl.Path -Name Shell -ErrorAction SilentlyContinue).Shell
    if ($cur -and ($cur -match 'aetherrs(boot|shell)\.exe')) {
        if ($wl.NeedsAdmin -and -not (Is-Admin)) {
            Log-Step "WARNING: $($wl.Path)\Shell = '$cur' requires an elevated PowerShell session to restore to explorer.exe."
            continue
        }
        if ($wl.RemoveIfOurs) {
            Log-Step "Removing override $($wl.Path)\Shell ($cur)"
            if (-not $DryRun) {
                Remove-ItemProperty -LiteralPath $wl.Path -Name Shell -ErrorAction SilentlyContinue
            }
        } else {
            Log-Step "Restoring $($wl.Path)\Shell from '$cur' to 'explorer.exe'"
            if (-not $DryRun) {
                Set-ItemProperty -LiteralPath $wl.Path -Name Shell -Value 'explorer.exe'
            }
        }
    }
}

# 6. Ensure native Windows taskbar / Explorer is running.
$tray = [W12.NativeUninst]::FindWindow('Shell_TrayWnd', $null)
if ($tray -ne [System.IntPtr]::Zero) {
    Log-Step 'Restoring native Windows taskbar (Shell_TrayWnd).'
    if (-not $DryRun) {
        [void][W12.NativeUninst]::ShowWindowAsync($tray, 4) # SW_SHOWNOACTIVATE
    }
} else {
    Log-Step 'Shell_TrayWnd not found; starting explorer.exe ...'
    if (-not $DryRun) {
        Start-Process -FilePath 'explorer.exe'
    }
}

if ($KeepSettings) {
    Log-Step "User settings in $InstallDir (settings.ini, apps.txt, widgets.ini) were preserved."
}
Log-Step 'Done. Windows has been restored to standard Explorer.'
