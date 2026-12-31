<#
.SYNOPSIS
    Checks the rules of the code's structure: who may use whom, what may come from outside, and that the guides name
    files that exist. Compiles nothing and takes a few seconds.
.DESCRIPTION
    The rules are explained in docs/ARCHITECTURE.md and docs/decisions.
.PARAMETER ShowPairs
    Also list the parts that use each other.
#>
param([switch]$ShowPairs)
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

# Packages from crates.io that may be used. A new one needs a page in docs/decisions.
$Outside = @('windows', 'windows-core', 'windows-numerics', 'windows-collections', 'windows-future', 'flate2')
# These know nothing about Windows, so they can be tested anywhere.
$Pure = @('aether-build', 'aether-ical', 'aether-island-sdk', 'aether-json', 'aether-schema', 'aether-text',
    'aether-theme', 'aether-tz', 'aether-widget-sdk', 'aether-zip')
# Layer 0, the foundation. It uses nothing from the layers above.
$Foundation = @('aether-core', 'aether-theme')
$MostOutsidePackages = 35
# Old habits that only get fewer. Lower the number when you removed some; never raise it.
$MostGlobals = 521
$MostPointersInMessages = 0
# "if let ... = CELL.borrow()... {" keeps the borrow for the whole block. When something in there needs the same data,
# the program ends. Each of these was looked at; write new ones with "let x = CELL.borrow()...;" in a line of its own.
$MostLongBorrows = 175
# Data that any other file can change directly.
$MostPublicStatics = 308
# Two parts that call each other can only be understood, tested and moved together.
$MostTwoWayPairs = [ordered]@{
    'apps/aether-shell/src/shell'                    = 0
    'apps/aether-shell/src/features'                 = 3
    'crates/aether-shell-rt/src'                     = 4
    'crates/aether-shell-core/src'                   = 0
    'apps/aether-files/src/files'                    = 0
    'apps/aether-settings/src'                       = 0
    'apps/aether-settings/src/aether_settings'       = 0
    'apps/aether-settings/src/updates'               = 0
    'apps/aether-settings/src/aether_settings/model' = 1
    'apps/aether-utilities/src'                       = 0
}

$bad = [System.Collections.Generic.List[string]]::new()

# ---------------------------------------------------------------- who uses whom
$json = & cargo metadata --no-deps --offline --format-version 1
if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
$packages = ($json | Out-String | ConvertFrom-Json).packages
$layer = @{}
foreach ($p in $packages) {
    $dir = $p.manifest_path.Substring($Root.Length + 1).Replace('\', '/')
    $layer[$p.name] = if ($Foundation -contains $p.name) { 0 } elseif ($dir.StartsWith('crates/')) { 1 }
        elseif ($dir.StartsWith('apps/')) { 2 } else { 3 }
}
foreach ($p in $packages) {
    if ($layer[$p.name] -eq 3) { continue } # the tests may use everything
    foreach ($d in $p.dependencies) {
        if ($d.path) {
            if ($layer[$d.name] -ge 2) { $bad.Add("$($p.name) uses $($d.name): nothing may use an app. Move what they share to crates/.") }
            if ($layer[$p.name] -eq 0 -and $layer[$d.name] -ne 0) { $bad.Add("$($p.name) uses $($d.name): layer 0 stands on its own.") }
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
$borrows = 0
$statics = 0
$isPublicStatic = [regex]::new('(?m)^\s*pub(\([a-z: ]+\))?\s+static\s', 'Compiled')
$isGlobal = [regex]::new('static\s+[A-Z0-9_]+\s*:\s*SyncCell', 'Compiled')
$isPointer = [regex]::new('Box::from_raw\((lp|lparam|value|l)\.0', 'Compiled')
$isLongBorrow = [regex]::new('(?m)^(?!\s*//).*\b(if let|while let|match|for)\b.*(\.borrow(_mut)?\(\)|(?<!:)\bstate(_mut)?\(\)\.).*\{\s*$', 'Compiled')
foreach ($f in Get-ChildItem -Path 'apps', 'crates' -Recurse -Filter '*.rs') {
    $text = [System.IO.File]::ReadAllText($f.FullName)
    $globals += $isGlobal.Matches($text).Count
    $pointers += $isPointer.Matches($text).Count
    $borrows += $isLongBorrow.Matches($text).Count
    $statics += $isPublicStatic.Matches($text).Count
}
if ($globals -gt $MostGlobals) { $bad.Add("$globals global cells, at most $MostGlobals. Keep new state inside its feature (docs/decisions/0001).") }
if ($pointers -gt $MostPointersInMessages) { $bad.Add("$pointers pointers taken from a message, at most $MostPointersInMessages. Use aether_core::sync::Mailbox.") }
if ($borrows -gt $MostLongBorrows) { $bad.Add("$borrows borrows last for a whole block, at most $MostLongBorrows. Copy what you need out of the cell first.") }

if ($statics -gt $MostPublicStatics) { $bad.Add("$statics public statics, at most $MostPublicStatics. Offer a function instead, so that one file owns the data.") }

# ---------------------------------------------------------------- parts that call each other
$pairs = 0
# Comments, and the crate `windows`: Settings has a module of the same name.
$comment = [regex]::new('(?m)^\s*//.*$|\bwindows::(?=Win32\b|core\b)', 'Compiled')
$named = [regex]::new('\b([a-z][a-z0-9_]*)::', 'Compiled')
foreach ($place in $MostTwoWayPairs.Keys) {
    $uses = @{}
    foreach ($part in Get-ChildItem $place | Where-Object { $_.PSIsContainer -or $_.Extension -eq '.rs' }) {
        if ($part.BaseName -in 'mod', 'lib', 'bin') { continue }
        $names = [System.Collections.Generic.HashSet[string]]::new()
        # Asked for one file with -Recurse, PowerShell also returns files of that name in the folders beside it.
        foreach ($f in $(if ($part.PSIsContainer) { Get-ChildItem $part.FullName -Recurse -Filter '*.rs' } else { $part })) {
            $text = $comment.Replace([System.IO.File]::ReadAllText($f.FullName), '')
            foreach ($m in $named.Matches($text)) { [void]$names.Add($m.Groups[1].Value) }
        }
        if ($uses.ContainsKey($part.BaseName)) { $uses[$part.BaseName].UnionWith($names) } else { $uses[$part.BaseName] = $names }
    }
    $both = @(foreach ($a in $uses.Keys) { foreach ($b in $uses.Keys) {
        if ($a -lt $b -and $uses[$a].Contains($b) -and $uses[$b].Contains($a)) { "$a <-> $b" }
    } }) | Sort-Object
    $both = @($both)
    $pairs += $both.Count
    if ($ShowPairs) { Write-Host "$place ($($both.Count))"; $both | ForEach-Object { Write-Host "  $_" } }
    if ($both.Count -gt $MostTwoWayPairs[$place]) {
        $bad.Add("$place has $($both.Count) pairs of parts that use each other, at most $($MostTwoWayPairs[$place]). -ShowPairs lists them.")
    }
}

# ---------------------------------------------------------------- the programs that help when the shell is broken
# They stay small and must not need anything of the shell itself: no pictures, no panels, no data of it.
foreach ($name in 'aetherboot', 'aetherguard', 'aethergov') {
    $at = "apps/aether-shell/src/bin/$name"
    $files = @(if (Test-Path "$at.rs") { Get-Item "$at.rs" } else { Get-ChildItem $at -Recurse -Filter '*.rs' })
    if ($files.Count -eq 0) { $bad.Add("$name is not where it is looked for ($at).") }
    foreach ($f in $files) {
        $text = $comment.Replace([System.IO.File]::ReadAllText($f.FullName), '')
        foreach ($m in [regex]::Matches($text, '\b(aether_shell|aether_shell_rt|aether_ui|aether_sensors)::') | ForEach-Object { $_.Groups[1].Value } | Select-Object -Unique) {
            $bad.Add("$name uses $m. It has to work when the shell does not; share what it needs through aether-core or aether-shell-core.")
        }
    }
}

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
Write-Host "[PASS] $($packages.Count) packages keep to their layers, $count packages from outside, $globals global cells, $pointers pointers in messages, $borrows long borrows, $statics public statics, $pairs two-way pairs." -ForegroundColor Green
