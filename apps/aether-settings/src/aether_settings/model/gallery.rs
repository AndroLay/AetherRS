//! Settings > Background: the pictures to choose from.
//!
//! First those the user added (`wall_library`), then the ones Windows Settings offers: the last five that were used
//! (`BackgroundHistoryPath0..4`, which AetherRS keeps up to date as Windows does) and the pictures that come with Windows.
//! Videos for the live wallpaper have a collection of their own.

use aether_core::few::SortFew;
use std::path::{Path, PathBuf};

use super::proc_ctrl::{notify_shell, Store};
use super::win_bg::WIN_WALLPAPERS_KEY;
use crate::wall_library::{same, Library, Of, MOST as MOST_OWN};

/// Pictures in one line, and the most lines.
pub const ACROSS: usize = 5;
const MOST: usize = ACROSS * 4;
const RECENT: usize = 5;

fn is_picture(p: &Path) -> bool {
    p.extension().is_some_and(|e| ["jpg", "jpeg", "png", "bmp", "webp", "heic", "heif", "tif", "tiff", "gif", "jxr", "avif"].iter().any(|x| e.eq_ignore_ascii_case(x)))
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
            v.sort_few();
            v
        })
        .filter(|v| !v.is_empty())
        .collect();
    folders.sort_few();
    in_turn(folders)
}

/// The first of every list, then the second of every list, and so on.
pub fn in_turn<T: Clone>(lists: Vec<Vec<T>>) -> Vec<T> {
    let most = lists.iter().map(Vec::len).max().unwrap_or(0);
    (0..most).flat_map(|i| lists.iter().filter_map(move |l| l.get(i).cloned()).collect::<Vec<_>>()).collect()
}

/// `[background] group` when only the pictures of Windows are shown; a name nobody can give a group.
const OF_WINDOWS: &str = "*windows";
/// Pictures of the user that are in no group.
const NO_GROUP: &str = "*none";

/// What the gallery shows: the user's own, the last used, then those of Windows. Or one group.
pub fn gallery() -> Vec<PathBuf> {
    let own = Library::load(Of::Pictures);
    let group = Store::new().get("background", "group").unwrap_or_default();
    let there = |p: &PathBuf| is_picture(p) && p.is_file();
    match group.trim() {
        "" => {
            let mut all: Vec<PathBuf> = own.all.into_iter().map(|o| o.path).filter(there).collect();
            let most = all.len() + MOST;
            for p in recent().into_iter().filter(there).chain(of_windows()) {
                if all.len() < most && !all.iter().any(|x| same(x, &p)) {
                    all.push(p);
                }
            }
            all
        }
        OF_WINDOWS => of_windows(),
        g => own.all.into_iter().filter(|o| if g == NO_GROUP { o.group.is_empty() } else { o.group.eq_ignore_ascii_case(g) }).map(|o| o.path).filter(there).collect(),
    }
}

/// Everything, no group, each group of the user, and the pictures of Windows.
pub fn group_opts() -> &'static [(&'static str, &'static str)] {
    use super::schema::keep;
    type Kept = (Option<std::time::SystemTime>, &'static [(&'static str, &'static str)]);
    static KEPT: std::sync::Mutex<Option<Kept>> = std::sync::Mutex::new(None);
    let at = std::fs::metadata(crate::wall_library::file(Of::Pictures)).and_then(|m| m.modified()).ok();
    let mut k = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, v)) = k.filter(|(t, _)| *t == at) {
        return v;
    }
    let own = Library::load(Of::Pictures);
    let mut v = vec![("", "All pictures")];
    v.extend(own.groups.iter().map(|g| (keep(g), keep(g))));
    if !own.groups.is_empty() && own.all.iter().any(|o| o.group.is_empty()) {
        v.push((NO_GROUP, "Without a group"));
    }
    v.push((OF_WINDOWS, "From Windows"));
    let v: &'static [(&str, &str)] = Box::leak(v.into_boxed_slice());
    *k = Some((at, v));
    v
}

/// The group that is shown, when it is one of the user's own.
fn shown_group() -> String {
    Store::new().get("background", "group").filter(|g| !g.starts_with('*')).unwrap_or_default()
}

/// Videos for the live wallpaper: the collection, and the one that is used. Also those whose file is gone, so that the
/// user sees what happened to them.
pub fn videos() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Library::load(Of::Videos).all.into_iter().map(|o| o.path).collect();
    let now = Store::new().get("livewall", "file").map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());
    if let Some(p) = now.filter(|p| !v.iter().any(|x| same(x, p))) {
        v.insert(0, p);
    }
    v
}

pub fn video_in_use(p: &Path) -> bool {
    let st = Store::new();
    st.get("livewall", "what").as_deref() == Some("video") && st.get("livewall", "file").is_some_and(|f| same(Path::new(&f), p))
}

/// What the live wallpaper is doing, in words; `None` = it is off.
pub fn live_text() -> Option<&'static str> {
    let st = Store::new();
    let is = |s: &str, k: &str, v: &str| st.get(s, k).is_some_and(|x| x.trim() == v);
    if !is("livewall", "on", "1") {
        return None;
    }
    if is("shell", "wallpaperapps", "0") {
        return Some("It can't show: \u{201C}Live wallpaper apps\u{201D} below is off");
    }
    if is("livewall", "what", "video") && st.get("livewall", "file").is_none_or(|f| f.trim().is_empty()) {
        return Some("Choose a video below");
    }
    let state = crate::reg::get_string(crate::reg::OUR_KEY, "LiveWallpaperState").unwrap_or_default();
    Some(match state.as_str() {
        "moves" => "Playing now",
        "missing" => "The video was not found. Right-click it below to locate it",
        "failed" => "This video can't be played. Choose another one",
        "other" => "Another wallpaper app is using the desktop",
        "rests:Covered" => "Standing still: a window covers the desktop",
        "rests:FullScreen" => "Standing still: an app is in full screen",
        "rests:AppFocused" | "rests:ExplorerFocused" => "Standing still: an app is in use",
        "rests:Idle" => "Standing still: the PC is not being used",
        "rests:Battery" => "Standing still: the PC runs on battery",
        "rests:Saver" => "Standing still: energy saver is on",
        "rests:Paused" => "Standing still: you paused it",
        _ => "Turned on",
    })
}

/// Show this video behind the icons.
pub fn use_video(p: &Path) -> String {
    if !p.is_file() {
        return "The video was not found. Right-click it to locate it".into();
    }
    let (st, name) = (Store::new(), p.to_string_lossy());
    let prev = ["what", "on", "file", "pause"].map(|k| (k, st.get("livewall", k)));
    if ![("what", Some("video")), ("on", Some("1")), ("file", Some(name.as_ref())), ("pause", None)].into_iter().all(|(k, v)| st.set("livewall", k, v)) {
        for (k, old) in prev {
            st.set("livewall", k, old.as_deref());
        }
        return "Could not save the setting".into();
    }
    let _ = notify_shell();
    "Your video is the live wallpaper now".into()
}

/// Choose files and add them. One alone is also used right away.
pub fn add(of: Of) -> String {
    let owner = windows::Win32::Foundation::HWND::default();
    let (name, spec) = match of {
        Of::Pictures => ("Pictures", "*.jpg;*.jpeg;*.png;*.bmp;*.gif;*.tif;*.tiff;*.jxr;*.heic;*.heif;*.webp;*.avif".to_string()),
        Of::Videos => ("Videos", crate::media::meta::VIDEO.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";")),
    };
    let new: Vec<PathBuf> = crate::tools::img::open_multi_files_dialog(owner, &crate::lang::tr(name), &spec);
    if new.is_empty() {
        return "Nothing was added".into();
    }
    let mut l = Library::load(of);
    let out = l.leaving(&new);
    if !out.is_empty() && !may_replace(&out) {
        return "Nothing was added".into();
    }
    let group = if of == Of::Pictures { shown_group() } else { String::new() };
    l.add(&new, &group);
    if !l.save(of) {
        return "Could not save the setting".into();
    }
    match (new.as_slice(), of) {
        ([one], Of::Pictures) => use_gallery_picture(one),
        ([one], Of::Videos) => use_video(one),
        _ => {
            let _ = notify_shell();
            format!("Added: {}", new.len().min(MOST_OWN))
        }
    }
}

/// The collection is full: say which ones leave it before they do.
fn may_replace(out: &[PathBuf]) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDOK, MB_ICONINFORMATION, MB_OKCANCEL};
    let names: Vec<String> = out.iter().take(6).filter_map(|p| p.file_name()).map(|n| format!("\u{2022} {}", n.to_string_lossy())).collect();
    let more = if out.len() > names.len() { "\n\u{2026}" } else { "" };
    let head = crate::lang::tr("The collection holds {}. These, the oldest, leave it:").replace("{}", &MOST_OWN.to_string());
    let text = format!("{head}\n\n{}{more}\n\n{}", names.join("\n"), crate::lang::tr("The files themselves stay where they are."));
    let (text, title) = (crate::wide::to_wide_z(&text), crate::wide::to_wide_z("AetherRS"));
    // SAFETY: both texts live for the call.
    unsafe { MessageBoxW(Some(GetActiveWindow()), crate::wide::pcw(&text), crate::wide::pcw(&title), MB_OKCANCEL | MB_ICONINFORMATION) == IDOK }
}

/// What the right mouse button offers on a picture or video. Some = something was changed, with what to say.
pub fn menu(owner: windows::Win32::Foundation::HWND, of: Of, p: &Path) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut l = Library::load(of);
    let own = l.all.iter().find(|o| same(&o.path, p)).cloned();
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let groups: Vec<(String, String)> = match of {
        Of::Pictures => l.groups.iter().map(|g| (g.clone(), g.clone())).collect(),
        Of::Videos => crate::wall_library::PARTS.iter().map(|(k, t, _)| (k.to_string(), crate::lang::tr(t).into_owned())).collect(),
    };
    let here = own.as_ref().map(|o| o.group.clone()).unwrap_or_default();
    let gone = !p.is_file();
    // SAFETY: menus of our own, taken away at the end.
    let cmd = unsafe {
        let (Ok(m), Ok(sub)) = (CreatePopupMenu(), CreatePopupMenu()) else { return None };
        let add = |m: HMENU, id: usize, t: &str, f: MENU_ITEM_FLAGS| {
            let w = crate::wide::to_wide_z(&t.replace('&', "&&"));
            let _ = AppendMenuW(m, MF_STRING | f, id, PCWSTR(w.as_ptr()));
        };
        let line = |m: HMENU| {
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        };
        let tr = crate::lang::tr;
        add(m, 0, &name, MF_GRAYED);
        line(m);
        if gone {
            add(m, 8, &tr("Locate the file..."), MENU_ITEM_FLAGS(0));
        } else {
            add(m, 1, &tr("Use as background"), MENU_ITEM_FLAGS(0));
        }
        for (i, (k, t)) in groups.iter().enumerate() {
            add(sub, 100 + i, t, if here.eq_ignore_ascii_case(k) { MF_CHECKED } else { MENU_ITEM_FLAGS(0) });
        }
        if !groups.is_empty() {
            line(sub);
        }
        add(sub, 2, &tr(if of == Of::Pictures { "No group" } else { "Any time" }), if here.is_empty() { MF_CHECKED } else { MENU_ITEM_FLAGS(0) });
        if of == Of::Pictures {
            add(sub, 3, &tr("New group..."), MENU_ITEM_FLAGS(0));
        }
        let t = crate::wide::to_wide_z(&tr(if of == Of::Pictures { "Group" } else { "When it is shown" }));
        let _ = AppendMenuW(m, MF_POPUP, sub.0 as usize, PCWSTR(t.as_ptr()));
        if of == Of::Pictures && !here.is_empty() {
            add(m, 4, &tr("Rename the group..."), MENU_ITEM_FLAGS(0));
            add(m, 5, &tr("Remove the group, keep its pictures"), MENU_ITEM_FLAGS(0));
        }
        line(m);
        if !gone {
            add(m, 6, &tr("Show in folder"), MENU_ITEM_FLAGS(0));
        }
        if own.is_some() {
            add(m, 7, &tr("Take out of the collection"), MENU_ITEM_FLAGS(0));
        }
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), owner, None).0 as usize;
        let _ = DestroyMenu(m); // the smaller menu goes with it
        c
    };
    let ask = |old: &str| crate::app_frame::prompt_text(owner, &crate::lang::tr("Group"), &crate::lang::tr("Name of the group:"), old).filter(|n| !n.trim().is_empty());
    match cmd {
        1 => return Some(if of == Of::Pictures { use_gallery_picture(p) } else { use_video(p) }),
        2 => l.put_in(p, ""),
        3 => l.put_in(p, &ask("")?),
        4 => {
            let new = ask(&here)?;
            l.rename(&here, &new);
            // The page goes on showing the same group.
            if shown_group().eq_ignore_ascii_case(&here) {
                Store::new().set("background", "group", Some(crate::wall_library::clean(&new).as_str()));
            }
        }
        5 => {
            l.drop_group(&here);
            if shown_group().eq_ignore_ascii_case(&here) {
                Store::new().set("background", "group", None);
            }
        }
        6 => {
            let _ = aether_shell_core::file_ops::reveal_path(&p);
            return None;
        }
        7 => {
            l.remove(p);
            // One that is gone would come back into the list as "the one in use".
            if gone && of == Of::Videos && video_in_use(p) {
                let st = Store::new();
                st.set("livewall", "file", None);
                st.set("livewall", "on", Some("0"));
                let _ = notify_shell();
            }
        }
        8 => {
            let spec = crate::media::meta::VIDEO.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
            let new = crate::tools::img::open_file_dialog(owner, &crate::lang::tr("Videos"), &spec)?;
            l.moved(p, &new);
            if video_in_use(p) {
                l.save(of);
                return Some(use_video(&new));
            }
        }
        n => l.put_in(p, &groups.get(n.checked_sub(100)?)?.0),
    }
    Some(if l.save(of) { "Saved".into() } else { "Could not save the setting".to_string() })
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
