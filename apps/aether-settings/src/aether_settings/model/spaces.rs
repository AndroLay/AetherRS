//! Workspaces: the desktop as you like it for work, for studying, for games. Each keeps its own look, background,
//! widgets, and taskbar, and can open its apps. What you change belongs to the workspace you are in; going to another one
//! saves it first. Windows and programs that are open stay as they are.
//!
//! On the disk each is a theme file and a small list beside it, in the folder `workspaces`.

use aether_core::few::SortFew;
use std::path::PathBuf;
use std::sync::Mutex;

use super::schema::{act, keep, Act, Item, LiveChoiceId};
use super::{install_dir, themes, win_bg, Store};

const MOST: usize = 12;
const MOST_APPS: usize = 12;
const SEC: &str = "workspace";
/// Instead of a number: the workspace in use.
pub const HERE_NOW: usize = usize::MAX;

/// Ready to add: name, the theme its colors come from, and for what it is. The taskbar and widgets start as they are now.
pub const READY: &[(&str, &str, &str)] = &[
    ("Work", "", "Starts as your desktop is now"),
    ("Study", "Paper", "Light and calm to begin with"),
    ("Games", "Game", "Dark to begin with"),
];

pub(super) fn folder() -> PathBuf {
    install_dir().join("workspaces")
}

/// Its theme, and the list of everything else.
fn look_of(name: &str) -> PathBuf {
    folder().join(format!("{}.{}", themes::file_name(name), themes::EXTENSION))
}

fn list_of(name: &str) -> Store {
    Store::at(folder().join(format!("{}.ini", themes::file_name(name))))
}

/// All of them, by name.
pub fn names() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(folder())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(themes::EXTENSION)))
        .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
        .take(MOST)
        .collect();
    v.sort_few_by_key(|n| n.to_lowercase());
    v
}

pub fn now(store: &Store) -> Option<String> {
    store.get("shell", SEC).filter(|n| !n.is_empty() && look_of(n).is_file())
}

pub fn apps(name: &str) -> Vec<String> {
    list_of(name).get(SEC, "apps").map(|a| a.split('|').filter(|p| !p.is_empty()).map(str::to_string).collect()).unwrap_or_default()
}

fn set_apps(name: &str, v: &[String]) -> bool {
    list_of(name).set(SEC, "apps", Some(&v.join("|")))
}

/// Keeps the desktop as it is now under this name.
fn save(th: &themes::Theme, name: &str) -> bool {
    let _ = std::fs::create_dir_all(folder());
    let p = look_of(name);
    let new = p.with_extension("new");
    if std::fs::write(&new, themes::write(th)).and_then(|()| std::fs::rename(&new, &p)).is_err() {
        return false;
    }
    let l = list_of(name);
    let kind = super::live_choice_state(LiveChoiceId::BackgroundType).to_string();
    l.set(SEC, "background", Some(&kind)) && l.set(SEC, "picture", win_bg::current_picture().as_deref())
}

/// Go to another one. What was changed in the one before is kept in it.
pub fn go(store: &Store, name: &str) -> Result<String, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let was = now(store);
    if was.as_deref() == Some(name) {
        return Ok(String::new());
    }
    let text = std::fs::read_to_string(look_of(name)).map_err(|_| "This workspace no longer exists".to_string())?;
    let th = themes::read(&text).ok_or("This workspace is damaged. Nothing was changed")?;
    if let Some(w) = &was {
        if !save(&themes::current(store, w, false), w) {
            return Err("The workspace you are in could not be saved, so nothing was changed".into());
        }
    }
    if !themes::put(store, &th, |_| true) || !store.set("shell", SEC, Some(name)) {
        return Err(format!("Could not write {}", store.ini.display()));
    }
    let l = list_of(name);
    let kind: usize = l.get(SEC, "background").and_then(|k| k.parse().ok()).unwrap_or(0);
    let picture = l.get(SEC, "picture").filter(|p| std::path::Path::new(p).is_file());
    match picture {
        Some(p) if kind == 0 => {
            if win_bg::current_picture().as_deref() != Some(p.as_str()) {
                win_bg::use_picture(&p);
            }
        }
        _ if kind != 0 && super::live_choice_state(LiveChoiceId::BackgroundType) != kind => {
            super::set_live_choice(LiveChoiceId::BackgroundType, kind);
        }
        _ => {}
    }
    if l.get(SEC, "open").as_deref() != Some("0") {
        for p in apps(name) {
            let exe = p.rsplit('\\').next().unwrap_or_default().to_string();
            // An app that runs already does not get a second window.
            if !(exe.to_ascii_lowercase().ends_with(".exe") && super::is_process_running(&exe)) {
                super::open(&p);
            }
        }
    }
    crate::log::log("workspace: changed");
    Ok(format!("Workspace: {name}"))
}

/// The next one by name, for a shortcut.
pub fn next(store: &Store) -> Option<Result<String, String>> {
    let all = names();
    let at = now(store).and_then(|n| all.iter().position(|a| *a == n));
    let to = all.get(at.map_or(0, |a| (a + 1) % all.len().max(1)))?;
    (all.len() > 1 || at.is_none()).then(|| go(store, to))
}

/// What the taskbar shall say when it reads the settings again.
static SAID: Mutex<Option<String>> = Mutex::new(None);

pub fn said() -> Option<String> {
    SAID.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// For the taskbar, which does not wait: files are read and the background is changed. None = the next one.
pub fn go_beside(name: Option<String>) {
    let work = move || {
        let store = Store::new();
        let r = match name {
            Some(n) => go(&store, &n),
            None => next(&store).unwrap_or_else(|| Err("Add workspaces in Settings first".into())),
        };
        let msg = r.unwrap_or_else(|e| e);
        if !msg.is_empty() {
            crate::reg::set_string(crate::reg::OUR_KEY, "SpaceSaid", &msg);
            *SAID.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg);
        }
        super::notify_shell();
    };
    let _ = std::thread::Builder::new().name("workspace".into()).stack_size(512 * 1024).spawn(work);
}

/// A new one and go there. `colors`: the theme its colors come from, "" = as now. The first one also keeps today's
/// desktop, so that there is a way back.
pub fn add(store: &Store, name: &str, colors: &str) -> Result<String, String> {
    let name = themes::file_name(name);
    let all = names();
    if all.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
        return Err("There is already a workspace with this name".into());
    }
    if all.len() + 1 >= MOST {
        return Err("There is no room for more workspaces. Delete one first".into());
    }
    let failed = || Err("The workspace could not be saved".to_string());
    if now(store).is_none() {
        let mut mine = crate::lang::tr("My desktop").into_owned();
        while all.contains(&mine) || mine.eq_ignore_ascii_case(&name) {
            mine.push('+');
        }
        let mine = themes::file_name(&mine);
        if !save(&themes::current(store, &mine, false), &mine) || !store.set("shell", SEC, Some(&mine)) {
            return failed();
        }
    }
    let mut th = themes::current(store, &name, false);
    if !colors.is_empty() {
        themes::take_colors(&mut th, colors);
    }
    if !save(&th, &name) {
        return failed();
    }
    go(store, &name)
}

pub fn rename(store: &Store, new: &str) -> Result<String, String> {
    let Some(old) = now(store) else { return Ok(String::new()) };
    let new = themes::file_name(new);
    if new == old {
        return Ok(String::new());
    }
    if names().iter().any(|n| n.eq_ignore_ascii_case(&new) && !n.eq_ignore_ascii_case(&old)) {
        return Err("There is already a workspace with this name".into());
    }
    let failed = |_| "The workspace could not be renamed".to_string();
    std::fs::rename(list_of(&old).ini, list_of(&new).ini).map_err(failed)?;
    if let Err(e) = std::fs::rename(look_of(&old), look_of(&new)) {
        let _ = std::fs::rename(list_of(&new).ini, list_of(&old).ini);
        return Err(failed(e));
    }
    store.set("shell", SEC, Some(&new));
    Ok(format!("Workspace: {new}"))
}

/// Not the one you are in: something has to be there.
pub fn delete(store: &Store, name: &str) -> bool {
    now(store).as_deref() != Some(name) && std::fs::remove_file(look_of(name)).is_ok() && {
        let _ = std::fs::remove_file(list_of(name).ini);
        true
    }
}

pub fn add_app(name: &str, path: &str) -> bool {
    let mut v = apps(name);
    if v.len() >= MOST_APPS || path.contains('|') || v.iter().any(|p| p.eq_ignore_ascii_case(path)) {
        return false;
    }
    v.push(path.into());
    set_apps(name, &v)
}

pub fn remove_app(name: &str, i: usize) -> bool {
    let mut v = apps(name);
    if i < v.len() {
        v.remove(i);
    }
    set_apps(name, &v)
}

pub fn opens_apps(name: &str) -> bool {
    list_of(name).get(SEC, "open").as_deref() != Some("0")
}

pub fn set_opens_apps(name: &str, on: bool) {
    list_of(name).set(SEC, "open", Some(if on { "1" } else { "0" }));
}

/// Rows of Settings > Workspaces.
pub fn items() -> Vec<Item> {
    const ALL: &str = "Your workspaces";
    const HERE: &str = "The one you are in";
    const NEW: &str = "Add one";
    let store = Store::new();
    let (all, here) = (names(), now(&store));
    let mut v = Vec::new();
    for (i, n) in all.iter().enumerate() {
        let is = here.as_ref() == Some(n);
        v.push(act(Act::SpaceGo(if is { HERE_NOW } else { i }), keep(n), if is { "You are here" } else { "" }).i(if is { '\u{E73E}' } else { '\u{E7C4}' }).g(ALL));
    }
    if let Some(n) = &here {
        v.push(act(Act::SpaceApp, "Apps that open with it", "Each time you go to this workspace. Those that run already stay as they are").i('\u{E710}').g(HERE));
        for (i, p) in apps(n).iter().enumerate() {
            let short = p.rsplit('\\').next().unwrap_or(p);
            let short = short.rsplit_once('.').map_or(short, |s| s.0);
            v.push(act(Act::SpaceAppRemove(i), keep(short), "Opens with this workspace").i('\u{E71D}').g(HERE));
        }
        if !apps(n).is_empty() {
            v.push(act(Act::SpaceOpens, "Open its apps", if opens_apps(n) { "On" } else { "Off" }).i('\u{E768}').g(HERE));
        }
        v.push(act(Act::SpaceName, "Rename it", "").i('\u{E8AC}').g(HERE));
    }
    for (i, (name, _, about)) in READY.iter().enumerate() {
        if !all.iter().any(|n| n.eq_ignore_ascii_case(&themes::file_name(&crate::lang::tr(name)))) {
            v.push(act(Act::SpaceReady(i), name, about).i('\u{E710}').g(NEW));
        }
    }
    v.push(act(Act::SpaceNew, "One of your own", "Starts as your desktop is now. Change the look, background, widgets, and taskbar as you like").i('\u{E70F}').g(NEW));
    if all.len() > 1 {
        v.push(act(Act::SpaceDelete, "Delete a workspace", "The one you are in stays").i('\u{E74D}').g(NEW));
    }
    v
}
