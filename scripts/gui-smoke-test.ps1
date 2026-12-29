# gui-smoke-test.ps1 - Automated GUI smoke test for AetherRS aether-ui & native apps:
# Launch -> Wait for first paint -> Measure Active Private RAM -> Minimize (lazy GPU teardown)
# -> Measure Minimized Private RAM -> Restore -> Graceful Close -> Verify 0 crash.
param(
    [string]$BinDir = (Join-Path (Split-Path -Parent $PSScriptRoot) 'target\release'),
    [string[]]$Apps = @('aetherstore.exe', 'aetherphotos.exe', 'aethermedia.exe', 'aethersettings.exe', 'aether-ui-demo.exe')
)

$ErrorActionPreference = 'Stop'

Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class SmokeWin32 {
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
    public const int SW_MINIMIZE = 6;
    public const int SW_RESTORE = 9;
    public const uint WM_CLOSE = 0x0010;
}
"@

$failed = 0
Write-Host ("{0,-22} {1,9} {2,10} {3,10} {4}" -f "App", "ActiveMB", "MinMB", "RestoreMB", "Status")
Write-Host ("-" * 68)

foreach ($app in $Apps) {
    $exe = Join-Path $BinDir $app
    if (-not (Test-Path $exe)) {
        Write-Host ("{0,-22} {1,9} {2,10} {3,10} SKIP (not built)" -f $app, "-", "-", "-")
        continue
    }
    $baseName = [System.IO.Path]::GetFileNameWithoutExtension($app)
    $alreadyRunning = @(Get-Process -Name $baseName -ErrorAction SilentlyContinue).Count -gt 0
    $p = Start-Process -FilePath $exe -PassThru
    try {
        # Wait up to 4s for window handle + first paint
        $hwnd = [IntPtr]::Zero
        for ($i = 0; $i -lt 40; $i++) {
            Start-Sleep -Milliseconds 100
            if ($p.HasExited) { break }
            $p.Refresh()
            if ($p.MainWindowHandle -ne [IntPtr]::Zero) {
                $hwnd = $p.MainWindowHandle
                break
            }
        }
        if ($p.HasExited -and $p.ExitCode -eq 0 -and $alreadyRunning) {
            Write-Host ("{0,-22} {1,9} {2,10} {3,10} PASS (single-instance handoff)" -f $app, "-", "-", "-")
            continue
        }
        if ($p.HasExited -or $hwnd -eq [IntPtr]::Zero) {
            Write-Host ("{0,-22} {1,9} {2,10} {3,10} FAIL (exited={1} code={2})" -f $app, $p.HasExited, $(if($p.HasExited){$p.ExitCode}else{'-'}), "-")
            $failed++
            continue
        }
        Start-Sleep -Milliseconds 700
        $p.Refresh()
        $activeMb = [math]::Round($p.PrivateMemorySize64 / 1MB, 2)

        # Minimize -> triggers SIZE_MINIMIZED lazy GPU teardown
        [void][SmokeWin32]::ShowWindow($hwnd, [SmokeWin32]::SW_MINIMIZE)
        Start-Sleep -Milliseconds 800
        $p.Refresh()
        $minMb = [math]::Round($p.PrivateMemorySize64 / 1MB, 2)

        # Restore -> verifies clean GPU target recreation
        [void][SmokeWin32]::ShowWindow($hwnd, [SmokeWin32]::SW_RESTORE)
        Start-Sleep -Milliseconds 600
        $p.Refresh()
        $restMb = [math]::Round($p.PrivateMemorySize64 / 1MB, 2)

        # Graceful WM_CLOSE
        [void][SmokeWin32]::PostMessage($hwnd, [SmokeWin32]::WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
        if (-not $p.WaitForExit(3000)) {
            $p.Kill()
            Write-Host ("{0,-22} {1,9:N2} {2,10:N2} {3,10:N2} FAIL (did not close cleanly)" -f $app, $activeMb, $minMb, $restMb)
            $failed++
        } elseif ($p.ExitCode -ne 0) {
            Write-Host ("{0,-22} {1,9:N2} {2,10:N2} {3,10:N2} FAIL (exit=$($p.ExitCode))" -f $app, $activeMb, $minMb, $restMb)
            $failed++
        } else {
            Write-Host ("{0,-22} {1,9:N2} {2,10:N2} {3,10:N2} PASS" -f $app, $activeMb, $minMb, $restMb)
        }
    } finally {
        if (-not $p.HasExited) {
            try { $p.Kill() } catch {}
        }
    }
}

if ($failed -gt 0) {
    Write-Error "GUI smoke test failed for $failed app(s)."
    exit 1
}
Write-Host "ALL GUI SMOKE TESTS PASSED (0 crashes)."
exit 0
