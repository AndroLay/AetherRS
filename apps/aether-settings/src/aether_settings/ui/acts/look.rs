//! Colors, icons, and the notch while it is edited.

use crate::aether_settings::ui::*;

impl App {
    pub(crate) fn convert_icon_theme(&mut self) {
        match model::themes::convert_icon_theme_dialog(self.h) {
            Ok(msg) if !msg.is_empty() => {
                self.set_status(msg, true);
                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "themes") {
                    self.pages[pg].items = model::themes::theme_items();
                }
                self.rebuild();
            }
            Ok(_) => {}
            Err(e) => self.set_status(e, false),
        }
    }

    pub(crate) fn export_own_icons(&mut self) {
        match model::program_icon::export() {
            Ok(msg) if msg.is_empty() => {}
            Ok(msg) => self.set_status(msg, true),
            Err(e) => self.set_status(e, false),
        }
    }

    pub(crate) fn notch_accent(&mut self, a: model::Act) {
        let ground = a == model::Act::NotchColor;
        let key = if ground { "notchcolor" } else { "notchaccent" };
        let now = self.store.get("shell", key).unwrap_or_default();
        if let Some(c) = model::pick_color(self.h, &now) {
            // A background of one's own also needs the style that uses it.
            let ok = self.store.set("shell", key, Some(&c)) && (!ground || self.store.set("shell", "notchstyle", Some("4")));
            if ok {
                let _ = self.store.set("shell", aether_schema::notch_look::OWN, Some("1"));
                self.changed(&format!("Notch: {c}"));
            }
        }
    }

    pub(crate) fn notch_edit_enter(&mut self) {
        model::notch_editor::begin_edit(&self.store);
        let _ = model::notch_editor::trigger_live_edit();
        if let Some(p) = self.pages.iter().position(|p| p.id == "notch_edit") {
            self.set_page(p);
        }
        self.set_status("The notch is open for editing at the top of the screen".into(), true);
    }

    pub(crate) fn notch_edit_apply(&mut self) {
        model::notch_editor::apply_edit();
        self.changed("Saved");
        if let Some(p) = self.pages.iter().position(|p| p.id == "notch") {
            self.set_page(p);
        }
    }

    pub(crate) fn notch_edit_cancel(&mut self) {
        let reverted = model::notch_editor::discard_edit(&self.store);
        self.store.clear_cache();
        if reverted {
            self.changed("The notch is as it was before");
        } else {
            self.set_status("Nothing to undo".into(), true);
        }
        if let Some(p) = self.pages.iter().position(|p| p.id == "notch") {
            self.set_page(p);
        }
    }

    pub(crate) fn notch_page_reorder(&mut self) {
        let order = model::notch_editor::page_order(&self.store);
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
        for (idx, id) in order.iter().enumerate() {
            let lbl = model::notch_editor::PAGE_IDS.iter().find(|(k, _)| k == id).map_or(id.as_str(), |(_, l)| *l);
            let up = crate::wide::to_wide_z(&format!("Move '{lbl}' earlier"));
            let dn = crate::wide::to_wide_z(&format!("Move '{lbl}' later"));
            if idx > 0 {
                let _ = unsafe { AppendMenuW(menu, MF_STRING, 100 + idx, crate::wide::pcw(&up)) };
            }
            if idx + 1 < order.len() {
                let _ = unsafe { AppendMenuW(menu, MF_STRING, 200 + idx, crate::wide::pcw(&dn)) };
            }
        }
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
        let _ = unsafe { DestroyMenu(menu) };
        if cmd >= 100 && cmd < 100 + order.len() {
            let id = &order[cmd - 100];
            if model::notch_editor::move_page(&self.store, id, -1).is_some() {
                self.changed("Moved Notch page earlier");
            }
        } else if cmd >= 200 && cmd < 200 + order.len() {
            let id = &order[cmd - 200];
            if model::notch_editor::move_page(&self.store, id, 1).is_some() {
                self.changed("Moved Notch page later");
            }
        }
    }

    pub(crate) fn notch_page_rename(&mut self) {
        let names = model::notch_editor::parse_page_names(&self.store.get("shell", "notchpage_names").unwrap_or_default());
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
        for (idx, &(id, def)) in model::notch_editor::PAGE_IDS.iter().enumerate() {
            let cur = names.get(id).map(String::as_str).unwrap_or(def);
            let w = crate::wide::to_wide_z(cur);
            let _ = unsafe { AppendMenuW(menu, MF_STRING, 1 + idx, crate::wide::pcw(&w)) };
        }
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
        let _ = unsafe { DestroyMenu(menu) };
        if let Some(&(id, def)) = cmd.checked_sub(1).and_then(|i| model::notch_editor::PAGE_IDS.get(i)) {
            let cur = names.get(id).map(String::as_str).unwrap_or(def);
            if let Some(new_name) = crate::app_frame::prompt_text(
                self.h,
                "Rename Notch page",
                "Enter a new tab label (leave empty to restore default):",
                cur,
            ) {
                if model::notch_editor::rename_page(&self.store, id, &new_name) {
                    self.changed("Updated Notch page name");
                }
            }
        }
    }

    pub(crate) fn notch_page_add(&mut self, a: model::Act) {
        let want_enable = a == model::Act::NotchPageAdd;
        let candidates: Vec<(&str, &str)> = model::notch_editor::PAGE_IDS
            .iter()
            .copied()
            .filter(|(id, _)| {
                let on = self.store.get("shell", &format!("npage_{id}")).map_or(true, |v| v.trim() != "0");
                if want_enable { !on } else { on }
            })
            .collect();
        if candidates.is_empty() {
            self.set_status(
                if want_enable { "All Notch pages are already enabled".into() } else { "No removable Notch pages left".into() },
                true,
            );
            return;
        }
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
        for (idx, &(_, lbl)) in candidates.iter().enumerate() {
            let w = crate::wide::to_wide_z(lbl);
            let _ = unsafe { AppendMenuW(menu, MF_STRING, 1 + idx, crate::wide::pcw(&w)) };
        }
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
        let _ = unsafe { DestroyMenu(menu) };
        if let Some(&(id, lbl)) = cmd.checked_sub(1).and_then(|i| candidates.get(i)) {
            let val = if want_enable { "1" } else { "0" };
            if self.store.set("shell", &format!("npage_{id}"), Some(val)) {
                self.changed(&format!("{lbl}: {}", if want_enable { "added" } else { "removed" }));
            }
        }
    }

    pub(crate) fn notch_reset_default(&mut self) {
        model::notch_editor::reset_defaults(&self.store);
        self.store.clear_cache();
        self.changed("Notch settings reset to defaults");
        self.rebuild();
    }

    pub(crate) fn reset_dock_mag(&mut self) {
        for (k, v) in [
            ("barzoom", "1"),
            ("bariconsize", "100"),
            ("barzoom_max", "160"),
            ("barzoom_radius", "26"),
            ("barzoom_curve", "0"),
            ("barzoom_speed", "100"),
            ("barzoom_lift", "0"),
            ("barzoom_neighbor", "100"),
            ("barzoom_len", "1"),
            ("barzoom_sens", "100"),
        ] {
            let _ = self.store.set("shell", k, Some(v));
        }
        self.store.clear_cache();
        self.changed("Dock magnification restored to defaults");
        self.rebuild();
    }

    pub(crate) fn accent_pick(&mut self) {
        let now = self.store.get("shell", "accent").unwrap_or_default();
        if let Some(c) = model::pick_color(self.h, &now) {
            if self.store.set("shell", "accent", Some(&c)) {
                self.changed(&format!("Accent color: {c}"));
            }
        }
    }
}
