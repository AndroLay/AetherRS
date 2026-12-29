<#
.SYNOPSIS
    Unified AetherRS developer entry point (0.8.0+).
.DESCRIPTION
    Subcommands:
      check          Run workspace compile check (-j 3, BelowNormal)
      test           Run workspace unit & integration tests (single harness)
      clippy-new     Enforce `-D warnings` on all new 0.8.0 crates
      ui-demo        Launch the aether-ui-demo Storybook sandbox
      i18n-check     Verify all lang/*.txt files have complete keys (no Rust compile needed)
      docs-sync      Verify governance files, UTF-8 hygiene, and i18n parity
      size-check     Verify release binary size gates
      clean-debug    Remove target\debug to reclaim disk space safely
#>
param(
    [Parameter(Position = 0)]
    [ValidateSet('check', 'test', 'clippy-new', 'ui-demo', 'i18n-check', 'docs-sync', 'size-check', 'clean-debug')]
    [string]$Cmd = 'check',
    [int]$Jobs = 3
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root
try { [System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = 'BelowNormal' } catch {}

function Invoke-Cargo([string[]]$CargoArgs) {
    Write-Host ">> cargo $($CargoArgs -join ' ')" -ForegroundColor Cyan
    & cargo @CargoArgs
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

switch ($Cmd) {
    'check' {
        Invoke-Cargo @('check', '--workspace', '--bins', '-j', "$Jobs")
    }
    'test' {
        Invoke-Cargo @('test', '--workspace', '--no-fail-fast', '-j', "$Jobs")
    }
    'clippy-new' {
        $crates = @(
            'aether-build', 'aether-schema', 'aether-index', 'aether-shell-core',
            'aether-sensors', 'aether-json', 'aether-http', 'aether-ocr', 'aether-pack',
            'aether-ui', 'aether-ui-demo', 'aether-store'
        )
        $crates = $crates | Where-Object { (Test-Path "crates\$_") -or (Test-Path "apps\$_") }
        $argsList = @('clippy', '--no-deps', '-j', "$Jobs")
        foreach ($c in $crates) { $argsList += @('-p', $c) }
        $argsList += @('--all-targets', '--', '-D', 'warnings')
        Invoke-Cargo $argsList
    }
    'docs-sync' {
        & powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'check-docs-sync.ps1')
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
    'ui-demo' {
        if (-not (Test-Path 'apps\aether-ui-demo')) {
            throw 'apps\aether-ui-demo is not created yet (Phase 1).'
        }
        Invoke-Cargo @('run', '-p', 'aether-ui-demo', '-j', "$Jobs")
    }
    'i18n-check' {
        $langDir = Join-Path $Root 'lang'
        $files = Get-ChildItem $langDir -Filter '*.txt' | Sort-Object Name
        if ($files.Count -eq 0) { throw "No lang/*.txt files found." }
        $allKeys = [System.Collections.Generic.HashSet[string]]::new()
        $perFile = @{}
        foreach ($f in $files) {
            $keys = [System.Collections.Generic.HashSet[string]]::new()
            foreach ($line in [System.IO.File]::ReadAllLines($f.FullName, [System.Text.UTF8Encoding]::new($false))) {
                $t = $line.Trim()
                if ($t.Length -eq 0 -or $t.StartsWith('#')) { continue }
                $idx = $t.IndexOf('=')
                if ($idx -gt 0) {
                    $k = $t.Substring(0, $idx).Trim()
                    [void]$keys.Add($k)
                    [void]$allKeys.Add($k)
                }
            }
            $perFile[$f.Name] = $keys
        }
        $failed = $false
        foreach ($f in $files) {
            $missing = @()
            foreach ($k in $allKeys) {
                if (-not $perFile[$f.Name].Contains($k)) { $missing += $k }
            }
            if ($missing.Count -gt 0) {
                $failed = $true
                Write-Host "[MISSING] $($f.Name): $($missing.Count) missing keys (first 10: $($missing[0..([math]::Min(9,$missing.Count-1))] -join ', '))" -ForegroundColor Yellow
            } else {
                Write-Host "[OK] $($f.Name): $($perFile[$f.Name].Count) keys complete" -ForegroundColor Green
            }
        }
        if ($failed) { exit 1 }
    }
    'size-check' {
        $gates = @{
            'aethershell.exe'       = 5242880  # 5.0 MB
            'aether-island-ctl.exe' = 409600   # 400 KB
            'aetherstore.exe'       = 1048576  # 1.0 MB
            'aetherphotos.exe'      = 1572864  # 1.5 MB
            'aethermedia.exe'       = 1572864  # 1.5 MB
        }
        $failed = $false
        foreach ($name in $gates.Keys) {
            $p = Join-Path $Root "target\release\$name"
            if (-not (Test-Path $p)) {
                Write-Host "[SKIP] $name not built in target\release" -ForegroundColor DarkGray
                continue
            }
            $sz = (Get-Item $p).Length
            $lim = $gates[$name]
            $mb = [math]::Round($sz / 1MB, 2)
            $limMb = [math]::Round($lim / 1MB, 2)
            if ($sz -gt $lim) {
                $failed = $true
                Write-Host "[FAIL] $name = $mb MB > $limMb MB" -ForegroundColor Red
            } else {
                Write-Host "[PASS] $name = $mb MB (limit $limMb MB)" -ForegroundColor Green
            }
        }
        if ($failed) { exit 1 }
    }
    'clean-debug' {
        $dbg = Join-Path $Root 'target\debug'
        if (Test-Path $dbg) {
            cmd /c "rmdir /s /q `"$dbg`""
            Write-Host "Cleaned $dbg" -ForegroundColor Green
        } else {
            Write-Host "target\debug already clean." -ForegroundColor Green
        }
    }
}
