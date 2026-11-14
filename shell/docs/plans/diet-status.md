# Fase 8 - Status diet (titik awal)

Dibuat 2026-11-12, Fase 8 Task 1 Step 2. Sumber: `tools\diet-inventory.ps1` (baca saja). Hasil: parse-check 0 error, exit 0, stderr kosong. Nama pengguna dan SID disamarkan (`<user>`, `<SID>`). Keluaran 64 baris (target ≤ 60; bagian layanan dipotong 12 entri).

## Keluaran inventaris

```
== Proses teratas (privat MB)
 1,679.3  x2   claude
   405.0  x2   alacritty
   398.7  x1   MsMpEng
   305.0  x44  svchost
   257.7  x1   RadeonSoftware
   249.4  x1   explorer
   188.4  x1   AMDRSSrcExt
   183.0  x1   dwm
   135.1  x2   powershell
   111.2  x5   msedgewebview2 <- msedgewebview2.exe
   109.4  x1   SystemSettings
    97.2  x1   StartMenuExperienceHost
    90.3  x1   OneDrive
    60.2  x1   OneDrive.Sync.Service
    58.9  x1   SearchHost
    56.8  x1   WhatsApp.Root
    44.8  x1   nectarlink-desktop
    40.4  x1   win12shell
    40.3  x1   Video.UI
    40.3  x5   cmd
    38.8  x1   TextInputHost
    38.0  x1   msedgewebview2 <- SearchHost.exe
    37.3  x1   CrossDeviceService
    34.1  x1   ShellExperienceHost
    31.7  x1   ApplicationFrameHost
== Entri Run
HKCU RobloxPlayerBeta | nonaktif | "C:\Program Files\WindowsApps\ROBLOXCorporation.RobloxGDK_2.746.1264.0
HKCU OneDrive | aktif | "C:\Program Files\Microsoft OneDrive\OneDrive.exe" /background
HKCU Nectarlink | aktif | "C:\Program Files\Nectarlink\nectarlink-desktop.exe" --minimized
HKCU GoogleDriveFS | nonaktif | "C:\Program Files\Google\Drive File Stream\134.0.1.0\GoogleDriveFS.exe
HKCU MicrosoftEdgeAutoLaunch_530E320572CBCBF274721666FD4BE2C8 | nonaktif | "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe" --no-st
HKCU Microsoft.Lists | aktif (bawaan) | C:\Program Files\Microsoft OneDrive\26.198.1011.0006\OneDrive.Sync.Ser
HKLM SecurityHealth | aktif | C:\windows\system32\SecurityHealthSystray.exe
HKLM OSD | nonaktif | C:\Program Files\OSD\OSD.exe
HKLM S20A | aktif | C:\WINDOWS\twain_64\Brims20a\Common\TwDsUiLaunch.exe
HKLM32 S20A | aktif | C:\WINDOWS\twain_32\Brims20a\Common\TwDsUiLaunch.exe
== Folder Startup
%USERPROFILE%\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup: desktop.ini, Send to OneNote.lnk, Win12 Shell.lnk
C:\ProgramData\Microsoft\Windows\Start Menu\Programs\StartUp: desktop.ini, FxSound.lnk
== Tugas terjadwal (non-Microsoft, aktif)
\AMDRyzenMasterSDKTask | Advanced Micro Devices | "C:\Program Files\AMD\CNext\CNext\cpumetricsserver.exe"
\OneDrive Per-Machine Standalone Update Task | Microsoft Corporation | C:\Program Files\Microsoft OneDrive\OneDriveStandaloneUpdater.exe
\OneDrive Reporting Task-<SID> | Microsoft Corporation | C:\Program Files\Microsoft OneDrive\OneDriveStandaloneUpdater.exe
\OneDrive Startup Task-<SID> | Microsoft Corporation | C:\Program Files\Microsoft OneDrive\26.198.1011.0006\OneDriveLauncher.exe
\StartCN | Advanced Micro Devices | "C:\Program Files\AMD\CNext\CNext\cncmd.exe"
\StartDVR | Advanced Micro Devices | "C:\Program Files\AMD\CNext\CNext\RSServCmd.exe"
\SuhuAman |  | C:\Program Files\SuhuAman\SuhuAman.exe
== Layanan non-Microsoft (Automatic)
AMD Crash Defender Service | Running | Advanced Micro Devices, Inc. | C:\windows\System32\DriverStore\FileRepository\amdfendr.inf_amd64_bea53a1d416fbcfa\amdfendrsr.exe
AMD External Events Utility | Running | AMD | C:\windows\System32\DriverStore\FileRepository\u0205305.inf_amd64_0a0a37c758a0b24b\B026653\atiesrxx.exe
AmdPpkgSvc | Running | Advanced Micro Devices, Inc | C:\windows\System32\DriverStore\FileRepository\amdppkg.inf_amd64_560eeb9a923ac8eb\AmdPpkgSvc.exe
brave | Stopped | BraveSoftware Inc. | C:\Program Files (x86)\BraveSoftware\Update\BraveUpdate.exe
CodexSandboxService.OpenAI.Codex | Running |  | C:\Program Files\WindowsApps\OpenAI.Codex_26.1103.7773.0_x64__2p2nqsd0c76g0\app\resources\codex-windows-sandbox-service.exe
CoworkVMService | Running |  | C:\Program Files\WindowsApps\Claude_4.23118.1.0_x64__pzs8sxrjxfjjc\app\resources\cowork-svc.exe
EpsonScanSvc | Running | Seiko Epson Corporation | C:\windows\system32\EscSvc64.exe
focalFpSrvcDeamon | Running | FocalTech Electronics(ShenZhen)co.,Ltd | C:\windows\System32\drivers\UMDF\focalFpSrvcDeamon.exe
GameInputRedistService | Running | Windows (R) Win 7 DDK provider | C:\Program Files\Microsoft GameInput\x64\GameInputRedistService.exe
GoogleUpdaterInternalService157.0.8089.0 | Stopped | Google LLC | C:\Program Files (x86)\Google\GoogleUpdater\157.0.8089.0\updater.exe
GoogleUpdaterService157.0.8089.0 | Stopped | Google LLC | C:\Program Files (x86)\Google\GoogleUpdater\157.0.8089.0\updater.exe
XboxService | Running | Windows (R) Win 7 DDK provider | C:\Program Files\XboxService\x64\XboxService.exe
== OSD dan S20A (HKLM Run)
OSD: C:\Program Files\OSD\OSD.exe | 深圳英众世纪智能科技有限公司 | OSD
S20A: C:\WINDOWS\twain_64\Brims20a\Common\TwDsUiLaunch.exe |  |
```

## Catatan dari inventaris

- **Sudah nonaktif** di StartupApproved saat inventaris: `RobloxPlayerBeta`, `GoogleDriveFS`, `MicrosoftEdgeAutoLaunch_*`, dan `OSD` (HKLM). Penyebabnya tidak diketahui dan tidak diubah agen. Akibatnya butir `roblox-run` dan `edge-autolaunch` sudah terpenuhi. Apply akan mencatat "sudah nonaktif" dan tidak membuat cadangan.
- `Microsoft.Lists` (HKCU Run) aktif bawaan, tetapi nilainya menunjuk ke `OneDrive.Sync.Service`. Perlu diperiksa pengguna. Tidak diubah.
- `S20A` (HKLM dan HKLM WOW6432Node): `TwDsUiLaunch.exe` dari Brims20a (TWAIN). Belum dikenali. Tidak diubah.
- `OSD` (HKLM): penerbit tercatat `深圳英众世纪智能科技有限公司`, deskripsi `OSD`. Sudah nonaktif (lihat di atas).
- `SuhuAman` (tugas tanpa penulis, dan `SuhuAman.exe`) tidak disentuh sesuai aturan fase.
- `SearchHost` sekarang 58,9 MB privat (rujukan rencana ±240 MB). Rujukan rencana kemungkinan berasal dari keadaan lain.
- Proses `claude` 1.679,3 MB privat (2 proses) adalah aplikasi kerja pengguna dan di luar diet.
- Layanan non-Microsoft Running yang tidak ada di daftar diet (tidak disentuh): CodexSandboxService, CoworkVMService, EpsonScanSvc, focalFpSrvcDeamon, GameInputRedistService, XboxService.
- Layanan AMD (Crash Defender, External Events Utility, AmdPpkgSvc) Running dan tidak disentuh.
- `MsMpEng` 398,7 MB termasuk daftar jangan sentuh.

## Butir (rujukan 08-diet-windows.md)

| Butir | Keadaan awal (inventaris) | Catatan |
|---|---|---|
| radeon | tugas `\StartCN`, `\StartDVR` terdaftar | butuh admin |
| ryzenmaster | tugas `\AMDRyzenMasterSDKTask` terdaftar | butuh admin |
| searchhost-normal | `SearchboxTaskbarMode` = 2 (Status 2026-11-12) | 0 menyembunyikan kotak pencarian taskbar; eksperimen |
| roblox-run | nonaktif | sudah terpenuhi |
| edge-autolaunch | nonaktif | sudah terpenuhi |
| googledrive | nonaktif | menunggu jawaban pengguna: apakah Google Drive dipakai |
| crossdevice | manual di UI | tidak diotomatisasi |
| onedrive | tidak disarankan | hanya disebut |
| suspended-apps | SystemSettings 109,4 MB, Video.UI 40,3 MB berjalan | Apply butuh -Confirmed |
| osd | nonaktif, belum dikenali | tidak diubah |
| s20a | aktif, belum dikenali | tidak diubah |
| defender-exclusions | opsional | tidak diimplementasikan (menyentuh Defender) |

## Log Apply/Undo

Belum ada Apply atau Undo. Baris log ditambahkan otomatis oleh `tools\diet-apply.ps1` di bawah bagian ini.

### Status semua butir (2026-11-12, `-Item all -Action Status`, baca saja)

- radeon: StartCN = Ready; StartDVR = Ready (MB privat gabungan 446)
- ryzenmaster: AMDRyzenMasterSDKTask = Running
- searchhost-normal: SearchboxTaskbarMode = 2 (MB privat 58,9)
- roblox-run: RobloxPlayerBeta = nonaktif
- edge-autolaunch: MicrosoftEdgeAutoLaunch_530E… = nonaktif
- googledrive: GoogleDriveFS = nonaktif (tanya dulu; butuh -Confirmed)
- crossdevice: manual di UI (MB privat 37,3)
- onedrive: tidak disarankan (MB privat 150,4)
- suspended-apps: SystemSettings, Video.UI berjalan (MB privat 149,7; butuh -Confirmed)
- osd, s20a: entri HKLM Run ada; belum dikenali, tidak diubah
- defender-exclusions: tidak diimplementasikan

Parse-check `tools\diet-apply.ps1`: 0 error. Keluaran Status: exit 0, stderr 0 byte.
- 2026-11-13 14:58 | radeon | Apply | StartCN nonaktif (keadaan lama: Ready); StartDVR nonaktif (keadaan lama: Ready) | MB sebelum: 404.4
- 2026-11-13 14:58 | ryzenmaster | Apply | AMDRyzenMasterSDKTask nonaktif (keadaan lama: Running) | MB sebelum: -
- 2026-11-13 14:58 | radeon | Undo | StartCN dikembalikan ke Ready; StartDVR dikembalikan ke Ready | MB sebelum: 404.4
- 2026-11-13 14:58 | ryzenmaster | Undo | AMDRyzenMasterSDKTask dikembalikan ke Running | MB sebelum: -
- 2026-11-13 15:06 | radeon | Apply | StartCN nonaktif (keadaan lama: Ready); StartDVR nonaktif (keadaan lama: Ready) | MB sebelum: 404.4
- 2026-11-13 15:06 | ryzenmaster | Apply | AMDRyzenMasterSDKTask nonaktif (keadaan lama: Running) | MB sebelum: -
