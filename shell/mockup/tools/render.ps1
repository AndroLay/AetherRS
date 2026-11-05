# Render mockup/desktop.html at 1280x800 logical, scale 1.5 (= 1920x1200, the user's screen).
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File render.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$out = Join-Path $root '.impeccable\review'
New-Item -ItemType Directory -Force $out | Out-Null
$chrome = 'C:\Program Files\Google\Chrome\Application\chrome.exe'
$page = 'file:///' + ((Join-Path $root 'mockup\desktop.html') -replace '\\', '/')
$profileDir = Join-Path $env:TEMP 'w12-render-profile'
$shots = [ordered]@{
    'desktop-dark.png'  = ''
    'desktop-light.png' = '?theme=light'
    'start-dark.png'    = '?state=start'
    'start-light.png'   = '?theme=light&state=start'
    'quick-dark.png'    = '?state=qs'
    'quick-dark-end.png' = '?state=qs&qs=end'
    'quick-light.png'   = '?theme=light&state=qs'
    'wifi-dark.png'     = '?state=wifi'
    'battery-dark.png'  = '?state=batt'
}
Get-ChildItem $out -Filter *.png -ErrorAction SilentlyContinue | Remove-Item
foreach ($name in $shots.Keys) {
    $file = Join-Path $out $name
    if (Test-Path $file) { Remove-Item $file }
    $args = @('--headless=new', '--hide-scrollbars', '--force-device-scale-factor=1.5', '--window-size=1280,800',
        '--virtual-time-budget=3000', "--user-data-dir=$profileDir", '--allow-file-access-from-files',
        "--screenshot=$file", ($page + $shots[$name]))
    $p = Start-Process -FilePath $chrome -ArgumentList $args -Wait -PassThru -WindowStyle Hidden
    if (Test-Path $file) {
        Add-Type -AssemblyName System.Drawing
        $img = [System.Drawing.Image]::FromFile($file); $w = $img.Width; $h = $img.Height; $img.Dispose()
        Write-Output ("{0,-24} {1}x{2}" -f $name, $w, $h)
    } else { Write-Output ("{0,-24} MISSING (exit {1})" -f $name, $p.ExitCode) }
}
