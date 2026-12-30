# pack-installer.ps1 - Bundle all AetherRS programs into a single standalone
# self-extracting installer executable (`AetherRS-Setup.exe`, the stub included).
param(
    [string]$SourceDir = (Join-Path (Split-Path -Parent $PSScriptRoot) 'install'),
    [string]$OutExe = (Join-Path (Split-Path -Parent $PSScriptRoot) 'install\AetherRS-Setup.exe')
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'payload.ps1')
# Programs, languages, data and licences come from their source every time, so an old file can't get into the installer.
$payload = @(Get-Payload $repoRoot)
$missing = @($payload | Where-Object { -not (Test-Path -LiteralPath (Get-PayloadSource $repoRoot $_)) })
if ($missing.Count -gt 0) {
    throw "Not in the build or the repository: $($missing -join ', '). README.md has the two build commands."
}
foreach ($name in $payload) {
    $from = Get-Item -LiteralPath (Get-PayloadSource $repoRoot $name)
    $to = Join-Path $SourceDir $name
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $to) | Out-Null
    $old = Get-Item -LiteralPath $to -ErrorAction SilentlyContinue
    if (-not $old -or $old.Length -ne $from.Length -or $old.LastWriteTimeUtc -ne $from.LastWriteTimeUtc) {
        Copy-Item -Force -LiteralPath $from.FullName -Destination $to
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
# A missing .pdb must not stop a local installer; the release job fails without the symbols.
try { & (Join-Path $PSScriptRoot 'save-symbols.ps1') } catch { Write-Warning "The symbols were not kept: $_" }
Write-Host ("Packed standalone installer: {0} ({1:N2} MB) SHA256={2}" -f $fi.FullName, ($fi.Length / 1MB), $h)
