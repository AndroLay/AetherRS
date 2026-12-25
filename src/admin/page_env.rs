//! The page for environment variables: those of the user and of the whole PC, the folders of `PATH` one by one, and which
//! developer tools Windows finds. Changes go through the registry steps of the Registry Editor, so each has a backup and
//! can be taken back.

use super::data::RegRoot;
use super::registry::{self as rg, History, Raw, Step};
use super::ui::{Ask, News, Tool, Ui};
use super::{rgba, Rect};
use crate::envs::{self, Trouble};
use std::collections::HashMap;
use std::path::PathBuf;

const ROWS: u32 = 1000;
const MINE: u32 = 1;
const PC: u32 = 2;
const TOOLS: u32 = 3;
const UNDO: u32 = 10;
const REDO: u32 = 11;
const NEW: u32 = 12;
const NEW_VALUE: u32 = 13;
const CHANGE: u32 = 14;
const DELETE: u32 = 15;
const COPY: u32 = 16;
const FOLDERS: u32 = 17;
const BACK: u32 = 18;
const ADD: u32 = 20;
const EDIT: u32 = 21;
const HIGHER: u32 = 22;
const LOWER: u32 = 23;
const REMOVE: u32 = 24;
const TIDY: u32 = 25;
const SHOW: u32 = 26;
const BROWSE_ADD: u32 = 27;
const REVEAL: u32 = 28;
const CONFIRM_SYS_CHANGE: u32 = 29;
const ADMIN: u32 = 30;
const SAVE: u32 = 31;
/// Longer than this no variable may be.
const LONGEST: usize = 32_000;

const USER_KEY: &str = "Environment";
const PC_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Show {
    #[default]
    Mine,
    Pc,
    /// The folders of the chosen variable.
    Folders,
    Tools,
}

/// A tool and every place it is found in, the one Windows takes first.
type Found = (&'static str, &'static str, Vec<PathBuf>);

#[derive(Default)]
pub struct Page {
    show: Show,
    /// Whose variables are shown, also while their folders are.
    pc: bool,
    vars: Vec<(String, Raw)>,
    chosen: Option<usize>,
    /// The folders of the chosen variable, what is wrong with them, and the chosen one.
    folders: Vec<String>,
    troubles: Vec<Option<Trouble>>,
    folder: Option<usize>,
    tools: Vec<Found>,
    history: History,
    fresh: String,
    pending_sys_val: Option<(String, String)>,
    reveal_secret: bool,
    find: String,
    said: String,
    denied: bool,
}

/// Core Windows system variables whose accidental corruption can break shells or programs.
fn is_critical_sys(name: &str) -> bool {
    [
        "path",
        "pathext",
        "systemroot",
        "windir",
        "comspec",
        "temp",
        "tmp",
        "os",
        "processor_architecture",
        "systemdrive",
        "programfiles",
    ]
    .iter()
    .any(|k| name.eq_ignore_ascii_case(k))
}

fn text((_, b): &Raw) -> String {
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&u).trim_end_matches('\0').to_string()
}

/// With `%` in it, Windows has to put the other variables in place.
fn raw(s: &str) -> Raw {
    (if s.contains('%') { 2 } else { 1 }, s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect())
}

fn all(pc: bool) -> Vec<(String, Raw)> {
    let (root, key) = place(pc);
    let mut v: Vec<(String, Raw)> =
        rg::names(root, key).map(|n| n.1).unwrap_or_default().into_iter().filter_map(|n| rg::get(root, key, &n).ok().flatten().filter(|r| matches!(r.0, 1 | 2)).map(|r| (n, r))).collect();
    v.sort_by_key(|x| x.0.to_lowercase());
    v
}

fn place(pc: bool) -> (RegRoot, &'static str) {
    if pc { (RegRoot::Hklm, PC_KEY) } else { (RegRoot::Hkcu, USER_KEY) }
}

fn value(vars: &[(String, Raw)], name: &str) -> String {
    vars.iter().find(|v| v.0.eq_ignore_ascii_case(name)).map(|v| text(&v.1)).unwrap_or_default()
}

/// Is this a list of folders?
fn is_list(name: &str, value: &str) -> bool {
    name.eq_ignore_ascii_case("path") || name.eq_ignore_ascii_case("psmodulepath") || value.contains(';') && value.contains('\\')
}

/// Keys for services are often kept in variables. Somebody may be looking at the screen, so the list doesn't show them.
fn is_secret(name: &str) -> bool {
    let n = name.to_uppercase();
    ["TOKEN", "SECRET", "PASSWORD", "PASSWD", "APIKEY", "CREDENTIAL"].iter().any(|w| n.contains(w)) || n.split('_').any(|w| w == "KEY" || w == "PAT" || w == "PWD")
}

fn both() -> HashMap<String, String> {
    all(true).into_iter().chain(all(false)).map(|(n, r)| (n.to_uppercase(), text(&r))).collect()
}

fn there(p: &str) -> bool {
    std::path::Path::new(p).is_dir()
}

/// Windows looks into the folders of the PC first, then into those of the user.
fn find_tools() -> Vec<Found> {
    let (pc, mine, vars) = (all(true), all(false), both());
    let look = envs::lookup(&vars);
    let dirs: Vec<PathBuf> = [&pc, &mine].into_iter().flat_map(|v| envs::split(&value(v, "path"))).map(|p| PathBuf::from(envs::expand(&p, &look))).collect();
    let ends = value(&pc, "pathext");
    let ends: Vec<String> = if ends.is_empty() { vec![".exe".into(), ".cmd".into(), ".bat".into()] } else { envs::split(&ends).iter().map(|e| e.to_lowercase()).collect() };
    envs::TOOLS.iter().map(|(n, label)| (*n, *label, envs::places_of(n, &dirs, &ends))).filter(|t| !t.2.is_empty()).collect()
}

impl Page {
    fn read(&mut self) {
        self.vars = all(self.pc);
        self.chosen = self.chosen.filter(|c| *c < self.vars.len());
        if self.show == Show::Folders {
            self.read_folders();
        }
        if self.show == Show::Tools {
            self.tools = find_tools();
        }
    }

    fn read_folders(&mut self) {
        let Some((n, r)) = self.chosen.and_then(|c| self.vars.get(c)) else {
            self.show = if self.pc { Show::Pc } else { Show::Mine };
            return;
        };
        let vars = both();
        let look = envs::lookup(&vars);
        // The user's folders come after those of the PC.
        let before = if !self.pc && n.eq_ignore_ascii_case("path") { envs::split(&value(&all(true), "path")) } else { Vec::new() };
        self.folders = envs::split(&text(r));
        self.troubles = envs::check(&self.folders, &before, &look, &there);
        self.folder = self.folder.filter(|f| *f < self.folders.len());
    }

    fn shown(&self) -> Vec<usize> {
        let f = self.find.to_lowercase();
        (0..self.vars.len()).filter(|i| f.is_empty() || self.vars[*i].0.to_lowercase().contains(&f) || text(&self.vars[*i].1).to_lowercase().contains(&f)).collect()
    }

    /// Change or delete a variable. The backup comes first; then all programs hear of it.
    fn put(&mut self, name: &str, to: Option<&str>, said: &str) {
        if to.is_some_and(|t| t.encode_utf16().count() > LONGEST) {
            self.said = "This is longer than Windows allows".into();
            return;
        }
        let (root, key) = place(self.pc);
        let r = Step::value(root, key, name, to.map(raw)).and_then(|s| self.history.take(s, &rg::backup_dir()));
        self.after(r, said);
        self.chosen = self.vars.iter().position(|v| v.0.eq_ignore_ascii_case(name));
        if self.show == Show::Folders {
            self.read_folders();
        }
    }

    fn after(&mut self, r: Result<(), String>, said: &str) {
        if r.is_ok() {
            envs::refresh();
            envs::announce();
        }
        self.denied = matches!(&r, Err(e) if e.contains("administrator"));
        self.said = r.map_or_else(|e| e, |()| said.to_string());
        self.read();
    }

    fn put_folders(&mut self, parts: &[String]) {
        if let Some(n) = self.chosen.and_then(|c| self.vars.get(c)).map(|v| v.0.clone()) {
            // An empty PATH of the user is simply none.
            let v = envs::join(parts);
            self.put(&n, Some(&v), "Changed. Terminals that are open have to be opened again.");
        }
    }

    fn troubled(&self) -> usize {
        self.troubles.iter().flatten().count()
    }
}

impl Tool for Page {
    fn open(&mut self, _: News) {
        if std::env::args().any(|a| a.eq_ignore_ascii_case("--pc")) {
            (self.show, self.pc) = (Show::Pc, true);
        }
        self.read();
    }

    fn paint(&mut self, ui: &mut Ui, r: Rect) {
        let mut b = vec![
            ("User variables", MINE, matches!(self.show, Show::Mine) || self.show == Show::Folders && !self.pc),
            ("System variables", PC, matches!(self.show, Show::Pc) || self.show == Show::Folders && self.pc),
            ("Developer tools", TOOLS, self.show == Show::Tools),
        ];
        if self.history.can_undo() {
            b.push(("Undo", UNDO, false));
        }
        if self.history.can_redo() {
            b.push(("Redo", REDO, false));
        }
        let mut y = ui.buttons(r.left, r.right, r.top, &b);
        if matches!(self.show, Show::Mine | Show::Pc) {
            ui.find(r.left, r.right, y, "Type to search names and values");
            y += 38.0;
        }
        let split = r.left + ((r.right - r.left) * 0.52).max(260.0);
        let list = Rect { left: r.left, top: y, right: split - 8.0, bottom: r.bottom };
        let (blue, amber, green) = (rgba(86, 140, 226, 1.0), rgba(226, 150, 60, 1.0), rgba(76, 175, 120, 1.0));
        ui.c.set_clip(Some(list));
        match self.show {
            Show::Mine | Show::Pc => {
                let l = self.shown();
                if l.is_empty() {
                    ui.note(list, "Nothing found");
                }
                let at = self.chosen.and_then(|c| l.iter().position(|i| *i == c));
                for (n, q) in ui.rows(list, l.len(), at, ROWS) {
                    let (name, r) = &self.vars[l[n]];
                    let v = text(r);
                    let more = if is_list(name, &v) { format!("{}", envs::split(&v).len()) } else { String::new() };
                    let v = if is_secret(name) { "\u{2022}".repeat(8) } else { v.chars().take(160).collect() };
                    ui.two(q, blue, name, &v, &more, true);
                }
            }
            Show::Folders => {
                if self.folders.is_empty() {
                    ui.note(list, "No folders yet");
                }
                for (n, q) in ui.rows(list, self.folders.len(), self.folder, ROWS) {
                    let t = self.troubles.get(n).copied().flatten();
                    let label = match t {
                        Some(Trouble::Missing) => "Not there",
                        Some(Trouble::Twice) => "Twice",
                        None => "",
                    };
                    ui.two(q, if t.is_some() { amber } else { green }, &format!("{}  {}", n + 1, self.folders[n]), "", label, true);
                }
            }
            Show::Tools => {
                if self.tools.is_empty() {
                    ui.note(list, "Windows finds none of the usual tools");
                }
                for (n, q) in ui.rows(list, self.tools.len(), self.chosen, ROWS) {
                    let (name, label, at) = &self.tools[n];
                    let many = if at.len() > 1 { format!("Places: {}", at.len()) } else { String::new() };
                    ui.two(q, if at.len() > 1 { amber } else { green }, &format!("{label}  ({name})"), &at[0].to_string_lossy(), &many, true);
                }
            }
        }
        ui.c.set_clip(None);

        let mut p = ui.page(Rect { left: split, top: y, ..r });
        if self.denied {
            p.y = ui.buttons(p.r.left, p.r.right, p.y, &[("Open as administrator", ADMIN, true)]) + 6.0;
        }
        match self.show {
            Show::Mine | Show::Pc => {
                if let Some((n, r)) = self.chosen.and_then(|c| self.vars.get(c)) {
                    let v = text(r);
                    let secret = is_secret(n);
                    ui.title(&mut p, n);
                    let mut b = vec![("Edit", CHANGE, !is_list(n, &v)), ("Copy", COPY, false), ("Delete", DELETE, false)];
                    if is_list(n, &v) {
                        b.insert(0, ("Edit folders", FOLDERS, true));
                    }
                    if secret {
                        b.push((if self.reveal_secret { "Hide value" } else { "Reveal value" }, REVEAL, false));
                    }
                    p.y = ui.buttons(p.r.left, p.r.right, p.y, &b) + 6.0;
                    let shown_val = if secret && !self.reveal_secret {
                        "\u{2022}".repeat(12)
                    } else if is_list(n, &v) {
                        envs::split(&v).join("\n")
                    } else {
                        v
                    };
                    ui.fact(&mut p, "Value", &shown_val, true);
                    p.y += 6.0;
                }
                p.y = ui.buttons(p.r.left, p.r.right, p.y, &[("New variable", NEW, false), ("Save all to a file", SAVE, false)]) + 6.0;
                let who = if self.show == Show::Mine { "User variables apply only to your account and do not require administrator rights. They override System variables of the same name (except PATH, which appends)." } else { "System variables apply to every user on this PC and require administrator rights to change." };
                ui.long(&mut p, who, false);
                ui.long(&mut p, "New programs know a change at once. Terminals that are open have to be opened again. Before every change, what was there is saved, and Undo takes it back.", false);
            }
            Show::Folders => {
                let name = self.chosen.and_then(|c| self.vars.get(c)).map_or("", |v| v.0.as_str());
                ui.title(&mut p, name);
                let mut b = vec![("Add folder", ADD, true), ("Browse folder...", BROWSE_ADD, false), ("Back", BACK, false)];
                if self.troubled() > 0 {
                    b.insert(2, ("Remove what is missing or there twice", TIDY, false));
                }
                p.y = ui.buttons(p.r.left, p.r.right, p.y, &b) + 6.0;
                if let Some(f) = self.folder.and_then(|i| self.folders.get(i)) {
                    ui.fact(&mut p, "Folder", f, true);
                    let vars = both();
                    let full = envs::expand(f, &envs::lookup(&vars));
                    if full != *f {
                        ui.fact(&mut p, "Resolves to", &full, true);
                    }
                    p.y = ui.buttons(p.r.left, p.r.right, p.y, &[("Move Up", HIGHER, false), ("Move Down", LOWER, false), ("Edit", EDIT, false), ("Open folder", SHOW, false), ("Remove", REMOVE, false)]) + 6.0;
                }
                ui.long(&mut p, "Windows looks from top to bottom and takes the first program it finds. The folders of the PC come before yours.", false);
            }
            Show::Tools => {
                if let Some((_, label, at)) = self.chosen.and_then(|c| self.tools.get(c)) {
                    ui.title(&mut p, label);
                    for (i, f) in at.iter().enumerate() {
                        let what = if i > 0 { "Also there, but not used" } else if envs::is_store_link(f) { "Used: a link of the Microsoft Store" } else { "Windows uses this one" };
                        let v = crate::taskmgr::model::version_field(&f.to_string_lossy(), "ProductVersion").map_or_else(|| f.to_string_lossy().into_owned(), |v| format!("{}\n{v}", f.display()));
                        ui.fact(&mut p, what, &v, true);
                    }
                    p.y = ui.buttons(p.r.left, p.r.right, p.y, &[("Show", SHOW, false), ("Copy", COPY, false)]) + 6.0;
                    if at.len() > 1 {
                        ui.long(&mut p, "To use another one, move its folder higher in PATH. The folders of the PC always come before yours.", false);
                    }
                }
                ui.long(&mut p, "Compilers, languages, and tools that Windows finds through PATH. A tool that is installed but not in this list has a folder that is missing in PATH.", false);
            }
        }
        ui.page_end(p);
    }

    fn menu(&self) -> Vec<(&'static str, u32, bool)> {
        match self.show {
            Show::Mine | Show::Pc => {
                let Some((n, r)) = self.chosen.and_then(|c| self.vars.get(c)) else { return Vec::new() };
                let mut m = Vec::new();
                if is_list(n, &text(r)) {
                    m.push(("Edit folders", FOLDERS, true));
                }
                m.extend([("Edit", CHANGE, true), ("Copy", COPY, true), ("Delete", DELETE, true)]);
                m
            }
            Show::Folders => {
                let Some(i) = self.folder else { return Vec::new() };
                vec![
                    ("Move Up", HIGHER, i > 0),
                    ("Move Down", LOWER, i + 1 < self.folders.len()),
                    ("Edit", EDIT, true),
                    ("Open folder", SHOW, true),
                    ("Remove", REMOVE, true),
                ]
            }
            Show::Tools => {
                if self.chosen.is_none() {
                    Vec::new()
                } else {
                    vec![("Open folder", SHOW, true), ("Copy", COPY, true)]
                }
            }
        }
    }

    fn click(&mut self, id: u32) -> Ask {
        let tr = |s: &str| crate::lang::tr(s).into_owned();
        if id >= ROWS {
            let i = (id - ROWS) as usize;
            self.said.clear();
            self.reveal_secret = false;
            match self.show {
                Show::Mine | Show::Pc => self.chosen = self.shown().get(i).copied(),
                Show::Folders => self.folder = Some(i),
                Show::Tools => self.chosen = Some(i),
            }
            return Ask::Nothing;
        }
        let var = self.chosen.and_then(|c| self.vars.get(c)).map(|v| (v.0.clone(), text(&v.1)));
        let folder = self.folder.and_then(|i| self.folders.get(i)).cloned();
        match id {
            MINE | PC | TOOLS => {
                (self.show, self.pc) = match id {
                    MINE => (Show::Mine, false),
                    PC => (Show::Pc, true),
                    _ => (Show::Tools, self.pc),
                };
                (self.chosen, self.folder, self.denied, self.reveal_secret) = (None, None, false, false);
                self.said.clear();
                self.read();
            }
            UNDO => {
                let r = self.history.undo();
                self.after(r, "Taken back");
            }
            REDO => {
                let r = self.history.redo();
                self.after(r, "Done again");
            }
            NEW => return Ask::Text(tr("New variable"), tr("Its name:"), String::new(), NEW),
            CHANGE => {
                if let Some((n, v)) = var {
                    return Ask::Text(n, tr("New contents:"), v, CHANGE);
                }
            }
            DELETE => {
                if let Some((n, _)) = var {
                    let msg = if self.pc && is_critical_sys(&n) {
                        tr("This is a core Windows system variable. Deleting it may prevent Windows or programs from starting. Undo brings it back.")
                    } else {
                        tr("Programs that need it may stop working. Undo brings it back.")
                    };
                    return Ask::Sure(format!("{}: {n}", tr("Delete")), msg, DELETE);
                }
            }
            REVEAL => self.reveal_secret = !self.reveal_secret,
            BROWSE_ADD => return Ask::PickFolder(BROWSE_ADD),
            COPY => {
                let tool = (self.show == Show::Tools).then(|| self.chosen.and_then(|c| self.tools.get(c)).map(|t| t.2[0].to_string_lossy().into_owned())).flatten();
                return tool.or(var.map(|v| v.1)).map_or(Ask::Nothing, Ask::Copy);
            }
            FOLDERS => {
                self.show = Show::Folders;
                self.folder = None;
                self.read_folders();
            }
            BACK => self.show = if self.pc { Show::Pc } else { Show::Mine },
            ADD => return Ask::Text(tr("Add a folder"), tr("Its path:"), String::new(), ADD),
            EDIT => {
                if let Some(f) = folder {
                    return Ask::Text(tr("Folder"), tr("Its path:"), f, EDIT);
                }
            }
            HIGHER | LOWER => {
                if let Some(i) = self.folder {
                    let to = if id == HIGHER { i.checked_sub(1) } else { Some(i + 1).filter(|t| *t < self.folders.len()) };
                    if let Some(to) = to {
                        let mut l = self.folders.clone();
                        l.swap(i, to);
                        self.put_folders(&l);
                        self.folder = Some(to);
                    }
                }
            }
            REMOVE => {
                if let Some(i) = self.folder {
                    let mut l = self.folders.clone();
                    l.remove(i);
                    self.put_folders(&l);
                    self.folder = None;
                }
            }
            TIDY => {
                let l: Vec<String> = self.folders.iter().zip(&self.troubles).filter(|(_, t)| t.is_none()).map(|(f, _)| f.clone()).collect();
                self.put_folders(&l);
                self.folder = None;
            }
            SHOW => {
                let tool = (self.show == Show::Tools).then(|| self.chosen.and_then(|c| self.tools.get(c)).map(|t| t.2[0].clone())).flatten();
                let vars = both();
                let dir = folder.map(|f| PathBuf::from(envs::expand(&f, &envs::lookup(&vars)))).filter(|d| d.is_dir());
                return match tool.or(dir) {
                    Some(p) => Ask::Show(p),
                    None => {
                        self.said = "This folder is not there".into();
                        Ask::Nothing
                    }
                };
            }
            ADMIN => return Ask::Admin,
            SAVE => {
                let (root, key) = place(self.pc);
                match rg::export(root, key) {
                    Ok(t) => return Ask::Save(if self.pc { "Variables of the PC.reg" } else { "My variables.reg" }.into(), t),
                    Err(e) => self.said = e,
                }
            }
            _ => {}
        }
        Ask::Nothing
    }

    fn answer(&mut self, id: u32, typed: &str) -> Ask {
        let tr = |s: &str| crate::lang::tr(s).into_owned();
        let name = self.chosen.and_then(|c| self.vars.get(c)).map(|v| v.0.clone());
        match id {
            NEW => {
                let n = typed.trim();
                if n.is_empty() || n.contains(['=', '%']) {
                    self.said = "A name can't be empty and can't have % or an equals sign in it".into();
                } else if self.vars.iter().any(|v| v.0.eq_ignore_ascii_case(n)) {
                    self.said = "There is already a variable with this name".into();
                } else {
                    self.fresh = n.to_string();
                    return Ask::Text(n.to_string(), tr("New contents:"), String::new(), NEW_VALUE);
                }
            }
            NEW_VALUE => {
                let n = std::mem::take(&mut self.fresh);
                self.put(&n, Some(typed.trim()), "Made. Undo takes it back.");
            }
            CHANGE => {
                if let Some(n) = name {
                    let val = typed.trim().to_string();
                    if self.pc && is_critical_sys(&n) {
                        self.pending_sys_val = Some((n.clone(), val));
                        return Ask::Sure(
                            format!("{}: {n}", tr("Edit")),
                            tr("This is a core Windows system variable. Changing it affects all users and programs. Undo takes it back."),
                            CONFIRM_SYS_CHANGE,
                        );
                    }
                    self.put(&n, Some(&val), "Changed. Terminals that are open have to be opened again.");
                }
            }
            CONFIRM_SYS_CHANGE => {
                if let Some((n, val)) = self.pending_sys_val.take() {
                    self.put(&n, Some(&val), "Changed. Terminals that are open have to be opened again.");
                }
            }
            DELETE => {
                if let Some(n) = name {
                    self.put(&n, None, "Deleted. Undo brings it back.");
                    self.chosen = None;
                }
            }
            ADD | EDIT | BROWSE_ADD => {
                let f = typed.trim().trim_matches('"').to_string();
                if f.is_empty() {
                    return Ask::Nothing;
                }
                let mut l = self.folders.clone();
                match self.folder.filter(|i| id == EDIT && *i < l.len()) {
                    Some(i) => l[i] = f,
                    None => l.push(f),
                }
                self.put_folders(&l);
                self.folder = Some(if id == EDIT { self.folder.unwrap_or(0) } else { l.len() - 1 });
            }
            _ => {}
        }
        Ask::Nothing
    }

    fn news(&mut self) {}

    fn typed(&mut self, text: &str) -> bool {
        self.find = text.to_string();
        matches!(self.show, Show::Mine | Show::Pc)
    }

    fn step(&mut self, by: i32) {
        self.reveal_secret = false;
        match self.show {
            Show::Mine | Show::Pc => {
                let l = self.shown();
                if l.is_empty() {
                    return;
                }
                let at = self.chosen.and_then(|c| l.iter().position(|i| *i == c));
                let to = at.map_or(0, |a| (a as i64 + i64::from(by)).clamp(0, l.len() as i64 - 1) as usize);
                self.chosen = Some(l[to]);
            }
            Show::Folders => {
                if self.folders.is_empty() {
                    return;
                }
                let to = self.folder.map_or(0, |a| (a as i64 + i64::from(by)).clamp(0, self.folders.len() as i64 - 1) as usize);
                self.folder = Some(to);
            }
            Show::Tools => {
                if self.tools.is_empty() {
                    return;
                }
                let to = self.chosen.map_or(0, |a| (a as i64 + i64::from(by)).clamp(0, self.tools.len() as i64 - 1) as usize);
                self.chosen = Some(to);
            }
        }
    }

    fn list(&self) -> String {
        format!("{} {} {:?}", self.show as u8, self.pc, if self.show == Show::Folders { self.chosen } else { None })
    }

    fn status(&self) -> String {
        if !self.said.is_empty() {
            return self.said.clone();
        }
        match self.show {
            Show::Folders if self.troubled() > 0 => format!("Folders: {}, with a problem: {}", self.folders.len(), self.troubled()),
            Show::Folders => format!("Folders: {}", self.folders.len()),
            Show::Tools => format!("Tools found: {}", self.tools.len()),
            _ => format!("Variables: {}", self.vars.len()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_keep_their_kind() {
        assert_eq!(raw(r"%JAVA_HOME%\bin").0, 2);
        assert_eq!((raw("1").0, text(&raw("ünï"))), (1, "ünï".to_string()));
        assert!(is_secret("OPENAI_API_KEY") && is_secret("github_token") && !is_secret("KEYBOARD") && !is_secret("PATH"));
        assert!(is_list("Path", "") && is_list("LIB", r"C:\a;D:\b") && !is_list("PATHEXT", ".EXE;.CMD") && !is_list("JAVA_HOME", r"C:\jdk"));
    }
}
