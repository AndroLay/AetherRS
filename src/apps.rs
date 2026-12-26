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

/// Files Windows runs or installs. An app that registers for one of them makes Windows ask which program to use instead of
/// running it. Notepad did that up to version 0.5; `sync` takes those entries away.
pub const WINDOWS_RUNS: [&str; 16] =
    ["exe", "com", "bat", "cmd", "reg", "inf", "msi", "msp", "ps1", "vbs", "vbe", "js", "jse", "wsf", "scr", "lnk"];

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
            "nfo",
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

pub const RECORDER: App = App {
    key: "recorder",
    exe: "aetherrecorder.exe",
    name: "AetherRS Sound Recorder",
    desc: "Record the microphone and play the recordings.",
    types: &[],
};

/// File-handling apps registered in HKCU (Open with + Default apps).
pub const APPS: &[&App] = &[&PHOTOS, &MEDIA, &NOTEPAD];

/// All AetherRS replacement apps (including utility apps without file associations).
pub const ALL_APPS: &[&App] = &[
    &PHOTOS, &MEDIA, &NOTEPAD, &TASKMGR, &CLEANUP, &CALC, &CLOCK, &SNIP, &VOLMIXER, &COPY_DLG, &ADMIN,
    &SEARCH, &CAMERA, &RECORDER,
];

const CLASSES: &str = r"Software\Classes";
const REGISTERED: &str = r"Software\RegisteredApplications";
const APP_PATHS: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths";
const STAMP: &str = "AppsRegistered";

/// Apps exposed in Windows Start Menu (`Start Menu\Programs\AetherRS\Apps\`) in `Apps only` mode
/// and registered under per-user `HKCU\...\App Paths`.
const LAUNCHABLE_APPS: &[(&str, &str, &str, Option<&str>)] = &[
    // (exe, shortcut_name, description, [apps] key or None for files/tools)
    ("aetherfiles.exe", "AetherRS File Explorer", "Browse files with tabs, tags, and fast search.", None),
    ("aethernotepad.exe", "AetherRS Notepad", "Edit text, logs, configuration, and code files with tabs.", Some("notepad")),
    ("aethercalc.exe", "AetherRS Calculator", "Standard, Scientific, Programmer calculator, and unit converter.", Some("calc")),
    ("aetherclock.exe", "AetherRS Clock", "Focus sessions, timers, alarms, stopwatch, and world clock.", Some("clock")),
    ("aetherphotos.exe", "AetherRS Photos", "View and crop pictures in a folder.", Some("photos")),
    ("aethermedia.exe", "AetherRS Media Player", "Play music and videos with queue, shuffle, and repeat.", Some("media")),
    ("aethercam.exe", "AetherRS Camera", "Live webcam preview, photo, and video capture.", Some("camera")),
    ("aetherrecorder.exe", "AetherRS Sound Recorder", "Record and play voice notes.", Some("recorder")),
    ("aethersnip.exe", "AetherRS Snipping Tool", "Capture and annotate screenshots.", Some("snip")),
    ("aethervolmixer.exe", "AetherRS Volume Mixer", "Control master and per-app audio levels.", Some("volmixer")),
    ("aethertaskmgr.exe", "AetherRS Task Manager", "Monitor processes, performance, startup apps, and services.", Some("taskmgr")),
    ("aethercleanup.exe", "AetherRS Disk Cleanup", "Clean temporary files, caches, and inspect storage usage.", Some("cleanup")),
    ("aetheradmin.exe", "AetherRS System Tools", "Services, Event Viewer, Registry Editor, Devices, and Disks.", Some("admin")),
    ("aethersearch.exe", "AetherRS Fast File Search", "Instant indexed file search across folders and drives.", Some("search")),
    ("aethertools.exe", "AetherRS Daily Tools", "PDF tools, scanning, backup, and QR codes.", Some("tools")),
];

pub fn exe_path(app: &App) -> PathBuf {
    crate::aether_settings::model::install_dir().join(app.exe)
}

/// Open a text file in AetherRS Notepad. False when it isn't there.
pub fn edit_text(path: &str) -> bool {
    let exe = exe_path(&NOTEPAD);
    exe.is_file() && std::process::Command::new(exe).arg(path).spawn().is_ok()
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

/// `C:\...` or `\\server\...`: something on a disk, as opposed to a URI, a shell folder or a bare command.
pub fn is_disk_path(target: &str) -> bool {
    let b = target.as_bytes();
    target.starts_with(r"\\") || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/'))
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

/// Resolve a `.lnk` shortcut's target executable path via `IShellLinkW` + `IPersistFile`.
fn resolve_lnk_target(path: &str) -> Option<String> {
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    let p = std::path::Path::new(path);
    if !p.is_file() {
        return None;
    }
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = link.cast().ok()?;
        let w = crate::wide::to_wide_z(path);
        pf.Load(PCWSTR(w.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 520];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        if n > 0 {
            Some(String::from_utf16_lossy(&buf[..n]))
        } else {
            None
        }
    }
}

/// Whether `[files] own` is enabled (defaults to true).
pub fn files_own() -> bool {
    let st = crate::aether_settings::model::Store::new();
    st.get("files", "own")
        .map(|v| v.trim().parse::<i32>().map(|n| n != 0).unwrap_or(true))
        .unwrap_or(true)
}

/// Whether `[files]` is configured in `AetherRS only` (`replace`) mode rather than `sidebyside`.
pub fn files_replace_mode() -> bool {
    let st = crate::aether_settings::model::Store::new();
    let own = st
        .get("files", "own")
        .map(|v| v.trim().parse::<i32>().map(|n| n != 0).unwrap_or(true))
        .unwrap_or(true);
    let side = st.get("files", "mode").is_some_and(|v| v.trim().eq_ignore_ascii_case("sidebyside"));
    own && !side
}

/// Whether `[files]` is enabled in `Side-by-side` mode.
pub fn files_side_by_side() -> bool {
    let st = crate::aether_settings::model::Store::new();
    let own = st
        .get("files", "own")
        .map(|v| v.trim().parse::<i32>().map(|n| n != 0).unwrap_or(true))
        .unwrap_or(true);
    let side = st.get("files", "mode").is_some_and(|v| v.trim().eq_ignore_ascii_case("sidebyside"));
    own && side
}

/// Look up an AetherRS app descriptor by its executable leaf name (e.g. `"aethertaskmgr.exe"`).
pub fn app_by_exe(exe: &str) -> Option<&'static App> {
    ALL_APPS.iter().copied().find(|a| a.exe.eq_ignore_ascii_case(exe))
}

/// Whether an explicit `"AetherRS <App>"` Start Search entry should be shown:
/// - `Side-by-side` (`enabled && !is_replace_mode`): `true` (user sees both Windows app & AetherRS app)
/// - `AetherRS only` (`replaces_windows`): `false` (no duplicate; the standard name already opens AetherRS)
/// - `Off` (`!enabled`): `false`
pub fn show_side_by_side_entry(exe: &str) -> bool {
    if exe.eq_ignore_ascii_case("aetherfiles.exe") {
        return files_side_by_side();
    }
    let Some(app) = app_by_exe(exe) else { return true };
    enabled(app) && !is_replace_mode(app)
}

/// Start a program. In the taskbar this happens on a thread of its own: Windows can take a second or more for it (a
/// virus scan of a new file, a sleeping disk), and the taskbar must not wait. Other programs may end right after, so
/// there it is done at once.
fn start(cmd: &mut std::process::Command) -> bool {
    if crate::shell::state::MSG.get().0.is_null() {
        return cmd.spawn().is_ok();
    }
    let mut own = std::process::Command::new(cmd.get_program());
    own.args(cmd.get_args());
    std::thread::Builder::new()
        .name("launch".into())
        .spawn(move || {
            if let Err(e) = own.spawn() {
                crate::log::log(&format!("{:?} could not be started: {e}", own.get_program()));
            }
        })
        .is_ok()
}

enum BuiltinTarget {
    App(&'static App),
    Admin(&'static str),
    Explorer,
}

fn leaf_lower(s: &str) -> &str {
    std::path::Path::new(s).file_name().and_then(|n| n.to_str()).unwrap_or(s)
}

/// Match a Windows built-in app target, executable hint, or display name to its AetherRS replacement category.
fn match_builtin_target(
    target_low: &str,
    exe_low: &str,
    resolved_low: Option<&str>,
    name_low: &str,
    has_args: bool,
) -> Option<BuiltinTarget> {
    let t_leaf = leaf_lower(target_low);
    let e_leaf = leaf_lower(exe_low);
    let r_leaf = resolved_low.map(leaf_lower).unwrap_or("");
    let is_leaf = |cand: &str| t_leaf == cand || e_leaf == cand || r_leaf == cand;
    let contains = |pat: &str| target_low.contains(pat) || exe_low.contains(pat);

    if is_leaf("taskmgr.exe")
        || is_leaf("taskmgr")
        || is_leaf("task manager.lnk")
        || contains("microsoft.windows.taskmanager")
        || contains("923dd477-5846-686b-a659-0fccd73851a8")
        || name_low == "task manager"
    {
        return Some(BuiltinTarget::App(&TASKMGR));
    }

    if is_leaf("cleanmgr.exe")
        || is_leaf("cleanmgr")
        || is_leaf("disk cleanup.lnk")
        || target_low.starts_with("ms-settings:storagesense")
        || target_low.starts_with("ms-settings:storagepolicies")
        || target_low.starts_with("ms-settings:storagerecommendations")
        || matches!(name_low, "disk cleanup" | "disk clean-up" | "disk cleanup & storage")
    {
        return Some(BuiltinTarget::App(&CLEANUP));
    }

    if is_leaf("notepad.exe")
        || is_leaf("notepad")
        || is_leaf("notepad.lnk")
        || contains("microsoft.windowsnotepad")
        || name_low == "notepad"
    {
        return Some(BuiltinTarget::App(&NOTEPAD));
    }

    if is_leaf("calc.exe")
        || is_leaf("calc")
        || is_leaf("calculator.lnk")
        || target_low.starts_with("calculator:")
        || contains("microsoft.windowscalculator")
        || name_low == "calculator"
    {
        return Some(BuiltinTarget::App(&CALC));
    }

    if is_leaf("clock.lnk")
        || target_low.starts_with("ms-clock:")
        || contains("microsoft.windowsalarms")
        || matches!(name_low, "clock" | "alarms & clock")
    {
        return Some(BuiltinTarget::App(&CLOCK));
    }

    if is_leaf("snippingtool.exe")
        || is_leaf("snippingtool")
        || is_leaf("snipping tool.lnk")
        || target_low.starts_with("ms-screenclip:")
        || contains("microsoft.screensketch")
        || matches!(name_low, "snipping tool" | "snip & sketch")
    {
        return Some(BuiltinTarget::App(&SNIP));
    }

    if is_leaf("photos.lnk")
        || target_low.starts_with("ms-photos:")
        || contains("microsoft.windows.photos")
        || contains("microsoft.onedrive.photos")
        || name_low == "photos"
    {
        return Some(BuiltinTarget::App(&PHOTOS));
    }

    if is_leaf("wmplayer.exe")
        || is_leaf("media player.lnk")
        || is_leaf("windows media player.lnk")
        || target_low.starts_with("mswindowsvideo:")
        || target_low.starts_with("mswindowsmusic:")
        || contains("microsoft.zunevideo")
        || contains("microsoft.zunemusic")
        || contains("microsoft.windowsmediaplayer")
        || contains("microsoft.windows.mediaplayer")
        || matches!(
            name_low,
            "media player" | "windows media player" | "windows media player legacy" | "movies & tv" | "groove music"
        )
    {
        return Some(BuiltinTarget::App(&MEDIA));
    }

    if is_leaf("sndvol.exe")
        || is_leaf("sndvol")
        || is_leaf("volume mixer.lnk")
        || target_low.starts_with("ms-settings:apps-volume")
        || name_low == "volume mixer"
    {
        return Some(BuiltinTarget::App(&VOLMIXER));
    }

    if is_leaf("services.msc") || is_leaf("services.lnk") || name_low == "services" {
        return Some(BuiltinTarget::Admin("services"));
    }
    if is_leaf("eventvwr.msc")
        || is_leaf("eventvwr.exe")
        || is_leaf("event viewer.lnk")
        || contains("bb044bfd-25b7-2f")
        || name_low == "event viewer"
    {
        return Some(BuiltinTarget::Admin("events"));
    }
    if is_leaf("regedit.exe") || is_leaf("regedit") || is_leaf("registry editor.lnk") || name_low == "registry editor" {
        return Some(BuiltinTarget::Admin("regedit"));
    }
    // Device Manager and Disk Management stay Windows' own: ours only show lists.
    if is_leaf("compmgmt.msc")
        || is_leaf("computer management.lnk")
        || contains("8abd94fb-e7d6-84a6-a997-c918edde0ae5")
        || name_low == "computer management"
    {
        return Some(BuiltinTarget::Admin("services"));
    }

    if is_leaf("camera.lnk")
        || target_low.starts_with("microsoft.windows.camera:")
        || contains("microsoft.windowscamera")
        || name_low == "camera"
    {
        return Some(BuiltinTarget::App(&CAMERA));
    }

    if is_leaf("sound recorder.lnk")
        || is_leaf("soundrecorder.exe")
        || contains("microsoft.windowssoundrecorder")
        || target_low.starts_with("ms-callrecording:")
        || matches!(name_low, "sound recorder" | "voice recorder")
    {
        return Some(BuiltinTarget::App(&RECORDER));
    }

    if is_leaf("file explorer.lnk")
        || contains("microsoft.windows.explorer")
        || name_low == "file explorer"
        || ((is_leaf("explorer.exe") || is_leaf("explorer")) && !has_args)
    {
        return Some(BuiltinTarget::Explorer);
    }

    None
}

/// Returns the AetherRS executable whose icon should represent a Search/Start/Dock entry:
/// - Explicit `aether*.exe` entries (e.g. `aethersettings.exe`, `aethersearch.exe`, `aetherfiles.exe`, or Side-by-side entries)
///   always resolve to their own exe when enabled and present.
/// - Built-in Windows apps (and File Explorer) resolve to the replacement AetherRS exe ONLY when configured in
///   `AetherRS only` (`replace`) mode; in `Side-by-side` or `Off` mode, returns `None` so Windows keeps its icon.
pub fn icon_exe_for_entry(target: &str, exe_hint: &str, name_hint: Option<&str>) -> Option<PathBuf> {
    let t = target.trim().trim_matches('"');
    let target_low = t.to_ascii_lowercase();
    let exe_low = exe_hint.trim().trim_matches('"').to_ascii_lowercase();
    let name_low = name_hint.map(|s| s.trim().to_ascii_lowercase()).unwrap_or_default();

    for leaf in [leaf_lower(&target_low), leaf_lower(&exe_low)] {
        if leaf == "aethersettings.exe" {
            let p = crate::aether_settings::model::install_dir().join("aethersettings.exe");
            if p.is_file() {
                return Some(p);
            }
        } else if leaf == "aetherfiles.exe" {
            if files_own() {
                let p = crate::aether_settings::model::install_dir().join("aetherfiles.exe");
                if p.is_file() {
                    return Some(p);
                }
            }
        } else if let Some(app) = app_by_exe(leaf) {
            if enabled(app) {
                let p = exe_path(app);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }

    let resolved_low = if target_low.ends_with(".lnk") && exe_low.is_empty() {
        resolve_lnk_target(t).map(|s| s.to_ascii_lowercase())
    } else {
        None
    };

    let matched = match_builtin_target(&target_low, &exe_low, resolved_low.as_deref(), &name_low, false)?;
    let p = match matched {
        BuiltinTarget::App(app) if replaces_windows(app) => exe_path(app),
        BuiltinTarget::Admin(_) if replaces_windows(&ADMIN) => exe_path(&ADMIN),
        BuiltinTarget::Explorer if files_replace_mode() => {
            crate::aether_settings::model::install_dir().join("aetherfiles.exe")
        }
        _ => return None,
    };
    if p.is_file() { Some(p) } else { None }
}

/// Standalone AetherRS Control Panel window (independent of File Explorer). `false` = switched off or missing.
pub fn open_control_panel() -> bool {
    let exe = exe_path(&ADMIN);
    replaces_windows(&ADMIN)
        && exe.is_file()
        && start(std::process::Command::new(exe).args(["--page=control", "--standalone"]))
}

/// Intercept built-in Windows app launches (Start, search, Run, Win+X, notch, widgets, `.lnk`, `ms-settings:`)
/// and route them to the corresponding switched-on AetherRS replacement app (when in `AetherRS only` mode).
/// Direct `aether*.exe` launches work whenever that app is enabled (including `Side-by-side` mode).
pub fn open_builtin(target: &str, args: Option<&str>) -> bool {
    let t = target.trim().trim_matches('"');
    let low = t.to_ascii_lowercase();
    let leaf = leaf_lower(&low);

    // Direct AetherRS binary launches (from Start Search Side-by-side entries, Settings, dock, etc.)
    if leaf == "aethersettings.exe" {
        let p = crate::aether_settings::model::install_dir().join("aethersettings.exe");
        if p.is_file() {
            return start(&mut std::process::Command::new(p));
        }
    }
    if leaf == "aetherfiles.exe" {
        if files_own() {
            let p = crate::aether_settings::model::install_dir().join("aetherfiles.exe");
            if p.is_file() {
                let mut cmd = std::process::Command::new(p);
                if let Some(a) = args {
                    let a = a.trim().trim_matches('"');
                    if !a.is_empty() {
                        cmd.arg(a);
                    }
                }
                return start(&mut cmd);
            }
        }
        return false;
    }
    if let Some(app) = app_by_exe(leaf) {
        if enabled(app) {
            let mut cmd = std::process::Command::new(exe_path(app));
            if let Some(a) = args {
                let a = a.trim().trim_matches('"');
                if !a.is_empty() {
                    cmd.arg(a);
                }
            }
            return start(&mut cmd);
        }
        return false;
    }

    // If launching a Start Menu / Desktop `.lnk` shortcut, resolve its target `.exe`/`.msc` and check that too!
    let resolved_low = if low.ends_with(".lnk") {
        resolve_lnk_target(t).map(|s| s.to_ascii_lowercase())
    } else {
        None
    };
    let has_args = args.is_some_and(|a| !a.trim().is_empty());
    let Some(matched) = match_builtin_target(&low, "", resolved_low.as_deref(), "", has_args) else {
        return false;
    };

    match matched {
        BuiltinTarget::App(app) if replaces_windows(app) => {
            let mut cmd = std::process::Command::new(exe_path(app));
            if app.key == TASKMGR.key {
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
            } else if app.key == CLEANUP.key {
                if low.starts_with("ms-settings:storage") {
                    cmd.arg("--tab=storage");
                } else if let Some(a) = args {
                    if !a.trim().is_empty() {
                        cmd.arg(a.trim());
                    }
                }
            } else if app.key == NOTEPAD.key {
                if let Some(a) = args {
                    let a = a.trim().trim_matches('"');
                    if !a.is_empty() {
                        cmd.arg(a);
                    }
                }
            }
            start(&mut cmd)
        }
        BuiltinTarget::Admin(page) if replaces_windows(&ADMIN) => start(std::process::Command::new(exe_path(&ADMIN))
            .arg(format!("--page={page}"))),
        BuiltinTarget::Explorer if files_replace_mode() => {
            let p = crate::aether_settings::model::install_dir().join("aetherfiles.exe");
            if p.is_file() {
                start(&mut std::process::Command::new(p))
            } else {
                false
            }
        }
        _ => false,
    }
}

/// Intercept a Windows Start Menu (`shell:AppsFolder`) launch by its display name when Windows
/// registers built-in apps under opaque `Microsoft.AutoGenerated.{GUID}` AUMIDs (e.g. Task Manager, Event Viewer).
/// Respects each app's `replaces_windows` (`AetherRS only` vs `Side-by-side` / `Off`) setting.
pub fn open_builtin_by_name(display_name: &str) -> bool {
    let name_low = display_name.trim().to_ascii_lowercase();
    let Some(matched) = match_builtin_target("", "", None, &name_low, false) else {
        return false;
    };
    match matched {
        BuiltinTarget::App(app) if replaces_windows(app) => {
            start(&mut std::process::Command::new(exe_path(app)))
        }
        BuiltinTarget::Admin(page) if replaces_windows(&ADMIN) => start(std::process::Command::new(exe_path(&ADMIN))
            .arg(format!("--page={page}"))),
        BuiltinTarget::Explorer if files_replace_mode() => {
            let p = crate::aether_settings::model::install_dir().join("aetherfiles.exe");
            if p.is_file() {
                start(&mut std::process::Command::new(p))
            } else {
                false
            }
        }
        _ => false,
    }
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

/// Command line Windows runs to open a file with the app.
fn open_command(app: &App) -> String {
    format!("\"{}\" \"%1\"", exe_path(app).display())
}

/// True when AetherRS is configured in `Apps only` mode (`[shell] shell_mode=appsonly`):
/// desktop, taskbar, and Start stay Windows, while enabled AetherRS apps stand in for Windows apps.
pub fn apps_only_mode() -> bool {
    crate::aether_settings::model::Store::new()
        .get("shell", "shell_mode")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("appsonly"))
}

/// Per-user HKCU URL protocol bindings managed safely for built-in replacement apps.
fn app_protocols(app: &App) -> &'static [&'static str] {
    match app.key {
        "calc" => &["calculator"],
        "clock" => &["ms-clock"],
        "snip" => &["ms-screenclip"],
        "photos" => &["ms-photos"],
        _ => &[],
    }
}

fn is_our_protocol_cmd(cmd: &str, app: &App) -> bool {
    cmd.to_ascii_lowercase().contains(&app.exe.to_ascii_lowercase())
}

fn register_protocols(app: &App) {
    let protos = app_protocols(app);
    if protos.is_empty() {
        return;
    }
    let cmd = format!("\"{}\"", exe_path(app).display());
    let set = crate::reg::set_string;
    for &proto in protos {
        let base = format!(r"{CLASSES}\{proto}");
        let cmd_key = format!(r"{base}\shell\open\command");
        let existing = crate::reg::get_string(&cmd_key, "");
        if existing.as_deref().is_some_and(|c| !c.is_empty() && !is_our_protocol_cmd(c, app)) {
            continue; // Leave another user-installed handler untouched.
        }
        set(&base, "", &format!("URL:{proto}"));
        set(&base, "URL Protocol", "");
        set(&cmd_key, "", &cmd);
        set(&cmd_key, "DelegateExecute", "");
    }
}

fn unregister_protocols(app: &App) {
    for &proto in app_protocols(app) {
        let base = format!(r"{CLASSES}\{proto}");
        let cmd_key = format!(r"{base}\shell\open\command");
        if crate::reg::get_string(&cmd_key, "").is_some_and(|c| is_our_protocol_cmd(&c, app)) {
            delete_tree(&base);
        }
    }
}

fn register(app: &App) {
    let cmd = open_command(app);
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
    if replaces_windows(app) {
        register_protocols(app);
    } else {
        unregister_protocols(app);
    }
}

/// Entries of older versions, see `WINDOWS_RUNS`.
fn leave_what_windows_runs(app: &App) {
    for e in WINDOWS_RUNS {
        for t in app.types {
            crate::reg::delete_value(&format!(r"{CLASSES}\.{e}\OpenWithProgids"), t.progid);
        }
        crate::reg::delete_value(&format!(r"{CLASSES}\Applications\{}\SupportedTypes", app.exe), &format!(".{e}"));
        crate::reg::delete_value(&format!(r"{}\FileAssociations", capabilities_key(app)), &format!(".{e}"));
    }
}

fn unregister(app: &App) {
    unregister_protocols(app);
    leave_what_windows_runs(app);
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

fn apps_start_menu_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|p| p.join(r"Microsoft\Windows\Start Menu\Programs\AetherRS\Apps"))
}

fn launchable_enabled(dir: &std::path::Path, exe: &str, key: Option<&str>) -> bool {
    if !dir.join(exe).is_file() {
        return false;
    }
    let st = crate::aether_settings::model::Store::new();
    match key {
        None => files_own(),
        Some(k) => st.get("apps", k).map(|v| v.trim().parse::<i32>().map(|n| n != 0).unwrap_or(true)).unwrap_or(true),
    }
}

fn sync_app_paths(dir: &std::path::Path) {
    let set = crate::reg::set_string;
    let dir_s = dir.to_string_lossy().into_owned();
    for &(exe, _, _, key) in LAUNCHABLE_APPS {
        let sub = format!(r"{APP_PATHS}\{exe}");
        if launchable_enabled(dir, exe, key) {
            let full = dir.join(exe).to_string_lossy().into_owned();
            set(&sub, "", &full);
            set(&sub, "Path", &dir_s);
        } else {
            delete_tree(&sub);
        }
    }
}

fn forget_app_paths() {
    for &(exe, _, _, _) in LAUNCHABLE_APPS {
        delete_tree(&format!(r"{APP_PATHS}\{exe}"));
    }
}

fn create_lnk(lnk: &std::path::Path, target: &std::path::Path, work_dir: &std::path::Path, desc: &str) {
    use windows::core::Interface;
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    let t_w = crate::wide::to_wide_z(&target.to_string_lossy());
    let d_w = crate::wide::to_wide_z(&work_dir.to_string_lossy());
    let desc_w = crate::wide::to_wide_z(desc);
    let lnk_w = crate::wide::to_wide_z(&lnk.to_string_lossy());
    unsafe {
        if let Ok(link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) {
            let _ = link.SetPath(PCWSTR(t_w.as_ptr()));
            let _ = link.SetWorkingDirectory(PCWSTR(d_w.as_ptr()));
            let _ = link.SetIconLocation(PCWSTR(t_w.as_ptr()), 0);
            let _ = link.SetDescription(PCWSTR(desc_w.as_ptr()));
            if let Ok(pf) = link.cast::<IPersistFile>() {
                let _ = pf.Save(PCWSTR(lnk_w.as_ptr()), true);
            }
        }
    }
}

fn notify_start_menu_dir(path: &std::path::Path) {
    use windows::Win32::UI::Shell::{SHCNE_UPDATEDIR, SHCNF_PATHW};
    let w = crate::wide::to_wide_z(&path.to_string_lossy());
    // SAFETY: NUL-terminated path for SHCNF_PATHW.
    unsafe { SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, Some(w.as_ptr() as _), None) };
}

/// In `Apps only` mode, Windows Start Menu is active, so populate `Start Menu\Programs\AetherRS\Apps\`
/// with shortcuts for every enabled & installed AetherRS app. Outside `Apps only` (or on uninstall),
/// remove that subfolder so AetherRS Start Menu stays clean with zero duplicates.
fn sync_apps_only_shortcuts(dir: &std::path::Path) {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

    let Some(menu_dir) = apps_start_menu_dir() else { return };
    if !apps_only_mode() {
        if menu_dir.is_dir() {
            let _ = std::fs::remove_dir_all(&menu_dir);
            if let Some(parent) = menu_dir.parent() {
                notify_start_menu_dir(parent);
            }
        }
        return;
    }

    let _ = std::fs::create_dir_all(&menu_dir);
    let init_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    for &(exe, name, desc, key) in LAUNCHABLE_APPS {
        let lnk = menu_dir.join(format!("{name}.lnk"));
        if launchable_enabled(dir, exe, key) {
            create_lnk(&lnk, &dir.join(exe), dir, desc);
        } else if lnk.is_file() {
            let _ = std::fs::remove_file(&lnk);
        }
    }
    if init_ok {
        unsafe { CoUninitialize() };
    }
    notify_start_menu_dir(&menu_dir);
}

fn remove_apps_only_shortcuts() {
    if let Some(menu_dir) = apps_start_menu_dir() {
        if menu_dir.is_dir() {
            let _ = std::fs::remove_dir_all(&menu_dir);
            if let Some(parent) = menu_dir.parent() {
                notify_start_menu_dir(parent);
            }
        }
    }
}

/// Every entry of every app goes: for the removal of AetherRS.
pub fn forget_all() {
    APPS.iter().for_each(|a| unregister(a));
    ALL_APPS.iter().for_each(|a| unregister_protocols(a));
    forget_app_paths();
    remove_apps_only_shortcuts();
}

/// Make the registry & Apps-only Start Menu shortcuts match the settings (register switched-on apps,
/// remove the others). Cheap when nothing changed: stamped in `HKCU\Software\AetherRS\AppsRegistered`.
pub fn sync() {
    let dir = crate::aether_settings::model::install_dir();
    let apps_only = apps_only_mode();
    let all_state: Vec<String> = ALL_APPS
        .iter()
        .map(|a| format!("{}={}{}", a.key, enabled(a) as u8, replaces_windows(a) as u8))
        .collect();
    let extra = format!(
        "ao={}|f={}{}|t={}",
        apps_only as u8,
        files_own() as u8,
        files_replace_mode() as u8,
        launchable_enabled(&dir, "aethertools.exe", Some("tools")) as u8
    );
    let stamp = format!("6|{}|{}|{}", dir.display(), extra, all_state.join(","));
    // The stamp alone isn't enough: another copy of AetherRS (an old folder) can overwrite the handlers later,
    // or Apps-only shortcuts may have been removed manually.
    let intact = APPS.iter().filter(|a| enabled(a)).all(|a| {
        let cmd = crate::reg::get_string(&format!(r"{CLASSES}\Applications\{}\shell\open\command", a.exe), "");
        cmd.is_some_and(|c| c.eq_ignore_ascii_case(&open_command(a)))
    }) && (!apps_only || apps_start_menu_dir().is_some_and(|d| d.is_dir()));
    if intact && crate::reg::get_string(crate::reg::OUR_KEY, STAMP).as_deref() == Some(stamp.as_str()) {
        return;
    }
    for a in APPS {
        leave_what_windows_runs(a);
        if enabled(a) {
            register(a);
        } else {
            unregister(a);
        }
    }
    // Sync protocol bindings (calculator:, ms-clock:, ms-screenclip:, ms-photos:) across ALL_APPS,
    // not just the 3 file-association apps.
    for a in ALL_APPS {
        if enabled(a) && replaces_windows(a) {
            register_protocols(a);
        } else {
            unregister_protocols(a);
        }
    }
    sync_app_paths(&dir);
    sync_apps_only_shortcuts(&dir);
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, STAMP, &stamp);
    // SAFETY: no item arguments for SHCNE_ASSOCCHANGED.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Settings > Default apps, opened on the AetherRS app's page.
pub fn default_apps_uri(app: &App) -> String {
    format!("ms-settings:defaultapps?registeredAppUser={}", app.name.replace(' ', "%20"))
}
