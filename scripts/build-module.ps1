# build-module.ps1 - Build and package any individual AetherRS module as a standalone download
# (or package all standalone modules at once for GitHub Releases).
#
# Examples:
#   .\scripts\build-module.ps1 -List
#   .\scripts\build-module.ps1 -Module photos
#   .\scripts\build-module.ps1 -Module island-ctl
#   .\scripts\build-module.ps1 -Module all -SkipBuild
param(
    [string]$Module = "",
    [switch]$List,
    [switch]$SkipBuild,
    [string]$OutDir = (Join-Path (Split-Path -Parent $PSScriptRoot) 'dist\modules')
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

# Catalog of standalone downloadable AetherRS modules.
$catalog = [ordered]@{
    "shell"      = @{ Name = "AetherRS-Shell";      Pkg = "aether-rs";               Bins = @("aethershell", "aetherboot", "aetherguard", "aethergov"); Desc = "Desktop taskbar, dock, Start, Notch, widgets, and Resource Governor" }
    "island"     = @{ Name = "AetherRS-Island";     Pkg = "aether-rs";               Bins = @("aetherisland"); Desc = "Standalone Aether Island floating Activity Hub & Privacy HUD (works with stock Windows taskbar)" }
    "widgets"    = @{ Name = "AetherRS-Widgets";    Pkg = "aether-rs";               Bins = @("aetherwidgets"); Desc = "Standalone Desktop Widgets host (7 built-in widgets + SDK pipe, works with stock Windows taskbar)" }
    "settings"   = @{ Name = "AetherRS-Settings";   Pkg = "aether-rs";               Bins = @("aethersettings"); Desc = "Unified settings hub for AetherRS modules" }
    "files"      = @{ Name = "AetherRS-Files";      Pkg = "aether-rs";               Bins = @("aetherfiles", "aethercopy"); Desc = "Multi-tab File Manager + embedded ConPTY terminal + Copy dialog" }
    "taskmgr"    = @{ Name = "AetherRS-TaskMgr";    Pkg = "aether-rs";               Bins = @("aethertaskmgr"); Desc = "Lightweight native Task Manager (CPU, GPU, RAM, Processes, Startup, Services)" }
    "photos"     = @{ Name = "AetherRS-Photos";     Pkg = "aether-rs";               Bins = @("aetherphotos"); Desc = "Low-RAM Direct2D Photo Viewer with filmstrip & lossless rotation" }
    "search"     = @{ Name = "AetherRS-Search";     Pkg = "aether-rs";               Bins = @("aethersearch"); Desc = "Instant MFT/file search with category filters" }
    "media"      = @{ Name = "AetherRS-Media";      Pkg = "aether-rs";               Bins = @("aethermedia"); Desc = "Lightweight native audio/video player" }
    "cleanup"    = @{ Name = "AetherRS-Cleanup";    Pkg = "aether-rs";               Bins = @("aethercleanup"); Desc = "Disk Cleanup & Storage analyzer" }
    "notepad"    = @{ Name = "AetherRS-Notepad";    Pkg = "aether-rs";               Bins = @("aethernotepad"); Desc = "Multi-tab Notepad" }
    "calc"       = @{ Name = "AetherRS-Calc";       Pkg = "aether-rs";               Bins = @("aethercalc"); Desc = "Standard & scientific Calculator" }
    "clock"      = @{ Name = "AetherRS-Clock";      Pkg = "aether-rs";               Bins = @("aetherclock"); Desc = "World Clock, Timer, Stopwatch, and Alarm" }
    "snip"       = @{ Name = "AetherRS-Snip";       Pkg = "aether-rs";               Bins = @("aethersnip"); Desc = "Screenshot & annotation editor" }
    "paint"      = @{ Name = "AetherRS-Paint";      Pkg = "aether-rs";               Bins = @("aetherpaint"); Desc = "Lightweight Direct2D Paint" }
    "volmixer"   = @{ Name = "AetherRS-VolMixer";   Pkg = "aether-rs";               Bins = @("aethervolmixer"); Desc = "Per-app Volume Mixer" }
    "admin"      = @{ Name = "AetherRS-Admin";      Pkg = "aether-rs";               Bins = @("aetheradmin"); Desc = "System & MMC tools (Services, Events, Registry, Devices, Disks)" }
    "recorder"   = @{ Name = "AetherRS-SoundRecorder"; Pkg = "aether-rs";            Bins = @("aetherrecorder"); Desc = "Sound Recorder" }
    "camera"     = @{ Name = "AetherRS-Camera";     Pkg = "aether-rs";               Bins = @("aethercam"); Desc = "Native Media Foundation Camera" }
    "island-ctl" = @{ Name = "AetherRS-Island-CTL"; Pkg = "aether-island-ctl"; Bins = @("aether-island-ctl"); Desc = "CLI bridge to publish builds, Git, Docker, and AI agent activities to Aether Island" }
}

if ($List -or [string]::IsNullOrWhiteSpace($Module)) {
    Write-Host "AetherRS Standalone Modules:"
    foreach ($k in $catalog.Keys) {
        $m = $catalog[$k]
        Write-Host ("  {0,-12} -> {1,-20} [{2}] - {3}" -f $k, $m.Name, ($m.Bins -join ", "), $m.Desc)
    }
    Write-Host "`nUse: .\scripts\build-module.ps1 -Module <name|all> [-SkipBuild]"
    exit 0
}

$targets = if ($Module -eq "all") { @($catalog.Keys) } else {
    if (-not $catalog.Contains($Module)) {
        throw "Unknown module '$Module'. Run with -List to see available modules."
    }
    @($Module)
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$sums = New-Object System.Collections.Generic.List[string]

Push-Location $root
try {
    foreach ($key in $targets) {
        $m = $catalog[$key]
        if (-not $SkipBuild) {
            $cargoArgs = @("build", "--release", "-p", $m.Pkg)
            foreach ($b in $m.Bins) {
                $cargoArgs += @("--bin", $b)
            }
            Write-Host "Building module '$key' ($($m.Bins -join ', '))..."
            & cargo @cargoArgs
            if ($LASTEXITCODE -ne 0) { throw "cargo build failed for module '$key'" }
        }

        $stage = Join-Path $env:TEMP ("aetherrs-mod-" + $key)
        if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
        New-Item -ItemType Directory -Force -Path $stage | Out-Null

        foreach ($b in $m.Bins) {
            $exe = Join-Path $root ("target\release\$b.exe")
            if (-not (Test-Path $exe)) {
                throw "Binary not found: $exe (run without -SkipBuild)"
            }
            Copy-Item -Force $exe (Join-Path $stage "$b.exe")
        }

        $zipName = "$($m.Name)-win64.zip"
        $zipPath = Join-Path $OutDir $zipName
        if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
        Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zipPath -CompressionLevel Optimal
        Remove-Item -Recurse -Force $stage

        $fi = Get-Item $zipPath
        $hash = (Get-FileHash $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
        $sums.Add("$hash  $zipName")
        Write-Host ("  Packaged {0,-28} {1,6:N1} KB  SHA256={2}" -f $zipName, ($fi.Length / 1KB), $hash.Substring(0, 16))
    }

    if ($sums.Count -gt 0) {
        $sumFile = Join-Path $OutDir 'SHA256SUMS.txt'
        Set-Content -Path $sumFile -Value $sums -Encoding ascii
        Write-Host "`nWrote checksums to $sumFile"
    }
}
finally {
    Pop-Location
}
