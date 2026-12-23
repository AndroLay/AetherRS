//! Settings > Background: the pictures to choose from.
//!
//! They are the ones Windows Settings offers: the last five that were used (`BackgroundHistoryPath0..4`, which AetherRS
//! keeps up to date as Windows does) and the pictures that come with Windows. So both always show the same.

use std::path::{Path, PathBuf};

use super::win_bg::WIN_WALLPAPERS_KEY;

/// Pictures in one line, and the most lines.
pub const ACROSS: usize = 5;
const MOST: usize = ACROSS * 4;
const RECENT: usize = 5;

fn is_picture(p: &Path) -> bool {
    p.extension().is_some_and(|e| ["jpg", "jpeg", "png", "bmp"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn recent() -> Vec<PathBuf> {
    (0..RECENT)
        .filter_map(|i| crate::reg::get_string(WIN_WALLPAPERS_KEY, &format!("BackgroundHistoryPath{i}")))
        .map(PathBuf::from)
        .collect()
}

/// The new picture first, the others behind it, each once, five at most.
pub fn with_newest(old: &[PathBuf], new: &Path) -> Vec<PathBuf> {
    let mut v = vec![new.to_path_buf()];
    v.extend(old.iter().filter(|p| !same(p, new)).cloned());
    v.truncate(RECENT);
    v
}

/// A picture was chosen: remember it the way Windows Settings does.
pub(super) fn remember(path: &str) {
    for (i, p) in with_newest(&recent(), Path::new(path)).iter().enumerate() {
        crate::reg::set_string(WIN_WALLPAPERS_KEY, &format!("BackgroundHistoryPath{i}"), &p.to_string_lossy());
    }
    crate::reg::set_string(WIN_WALLPAPERS_KEY, "CurrentWallpaperPath", path);
}

/// Pictures that come with Windows, one of each kind first: the folders hold several variants of one motif.
fn of_windows() -> Vec<PathBuf> {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| r"C:\Windows".into()).join(r"Web\Wallpaper");
    let mut folders: Vec<Vec<PathBuf>> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|d| {
            let mut v: Vec<PathBuf> = std::fs::read_dir(d.path()).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| is_picture(p)).collect();
            v.sort();
            v
        })
        .filter(|v| !v.is_empty())
        .collect();
    folders.sort();
    in_turn(folders)
}

/// The first of every list, then the second of every list, and so on.
pub fn in_turn<T: Clone>(lists: Vec<Vec<T>>) -> Vec<T> {
    let most = lists.iter().map(Vec::len).max().unwrap_or(0);
    (0..most).flat_map(|i| lists.iter().filter_map(move |l| l.get(i).cloned()).collect::<Vec<_>>()).collect()
}

/// What the gallery shows: the last used, then those of Windows.
pub fn gallery() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = Vec::new();
    for p in recent().into_iter().filter(|p| is_picture(p) && p.is_file()).chain(of_windows()) {
        if all.len() < MOST && !all.iter().any(|x| same(x, &p)) {
            all.push(p);
        }
    }
    all
}

/// Is this the picture on the desktop?
pub fn in_use(p: &Path) -> bool {
    super::win_bg::current_picture().is_some_and(|c| same(Path::new(&c), p))
}

pub fn use_gallery_picture(p: &Path) -> String {
    if !p.is_file() {
        return "This picture no longer exists".into();
    }
    super::win_bg::use_picture(&p.to_string_lossy());
    "Background changed, in Windows too".into()
}
