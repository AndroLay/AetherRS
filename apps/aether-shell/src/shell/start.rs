//! The Start menu's data: the index of programs, all apps, searching, right-click menus and the results' icons.
use std::ffi::c_void;
use std::collections::HashSet;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

use windows::core::PCSTR;
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, FILE_ATTRIBUTE_DIRECTORY, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::Com::{
    CoFreeUnusedLibraries, CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx,
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
    TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFO,
    CMINVOKECOMMANDINFOEX, FOLDERID_AppsFolder, IContextMenu, IContextMenu2, IContextMenu3,
    IEnumShellItems, IShellFolder, IShellItem, IShellItem2, KF_FLAG_DEFAULT, SHBindToParent,
    SHGetKnownFolderItem, SHParseDisplayName, ShellExecuteW, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING, FOLDERID_CommonPrograms, FOLDERID_Programs, SHCNRF_SOURCE,
    SHChangeNotifyEntry, SHChangeNotifyRegister, SHGetKnownFolderIDList,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, PrivateExtractIconsW, HICON};
use windows::core::Interface;
use windows::Win32::Graphics::Imaging::IWICBitmapSource;

use super::prelude::*;

// Size of the panel and limits of its lists.
pub const START_W: i32 = 860;
/// 680, so unified Pinned + Recommended + All + Right Hub fit comfortably.
pub const START_H: i32 = 680;
pub const START_PINS: i32 = 24;
pub const START_MAXQ: i32 = 63;
pub const START_HITS: i32 = 24;
pub const ST_APP_INDEX_MAX: i32 = 4000;
pub const ST_ALLAPP_MAX: i32 = ST_APP_INDEX_MAX + MAXAPPS;

// Kinds of results, kept in `StHit.kind`.
pub const ST_HIT_APP_INDEX: i32 = 0;
pub const ST_HIT_APP_LIST: i32 = 1;
pub const ST_HIT_SETTING: i32 = 2;
pub const ST_HIT_FILE: i32 = 3;
pub const ST_HIT_CALC: i32 = 4;
pub const ST_HIT_CMD: i32 = 5;

/// One search result.
pub type StHit = W12SearchHit;

/// One entry of the shell:AppsFolder index. The UI thread makes the icon when the index is taken over
/// (`st_idx_install`), not the background thread.
pub struct StIdx {
    pub name: String,
    pub id: String,
    pub fields: W12SearchFields,
    /// The real exe path (the target's PKEY); empty when it isn't a file with a drive letter. The icon comes from
    /// here when there is one.
    pub exe: String,
    pub icon: Icon,
    pub icon_tried: bool,
    /// Asked for, not here yet.
    pub icon_asked: bool,
}

/// One entry from the background thread. Only holds data that may cross threads.
pub struct StIdxEntry {
    pub name: String,
    pub id: String,
    pub fields: W12SearchFields,
    pub exe: String,
}

/// The background thread's result. Sent to the UI through LPARAM as a `Box`.
pub struct StIdxBuild {
    pub v: Vec<StIdxEntry>,
    /// How long listing took on the background thread (ms), for the log.
    pub ms: u32,
}

/// The list of settings that can be found. Names and keywords are fixed; the search fields are made when needed.
pub struct StSetting {
    pub name: &'static str,
    pub keywords: &'static str,
    pub uri: &'static str,
}

/// A row of all apps. `kind` 0 = the shell:AppsFolder index, 1 = a special app of apps.txt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StAllAppRef {
    pub kind: i32,
    pub reference: i32,
}

/// A program's search fields. `snapshot` keeps the name they were made from; when it changes, they are made again.
#[derive(Default)]
pub struct StAppSearchFields {
    pub used: bool,
    pub snapshot: String,
    pub fields: Option<W12SearchFields>,
}

/// Precomputed display metadata for one All Apps row (zero heap allocations in the render loop).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StAllRowMeta {
    pub group: &'static str,
    pub group_ch: char,
    pub starts_group: bool,
}

pub const ALPHA_LABELS: [&str; 26] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M",
    "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
];

/// Map a lowercased leading character to its static group header (`"A"`..`"Z"` or `"#"`).
pub fn st_group_label(c: char) -> (&'static str, char) {
    if c.is_ascii_alphabetic() {
        let up = c.to_ascii_uppercase();
        let idx = (up as u8 - b'A') as usize;
        (ALPHA_LABELS[idx], up)
    } else {
        ("#", '#')
    }
}

// The state of Start and its search. Copy values are in a Cell; lists and strings in a RefCell.
pub static ST_ALL_APPS: SyncCell<RefCell<Vec<StAllAppRef>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static ST_ALL_META: SyncCell<RefCell<Vec<StAllRowMeta>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static ST_ALL_IDX_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static ST_ALL_N_APPS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static ST_ALL_SCROLL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ST_ALL_SELECTED: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static ST_ALL_ROW_STEP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ST_ALL_VIEW_HEIGHT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ST_IDX: SyncCell<RefCell<Vec<StIdx>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static ST_IDX_BUSY: AtomicBool = AtomicBool::new(false);
pub static ST_IDX_TICK: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
pub static ST_IDX_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// The index has to be scanned again: the Start Menu or AppsFolder changed since.
pub static ST_IDX_DIRTY: AtomicBool = AtomicBool::new(false);
/// The shell's messages about the Start Menu folders are registered.
pub static ST_NOTIFY_ON: AtomicBool = AtomicBool::new(false);
/// How long to wait after a change (ms).
pub const APPIDX_DEBOUNCE_MS: u32 = 1_500;
/// Safety-net rescan of the app index, in ms. Installs send a notification, and opening Start rescans anyway;
/// every scan makes Windows look up all packaged apps, so it must not run all day.
pub const APPIDX_POLL_MS: u32 = 600_000;
/// SHCNE_ALLEVENTS (the same value as in desk_icons.rs).
const ST_SHCNE_ALL: i32 = 0x7FFF_FFFF;
pub static ST_HITS: SyncCell<RefCell<Vec<StHit>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static ST_N_HITS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ST_SEL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ST_HITS_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static ST_HITS_FS_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static ST_CALC: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ST_CMD_TEXT: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ST_FS_SENT_Q: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ST_FS_SENT_CAP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ST_FS_SENT_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static ST_NO_ICON: SyncCell<RefCell<Icon>> = SyncCell::new(RefCell::new(Icon::new()));
pub static ST_QUERY: SyncCell<RefCell<[u16; 64]>> = SyncCell::new(RefCell::new([0u16; 64]));
pub static ST_USER: SyncCell<RefCell<[u16; 128]>> = SyncCell::new(RefCell::new([0u16; 128]));
pub static ST_USER_OK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static ST_PIN: SyncCell<RefCell<Vec<i32>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static ST_REC: SyncCell<RefCell<Vec<i32>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static ST_LISTS_READY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Power menu: 0 closed, 1 list, 2 asks before Restart, 3 asks before Shut down.
pub static ST_POWER: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// NectarLink: 0 not installed, 1 installed but not running, 2 running.
pub static ST_NL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ST_NL_EXE: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ST_NL_ICON: SyncCell<RefCell<Icon>> = SyncCell::new(RefCell::new(Icon::new()));
pub static ST_SETTINGS_READY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static ST_SETTING_FIELDS: SyncCell<RefCell<Vec<W12SearchFields>>> = SyncCell::new(RefCell::new(Vec::new()));
static ST_SETTING_ICONS: SyncCell<RefCell<Vec<(bool, Icon)>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static ST_APP_SEARCH: SyncCell<RefCell<Vec<StAppSearchFields>>> = SyncCell::new(RefCell::new(Vec::new()));
/// The handler of the right-click menu that is open (for WM_MENUCHAR/WM_INITMENUPOPUP through HandleMenuMsg).
pub static ST_CONTEXT_MENU2: SyncCell<RefCell<Option<IContextMenu2>>> = SyncCell::new(RefCell::new(None));
pub static ST_CONTEXT_MENU3: SyncCell<RefCell<Option<IContextMenu3>>> = SyncCell::new(RefCell::new(None));

// Local catalog of Windows Settings and AetherRS built-in tools/apps (searchable by English or Indonesian keywords).
const ST_SETTINGS: &[StSetting] = &[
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
fn st_settings_ensure() {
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
    *ST_SETTING_FIELDS.borrow_mut() = fields;
    ST_SETTINGS_LANG_VER.set(cur_ver);
    ST_SETTINGS_READY.set(true);
}

/// Makes the programs' search fields again when a name changed. The names are copied, so that `APPS` isn't borrowed
/// meanwhile.
pub fn st_app_search_ensure() {
    let count = apps_count().clamp(0, MAXAPPS) as usize;
    let names: Vec<String> = APPS.borrow().iter().take(count).map(|a| a.name.clone()).collect();
    let slots = MAXAPPS as usize;
    let mut sf = ST_APP_SEARCH.borrow_mut();
    if sf.len() < slots {
        sf.resize_with(slots, StAppSearchFields::default);
    }
    for (i, slot) in sf.iter_mut().enumerate().take(slots) {
        match names.get(i) {
            Some(name) => {
                if slot.used && slot.snapshot == *name && slot.fields.is_some() {
                    continue;
                }
                slot.used = true;
                slot.snapshot = name.clone();
                slot.fields = w12_search_build_fields(name);
            }
            None => {
                *slot = StAppSearchFields::default();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The shell:AppsFolder index
// ---------------------------------------------------------------------------

/// Has the index ever been taken over?
static ST_IDX_LOADED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// Reads a PWSTR that belongs to COM, then frees it.
fn st_take_pwstr(p: PWSTR) -> String {
    if p.0.is_null() {
        return String::new();
    }
    // SAFETY: p comes from IShellItem::GetDisplayName (CoTaskMem) and isn't used after it is freed here.
    unsafe {
        let text = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const c_void));
        text
    }
}

/// The real exe path of an AppsFolder item (the target's PKEY, as in `app_from_shell_item`). Empty when it isn't a
/// path with a drive letter (e.g. Store apps).
fn st_idx_exe(item: &IShellItem) -> String {
    let Ok(si2) = item.cast::<IShellItem2>() else {
        return String::new();
    };
    // SAFETY: GetString with a fixed property key; st_take_pwstr frees its PWSTR.
    let Ok(p) = (unsafe { si2.GetString(&PK_TARGET) }) else {
        return String::new();
    };
    let target = st_take_pwstr(p);
    let b = target.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
        target
    } else {
        String::new()
    }
}

/// The icon straight from the exe on disk (`PrivateExtractIconsW`), past the shell's icon cache, which can be old
/// after an update. Nothing is kept: one HICON is made and destroyed. None on failure.
fn st_exe_icon(path: &str, px: i32) -> Option<IWICBitmapSource> {
    if path.is_empty() || path.encode_utf16().count() >= 260 {
        return None;
    }
    let mut buf = [0u16; 260];
    for (i, c) in path.encode_utf16().enumerate() {
        buf[i] = c;
    }
    let mut hi = [HICON(null_mut())];
    // SAFETY: buf ends with a NUL (the rest is zero) and lives during the call; hi has one slot for the first icon.
    let _ = unsafe { PrivateExtractIconsW(&buf, 0, px, px, Some(&mut hi), None, 0) };
    if hi[0].0.is_null() {
        return None;
    }
    let out = icon_from_hicon(hi[0], px);
    // SAFETY: PrivateExtractIconsW made this HICON above, and it hasn't been destroyed.
    let _ = unsafe { DestroyIcon(hi[0]) };
    out
}

/// Legacy or shell-toggle Start Menu entries that must never appear inside Start
/// (on/off control now lives exclusively in the AetherRS Home app).
pub fn is_hidden_start_entry(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    matches!(
        n.as_str(),
        "aetherrs on" | "aetherrs off" | "aether on" | "aether off" | "aetherrs penuh"
    ) || (n.len() == 8 && n.starts_with("win") && n.ends_with(" on"))
        || (n.len() == 9 && n.starts_with("win") && n.ends_with(" off"))
}

/// Lists shell:AppsFolder. Entries without a name or id, or whose search fields can't be made, are skipped without
/// stopping. Every COM object is released here.
fn st_idx_enumerate() -> Vec<StIdxEntry> {
    let mut out: Vec<StIdxEntry> = Vec::new();
    // SAFETY: called on a background thread after CoInitializeEx; the wrappers of windows-rs release the COM
    // pointers.
    unsafe {
        let Ok(apps) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else {
            return out;
        };
        let Ok(en) = apps.BindToHandler::<_, IEnumShellItems>(None::<&IBindCtx>, &BHID_EnumItems) else {
            return out;
        };
        while out.len() < ST_APP_INDEX_MAX as usize {
            let mut slot: [Option<IShellItem>; 1] = [None];
            let mut fetched: u32 = 0;
            if en.Next(&mut slot, Some(&mut fetched as *mut u32)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = slot[0].take() else {
                break;
            };
            let name = match item.GetDisplayName(SIGDN_NORMALDISPLAY) {
                Ok(p) => st_take_pwstr(p),
                Err(_) => String::new(),
            };
            let id = match item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) {
                Ok(p) => st_take_pwstr(p),
                Err(_) => String::new(),
            };
            if name.is_empty() || id.is_empty() || is_hidden_start_entry(&name) {
                continue;
            }
            // "File Explorer" opens the replaced File Explorer (shell_open_with) when [files] own=1; the old names
            // (AetherRS Explorer, AetherRS Files) can still be found.
            let explorer = id.eq_ignore_ascii_case("Microsoft.Windows.Explorer");
            let name = if explorer { "File Explorer".to_string() } else { name };
            let search = if explorer { format!("{name} AetherRS Explorer AetherRS Files") } else { name.clone() };
            let Some(fields) = w12_search_build_fields(&search) else {
                continue;
            };
            let exe = st_idx_exe(&item);
            out.push(StIdxEntry { name, id, fields, exe });
        }
    }
    st_idx_add_start_menu(&mut out);
    out
}

/// Launch/parsing target of an index entry: `shell:AppsFolder\<id>`, or the shortcut path itself for entries
/// found by `st_idx_add_start_menu`.
pub fn st_idx_target(id: &str) -> String {
    let b = id.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
        id.to_string()
    } else {
        format!("shell:AppsFolder\\{id}")
    }
}

/// Shell display name of a file (localized via desktop.ini, e.g. "LiveCaptions.lnk" -> "Live captions").
/// Runs on the COM-initialized index thread.
fn st_shell_display_name(path: &str) -> Option<String> {
    let w = to_wide_z(path);
    // SAFETY: w is NUL-terminated and lives for the call; the COM wrapper releases the item.
    let item: IShellItem = unsafe {
        windows::Win32::UI::Shell::SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None::<&IBindCtx>)
    }
    .ok()?;
    // SAFETY: the returned PWSTR is freed by st_take_pwstr.
    let name = st_take_pwstr(unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?);
    (!name.is_empty()).then_some(name)
}

/// Shortcuts in the Start menu folders that shell:AppsFolder does not list yet. Windows refreshes that list
/// in a scan run by Explorer, so in full shell mode a newly installed app (or AetherRS Settings) would stay
/// missing from Start. Like Windows, uninstallers and the Startup folder are left out. Matched by display
/// name; the entry id is the .lnk path.
fn st_idx_add_start_menu(out: &mut Vec<StIdxEntry>) {
    let mut known: std::collections::HashSet<String> = out.iter().map(|e| e.name.to_lowercase()).collect();
    let roots = [("APPDATA", r"Microsoft\Windows\Start Menu\Programs"), ("ProgramData", r"Microsoft\Windows\Start Menu\Programs")];
    for (var, sub) in roots {
        let Ok(base) = std::env::var(var) else {
            continue;
        };
        let mut stack = vec![(std::path::Path::new(&base).join(sub), 0u32)];
        while let Some((dir, depth)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for ent in rd.flatten() {
                if out.len() >= ST_APP_INDEX_MAX as usize {
                    return;
                }
                let path = ent.path();
                let Ok(ft) = ent.file_type() else {
                    continue;
                };
                if ft.is_dir() {
                    let startup = depth == 0 && ent.file_name().eq_ignore_ascii_case("Startup");
                    if depth < 4 && !startup {
                        stack.push((path, depth + 1));
                    }
                    continue;
                }
                let is_lnk = path.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk"));
                let (Some(stem), Some(full)) = (path.file_stem().and_then(|s| s.to_str()), path.to_str()) else {
                    continue;
                };
                let lower = stem.to_lowercase();
                // Most shortcuts are already listed under their file name: no display-name lookup for those.
                if !is_lnk || lower.is_empty() || lower.contains("uninstall") || is_hidden_start_entry(&lower) || known.contains(&lower) {
                    continue;
                }
                let name = st_shell_display_name(full).unwrap_or_else(|| stem.to_string());
                if is_hidden_start_entry(&name) || !known.insert(name.to_lowercase()) {
                    continue;
                }
                let Some(fields) = w12_search_build_fields(&name) else {
                    continue;
                };
                out.push(StIdxEntry { name, id: full.to_string(), fields, exe: String::new() });
            }
        }
    }
}

static ST_IDX_QUEUE: aether_core::sync::MsgQueue<StIdxBuild> = aether_core::sync::MsgQueue::new();

/// The index's background thread: lists the programs, then sends a `StIdxBuild` to the main window with
/// WM_W12_APPIDX.
fn st_idx_thread(host: isize) {
    let _com = aether_core::com::ComGuard::mta();
    let t0 = std::time::Instant::now();
    let v = st_idx_enumerate();
    let ms = t0.elapsed().as_millis() as u32;
    drop(_com);

    if ST_IDX_QUEUE.post_raw(host, WM_W12_APPIDX, 0, StIdxBuild { v, ms }).is_err() {
        ST_IDX_DIRTY.store(true, AtomicOrdering::SeqCst);
        ST_IDX_BUSY.store(false, AtomicOrdering::SeqCst);
    }
}

/// Updates the index in the background when it was never taken over or the last update is more than 3 seconds ago, so
/// that a newly installed program soon appears in Start. Icons are only loaded again when the list changed (see
/// `st_idx_install`).
pub fn st_idx_refresh() {
    // SAFETY: GetTickCount has no conditions.
    let now = unsafe { GetTickCount64() };
    if ST_IDX_LOADED.get() && now.saturating_sub(ST_IDX_TICK.get()) < 3_000 {
        return;
    }
    st_idx_spawn();
}

/// Lists the programs on a background thread when that isn't running already. False when it didn't start.
fn st_idx_spawn() -> bool {
    if ST_IDX_BUSY
        .compare_exchange(false, true, AtomicOrdering::SeqCst, AtomicOrdering::SeqCst)
        .is_err()
    {
        return false;
    }
    // The listing starts now: a change after this marks the index as old again.
    ST_IDX_DIRTY.store(false, AtomicOrdering::SeqCst);
    let host = MSG.get().0 as isize;
    let spawned = std::thread::Builder::new()
        .name("w12-appidx".into())
        .spawn(move || st_idx_thread(host));
    if spawned.is_err() {
        ST_IDX_DIRTY.store(true, AtomicOrdering::SeqCst);
        ST_IDX_BUSY.store(false, AtomicOrdering::SeqCst);
        return false;
    }
    true
}

/// Scans again without the time limit: for change messages, the regular scan and the start. When a listing is still
/// running, the index is marked as old and `st_idx_install` plans another scan.
pub fn st_idx_refresh_now() {
    if ST_IDX_BUSY.load(AtomicOrdering::SeqCst) {
        ST_IDX_DIRTY.store(true, AtomicOrdering::SeqCst);
        return;
    }
    st_idx_spawn();
}

/// The Start Menu changed (WM_W12_STARTNOTIFY): mark the index as old and wait. Several messages in a row cause only
/// one scan, after `APPIDX_DEBOUNCE_MS` without a new one.
pub fn st_idx_notify_changed() {
    ST_IDX_DIRTY.store(true, AtomicOrdering::SeqCst);
    // The first message after a quiet time is answered almost at once; an installer that sends many waits for its end.
    // SAFETY: GetTickCount has no conditions.
    let quiet = unsafe { GetTickCount64() }.saturating_sub(ST_IDX_TICK.get()) > 10_000;
    set_timer(T_APPIDX_DEBOUNCE, if quiet { 300 } else { APPIDX_DEBOUNCE_MS });
}

/// Registers for the shell's messages about the Start Menu folders (all users and this user, with subfolders) and
/// AppsFolder. Called once at the start. If it fails, the regular scan still finds changes.
pub fn st_idx_register_notify() {
    if ST_NOTIFY_ON.load(AtomicOrdering::SeqCst) {
        return;
    }
    let h = MSG.get();
    if h.0.is_null() {
        return;
    }
    let mut entries: Vec<SHChangeNotifyEntry> = Vec::new();
    // SAFETY: the pidls from SHGetKnownFolderIDList stay alive as long as the process (SHChangeNotifyRegister refers
    // to them).
    unsafe {
        for (fid, rekursif) in [
            (&FOLDERID_CommonPrograms, true),
            (&FOLDERID_Programs, true),
            (&FOLDERID_AppsFolder, false),
        ] {
            if let Ok(p) = SHGetKnownFolderIDList(fid, 0, None) {
                entries.push(SHChangeNotifyEntry { pidl: p, fRecursive: rekursif.into() });
            }
        }
        if entries.is_empty() {
            crate::log::log("appidx: Start Menu folder not found; periodic scans only");
            return;
        }
        // SHCNRF_InterruptLevel | SHCNRF_ShellLevel (as in desk_icons.rs, ensure_notify).
        let id = SHChangeNotifyRegister(
            h,
            SHCNRF_SOURCE(0x1 | 0x2),
            ST_SHCNE_ALL,
            WM_W12_STARTNOTIFY,
            entries.len() as i32,
            entries.as_ptr(),
        );
        if id == 0 {
            crate::log::log("appidx: SHChangeNotifyRegister failed; periodic scans only");
            return;
        }
    }
    ST_NOTIFY_ON.store(true, AtomicOrdering::SeqCst);
}

/// Takes over the latest index from the background thread. Called on `WM_W12_APPIDX` (core_c4b).
pub fn st_idx_install(_lp: LPARAM) {
    ST_IDX_BUSY.store(false, AtomicOrdering::SeqCst);
    // Changes that came during the listing aren't in it yet: plan another scan.
    if ST_IDX_DIRTY.load(AtomicOrdering::SeqCst) {
        set_timer(T_APPIDX_DEBOUNCE, APPIDX_DEBOUNCE_MS);
    }
    let Some(StIdxBuild { v, ms }) = ST_IDX_QUEUE.drain().into_iter().last() else {
        return;
    };
    if v.is_empty() && ST_IDX_LOADED.get() {
        return;
    }
    super::app_watch::sort_out(&v);
    // the list is the same as before → keep the icons that are loaded (no flicker).
    if ST_IDX_LOADED.get() {
        let same = {
            let idx = ST_IDX.borrow();
            idx.len() == v.len()
                && idx.iter().zip(v.iter()).all(|(a, b)| a.name == b.name && a.id == b.id && a.exe == b.exe)
        };
        if same {
            // SAFETY: GetTickCount has no conditions.
            ST_IDX_TICK.set(unsafe { GetTickCount64() });
            return;
        }
    }
    let n = v.len();
    let fresh: Vec<StIdx> = v
        .into_iter()
        .map(|e| StIdx {
            name: e.name,
            id: e.id,
            fields: e.fields,
            exe: e.exe,
            icon: Icon::new(),
            icon_tried: false,
            icon_asked: false,
        })
        .collect();
    let mut old = std::mem::replace(&mut *ST_IDX.borrow_mut(), fresh);
    for e in old.iter_mut() {
        icon_free(&mut e.icon);
    }
    ST_IDX_LOADED.set(true);
    ST_IDX_GEN.set(ST_IDX_GEN.get() + 1);
    // SAFETY: GetTickCount has no conditions.
    ST_IDX_TICK.set(unsafe { GetTickCount64() });
    ST_N_HITS.set(0);
    crate::log::log(&format!("appidx: list changed, {n} apps (read in {ms} ms)"));
    st_search();
    // Start is open: draw it again, so that new programs appear at once, not only while typing or in All apps.
    if PANEL_OPEN.get() == PN_START {
        let pan = PAN.get();
        if !pan.0.is_null() {
            // pan is the panel's window; w12_invalidate posts WM_W12_RENDER for layered panels.
            let _ = w12_invalidate(pan, None, false);
        }
    } else {
        trim_soon();
    }
}

// ---------------------------------------------------------------------------
// The list of all apps
// ---------------------------------------------------------------------------

/// Forgets the list of all apps. `ST_ALL_N_APPS` is only a cache key (the number of APPS on the taskbar), never the
/// number of rows.
pub fn st_all_len() -> i32 {
    ST_ALL_APPS.borrow().len() as i32
}

pub fn st_all_apps_invalidate() {
    ST_ALL_IDX_GEN.set(-1);
    ST_ALL_N_APPS.set(-1);
}

/// Zero-copy access to the display name of an All Apps row without cloning per frame.
pub fn st_all_app_with_name<R>(r: StAllAppRef, f: impl FnOnce(&str) -> R) -> R {
    if r.kind == 0 {
        let idx = ST_IDX.borrow();
        let s = idx.get(r.reference as usize).map_or("", |e| e.name.as_str());
        f(s)
    } else {
        let apps = APPS.borrow();
        let s = apps.get(r.reference as usize).map_or("", |a| a.name.as_str());
        f(s)
    }
}

/// The name of a row of all apps. Out of range → empty.
pub fn st_all_app_name(r: StAllAppRef) -> String {
    st_all_app_with_name(r, str::to_string)
}

/// The first letter of the name in lower case, for sorting and jumping. Empty name → '\0'.
pub fn st_first_lower(name: &str) -> char {
    name.chars()
        .next()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .unwrap_or('\0')
}

/// Builds the list of all apps: the shell:AppsFolder index, then apps.txt without duplicates (case ignored), sorted
/// by name. Skipped while the cached list is still right.
pub fn st_all_apps_ensure() {
    let napps = apps_count();
    if ST_ALL_IDX_GEN.get() == ST_IDX_GEN.get() && ST_ALL_N_APPS.get() == napps {
        return;
    }
    // (name in lower case, reference). `seen` is only used to find duplicates from apps.txt.
    let mut list: Vec<(String, StAllAppRef)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    {
        let idx = ST_IDX.borrow();
        for (i, e) in idx.iter().enumerate().take(ST_APP_INDEX_MAX as usize) {
            let key = e.name.to_lowercase();
            seen.insert(key.clone());
            list.push((key, StAllAppRef { kind: 0, reference: i as i32 }));
        }
    }
    {
        let apps = APPS.borrow();
        for (i, a) in apps.iter().enumerate().take(napps.clamp(0, MAXAPPS) as usize) {
            if list.len() >= ST_ALLAPP_MAX as usize {
                break;
            }
            if a.name.is_empty() {
                continue;
            }
            let key = a.name.to_lowercase();
            if seen.contains(&key) {
                continue;
            }
            seen.insert(key.clone());
            list.push((key, StAllAppRef { kind: 1, reference: i as i32 }));
        }
    }
    list.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.kind.cmp(&b.1.kind))
            .then(a.1.reference.cmp(&b.1.reference))
    });
    let n = list.len();
    let mut refs = Vec::with_capacity(n);
    let mut meta = Vec::with_capacity(n);
    let mut prev_ch = '\0';
    for (key, r) in list {
        let first = key.chars().next().unwrap_or('\0');
        let (group, group_ch) = st_group_label(first);
        let starts_group = group_ch != prev_ch;
        prev_ch = group_ch;
        refs.push(r);
        meta.push(StAllRowMeta { group, group_ch, starts_group });
    }
    *ST_ALL_APPS.borrow_mut() = refs;
    *ST_ALL_META.borrow_mut() = meta;
    ST_ALL_IDX_GEN.set(ST_IDX_GEN.get());
    ST_ALL_N_APPS.set(napps);
    if n == 0 {
        ST_ALL_SELECTED.set(-1);
    } else {
        let sel = ST_ALL_SELECTED.get();
        if sel < 0 || (sel as usize) >= n {
            ST_ALL_SELECTED.set(0);
        }
    }
}

/// The parsing name of a row of all apps. None out of range.
pub fn st_all_app_parsing_name(index: i32) -> Option<String> {
    let r = ST_ALL_APPS.borrow().get(index as usize).copied()?;
    if r.kind == 0 {
        let idx = ST_IDX.borrow();
        let e = idx.get(r.reference as usize)?;
        return Some(st_idx_target(&e.id));
    }
    let apps = APPS.borrow();
    let a = apps.get(r.reference as usize)?;
    if !a.aumid.is_empty() {
        return Some(format!("shell:AppsFolder\\{}", a.aumid));
    }
    Some(if a.launch.is_empty() {
        a.exe.clone()
    } else {
        a.launch.clone()
    })
}

/// Opens a row of all apps. Special apps open through `start_pick`.
pub fn st_all_app_open(index: i32) {
    let Some(r) = ST_ALL_APPS.borrow().get(index as usize).copied() else {
        return;
    };
    if r.kind == 1 {
        start_pick(r.reference);
        return;
    }
    let Some(uri) = st_all_app_parsing_name(index) else {
        return;
    };
    panel_close();
    pan_uri(&uri);
}

/// Height of a row of all apps. S(40) until it was measured.
fn st_all_row_step() -> i32 {
    let v = ST_ALL_ROW_STEP.get();
    if v > 0 {
        v
    } else {
        s(40.0)
    }
}

/// Visible height of the list of all apps. S until it was measured.
fn st_all_view_height() -> i32 {
    let v = ST_ALL_VIEW_HEIGHT.get();
    if v > 0 {
        v
    } else {
        s(400.0)
    }
}

/// The furthest scroll position of all apps.
pub fn st_all_apps_max_scroll() -> i32 {
    let content = ST_ALL_APPS.borrow().len() as i32 * st_all_row_step();
    (content - st_all_view_height()).max(0)
}

/// Clamps the scroll position of all apps to [0, max].
pub fn st_all_apps_clamp_scroll() {
    let max = st_all_apps_max_scroll();
    ST_ALL_SCROLL.set(ST_ALL_SCROLL.get().clamp(0, max));
}

/// Goes to the first row that starts with `letter` (0 = a ... 25 = z). Uses precomputed `ST_ALL_META`
/// for zero-allocation O(log N) lookup.
pub fn start_all_apps_jump_to_letter(letter: i32) {
    st_all_apps_ensure();
    if !(0..=25).contains(&letter) {
        return;
    }
    let lo = {
        let meta = ST_ALL_META.borrow();
        let n = meta.len();
        if n == 0 {
            return;
        }
        let target = char::from(b'A' + letter as u8);
        // '#' entries sort before 'A'..'Z' in ASCII order, matching `list.sort_by` on lowercased names.
        meta.partition_point(|m| m.group_ch < target).min(n - 1)
    };
    ST_ALL_SELECTED.set(lo as i32);
    // scroll smoothly to the letter instead of jumping
    super::start_draw::all_scroll_to(lo as i32 * st_all_row_step());
}

// ---------------------------------------------------------------------------
// Search results: adding, names, and the clipboard
// ---------------------------------------------------------------------------

/// The last file results, or None when there are none yet.
pub(crate) fn st_fs_result() -> Option<&'static FsResult> {
    let p = FS_RES.get();
    if p.is_null() {
        None
    } else {
        // SAFETY: filesearch owns the pointer; it is only read briefly on the UI thread and the result is copied.
        Some(unsafe { &*p })
    }
}

/// Copies a UTF-16 string up to its NUL (or all of the buffer) into a String.
fn st_wide_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Adds a result to the best START_HITS.
fn st_add_hit(hit: StHit) {
    let mut hits = ST_HITS.borrow_mut();
    if hits.len() != START_HITS as usize {
        hits.resize(START_HITS as usize, StHit::default());
    }
    let mut n = ST_N_HITS.get();
    w12_search_top_add(&mut hits[..], Some(&mut n), Some(&hit));
    ST_N_HITS.set(n);
}

/// Built-in Command Palette actions triggered with `>` in Start Search (`C3`).
/// Zero extra daemon — reuses the existing Start Search overlay and `ST_HIT_CMD` pipeline.
struct PaletteCmd {
    id: &'static str,
    label: &'static str,
    keywords: &'static str,
}

const PALETTE_CMDS: &[PaletteCmd] = &[
    PaletteCmd { id: "theme-dark", label: "> Theme: Switch to Dark mode", keywords: "theme dark night mode appearance" },
    PaletteCmd { id: "theme-light", label: "> Theme: Switch to Light mode", keywords: "theme light day mode appearance" },
    PaletteCmd { id: "theme-system", label: "> Theme: Follow Windows system", keywords: "theme system auto mode" },
    PaletteCmd { id: "settings", label: "> Open AetherRS Settings", keywords: "settings preferences config" },
    PaletteCmd { id: "settings-net", label: "> Network & Wi-Fi Diagnostics", keywords: "network wifi internet diagnostics" },
    PaletteCmd { id: "settings-apps", label: "> Open Installed Apps & Default Apps", keywords: "apps default installed uninstall" },
    PaletteCmd { id: "settings-updates", label: "> Check for AetherRS Updates", keywords: "updates version upgrade" },
    PaletteCmd { id: "clipboard", label: "> Open Clipboard History (Win+V)", keywords: "clipboard history paste pin" },
    PaletteCmd { id: "files", label: "> Open Aether File Explorer", keywords: "files explorer folder" },
    PaletteCmd { id: "taskmgr", label: "> Open Aether Task Manager", keywords: "task manager cpu ram processes" },
    PaletteCmd { id: "cleanup", label: "> Open Disk Cleanup & Storage Map", keywords: "cleanup disk storage space" },
    PaletteCmd { id: "wake", label: "> Sleep & Wake Diagnostics (powercfg)", keywords: "wake sleep powercfg awake battery" },
    PaletteCmd { id: "awake-60", label: "> Keep Awake for 1 hour (Temporary Override)", keywords: "awake caffeinate keep sleep override prevent" },
    PaletteCmd { id: "awake-off", label: "> Keep Awake: Turn Off (Normal Sleep)", keywords: "awake off normal sleep restore" },
    PaletteCmd { id: "lock", label: "> Lock PC", keywords: "lock screen workstation" },
    PaletteCmd { id: "reload", label: "> Reload AetherRS Shell Configuration", keywords: "reload refresh restart config shell" },
];

static AWAKE_UNTIL_TICK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Set or clear temporary Keep Awake override via official `SetThreadExecutionState` (`71-16` / `D7`).
pub fn set_keep_awake_minutes(mins: u32) {
    use windows::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    };
    if mins == 0 {
        AWAKE_UNTIL_TICK.store(0, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: standard Win32 execution-state reset.
        unsafe { let _ = SetThreadExecutionState(ES_CONTINUOUS); }
        super::popups::message("Keep Awake off — normal sleep restored", 0xE708, false, 2400);
    } else {
        let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
        let until = now.saturating_add(mins as u64 * 60_000);
        AWAKE_UNTIL_TICK.store(until, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: standard Win32 keep-awake flag on shell thread + auto-expiry thread.
        unsafe {
            let _ = SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
        }
        super::popups::message(&format!("Keep Awake active for {mins} min"), 0xE706, false, 2800);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(mins as u64 * 60));
            if AWAKE_UNTIL_TICK.load(std::sync::atomic::Ordering::Relaxed) == until {
                AWAKE_UNTIL_TICK.store(0, std::sync::atomic::Ordering::Relaxed);
                unsafe { let _ = SetThreadExecutionState(ES_CONTINUOUS); }
            }
        });
    }
}

fn run_palette_cmd(id: &str) {
    aether_core::diag::record_action("palette", id);
    panel_close();
    match id {
        "theme-dark" | "theme-light" | "theme-system" => {
            let val = match id { "theme-dark" => "dark", "theme-light" => "light", _ => "system" };
            let store = aether_core::ini::IniStore::new();
            let _ = store.set("shell", "theme", val);
            aether_core::app_frame::broadcast_settings_changed();
        }
        "settings" => { pan_uri("aethersettings.exe"); }
        "settings-net" => { pan_uri("aethersettings.exe --page=network"); }
        "settings-apps" => { pan_uri("aethersettings.exe --page=apps"); }
        "settings-updates" => { pan_uri("aethersettings.exe --page=updates"); }
        "clipboard" => { super::cliphist_ui::clp_toggle(); }
        "files" => { pan_uri("aetherfiles.exe"); }
        "taskmgr" => { pan_uri("aethertaskmgr.exe"); }
        "cleanup" => { pan_uri("aethercleanup.exe"); }
        "wake" => { pan_uri("aetheradmin.exe --page=system"); }
        "awake-60" => { set_keep_awake_minutes(60); }
        "awake-off" => { set_keep_awake_minutes(0); }
        "lock" => {
            // SAFETY: standard Win32 LockWorkStation call.
            unsafe { let _ = windows::Win32::System::Shutdown::LockWorkStation(); }
        }
        "reload" => { aether_core::app_frame::broadcast_settings_changed(); }
        _ => {}
    }
}

/// The name shown for a result. Out of range → empty.
pub(crate) fn st_hit_name(h: &StHit) -> String {
    match h.kind {
        ST_HIT_APP_INDEX => ST_IDX
            .borrow()
            .get(h.reference as usize)
            .map(|e| e.name.clone())
            .unwrap_or_default(),
        ST_HIT_SETTING => ST_SETTINGS
            .get(h.reference as usize)
            .map(|st| st.name.to_string())
            .unwrap_or_default(),
        ST_HIT_FILE => st_fs_result()
            .filter(|r| h.reference >= 0 && h.reference < r.n)
            .map(|r| st_wide_to_string(&r.name[h.reference as usize]))
            .unwrap_or_default(),
        ST_HIT_CALC => ST_CALC.borrow().clone(),
        ST_HIT_CMD => {
            if h.reference > 0 {
                PALETTE_CMDS
                    .get((h.reference - 1) as usize)
                    .map(|c| c.label.to_string())
                    .unwrap_or_default()
            } else {
                ST_CMD_TEXT.borrow().clone()
            }
        }
        _ => APPS
            .borrow()
            .get(h.reference as usize)
            .map(|a| a.name.clone())
            .unwrap_or_default(),
    }
}

/// Copies text to the clipboard as CF_UNICODETEXT.
fn st_copy_clip(text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: clipboard and global memory; the memory is freed when SetClipboardData fails, and the clipboard is
    // always closed.
    unsafe {
        if OpenClipboard(Some(MSG.get())).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            let dst = GlobalLock(g) as *mut u16;
            let mut ok = false;
            if !dst.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                let _ = GlobalUnlock(g);
                ok = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(g.0))).is_ok();
            }
            if !ok {
                let _ = GlobalFree(Some(g));
            }
        }
        let _ = CloseClipboard();
    }
}

// ---------------------------------------------------------------------------
// Searching
// ---------------------------------------------------------------------------

/// Makes one result.
fn st_make_hit(kind: i32, reference: i32, score: i32, match_pos: i32, match_len: i32, order: i32) -> StHit {
    StHit {
        kind,
        reference,
        score,
        match_pos,
        match_len,
        order,
    }
}

/// The current query, from its UTF-16 buffer and length.
fn st_query_string() -> String {
    let q = ST_QUERY.borrow();
    let n = (ST_Q_LEN.get().clamp(0, START_MAXQ) as usize).min(q.len());
    String::from_utf16_lossy(&q[..n])
}

/// Takes at most `max_units` UTF-16 units of a text.
fn st_clip_units(text: &str, max_units: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(max_units).collect();
    String::from_utf16_lossy(&units)
}

/// True when one of the best results (k < nHits) has this name already, case ignored.
fn st_has_hit_named(name: &str) -> bool {
    let n = ST_N_HITS.get().clamp(0, START_HITS) as usize;
    let want = name.to_lowercase();
    let hits = ST_HITS.borrow();
    (0..n).any(|k| {
        hits.get(k)
            .is_some_and(|h| st_hit_name(h).to_lowercase() == want)
    })
}

/// Apps opened from Start: name in lower case, how often, and the last day (days since 1970). Kept in HKCU, at most
/// `USED_MAX`, only on this PC.
static USED: SyncCell<RefCell<Option<Vec<(String, u32, i64)>>>> = SyncCell::new(RefCell::new(None));
const USED_VALUE: &str = "StartUsed";
const USED_MAX: usize = 120;

fn today() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| (d.as_secs() / 86_400) as i64)
}

fn with_used<R>(f: impl FnOnce(&mut Vec<(String, u32, i64)>) -> R) -> R {
    let mut g = USED.borrow_mut();
    let v = g.get_or_insert_with(|| {
        crate::reg::get_string(crate::reg::OUR_KEY, USED_VALUE)
            .unwrap_or_default()
            .split('\n')
            .filter_map(|l| {
                let mut p = l.rsplitn(3, '|');
                let day = p.next()?.parse().ok()?;
                let n = p.next()?.parse().ok()?;
                Some((p.next()?.to_string(), n, day))
            })
            .collect()
    });
    f(v)
}

fn used_boost(name: &str) -> i32 {
    let low = name.to_lowercase();
    with_used(|v| v.iter().find(|u| u.0 == low).map_or(0, |u| crate::search::w12_usage_boost(u.1, today() - u.2)))
}

/// An app was opened from Start.
fn used_note(name: &str) {
    let low = name.to_lowercase().replace(['\n', '|'], " ");
    if low.trim().is_empty() {
        return;
    }
    let text = with_used(|v| {
        match v.iter_mut().find(|u| u.0 == low) {
            Some(u) => (u.1, u.2) = (u.1.saturating_add(1), today()),
            None => v.push((low, 1, today())),
        }
        v.sort_by_key(|u| std::cmp::Reverse((u.2, u.1)));
        v.truncate(USED_MAX);
        v.iter().map(|u| format!("{}|{}|{}", u.0, u.1, u.2)).collect::<Vec<_>>().join("\n")
    });
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, USED_VALUE, &text);
    ST_HITS_Q.borrow_mut().clear(); // the order may change for the same words
}

/// A file or folder on a disk of this PC, typed as a whole.
fn place(text: &str) -> Option<std::path::PathBuf> {
    let t = text.trim().trim_matches('"');
    let b = t.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return None;
    }
    let root = to_wide_z(&t[..3]);
    // A disk of another PC can take seconds to answer, and this runs while somebody types.
    // SAFETY: the text ends with a zero and lives for the call.
    let near = unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(pcw(&root)) } != 4;
    Some(std::path::PathBuf::from(t)).filter(|p| near && p.exists())
}

/// Background-populated cache of executable names found on `%PATH%` (lowercased, with & without
/// `.exe`/`.cmd`/`.bat`/`.msc` extension). Keeps `runs()` 100% O(1) in-RAM on the UI thread with
/// ZERO synchronous disk `stat` calls while the user types rapidly in the Start Menu search bar.
static PATH_EXE_SET: std::sync::OnceLock<std::sync::Mutex<Option<std::collections::HashSet<String>>>> =
    std::sync::OnceLock::new();
static PATH_EXE_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn build_path_exe_set() -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::with_capacity(512);
    let folders: Vec<std::path::PathBuf> = crate::envs::split(&std::env::var("PATH").unwrap_or_default())
        .into_iter()
        .filter(|f| !f.starts_with("\\\\"))
        .map(Into::into)
        .collect();
    for dir in folders {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            let fname = ent.file_name();
            let Some(s) = fname.to_str() else { continue };
            let low = s.to_ascii_lowercase();
            for ext in [".exe", ".cmd", ".bat", ".msc"] {
                if let Some(stem) = low.strip_suffix(ext) {
                    set.insert(low.clone());
                    if !stem.is_empty() {
                        set.insert(stem.to_string());
                    }
                    break;
                }
            }
        }
    }
    set
}

fn ensure_path_exe_cache_bg() {
    if PATH_EXE_STARTED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    #[cfg(test)]
    {
        let set = build_path_exe_set();
        let lock = PATH_EXE_SET.get_or_init(|| std::sync::Mutex::new(None));
        if let Ok(mut g) = lock.lock() {
            *g = Some(set);
        }
        return;
    }
    #[cfg(not(test))]
    let _ = std::thread::Builder::new()
        .name("aether-path-cache".into())
        .spawn(|| {
            let set = build_path_exe_set();
            let lock = PATH_EXE_SET.get_or_init(|| std::sync::Mutex::new(None));
            if let Ok(mut g) = lock.lock() {
                *g = Some(set);
            }
        });
}

/// Instant fallback while the one-time background `%PATH%` index warms up (~15 ms on first open).
const BUILTIN_COMMON_CMDS: &[&str] = &[
    "cmd", "cmd.exe", "powershell", "powershell.exe", "pwsh", "wt", "ipconfig", "regedit",
    "notepad", "mspaint", "calc", "explorer", "taskmgr", "control", "mstsc", "msconfig",
    "services.msc", "eventvwr", "dxdiag", "ping", "tracert", "netstat", "whoami", "winver",
    "cleanmgr", "charmap", "diskmgmt.msc", "devmgmt.msc", "appwiz.cpl",
];

/// "cmd", "ipconfig /all", or `C:\Tools\some app.exe`: something Windows can start, though no app has this name.
/// Strictly zero blocking `PATH` disk scans on the UI thread while typing.
fn runs(text: &str) -> bool {
    let t = text.trim();
    let (name, more) = t.split_once(' ').map_or((t, ""), |(a, b)| (a, b.trim()));
    // "find a recipe" is a question for the web, not for find.exe.
    let words = !more.is_empty() && !more.starts_with(['/', '-']) && !more.contains('\\');
    if words || name.len() < 2 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
        return place(t).is_some();
    }
    ensure_path_exe_cache_bg();
    let low = name.to_ascii_lowercase();
    let lock = PATH_EXE_SET.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(g) = lock.try_lock() {
        if let Some(set) = g.as_ref() {
            return set.contains(&low);
        }
    }
    BUILTIN_COMMON_CMDS.contains(&low.as_str())
}

/// Works out the results of the current query. Called when the query, the index or the files change.
pub fn st_search() {
    let query = st_query_string();
    if query.is_empty() {
        // An empty query: clear the results and the key of the last file query.
        ST_N_HITS.set(0);
        ST_HITS_Q.borrow_mut().clear();
        ST_FS_SENT_Q.borrow_mut().clear();
        ST_FS_SENT_CAP.set(0);
        ST_FS_SENT_GEN.set(-1);
        return;
    }
    // Nothing changed since the last search: skip it.
    if ST_HITS_GEN.get() == ST_IDX_GEN.get()
        && ST_HITS_FS_GEN.get() == FS_GEN.get()
        && *ST_HITS_Q.borrow() == query
    {
        return;
    }
    *ST_HITS_Q.borrow_mut() = st_clip_units(&query, START_MAXQ as usize);
    ST_HITS_GEN.set(ST_IDX_GEN.get());
    st_settings_ensure();

    let mut rest: &str = &query;
    let mode = w12_query_classify(&query, Some(&mut rest));
    let normal = mode == W12Q_NORMAL;
    ST_N_HITS.set(0);
    let napps = apps_count();
    let n_idx = ST_IDX.borrow().len() as i32;

    // Programs and settings only in NORMAL mode.
    let mut named = false;
    if normal {
        let mut wq = W12SearchQuery::default();
        w12_search_make_query(&query, &mut wq);
        let mut app_hits = 0;
        {
            let idx = ST_IDX.borrow();
            for (i, e) in idx.iter().enumerate() {
                let mut mp = -1i32;
                let mut ml = 0i32;
                let sc = w12_search_score(
                    &e.fields.lower,
                    &e.fields.initials,
                    Some(&wq),
                    Some(&mut mp),
                    Some(&mut ml),
                );
                if sc != 0 {
                    app_hits += 1;
                    let sc = if sc < 1000 { sc + used_boost(&e.name) } else { sc };
                    st_add_hit(st_make_hit(ST_HIT_APP_INDEX, i as i32, sc, mp, ml, i as i32));
                }
            }
        }
        // Dock programs that aren't in the index (duplicates are checked against the best results so far).
        st_app_search_ensure();
        for i in 0..napps.clamp(0, MAXAPPS) as usize {
            let (sc, mp, ml) = {
                let sf = ST_APP_SEARCH.borrow();
                let Some(f) = sf.get(i).and_then(|x| x.fields.as_ref()) else {
                    continue;
                };
                let mut mp = -1i32;
                let mut ml = 0i32;
                let sc = w12_search_score(&f.lower, &f.initials, Some(&wq), Some(&mut mp), Some(&mut ml));
                (sc, mp, ml)
            };
            if sc == 0 {
                continue;
            }
            let name = APPS
                .borrow()
                .get(i)
                .map(|a| a.name.clone())
                .unwrap_or_default();
            if st_has_hit_named(&name) {
                continue;
            }
            st_add_hit(st_make_hit(ST_HIT_APP_LIST, i as i32, sc, mp, ml, n_idx + i as i32));
        }
        named = app_hits > 0;
        // Nothing fits as typed: forgive a slip.
        if app_hits == 0 {
            for (i, e) in ST_IDX.borrow().iter().enumerate() {
                let sc = crate::search::w12_search_fuzzy(&e.fields.lower, &wq);
                if sc != 0 {
                    st_add_hit(st_make_hit(ST_HIT_APP_INDEX, i as i32, sc + used_boost(&e.name) / 3, -1, 0, i as i32));
                }
            }
        }
        // Settings & Windows command aliases: exact match first, with boost for direct Windows command names/acronyms,
        // plus fuzzy typo fallback when nothing matched strictly.
        {
            let q_trim = query.trim().to_ascii_lowercase();
            let sfs = ST_SETTING_FIELDS.borrow();
            let mut setting_hits = 0usize;
            for (i, f) in sfs.iter().enumerate() {
                let Some(st) = ST_SETTINGS.get(i) else { continue };
                // Explicit "AetherRS ..." entries only appear in Side-by-side mode (no duplicates in AetherRS-only, hidden when Off).
                if st.name.starts_with("AetherRS ")
                    && st.uri.ends_with(".exe")
                    && !crate::apps::show_side_by_side_entry(st.uri)
                {
                    continue;
                }
                if st.uri == "aethersearch.exe" && !crate::apps::enabled(&crate::apps::SEARCH) {
                    continue;
                }
                let exact_cmd = st.uri.eq_ignore_ascii_case(&q_trim)
                    || st.uri.strip_suffix(".exe").is_some_and(|u| u.eq_ignore_ascii_case(&q_trim))
                    || st.uri.strip_suffix(".msc").is_some_and(|u| u.eq_ignore_ascii_case(&q_trim))
                    || st.keywords.split_whitespace().any(|kw| kw.eq_ignore_ascii_case(&q_trim));
                if !exact_cmd
                    && !st.uri.starts_with("ms-settings:")
                    && !st.name.starts_with("AetherRS ")
                    && st.uri != "aethersearch.exe"
                    && st_has_hit_named(st.name)
                {
                    continue;
                }
                let sc = w12_search_score(&f.lower, &f.initials, Some(&wq), None, None);
                if sc != 0 {
                    setting_hits += 1;
                    let boosted = if exact_cmd { sc.max(900) + 350 } else { sc };
                    st_add_hit(st_make_hit(
                        ST_HIT_SETTING,
                        i as i32,
                        boosted,
                        -1,
                        wq.length,
                        n_idx + napps + i as i32,
                    ));
                }
            }
            if setting_hits == 0 {
                for (i, f) in sfs.iter().enumerate() {
                    let Some(st) = ST_SETTINGS.get(i) else { continue };
                    if st.name.starts_with("AetherRS ")
                        && st.uri.ends_with(".exe")
                        && !crate::apps::show_side_by_side_entry(st.uri)
                    {
                        continue;
                    }
                    if st.uri == "aethersearch.exe" && !crate::apps::enabled(&crate::apps::SEARCH) {
                        continue;
                    }
                    let sc = crate::search::w12_search_fuzzy(&f.lower, &wq);
                    if sc != 0 {
                        st_add_hit(st_make_hit(
                            ST_HIT_SETTING,
                            i as i32,
                            sc,
                            -1,
                            wq.length,
                            n_idx + napps + i as i32,
                        ));
                    }
                }
            }
        }
    }

    // Calculator & Smart Unit Converter (`71-20`): only with a valid result.
    let mut calc_hit = false;
    if mode == W12Q_CALC || (normal && w12_calc_looks_like(rest)) {
        let mut v = 0.0f64;
        if w12_calc_eval(rest, &mut v) {
            let mut buf = [0u16; 64];
            w12_calc_format(v, &mut buf);
            let num = st_wide_to_string(&buf);
            *ST_CALC.borrow_mut() = st_clip_units(&format!("= {num}"), 63);
            st_add_hit(st_make_hit(ST_HIT_CALC, 0, 1100, -1, 0, -1));
            calc_hit = true;
        }
    }
    if !calc_hit && (mode == W12Q_CALC || normal) {
        if let Some(conv) = crate::query::w12_spotlight_answer(rest) {
            *ST_CALC.borrow_mut() = st_clip_units(&conv, 63);
            st_add_hit(st_make_hit(ST_HIT_CALC, 0, 1120, -1, 0, -1));
        }
    }

    // Command Palette (`>`): match built-in actions first, and still allow running arbitrary commands.
    if mode == W12Q_CMD {
        let needle = rest.trim().to_ascii_lowercase();
        let mut shown = 0usize;
        for (i, cmd) in PALETTE_CMDS.iter().enumerate() {
            let label_low = cmd.label.to_ascii_lowercase();
            let hit = needle.is_empty()
                || needle
                    .split_whitespace()
                    .all(|tok| label_low.contains(tok) || cmd.keywords.contains(tok));
            if hit {
                let score = if needle.is_empty() { 1150 - i as i32 } else { 1200 - i as i32 };
                st_add_hit(st_make_hit(ST_HIT_CMD, (i + 1) as i32, score, -1, 0, i as i32));
                shown += 1;
                if shown >= 8 {
                    break;
                }
            }
        }
    }
    if (mode == W12Q_CMD && !rest.is_empty()) || (normal && !named && runs(rest)) {
        *ST_CMD_TEXT.borrow_mut() = st_clip_units(&format!("Run: {rest}"), 95);
        st_add_hit(st_make_hit(ST_HIT_CMD, 0, 1050, -1, 0, -1));
    }

    // Files: only ask again when the query's key changed.
    if mode == W12Q_NORMAL || mode == W12Q_FILES {
        let cap: i32 = if mode == W12Q_FILES { 20 } else { 8 };
        if rest.is_empty() {
            ST_FS_SENT_Q.borrow_mut().clear();
            ST_FS_SENT_CAP.set(0);
            ST_FS_SENT_GEN.set(-1);
        } else if !FS_RUNNING.get()
            || ST_FS_SENT_GEN.get() != FS_GEN.get()
            || ST_FS_SENT_CAP.get() != cap
            || ST_FS_SENT_Q.borrow().as_str() != rest
        {
            fs_query(rest, cap);
            if FS_RUNNING.get() {
                *ST_FS_SENT_Q.borrow_mut() = st_clip_units(rest, START_MAXQ as usize);
                ST_FS_SENT_CAP.set(cap);
                ST_FS_SENT_GEN.set(FS_GEN.get());
            }
        }
        // File results only count when they belong to this query's generation.
        if !rest.is_empty() {
            if let Some(fs) = st_fs_result() {
                if fs.r#gen == FS_GEN.get() {
                    for i in 0..fs.n.clamp(0, 20) {
                        let h = fs.hit[i as usize];
                        st_add_hit(st_make_hit(
                            ST_HIT_FILE,
                            i,
                            h.score,
                            h.match_pos,
                            h.match_len,
                            100000 + i,
                        ));
                    }
                }
            }
        }
    }

    {
        let n = ST_N_HITS.get().clamp(0, START_HITS) as usize;
        if n > 0 {
            let mut hits = ST_HITS.borrow_mut();
            w12_search_top_sort(&mut hits[..n]);
        }
    }
    ST_HITS_FS_GEN.set(FS_GEN.get());
    if ST_SEL.get() > ST_N_HITS.get() {
        ST_SEL.set(ST_N_HITS.get());
    }
}

// ---------------------------------------------------------------------------
// Opening results
// ---------------------------------------------------------------------------

/// Ctrl+Shift is held: what is opened now should run as administrator.
fn admin_keys() -> bool {
    // SAFETY: GetKeyState only reads the state of a modifier key.
    unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 && GetKeyState(VK_SHIFT.0 as i32) < 0 }
}

/// Runs the command of a `Run:` query. Ctrl+Shift runs it as administrator.
fn st_run_command(rest: &str) {
    let units: Vec<u16> = rest.encode_utf16().collect();
    let max = START_MAXQ as usize;
    let quote = b'"' as u16;
    let space = b' ' as u16;
    let mut p = 0usize;
    let mut file: Vec<u16> = Vec::new();
    if units.first() == Some(&quote) {
        p = 1;
        while p < units.len() && units[p] != quote && file.len() < max {
            file.push(units[p]);
            p += 1;
        }
        if p < units.len() && units[p] == quote {
            p += 1;
        }
    } else {
        while p < units.len() && units[p] != space && file.len() < max {
            file.push(units[p]);
            p += 1;
        }
    }
    while p < units.len() && units[p] == space {
        p += 1;
    }
    let mut args: Vec<u16> = units[p..].iter().take(max).copied().collect();
    if file.is_empty() {
        return;
    }
    file.push(0);
    if !args.is_empty() {
        args.push(0);
    }
    let admin = admin_keys();
    super::run_mode::run_history_push(rest);
    // Every string is copied before the panel closes.
    panel_close();
    if admin || SHELL_MODE.get() {
        let target = String::from_utf16_lossy(&file[..file.len() - 1]);
        let arg_s = (!args.is_empty()).then(|| String::from_utf16_lossy(&args[..args.len() - 1]));
        if admin {
            super::elevate::file(&target, arg_s.as_deref().unwrap_or(""));
        } else {
            // Shell mode uses the native way (ActivateForProtocol/ActivateApplication), which needs no Explorer. When
            // it doesn't apply, shell_open_with falls back to a normal ShellExecute.
            super::hotkeys::shell_open_with(&target, arg_s.as_deref());
        }
        return;
    }
    let args_pw = if args.is_empty() { PCWSTR::null() } else { pcw(&args) };
    // SAFETY: ShellExecuteW gets strings with NUL that live during the call.
    unsafe {
        let _ = ShellExecuteW(
            Some(MSG.get()),
            w!("open"),
            pcw(&file),
            args_pw,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Opens a file or folder from the results.
fn st_open_file_hit(idx: i32) {
    let Some(fs) = st_fs_result() else {
        return;
    };
    if idx < 0 || idx >= fs.n {
        return;
    }
    // Copy first: pan_uri closes the panel.
    let path = st_wide_to_string(&fs.path[idx as usize]);
    let wide = to_wide_z(&path);
    // SAFETY: GetFileAttributesW only reads the attributes for a string with NUL.
    let attr = unsafe { GetFileAttributesW(pcw(&wide)) };
    if SHELL_MODE.get() && attr != INVALID_FILE_ATTRIBUTES && (attr & FILE_ATTRIBUTE_DIRECTORY.0) != 0 {
        panel_close();
        open_folder_window(&path);
        return;
    }
    pan_uri(&path);
}

/// Opens result `k`. `k == n` is the web search row.
pub fn st_open_hit(k: i32) {
    let n = ST_N_HITS.get();
    if k < 0 || k > n {
        return;
    }
    if k == n {
        // The web row: the query without its prefix becomes a search URL.
        let query = st_query_string();
        let mut rest: &str = &query;
        let _ = w12_query_classify(&query, Some(&mut rest));
        if rest.is_empty() {
            return;
        }
        let mut enc = [0u8; START_MAXQ as usize * 9 + 16];
        if w12_url_encode(rest, &mut enc) < 0 {
            return;
        }
        let enc_len = enc.iter().position(|&b| b == 0).unwrap_or(enc.len());
        let base = ini_string("search", "web", "https://www.google.com/search?q=", 511);
        let uri = st_clip_units(&format!("{base}{}", String::from_utf8_lossy(&enc[..enc_len])), 1099);
        pan_uri(&uri);
        return;
    }
    let h: StHit = match ST_HITS.borrow().get(k as usize) {
        Some(h) => *h,
        None => return,
    };
    match h.kind {
        ST_HIT_APP_LIST => {
            let name = APPS.borrow().get(h.reference.max(0) as usize).map(|a| a.name.clone());
            used_note(&name.unwrap_or_default());
            start_pick(h.reference);
        }
        ST_HIT_SETTING => {
            if let Some(s) = ST_SETTINGS.get(h.reference as usize) {
                pan_uri(s.uri);
            }
        }
        ST_HIT_FILE => st_open_file_hit(h.reference),
        ST_HIT_CALC => {
            // The result without "= " is copied to the clipboard, then Start closes.
            let calc = ST_CALC.borrow().clone();
            let value = st_clip_units(calc.strip_prefix("= ").unwrap_or(calc.as_str()), 63);
            st_copy_clip(&value);
            panel_close();
        }
        ST_HIT_CMD => {
            if h.reference > 0 {
                if let Some(cmd) = PALETTE_CMDS.get((h.reference - 1) as usize) {
                    run_palette_cmd(cmd.id);
                }
                return;
            }
            let query = st_query_string();
            let mut rest: &str = &query;
            let _ = w12_query_classify(&query, Some(&mut rest));
            if place(rest).is_some() {
                return st_run_command(&format!("\"{}\"", rest.trim().trim_matches('"')));
            }
            st_run_command(rest);
        }
        _ => {
            let hit = ST_IDX.borrow().get(h.reference as usize).map(|e| (e.name.clone(), e.id.clone()));
            if let Some((name, id)) = hit {
                let target = st_clip_units(&st_idx_target(&id), 599);
                let admin = admin_keys();
                used_note(&name);
                panel_close();
                if admin {
                    super::elevate::item(&target, &name, "");
                } else if !crate::apps::open_builtin_by_name(&name) {
                    super::hotkeys::shell_open(&target);
                }
            }
        }
    }
}

fn start_clear_cached_icons() {
    ICON_ROUND.set(ICON_ROUND.get().wrapping_add(1));
    let mut list = ST_IDX.borrow_mut();
    for e in list.iter_mut() {
        icon_free(&mut e.icon);
        e.icon_tried = false;
        e.icon_asked = false;
    }
    let mut settings = ST_SETTING_ICONS.borrow_mut();
    for (tried, ic) in settings.iter_mut() {
        icon_free(ic);
        *tried = false;
    }
}

/// Frees the icons of `ST_IDX` when Start closes (saves memory; the text index stays).
pub fn start_trim_icons() {
    if PANEL_OPEN.get() == PN_START {
        return;
    }
    start_icons_slim();
}

/// Start was closed: the pictures for the graphics card go, and so do the icons far down the list. The first ones stay
/// (about 1 MB), so Start opens complete the next time.
pub fn start_icons_slim() {
    const KEEP: usize = 64;
    let mut kept = 0;
    for e in ST_IDX.borrow_mut().iter_mut().filter(|e| e.icon_tried) {
        kept += 1;
        if kept > KEEP {
            icon_free(&mut e.icon);
            e.icon_tried = false;
        } else {
            e.icon.bmp = None;
            e.icon.tile = None;
            e.icon.tile_gen = 0;
        }
    }
}

/// Goes up when all icons have to be read again; an answer from an earlier round is too late.
static ICON_ROUND: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));

/// Have the icon of entry `idx` read in the background, once.
pub fn start_icon_want(idx: i32, px: i32) {
    use super::icon_worker::{ask, Place, Whose};
    let mut list = ST_IDX.borrow_mut();
    let Some(e) = usize::try_from(idx).ok().and_then(|i| list.get_mut(i)) else { return };
    if e.icon_tried || std::mem::replace(&mut e.icon_asked, true) {
        return;
    }
    let target = st_idx_target(&e.id);
    let from = vec![Place::Ours(target.clone(), e.exe.clone(), e.name.clone()), Place::Exe(e.exe.clone()), Place::Name(target)];
    ask(Whose::Start(e.id.clone(), ICON_ROUND.get()), from, px);
}

/// The icon is here (`None` = this entry has none).
pub fn start_icon_arrived(id: &str, round: u32, src: Option<IWICBitmapSource>) {
    if round != ICON_ROUND.get() {
        return;
    }
    if let Some(e) = ST_IDX.borrow_mut().iter_mut().find(|e| e.id == id) {
        icon_free(&mut e.icon);
        e.icon.src = src;
        (e.icon_tried, e.icon_asked) = (true, false);
    }
    if PANEL_OPEN.get() == PN_START && !PAN.get().0.is_null() {
        // While smooth scroll/entrance animation is already driving frames at monitor Hz, skip redundant
        // invalidations so incoming async icons coalesce cleanly into the next animation frame.
        if !(ST_ALL_APPS_MODE.get() && super::start_draw::all_apps_anim_active()) {
            let _ = w12_invalidate(PAN.get(), None, false);
        }
    }
}

/// Invalidates cached Start Search icons and search results immediately (e.g. when app replace vs side-by-side mode changes).
pub fn start_icons_invalidate() {
    start_clear_cached_icons();
    ST_LISTS_READY.set(false);
    ST_HITS_GEN.set(-1);
}

/// True when a `ST_SETTINGS` entry is an app/system tool rather than a `ms-settings:` Windows Settings page.
pub fn st_setting_is_app(index: usize) -> bool {
    ST_SETTINGS
        .get(index)
        .is_some_and(|st| !st.uri.starts_with("ms-settings:"))
}

/// Menu messages (IContextMenu3, then IContextMenu2) passed on by Start's window procedure. True when handled.
pub fn start_context_menu_message(_h: HWND, m: u32, wp: WPARAM, lp: LPARAM, result: &mut LRESULT) -> bool {
    if !matches!(m, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        return false;
    }
    let cm3 = ST_CONTEXT_MENU3.borrow().clone();
    if let Some(cm3) = cm3 {
        if unsafe { cm3.HandleMenuMsg2(m, wp, lp, Some(&mut *result as *mut LRESULT)) }.is_ok() {
            return true;
        }
    }
    let cm2 = ST_CONTEXT_MENU2.borrow().clone();
    if let Some(cm2) = cm2 {
        if unsafe { cm2.HandleMenuMsg(m, wp, lp) }.is_ok() {
            *result = LRESULT(0);
            return true;
        }
    }
    false
}

/// What a panel id refers to.
fn start_context_ref(hit: i32) -> W12StartContextRef {
    w12_start_context_from_hit(
        hit,
        PAN_ID_START_PIN,
        PAN_ID_START_REC,
        PAN_ID_START_RES,
        apps_count(),
        ST_N_HITS.get(),
    )
}

/// A FILE row in Start's list.
fn start_context_is_file(hit: i32) -> bool {
    let r = start_context_ref(hit);
    if r.kind != W12_CTX_SEARCH_RESULT || r.index < 0 || r.index >= ST_N_HITS.get() {
        return false;
    }
    let hits = ST_HITS.borrow();
    hits.get(r.index as usize).is_some_and(|h| h.kind == ST_HIT_FILE)
}

/// A program's parsing name: the AUMID, or the launch/exe path.
fn start_app_parsing_name(index: usize) -> Option<String> {
    let apps = APPS.borrow();
    let app = apps.get(index)?;
    if !app.aumid.is_empty() {
        return Some(format!("shell:AppsFolder\\{}", app.aumid));
    }
    let name = if app.launch.is_empty() { &app.exe } else { &app.launch };
    if name.is_empty() {
        None
    } else {
        Some(name.clone())
    }
}

/// The parsing name behind a panel id.
fn start_context_parsing_name(hit: i32) -> Option<String> {
    if hit >= PAN_ID_START_ALL_APP && hit - PAN_ID_START_ALL_APP < st_all_len() {
        return st_all_app_parsing_name(hit - PAN_ID_START_ALL_APP);
    }
    let r = start_context_ref(hit);
    if r.kind == W12_CTX_APP {
        if r.index < 0 || r.index >= apps_count() {
            return None;
        }
        return start_app_parsing_name(r.index as usize);
    }
    if r.kind != W12_CTX_SEARCH_RESULT || r.index < 0 || r.index >= ST_N_HITS.get() {
        return None;
    }
    let sh: StHit = *ST_HITS.borrow().get(r.index as usize)?;
    match sh.kind {
        ST_HIT_FILE => {
            // The full path of a file from the file search.
            let fs = st_fs_result()?;
            if sh.reference < 0 || sh.reference >= fs.n {
                return None;
            }
            let path = st_wide_to_string(&fs.path[sh.reference as usize]);
            if path.is_empty() {
                None
            } else {
                Some(path)
            }
        }
        ST_HIT_APP_INDEX => {
            let ix = sh.reference;
            let id = {
                let list = ST_IDX.borrow();
                if ix < 0 || (ix as usize) >= list.len() {
                    return None;
                }
                list[ix as usize].id.clone()
            };
            if id.is_empty() {
                None
            } else {
                Some(st_idx_target(&id))
            }
        }
        ST_HIT_APP_LIST => {
            if sh.reference < 0 || sh.reference >= apps_count() {
                return None;
            }
            start_app_parsing_name(sh.reference as usize)
        }
        _ => None,
    }
}

/// The middle of a row in screen coordinates.
fn start_context_hit_center(hit: i32) -> Option<POINT> {
    let pan = PAN.get();
    if pan.0.is_null() {
        return None;
    }
    let mut wr = RECT::default();
    if unsafe { GetWindowRect(pan, &mut wr) }.is_err() {
        return None;
    }
    let n = PAN_N_HIT.get().clamp(0, PAN_MAXHIT) as usize;
    let hits = PAN_HIT.borrow();
    for i in (0..n).rev() {
        let rec = hits[i];
        if rec.id != hit {
            continue;
        }
        let r = rec.r;
        let pm = s(PAN_MARGIN as f32);
        return Some(POINT {
            x: wr.left + pm + ((r.left + r.right) * 0.5) as i32,
            y: wr.top + pm + ((r.top + r.bottom) * 0.5) as i32,
        });
    }
    None
}

/// The id of the row selected with the keyboard.
fn start_keyboard_context_hit() -> Option<i32> {
    let sel = ST_ALL_SELECTED.get();
    if ST_ALL_APPS_MODE.get() && ST_Q_LEN.get() == 0 && sel >= 0 && sel < st_all_len() {
        return Some(PAN_ID_START_ALL_APP + sel);
    }
    let sel = ST_SEL.get();
    if ST_Q_LEN.get() != 0 && sel >= 0 && sel < ST_N_HITS.get() {
        return Some(PAN_ID_START_RES + sel);
    }
    // Focus on the home page: Pinned or Recent, in the order of start_draw::home_app_at.
    let home = ST_HOME_SEL.get();
    if ST_Q_LEN.get() == 0 && home >= 0 {
        let pins = ST_PIN.borrow().len() as i32;
        if home < pins {
            return Some(PAN_ID_START_PIN + ST_PIN.borrow()[home as usize]);
        }
        let k = home - pins;
        let rec = ST_REC.borrow().get(k as usize).copied();
        if k < HOME_REC_MAX {
            return rec.map(|ai| PAN_ID_START_REC + ai);
        }
    }
    None
}

/// Shows the shell's right-click menu for `parsing`, then runs the chosen command.
fn start_context_track(owner: HWND, pt: POINT, parsing: &str, file_hit: bool) {
    let wide = to_wide_z(parsing);
    let mut pidl: *mut ITEMIDLIST = null_mut();
    let parsed = unsafe { SHParseDisplayName(pcw(&wide), None::<&IBindCtx>, &mut pidl, 0, None) }.is_ok();

    let mut parent: Option<IShellFolder> = None;
    let mut context_menu: Option<IContextMenu> = None;
    if parsed && !pidl.is_null() {
        let mut child: *mut ITEMIDLIST = null_mut();
        parent = unsafe {
            SHBindToParent::<IShellFolder>(pidl as *const ITEMIDLIST, Some(&mut child as *mut *mut ITEMIDLIST))
        }
        .ok();
        if let Some(folder) = parent.as_ref() {
            if !child.is_null() {
                let children = [child as *const ITEMIDLIST];
                context_menu = unsafe { folder.GetUIObjectOf::<IContextMenu>(owner, &children, None) }.ok();
            }
        }
    }

    // AetherRS's menu (Open, as administrator, pin to Start/taskbar, location, uninstall) + "More options" = the shell's menu.
    let app = super::start_ctx::ctx_app(parsing, file_hit);
    let mut menu: Option<HMENU> = None;
    if let Ok(m) = unsafe { CreatePopupMenu() } {
        menu = Some(m);
        let mut sv = super::start_ctx::ShellVerbs::default();
        let mut sub: Option<HMENU> = None;
        // Made also without the shell's own entries: ours belong in it as well.
        if let Ok(sm) = unsafe { CreatePopupMenu() } {
            if let Some(cm) = context_menu.as_ref() {
                if unsafe { cm.QueryContextMenu(sm, 0, 1, 0x7FFF, CMF_NORMAL | CMF_EXTENDEDVERBS) }.is_ok() {
                    sv = super::start_ctx::scan_shell_menu(sm, cm);
                    *ST_CONTEXT_MENU2.borrow_mut() = cm.cast::<IContextMenu2>().ok();
                    *ST_CONTEXT_MENU3.borrow_mut() = cm.cast::<IContextMenu3>().ok();
                }
            } else {
                log("start: Windows gave no menu for this entry");
            }
            sub = Some(sm);
        }
        super::start_ctx::build_menu(m, &app, &sv, sub);
        if let Some(sm) = sub {
            // An empty submenu isn't added to m, so it is destroyed here.
            if unsafe { GetMenuItemCount(Some(sm)) } <= 0 {
                let _ = unsafe { DestroyMenu(sm) };
            }
        }
        START_CONTEXT_MENU_OPEN.set(true);
        let _ = unsafe { SetForegroundWindow(owner) };
        let before = unsafe { GetForegroundWindow() };
        let flags = TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0 | TPM_LEFTALIGN.0;
        let command = track_menu_ex(m, owner, pt, flags) as u32;
        START_CONTEXT_MENU_OPEN.set(false);
        *ST_CONTEXT_MENU2.borrow_mut() = None;
        *ST_CONTEXT_MENU3.borrow_mut() = None;

        let mut invoke_shell = |id: u32| {
            if let Some(cm) = context_menu.as_ref() {
                let invoke = CMINVOKECOMMANDINFOEX {
                    cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                    // CMIC_MASK_UNICODE (0x4000) is missing in windows 0.61.
                    fMask: CMIC_MASK_PTINVOKE | 0x0000_4000,
                    hwnd: owner,
                    lpVerb: PCSTR((id - 1) as usize as *const u8),
                    lpVerbW: PCWSTR((id - 1) as usize as *const u16),
                    nShow: SW_SHOWNORMAL.0,
                    ptInvoke: pt,
                    ..Default::default()
                };
                let _ = unsafe {
                    cm.InvokeCommand(&invoke as *const CMINVOKECOMMANDINFOEX as *const CMINVOKECOMMANDINFO)
                };
            }
        };
        if command >= 0x9000 {
            super::start_ctx::run(command, &app, parsing, &sv, &mut invoke_shell);
        } else if command != 0 {
            invoke_shell(command);
            panel_close();
        } else if before == owner && unsafe { GetForegroundWindow() } != owner && PANEL_OPEN.get() == PN_START {
            panel_close();
        }
    }

    if let Some(m) = menu {
        let _ = unsafe { DestroyMenu(m) };
    }
    drop(context_menu);
    drop(parent);
    if !pidl.is_null() {
        unsafe { CoTaskMemFree(Some(pidl as *const c_void)) };
    }
    if file_hit {
        // A file's menu loads shell libraries; they are released when the menu closes.
        unsafe { CoFreeUnusedLibraries() };
        trim_soon();
    }
}

/// Opens the right-click menu of a Start row at screen point `(x, y)`; `(-1, -1)` means from the keyboard.
pub fn start_context_menu(owner: HWND, x: i32, y: i32) -> bool {
    if PANEL_OPEN.get() != PN_START || START_CONTEXT_MENU_OPEN.get() {
        return false;
    }
    let (hit, pt) = if x == -1 && y == -1 {
        let Some(h) = start_keyboard_context_hit() else {
            return false;
        };
        let Some(c) = start_context_hit_center(h) else {
            return false;
        };
        (h, c)
    } else {
        let mut client = POINT { x, y };
        if !unsafe { ScreenToClient(owner, &mut client) }.as_bool() {
            return false;
        }
        (pan_hit_at(client.x, client.y), POINT { x, y })
    };
    let Some(parsing) = start_context_parsing_name(hit) else {
        return false;
    };
    // Worked out before the menu opens.
    let file_hit = start_context_is_file(hit);

    let co = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let uninitialize = co.is_ok();
    if co.is_err() && co != RPC_E_CHANGED_MODE {
        return false;
    }
    start_context_track(owner, pt, &parsing, file_hit);
    if uninitialize {
        unsafe { CoUninitialize() };
    }
    true
}

/// Opens the native context menu for an All Apps entry when its inline `...` button is clicked.
pub fn start_context_menu_for_all_idx(owner: HWND, idx: i32) -> bool {
    if PANEL_OPEN.get() != PN_START || START_CONTEXT_MENU_OPEN.get() {
        return false;
    }
    let Some(parsing) = st_all_app_parsing_name(idx) else {
        return false;
    };
    let pt = start_context_hit_center(PAN_ID_START_ALL_MENU + idx)
        .or_else(|| start_context_hit_center(PAN_ID_START_ALL_APP + idx))
        .unwrap_or(POINT { x: 200, y: 200 });
    let co = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let uninitialize = co.is_ok();
    if co.is_err() && co != RPC_E_CHANGED_MODE {
        return false;
    }
    start_context_track(owner, pt, &parsing, false);
    if uninitialize {
        unsafe { CoUninitialize() };
    }
    true
}

/// Runs `f` with the icon of result `h` at size `px`. File icons are made for the moment (not kept), because
/// `fs_icon` gives a WIC source. For programs, `APPS`/`ST_IDX` are in use while `f` runs; `f` must not touch them.
pub fn st_hit_icon_with<R>(h: &StHit, px: i32, f: impl FnOnce(&mut Icon) -> R) -> R {
    match h.kind {
        // The icon is taken out of the table while f runs and put back afterwards: f can pump messages, so no RefCell
        // may be borrowed.
        ST_HIT_APP_LIST => {
            if h.reference >= 0 {
                let idx = h.reference as usize;
                let taken = APPS.borrow_mut().get_mut(idx).map(|app| std::mem::take(&mut app.icon));
                if let Some(mut ic) = taken {
                    let r = f(&mut ic);
                    if let Some(app) = APPS.borrow_mut().get_mut(idx) {
                        app.icon = ic;
                    }
                    return r;
                }
            }
        }
        ST_HIT_FILE => {
            // File results are read briefly and let go; the &'static of st_fs_result isn't held during f.
            let src = match st_fs_result() {
                Some(fs) if h.reference >= 0 && h.reference < fs.n => {
                    let i = h.reference as usize;
                    let path = st_wide_to_string(&fs.path[i]);
                    fs_icon(&path, fs.flags[i], px)
                }
                _ => None,
            };
            if let Some(src) = src {
                let mut tmp = Icon::new();
                tmp.src = Some(src);
                return f(&mut tmp);
            }
        }
        ST_HIT_SETTING => {
            if h.reference >= 0 {
                let idx = h.reference as usize;
                if let Some(st) = ST_SETTINGS.get(idx) {
                    let mut cache = ST_SETTING_ICONS.borrow_mut();
                    if cache.len() < ST_SETTINGS.len() {
                        cache.resize_with(ST_SETTINGS.len(), || (false, Icon::new()));
                    }
                    if let Some((tried, ic)) = cache.get_mut(idx) {
                        if !*tried {
                            *tried = true;
                            ic.src = crate::apps::icon_exe_for_entry(st.uri.split(" --").next().unwrap_or(st.uri), "", Some(st.name))
                                .and_then(|p| st_exe_icon(&p.to_string_lossy(), px));
                            if ic.src.is_none() && !st.uri.starts_with("ms-settings:") && !st.uri.ends_with(':') {
                                let sys_dir = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
                                let sys_path = if st.uri.eq_ignore_ascii_case("regedit.exe") {
                                    format!("{sys_dir}\\regedit.exe")
                                } else {
                                    format!("{sys_dir}\\System32\\{}", st.uri)
                                };
                                ic.src = st_exe_icon(&sys_path, px)
                                    .or_else(|| icon_from_parsing_name(&sys_path, px));
                            }
                        }
                        // Let go of the cache before f (which can pump messages), then put the icon back.
                        let mut taken = std::mem::take(ic);
                        drop(cache);
                        let r = f(&mut taken);
                        if let Some((_, slot)) = ST_SETTING_ICONS.borrow_mut().get_mut(idx) {
                            *slot = taken;
                        }
                        return r;
                    }
                }
            }
        }
        ST_HIT_APP_INDEX => {
            if h.reference >= 0 {
                let idx = h.reference as usize;
                let taken = {
                    let mut list = ST_IDX.borrow_mut();
                    list.get_mut(idx).map(|e| std::mem::take(&mut e.icon))
                };
                if let Some(mut ic) = taken {
                    let r = f(&mut ic);
                    if let Some(e) = ST_IDX.borrow_mut().get_mut(idx) {
                        e.icon = ic;
                    }
                    return r;
                }
            }
        }
        _ => {}
    }
    let mut none = ST_NO_ICON.borrow_mut();
    f(&mut *none)
}

/// Looks for NectarLink when Start opens: ST_NL 0 = not installed, 1 = installed, 2 = running.
pub fn start_nl_check() {
    ST_NL.set(0);
    let Some(path) = crate::nl_json::nectarlink_exe() else {
        ST_NL_EXE.borrow_mut().clear();
        let _ = crate::nl_json::probe_installed();
        return;
    };
    let exe = path.to_string_lossy().into_owned();
    *ST_NL_EXE.borrow_mut() = exe;
    let _ = crate::nl_json::probe_installed();
    ST_NL.set(1);
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return;
    };
    let mut pe: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snap, &mut pe) }.is_ok();
    while ok {
        if st_wide_to_string(&pe.szExeFile).to_lowercase() == "nectarlink-desktop.exe" {
            ST_NL.set(2);
            break;
        }
        ok = unsafe { Process32NextW(snap, &mut pe) }.is_ok();
    }
    let _ = unsafe { CloseHandle(snap) };
}

/// Loads NectarLink's icon once when it is installed.
pub fn start_nl_icon_load() {
    if ST_NL_ICON_TRIED.get() || ST_NL.get() == 0 {
        return;
    }
    ST_NL_ICON_TRIED.set(true);
    let exe = ST_NL_EXE.borrow().clone();
    ST_NL_ICON.borrow_mut().src = icon_from_parsing_name(&exe, s(28.0));
}

/// Marks Start's list to be built again. Called from core_c2 (relayout) and start_draw.rs.
pub fn start_lists_invalidate() {
    ST_LISTS_READY.set(false);
    ST_HITS_GEN.set(-1);
}

#[cfg(test)]
mod typed_commands {
    #[test]
    fn programs_and_places_are_offered_but_questions_are_not() {
        for yes in ["cmd", "ipconfig /all", "regedit", r"C:\Windows", r"C:\Windows\System32\cmd.exe"] {
            assert!(super::runs(yes), "{yes}");
        }
        for no in ["find a recipe", "c", "", r"\\server\share", r"C:\there is no such folder", "surely-no-program"] {
            assert!(!super::runs(no), "{no}");
        }
    }
}
