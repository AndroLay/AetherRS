# pack-release.ps1 - package AetherRS binary-only release into dist\ (.exe, scripts, LICENSE, SHA256).
# Source files (.rs) are never included.
#
# Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -File ".\pack-release.ps1" -Version 0.1.0
#   powershell -NoProfile -ExecutionPolicy Bypass -File ".\pack-release.ps1" -Version 0.1.0 -Build
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^\d+\.\d+\.\d+([\-+][0-9A-Za-z\.-]+)?$')]
    [string]$Version,
    [switch]$Build
)

$ErrorActionPreference = 'Stop'
$proj = Split-Path -Parent $MyInvocation.MyCommand.Path
$dist = Join-Path $proj 'dist'
$stageDir = Join-Path $dist "AetherRS-v$Version-win64"
$zipPath = "$stageDir.zip"
$sumPath = Join-Path $dist "SHA256SUMS-v$Version.txt"

if ($Build) {
    $env:Path = 'C:\msys64\ucrt64\bin;' + $env:Path
    Push-Location $proj
    try {
        cmd /c 'cargo build --release --bins -j 2'
        if ($LASTEXITCODE -ne 0) { throw 'cargo build --release failed.' }
    } finally {
        Pop-Location
    }
}

# The same programs as the installer: its list is the only one to keep up to date.
$list = [regex]::Match((Get-Content -Raw -LiteralPath (Join-Path $proj 'src\installer\mod.rs')), '(?s)const PAYLOAD_EXES: &\[&str\] = &\[(.*?)\];').Groups[1].Value
$bins = @([regex]::Matches($list, '"([\w-]+\.exe)"') | ForEach-Object { $_.Groups[1].Value })
if ($bins.Count -lt 10) { throw 'The list of programs was not found in src\installer\mod.rs.' }
$relDir = Join-Path $proj 'target\release'
foreach ($b in $bins) {
    $p = Join-Path $relDir $b
    if (-not (Test-Path -LiteralPath $p)) {
        throw "Binary not found: $p. Run 'cargo build --release --bins -j 2' or pass -Build."
    }
}

if (Test-Path -LiteralPath $stageDir) { Remove-Item -LiteralPath $stageDir -Recurse -Force }
if (Test-Path -LiteralPath $zipPath)  { Remove-Item -LiteralPath $zipPath -Force }
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

# Copy only release binaries and user scripts (no source code).
foreach ($b in $bins) {
    Copy-Item -LiteralPath (Join-Path $relDir $b) -Destination (Join-Path $stageDir $b) -Force
}
foreach ($d in @('lang', 'data')) {
    Copy-Item -LiteralPath (Join-Path $proj $d) -Destination (Join-Path $stageDir $d) -Recurse -Force
}
foreach ($f in @('LICENSE', 'CHANGELOG.md', 'aether-files-assoc.ps1', 'uninstall-aetherrs.ps1')) {
    $src = Join-Path $proj $f
    if (Test-Path -LiteralPath $src) {
        Copy-Item -LiteralPath $src -Destination (Join-Path $stageDir $f) -Force
    }
}

Compress-Archive -Path (Join-Path $stageDir '*') -DestinationPath $zipPath -CompressionLevel Optimal -Force

# Generate SHA256 checksums for user verification.
$lines = New-Object System.Collections.Generic.List[string]
$zipHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
$lines.Add("$zipHash  $(Split-Path $zipPath -Leaf)")
foreach ($b in $bins) {
    $h = (Get-FileHash -LiteralPath (Join-Path $stageDir $b) -Algorithm SHA256).Hash.ToLowerInvariant()
    $lines.Add("$h  $b")
}
# Unix line ends, so `sha256sum -c` accepts the file.
(($lines -join "`n") + "`n") | Set-Content -NoNewline -LiteralPath $sumPath -Encoding ASCII

# Clean up staging folder so dist\ only contains the archive and checksums.
Remove-Item -LiteralPath $stageDir -Recurse -Force

Write-Output 'Release package ready:'
Write-Output "  Archive  : $zipPath ($([math]::Round((Get-Item $zipPath).Length / 1KB, 1)) KB)"
Write-Output "  Checksums: $sumPath"
