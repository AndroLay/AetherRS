//! AetherRS replacements for Windows apps: which ones are switched on (`[apps] <key>` in settings.ini, on by
//! default), where their exes are, routing of files opened from AetherRS, and their per-user registration as
//! file handlers so they appear in "Open with" and Settings > Default apps.
//!
//! Everything is written under HKCU and removed again when an app is switched off (and by the uninstaller).
//! Windows does not let apps make themselves the default; `Default apps` opens the Settings page for that.

use std::path::PathBuf;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
use windows::Win32::UI::Shell::{
    SHChangeNotify, SHGetStockIconInfo, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHGSI_ICONLOCATION, SHSTOCKICONID, SHSTOCKICONINFO,
    SIID_AUDIOFILES, SIID_DOCASSOC, SIID_IMAGEFILES, SIID_VIDEOFILES,
};

/// One ProgID of an app: the file types it opens and the icon Explorer shows for them.
pub struct FileType {
    pub progid: &'static str,
    pub icon: SHSTOCKICONID,
    pub exts: &'static [&'static str],
}

pub struct App {
    /// Key in `[apps]`.
    pub key: &'static str,
    pub exe: &'static str,
    /// Name in "Open with" and Default apps (distinct from the Windows app with the same window title).
    pub name: &'static str,
    pub desc: &'static str,
    pub types: &'static [FileType],
}

impl App {
    pub fn exts(&self) -> impl Iterator<Item = (&'static FileType, &'static str)> + '_ {
        self.types.iter().flat_map(|t| t.exts.iter().map(move |e| (t, *e)))
    }
}

pub const PHOTOS: App = App {
    key: "photos",
    exe: "aetherphotos.exe",
    name: "AetherRS Photos",
    desc: "View pictures and browse the pictures in a folder.",
    types: &[FileType {
        progid: "AetherRS.Photos.Image",
        icon: SIID_IMAGEFILES,
        exts: &[
            "jpg", "jpeg", "jpe", "jfif", "png", "bmp", "dib", "gif", "tif", "tiff", "ico", "webp", "heic", "heif", "avif", "jxr",
            "wdp", "dng", "arw", "cr2", "cr3", "nef", "nrw", "orf", "raf", "rw2", "pef", "srw",
        ],
    }],
};

pub const MEDIA: App = App {
    key: "media",
    exe: "aethermedia.exe",
    name: "AetherRS Media Player",
    desc: "Play music and videos, with a play queue, shuffle, and repeat.",
    types: &[
        FileType { progid: "AetherRS.MediaPlayer.Audio", icon: SIID_AUDIOFILES, exts: crate::media::AUDIO },
        FileType { progid: "AetherRS.MediaPlayer.Video", icon: SIID_VIDEOFILES, exts: crate::media::VIDEO },
    ],
};

pub const NOTEPAD: App = App {
    key: "notepad",
    exe: "aethernotepad.exe",
    name: "AetherRS Notepad",
    desc: "Edit text, logs, configuration, and code files with tabs.",
    types: &[FileType {
        progid: "AetherRS.Notepad.Text",
        icon: SIID_DOCASSOC,
        exts: &[
            "txt", "log", "ini", "cfg", "conf", "md", "markdown", "json", "toml", "yaml", "yml", "xml", "csv", "tsv",
            "bat", "cmd", "ps1", "reg", "inf", "nfo",
        ],
    }],
};

pub const TASKMGR: App = App {
    key: "taskmgr",
    exe: "aethertaskmgr.exe",
    name: "AetherRS Task Manager",
    desc: "Monitor processes, performance, startup apps, users, details, and services.",
    types: &[],
};

pub const CLEANUP: App = App {
    key: "cleanup",
    exe: "aethercleanup.exe",
    name: "AetherRS Disk Cleanup",
    desc: "Scan and clean temporary files, caches, Recycle Bin, and inspect storage usage.",
    types: &[],
};

pub const CALC: App = App {
    key: "calc",
    exe: "aethercalc.exe",
    name: "AetherRS Calculator",
    desc: "Standard, Scientific, Programmer calculator, and unit converter.",
    types: &[],
};

pub const CLOCK: App = App {
    key: "clock",
    exe: "aetherclock.exe",
    name: "AetherRS Clock",
    desc: "Focus sessions, timers, alarms, stopwatch, and world clock.",
    types: &[],
};

pub const SNIP: App = App {
    key: "snip",
    exe: "aethersnip.exe",
    name: "AetherRS Snipping Tool",
    desc: "Capture screenshots and annotate images with pen, highlighter, shapes, and arrows.",
    types: &[],
};

pub const PAINT: App = App {
    key: "paint",
    exe: "aetherpaint.exe",
    name: "AetherRS Paint",
    desc: "Draw and edit raster images with brush, fill, shapes, rotate, flip, and PNG export.",
    types: &[],
};

pub const VOLMIXER: App = App {
    key: "volmixer",
    exe: "aethervolmixer.exe",
    name: "AetherRS Volume Mixer",
    desc: "Control master output volume and per-application audio levels.",
    types: &[],
};

pub const COPY_DLG: App = App {
    key: "copy",
    exe: "aethercopy.exe",
    name: "AetherRS File Transfer",
    desc: "Copy and move progress dialog with live throughput graph, pause, and cancel.",
    types: &[],
};

pub const ADMIN: App = App {
    key: "admin",
    exe: "aetheradmin.exe",
    name: "AetherRS System Tools",
    desc: "Services, Event Viewer, Registry Editor, Device Manager, and Disk Management.",
    types: &[],
};

pub const SEARCH: App = App {
    key: "search",
    exe: "aethersearch.exe",
    name: "AetherRS Fast File Search",
    desc: "Instant indexed file search across folders and drives.",
    types: &[],
};

pub const CAMERA: App = App {
    key: "camera",
    exe: "aethercam.exe",
    name: "AetherRS Camera",
    desc: "Live webcam preview and photo capture via Media Foundation.",
    types: &[],
};

/// File-handling apps registered in HKCU (Open with + Default apps).
pub const APPS: &[&App] = &[&PHOTOS, &MEDIA, &NOTEPAD];

/// All AetherRS replacement apps (including utility apps without file associations).
pub const ALL_APPS: &[&App] = &[
    &PHOTOS, &MEDIA, &NOTEPAD, &TASKMGR, &CLEANUP, &CALC, &CLOCK, &SNIP, &PAINT, &VOLMIXER, &COPY_DLG, &ADMIN,
    &SEARCH, &CAMERA,
];

const CLASSES: &str = r"Software\Classes";
const REGISTERED: &str = r"Software\RegisteredApplications";
const STAMP: &str = "AppsRegistered";

pub fn exe_path(app: &App) -> PathBuf {
    crate::aether_settings::model::install_dir().join(app.exe)
}

/// Switched on in AetherRS Settings and installed.
pub fn enabled(app: &App) -> bool {
    let st = crate::aether_settings::model::Store::new();
    let on = st.get("apps", app.key).map(|v| v.trim().parse::<i32>().map(|n| n != 0).unwrap_or(true)).unwrap_or(true);
    on && exe_path(app).is_file()
}

/// Whether an AetherRS app is set to replace the built-in Windows counterpart (`true`, default for max RAM savings)
/// rather than running side-by-side (`false`, leaving built-in Windows triggers untouched).
pub fn is_replace_mode(app: &App) -> bool {
    let st = crate::aether_settings::model::Store::new();
    let k = format!("{}_mode", app.key);
    !st.get("apps", &k).is_some_and(|v| v.trim().eq_ignore_ascii_case("sidebyside"))
}

/// Switched on AND configured to replace the built-in Windows app (`AetherRS only`).
pub fn replaces_windows(app: &App) -> bool {
    enabled(app) && is_replace_mode(app)
}

fn ext_of(path: &str) -> String {
    std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// The app that should open `path` (a file AetherRS is about to open), if one is switched on in replace mode.
pub fn handler_for(path: &str) -> Option<&'static App> {
    let e = ext_of(path);
    if e.is_empty() {
        return None;
    }
    APPS.iter().copied().find(|a| a.exts().any(|(_, x)| x == e)).filter(|a| replaces_windows(a))
}

/// Open `target` in the AetherRS app for its type. Returns false when no AetherRS app handles it.
pub fn open_file(target: &str) -> bool {
    let t = target.trim().trim_matches('"');
    if t.contains("://") || !std::path::Path::new(t).is_file() {
        return false;
    }
    let Some(app) = handler_for(t) else { return false };
    std::process::Command::new(exe_path(app)).arg(t).spawn().is_ok()
}

/// Launch AetherRS Task Manager when `[apps] taskmgr` replaces Windows Task Manager, falling back to `taskmgr.exe`.
pub fn launch_taskmgr(page: Option<&str>) {
    if replaces_windows(&TASKMGR) {
        let mut cmd = std::process::Command::new(exe_path(&TASKMGR));
        if let Some(p) = page {
            cmd.arg(format!("--page={p}"));
        }
        if cmd.spawn().is_ok() {
            return;
        }
    }
    let mut cmd = std::process::Command::new("taskmgr.exe");
    if page == Some("startup") {
        cmd.args(["/0", "/startup"]);
    }
    let _ = cmd.spawn();
}

/// Intercept built-in Windows app launches (Start, search, Run, Win+X, notch, widgets, ms-settings:)
/// and route them to the corresponding switched-on AetherRS replacement app (when in `AetherRS only` mode).
pub fn open_builtin(target: &str, args: Option<&str>) -> bool {
    let t = target.trim().trim_matches('"');
    let low = t.to_ascii_lowercase();
    let leaf = std::path::Path::new(&low)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(low.as_str());

    // Task Manager
    if (leaf == "taskmgr.exe" || leaf == "taskmgr" || low.contains("microsoft.windows.taskmanager"))
        && replaces_windows(&TASKMGR)
    {
        let mut cmd = std::process::Command::new(exe_path(&TASKMGR));
        if let Some(a) = args {
            let al = a.to_ascii_lowercase();
            if al.contains("startup") {
                cmd.arg("--page=startup");
            } else if al.contains("perf") {
                cmd.arg("--page=perf");
            } else if al.contains("service") {
                cmd.arg("--page=services");
            }
        }
        return cmd.spawn().is_ok();
    }

    // Disk Cleanup + Storage
    if (leaf == "cleanmgr.exe"
        || leaf == "cleanmgr"
        || low.starts_with("ms-settings:storagesense")
        || low.starts_with("ms-settings:storagepolicies")
        || low.starts_with("ms-settings:storagerecommendations"))
        && replaces_windows(&CLEANUP)
    {
        let mut cmd = std::process::Command::new(exe_path(&CLEANUP));
        if low.starts_with("ms-settings:storage") {
            cmd.arg("--tab=storage");
        } else if let Some(a) = args {
            if !a.trim().is_empty() {
                cmd.arg(a.trim());
            }
        }
        return cmd.spawn().is_ok();
    }

    // Notepad
    if (leaf == "notepad.exe" || leaf == "notepad" || low.contains("microsoft.windowsnotepad"))
        && replaces_windows(&NOTEPAD)
    {
        let mut cmd = std::process::Command::new(exe_path(&NOTEPAD));
        if let Some(a) = args {
            let a = a.trim().trim_matches('"');
            if !a.is_empty() {
                cmd.arg(a);
            }
        }
        return cmd.spawn().is_ok();
    }

    // Calculator
    if (leaf == "calc.exe"
        || leaf == "calc"
        || low.starts_with("calculator:")
        || low.contains("microsoft.windowscalculator"))
        && replaces_windows(&CALC)
    {
        return std::process::Command::new(exe_path(&CALC)).spawn().is_ok();
    }

    // Clock / Alarms
    if (low.starts_with("ms-clock:") || low.contains("microsoft.windowsalarms")) && replaces_windows(&CLOCK) {
        return std::process::Command::new(exe_path(&CLOCK)).spawn().is_ok();
    }

    // Snipping Tool
    if (leaf == "snippingtool.exe"
        || leaf == "snippingtool"
        || low.starts_with("ms-screenclip:")
        || low.contains("microsoft.screensketch"))
        && replaces_windows(&SNIP)
    {
        return std::process::Command::new(exe_path(&SNIP)).spawn().is_ok();
    }

    // Paint
    if (leaf == "mspaint.exe" || leaf == "mspaint" || low.contains("microsoft.paint")) && replaces_windows(&PAINT) {
        let mut cmd = std::process::Command::new(exe_path(&PAINT));
        if let Some(a) = args {
            let a = a.trim().trim_matches('"');
            if !a.is_empty() {
                cmd.arg(a);
            }
        }
        return cmd.spawn().is_ok();
    }

    // Volume Mixer
    if (leaf == "sndvol.exe" || leaf == "sndvol" || low.starts_with("ms-settings:apps-volume")) && replaces_windows(&VOLMIXER) {
        return std::process::Command::new(exe_path(&VOLMIXER)).spawn().is_ok();
    }

    // System / MMC tools
    if replaces_windows(&ADMIN) {
        let page = match leaf {
            "services.msc" => Some("services"),
            "eventvwr.msc" | "eventvwr.exe" => Some("events"),
            "regedit.exe" | "regedit" => Some("regedit"),
            "devmgmt.msc" => Some("devmgmt"),
            "diskmgmt.msc" => Some("diskmgmt"),
            "compmgmt.msc" => Some("services"),
            _ => None,
        };
        if let Some(p) = page {
            return std::process::Command::new(exe_path(&ADMIN))
                .arg(format!("--page={p}"))
                .spawn()
                .is_ok();
        }
    }

    // Camera
    if (low.starts_with("microsoft.windows.camera:") || low.contains("microsoft.windowscamera")) && replaces_windows(&CAMERA) {
        return std::process::Command::new(exe_path(&CAMERA)).spawn().is_ok();
    }

    // Direct AetherRS binary launches (e.g., from Start Search catalog)
    if leaf == "aethersettings.exe" {
        let p = crate::aether_settings::model::install_dir().join("aethersettings.exe");
        if p.is_file() {
            return std::process::Command::new(p).spawn().is_ok();
        }
    }
    if leaf == "aethersearch.exe" && enabled(&SEARCH) {
        return std::process::Command::new(exe_path(&SEARCH)).spawn().is_ok();
    }
    if leaf == "aetherphotos.exe" && enabled(&PHOTOS) {
        return std::process::Command::new(exe_path(&PHOTOS)).spawn().is_ok();
    }
    if leaf == "aethermedia.exe" && enabled(&MEDIA) {
        return std::process::Command::new(exe_path(&MEDIA)).spawn().is_ok();
    }

    false
}

fn delete_tree(sub: &str) {
    // SAFETY: NUL-terminated key path under HKCU.
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(HSTRING::from(sub).as_ptr()));
    }
}

fn icon_location(id: SHSTOCKICONID) -> String {
    let mut si = SHSTOCKICONINFO { cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
    // SAFETY: local struct with cbSize set.
    if unsafe { SHGetStockIconInfo(id, SHGSI_ICONLOCATION, &mut si) }.is_ok() {
        let n = si.szPath.iter().position(|&c| c == 0).unwrap_or(si.szPath.len());
        let p = String::from_utf16_lossy(&si.szPath[..n]);
        if !p.is_empty() {
            return format!("{p},{}", si.iIcon);
        }
    }
    r"%SystemRoot%\System32\imageres.dll,-72".into()
}

fn capabilities_key(app: &App) -> String {
    format!(r"Software\AetherRS\{}\Capabilities", app.name.trim_start_matches("AetherRS ").replace(' ', ""))
}

fn register(app: &App) {
    let exe = exe_path(app).to_string_lossy().into_owned();
    let cmd = format!("\"{exe}\" \"%1\"");
    let set = crate::reg::set_string;
    for t in app.types {
        let pid = format!(r"{CLASSES}\{}", t.progid);
        // No type name: Explorer keeps showing "MP3 File", "JPG File", and so on.
        set(&pid, "", "");
        set(&format!(r"{pid}\DefaultIcon"), "", &icon_location(t.icon));
        set(&format!(r"{pid}\shell\open"), "FriendlyAppName", app.name);
        set(&format!(r"{pid}\shell\open\command"), "", &cmd);
    }
    let appkey = format!(r"{CLASSES}\Applications\{}", app.exe);
    set(&appkey, "FriendlyAppName", app.name);
    set(&format!(r"{appkey}\shell\open\command"), "", &cmd);
    let caps = capabilities_key(app);
    set(&caps, "ApplicationName", app.name);
    set(&caps, "ApplicationDescription", app.desc);
    for (t, e) in app.exts() {
        set(&format!(r"{CLASSES}\.{e}\OpenWithProgids"), t.progid, "");
        set(&format!(r"{appkey}\SupportedTypes"), &format!(".{e}"), "");
        set(&format!(r"{caps}\FileAssociations"), &format!(".{e}"), t.progid);
    }
    set(REGISTERED, app.name, &caps);
}

fn unregister(app: &App) {
    for t in app.types {
        delete_tree(&format!(r"{CLASSES}\{}", t.progid));
    }
    delete_tree(&format!(r"{CLASSES}\Applications\{}", app.exe));
    for (t, e) in app.exts() {
        crate::reg::delete_value(&format!(r"{CLASSES}\.{e}\OpenWithProgids"), t.progid);
    }
    let caps = capabilities_key(app);
    delete_tree(caps.trim_end_matches(r"\Capabilities"));
    crate::reg::delete_value(REGISTERED, app.name);
}

/// Make the registry match the settings (register switched-on apps, remove the others). Cheap when nothing
/// changed: the state is stamped in `HKCU\Software\AetherRS\AppsRegistered`.
pub fn sync() {
    let dir = crate::aether_settings::model::install_dir();
    let state: Vec<String> = APPS.iter().map(|a| format!("{}={}", a.key, enabled(a) as u8)).collect();
    let stamp = format!("3|{}|{}", dir.display(), state.join(","));
    if crate::reg::get_string(crate::reg::OUR_KEY, STAMP).as_deref() == Some(stamp.as_str()) {
        return;
    }
    for a in APPS {
        if enabled(a) {
            register(a);
        } else {
            unregister(a);
        }
    }
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, STAMP, &stamp);
    // SAFETY: no item arguments for SHCNE_ASSOCCHANGED.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Settings > Default apps, opened on the AetherRS app's page.
pub fn default_apps_uri(app: &App) -> String {
    format!("ms-settings:defaultapps?registeredAppUser={}", app.name.replace(' ', "%20"))
}
