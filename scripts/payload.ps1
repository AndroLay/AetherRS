# payload.ps1 - what AetherRS consists of and where a build leaves it. Loaded by the other scripts:
#   . (Join-Path $PSScriptRoot 'payload.ps1')
# The list is the one of the installer, so there is no second one to keep up to date.

# Every file that is installed, as a path inside the folder of AetherRS ("aether.exe", "lang\de.txt").
function Get-Payload([string]$Root) {
    $from = Join-Path $Root 'apps\aether-settings\src\installer\mod.rs'
    $list = [regex]::Match((Get-Content -Raw -LiteralPath $from), '(?s)const PAYLOAD_EXES: &\[&str\] = &\[(.*?)\];').Groups[1].Value
    $files = @([regex]::Matches($list, '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value.Replace('\\', '\') })
    if (@($files | Where-Object { $_ -like '*.exe' }).Count -lt 10) { throw "The list of programs was not found in $from." }
    $files
}

# Where the newest copy of a file of the list is: programs in the build, everything else in the repository.
# File Explorer has a profile of its own, because it must survive a mistake in reading one file (Cargo.toml).
function Get-PayloadSource([string]$Root, [string]$Name) {
    if ($Name -notlike '*.exe') { return Join-Path $Root $Name }
    $folder = if ($Name -eq 'aetherfiles.exe') { 'target\release' } else { 'target\release-abort' }
    Join-Path (Join-Path $Root $folder) $Name
}
