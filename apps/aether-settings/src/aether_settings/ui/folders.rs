//! The folders somebody chose for the search, right on the page: those that are left out, and those whose text is searched too.

use aether_index::rules::{Rules, folders};

use super::nearby::What;
use super::*;

/// The page with these lists.
const PAGE: &str = "search";

/// One way to write a folder, to compare it.
fn plain(path: &str) -> String {
    format!("{}\\", path.trim_end_matches('\\').to_lowercase())
}

impl App {
    /// The lists of this page are folders, nothing that has to be looked for.
    pub(super) fn on_folder_page(&self) -> bool {
        self.pages.get(self.page).is_some_and(|p| p.id == PAGE)
    }

    fn chosen_folders(&self, key: &str) -> Vec<String> {
        folders(&self.store.get("search", key).unwrap_or_default())
    }

    pub(super) fn folder_lines(&self, key: &'static str) -> Vec<What> {
        std::iter::once(What::AddFolder(key)).chain(self.chosen_folders(key).into_iter().map(|f| What::Folder(key, f))).collect()
    }

    pub(super) fn add_folder(&mut self, key: &'static str) {
        let Some(new) = aether_core::dialogs::pick_folder(&crate::lang::tr("Choose a folder"), "") else { return };
        let drive = new.chars().next().filter(|_| new[1..].starts_with(':')).map(|c| c.to_ascii_uppercase());
        if !drive.is_some_and(|d| aether_index::live::fixed_drive_letters().contains(&d)) {
            return self.set_status("Choose a folder on a drive of this PC".into(), false);
        }
        if key == "inside" && Rules::chosen().is_closed(&new) {
            return self.set_status("The search leaves this folder out".into(), false);
        }
        let mut all = self.chosen_folders(key);
        if all.iter().any(|f| plain(&new).starts_with(&plain(f))) {
            return self.set_status(format!("Already there: {new}"), true);
        }
        // Those in the new one are part of it now.
        all.retain(|f| !plain(f).starts_with(&plain(&new)));
        all.push(new.clone());
        self.keep_folders(key, &all, format!("Added: {new}"));
    }

    pub(super) fn remove_folder(&mut self, key: &'static str, folder: &str) {
        let mut all = self.chosen_folders(key);
        all.retain(|f| f != folder);
        self.keep_folders(key, &all, format!("Removed: {folder}"));
    }

    fn keep_folders(&mut self, key: &str, all: &[String], said: String) {
        let list = all.join("|");
        if !self.store.set("search", key, (!list.is_empty()).then_some(&list)) {
            return self.set_status(format!("Could not write {}", self.store.ini.display()), false);
        }
        self.near_open(String::new());
        crate::pcindex::build_aside();
        self.set_status(said, true);
    }

    pub(super) fn near_measure(&mut self) {
        if !self.near_page() {
            return;
        }
        if self.on_folder_page() {
            let (skip, inside) = (self.folder_lines("skip"), self.folder_lines("inside"));
            self.near.set_folders(skip, inside);
        } else {
            self.near.measure();
        }
    }
}
