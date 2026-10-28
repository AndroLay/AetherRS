# Mengembalikan tampilan sebelum terapkan.ps1.
$dir = Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Ui { [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool SystemParametersInfo(uint a, uint b, string c, uint d); }
'@
$b = Get-Content (Join-Path $dir 'backup.json') -Raw | ConvertFrom-Json
function Put($k, $n, $v, $t) {
    if ($null -eq $v) { Remove-ItemProperty $k -Name $n -ErrorAction SilentlyContinue; return }
    if ("$v" -like 'b64:*') { Set-ItemProperty $k -Name $n -Value ([Convert]::FromBase64String("$v".Substring(4))) -Type Binary }
    else { Set-ItemProperty $k -Name $n -Value $v -Type $t }
}
$kAdv = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced'; $kAccent = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Accent'
$kDwm = 'HKCU:\Software\Microsoft\Windows\DWM'; $kCur = 'HKCU:\Control Panel\Cursors'
Put 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Search' 'SearchboxTaskbarMode' $b.SearchboxTaskbarMode DWord
Put $kAdv 'ShowCopilotButton' $b.ShowCopilotButton DWord
Put $kAccent 'AccentPalette' $b.AccentPalette Binary
Put $kAccent 'AccentColorMenu' $b.AccentColorMenu DWord
Put $kAccent 'StartColorMenu' $b.StartColorMenu DWord
Put $kDwm 'AccentColor' $b.DwmAccentColor DWord
Put $kDwm 'ColorizationColor' $b.ColorizationColor DWord
foreach ($p in $b.Cursors.PSObject.Properties) { Put $kCur $p.Name $(if ($null -eq $p.Value) { '' } else { $p.Value }) ExpandString }
Set-ItemProperty $kCur -Name '(default)' -Value $(if ($b.CursorScheme) { $b.CursorScheme } else { 'Windows Default' })
[void][Ui]::SystemParametersInfo(0x0057, 0, $null, 3)
if ($b.Wallpaper) { [void][Ui]::SystemParametersInfo(0x0014, 0, $b.Wallpaper, 3) }
$ttb = Get-ChildItem "$env:LOCALAPPDATA\Packages" -Directory | Where-Object Name -like '*TranslucentTB*' | Select-Object -First 1
$src = Join-Path $dir 'translucenttb-settings.backup.json'
if ($ttb -and (Test-Path $src)) { Copy-Item $src (Join-Path $ttb.FullName 'RoamingState\settings.json') -Force }
Stop-Process -Name explorer -Force; Start-Sleep -Seconds 3
if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer.exe }
"Tampilan dipulihkan."
