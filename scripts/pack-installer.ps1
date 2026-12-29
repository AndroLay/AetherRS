# pack-installer.ps1 - Bundle all AetherRS programs into a single standalone
# self-extracting installer executable (`AetherRS-Setup.exe`, the stub included).
param(
    [string]$SourceDir = (Join-Path (Split-Path -Parent $PSScriptRoot) 'install'),
    [string]$OutExe = (Join-Path (Split-Path -Parent $PSScriptRoot) 'install\AetherRS-Setup.exe')
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
$relDir = Join-Path $repoRoot 'target\release'
if (Test-Path $relDir) {
    Get-ChildItem -Path $relDir -Filter '*.exe' | Where-Object {
        $_.Name -ne 'AetherRS-Setup.exe' -and $_.Name -ne 'aether-ui-demo.exe'
    } | ForEach-Object {
        $dst = Join-Path $SourceDir $_.Name
        if (-not (Test-Path $dst) -or $_.LastWriteTimeUtc -gt (Get-Item $dst).LastWriteTimeUtc -or $_.Length -ne (Get-Item $dst).Length) {
            Copy-Item -Force $_.FullName $dst
        }
    }
}
$stub = Join-Path $SourceDir 'aethersetup.exe'
if (-not (Test-Path $stub)) {
    throw "Installer stub not found: $stub. Build aethersetup.exe first."
}

$p = Start-Process -FilePath $stub -ArgumentList @("--pack-src=$SourceDir", "--pack-out=$OutExe") -Wait -PassThru
if ($p.ExitCode -ne 0) {
    throw "Failed to pack standalone installer (exit code $($p.ExitCode))."
}

$fi = Get-Item $OutExe
$h = (Get-FileHash $OutExe -Algorithm SHA256).Hash.Substring(0, 16)
Write-Host ("Packed standalone installer: {0} ({1:N2} MB) SHA256={2}" -f $fi.FullName, ($fi.Length / 1MB), $h)
