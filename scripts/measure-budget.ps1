# measure-budget.ps1 — Automated Core Performance Budget Gate for AetherRS 0.8.0 (§4)
# Usage:
#   .\scripts\measure-budget.ps1                    # Check PE binary & installer size budgets
#   .\scripts\measure-budget.ps1 -Live -IdleSeconds 60 -Strict   # Also measure live shell RAM, idle CPU, threads, Ring 2
param(
    [string]$BinDir = "",
    [string]$InstallerPath = "",
    [switch]$Live,
    [int]$IdleSeconds = 60,
    [switch]$CleanVm,
    [switch]$Strict
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot

if ([string]::IsNullOrWhiteSpace($BinDir)) {
    $abortDir = Join-Path $repoRoot 'target\release-abort'
    $relDir = Join-Path $repoRoot 'target\release'
    $BinDir = if (Test-Path $abortDir) { $abortDir } else { $relDir }
}
if ([string]::IsNullOrWhiteSpace($InstallerPath)) {
    $InstallerPath = Join-Path $repoRoot 'install\AetherRS-Setup.exe'
}

$results = [System.Collections.Generic.List[object]]::new()
function Add-Check {
    param([string]$Metric, [string]$Actual, [string]$Gate, [bool]$Pass)
    $results.Add([pscustomobject]@{
        Status = if ($Pass) { "PASS" } else { "FAIL" }
        Metric = $Metric
        Actual = $Actual
        Gate   = $Gate
    })
}

function Check-SizeMB {
    param([string]$Name, [string]$Path, [double]$LimitMB)
    if (-not (Test-Path $Path)) {
        Add-Check -Metric $Name -Actual "MISSING" -Gate ("<= {0:N2} MB" -f $LimitMB) -Pass $false
        return
    }
    $mb = (Get-Item $Path).Length / 1MB
    Add-Check -Metric $Name -Actual ("{0:N2} MB" -f $mb) -Gate ("<= {0:N2} MB" -f $LimitMB) -Pass ($mb -le $LimitMB)
}

Write-Host "=== AetherRS 0.8.0 Core Budget Measurement ===" -ForegroundColor Cyan
Write-Host "BinDir        : $BinDir"
Write-Host "InstallerPath : $InstallerPath"

Check-SizeMB -Name "PE aethershell.exe"   -Path (Join-Path $BinDir 'aethershell.exe')   -LimitMB 3.20
Check-SizeMB -Name "PE aether.exe (CLI)"  -Path (Join-Path $BinDir 'aether.exe')        -LimitMB 0.80
Check-SizeMB -Name "PE aetherisland.exe"  -Path (Join-Path $BinDir 'aetherisland.exe')  -LimitMB 1.30
Check-SizeMB -Name "PE aetherwidgets.exe" -Path (Join-Path $BinDir 'aetherwidgets.exe') -LimitMB 1.30
if (Test-Path $InstallerPath) {
    Check-SizeMB -Name "Installer AetherRS-Setup.exe" -Path $InstallerPath -LimitMB 18.00
} else {
    Add-Check -Metric "Installer AetherRS-Setup.exe" -Actual "NOT BUILT" -Gate "<= 18.00 MB" -Pass $true
}

if ($Live) {
    $proc = Get-Process -Name 'aethershell' -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $proc) {
        Add-Check -Metric "Live aethershell.exe" -Actual "NOT RUNNING" -Gate "Running" -Pass $false
    } else {
        $ramLimitMB = if ($CleanVm) { 28.0 } else { 40.0 }
        $cpu0 = $proc.TotalProcessorTime.TotalSeconds
        $ramSamples = @()
        $steps = [Math]::Max(1, [int]($IdleSeconds / 5))
        for ($i = 0; $i -lt $steps; $i++) {
            Start-Sleep -Seconds 5
            $proc.Refresh()
            $ramSamples += ($proc.PrivateMemorySize64 / 1MB)
        }
        $proc.Refresh()
        $cpu1 = $proc.TotalProcessorTime.TotalSeconds
        $elapsed = $steps * 5.0
        $avgRam = ($ramSamples | Measure-Object -Average).Average
        $idleCpuPct = (($cpu1 - $cpu0) / $elapsed) * 100.0
        $threads = $proc.Threads.Count

        Add-Check -Metric "Private Commit RAM (avg ${elapsed}s)" -Actual ("{0:N2} MB" -f $avgRam) -Gate ("<= {0:N1} MB" -f $ramLimitMB) -Pass ($avgRam -le $ramLimitMB)
        Add-Check -Metric "Idle CPU (${elapsed}s, 1-core eq.)"   -Actual ("{0:N3}%" -f $idleCpuPct) -Gate "<= 0.250%" -Pass ($idleCpuPct -le 0.25)
        Add-Check -Metric "Total OS Threads (incl. WinRT pool)"  -Actual "$threads" -Gate "Info (AetherRS-owned <= 10)" -Pass $true

        $ring2Procs = @(Get-Process -Name 'aetherisland','aetherwidgets' -ErrorAction SilentlyContinue)
        Add-Check -Metric "Standalone Ring 2 Processes" -Actual "$($ring2Procs.Count)" -Gate "0 when Ring 2 off" -Pass ($ring2Procs.Count -eq 0)
    }
}

$results | Format-Table -AutoSize
$failed = @($results | Where-Object { $_.Status -eq "FAIL" })
if ($failed.Count -gt 0) {
    Write-Host ("FAILED {0} budget gate(s)." -f $failed.Count) -ForegroundColor Red
    if ($Strict) { exit 1 }
} else {
    Write-Host "ALL CHECKED BUDGET GATES PASSED." -ForegroundColor Green
}
