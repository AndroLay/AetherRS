# pack-installer.ps1 - Bundle all 21 AetherRS payload binaries into a single standalone
# self-extracting installer executable (`AetherRS-Setup.exe`, 22 binaries total with stub).
param(
    [string]$SourceDir = (Join-Path (Split-Path -Parent $PSScriptRoot) 'install'),
    [string]$OutExe = (Join-Path (Split-Path -Parent $PSScriptRoot) 'install\AetherRS-Setup.exe')
)

$ErrorActionPreference = 'Stop'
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
