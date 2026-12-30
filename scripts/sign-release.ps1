<#
.SYNOPSIS
    Makes the key for updates, or signs the draft of a release with it. For the maintainer, on their own PC.
.EXAMPLE
    .\scripts\sign-release.ps1 -NewKey E:\aetherrs-k1.key
    .\scripts\sign-release.ps1 -Tag v0.8.0 -Key E:\aetherrs-k1.key
.NOTES
    Whoever has the key file can make updates that every AetherRS accepts. Never put it in the project or on GitHub.
#>
param(
    [string]$NewKey,
    [string]$Tag,
    [string]$Key,
    [ValidateSet('k1', 'k2')][string]$KeyId = 'k1',
    # The aether.exe that signs. Empty = the one that was built last.
    [string]$Aether
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $Aether) { $Aether = Join-Path $root 'target\release-abort\aether.exe' }
if (-not (Test-Path $Aether)) { throw "$Aether is missing. Build it first, or name another one with -Aether." }

if ($NewKey) {
    $path = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($NewKey)
    if ($path.StartsWith($root, [StringComparison]::OrdinalIgnoreCase)) { throw 'The key must not be inside the project.' }
    if (Test-Path $path) { throw "$path exists already. A key is never overwritten." }
    $made = & $Aether keygen
    if ($LASTEXITCODE -ne 0) { throw 'No key was made.' }
    $public = ($made | Select-String '^PUBKEY_XY_HEX=(.+)$').Matches[0].Groups[1].Value
    $private = ($made | Select-String '^PRIVKEY_BLOB_B64=(.+)$').Matches[0].Groups[1].Value
    [System.IO.File]::WriteAllText($path, $private)
    Write-Host "The private key is in $path. Keep it to yourself and make a copy."
    Write-Host 'The public key, for the variable on GitHub (docs/RELEASING.md):'
    Write-Host $public
    return
}

if (-not $Tag -or -not $Key) { throw 'Use -NewKey <file>, or -Tag <version> with -Key <file>.' }
if (-not (Test-Path $Key)) { throw "$Key is missing." }
$work = Join-Path ([System.IO.Path]::GetTempPath()) "aetherrs-sign-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory $work | Out-Null
try {
    & gh release download $Tag -D $work -p 'SHA256SUMS.txt' -p 'AetherRS-Setup.exe'
    if ($LASTEXITCODE -ne 0) { throw "The draft $Tag could not be read." }
    $list = Join-Path $work 'SHA256SUMS.txt'
    $have = (Get-FileHash (Join-Path $work 'AetherRS-Setup.exe') -Algorithm SHA256).Hash
    if (-not (Select-String -Path $list -Pattern "^$have\s+\*?AetherRS-Setup\.exe\s*$" -Quiet)) {
        throw 'The installer is not the one that SHA256SUMS.txt names. Nothing was signed.'
    }
    & $Aether sign $list $Key $KeyId
    if ($LASTEXITCODE -ne 0) { throw 'Not signed.' }
    $sig = Join-Path $work 'SHA256SUMS.sig'
    Move-Item "$list.sig" $sig
    & gh release upload $Tag $sig
    if ($LASTEXITCODE -ne 0) { throw 'The signature could not be added to the draft.' }
    Write-Host "SHA256SUMS.sig is in the draft $Tag. It can be published now."
} finally {
    Remove-Item -Recurse -Force $work
}
