<#
.SYNOPSIS
    Verifies repository docs, license files, i18n completeness, and UTF-8 hygiene (0.8.0 Batch G).
#>
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

$required = @(
    'LICENSE',
    'NOTICE',
    'THIRD_PARTY_NOTICES.txt',
    'README.md',
    'CONTRIBUTING.md',
    'SECURITY.md',
    'CODE_OF_CONDUCT.md',
    'docs/ARCHITECTURE.md',
    'docs/ISLAND_BLUEPRINT.md'
)
foreach ($f in $required) {
    if (-not (Test-Path $f)) { throw "Missing required repository file: $f" }
}

# Check UTF-8 mojibake in README.md and lang/*.txt
$mojibake = [regex]::new([char]0x00E2 + [char]0x20AC)
foreach ($target in (@('README.md') + (Get-ChildItem 'lang\*.txt' | ForEach-Object { $_.FullName }))) {
    $txt = [System.IO.File]::ReadAllText((Resolve-Path $target), [System.Text.UTF8Encoding]::new($false))
    if ($mojibake.IsMatch($txt)) {
        throw "UTF-8 mojibake detected in $target"
    }
}

# Enforce 6 translation files (+ built-in English = 7 languages) & full key parity via dev.ps1
$langFiles = Get-ChildItem 'lang\*.txt'
if ($langFiles.Count -lt 6) {
    throw "Expected at least 6 translation files in lang/ (+ built-in English = 7 languages), found $($langFiles.Count)"
}
& powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'dev.ps1') i18n-check
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[PASS] Docs, governance, UTF-8 hygiene, and $($langFiles.Count) language files verified." -ForegroundColor Green
