$ErrorActionPreference = 'Stop'
# Fase 6 Task 5 Step 2 dan 4: tes struktur untuk win12-files-assoc.ps1 (HKCU saja, tanpa menjalankan Enable)
# dan pemanggilan Disable dari uninstall-win12.ps1. Tidak menulis registri.
$root = Split-Path -Parent $PSScriptRoot
$failures = @()
$scriptPath = Join-Path $root 'win12-files-assoc.ps1'
if (-not (Test-Path -LiteralPath $scriptPath)) {
    $failures += 'win12-files-assoc.ps1 belum ada.'
} else {
    $tokens = $null
    $errors = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile($scriptPath, [ref]$tokens, [ref]$errors)
    if ($errors -and $errors.Count -gt 0) { $failures += "win12-files-assoc.ps1 gagal di-parse: $($errors.Count) error." }
    $src = Get-Content -LiteralPath $scriptPath -Raw
    if ($src -notmatch "ValidateSet\('Enable',\s*'Disable',\s*'Status'\)") {
        $failures += 'win12-files-assoc.ps1 harus menerima -Action Enable|Disable|Status.'
    }
    if ($src -match '(?i)HKLM|HKEY_LOCAL_MACHINE|Winlogon') {
        $failures += 'win12-files-assoc.ps1 menyentuh HKLM atau Winlogon (harus HKCU saja).'
    }
    foreach ($cls in 'Folder', 'Directory', 'Drive') {
        if (-not $src.Contains("Software\Classes\$cls") -and -not $src.Contains("'$cls'")) {
            $failures += "win12-files-assoc.ps1 belum mengatur kelas $cls."
        }
    }
    if (-not $src.Contains('Software\Win12Shell\FilesAssocBackup')) {
        $failures += 'win12-files-assoc.ps1 belum mencadangkan ke Software\Win12Shell\FilesAssocBackup.'
    }
    if (-not $src.Contains('win12files.exe') -or -not $src.Contains('"%1"')) {
        $failures += 'win12-files-assoc.ps1 belum memakai "<dir>\win12files.exe" "%1".'
    }
    if ($src.Contains("'DelegateExecute'")) {
        $failures += 'win12-files-assoc.ps1 menulis nilai DelegateExecute (tidak boleh).'
    }
}
$uninstall = Get-Content -LiteralPath (Join-Path $root 'uninstall-win12.ps1') -Raw
if ($uninstall -notmatch "win12-files-assoc\.ps1[^\r\n]*-Action\s+Disable") {
    $failures += 'uninstall-win12.ps1 belum memanggil win12-files-assoc.ps1 -Action Disable.'
}
$deploy = Get-Content -LiteralPath (Join-Path $root 'deploy-win12.ps1') -Raw
if (-not $deploy.Contains('win12files.exe')) {
    $failures += 'deploy-win12.ps1 belum memasang win12files.exe.'
}
if ($failures.Count -gt 0) {
    $failures | ForEach-Object { Write-Host "GAGAL: $_" }
    exit 1
}
Write-Host 'files_assoc tests passed'
exit 0
