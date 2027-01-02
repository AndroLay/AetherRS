//! Tabs and files: activate, open, save, close, session and autosave. Notes are kept automatically like in Notepad:
//! files are written to disk, an Untitled to its backup.

use std::path::{Path, PathBuf};

use crate::notepad::app::{kept, norm, pristine, App, Tab};
use crate::notepad::doc::Doc;
use crate::notepad::recent;
use crate::notepad::store::{self, Origin};

/// What the close question needs to know about a tab.
pub enum Peek {
    Gone,
    Doc { untitled: bool, ask: bool, title: String },
}

impl App {
    /// Makes tab `i` active.
    pub fn activate(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.active = i;
        self.tab_follow = true;
        self.diff = None;
        self.pcache = None;
        self.find.close();
        self.pill_focus = false;
        self.drag = crate::notepad::app::Drag::None;
        self.follow = true;
        self.relayout();
        self.inval();
    }

    /// Ctrl+Tab and Ctrl+Shift+Tab.
    pub fn step_tab(&mut self, back: bool) {
        let n = self.tabs.len();
        if n > 1 {
            let i = if back { (self.active + n - 1) % n } else { (self.active + 1) % n };
            self.activate(i);
        }
    }

    fn untitled(&self) -> Doc {
        Doc::untitled(store::new_backup_path(&self.dir))
    }

    /// A new Untitled tab. On the welcome screen the empty document that is there opens in the editor (like the "New
    /// Document" card), without another tab.
    pub fn new_untitled(&mut self) {
        if self.is_welcome() {
            if let Some(d) = self.doc_mut() {
                d.typed = true;
            }
            self.relayout();
            self.inval();
            return;
        }
        let d = self.untitled();
        self.tabs.push(Tab::Doc(d));
        self.activate(self.tabs.len() - 1);
    }

    /// Opens the Settings pop-up over the window. Doesn't add a tab.
    pub fn open_settings(&mut self) {
        self.settings_open = true;
        self.settings_q.clear();
        self.settings_scroll = 0;
        self.settings_sel = 0;
        self.inval();
    }

    /// Adds a document. An active welcome screen is replaced.
    fn insert_doc(&mut self, d: Doc) {
        if self.is_welcome() {
            let a = self.active;
            self.tabs[a] = Tab::Doc(d);
            self.activate(a);
        } else {
            self.tabs.push(Tab::Doc(d));
            self.activate(self.tabs.len() - 1);
        }
    }

    /// Removes a tab without asking. The backup of an Untitled is deleted too.
    pub fn remove_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        let Tab::Doc(mut d) = self.tabs.remove(i);
        d.drop_backup();
        if self.tabs.is_empty() {
            let d = self.untitled();
            self.tabs.push(Tab::Doc(d));
        }
        let mut a = self.active;
        if a > i || a >= self.tabs.len() {
            a = a.saturating_sub(1);
        }
        self.activate(a.min(self.tabs.len() - 1));
        let _ = self.persist_all();
    }

    /// Opens a file, or goes to the tab that has it open.
    pub fn open_file(&mut self, path: &Path) -> Result<(), String> {
        let p = norm(path);
        if let Some(i) = self.tab_index(&p) {
            self.activate(i);
            return Ok(());
        }
        let d = Doc::open(&p).map_err(|e| format!("Could not open {}\n\n{}", p.display(), e))?;
        recent::remember(&mut self.recent, &p);
        self.insert_doc(d);
        let _ = self.persist_all();
        Ok(())
    }

    /// Restores the session (or shows the welcome screen), then opens the files from the arguments. Gives an error
    /// message.
    pub fn startup(&mut self, args: Vec<PathBuf>) -> Vec<String> {
        if let Some((act, list)) = store::load_session(&self.dir) {
            for o in list {
                let d = match o {
                    (Origin::File(p), Some(k)) => Doc::open_kept(&p, &k),
                    (Origin::File(p), None) => Doc::open(&p).ok(),
                    (Origin::Untitled(p), _) => Doc::restore(p),
                };
                if let Some(d) = d {
                    self.tabs.push(Tab::Doc(d));
                }
            }
            self.active = act.min(self.tabs.len().saturating_sub(1));
        }
        if self.tabs.is_empty() {
            let d = self.untitled();
            self.tabs.push(Tab::Doc(d));
            self.active = 0;
        }
        let errs = args.iter().filter_map(|a| self.open_file(a).err()).collect();
        self.activate(self.active);
        errs
    }

    /// Writes every document that needs it, then the session. Unchanged files and the welcome screen are skipped.
    pub fn persist_all(&mut self) -> Result<(), String> {
        let mut errs = Vec::new();
        let mut items = Vec::new();
        let mut act = 0;
        for (i, t) in self.tabs.iter_mut().enumerate() {
            let Tab::Doc(d) = t;
            if pristine(d) {
                continue;
            }
            if !kept(d) {
                d.drop_backup();
                continue;
            }
            let theirs = self.cfg.autosave_files && d.dirty() && d.changed_on_disk();
            let r = match d.origin {
                // The file changes when the user saves, unless saving while typing is switched on.
                Origin::File(_) if !self.cfg.autosave_files => d.keep_changes(&self.dir),
                Origin::File(_) if !d.dirty() => Ok(()),
                // Somebody else changed it: keep both, and ask when the user saves.
                Origin::File(_) if theirs => d.keep_changes(&self.dir),
                Origin::Untitled(_) if d.saved_ver == d.buf.ver && d.path().exists() => Ok(()),
                _ => d.persist(),
            };
            if let Err(e) = r {
                errs.push(format!("{}: {}", d.title(), e));
            }
            if i == self.active {
                act = items.len();
            }
            items.push((d.origin.clone(), d.keep.as_ref().map(|k| k.0.clone())));
        }
        store::save_session(&self.dir, act, &items);
        let trouble = errs.join("\n");
        if trouble != self.trouble && !trouble.is_empty() {
            crate::log::log(&format!("notepad: not saved: {trouble}"));
        }
        self.trouble.clone_from(&trouble);
        if trouble.is_empty() { Ok(()) } else { Err(trouble) }
    }

    /// Files that changed on disk are read again, unless there are unsaved changes: then saving asks.
    pub fn look_at_files(&mut self) {
        let mut any = false;
        for t in &mut self.tabs {
            let Tab::Doc(d) = t;
            if !d.dirty() && d.changed_on_disk() {
                any |= d.load_again().is_ok();
            }
        }
        if any {
            self.pcache = None;
            self.refresh_diff();
            self.relayout();
            self.inval();
        }
    }

    /// Timer autosave.
    pub fn autosave(&mut self) {
        let _ = self.persist_all();
        self.inval();
    }

    /// Saves the file of tab `i` to its path.
    pub fn save_file(&mut self, i: usize) -> Result<(), String> {
        if let Some(Tab::Doc(d)) = self.tabs.get_mut(i) {
            if d.file().is_some() {
                d.persist().map_err(|e| format!("Could not save {}\n\n{}", d.title(), e))?;
            }
        }
        self.inval();
        Ok(())
    }

    /// Save As for tab `i`. Refuses a path that is open in another tab.
    pub fn save_as(&mut self, i: usize, path: PathBuf) -> Result<(), String> {
        let p = norm(&path);
        if self.tab_index(&p).is_some_and(|j| j != i) {
            return Err("That file is already open in another tab.".to_string());
        }
        let Some(Tab::Doc(d)) = self.tabs.get_mut(i) else { return Ok(()) };
        d.save_as(p.clone()).map_err(|e| format!("Could not save {}\n\n{}", p.display(), e))?;
        recent::remember(&mut self.recent, &p);
        let _ = self.persist_all();
        self.pcache = None;
        self.inval();
        Ok(())
    }

    /// What the close question needs to know about tab `i`.
    pub fn peek(&self, i: usize) -> Peek {
        match self.tabs.get(i) {
            None => Peek::Gone,
            Some(Tab::Doc(d)) => Peek::Doc {
                untitled: d.file().is_none(),
                ask: d.dirty(),
                title: d.title(),
            },
        }
    }
}
