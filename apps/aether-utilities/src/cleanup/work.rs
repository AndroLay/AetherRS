//! What runs in the background: reading the drive, and deleting. A thread puts its answer into one of the `_out` fields
//! and posts a message; an answer to an older question is dropped.

use super::*;

impl AppState {
    pub(super) fn start_dev_scan(&mut self, force: bool) {
        if self.dev_loaded && !force {
            return;
        }
        self.dev_loaded = true;
        self.dev_scanning = true;
        self.dev_gen += 1;
        let gen = self.dev_gen;
        let root = self.dev_root.clone();
        let out = Arc::clone(&self.dev_out);
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            let items = devclean::scan_dev_targets(root.as_deref());
            if let Ok(mut g) = out.lock() {
                *g = Some((gen, items));
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_SCAN_DEV, WPARAM(0), LPARAM(0));
            }
        });
    }

    pub(super) fn start_dev_clean(&mut self) {
        if self.cleaning || self.dev_scanning {
            return;
        }
        self.confirm_open = false;
        self.confirm_dev = false;
        self.cleaning = true;
        self.status = if self.dry_run {
            "Simulating cleanup (dry run)...".into()
        } else {
            "Cleaning developer build folders...".into()
        };
        let targets = self.dev_targets.clone();
        let dry = self.dry_run;
        let out = Arc::clone(&self.clean_out);
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            let rep = devclean::clean_dev_targets(&targets, dry);
            if let Ok(mut g) = out.lock() {
                *g = Some(rep);
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_CLEAN_DEV_DONE, WPARAM(0), LPARAM(0));
            }
        });
    }

    pub(super) fn start_apps_scan(&mut self, force: bool) {
        if self.apps_loaded && !force {
            return;
        }
        self.apps_loaded = true;
        self.apps_scanning = true;
        self.apps_gen += 1;
        let gen = self.apps_gen;
        let out = Arc::clone(&self.apps_out);
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            let items = apps_size::scan_installed_apps();
            if let Ok(mut g) = out.lock() {
                *g = Some((gen, items));
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_SCAN_APPS, WPARAM(0), LPARAM(0));
            }
        });
    }

    pub(super) fn start_scan(&mut self) {
        if self.drives.is_empty() {
            return;
        }
        self.scan_gen += 1;
        let gen = self.scan_gen;
        self.scanning = true;
        self.status = SCANNING.into();
        let drive = self.drives[self.drive_idx].clone();
        let sandbox = self.sandbox.clone();
        let cats_out = Arc::clone(&self.cats_out);
        let storage_out = Arc::clone(&self.storage_out);
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            let cats = scan::scan_categories(&drive.root, sandbox.as_deref());
            let temp_bytes: u64 = cats.iter().map(|c| c.bytes).sum();
            if let Ok(mut g) = cats_out.lock() {
                *g = Some(CatsPayload { gen, cats });
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_SCAN_CATS, WPARAM(0), LPARAM(0));
            }
            let buckets = if sandbox.is_some() {
                vec![StorageBucket {
                    name: "Sandbox Temporary & Cache".into(),
                    path: sandbox.clone(),
                    bytes: temp_bytes,
                    rgb: (56, 152, 236),
                }]
            } else {
                scan::scan_storage(&drive, temp_bytes)
            };
            if let Ok(mut g) = storage_out.lock() {
                *g = Some(StoragePayload { gen, buckets });
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_SCAN_STORAGE, WPARAM(0), LPARAM(0));
            }
        });
    }

    pub(super) fn start_clean(&mut self) {
        if self.cleaning || self.scanning {
            return;
        }
        self.confirm_open = false;
        self.cleaning = true;
        self.status = if self.dry_run { "Simulating cleanup (dry run)...".into() } else { "Cleaning selected files...".into() };
        let cats = self.cats.clone();
        let dry = self.dry_run;
        let out = Arc::clone(&self.clean_out);
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            let rep = scan::clean_selected(&cats, dry);
            if let Ok(mut g) = out.lock() {
                *g = Some(rep);
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_CLEAN_DONE, WPARAM(0), LPARAM(0));
            }
        });
    }

    /// Read the chosen drive for the map, unless that has been done. Only when the tab is opened: it takes a while.
    pub(super) fn start_map(&mut self, again: bool) {
        use std::sync::atomic::Ordering::SeqCst;
        let Some(d) = self.drives.get(self.drive_idx) else { return };
        if self.map_drive == Some(self.drive_idx) && !again {
            return;
        }
        self.map_drive = Some(self.drive_idx);
        self.map = None;
        self.map_way.clear();
        (self.big, self.kinds, self.grown) = Default::default();
        (self.same, self.twins, self.twins_busy) = Default::default();
        self.disk.said.clear();
        self.disk.open.clear();
        self.disk.rows = None;
        self.disk.top = 0.0;
        let gen = MAP_GEN.fetch_add(1, SeqCst) + 1;
        let root = self.sandbox.clone().or_else(|| self.disk.folder.clone()).unwrap_or_else(|| PathBuf::from(&d.root));
        let (out, raw) = (Arc::clone(&self.map_out), self.hwnd.0 as usize);
        std::thread::spawn(move || {
            let n = map::read_all(&root, &|| MAP_GEN.load(SeqCst) == gen);
            if MAP_GEN.load(SeqCst) == gen {
                let grown = growth::follow(&root, &n.root);
                if let Ok(mut g) = out.lock() {
                    *g = Some((gen, n, grown));
                }
                // SAFETY: a window that is gone makes the call fail.
                let _ = unsafe { PostMessageW(Some(HWND(raw as *mut _)), WM_MAP, WPARAM(0), LPARAM(0)) };
            }
        });
        // SAFETY: timer of our own window.
        unsafe { SetTimer(Some(self.hwnd), T_MAP, 400, None) };
    }

    /// How much each kind of file takes is known.
    pub(super) fn cats_came(&mut self) {
        let payload = self.cats_out.lock().ok().and_then(|mut g| g.take());
        if let Some(p) = payload {
            if p.gen == self.scan_gen {
                // What was chosen stays chosen; on initial scan keep Recycle Bin unchecked for safety.
                let before = std::mem::replace(&mut self.cats, p.cats);
                for c in &mut self.cats {
                    if let Some(b) = before.iter().find(|b| b.id == c.id) {
                        c.checked = b.checked;
                    } else if let Some(all) = &self.select {
                        c.checked = all.iter().any(|s| s == c.id);
                    } else if c.id.to_ascii_lowercase().contains("recycle") || c.name.to_ascii_lowercase().contains("recycle") {
                        c.checked = false;
                    }
                }
                self.scanning = false;
                if self.status == SCANNING {
                    self.status.clear();
                }
                self.scroll = 0.0;
                self.redraw();
            }
        }
    }

    /// What fills the drive is known.
    pub(super) fn storage_came(&mut self) {
        let payload = self.storage_out.lock().ok().and_then(|mut g| g.take());
        if let Some(p) = payload {
            if p.gen == self.scan_gen {
                self.buckets = p.buckets;
                self.redraw();
            }
        }
    }

    /// The disk was read for the map.
    pub(super) fn map_came(&mut self) {
        // SAFETY: stops a timer of this window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), T_MAP);
        }
        let got = self.map_out.lock().ok().and_then(|mut g| g.take());
        if let Some((_, n, grown)) = got.filter(|g| g.0 == MAP_GEN.load(std::sync::atomic::Ordering::SeqCst)) {
            (self.map, self.big, self.kinds, self.grown, self.same) = (Some(n.root), n.big, n.kinds, grown, n.same);
            self.start_twins();
        }
        self.redraw();
    }

    /// Equal files were found, or moved.
    pub(super) fn twins_came(&mut self) {
        self.twins_news();
        if !self.twins_busy && self.map.is_some() {
            // SAFETY: stops a timer of this window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), T_MAP);
        }
        }
        self.redraw();
    }

    /// The build folders were found.
    pub(super) fn dev_came(&mut self) {
        let payload = self.dev_out.lock().ok().and_then(|mut g| g.take());
        if let Some((gen, items)) = payload {
            if gen == self.dev_gen {
                self.dev_targets = items;
                self.dev_scanning = false;
                self.scroll = 0.0;
                self.redraw();
            }
        }
    }

    /// The installed programs were measured.
    pub(super) fn apps_came(&mut self) {
        let payload = self.apps_out.lock().ok().and_then(|mut g| g.take());
        if let Some((gen, items)) = payload {
            if gen == self.apps_gen {
                self.apps = items;
                self.apps_scanning = false;
                self.scroll = 0.0;
                self.redraw();
            }
        }
    }

    /// The chosen build folders are gone.
    pub(super) fn dev_cleaned(&mut self) {
        self.cleaning = false;
        let rep = self.clean_out.lock().ok().and_then(|mut g| g.take());
        if let Some(r) = rep {
            let prefix = if r.dry_run { "Dry run complete: would free" } else { "Freed" };
            let skip = if r.skipped_files > 0 { format!(" ({} in-use skipped)", view::fmt_count(r.skipped_files)) } else { String::new() };
            self.status = format!("{prefix} {} ({} items){skip}", scan::fmt_bytes(r.freed_bytes), view::fmt_count(r.deleted_files));
        }
        self.drives = scan::list_drives();
        if self.drive_idx >= self.drives.len() {
            self.drive_idx = 0;
        }
        if !self.dry_run {
            let said = std::mem::take(&mut self.status);
            self.start_dev_scan(true);
            self.status = said;
        }
        self.redraw();
    }

    /// The chosen files are gone.
    pub(super) fn cleaned(&mut self) {
        self.cleaning = false;
        let rep = self.clean_out.lock().ok().and_then(|mut g| g.take());
        if let Some(r) = rep {
            let prefix = if r.dry_run { "Dry run complete: would free" } else { "Freed" };
            let skip = if r.skipped_files > 0 { format!(" ({} in-use skipped)", view::fmt_count(r.skipped_files)) } else { String::new() };
            self.status = format!("{prefix} {} ({} items){skip}", scan::fmt_bytes(r.freed_bytes), view::fmt_count(r.deleted_files));
            if let Some((_, now)) = r.free {
                self.status += &format!(" \u{b7} {} free now", scan::fmt_bytes(now));
            }
        }
        self.drives = scan::list_drives();
        if self.drive_idx >= self.drives.len() {
            self.drive_idx = 0;
        }
        if !self.dry_run {
            // The report stays while the list is measured again.
            let said = std::mem::take(&mut self.status);
            self.start_scan();
            self.status = said;
        }
        self.redraw();
    }

    pub(super) fn redraw(&self) {
        // SAFETY: only marks our own window as out of date.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }
}
