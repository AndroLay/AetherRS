<#
.SYNOPSIS
    Checks the rules of the code's structure: who may use whom, what may come from outside, and that the guides name
    files that exist. Compiles nothing and takes a few seconds.
.DESCRIPTION
    The rules are explained in docs/ARCHITECTURE.md and docs/decisions.
#>
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

# Packages from crates.io that may be used. A new one needs a page in docs/decisions.
$Outside = @('windows', 'windows-core', 'windows-numerics', 'windows-collections', 'windows-future', 'flate2')
# These know nothing about Windows, so they can be tested anywhere.
$Pure = @('aether-build', 'aether-ical', 'aether-island-sdk', 'aether-json', 'aether-schema', 'aether-text',
    'aether-theme', 'aether-tz', 'aether-widget-sdk', 'aether-zip')
# What layer 0 may use.
$CoreMayUse = @('aether-theme')
$MostOutsidePackages = 35
# Old habits that only get fewer. Lower the number when you removed some; never raise it.
$MostGlobals = 921
$MostPointersInMessages = 0

$bad = [System.Collections.Generic.List[string]]::new()

# ---------------------------------------------------------------- who uses whom
$json = & cargo metadata --no-deps --offline --format-version 1
if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
$packages = ($json | Out-String | ConvertFrom-Json).packages
$layer = @{}
foreach ($p in $packages) {
    $dir = $p.manifest_path.Substring($Root.Length + 1).Replace('\', '/')
    $layer[$p.name] = if ($p.name -eq 'aether-core') { 0 } elseif ($dir.StartsWith('crates/')) { 1 }
        elseif ($dir.StartsWith('apps/')) { 2 } else { 3 }
}
foreach ($p in $packages) {
    if ($layer[$p.name] -eq 3) { continue } # the tests may use everything
    foreach ($d in $p.dependencies) {
        if ($d.path) {
            if ($layer[$d.name] -ge 2) { $bad.Add("$($p.name) uses $($d.name): nothing may use an app. Move what they share to crates/.") }
            if ($p.name -eq 'aether-core' -and $CoreMayUse -notcontains $d.name) { $bad.Add("aether-core uses $($d.name): layer 0 stands on its own.") }
            if ($Pure -contains $p.name -and $Pure -notcontains $d.name) { $bad.Add("$($p.name) uses $($d.name): it must not know Windows.") }
        } else {
            if ($Outside -notcontains $d.name) { $bad.Add("$($p.name) uses $($d.name) from outside: that needs a decision first (docs/decisions).") }
            if ($Pure -contains $p.name -and $d.name -like 'windows*') { $bad.Add("$($p.name) uses $($d.name): it must not know Windows.") }
        }
    }
}
$count = @(Select-String -Path 'Cargo.lock' -Pattern '^source = ').Count
if ($count -gt $MostOutsidePackages) { $bad.Add("Cargo.lock holds $count packages from outside, at most $MostOutsidePackages.") }

# ---------------------------------------------------------------- old habits
$globals = 0
$pointers = 0
$isGlobal = [regex]::new('static\s+[A-Z0-9_]+\s*:\s*SyncCell', 'Compiled')
$isPointer = [regex]::new('Box::from_raw\((lp|lparam|value|l)\.0', 'Compiled')
foreach ($f in Get-ChildItem -Path 'apps', 'crates' -Recurse -Filter '*.rs') {
    $text = [System.IO.File]::ReadAllText($f.FullName)
    $globals += $isGlobal.Matches($text).Count
    $pointers += $isPointer.Matches($text).Count
}
if ($globals -gt $MostGlobals) { $bad.Add("$globals global cells, at most $MostGlobals. Keep new state inside its feature (docs/decisions/0001).") }
if ($pointers -gt $MostPointersInMessages) { $bad.Add("$pointers pointers taken from a message, at most $MostPointersInMessages. Use aether_core::sync::Mailbox.") }

# ---------------------------------------------------------------- the guides name files that exist
$guides = @('AGENTS.md', 'CONTRIBUTING.md', '.github/CODEOWNERS') + @(Get-ChildItem 'docs' -Recurse -Filter '*.md' |
    Where-Object { $_.FullName -notmatch '\\docs\\releases\\' } | ForEach-Object { $_.FullName.Substring($Root.Length + 1) })
foreach ($g in $guides) {
    $text = [System.IO.File]::ReadAllText((Join-Path $Root $g))
    foreach ($m in [regex]::Matches($text, '(?m)(?:`|^/)((?:apps|crates|scripts|src|tests|lang)/[A-Za-z0-9_./-]*)')) {
        $path = $m.Groups[1].Value.TrimEnd('/', '.')
        if ($path.EndsWith('-')) { continue } # "apps/aether-*" stands for all of them
        if (-not (Test-Path (Join-Path $Root $path))) { $bad.Add("$g names $path, which doesn't exist.") }
    }
}

if ($bad.Count -gt 0) {
    foreach ($b in $bad) { Write-Host "[FAIL] $b" -ForegroundColor Red }
    exit 1
}
Write-Host "[PASS] $($packages.Count) packages keep to their layers, $count packages from outside, $globals global cells, $pointers pointers in messages." -ForegroundColor Green
