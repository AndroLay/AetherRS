param(
    [int]$Minutes = 25,
    [string]$Label = "Focus Session"
)

$ctl = Join-Path $env:LOCALAPPDATA "AetherRS\aether-island-ctl.exe"
if (-not (Test-Path $ctl)) {
    $ctl = "aether-island-ctl.exe"
}

$total = [Math]::Max(1, $Minutes * 60)
for ($rem = $total; $rem -ge 0; $rem -= 15) {
    $m = [int]($rem / 60)
    $s = $rem % 60
    $pct = [int](100.0 * ($total - $rem) / $total)
    $text = "{0} · {1:D2}:{2:D2}" -f $Label, $m, $s
    & $ctl push --id "community.pomodoro" --title $Label --subtitle $text --progress $pct --ttl 20 2>$null
    if ($rem -gt 0) {
        Start-Sleep -Seconds ([Math]::Min(15, $rem))
    }
}

& $ctl push --id "community.pomodoro" --title "Focus Complete" --subtitle "Take a 5-minute break" --progress 100 --ttl 8 2>$null
