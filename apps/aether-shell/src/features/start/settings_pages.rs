//! The pages of Settings that the search finds.

use aether_shell_rt::prelude::*;
use aether_shell_core::search::{w12_search_build_fields, W12SearchFields};
use super::state::START;

/// The list of settings that can be found. Names and keywords are fixed; the search fields are made when needed.
pub(super) struct StSetting {
    pub name: &'static str,
    pub keywords: &'static str,
    pub uri: &'static str,
}

static ST_SETTINGS_READY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

// Local catalog of Windows Settings and AetherRS built-in tools/apps (searchable by English or Indonesian keywords).
pub(super) const ST_SETTINGS: &[StSetting] = &[
    // AetherRS built-in replacement apps & system tools (routed via apps::open_builtin when enabled)
    StSetting { name: "AetherRS", keywords: "aetherrs home settings start stop startup pengaturan shell dock notch theme", uri: "aethersettings.exe" },
    StSetting { name: "Task Manager", keywords: "task manager taskmgr processes performance cpu ram gpu startup", uri: "taskmgr.exe" },
    StSetting { name: "Disk Cleanup & Storage", keywords: "disk cleanup cleanmgr storage space temp recycle bin", uri: "cleanmgr.exe" },
    StSetting { name: "Fast File Search", keywords: "fast file search everything index find files ntfs", uri: "aethersearch.exe" },
    StSetting { name: "Volume Mixer", keywords: "volume mixer sndvol audio sound app volume", uri: "sndvol.exe" },
    StSetting { name: "Notepad", keywords: "notepad text editor catatan txt", uri: "notepad.exe" },
    StSetting { name: "Calculator", keywords: "calculator calc kalkulator math scientific programmer converter", uri: "calc.exe" },
    StSetting { name: "Clock", keywords: "clock jam alarm timer stopwatch focus world clock", uri: "ms-clock:" },
    StSetting { name: "Snipping Tool", keywords: "snipping tool screenshot screen capture annotate snip", uri: "snippingtool.exe" },
    StSetting { name: "Paint", keywords: "paint mspaint draw image editor sketch", uri: "mspaint.exe" },
    StSetting { name: "Camera", keywords: "camera webcam kamera photo video", uri: "microsoft.windows.camera:" },
    StSetting { name: "Photos", keywords: "photos foto picture image gallery viewer", uri: "ms-photos:" },
    StSetting { name: "Media Player", keywords: "media player music video mp3 mp4 audio", uri: "mswindowsvideo:" },
    // Explicit Side-by-side AetherRS entries (shown automatically alongside Windows apps when set to Side-by-side)
    StSetting { name: "AetherRS Task Manager", keywords: "aetherrs task manager taskmgr processes cpu ram", uri: "aethertaskmgr.exe" },
    StSetting { name: "AetherRS Disk Cleanup", keywords: "aetherrs disk cleanup cleanmgr storage temp", uri: "aethercleanup.exe" },
    StSetting { name: "AetherRS Volume Mixer", keywords: "aetherrs volume mixer sndvol audio sound", uri: "aethervolmixer.exe" },
    StSetting { name: "AetherRS Notepad", keywords: "aetherrs notepad text editor catatan", uri: "aethernotepad.exe" },
    StSetting { name: "AetherRS Calculator", keywords: "aetherrs calculator calc kalkulator", uri: "aethercalc.exe" },
    StSetting { name: "AetherRS Clock", keywords: "aetherrs clock jam alarm timer stopwatch", uri: "aetherclock.exe" },
    StSetting { name: "Aether Calendar", keywords: "aetherrs calendar kalender jadwal agenda events tasks tugas appointments reminder termine calendario", uri: "aethercalendar.exe" },
    StSetting { name: "AetherRS Store (Preview)", keywords: "aetherrs store toko themes icons cursors widgets addons discover", uri: "aetherstore.exe" },
    StSetting { name: "AetherRS Snipping Tool", keywords: "aetherrs snipping tool screenshot capture", uri: "aethersnip.exe" },
    StSetting { name: "AetherRS Sound Recorder", keywords: "aetherrs sound recorder voice audio microphone record rekam suara", uri: "aetherrecorder.exe" },
    StSetting { name: "AetherRS Camera", keywords: "aetherrs camera webcam kamera", uri: "aethercam.exe" },
    StSetting { name: "AetherRS Photos", keywords: "aetherrs photos foto picture gallery", uri: "aetherphotos.exe" },
    StSetting { name: "AetherRS Media Player", keywords: "aetherrs media player music video mp4", uri: "aethermedia.exe" },
    StSetting { name: "AetherRS File Explorer", keywords: "aetherrs files file explorer manager", uri: "aetherfiles.exe" },
    StSetting { name: "AetherRS System Tools", keywords: "aetherrs system tools admin hub diagnostics control panel", uri: "aetheradmin.exe" },
    StSetting { name: "PDF files", keywords: "aetherrs pdf reader viewer merge split print document dokumen", uri: "aethertools.exe --page=pdf" },
    StSetting { name: "Scan a document", keywords: "aetherrs scanner scan wia document ocr text pindai", uri: "aethertools.exe --page=scan" },
    StSetting { name: "Back up my files", keywords: "aetherrs backup cadangan external drive usb copy files", uri: "aethertools.exe --page=backup" },
    StSetting { name: "QR codes", keywords: "aetherrs qr code reader scanner generator wifi barcode", uri: "aethertools.exe --page=qr" },
    // 71-24 — Complete 8-category Windows Administration, Hardware, Diagnostics, Automation, Network, Security, Storage & Dev Tools
    StSetting { name: "Control Panel", keywords: "control control.exe control panel panel kontrol systemsteuerung panel de control", uri: "rundll32.exe shell32.dll,Control_RunDLL" },
    StSetting { name: "System Properties", keywords: "sysdm sysdm.cpl system properties computer name hardware protection remote", uri: "rundll32.exe shell32.dll,Control_RunDLL sysdm.cpl" },
    StSetting { name: "Advanced System Settings", keywords: "systempropertiesadvanced advanced system settings performance virtual memory profiles", uri: "SystemPropertiesAdvanced.exe" },
    StSetting { name: "Environment Variables", keywords: "environment variables env path sdk compiler java_home developer variabel lingkungan umgebungsvariablen", uri: "rundll32.exe sysdm.cpl,EditEnvironmentVariables" },
    StSetting { name: "Registry Editor", keywords: "registry editor regedit regedit.exe hkcu hklm registri", uri: "regedit.exe" },
    StSetting { name: "Local Group Policy Editor", keywords: "gpedit gpedit.msc group policy editor kebijakan grup", uri: "gpedit.msc" },
    StSetting { name: "System Configuration", keywords: "msconfig msconfig.exe boot startup safe mode konfigurasi sistem", uri: "msconfig.exe" },
    StSetting { name: "Computer Management", keywords: "compmgmt compmgmt.msc computer management manajemen komputer", uri: "compmgmt.msc" },
    StSetting { name: "Local Users and Groups", keywords: "lusrmgr lusrmgr.msc local users groups pengguna lokal", uri: "lusrmgr.msc" },
    StSetting { name: "Windows Features", keywords: "optionalfeatures optionalfeatures.exe turn windows features on or off wsl hyper-v fitur windows", uri: "OptionalFeatures.exe" },
    StSetting { name: "Component Services", keywords: "dcomcnfg comexp comexp.msc component services com+ dcom", uri: "comexp.msc" },
    StSetting { name: "Device Manager", keywords: "device manager devmgmt devmgmt.msc hardware drivers usb perangkat pengelola", uri: "devmgmt.msc" },
    StSetting { name: "Disk Management", keywords: "disk management diskmgmt diskmgmt.msc partitions volumes drives partisi", uri: "diskmgmt.msc" },
    StSetting { name: "Print Management", keywords: "printmanagement printmanagement.msc print server printer management", uri: "printmanagement.msc" },
    StSetting { name: "Sound Control Panel", keywords: "mmsys mmsys.cpl sound control panel playback recording audio devices", uri: "rundll32.exe shell32.dll,Control_RunDLL mmsys.cpl" },
    StSetting { name: "TPM Management", keywords: "tpm tpm.msc trusted platform module security chip", uri: "tpm.msc" },
    StSetting { name: "Storage Spaces", keywords: "storage spaces pool virtual disk", uri: "ms-settings:storagespaces" },
    StSetting { name: "Optimize Drives", keywords: "dfrgui dfrgui.exe defragment trim optimize drives ssd hdd", uri: "dfrgui.exe" },
    StSetting { name: "Resource Monitor", keywords: "resmon resmon.exe resource monitor cpu ram disk network", uri: "resmon.exe" },
    StSetting { name: "Performance Monitor", keywords: "perfmon perfmon.msc performance monitor counters", uri: "perfmon.msc" },
    StSetting { name: "Event Viewer", keywords: "event viewer eventvwr eventvwr.msc logs errors warnings crashes", uri: "eventvwr.msc" },
    StSetting { name: "Reliability Monitor", keywords: "reliability monitor perfmon rel crash history stability", uri: "perfmon.exe /rel" },
    StSetting { name: "System Information", keywords: "msinfo32 msinfo32.exe system information specs hardware informasi sistem systeminformationen", uri: "msinfo32.exe" },
    StSetting { name: "Windows Memory Diagnostic", keywords: "mdsched mdsched.exe memory diagnostic ram test", uri: "MdSched.exe" },
    StSetting { name: "DirectX Diagnostic Tool", keywords: "dxdiag dxdiag.exe directx gpu audio graphics diagnostic", uri: "dxdiag.exe" },
    StSetting { name: "Services", keywords: "services services.msc service manager background daemon", uri: "services.msc" },
    StSetting { name: "Task Scheduler", keywords: "taskschd taskschd.msc task scheduler jadwal tugas aufgabenplanung", uri: "taskschd.msc" },
    StSetting { name: "Network Connections", keywords: "ncpa ncpa.cpl network connections adapter ethernet wifi", uri: "rundll32.exe shell32.dll,Control_RunDLL ncpa.cpl" },
    StSetting { name: "Windows Defender Firewall", keywords: "firewall firewall.cpl defender firewall network protection", uri: "rundll32.exe shell32.dll,Control_RunDLL firewall.cpl" },
    StSetting { name: "Windows Defender Firewall with Advanced Security", keywords: "wf wf.msc advanced firewall rules inbound outbound", uri: "wf.msc" },
    StSetting { name: "Credential Manager", keywords: "credential manager keymgr saved passwords", uri: "rundll32.exe keymgr.dll,KRShowKeyMgr" },
    StSetting { name: "ODBC Data Sources", keywords: "odbc odbcad32 odbcad32.exe database data sources administrator", uri: "odbcad32.exe" },
    StSetting { name: "iSCSI Initiator", keywords: "iscsi iscsicpl iscsicpl.exe network storage", uri: "iscsicpl.exe" },
    StSetting { name: "Remote Desktop Connection", keywords: "mstsc mstsc.exe remote desktop rdp desktop jarak jauh", uri: "mstsc.exe" },
    StSetting { name: "Local Security Policy", keywords: "secpol secpol.msc local security policy audit", uri: "secpol.msc" },
    StSetting { name: "User Account Control Settings", keywords: "uac useraccountcontrolsettings elevation permissions", uri: "UserAccountControlSettings.exe" },
    StSetting { name: "System Restore", keywords: "rstrui rstrui.exe system restore rollback restore point", uri: "rstrui.exe" },
    StSetting { name: "Recovery Drive", keywords: "recoverydrive recoverydrive.exe usb recovery media", uri: "RecoveryDrive.exe" },
    StSetting { name: "Backup and Restore", keywords: "sdclt sdclt.exe backup and restore system image", uri: "sdclt.exe" },
    StSetting { name: "System Protection", keywords: "systempropertiesprotection system protection restore points vss", uri: "SystemPropertiesProtection.exe" },
    StSetting { name: "Command Prompt", keywords: "cmd cmd.exe command prompt console dos shell terminal prompt perintah eingabeaufforderung simbolo del sistema командная строка 命令提示符", uri: "cmd.exe" },
    StSetting { name: "Windows Terminal", keywords: "wt wt.exe windows terminal console shell cmd powershell", uri: "wt.exe" },
    StSetting { name: "PowerShell", keywords: "powershell powershell.exe pwsh pwsh.exe terminal shell script", uri: "powershell.exe" },
    StSetting { name: "Windows Subsystem for Linux", keywords: "wsl wsl.exe linux ubuntu bash subsystem", uri: "wsl.exe" },
    StSetting { name: "Hyper-V Manager", keywords: "hyper-v virtmgmt virtmgmt.msc virtual machine vm", uri: "virtmgmt.msc" },
    StSetting { name: "Windows Sandbox", keywords: "windows sandbox windowssandbox isolated desktop vm", uri: "WindowsSandbox.exe" },
    StSetting { name: "Character Map", keywords: "charmap charmap.exe character map symbols unicode peta karakter", uri: "charmap.exe" },
    StSetting { name: "File Explorer", keywords: "explorer explorer.exe file explorer files folders berkas penjelajah datei-explorer explorador проводник 文件资源管理器", uri: "explorer.exe" },
    // Windows Settings pages
    StSetting { name: "All Settings", keywords: "settings pengaturan preferences", uri: "ms-settings:" },
    StSetting { name: "System", keywords: "system sistem", uri: "ms-settings:system" },
    StSetting { name: "Display", keywords: "display monitor resolution scale hdr tampilan layar", uri: "ms-settings:display" },
    StSetting { name: "Sound", keywords: "sound audio volume speaker microphone suara", uri: "ms-settings:sound" },
    StSetting { name: "Notifications", keywords: "notifications notifikasi alerts", uri: "ms-settings:notifications" },
    StSetting { name: "Power & battery", keywords: "power battery sleep daya baterai", uri: "ms-settings:powersleep" },
    StSetting { name: "Storage", keywords: "storage disk drive cleanup penyimpanan", uri: "ms-settings:storagesense" },
    StSetting { name: "About PC", keywords: "about device pc computer specs tentang", uri: "ms-settings:about" },
    StSetting { name: "Bluetooth & devices", keywords: "bluetooth devices perangkat", uri: "ms-settings:bluetooth" },
    StSetting { name: "Wi-Fi", keywords: "wifi wi-fi network internet wireless jaringan", uri: "ms-settings:network-wifi" },
    StSetting { name: "Network & internet", keywords: "network internet status jaringan", uri: "ms-settings:network-status" },
    StSetting { name: "Ethernet", keywords: "ethernet wired network kabel", uri: "ms-settings:network-ethernet" },
    StSetting { name: "VPN", keywords: "vpn private network jaringan", uri: "ms-settings:network-vpn" },
    StSetting { name: "Airplane mode", keywords: "airplane flight network mode pesawat", uri: "ms-settings:network-airplanemode" },
    StSetting { name: "Mobile hotspot", keywords: "mobile hotspot tethering seluler", uri: "ms-settings:network-mobilehotspot" },
    StSetting { name: "Personalization", keywords: "personalization customize personalisasi", uri: "ms-settings:personalization" },
    StSetting { name: "Background", keywords: "wallpaper background image latar belakang", uri: "ms-settings:personalization-background" },
    StSetting { name: "Colors", keywords: "colors accent theme warna", uri: "ms-settings:personalization-colors" },
    StSetting { name: "Lock screen", keywords: "lock screen layar kunci", uri: "ms-settings:lockscreen" },
    StSetting { name: "Themes", keywords: "themes tema", uri: "ms-settings:themes" },
    StSetting { name: "Start settings", keywords: "start menu personalization-start mulai", uri: "ms-settings:personalization-start" },
    StSetting { name: "Taskbar settings", keywords: "taskbar personalization-taskbar bilah tugas", uri: "ms-settings:taskbar" },
    StSetting { name: "Installed apps", keywords: "apps installed programs uninstall aplikasi terinstal", uri: "ms-settings:appsfeatures" },
    StSetting { name: "Default apps", keywords: "default apps browser aplikasi bawaan", uri: "ms-settings:defaultapps" },
    StSetting { name: "Startup apps", keywords: "startup autostart apps aplikasi startup", uri: "ms-settings:startupapps" },
    StSetting { name: "Your info", keywords: "account user profile akun", uri: "ms-settings:yourinfo" },
    StSetting { name: "Sign-in options", keywords: "sign in login pin password opsi masuk", uri: "ms-settings:signinoptions" },
    StSetting { name: "Email & accounts", keywords: "email accounts school workplace akun", uri: "ms-settings:emailandaccounts" },
    StSetting { name: "Windows Update", keywords: "windows update upgrade pembaruan", uri: "ms-settings:windowsupdate" },
    StSetting { name: "Update history", keywords: "update history riwayat pembaruan", uri: "ms-settings:windowsupdate-history" },
    StSetting { name: "Windows Security", keywords: "security defender virus firewall keamanan", uri: "ms-settings:windowsdefender" },
    StSetting { name: "Privacy & security", keywords: "privacy permissions privasi izin", uri: "ms-settings:privacy" },
    StSetting { name: "Camera privacy", keywords: "camera privacy webcam privasi kamera", uri: "ms-settings:privacy-webcam" },
    StSetting { name: "Microphone privacy", keywords: "microphone privacy recording mikrofon", uri: "ms-settings:privacy-microphone" },
    StSetting { name: "Location privacy", keywords: "location privacy gps lokasi", uri: "ms-settings:privacy-location" },
    StSetting { name: "Accessibility", keywords: "accessibility magnifier narrator aksesibilitas", uri: "ms-settings:easeofaccess" },
    StSetting { name: "Date & time", keywords: "date time clock timezone tanggal waktu", uri: "ms-settings:dateandtime" },
    StSetting { name: "Language & region", keywords: "language region keyboard input bahasa", uri: "ms-settings:regionlanguage" },
    StSetting { name: "Printers & scanners", keywords: "printer scanner devices pencetak pemindai", uri: "ms-settings:printers" },
    StSetting { name: "Mobile devices", keywords: "phone mobile devices ponsel perangkat seluler", uri: "ms-settings:mobile-devices" },
    StSetting { name: "Game Bar", keywords: "game bar gaming xbox recorder", uri: "ms-settings:gaming-gamebar" },
    StSetting { name: "Windows Search settings", keywords: "search windows pencarian", uri: "ms-settings:search" },
    StSetting { name: "Clipboard", keywords: "clipboard history copy paste papan klip", uri: "ms-settings:clipboard" },
    StSetting { name: "Troubleshoot", keywords: "troubleshoot diagnosis pemecahan masalah", uri: "ms-settings:troubleshoot" },
];

/// Makes the settings' search fields, rebuilt when the active UI language changes so localized names match.
pub(super) fn st_settings_ensure() {
    static ST_SETTINGS_LANG_VER: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(u32::MAX));
    let cur_ver = crate::lang::version();
    if ST_SETTINGS_READY.get() && ST_SETTINGS_LANG_VER.get() == cur_ver {
        return;
    }
    let fields: Vec<W12SearchFields> = ST_SETTINGS
        .iter()
        .map(|st| {
            let localized = crate::lang::tr(st.name);
            let combined = if localized.as_ref() == st.name {
                format!("{} {}", st.name, st.keywords)
            } else {
                format!("{} {} {}", st.name, localized, st.keywords)
            };
            w12_search_build_fields(&combined).unwrap_or(W12SearchFields {
                lower: Vec::new(),
                initials: Vec::new(),
            })
        })
        .collect();
    *START.settings.borrow_mut() = fields;
    ST_SETTINGS_LANG_VER.set(cur_ver);
    ST_SETTINGS_READY.set(true);
}

/// True when a `ST_SETTINGS` entry is an app/system tool rather than a `ms-settings:` Windows Settings page.
pub(super) fn st_setting_is_app(index: usize) -> bool {
    ST_SETTINGS
        .get(index)
        .is_some_and(|st| !st.uri.starts_with("ms-settings:"))
}
