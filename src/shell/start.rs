//! Sumber: w12start.inc:1-757 (global, indeks, semua aplikasi, pencarian, menu konteks, ikon hasil).
//! Status: kode lengkap; cargo check lib+bins lolos 2026-11-14; belum diuji runtime. Pemilik: H06.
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

// Ukuran panel dan batas daftar (w12start.inc:17-18).
pub const START_W: i32 = 780;
/// 2026-11-15: 618 -> 680 agar Disematkan muat 4 baris (24 aplikasi).
pub const START_H: i32 = 680;
pub const START_PINS: i32 = 24;
pub const START_MAXQ: i32 = 63;
pub const START_HITS: i32 = 24;
pub const ST_APP_INDEX_MAX: i32 = 4000;
pub const ST_ALLAPP_MAX: i32 = ST_APP_INDEX_MAX + MAXAPPS;

// Jenis baris hasil (w12start.inc:19). Disimpan di `StHit.kind`.
pub const ST_HIT_APP_INDEX: i32 = 0;
pub const ST_HIT_APP_LIST: i32 = 1;
pub const ST_HIT_SETTING: i32 = 2;
pub const ST_HIT_FILE: i32 = 3;
pub const ST_HIT_CALC: i32 = 4;
pub const ST_HIT_CMD: i32 = 5;

/// Baris hasil pencarian (w12start.inc:23).
pub type StHit = W12SearchHit;

/// Entri indeks shell:AppsFolder (`StIdx`, :21). `id` = shell:AppsFolder.
/// Ikon dibuat di thread UI saat indeks dipasang (`st_idx_install`), bukan di thread latar.
pub struct StIdx {
    pub name: String,
    pub id: String,
    pub fields: W12SearchFields,
    /// Jalur exe asli (PKEY target); kosong bila bukan berkas berhuruf drive. Ikon diambil dari sini bila ada.
    pub exe: String,
    pub icon: Icon,
    pub icon_tried: bool,
}

/// Satu entri hasil thread latar (bagian dari `StIdxBuild`, :22). Hanya berisi data yang aman lintas thread.
pub struct StIdxEntry {
    pub name: String,
    pub id: String,
    pub fields: W12SearchFields,
    pub exe: String,
}

/// Paket hasil thread latar (`StIdxBuild`, :22). Dikirim ke UI lewat LPARAM sebagai `Box`.
pub struct StIdxBuild {
    pub v: Vec<StIdxEntry>,
    /// Lama enumerasi di thread latar (ms), untuk catatan log.
    pub ms: u32,
}

/// Katalog pengaturan (`StSetting`, :24). Nama dan keyword ditulis tetap; bidang pencarian dibangun saat dibutuhkan.
pub struct StSetting {
    pub name: &'static str,
    pub keywords: &'static str,
    pub uri: &'static str,
}

/// Referensi semua aplikasi (`StAllAppRef`, :25). `kind` 0 = indeks shell:AppsFolder, 1 = apps.txt khusus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StAllAppRef {
    pub kind: i32,
    pub reference: i32,
}

/// Bidang pencarian aplikasi yang sudah dibangun (`StAppSearchFields`, :124).
/// `snapshot` menyimpan nama saat bidang dibangun; bila berubah, bidang dibangun ulang.
#[derive(Default)]
pub struct StAppSearchFields {
    pub used: bool,
    pub snapshot: String,
    pub fields: Option<W12SearchFields>,
}

// Global Start dan pencarian (w12start.inc:26-64, :48-64, :72-116).
// Nilai Copy memakai Cell; daftar dan string memakai RefCell (lihat CONVENTIONS.md).
pub static ST_ALL_APPS: SyncCell<RefCell<Vec<StAllAppRef>>> = SyncCell::new(RefCell::new(Vec::new()));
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
/// Indeks perlu dipindai ulang: ada perubahan Start Menu/AppsFolder yang belum tercermin (2026-11-24).
pub static ST_IDX_DIRTY: AtomicBool = AtomicBool::new(false);
/// Pemberitahuan shell untuk folder Start Menu sudah terdaftar (2026-11-24).
pub static ST_NOTIFY_ON: AtomicBool = AtomicBool::new(false);
/// Debounce setelah pemberitahuan perubahan, dalam ms.
pub const APPIDX_DEBOUNCE_MS: u32 = 1_500;
/// Safety-net rescan of the app index, in ms. Installs send a notification, and opening Start rescans anyway;
/// every scan makes Windows look up all packaged apps, so it must not run all day.
pub const APPIDX_POLL_MS: u32 = 600_000;
/// SHCNE_ALLEVENTS (nilai sama dengan desk_icons.rs).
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
/// Menu Daya: 0 tertutup, 1 daftar, 2 konfirmasi Mulai ulang, 3 konfirmasi Matikan (:60).
pub static ST_POWER: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// NectarLink: 0 belum terpasang, 1 terpasang tetapi tidak berjalan, 2 berjalan (:61).
pub static ST_NL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ST_NL_EXE: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static ST_NL_ICON: SyncCell<RefCell<Icon>> = SyncCell::new(RefCell::new(Icon::new()));
pub static ST_SETTINGS_READY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static ST_SETTING_FIELDS: SyncCell<RefCell<Vec<W12SearchFields>>> = SyncCell::new(RefCell::new(Vec::new()));
static ST_SETTING_ICONS: SyncCell<RefCell<Vec<(bool, Icon)>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static ST_APP_SEARCH: SyncCell<RefCell<Vec<StAppSearchFields>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Penangan menu konteks yang sedang aktif (dipakai saat WM_MENUCHAR/WM_INITMENUPOPUP lewat HandleMenuMsg).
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
    StSetting { name: "AetherRS Snipping Tool", keywords: "aetherrs snipping tool screenshot capture", uri: "aethersnip.exe" },
    StSetting { name: "AetherRS Paint", keywords: "aetherrs paint mspaint draw image editor", uri: "aetherpaint.exe" },
    StSetting { name: "AetherRS Sound Recorder", keywords: "aetherrs sound recorder voice audio microphone record rekam suara", uri: "aetherrecorder.exe" },
    StSetting { name: "AetherRS Camera", keywords: "aetherrs camera webcam kamera", uri: "aethercam.exe" },
    StSetting { name: "AetherRS Photos", keywords: "aetherrs photos foto picture gallery", uri: "aetherphotos.exe" },
    StSetting { name: "AetherRS Media Player", keywords: "aetherrs media player music video mp4", uri: "aethermedia.exe" },
    StSetting { name: "AetherRS File Explorer", keywords: "aetherrs files file explorer manager", uri: "aetherfiles.exe" },
    StSetting { name: "AetherRS System Tools", keywords: "aetherrs system tools services event viewer regedit device disk", uri: "aetheradmin.exe" },
    StSetting { name: "Services", keywords: "services.msc service manager background daemon", uri: "services.msc" },
    StSetting { name: "Event Viewer", keywords: "event viewer eventvwr logs errors warnings", uri: "eventvwr.msc" },
    StSetting { name: "Registry Editor", keywords: "registry editor regedit hkcu hklm", uri: "regedit.exe" },
    StSetting { name: "Device Manager", keywords: "device manager devmgmt hardware drivers", uri: "devmgmt.msc" },
    StSetting { name: "Disk Management", keywords: "disk management diskmgmt partitions volumes drives", uri: "diskmgmt.msc" },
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

/// Membangun bidang pencarian katalog pengaturan sekali (`StSettingsEnsure`, :116).
fn st_settings_ensure() {
    if ST_SETTINGS_READY.get() {
        return;
    }
    let fields: Vec<W12SearchFields> = ST_SETTINGS
        .iter()
        .map(|st| {
            w12_search_build_fields(st.keywords).unwrap_or(W12SearchFields {
                lower: Vec::new(),
                initials: Vec::new(),
            })
        })
        .collect();
    *ST_SETTING_FIELDS.borrow_mut() = fields;
    ST_SETTINGS_READY.set(true);
}

/// Membangun ulang bidang pencarian aplikasi bila nama berubah (`StAppSearchEnsure`, :132).
/// Nama diambil sebagai salinan agar borrow `APPS` tidak dipegang saat membangun bidang.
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
// Indeks shell:AppsFolder (w12start.inc:154-249)
// ---------------------------------------------------------------------------

/// Status "indeks pernah dipasang" (`g_stIdx != NULL`, :221-240). Privat.
static ST_IDX_LOADED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// Membaca string dari PWSTR milik COM lalu membebaskannya (:176-181).
fn st_take_pwstr(p: PWSTR) -> String {
    if p.0.is_null() {
        return String::new();
    }
    // SAFETY: p berasal dari IShellItem::GetDisplayName (memori CoTaskMem) dan tidak dipakai setelah dibebaskan di sini.
    unsafe {
        let text = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const c_void));
        text
    }
}

/// Jalur exe asli item AppsFolder (PKEY target, seperti `app_from_shell_item`). Kosong bila tidak berupa path
/// berhuruf drive (mis. aplikasi Store/UWP).
fn st_idx_exe(item: &IShellItem) -> String {
    let Ok(si2) = item.cast::<IShellItem2>() else {
        return String::new();
    };
    // SAFETY: GetString dengan kunci properti tetap; PWSTR hasilnya dibebaskan oleh st_take_pwstr.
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

/// Ikon langsung dari berkas exe di disk (`PrivateExtractIconsW`), melewati cache ikon shell yang bisa basi
/// setelah exe diperbarui. Tidak ada alokasi tetap: satu HICON dibuat lalu langsung dilepas. None bila gagal.
fn st_exe_icon(path: &str, px: i32) -> Option<IWICBitmapSource> {
    if path.is_empty() || path.encode_utf16().count() >= 260 {
        return None;
    }
    let mut buf = [0u16; 260];
    for (i, c) in path.encode_utf16().enumerate() {
        buf[i] = c;
    }
    let mut hi = [HICON(null_mut())];
    // SAFETY: buf berakhir NUL (sisa nol) dan hidup selama pemanggilan; hi punya satu slot untuk ikon pertama.
    let _ = unsafe { PrivateExtractIconsW(&buf, 0, px, px, Some(&mut hi), None, 0) };
    if hi[0].0.is_null() {
        return None;
    }
    let out = icon_from_hicon(hi[0], px);
    // SAFETY: HICON ini dibuat PrivateExtractIconsW di atas dan belum pernah dilepas.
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

/// Mengenumerasi shell:AppsFolder (`StIdxThread` :154-205). Entri dengan nama/ID kosong, atau yang gagal
/// dibangun bidang pencariannya, dilewati tanpa membatalkan enumerasi. Semua objek COM dilepas di sini.
fn st_idx_enumerate() -> Vec<StIdxEntry> {
    let mut out: Vec<StIdxEntry> = Vec::new();
    // SAFETY: dipanggil di thread latar yang sudah CoInitializeEx; pointer COM dikelola wrapper windows-rs (Drop melepas referensi).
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
            // "File Explorer" dibuka sebagai File Explorer yang diubah (shell_open_with) bila [files] own=1; kata lama (AetherRS Explorer, AetherRS Files) tetap bisa dicari.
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

/// Thread latar indeks (`StIdxThread` :154-205): enumerasi, lalu kirim `StIdxBuild` ke jendela utama lewat WM_W12_APPIDX.
fn st_idx_thread(host: isize) {
    // SAFETY: CoInitializeEx dipasangkan dengan CoUninitialize hanya bila pemanggilannya berhasil (S_OK atau S_FALSE).
    let co = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let uninit = co.is_ok();
    let t0 = std::time::Instant::now();
    let v = st_idx_enumerate();
    let ms = t0.elapsed().as_millis() as u32;
    if uninit {
        // SAFETY: pasangan dari CoInitializeEx yang berhasil di atas.
        unsafe { CoUninitialize() };
    }
    let build = Box::into_raw(Box::new(StIdxBuild { v, ms }));
    // SAFETY: host adalah HWND jendela utama; LPARAM membawa pointer StIdxBuild yang kepemilikannya pindah ke penerima.
    let posted = unsafe {
        PostMessageW(
            Some(HWND(host as *mut c_void)),
            WM_W12_APPIDX,
            WPARAM(0),
            LPARAM(build as isize),
        )
    };
    if posted.is_err() {
        // SAFETY: pointer dari Box::into_raw di atas belum diterima siapa pun; dikembalikan ke Box agar dibebaskan.
        drop(unsafe { Box::from_raw(build) });
        ST_IDX_DIRTY.store(true, AtomicOrdering::SeqCst);
        ST_IDX_BUSY.store(false, AtomicOrdering::SeqCst);
    }
}

/// Memulai pembaruan indeks di thread latar bila belum pernah dipasang atau sudah lebih dari 3 detik sejak
/// pembaruan terakhir (`StIdxRefresh` :242-249). 2026-11-16: sebelumnya 10 menit, sehingga aplikasi yang baru
/// dipasang tidak muncul di Start sampai cache habis. Enumerasi dilakukan di thread latar dan ikon hanya
/// dimuat ulang bila daftarnya berubah (lihat `st_idx_install`).
pub fn st_idx_refresh() {
    // SAFETY: GetTickCount tidak punya prasyarat.
    let now = unsafe { GetTickCount64() };
    if ST_IDX_LOADED.get() && now.saturating_sub(ST_IDX_TICK.get()) < 3_000 {
        return;
    }
    st_idx_spawn();
}

/// Menjalankan enumerasi di thread latar bila tidak sedang berjalan. Mengembalikan false bila tidak dimulai.
fn st_idx_spawn() -> bool {
    if ST_IDX_BUSY
        .compare_exchange(false, true, AtomicOrdering::SeqCst, AtomicOrdering::SeqCst)
        .is_err()
    {
        return false;
    }
    // Enumerasi dimulai sekarang: perubahan yang terjadi sesudah ini menandai indeks kotor lagi.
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

/// Pemindaian ulang tanpa throttle: dipakai debounce pemberitahuan, pemindaian berkala, dan saat startup.
/// Bila enumerasi masih berjalan, indeks ditandai kotor; `st_idx_install` lalu menjadwalkan pemindaian lagi.
pub fn st_idx_refresh_now() {
    if ST_IDX_BUSY.load(AtomicOrdering::SeqCst) {
        ST_IDX_DIRTY.store(true, AtomicOrdering::SeqCst);
        return;
    }
    st_idx_spawn();
}

/// Pemberitahuan perubahan Start Menu (WM_W12_STARTNOTIFY): tandai kotor dan mulai debounce. Pemberitahuan yang
/// datang beruntun hanya memicu satu pemindaian, setelah jeda `APPIDX_DEBOUNCE_MS` tanpa perubahan baru.
pub fn st_idx_notify_changed() {
    ST_IDX_DIRTY.store(true, AtomicOrdering::SeqCst);
    set_timer(T_APPIDX_DEBOUNCE, APPIDX_DEBOUNCE_MS);
}

/// Mendaftarkan pemberitahuan shell untuk folder Start Menu (semua pengguna dan pengguna aktif, rekursif) serta
/// AppsFolder. Dipanggil sekali saat startup. Bila gagal, perubahan tetap tertangkap pemindaian berkala.
pub fn st_idx_register_notify() {
    if ST_NOTIFY_ON.load(AtomicOrdering::SeqCst) {
        return;
    }
    let h = MSG.get();
    if h.0.is_null() {
        return;
    }
    let mut entries: Vec<SHChangeNotifyEntry> = Vec::new();
    // SAFETY: pidl dari SHGetKnownFolderIDList dibiarkan hidup selama proses (SHChangeNotifyRegister merujuknya).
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
        // SHCNRF_InterruptLevel | SHCNRF_ShellLevel (pola desk_icons.rs ensure_notify).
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

/// Memasang hasil indeks dari thread latar (`StIdxInstall` :221-240). Dipanggil dari WM_W12_APPIDX (core_c4b).
pub fn st_idx_install(lp: LPARAM) {
    ST_IDX_BUSY.store(false, AtomicOrdering::SeqCst);
    // Perubahan yang datang selama enumerasi belum tercermin: jadwalkan pemindaian ulang.
    if ST_IDX_DIRTY.load(AtomicOrdering::SeqCst) {
        set_timer(T_APPIDX_DEBOUNCE, APPIDX_DEBOUNCE_MS);
    }
    if lp.0 == 0 {
        return;
    }
    // SAFETY: lp berisi pointer dari Box::into_raw di st_idx_thread; pesan ini hanya diterima sekali.
    let StIdxBuild { v, ms } = *unsafe { Box::from_raw(lp.0 as *mut StIdxBuild) };
    if v.is_empty() && ST_IDX_LOADED.get() {
        return;
    }
    // 2026-11-16: daftar sama dengan yang sudah ada → pertahankan ikon yang sudah dimuat (tanpa kedip).
    if ST_IDX_LOADED.get() {
        let same = {
            let idx = ST_IDX.borrow();
            idx.len() == v.len()
                && idx.iter().zip(v.iter()).all(|(a, b)| a.name == b.name && a.id == b.id && a.exe == b.exe)
        };
        if same {
            // SAFETY: GetTickCount tidak punya prasyarat.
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
        })
        .collect();
    let mut old = std::mem::replace(&mut *ST_IDX.borrow_mut(), fresh);
    for e in old.iter_mut() {
        icon_free(&mut e.icon);
    }
    ST_IDX_LOADED.set(true);
    ST_IDX_GEN.set(ST_IDX_GEN.get() + 1);
    // SAFETY: GetTickCount tidak punya prasyarat.
    ST_IDX_TICK.set(unsafe { GetTickCount64() });
    ST_N_HITS.set(0);
    crate::log::log(&format!("appidx: list changed, {n} apps (read in {ms} ms)"));
    st_search();
    // Start terbuka: gambar ulang agar aplikasi baru langsung terlihat, tidak hanya saat mengetik atau di Semua aplikasi.
    if PANEL_OPEN.get() == PN_START {
        let pan = PAN.get();
        if !pan.0.is_null() {
            // pan adalah HWND panel yang non-null; w12_invalidate memposting WM_W12_RENDER untuk panel berlapis.
            let _ = w12_invalidate(pan, None, false);
        }
    } else {
        trim_soon();
    }
}

// ---------------------------------------------------------------------------
// Daftar semua aplikasi (w12start.inc:251-352)
// ---------------------------------------------------------------------------

/// Membatalkan cache daftar semua aplikasi (`StAllAppsInvalidate` :251-255).
/// Jumlah baris "Semua aplikasi". 2026-11-15: sebelumnya kode memakai `ST_ALL_N_APPS`, padahal itu kunci cache
/// (jumlah APPS taskbar, ±10), sehingga hanya ±10 baris pertama (semua berawalan A) yang tampil dan bisa dipilih.
pub fn st_all_len() -> i32 {
    ST_ALL_APPS.borrow().len() as i32
}

pub fn st_all_apps_invalidate() {
    ST_ALL_IDX_GEN.set(-1);
    ST_ALL_N_APPS.set(-1);
}

/// Nama baris daftar semua aplikasi (`StAllAppName` :257-261). Di luar rentang → kosong.
pub fn st_all_app_name(r: StAllAppRef) -> String {
    if r.kind == 0 {
        ST_IDX
            .borrow()
            .get(r.reference as usize)
            .map(|e| e.name.clone())
            .unwrap_or_default()
    } else {
        APPS.borrow()
            .get(r.reference as usize)
            .map(|a| a.name.clone())
            .unwrap_or_default()
    }
}

/// Huruf pertama nama dalam huruf kecil, untuk urutan dan lompat huruf. Nama kosong → '\0'.
pub fn st_first_lower(name: &str) -> char {
    name.chars()
        .next()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .unwrap_or('\0')
}

/// Menyusun daftar semua aplikasi: indeks shell:AppsFolder, lalu apps.txt tanpa duplikat (tanpa membedakan
/// huruf besar-kecil), diurutkan menurut nama (`StAllAppsEnsure` :273-291). Dilewati bila cache masih berlaku.
pub fn st_all_apps_ensure() {
    let napps = apps_count();
    if ST_ALL_IDX_GEN.get() == ST_IDX_GEN.get() && ST_ALL_N_APPS.get() == napps {
        return;
    }
    // (nama huruf kecil, referensi). `seen` hanya dipakai untuk memeriksa duplikat apps.txt.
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
    *ST_ALL_APPS.borrow_mut() = list.into_iter().map(|(_, r)| r).collect();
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

/// Teks parsing untuk baris daftar semua aplikasi (`StAllAppParsingName` :293-309). None bila indeks di luar rentang.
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

/// Membuka baris daftar semua aplikasi (`StAllAppOpen` :311-318). Aplikasi khusus dibuka lewat `start_pick` (T07).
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

/// Langkah tinggi baris daftar semua aplikasi (`StAllAppsMaxScroll` :320-326). Bila belum diukur, pakai S(40).
fn st_all_row_step() -> i32 {
    let v = ST_ALL_ROW_STEP.get();
    if v > 0 {
        v
    } else {
        s(40.0)
    }
}

/// Tinggi tampilan daftar semua aplikasi. Bila belum diukur, pakai S(400).
fn st_all_view_height() -> i32 {
    let v = ST_ALL_VIEW_HEIGHT.get();
    if v > 0 {
        v
    } else {
        s(400.0)
    }
}

/// Scroll maksimum daftar semua aplikasi (`StAllAppsMaxScroll` :320-326).
pub fn st_all_apps_max_scroll() -> i32 {
    let content = ST_ALL_APPS.borrow().len() as i32 * st_all_row_step();
    (content - st_all_view_height()).max(0)
}

/// Menjepit scroll daftar semua aplikasi ke [0, maks] (`StAllAppsClampScroll` :328-333).
pub fn st_all_apps_clamp_scroll() {
    let max = st_all_apps_max_scroll();
    ST_ALL_SCROLL.set(ST_ALL_SCROLL.get().clamp(0, max));
}

/// Melompat ke baris pertama dengan huruf awal `letter` (0 = a ... 25 = z) pada daftar semua aplikasi
/// (`StartAllAppsJumpToLetter` :335-352). Pencarian biner memakai urutan yang sudah disusun `st_all_apps_ensure`.
pub fn start_all_apps_jump_to_letter(letter: i32) {
    st_all_apps_ensure();
    if !(0..=25).contains(&letter) {
        return;
    }
    let names: Vec<char> = ST_ALL_APPS
        .borrow()
        .iter()
        .map(|r| st_first_lower(&st_all_app_name(*r)))
        .collect();
    let n = names.len();
    if n == 0 {
        return;
    }
    let target = char::from(b'a' + letter as u8);
    let lo = names.partition_point(|&c| c < target).min(n - 1);
    ST_ALL_SELECTED.set(lo as i32);
    // 2026-11-15: gulir halus ke huruf, bukan lompat
    super::start_draw::all_scroll_to(lo as i32 * st_all_row_step());
}

// ---------------------------------------------------------------------------
// Hasil pencarian: penambahan, nama, dan papan klip (w12start.inc:355-392)
// ---------------------------------------------------------------------------

/// Hasil pencarian file terakhir (`g_fsRes`), atau None bila belum ada.
pub(crate) fn st_fs_result() -> Option<&'static FsResult> {
    let p = FS_RES.get();
    if p.is_null() {
        None
    } else {
        // SAFETY: pointer dikelola filesearch; hanya dibaca singkat di thread UI dan hasilnya disalin ke String.
        Some(unsafe { &*p })
    }
}

/// Menyalin string UTF-16 yang berakhir NUL (atau seluruh buffer) menjadi String.
fn st_wide_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Menambahkan hasil ke daftar teratas berkapasitas START_HITS (`StAddHit` :355-359).
fn st_add_hit(hit: StHit) {
    let mut hits = ST_HITS.borrow_mut();
    if hits.len() != START_HITS as usize {
        hits.resize(START_HITS as usize, StHit::default());
    }
    let mut n = ST_N_HITS.get();
    w12_search_top_add(&mut hits[..], Some(&mut n), Some(&hit));
    ST_N_HITS.set(n);
}

/// Nama tampilan sebuah hasil (`StHitName` :361-369). Di luar rentang → kosong.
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
        ST_HIT_CMD => ST_CMD_TEXT.borrow().clone(),
        _ => APPS
            .borrow()
            .get(h.reference as usize)
            .map(|a| a.name.clone())
            .unwrap_or_default(),
    }
}

/// Menyalin teks ke papan klip sebagai CF_UNICODETEXT (`StCopyClip` :380-392).
fn st_copy_clip(text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: pemanggilan clipboard dan memori global; memori dibebaskan bila SetClipboardData gagal, dan clipboard selalu ditutup.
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
// Pencarian (w12start.inc:394-466)
// ---------------------------------------------------------------------------

/// Membentuk satu hasil dengan urutan bidang seperti `StAddHit` (:355-359).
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

/// Teks kueri saat ini (`g_stQuery`) dari buffer UTF-16 dan panjang kueri.
fn st_query_string() -> String {
    let q = ST_QUERY.borrow();
    let n = (ST_Q_LEN.get().clamp(0, START_MAXQ) as usize).min(q.len());
    String::from_utf16_lossy(&q[..n])
}

/// Mengambil paling banyak `max_units` unit UTF-16 dari teks, sesuai batas buffer C++.
fn st_clip_units(text: &str, max_units: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(max_units).collect();
    String::from_utf16_lossy(&units)
}

/// True bila hasil teratas (k < nHits) sudah memakai nama ini tanpa membedakan huruf besar-kecil (`StSearch` :423).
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

/// Menghitung ulang hasil untuk kueri saat ini (`StSearch` :394-466). Dipanggil saat kueri, indeks, atau berkas berubah.
pub fn st_search() {
    let query = st_query_string();
    if query.is_empty() {
        // Kueri kosong: hasil dan kunci kirim berkas ikut dikosongkan (dc).
        ST_N_HITS.set(0);
        ST_HITS_Q.borrow_mut().clear();
        ST_FS_SENT_Q.borrow_mut().clear();
        ST_FS_SENT_CAP.set(0);
        ST_FS_SENT_GEN.set(-1);
        return;
    }
    // Tidak berubah sejak pencarian terakhir: lewati (cm).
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

    // Aplikasi dan pengaturan hanya di mode NORMAL (dg).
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
        // Aplikasi dok yang tidak ada di indeks (dup dicek terhadap hasil teratas saat ini).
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
        // Nothing fits as typed: forgive a slip.
        if app_hits == 0 {
            for (i, e) in ST_IDX.borrow().iter().enumerate() {
                let sc = crate::search::w12_search_fuzzy(&e.fields.lower, &wq);
                if sc != 0 {
                    st_add_hit(st_make_hit(ST_HIT_APP_INDEX, i as i32, sc + used_boost(&e.name) / 3, -1, 0, i as i32));
                }
            }
        }
        // Pengaturan: skor tanpa posisi kecocokan (mpos = -1, mlen = panjang kueri).
        {
            let sfs = ST_SETTING_FIELDS.borrow();
            for (i, f) in sfs.iter().enumerate() {
                if let Some(st) = ST_SETTINGS.get(i) {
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
                    if !st.uri.starts_with("ms-settings:")
                        && !st.name.starts_with("AetherRS ")
                        && st.uri != "aethersearch.exe"
                        && st_has_hit_named(st.name)
                    {
                        continue;
                    }
                }
                let sc = w12_search_score(&f.lower, &f.initials, Some(&wq), None, None);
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

    // Kalkulator: hanya bila hasilnya valid (cn).
    if mode == W12Q_CALC || (normal && w12_calc_looks_like(rest)) {
        let mut v = 0.0f64;
        if w12_calc_eval(rest, &mut v) {
            let mut buf = [0u16; 64];
            w12_calc_format(v, &mut buf);
            let num = st_wide_to_string(&buf);
            *ST_CALC.borrow_mut() = st_clip_units(&format!("= {num}"), 63);
            st_add_hit(st_make_hit(ST_HIT_CALC, 0, 1100, -1, 0, -1));
        }
    }

    // Perintah: hanya bila ada isinya (co).
    if mode == W12Q_CMD && !rest.is_empty() {
        *ST_CMD_TEXT.borrow_mut() = st_clip_units(&format!("Run: {rest}"), 95);
        st_add_hit(st_make_hit(ST_HIT_CMD, 0, 1100, -1, 0, -1));
    }

    // Berkas: FsQuery hanya bila kunci kirim berubah (cl, dc).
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
        // Hasil berkas hanya bila sesuai generasi kueri (dk).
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
// Membuka hasil (w12start.inc:469-538)
// ---------------------------------------------------------------------------

/// Menjalankan perintah dari kueri `Jalankan:` (`StRunCommand` :469-487). Ctrl+Shift menjalankan sebagai admin.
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
    // SAFETY: GetKeyState hanya membaca status tombol modifier.
    let admin = unsafe {
        (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0
            && (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0
    };
    super::run_mode::run_history_push(rest);
    // Seluruh string sudah disalin ke Vec sebelum panel ditutup (cw).
    panel_close();
    if !admin && SHELL_MODE.get() {
        // PORT: mode shell memakai jalur native (ActivateForProtocol/ActivateApplication) agar tidak butuh Explorer.
        // Bila jalur itu tidak berlaku, shell_open_with jatuh ke ShellExecute biasa. Admin (runas) tetap ShellExecute.
        let target = String::from_utf16_lossy(&file[..file.len() - 1]);
        let arg_s = (!args.is_empty()).then(|| String::from_utf16_lossy(&args[..args.len() - 1]));
        super::hotkeys::shell_open_with(&target, arg_s.as_deref());
        return;
    }
    let verb = to_wide_z(if admin { "runas" } else { "open" });
    let args_pw = if args.is_empty() { PCWSTR::null() } else { pcw(&args) };
    // SAFETY: ShellExecuteW menerima string NUL-terminated yang hidup selama pemanggilan.
    unsafe {
        let _ = ShellExecuteW(
            Some(MSG.get()),
            pcw(&verb),
            pcw(&file),
            args_pw,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Membuka berkas atau folder hasil (`StOpenHit` :509-521). Folder di mode shell dibuka di jendela Explorer.
fn st_open_file_hit(idx: i32) {
    let Some(fs) = st_fs_result() else {
        return;
    };
    if idx < 0 || idx >= fs.n {
        return;
    }
    // Disalin dulu: pan_uri menutup panel (cw).
    let path = st_wide_to_string(&fs.path[idx as usize]);
    let wide = to_wide_z(&path);
    // SAFETY: GetFileAttributesW hanya membaca atribut dari string NUL-terminated.
    let attr = unsafe { GetFileAttributesW(pcw(&wide)) };
    if SHELL_MODE.get() && attr != INVALID_FILE_ATTRIBUTES && (attr & FILE_ATTRIBUTE_DIRECTORY.0) != 0 {
        panel_close();
        open_folder_window(&path);
        return;
    }
    pan_uri(&path);
}

/// Membuka hasil ke-`k` (`StOpenHit` :489-538). `k == n` adalah baris pencarian web.
pub fn st_open_hit(k: i32) {
    let n = ST_N_HITS.get();
    if k < 0 || k > n {
        return;
    }
    if k == n {
        // Baris web: kueri tanpa prefiks dikodekan menjadi URL pencarian (cp, cu, cv).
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
            // Hasil tanpa "= " disalin ke papan klip, lalu Start ditutup (cw).
            let calc = ST_CALC.borrow().clone();
            let value = st_clip_units(calc.strip_prefix("= ").unwrap_or(calc.as_str()), 63);
            st_copy_clip(&value);
            panel_close();
        }
        ST_HIT_CMD => {
            let query = st_query_string();
            let mut rest: &str = &query;
            let _ = w12_query_classify(&query, Some(&mut rest));
            st_run_command(rest);
        }
        _ => {
            let hit = ST_IDX.borrow().get(h.reference as usize).map(|e| (e.name.clone(), e.id.clone()));
            if let Some((name, id)) = hit {
                let target = st_clip_units(&st_idx_target(&id), 599);
                used_note(&name);
                panel_close();
                if !crate::apps::open_builtin_by_name(&name) {
                    super::hotkeys::shell_open(&target);
                }
            }
        }
    }
}

fn start_clear_cached_icons() {
    let mut list = ST_IDX.borrow_mut();
    for e in list.iter_mut() {
        icon_free(&mut e.icon);
        e.icon_tried = false;
    }
    let mut settings = ST_SETTING_ICONS.borrow_mut();
    for (tried, ic) in settings.iter_mut() {
        icon_free(ic);
        *tried = false;
    }
}

/// Membebaskan seluruh cache ikon `ST_IDX` saat panel Start tertutup (hemat RAM bitmap tanpa menghapus indeks teks).
pub fn start_trim_icons() {
    if PANEL_OPEN.get() == PN_START {
        return;
    }
    start_clear_cached_icons();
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

/// Pesan menu konteks (IContextMenu3, lalu IContextMenu2) yang diteruskan dari WndProc panel Start
/// (C++ `StartContextMenuMessage`, :544-562). Mengembalikan true bila pesan sudah ditangani.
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

/// Ref konteks untuk id panel (C++ `W12StartContextFromHit` dengan basis PAN_ID_START_*).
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

/// Baris FILE di daftar Start (C++ `StartContextIsFile`, :564-570).
fn start_context_is_file(hit: i32) -> bool {
    let r = start_context_ref(hit);
    if r.kind != W12_CTX_SEARCH_RESULT || r.index < 0 || r.index >= ST_N_HITS.get() {
        return false;
    }
    let hits = ST_HITS.borrow();
    hits.get(r.index as usize).is_some_and(|h| h.kind == ST_HIT_FILE)
}

/// Nama parsing aplikasi: AUMID lalu jalur launch/exe (C++ `StartContextParsingName`, :581-606).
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

/// Nama parsing untuk id panel (C++ `StartContextParsingName`, :572-607).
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
            // Jalur penuh berkas dari pencarian berkas (cr).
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

/// Titik tengah baris panel dalam koordinat layar (C++ `StartContextHitCenter`, :609-623).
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
        let rise = (1.0 - start_pan_ease()) * sf(PAN_RISE as f32);
        let pm = s(PAN_MARGIN as f32);
        return Some(POINT {
            x: wr.left + pm + ((r.left + r.right) * 0.5) as i32,
            y: wr.top + pm + ((r.top + r.bottom) * 0.5 + rise) as i32,
        });
    }
    None
}

/// Salinan lokal `pan_ease` (panel.rs, privat): kurva easing panel saat muncul.
fn start_pan_ease() -> f32 {
    let u = 1.0 - PAN_T.get();
    1.0 - u * u * u * u
}

/// Id baris yang dipilih lewat keyboard (C++ `StartKeyboardContextHit`, :625-634).
fn start_keyboard_context_hit() -> Option<i32> {
    let sel = ST_ALL_SELECTED.get();
    if ST_ALL_APPS_MODE.get() && ST_Q_LEN.get() == 0 && sel >= 0 && sel < st_all_len() {
        return Some(PAN_ID_START_ALL_APP + sel);
    }
    let sel = ST_SEL.get();
    if ST_Q_LEN.get() != 0 && sel >= 0 && sel < ST_N_HITS.get() {
        return Some(PAN_ID_START_RES + sel);
    }
    // Fokus Beranda: Disematkan atau Terbaru, sesuai urutan di start_draw::home_app_at.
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

/// Menampilkan menu konteks shell untuk `parsing` lalu menjalankan perintah pilihan
/// (C++ `StartContextMenu` bagian pelacakan, :653-711).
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

    // 2026-11-15: menu AetherRS (Buka, admin, sematkan Start/taskbar, lokasi, copot) + "Opsi lainnya" = menu shell.
    let app = super::start_ctx::ctx_app(parsing, file_hit);
    let mut menu: Option<HMENU> = None;
    if let Ok(m) = unsafe { CreatePopupMenu() } {
        menu = Some(m);
        let mut sv = super::start_ctx::ShellVerbs::default();
        let mut sub: Option<HMENU> = None;
        if let Some(cm) = context_menu.as_ref() {
            if let Ok(sm) = unsafe { CreatePopupMenu() } {
                if unsafe { cm.QueryContextMenu(sm, 0, 1, 0x7FFF, CMF_NORMAL | CMF_EXTENDEDVERBS) }.is_ok() {
                    sv = super::start_ctx::scan_shell_menu(sm, cm);
                    *ST_CONTEXT_MENU2.borrow_mut() = cm.cast::<IContextMenu2>().ok();
                    *ST_CONTEXT_MENU3.borrow_mut() = cm.cast::<IContextMenu3>().ok();
                }
                sub = Some(sm);
            }
        }
        super::start_ctx::build_menu(m, &app, &sv, sub);
        if let Some(sm) = sub {
            // Submenu kosong tidak dipasang ke m, jadi dihancurkan sendiri.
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
                    // CMIC_MASK_UNICODE (0x4000) tidak ada di crate windows 0.61; nilainya dipakai langsung.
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
        // Menu berkas memuat pustaka shell; dilepas setelah menu tertutup (cr).
        unsafe { CoFreeUnusedLibraries() };
        trim_soon();
    }
}

/// Membuka menu konteks untuk baris Start di layar `(x, y)`; `(-1, -1)` berarti dari keyboard
/// (C++ `StartContextMenu`, :636-714).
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
    // Dihitung sebelum menu tampil (cr).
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

/// Menjalankan `f` dengan ikon baris hasil `h` pada ukuran `px` (C++ `StHitIcon`, :716-733).
/// Ikon berkas dibuat sementara (tidak di-cache) karena `fs_icon` mengembalikan sumber WIC langsung.
/// Catatan: untuk baris aplikasi/indeks, `APPS`/`ST_IDX` dipegang selama `f` berjalan;
/// `f` tidak boleh menyentuh tabel tersebut.
pub fn st_hit_icon_with<R>(h: &StHit, px: i32, f: impl FnOnce(&mut Icon) -> R) -> R {
    match h.kind {
        // Ikon dilepas dari tabel sebelum f berjalan lalu dikembalikan: f bisa memompa pesan,
        // jadi RefCell tidak boleh dipinjam selama itu.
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
            // Hasil berkas dibaca sebentar lalu dilepas; &'static dari st_fs_result tidak dipegang saat f.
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
                            ic.src = crate::apps::icon_exe_for_entry(st.uri, "", Some(st.name))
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
                        // Lepas pinjaman cache sebelum f (f bisa memompa pesan), lalu kembalikan ikonnya.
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
                    list.get_mut(idx).map(|e| {
                        if !e.icon_tried {
                            e.icon_tried = true;
                            let target = st_idx_target(&e.id);
                            // Use replacement AetherRS app icon in `AetherRS only` mode; preserve Windows icon in `Side-by-side` / `Off` mode.
                            e.icon.src = crate::apps::icon_exe_for_entry(&target, &e.exe, Some(&e.name))
                                .and_then(|p| st_exe_icon(&p.to_string_lossy(), px))
                                .or_else(|| st_exe_icon(&e.exe, px))
                                .or_else(|| icon_from_parsing_name(&target, px));
                        }
                        std::mem::take(&mut e.icon)
                    })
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

/// Deteksi NectarLink saat Start dibuka: ST_NL 0 = tidak terpasang, 1 = terpasang, 2 = berjalan
/// (C++ `StartNlCheck`, :736-749).
pub fn start_nl_check() {
    if ST_NL_EXE.borrow().is_empty() {
        let src = to_wide_z("%ProgramFiles%\\Nectarlink\\nectarlink-desktop.exe");
        let mut buf = [0u16; 260];
        unsafe { ExpandEnvironmentStringsW(pcw(&src), Some(&mut buf[..])) };
        *ST_NL_EXE.borrow_mut() = st_wide_to_string(&buf);
    }
    ST_NL.set(0);
    let exe = ST_NL_EXE.borrow().clone();
    let wide = to_wide_z(&exe);
    if unsafe { GetFileAttributesW(pcw(&wide)) } == INVALID_FILE_ATTRIBUTES {
        return;
    }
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

/// Memuat ikon NectarLink sekali bila terpasang (C++ `StartNlIconLoad`, :751-756).
pub fn start_nl_icon_load() {
    if ST_NL_ICON_TRIED.get() || ST_NL.get() == 0 {
        return;
    }
    ST_NL_ICON_TRIED.set(true);
    let exe = ST_NL_EXE.borrow().clone();
    ST_NL_ICON.borrow_mut().src = icon_from_parsing_name(&exe, s(28.0));
}

/// Menandai daftar Start perlu dibangun ulang. Pemanggil: core_c2.rs (relayout), start_draw.rs (43, 86).
pub fn start_lists_invalidate() {
    ST_LISTS_READY.set(false);
    ST_HITS_GEN.set(-1);
}
