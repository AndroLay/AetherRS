# Fase 5 Task 1: pemeriksa mode shell. Hanya membaca keadaan jendela dan proses; tidak mengubah apa pun.
# Cara jalan (saat mode shell aktif, di sesi pengguna):
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\check-shell.ps1
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class W12ShellCheck
{
    [DllImport("user32.dll")]
    public static extern IntPtr GetShellWindow();

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr FindWindowW(string lpClassName, string lpWindowName);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetClassNameW(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);

    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);
}
'@

function Get-ProcName([uint32]$procId) {
    if ($procId -eq 0) { return '-' }
    try { return (Get-Process -Id $procId -ErrorAction Stop).ProcessName } catch { return '(tidak ada)' }
}

function Show-WindowInfo([string]$label, [IntPtr]$h) {
    if ($h -eq [IntPtr]::Zero) { Write-Output ("{0}: 0 (tidak ditemukan)" -f $label); return }
    $sb = New-Object System.Text.StringBuilder 256
    [void][W12ShellCheck]::GetClassNameW($h, $sb, 256)
    [uint32]$procId = 0
    [void][W12ShellCheck]::GetWindowThreadProcessId($h, [ref]$procId)
    Write-Output ("{0}: hwnd=0x{1:X} kelas='{2}' pid={3} proses={4}" -f $label, $h.ToInt64(), $sb.ToString(), $procId, (Get-ProcName $procId))
}

$shell = [W12ShellCheck]::GetShellWindow()
Show-WindowInfo 'GetShellWindow()' $shell
Show-WindowInfo 'FindWindowW("Progman", null)' ([W12ShellCheck]::FindWindowW('Progman', $null))
Show-WindowInfo 'FindWindowW(null, "Program Manager")' ([W12ShellCheck]::FindWindowW($null, 'Program Manager'))
Show-WindowInfo 'FindWindowW("Shell_TrayWnd", null)' ([W12ShellCheck]::FindWindowW('Shell_TrayWnd', $null))

[uint32]$shellPid = 0
if ($shell -ne [IntPtr]::Zero) { [void][W12ShellCheck]::GetWindowThreadProcessId($shell, [ref]$shellPid) }
$w12 = @(Get-Process -Name 'win12shell' -ErrorAction SilentlyContinue | ForEach-Object { [uint32]$_.Id })
Write-Output ("PID GetShellWindow = {0}; PID win12shell = {1}; cocok = {2}" -f $shellPid, ($w12 -join ','), ($w12 -contains $shellPid))

$names = @('win12shell', 'win12boot', 'explorer', 'ShellHost', 'ShellExperienceHost', 'StartMenuExperienceHost', 'SearchHost', 'TextInputHost')
Get-Process -Name $names -ErrorAction SilentlyContinue |
    Sort-Object ProcessName, Id |
    Select-Object ProcessName, Id, @{ n = 'PrivatMB'; e = { [math]::Round($_.PrivateMemorySize64 / 1MB, 1) } } |
    Format-Table -AutoSize | Out-String -Width 200 | Write-Output
