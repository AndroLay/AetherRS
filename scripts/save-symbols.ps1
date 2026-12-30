# save-symbols.ps1 - keep the .pdb of every program of a release, with the program it belongs to.
#
# The .pdb turns the `rva=` of crash.log and the addresses of logs\frozen.dmp into a function and a line. It only fits the
# very build it was made with, so it has to be kept when the release is packed. It never goes into a download.
# How to use it: docs/RELEASING.md, "Reading a crash".
param(
    [string]$TargetDir = (Join-Path (Split-Path -Parent $PSScriptRoot) 'target'),
    [string]$OutDir = (Join-Path (Split-Path -Parent $PSScriptRoot) 'local\symbols')
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
$latin1 = [Text.Encoding]::GetEncoding(28591)

$programs = @(Get-ChildItem -Path (Join-Path $TargetDir 'release-abort') -Filter 'aether*.exe' |
    Where-Object { $_.Name -ne 'aether-ui-demo.exe' -and $_.Name -ne 'aetherfiles.exe' })
$programs += Get-Item (Join-Path $TargetDir 'release\aetherfiles.exe')

$stage = Join-Path ([IO.Path]::GetTempPath()) ('aether-symbols-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $stage | Out-Null
try {
    foreach ($exe in $programs) {
        # Cargo writes `aether-island-ctl.exe` but `aether_island_ctl.pdb`.
        $pdb = Join-Path $exe.DirectoryName ($exe.BaseName.Replace('-', '_') + '.pdb')
        if (-not (Test-Path -LiteralPath $pdb)) { throw "$($exe.Name) has no .pdb. Was it built with MSVC?" }

        # The program carries the id of its .pdb: "RSDS", 16 bytes of id, 4 bytes of age, the name.
        $text = $latin1.GetString([IO.File]::ReadAllBytes($exe.FullName))
        $m = [regex]::Match($text, '(?s)RSDS(.{16}).{4}[^\0]{1,260}\.pdb\0')
        if (-not $m.Success) { throw "$($exe.Name) doesn't name a .pdb." }
        $pdbText = $latin1.GetString([IO.File]::ReadAllBytes($pdb))
        if ($pdbText.IndexOf($m.Groups[1].Value, [StringComparison]::Ordinal) -lt 0) {
            throw "$(Split-Path $pdb -Leaf) belongs to another build of $($exe.Name)."
        }
        Copy-Item -LiteralPath $exe.FullName, $pdb -Destination $stage
    }

    $shell = Get-Item (Join-Path $TargetDir 'release-abort\aethershell.exe')
    $bytes = [IO.File]::ReadAllBytes($shell.FullName)
    $machine = [BitConverter]::ToUInt16($bytes, [BitConverter]::ToInt32($bytes, 0x3C) + 4)
    $arch = if ($machine -eq 0xAA64) { 'arm64' } else { 'x64' }
    $version = [regex]::Match((Get-Content -Raw (Join-Path $repoRoot 'Cargo.toml')), '(?m)^version = "([^"]+)"').Groups[1].Value
    $sha = git -C $repoRoot rev-parse --short HEAD
    # The time of the build tells two builds of the same commit apart.
    $name = 'AetherRS-{0}-{1}-{2}-{3:yyyyMMdd-HHmm}-symbols.zip' -f $version, $arch, $sha, $shell.LastWriteTime

    New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
    $zip = Join-Path $OutDir $name
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -Force
    Write-Host ('Symbols of {0} programs: {1} ({2:N1} MB)' -f $programs.Count, $zip, ((Get-Item $zip).Length / 1MB))
}
finally {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
