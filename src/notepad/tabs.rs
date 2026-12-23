//! Tab dan berkas: aktivasi, buka, simpan, tutup, sesi, dan autosave.
//! Semua catatan disimpan otomatis seperti Notepad: berkas ditulis ke disk, Untitled ke cadangan.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use crate::notepad::app::{kept, norm, pristine, App, Tab};
use crate::notepad::doc::Doc;
use crate::notepad::recent;
use crate::notepad::store::{self, Origin};

/// Ringkasan tab untuk keputusan menutup.
pub enum Peek {
    Gone,
    Doc { untitled: bool, ask: bool, title: String },
}

impl App {
    /// Jadikan tab `i` aktif.
    pub fn activate(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.active = i;
        self.diff = None;
        self.pcache = None;
        self.find.close();
        self.pill_focus = false;
        self.drag = crate::notepad::app::Drag::None;
        self.follow = true;
        self.relayout();
        self.inval();
    }

    /// Ctrl+Tab dan Ctrl+Shift+Tab.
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

    /// Tab Untitled baru. Di layar sambutan, dokumen kosong yang ada dibuka sebagai editor
    /// (sama seperti kartu "New Document"), tidak menambah tab lain.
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

    /// Buka pop-up Settings di atas jendela. Tidak membuat tab.
    pub fn open_settings(&mut self) {
        self.settings_open = true;
        self.settings_q.clear();
        self.settings_scroll = 0;
        self.settings_sel = 0;
        self.inval();
    }

    /// Tambah dokumen. Layar sambutan yang aktif diganti di tempat.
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

    /// Hapus tab tanpa bertanya. Cadangan Untitled ikut dihapus.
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

    /// Buka berkas, atau pindah ke tab yang sudah membukanya.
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

    /// Pulihkan sesi (atau layar sambutan), lalu buka berkas dari argumen. Mengembalikan pesan galat.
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

    /// Tulis semua dokumen yang perlu, lalu simpan sesi. Berkas bersih dan sambutan dilewati.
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
            let r = match d.origin {
                // The file changes when the user saves, unless saving while typing is switched on.
                Origin::File(_) if !self.cfg.autosave_files => d.keep_changes(&self.dir),
                Origin::File(_) if !d.dirty() => Ok(()),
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
        if errs.is_empty() {
            Ok(())
        } else {
            Err(errs.join("\n"))
        }
    }

    /// Timer autosave.
    pub fn autosave(&mut self) {
        let _ = self.persist_all();
        self.inval();
    }

    /// Simpan berkas di tab `i` ke path asalnya.
    pub fn save_file(&mut self, i: usize) -> Result<(), String> {
        if let Some(Tab::Doc(d)) = self.tabs.get_mut(i) {
            if d.file().is_some() {
                d.persist().map_err(|e| format!("Could not save {}\n\n{}", d.title(), e))?;
            }
        }
        self.inval();
        Ok(())
    }

    /// Save As untuk tab `i`. Menolak path yang sudah terbuka di tab lain.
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

    /// Ringkasan tab `i` untuk prompt tutup.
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
