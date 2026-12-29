# What wakes the shell while nobody touches the PC? Records AetherRS's trace events (crates/aether-core/src/trace.rs) and
# counts them by window, message and timer. Recording needs an administrator; the shell runs on as usual.
param(
    [ValidateRange(5, 600)] [int] $Seconds = 30,
    # Kept afterwards when given; else the recording is deleted.
    [string] $Keep
)
$ErrorActionPreference = 'Stop'

$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Windows only lets an administrator record. Open PowerShell with "Run as administrator" and try again.'
}
if (-not (Get-Process aethershell -ErrorAction Ignore)) { throw 'aethershell is not running.' }

$provider = '{6f0c2a7e-52d1-4b3b-9c1e-a37e85d2f014}' # PROVIDER in trace.rs
$session = 'AetherRS-wakeups'
$dir = Join-Path ([IO.Path]::GetTempPath()) "aetherrs-trace-$PID"
New-Item -ItemType Directory $dir | Out-Null
$etl = Join-Path $dir 'wakeups.etl'
$xml = Join-Path $dir 'wakeups.xml'
try {
    logman create trace $session -p $provider 0xffffffffffffffff 5 -o $etl -ets | Out-Null
    if ($LASTEXITCODE) { throw "logman could not start recording ($LASTEXITCODE)." }
    try {
        $cpu = (Get-Process aethershell | Measure-Object CPU -Sum).Sum
        Write-Host "Recording for $Seconds seconds. Leave the mouse and keyboard alone."
        Start-Sleep -Seconds $Seconds
        $cpu = (Get-Process aethershell | Measure-Object CPU -Sum).Sum - $cpu
    } finally {
        logman stop $session -ets | Out-Null
    }
    tracerpt $etl -o $xml -of XML -y | Out-Null
    if ($LASTEXITCODE) { throw "tracerpt could not read the recording ($LASTEXITCODE)." }

    $found = [regex]::Matches((Get-Content $xml -Raw), 'wake;class=([^;<]*);msg=(0x[0-9a-f]+);timer=(\d+);us=(\d+)')
    $found | ForEach-Object {
        [pscustomobject]@{ Window = $_.Groups[1].Value; Message = $_.Groups[2].Value; Timer = $_.Groups[3].Value; Us = [long]$_.Groups[4].Value }
    } | Group-Object Window, Message, Timer | ForEach-Object {
        $sum = ($_.Group | Measure-Object Us -Sum).Sum
        [pscustomobject]@{
            Window = $_.Group[0].Window; Message = $_.Group[0].Message; Timer = $_.Group[0].Timer
            'Per second' = [math]::Round($_.Count / $Seconds, 2); 'ms in total' = [math]::Round($sum / 1000, 1)
        }
    } | Sort-Object 'ms in total' -Descending | Select-Object -First 25 | Format-Table -AutoSize | Out-Host
    $share = 100 * $cpu / $Seconds / [Environment]::ProcessorCount
    Write-Host ('{0} wake-ups in {1} s; the shell used {2:N2} % of the processor.' -f $found.Count, $Seconds, $share)
    if ($Keep) { Copy-Item $etl $Keep }
} finally {
    Remove-Item $dir -Recurse -Force
}
