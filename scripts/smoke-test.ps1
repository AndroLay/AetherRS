# smoke-test.ps1 - Launch every AetherRS GUI app in safe non-destructive mode,
# verify its top-level window appears visibly, close it cleanly with WM_CLOSE,
# and verify exit code 0.
param(
    [string]$InstallDir = (Join-Path (Split-Path -Parent $PSScriptRoot) 'install')
)

$ErrorActionPreference = 'Stop'

# Mute media during smoke test and restore afterwards (per docs/HANDOFF.md).
$regKey = 'HKCU:\Software\AetherRS'
$hadMute = $null -ne (Get-ItemProperty -LiteralPath $regKey -Name MediaMuted -ErrorAction SilentlyContinue)
if (-not (Test-Path $regKey)) { New-Item $regKey -Force | Out-Null }
Set-ItemProperty -LiteralPath $regKey -Name MediaMuted -Value 1 -Type DWord

$sb = Join-Path $env:TEMP 'aetherrs_smoke_sb'
New-Item -ItemType Directory -Force -Path "$sb\Temp", "$sb\Cache", "$sb\Logs" | Out-Null
Set-Content -Path "$sb\Temp\smoke.tmp" -Value "ok"

Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class SmokeWin {
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }

    public static IntPtr FindVisibleByPid(uint targetPid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint pid;
            GetWindowThreadProcessId(h, out pid);
            if (pid == targetPid && IsWindowVisible(h)) {
                RECT r;
                if (GetWindowRect(h, out r) && (r.R - r.L) >= 100 && (r.B - r.T) >= 100) {
                    found = h;
                    return false;
                }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
"@

$cases = @(
    @{ Exe = 'aethertaskmgr.exe';  Args = @() },
    @{ Exe = 'aetherphotos.exe';   Args = @() },
    @{ Exe = 'aethermedia.exe';    Args = @() },
    @{ Exe = 'aethersettings.exe'; Args = @() },
    @{ Exe = 'aethercleanup.exe';  Args = @("--sandbox=$sb", "--dry-run") },
    @{ Exe = 'aethernotepad.exe';  Args = @("--no-session") },
    @{ Exe = 'aethercalc.exe';     Args = @() },
    @{ Exe = 'aetherclock.exe';    Args = @("--no-session") },
    @{ Exe = 'aethersnip.exe';     Args = @() },
    @{ Exe = 'aetherpaint.exe';    Args = @() },
    @{ Exe = 'aethervolmixer.exe'; Args = @() },
    @{ Exe = 'aethercopy.exe';     Args = @("--demo") },
    @{ Exe = 'aetheradmin.exe';    Args = @() },
    @{ Exe = 'aethersearch.exe';   Args = @("--root=$sb") },
    @{ Exe = 'aethercam.exe';      Args = @("--no-hw") },
    @{ Exe = 'aetherrecorder.exe'; Args = @("--no-hw", "--folder=$env:TEMP\AetherRS-recorder-smoke") },
    @{ Exe = 'aethersetup.exe';    Args = @("--dry-run") }
)

$passed = 0
$failed = 0

try {
    foreach ($c in $cases) {
        $path = Join-Path $InstallDir $c.Exe
        if (-not (Test-Path $path)) {
            Write-Host "MISSING: $($c.Exe)"
            $failed++
            continue
        }
        $p = if ($c.Args.Count -gt 0) {
            Start-Process -FilePath $path -ArgumentList $c.Args -PassThru
        } else {
            Start-Process -FilePath $path -PassThru
        }
        $hwnd = [IntPtr]::Zero
        for ($i = 0; $i -lt 50; $i++) {
            Start-Sleep -Milliseconds 100
            $hwnd = [SmokeWin]::FindVisibleByPid([uint32]$p.Id)
            if ($hwnd -ne [IntPtr]::Zero) { break }
            if ($p.HasExited) { break }
        }
        if ($hwnd -eq [IntPtr]::Zero) {
            Write-Host "FAIL: $($c.Exe) (no visible window; exited=$($p.HasExited))"
            if (-not $p.HasExited) { $p.Kill() }
            $failed++
            continue
        }
        Start-Sleep -Milliseconds 150
        [SmokeWin]::PostMessageW($hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
        $closed = $p.WaitForExit(4000)
        if ($closed -and $p.ExitCode -eq 0) {
            Write-Host "PASS: $($c.Exe)"
            $passed++
        } else {
            Write-Host "FAIL: $($c.Exe) (closed=$closed exit=$($p.ExitCode))"
            if (-not $p.HasExited) { $p.Kill() }
            $failed++
        }
    }
} finally {
    if (-not $hadMute) {
        Remove-ItemProperty -LiteralPath $regKey -Name MediaMuted -ErrorAction SilentlyContinue
    }
    Remove-Item -LiteralPath "$env:LOCALAPPDATA\AetherRS\Media Player\queue.txt" -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $sb -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host ""
Write-Host "Smoke test summary: $passed passed, $failed failed."
if ($failed -gt 0) { exit 1 } else { exit 0 }
