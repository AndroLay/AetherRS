# Opens folders in AetherRS File Explorer. Only HKCU is changed, never the settings for all users.
# Folders that other programs open through ShellExecute (a folder link, "Open folder") then go to aetherfiles instead
# of explorer.exe, so that Explorer doesn't start in shell mode. Direct calls of explorer.exe are not caught.
#   -Action Enable  : keeps the current HKCU values (once), then sets the command of Folder, Directory and Drive to
#                     "<script folder>\aetherfiles.exe" "%1", without a DelegateExecute value.
#   -Action Disable : restores those values; without them it only removes commands that are AetherRS's own.
#   -Action Status  : prints the HKCU values and the merged HKCR values (only reads).
# uninstall-aetherrs.ps1 calls Disable.
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('Enable', 'Disable', 'Status')]
    [string]$Action
)
$ErrorActionPreference = 'Stop'
$dir = Split-Path -Parent $MyInvocation.MyCommand.Path
$exe = Join-Path $dir 'install\aetherfiles.exe'
$command = '"' + $exe + '" "%1"'
$classes = 'Folder', 'Directory', 'Drive'
$backupKey = 'HKCU:\Software\AetherRS\FilesAssocBackup'

function Get-CommandKey([string]$cls) {
    return "HKCU:\Software\Classes\$cls\shell\open\command"
}

function Remove-IfEmpty([string]$path) {
    if (-not (Test-Path -LiteralPath $path)) { return }
    $k = Get-Item -LiteralPath $path
    if ($k.ValueCount -eq 0 -and $k.SubKeyCount -eq 0) { Remove-Item -LiteralPath $path -Force }
}

function Enable-FilesAssoc {
    if (-not (Test-Path -LiteralPath $exe)) {
        throw "aetherfiles.exe is not in $dir. Install it first with deploy-aetherrs.ps1."
    }
    if (-not (Test-Path -LiteralPath $backupKey)) {
        New-Item -Path $backupKey -Force | Out-Null
        foreach ($cls in $classes) {
            $key = Get-CommandKey $cls
            $existed = Test-Path -LiteralPath $key
            $old = ''
            if ($existed) { $old = [string](Get-Item -LiteralPath $key).GetValue('') }
            Set-ItemProperty -LiteralPath $backupKey -Name ($cls + '_Existed') -Value ([int]$existed) -Type DWord
            Set-ItemProperty -LiteralPath $backupKey -Name ($cls + '_Value') -Value $old
        }
    }
    foreach ($cls in $classes) {
        $key = Get-CommandKey $cls
        New-Item -Path $key -Force | Out-Null
        Set-Item -LiteralPath $key -Value $command
    }
    Write-Output "Folders now open in AetherRS: $command"
}

function Disable-FilesAssoc {
    $hasBackup = Test-Path -LiteralPath $backupKey
    foreach ($cls in $classes) {
        $key = Get-CommandKey $cls
        if ($hasBackup) {
            $b = Get-Item -LiteralPath $backupKey
            if ([int]$b.GetValue($cls + '_Existed', 0) -eq 1) {
                New-Item -Path $key -Force | Out-Null
                Set-Item -LiteralPath $key -Value ([string]$b.GetValue($cls + '_Value', ''))
                continue
            }
        }
        if (Test-Path -LiteralPath $key) {
            $cur = [string](Get-Item -LiteralPath $key).GetValue('')
            if ($hasBackup -or $cur -eq $command) { Remove-Item -LiteralPath $key -Recurse -Force }
        }
        Remove-IfEmpty "HKCU:\Software\Classes\$cls\shell\open"
        Remove-IfEmpty "HKCU:\Software\Classes\$cls\shell"
        Remove-IfEmpty "HKCU:\Software\Classes\$cls"
    }
    if ($hasBackup) { Remove-Item -LiteralPath $backupKey -Recurse -Force }
    Remove-IfEmpty 'HKCU:\Software\AetherRS'
    Write-Output 'Folders open as before (the earlier values were restored).'
}

function Show-FilesAssoc {
    $state = if (Test-Path -LiteralPath $exe) { 'yes' } else { 'no' }
    Write-Output "aetherfiles.exe: $state ($dir)"
    $bk = if (Test-Path -LiteralPath $backupKey) { 'yes' } else { 'no' }
    Write-Output "Backup: $bk"
    foreach ($cls in $classes) {
        $key = Get-CommandKey $cls
        $user = if (Test-Path -LiteralPath $key) { [string](Get-Item -LiteralPath $key).GetValue('') } else { '(none)' }
        $merged = $null
        $hkcr = "Registry::HKEY_CLASSES_ROOT\$cls\shell\open\command"
        if (Test-Path -LiteralPath $hkcr) { $merged = [string](Get-Item -LiteralPath $hkcr).GetValue('') }
        if ($null -eq $merged) { $merged = '(none)' }
        Write-Output "$cls HKCU: $user"
        Write-Output "$cls HKCR: $merged"
    }
}

switch ($Action) {
    'Enable' { Enable-FilesAssoc }
    'Disable' { Disable-FilesAssoc }
    'Status' { Show-FilesAssoc }
}
