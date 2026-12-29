//! Storage: reading and writing files, autosave backups, the session, and file dialogs.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::Dialogs::{
    OFN_FILEMUSTEXIST, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

use crate::notepad::win::{self, wide};

/// The shape of GetOpenFileNameW / GetSaveFileNameW in comdlg32.
type OfnFn = unsafe extern "system" fn(*mut OPENFILENAMEW) -> i32;

/// Calls the comdlg32 dialog `name` (loaded when needed). False when cancelled or not loaded.
unsafe fn ofn_call(name: &str, ofn: &mut OPENFILENAMEW) -> bool {
    let a = win::proc_addr("comdlg32.dll", name);
    if a == 0 {
        return false;
    }
    let f = std::mem::transmute::<usize, OfnFn>(a);
    f(ofn) != 0
}

/// Where a tab comes from: a file on disk, or an Untitled kept in a backup.
#[derive(Clone)]
pub enum Origin {
    File(PathBuf),
    Untitled(PathBuf),
}

static SEQ: AtomicU32 = AtomicU32::new(0);

/// Set for `--no-session`: a window of its own that neither reads nor changes the saved session.
pub static NO_SESSION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `%LOCALAPPDATA%\AetherRS\Notepad`, created when missing.
pub fn data_dir() -> PathBuf {
    let dir = if NO_SESSION.load(Ordering::Relaxed) {
        std::env::temp_dir().join(format!("AetherRS-Notepad-{}", std::process::id()))
    } else {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("AetherRS").join("Notepad")
    };
    let _ = fs::create_dir_all(&dir);
    dir
}

/// A new backup path for an Untitled tab (unique per process).
pub fn new_backup_path(dir: &Path) -> PathBuf {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    dir.join(format!("untitled-{ms}-{seq}.md"))
}

pub fn read_text(path: &Path) -> std::io::Result<String> {
    Ok(super::files::read(path)?.0)
}

/// For Notepad's own files.
pub fn write_text(path: &Path, text: &str) -> std::io::Result<()> {
    fs::write(path, text.as_bytes())
}

/// Open dialog. None when cancelled.
pub unsafe fn pick_open(owner: HWND) -> Option<PathBuf> {
    let filter = wide("Text files\0*.txt;*.md;*.markdown;*.log;*.ini;*.cfg;*.conf;*.json;*.toml;*.yaml;*.yml;*.xml;*.csv;*.html;*.css;*.js;*.ts;*.py;*.rs;*.c;*.cpp;*.h;*.java;*.bat;*.cmd;*.ps1;*.sh\0All files (*.*)\0*.*\0\0");
    let mut file = vec![0u16; 1024];
    let mut ofn: OPENFILENAMEW = std::mem::zeroed();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = PCWSTR(filter.as_ptr());
    ofn.lpstrFile = PWSTR(file.as_mut_ptr());
    ofn.nMaxFile = file.len() as u32;
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
    if !ofn_call("GetOpenFileNameW", &mut ofn) {
        return None;
    }
    let len = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    Some(PathBuf::from(String::from_utf16_lossy(&file[..len])))
}

/// Save As dialog. None when cancelled.
pub unsafe fn pick_save(owner: HWND, suggested: &str) -> Option<PathBuf> {
    save_dialog(
        owner,
        suggested,
        "Markdown (*.md)\0*.md\0Text (*.txt)\0*.txt\0All files (*.*)\0*.*\0\0",
        "md",
    )
}

/// Dialog for exporting clean HTML.
pub unsafe fn pick_export_html(owner: HWND, suggested: &str) -> Option<PathBuf> {
    save_dialog(owner, suggested, "HTML (*.html)\0*.html\0All files (*.*)\0*.*\0\0", "html")
}

pub unsafe fn pick_pdf(owner: HWND, suggested: &str) -> Option<PathBuf> {
    save_dialog(owner, suggested, "PDF (*.pdf)\0*.pdf\0\0", "pdf")
}

unsafe fn save_dialog(owner: HWND, suggested: &str, filter_spec: &str, ext: &str) -> Option<PathBuf> {
    let filter = wide(filter_spec);
    let defext = wide(ext);
    let mut file = vec![0u16; 1024];
    for (i, c) in suggested.encode_utf16().take(1000).enumerate() {
        file[i] = c;
    }
    let mut ofn: OPENFILENAMEW = std::mem::zeroed();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = PCWSTR(filter.as_ptr());
    ofn.lpstrFile = PWSTR(file.as_mut_ptr());
    ofn.nMaxFile = file.len() as u32;
    ofn.lpstrDefExt = PCWSTR(defext.as_ptr());
    ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST;
    if !ofn_call("GetSaveFileNameW", &mut ofn) {
        return None;
    }
    let len = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    Some(PathBuf::from(String::from_utf16_lossy(&file[..len])))
}

/// An open tab: where it comes from, and the copy of its unsaved changes.
pub type Kept = (Origin, Option<PathBuf>);

/// First line = active tab, then per tab `F<tab>file`, `U<tab>untitled note`, or `E<tab>changes<tab>file`.
pub fn save_session(dir: &Path, active: usize, items: &[Kept]) {
    let mut s = format!("{active}\n");
    for it in items {
        match it {
            (Origin::File(p), Some(k)) => s.push_str(&format!("E\t{}\t{}\n", k.display(), p.display())),
            (Origin::File(p), None) => s.push_str(&format!("F\t{}\n", p.display())),
            (Origin::Untitled(p), _) => s.push_str(&format!("U\t{}\n", p.display())),
        }
    }
    let _ = super::files::write(&dir.join("session.txt"), &s, super::files::Encoding::Utf8, super::files::Eol::Lf);
}

/// The last session. Files that are gone are left out unless they have unsaved changes; when the active tab is
/// gone, the next one is active. Lists written by Notepad before 0.5 hold one path per line.
pub fn load_session(dir: &Path) -> Option<(usize, Vec<Kept>)> {
    let text = fs::read_to_string(dir.join("session.txt")).ok()?;
    let mut lines = text.lines().peekable();
    let first = lines.peek()?.trim().parse::<usize>().ok();
    let saved_active = first.unwrap_or(usize::MAX);
    if first.is_some() {
        lines.next();
    }
    let there = |p: &str| Path::new(p).exists().then(|| PathBuf::from(p));
    let mut items: Vec<Kept> = Vec::new();
    let mut active = None;
    for (i, line) in lines.enumerate() {
        let item = match (line.split_once('\t'), first) {
            (Some(("F", p)), _) => there(p).map(|p| (Origin::File(p), None)),
            (Some(("U", p)), _) => there(p).map(|p| (Origin::Untitled(p), None)),
            (Some(("E", r)), _) => r.split_once('\t').and_then(|(k, p)| there(k).map(|k| (Origin::File(PathBuf::from(p)), Some(k)))),
            (None, None) => there(line.trim()).filter(|p| p.is_file()).map(|p| (Origin::File(p), None)),
            _ => None,
        };
        let Some(item) = item else { continue };
        if active.is_none() && i >= saved_active {
            active = Some(items.len());
        }
        items.push(item);
    }
    let active = active.unwrap_or(items.len().saturating_sub(1));
    Some((active, items))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_come_back() {
        let d = std::env::temp_dir().join(format!("aether-np-session-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let f = |n: &str| {
            let p = d.join(n);
            fs::write(&p, "x").unwrap();
            p
        };
        let (a, b, k) = (f("a.txt"), f("b.txt"), f("k.md"));
        let gone = d.join("gone.txt");
        save_session(&d, 2, &[(Origin::File(a.clone()), None), (Origin::File(gone.clone()), None), (Origin::File(gone.clone()), Some(k.clone())), (Origin::Untitled(b.clone()), None)]);
        let (act, list) = load_session(&d).unwrap();
        // The missing file is left out, but not the one with unsaved changes.
        assert_eq!((act, list.len()), (1, 3));
        assert!(matches!(&list[1], (Origin::File(p), Some(c)) if *p == gone && *c == k));
        fs::write(d.join("session.txt"), format!("{}\n{}\n{}", a.display(), gone.display(), b.display())).unwrap();
        assert_eq!(load_session(&d).unwrap().1.len(), 2, "list of an older version");
        fs::write(d.join("session.txt"), "").unwrap();
        assert!(load_session(&d).is_none());
        let _ = fs::remove_dir_all(&d);
    }
}
