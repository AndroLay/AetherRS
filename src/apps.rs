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
    SIID_AUDIOFILES, SIID_IMAGEFILES, SIID_VIDEOFILES,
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

pub const APPS: &[&App] = &[&PHOTOS, &MEDIA];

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

fn ext_of(path: &str) -> String {
    std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// The app that should open `path` (a file AetherRS is about to open), if one is switched on.
pub fn handler_for(path: &str) -> Option<&'static App> {
    let e = ext_of(path);
    if e.is_empty() {
        return None;
    }
    APPS.iter().copied().find(|a| a.exts().any(|(_, x)| x == e)).filter(|a| enabled(a))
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
/// changed: the state is stamped in `HKCU\Software\Win12Shell\AppsRegistered`.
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
