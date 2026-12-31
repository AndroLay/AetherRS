//! Theme packs: a look with its own icons and pointers, in one file that anybody can make and pass on.
//!
//! A pack is a ZIP file (`.aetherpack`) with `theme.txt`, the same lines as a plain theme, and if it likes a wallpaper, a
//! folder `icons` with PNG pictures, and a folder `cursors` with `.cur` or `.ani` files. **It is only data.** Nothing in
//! it is ever started; files of any other kind are left out, and pictures and pointers are checked before Windows gets to
//! see them. Names say what a file is for, and the names Linux themes use work as well.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

pub const EXTENSION: &str = "aetherpack";
/// The look inside a pack.
pub const LOOK_FILE: &str = "theme.txt";
/// Where the files of a pack are, below its folder.
const ICONS: &str = "icons";
const CURSORS: &str = "cursors";

const MOST_BYTES: u64 = 80 << 20;
const MOST_FILES: usize = 4000;
const MOST_ICON: usize = 2 << 20;
const MOST_CURSOR: usize = 4 << 20;
const MOST_WALLPAPER: usize = 20 << 20;

/// What a file in a pack is, by its place. Anything else is not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Look,
    Wallpaper,
    Icon,
    Cursor,
    /// Who made it and what one may do with it: kept, never shown to Windows.
    Notes,
}

/// Where a file of a pack goes: its kind and a name without any folder. None = left out.
fn place(name: &str) -> Option<(Sort, String)> {
    let low = name.replace('\\', "/").to_lowercase();
    let parts: Vec<&str> = low.split('/').filter(|p| !p.is_empty()).collect();
    if parts.iter().any(|p| *p == ".." || p.contains(':')) {
        return None;
    }
    let file = *parts.last()?;
    let fine = file.len() <= 90 && !file.starts_with('.') && file.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-+ ".contains(&b));
    if !fine || low.ends_with('/') {
        return None;
    }
    let (_, end) = file.rsplit_once('.')?;
    let folder = parts.len().checked_sub(2).map_or("", |i| parts[i]);
    let sort = match (folder, file, end) {
        (ICONS, _, "png") => Sort::Icon,
        (CURSORS, _, "cur" | "ani") => Sort::Cursor,
        // Packs that were zipped with their folder have everything one level deeper.
        (_, LOOK_FILE, _) if parts.len() <= 2 => Sort::Look,
        (_, "wallpaper.jpg" | "wallpaper.png", _) if parts.len() <= 2 => Sort::Wallpaper,
        (_, "license.txt" | "readme.txt" | "author.txt", _) if parts.len() <= 2 => Sort::Notes,
        _ => return None,
    };
    Some((sort, file.to_string()))
}

fn number(b: &[u8], at: usize, n: usize) -> Option<usize> {
    b.get(at..at.checked_add(n)?).map(|s| s.iter().rev().fold(0usize, |v, x| v << 8 | usize::from(*x)))
}

/// A PNG of a sensible size.
pub fn is_icon(b: &[u8]) -> bool {
    let side = |at: usize| b.get(at..at + 4).map(|s| s.iter().fold(0u32, |v, x| v << 8 | u32::from(*x)));
    b.len() <= MOST_ICON && b.starts_with(b"\x89PNG\r\n\x1a\n") && b.get(12..16) == Some(b"IHDR") && [16, 20].iter().all(|at| side(*at).is_some_and(|n| (8..=1024).contains(&n)))
}

/// A pointer whose parts all lie inside the file.
pub fn is_cursor(b: &[u8]) -> bool {
    if b.len() > MOST_CURSOR || !b.starts_with(&[0, 0, 2, 0]) {
        return false;
    }
    let n = number(b, 4, 2).unwrap_or(0);
    (1..=24).contains(&n)
        && (0..n).all(|i| {
            let e = 6 + i * 16;
            matches!((number(b, e + 8, 4), number(b, e + 12, 4)), (Some(len), Some(at)) if len >= 40 && at >= 6 + n * 16 && at.checked_add(len).is_some_and(|end| end <= b.len()))
        })
}

/// An animated pointer: every part has the length it says, there is one header of the right size, and each picture is a
/// pointer itself. Windows once trusted these numbers too much, so they are checked here.
pub fn is_animated(b: &[u8]) -> bool {
    if b.len() > MOST_CURSOR || !b.starts_with(b"RIFF") || b.get(8..12) != Some(b"ACON") {
        return false;
    }
    fn walk(b: &[u8], mut at: usize, end: usize, deep: usize, heads: &mut usize, frames: &mut usize) -> Option<()> {
        while at + 8 <= end {
            let (id, len) = (b.get(at..at + 4)?, number(b, at + 4, 4)?);
            let (from, to) = (at + 8, (at + 8).checked_add(len)?);
            if to > end {
                return None;
            }
            match id {
                b"anih" if len == 36 && *heads == 0 && number(b, from + 4, 4)? <= 300 && number(b, from + 8, 4)? <= 300 => *heads += 1,
                b"anih" => return None,
                b"LIST" if deep == 0 && len >= 4 => walk(b, from + 4, to, 1, heads, frames)?,
                b"icon" if is_cursor(b.get(from..to)?) => *frames += 1,
                b"icon" => return None,
                b"rate" | b"seq " if len <= 1200 => {}
                b"INAM" | b"IART" if len <= 1000 => {}
                _ => return None,
            }
            at = to + (len & 1);
        }
        Some(())
    }
    let (mut heads, mut frames) = (0, 0);
    walk(b, 12, b.len(), 0, &mut heads, &mut frames).is_some() && heads == 1 && (1..=300).contains(&frames)
}

fn fine(sort: Sort, name: &str, b: &[u8]) -> bool {
    match sort {
        Sort::Look => b.len() <= 64 << 10 && std::str::from_utf8(b).is_ok(),
        Sort::Wallpaper => b.len() <= MOST_WALLPAPER && if name.ends_with("png") { b.starts_with(b"\x89PNG\r\n\x1a\n") } else { b.starts_with(&[0xFF, 0xD8, 0xFF]) },
        Sort::Icon => is_icon(b),
        Sort::Cursor => if name.ends_with(".ani") { is_animated(b) } else { is_cursor(b) },
        Sort::Notes => b.len() <= 64 << 10,
    }
}

/// What a pack brings, after checking.
#[derive(Default, Debug)]
pub struct Pack {
    pub look: String,
    /// Place below the folder of the pack, and content.
    pub files: Vec<(PathBuf, Vec<u8>)>,
    pub icons: usize,
    pub cursors: usize,
    /// Files that were left out.
    pub left_out: usize,
}

pub fn read(zip: &[u8]) -> Result<Pack, String> {
    let mut p = Pack::default();
    let entries = aether_zip::unzip_bytes(zip, MOST_FILES, MOST_BYTES)
        .map_err(|e| if e.contains("exceeds maximum") { "This theme has too many files".into() } else { e })?;
    let mut all = 0u64;
    for (name, b) in entries {
        let got = place(&name).map(|(s, file)| (s, file, b)).filter(|(s, file, b)| fine(*s, file, b));
        let Some((sort, file, b)) = got else {
            p.left_out += 1;
            continue;
        };
        all += b.len() as u64;
        if all > MOST_BYTES {
            return Err("This theme is too large".into());
        }
        let to = match sort {
            Sort::Look => {
                p.look = String::from_utf8_lossy(&b).into_owned();
                PathBuf::from(LOOK_FILE)
            }
            Sort::Icon => {
                p.icons += 1;
                Path::new(ICONS).join(&file)
            }
            Sort::Cursor => {
                p.cursors += 1;
                Path::new(CURSORS).join(&file)
            }
            Sort::Wallpaper | Sort::Notes => PathBuf::from(&file),
        };
        p.files.push((to, b));
    }
    if p.look.is_empty() { Err("This file is not an AetherRS theme".into()) } else { Ok(p) }
}

/// A pack made from a look and the folder of the pack that is in use, with its notes about who made it. Pictures are
/// packed already, so the files are only put one after the other.
pub fn write(look: &str, from: &Path, picture: Option<(&str, &[u8])>) -> std::io::Result<Vec<u8>> {
    let mut files: Vec<(String, Vec<u8>)> = vec![(LOOK_FILE.into(), look.as_bytes().to_vec())];
    if let Some((end, b)) = picture {
        files.push((format!("wallpaper.{end}"), b.to_vec()));
    }
    for dir in ["", ICONS, CURSORS] {
        let mut names: Vec<PathBuf> = std::fs::read_dir(from.join(dir)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        names.sort();
        for p in names {
            let file = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let name = if dir.is_empty() { file } else { format!("{dir}/{file}") };
            // The look is the one of now, and a wallpaper is only given away when the user wants that.
            let Some((sort, _)) = place(&name).filter(|s| !matches!(s.0, Sort::Look | Sort::Wallpaper)) else { continue };
            let b = std::fs::read(&p)?;
            if fine(sort, &name.to_lowercase(), &b) {
                files.push((name, b));
            }
        }
    }
    zip(&files)
}

/// Package `(relative_name, bytes)` entries into an uncompressed `.aetherpack` ZIP archive.
pub fn zip_entries(files: &[(String, Vec<u8>)]) -> std::io::Result<Vec<u8>> {
    zip(files)
}

/// List all installed pack folders under `themes_dir` as `(pack_name, has_icons, has_cursors)`.
pub fn list_packs(themes_dir: &Path) -> Vec<(String, bool, bool)> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(themes_dir) else { return out };
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !p.join(LOOK_FILE).is_file() {
            continue;
        }
        let has_icons = !index(&p.join(ICONS), &["png"]).is_empty();
        let has_cursors = !index(&p.join(CURSORS), &["cur", "ani"]).is_empty();
        if has_icons || has_cursors {
            out.push((name, has_icons, has_cursors));
        }
    }
    out.sort_by_key(|a| a.0.to_lowercase());
    out
}

/// Read an optional `https://` `source=` line from a pack's `NOTES.txt` for "Download again".
pub fn read_source_url(dir: &Path) -> Option<String> {
    for name in ["NOTES.txt", "README.txt", "README.md"] {
        if let Ok(txt) = std::fs::read_to_string(dir.join(name)) {
            for line in txt.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    let v = v.trim();
                    if k.trim().eq_ignore_ascii_case("source") && v.starts_with("https://") {
                        return Some(v.to_string());
                    }
                }
            }
        }
    }
    None
}

/// A ZIP file with everything as it is.
fn zip(files: &[(String, Vec<u8>)]) -> std::io::Result<Vec<u8>> {
    let table: [u32; 256] = std::array::from_fn(|i| (0..8).fold(i as u32, |c, _| if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
    let sum = |b: &[u8]| !b.iter().fold(!0u32, |c, x| c >> 8 ^ table[((c ^ u32::from(*x)) & 0xFF) as usize]);
    let too_large = || std::io::Error::other("too large for a theme");
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, b) in files {
        let at = u32::try_from(out.len()).map_err(|_| too_large())?;
        let size = u32::try_from(b.len()).map_err(|_| too_large())?;
        // Version, names in UTF-8, stored, 1 January 1980, checksum, both sizes, length of the name, nothing extra.
        let mut head = Vec::new();
        for n in [20u16, 0x0800, 0, 0, 0x0021] {
            head.extend(n.to_le_bytes());
        }
        for n in [sum(b), size, size] {
            head.extend(n.to_le_bytes());
        }
        head.extend((name.len() as u16).to_le_bytes());
        head.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&head);
        out.extend(name.as_bytes());
        out.extend(b);
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(&head);
        list.extend([0u8; 10]); // no comment, first disk, no attributes
        list.extend(at.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let (at, size, n) = (u32::try_from(out.len()).map_err(|_| too_large())?, list.len() as u32, files.len() as u16);
    out.extend(list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(n.to_le_bytes());
    out.extend(n.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    Ok(out)
}

/// Put a pack into its folder; what was there of an earlier version goes.
pub fn install(p: &Pack, to: &Path) -> std::io::Result<()> {
    for old in [ICONS, CURSORS] {
        let _ = std::fs::remove_dir_all(to.join(old));
    }
    std::fs::create_dir_all(to)?;
    for (name, b) in &p.files {
        let f = to.join(name);
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(f, b)?;
    }
    let picture = p.files.iter().any(|(n, _)| n.file_stem().is_some_and(|s| s == "wallpaper"));
    std::fs::write(to.join(PARTS_FILE), format!("{} {} {}", p.icons, p.cursors, u8::from(picture)))
}

/// How many icons and pointers a pack had when it was installed, and whether it had a wallpaper.
const PARTS_FILE: &str = "parts";

/// What is gone from the folder of a pack: "icons", "cursors", "wallpaper". Packs without the list (made by hand, or
/// from an older version) are taken as they are.
pub fn lost(dir: &Path) -> Vec<&'static str> {
    let Ok(t) = std::fs::read_to_string(dir.join(PARTS_FILE)) else { return Vec::new() };
    let n: Vec<usize> = t.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    let [icons, cursors, picture] = n[..] else { return Vec::new() };
    let have = |d: &str| std::fs::read_dir(dir.join(d)).map_or(0, |r| r.flatten().filter(|e| e.metadata().is_ok_and(|m| m.len() > 0)).count());
    let mut out = Vec::new();
    if have(ICONS) < icons {
        out.push(ICONS);
    }
    if have(CURSORS) < cursors {
        out.push(CURSORS);
    }
    if picture > 0 && !["jpg", "png"].iter().any(|e| dir.join(format!("wallpaper.{e}")).is_file()) {
        out.push("wallpaper");
    }
    out
}

// ---------------------------------------------------------------- names

/// Pointers of Windows (their number), and the names a file for it may have.
pub const POINTERS: &[(u32, &[&str])] = &[
    (32512, &["arrow", "default", "left_ptr", "normal"]),
    (32513, &["text", "ibeam", "xterm"]),
    (32514, &["wait", "watch", "busy"]),
    (32515, &["cross", "crosshair", "precision"]),
    (32516, &["up", "up-arrow", "up_arrow", "alternate"]),
    (32642, &["size-nwse", "nwse-resize", "size_fdiag", "bd_double_arrow"]),
    (32643, &["size-nesw", "nesw-resize", "size_bdiag", "fd_double_arrow"]),
    (32644, &["size-we", "ew-resize", "size_hor", "sb_h_double_arrow"]),
    (32645, &["size-ns", "ns-resize", "size_ver", "sb_v_double_arrow"]),
    (32646, &["move", "size-all", "all-scroll", "size_all", "fleur"]),
    (32648, &["no", "not-allowed", "forbidden", "circle", "unavailable"]),
    (32649, &["hand", "pointer", "pointing_hand", "hand2", "link"]),
    (32650, &["progress", "half-busy", "left_ptr_watch", "working"]),
    (32651, &["help", "question_arrow", "whats_this"]),
];

/// Programs of Windows and of AetherRS, and the names icon themes of Linux have for the same thing.
const SAME: &[(&str, &[&str])] = &[
    ("aetherfiles", &["file-explorer", "files", "system-file-manager", "org.kde.dolphin", "org.gnome.nautilus", "folder"]),
    ("explorer", &["file-explorer", "files", "system-file-manager", "org.kde.dolphin", "org.gnome.nautilus", "folder"]),
    ("aethersettings", &["settings", "preferences-system", "systemsettings"]),
    ("aethercalc", &["calculator", "accessories-calculator", "kcalc"]),
    ("aethernotepad", &["notepad", "accessories-text-editor", "org.kde.kate"]),
    ("notepad", &["accessories-text-editor", "org.kde.kate"]),
    ("aetherclock", &["clock", "preferences-system-time", "org.gnome.clocks"]),
    ("aethercalendar", &["calendar", "office-calendar", "org.gnome.calendar"]),
    ("aethertaskmgr", &["task-manager", "utilities-system-monitor"]),
    ("aetherphotos", &["photos", "image-viewer", "org.kde.gwenview"]),
    ("aethermedia", &["media-player", "multimedia-video-player", "vlc"]),
    ("aethercam", &["camera", "camera-photo"]),
    ("aethersnip", &["screenshot", "applets-screenshooter", "org.kde.spectacle"]),
    ("aetherrecorder", &["sound-recorder", "audio-input-microphone"]),
    ("windowsterminal", &["terminal", "utilities-terminal", "org.kde.konsole"]),
    ("cmd", &["terminal", "utilities-terminal", "org.kde.konsole"]),
    ("chrome", &["google-chrome"]),
    ("msedge", &["microsoft-edge"]),
    ("firefox", &["org.mozilla.firefox"]),
    ("brave", &["brave-browser", "com.brave.browser"]),
    ("code", &["visual-studio-code", "com.visualstudio.code"]),
    ("spotify", &["com.spotify.client"]),
    ("discord", &["com.discordapp.discord"]),
    ("telegram", &["org.telegram.desktop"]),
    ("steam", &["com.valvesoftware.steam"]),
    ("thunderbird", &["org.mozilla.thunderbird"]),
    ("obs64", &["obs", "com.obsproject.studio"]),
    ("gimp", &["org.gimp.gimp"]),
    ("vlc", &["org.videolan.vlc"]),
];

/// The names under which an icon for this program is looked for. `what` = a path, a file name, or
/// `shell:AppsFolder\<app id>`.
pub fn names_for(what: &str) -> Vec<String> {
    let low = what.to_lowercase();
    let last = low.rsplit(['\\', '/']).next().unwrap_or("");
    let mut v = Vec::new();
    if let Some((family, _)) = last.split_once('!') {
        // Microsoft.WindowsCalculator_8wekyb3d8bbwe!App
        let name = family.split('_').next().unwrap_or(family);
        v.push(name.to_string());
        v.extend(name.rsplit_once('.').map(|n| n.1.to_string()));
    } else {
        v.push(last.strip_suffix(".exe").or_else(|| last.strip_suffix(".lnk")).unwrap_or(last).to_string());
    }
    let more: Vec<String> = SAME.iter().filter(|s| v.iter().any(|n| n == s.0)).flat_map(|s| s.1).map(|s| (*s).to_string()).collect();
    v.extend(more);
    v
}

// ---------------------------------------------------------------- the pack in use

/// Name without ending -> file.
type Index = HashMap<String, PathBuf>;

fn index(dir: &Path, ends: &[&str]) -> Index {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| ends.iter().any(|e| x.eq_ignore_ascii_case(e))))
        .take(MOST_FILES)
        .filter_map(|p| Some((p.file_stem()?.to_string_lossy().to_lowercase(), p)))
        .collect()
}

static IN_USE: RwLock<Option<Index>> = RwLock::new(None);

/// Use the icons of this pack, if any, and before them the ones the user chose for single programs. Only the names are
/// read; a picture is opened when its program is shown.
pub fn use_icons(pack: Option<&Path>, themes: &Path) {
    let mut i = pack.map(|f| index(&f.join(ICONS), &["png"])).unwrap_or_default();
    i.extend(index(&own_icons(themes), &["png"]));
    *IN_USE.write().unwrap_or_else(|e| e.into_inner()) = Some(i).filter(|i| !i.is_empty());
}

/// Made like a pack, but in no list: the icons the user chose for single programs.
pub fn own_dir(themes: &Path) -> PathBuf {
    themes.join(".own")
}

pub fn own_icons(themes: &Path) -> PathBuf {
    own_dir(themes).join(ICONS)
}

/// Programs that run other programs: with a name of its own, a web app must not change the icon of its browser.
const HOSTS: &[&str] = &[
    "applicationframehost", "brave", "chrome", "chrome_proxy", "cmd", "explorer", "java", "javaw", "mmc", "msedge", "msedge_proxy",
    "mshta", "opera", "powershell", "pwsh", "python", "pythonw", "rundll32", "vivaldi", "wscript",
];

/// The files in `own_icons` for one program. `names` = its app id and its file, separated by `|`; one may be missing.
pub fn own_keys(names: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for what in names.split('|').map(str::trim).filter(|w| !w.is_empty()) {
        let key = names_for(what).swap_remove(0);
        let fits = !key.trim_matches('.').is_empty() && key.len() < 200 && !key.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*']) && !key.contains(char::is_control);
        if fits && !v.contains(&key) && (v.is_empty() || !HOSTS.contains(&key.as_str())) {
            v.push(key);
        }
    }
    v
}

/// The picture for a program, when the pack in use has one.
pub fn icon_for(what: &str) -> Option<PathBuf> {
    let g = IN_USE.read().unwrap_or_else(|e| e.into_inner());
    let i = g.as_ref()?;
    names_for(what).iter().find_map(|n| i.get(n)).cloned()
}

/// The pointers of a pack: number of the pointer and its file.
pub fn pointers(folder: &Path) -> Vec<(u32, PathBuf)> {
    let i = index(&folder.join(CURSORS), &["cur", "ani"]);
    POINTERS.iter().filter_map(|(id, names)| Some((*id, names.iter().find_map(|n| i.get(*n))?.clone()))).collect()
}

/// The folder of a pack among the themes. A name from a file must not lead anywhere else.
pub fn folder_of(themes: &Path, name: &str) -> Option<PathBuf> {
    let plain = !name.is_empty() && !name.contains(['\\', '/', ':']) && !name.trim_matches('.').is_empty();
    plain.then(|| themes.join(name)).filter(|p| p.join(LOOK_FILE).is_file())
}

/// Themes and Store packs that had another name before 0.8, for lists and links that still use it.
pub fn name_now(old: &str) -> Option<&'static str> {
    // names-ok: the old names have to be here, and only here.
    const OLD: [(&str, &str); 4] = [
        ("macOS Frost", "Aether Mist"),       // names-ok
        ("theme-macos-frost", "Aether Mist"), // names-ok
        ("macos-frost", "Aether Mist"),       // names-ok
        ("Familiar Windows", "Familiar Classic"), // names-ok
    ];
    OLD.iter().find(|(o, _)| o.eq_ignore_ascii_case(old)).map(|(_, new)| *new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cur() -> Vec<u8> {
        let mut b = vec![0, 0, 2, 0, 1, 0, 32, 32, 0, 0, 0, 0, 0, 0];
        b.extend(40u32.to_le_bytes());
        b.extend(22u32.to_le_bytes());
        b.extend([0; 40]);
        b
    }

    fn ani(heads: usize) -> Vec<u8> {
        let part = |id: &[u8], d: &[u8]| [id, &(d.len() as u32).to_le_bytes(), d, if d.len() % 2 == 1 { &[0][..] } else { &[] }].concat();
        let mut body = b"ACON".to_vec();
        for _ in 0..heads {
            let mut h = [0u8; 36];
            (h[0], h[4], h[8]) = (36, 1, 1);
            body.extend(part(b"anih", &h));
        }
        body.extend(part(b"LIST", &[b"fram".to_vec(), part(b"icon", &cur())].concat()));
        part(b"RIFF", &body)
    }

    #[test]
    fn an_own_icon_belongs_to_one_program() {
        assert_eq!(own_keys(r"|C:\Apps\Code.exe"), ["code"]);
        assert_eq!(own_keys(r"Microsoft.VisualStudioCode|C:\Apps\Code.exe"), ["microsoft.visualstudiocode", "code"]);
        assert_eq!(own_keys("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App|"), ["microsoft.windowscalculator"]);
        // A web app leaves its browser alone; the browser itself can be changed.
        assert_eq!(own_keys(r"Chrome._crx_abc|C:\Chrome\chrome.exe"), ["chrome._crx_abc"]);
        assert_eq!(own_keys(r"Chrome|C:\Chrome\chrome.exe"), ["chrome"]);
        assert!(own_keys("|").is_empty() && own_keys("..|").is_empty() && own_keys("a:b|").is_empty());
    }

    #[test]
    fn only_known_files_get_in() {
        assert_eq!(place("icons/Firefox.png"), Some((Sort::Icon, "firefox.png".into())));
        assert_eq!(place(r"My theme\cursors\default.cur"), Some((Sort::Cursor, "default.cur".into())));
        assert_eq!(place("My theme/theme.txt").map(|p| p.0), Some(Sort::Look));
        for bad in ["icons/run.exe", "icons/../../a.png", "../theme.txt", "C:/theme.txt", "cursors/a.dll", "a/b/c/theme.txt", "icons/.png", "script.ps1", "icons/a:b.png"] {
            assert_eq!(place(bad), None, "{bad}");
        }
    }

    #[test]
    fn damaged_pointers_are_refused() {
        assert!(is_cursor(&cur()) && is_animated(&ani(1)));
        let mut far = cur();
        far[18] = 200; // begins behind the end of the file
        assert!(!is_cursor(&far) && !is_cursor(&cur()[..30]));
        assert!(!is_animated(&ani(2)), "a second header");
        assert!(!is_animated(&ani(0)));
        let mut long = ani(1);
        long[16] = 200; // a header longer than it may be
        assert!(!is_animated(&long));
    }

    #[test]
    fn programs_are_found_under_several_names() {
        assert!(names_for(r"C:\Program Files\Mozilla Firefox\firefox.exe").contains(&"org.mozilla.firefox".to_string()));
        assert_eq!(names_for(r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App")[..2], ["microsoft.windowscalculator", "windowscalculator"]);
        assert!(names_for("aetherfiles.exe").contains(&"folder".to_string()));
        assert!(folder_of(Path::new("."), "..").is_none() && folder_of(Path::new("."), r"..\x").is_none());
    }
}
