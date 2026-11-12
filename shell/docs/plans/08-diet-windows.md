# Fase 8 — Diet Windows di Luar Shell (bukan penggantian; tiap butir perlu persetujuan pengguna)

**Status (2026-11-12):** Task 1 selesai (`tools\diet-inventory.ps1`; keluaran 64 baris, target ≤60, dicatat sebagai deviasi). Task 2 Step 1–2 selesai (`tools\diet-apply.ps1`; parse-check 0 error; `-Item all -Action Status` exit 0). **Apply belum dijalankan.** Task 3 menunggu pengguna menyetujui dan menerapkan butir sendiri. Keadaan dan log: `diet-status.md`. Pertanyaan terbuka: GoogleDriveFS (apakah dipakai).

> Agen: `executing-plans`. Baca `00-index.md` (Global Constraints). **Aturan khusus fase ini:** agen hanya boleh
> menjalankan Task 1 (baca saja) dan menulis skrip. Setiap butir "Aksi" dijalankan **setelah pengguna menyetujui butir
> itu secara eksplisit**; perubahan HKLM/layanan/tugas terjadwal butuh admin → pengguna menjalankan skripnya sendiri.
> Semua aksi harus bisa dibatalkan (perintah "Batal" disimpan bersama cadangan).

**Goal:** Memangkas RAM proses berat yang bukan bagian shell, tanpa mengorbankan keamanan, driver, atau data.

**Data 2026-11-12 (mode biasa, RAM 14.075 MB, bebas 4.651 MB, privat semua proses ±12.562 MB):**
RadeonSoftware 356,2 + AMDRSSrcExt 146,7 MB; MsMpEng 422,7; svchost (43) 361,7; dwm 274,6; OneDrive 111,6 +
OneDrive.Sync.Service 63,5; SystemSettings 113,1 (Pengaturan terbuka/tersuspensi); RobloxPlayerBeta 113,2;
nectarlink-desktop 103,9; CrossDeviceService 70,5; WhatsApp.Root 57,4; Video.UI 40,2 (Film & TV tersuspensi);
OfficeClickToRun 39,1. Aplikasi kerja pengguna (zen, claude, alacritty, Orca, powershell) tidak termasuk diet.
**Autostart terbaca:** HKCU Run: RobloxPlayerBeta, OneDrive, Nectarlink, GoogleDriveFS,
MicrosoftEdgeAutoLaunch_*; HKLM Run: SecurityHealth, OSD, S20A (dua yang terakhir belum dikenali); tugas: `\StartCN`,
`\StartDVR` (Radeon Software), `\AMDRyzenMasterSDKTask` (Running), OneDrive Startup/Reporting/Update; layanan AMD:
Crash Defender, External Events Utility, AmdPpkgSvc (Automatic, Running).

**Jangan disentuh:** MsMpEng/Defender, SecurityHealth, dwm, csrss, lsass, svchost layanan Microsoft, driver AMD
(layanan External Events dibutuhkan fitur layar), `SuhuAman` (pelindung suhu milik pengguna), NectarLink, TextInputHost.

---

### Task 1: Inventaris (baca saja) `tools\diet-inventory.ps1`

**Files:** Create `tools\diet-inventory.ps1`, `docs\plans\diet-status.md`.
- [ ] **Step 1:** Skrip mencetak (ringkas, ≤ 60 baris): 25 proses teratas privat MB (dikelompokkan per nama, WebView2
  dikelompokkan per induk), entri Run HKCU/HKLM/WOW6432Node beserta status `StartupApproved` (aktif/nonaktif), isi folder
  Startup pengguna & umum, tugas terjadwal non-Microsoft yang aktif dengan pemicu logon/boot (`TaskPath`, nama, penulis,
  aksi), layanan non-Microsoft `Automatic` (nama, status, biner). Untuk `OSD` dan `S20A`: tampilkan jalur biner +
  `VersionInfo.CompanyName/FileDescription` agar bisa dikenali.
- [ ] **Step 2:** Jalankan, salin hasil (tanpa data pribadi selain nama aplikasi) ke `diet-status.md` sebagai titik awal.

### Task 2: Skrip aksi bisa-dibatalkan `tools\diet-apply.ps1`

**Files:** Create `tools\diet-apply.ps1` (`-Item <nama> -Action Apply|Undo|Status`), cadangan di
`HKCU\Software\Win12Shell\Diet\<nama>` (nilai lama) dan log `docs\plans\diet-status.md` (tanggal, butir, aksi, MB sebelum).
- [ ] **Step 1:** Implementasikan butir di bawah sebagai fungsi terpisah; butir yang butuh admin memeriksa
  `IsInRole(Administrator)` dan berhenti dengan pesan "Jalankan sebagai administrator" bila tidak. Tidak ada butir yang
  menghapus berkas/aplikasi; mematikan autostart memakai `StartupApproved` (nilai biner `03 00 00 00 ...` = nonaktif,
  sama seperti Pengelola Tugas) atau `Disable-ScheduledTask`, bukan menghapus entri.
- [ ] **Step 2:** Parse-check skrip (`[System.Management.Automation.Language.Parser]::ParseFile`) dan jalankan
  `-Action Status` untuk semua butir (baca saja). Jangan menjalankan Apply.

**Butir (urut perkiraan hemat terbesar; angka = data di atas):**

| Butir | Aksi | Batal | Dampak yang harus disampaikan ke pengguna |
|---|---|---|---|
| `radeon` (±500 MB) | `Disable-ScheduledTask \StartCN` dan `\StartDVR` (admin) | `Enable-ScheduledTask` | Driver tetap jalan; hilang: overlay Adrenalin, Instant Replay/rekam, tuning per game sampai Radeon Software dibuka manual |
| `ryzenmaster` | `Disable-ScheduledTask \AMDRyzenMasterSDKTask` (admin) | Enable | Hanya untuk Ryzen Master; cek dulu SuhuAman/alat suhu tidak bergantung padanya |
| `searchhost-normal` (±240 MB, eksperimen) | HKCU `Software\Microsoft\Windows\CurrentVersion\Search` `SearchboxTaskbarMode`=0, keluar-masuk, ukur | nilai lama | Belum terbukti mengurangi SearchHost; batalkan bila tidak ada efek |
| `roblox-run` | `StartupApproved\Run` RobloxPlayerBeta = nonaktif | aktif | Roblox tidak dimulai saat login; game tetap bisa dibuka |
| `edge-autolaunch` | `StartupApproved\Run` MicrosoftEdgeAutoLaunch_* = nonaktif | aktif | Edge tidak pra-muat saat login |
| `googledrive` | `StartupApproved\Run` GoogleDriveFS = nonaktif | aktif | Drive G: tidak tersedia sampai Google Drive dibuka manual — **tanya dulu apakah dipakai** |
| `crossdevice` (±70 MB) | Pengaturan > Bluetooth & perangkat > Perangkat seluler: matikan (pengguna di UI) | nyalakan | Fitur ponsel Windows hilang; NectarLink tidak terpengaruh |
| `onedrive` (±175 MB) | **Tidak disarankan**: wallpaper dan folder pengguna ada di OneDrive. Hanya opsi "jeda sinkronisasi" manual | — | Disebutkan saja |
| `suspended-apps` (±150 MB) | Tutup Pengaturan/Film & TV yang tersuspensi (`Stop-Process` hanya bila pengguna setuju saat itu) | buka lagi | Tidak ada; hanya membebaskan RAM saat itu |
| `osd`, `s20a` | Tentukan setelah Task 1 mengenali bineranya | — | Jangan diubah sebelum dikenali |
| `defender-exclusions` (opsional) | Pengecualian folder build (`C:\msys64`, `%TEMP%\win12build`) lewat `Add-MpPreference -ExclusionPath` (admin) | `Remove-MpPreference` | Mengurangi CPU saat build; menurunkan keamanan folder itu — hanya bila pengguna mau |

### Task 3: Ukur dan catat

- [ ] Setelah pengguna menerapkan butir apa pun: keluar-masuk Windows, tunggu 2 menit, jalankan Task 1 Step 1 lagi,
  catat selisih MB per butir di `diet-status.md`. Butir tanpa efek ≥ 10 MB → sarankan Undo.
