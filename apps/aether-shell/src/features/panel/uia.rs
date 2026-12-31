//! What a screen reader is told about the open panel.

use aether_shell_rt::bar::{MAXAPPS, PANEL_OPEN, PN_CAL, PN_QS, PN_START};
use aether_shell_rt::programs::APPS;
use aether_shell_rt::volume::{MUTE, VOL};
use crate::features::quick_settings::brightness_now;
use crate::features::{calendar, panel_area};
use crate::features::panel_area::ids::{
    PAN_ID_BRI_TRACK, PAN_ID_QS_EDIT, PAN_ID_QS_SET, PAN_ID_START_ALL_VIEW, PAN_ID_START_DISMISS, PAN_ID_START_FILES,
    PAN_ID_START_FOLDER_BACK, PAN_ID_START_FOLDER_CLOSE, PAN_ID_START_PMENU,
    PAN_ID_START_FOOT_DL, PAN_ID_START_FOOT_DOCS, PAN_ID_START_FOOT_EXP, PAN_ID_START_FOOT_PIC, PAN_ID_START_GEAR,
    PAN_ID_START_HOME, PAN_ID_START_LOCK, PAN_ID_START_OFF, PAN_ID_START_PIN, PAN_ID_START_PIN_EXPAND,
    PAN_ID_START_POWER, PAN_ID_START_Q, PAN_ID_START_Q_CLEAR, PAN_ID_START_RESTART, PAN_ID_START_SIDE_COLLAPSE,
    PAN_ID_START_SLEEP, PAN_ID_START_USER, PAN_ID_VOL_MUTE, PAN_ID_VOL_TRACK,
};

/// Signs without words that say what they are.
const CALLED: [(i32, i32); 5] = [
    (PN_START, PAN_ID_START_DISMISS), (PN_START, PAN_ID_START_FOLDER_CLOSE), (PN_START, PAN_ID_START_Q_CLEAR),
    (PN_CAL, calendar::ID_PREV), (PN_CAL, calendar::ID_NEXT),
];

/// Exposes Start Menu, Quick Settings, and Calendar interactive hit regions to UI Automation.
/// Only evaluated when a screen reader / accessibility client has queried `WM_GETOBJECT`.
pub(super) fn items(fm: f32) -> Vec<aether_core::uia::Item> {
    use aether_core::uia::{id_of, Item as UiaItem, Role};
    let kind = PANEL_OPEN.get();
    let hits = panel_area::boxes();
    let apps = APPS.borrow();
    let mut out = Vec::with_capacity(hits.len());
    for (idx, h) in hits.iter().enumerate() {
        // These lie over everything or below other things.
        match h.id {
            PAN_ID_START_DISMISS if kind == PN_START => out.clear(),
            PAN_ID_START_PMENU | PAN_ID_START_FOLDER_BACK if kind == PN_START => continue,
            _ => {}
        }
        let area = [h.r.left + fm, h.r.top + fm, h.r.right + fm, h.r.bottom + fm];
        let (role, name): (Role, String) = if kind == PN_START {
            match h.id {
                PAN_ID_START_DISMISS => (Role::Button, "Close".into()),
                PAN_ID_START_FOLDER_CLOSE => (Role::Button, "Close".into()),
                PAN_ID_START_Q => (Role::Edit, "Search apps, files, and settings".into()),
                PAN_ID_START_Q_CLEAR => (Role::Button, "Clear search".into()),
                PAN_ID_START_GEAR => (Role::Button, "AetherRS Settings".into()),
                PAN_ID_START_USER => (Role::Button, "User profile".into()),
                PAN_ID_START_POWER => (Role::Button, "Power options".into()),
                PAN_ID_START_LOCK => (Role::Button, "Lock PC".into()),
                PAN_ID_START_SLEEP => (Role::Button, "Sleep".into()),
                PAN_ID_START_RESTART => (Role::Button, "Restart".into()),
                PAN_ID_START_OFF => (Role::Button, "Shut down".into()),
                PAN_ID_START_ALL_VIEW => (Role::Button, "All apps".into()),
                PAN_ID_START_HOME => (Role::Button, "Back to pinned".into()),
                PAN_ID_START_FILES => (Role::Button, "Files".into()),
                PAN_ID_START_PIN_EXPAND => (Role::Button, "Expand or collapse pinned apps".into()),
                PAN_ID_START_SIDE_COLLAPSE => (Role::Button, "Toggle side hub".into()),
                PAN_ID_START_FOOT_EXP => (Role::Button, "File Explorer".into()),
                PAN_ID_START_FOOT_DOCS => (Role::Button, "Documents".into()),
                PAN_ID_START_FOOT_DL => (Role::Button, "Downloads".into()),
                PAN_ID_START_FOOT_PIC => (Role::Button, "Pictures".into()),
                id if id >= PAN_ID_START_PIN && id < PAN_ID_START_PIN + MAXAPPS => {
                    let ai = (id - PAN_ID_START_PIN) as usize;
                    let nm = apps.get(ai).map(|a| a.name.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Pinned app".into());
                    (Role::Button, nm)
                }
                _ => (Role::Button, String::new()),
            }
        } else if kind == PN_QS {
            match h.id {
                PAN_ID_VOL_MUTE => (Role::Switch(MUTE.get()), "Mute volume".into()),
                PAN_ID_VOL_TRACK => (Role::Slider(VOL.get().max(0).into(), 0.0, 100.0), "Volume".into()),
                PAN_ID_BRI_TRACK => (Role::Slider(brightness_now().max(0).into(), 0.0, 100.0), "Brightness".into()),
                PAN_ID_QS_SET => (Role::Button, "Open Settings".into()),
                PAN_ID_QS_EDIT => (Role::Button, "Edit Quick Settings".into()),
                _ => (Role::Button, String::new()),
            }
        } else if kind == PN_CAL {
            match h.id {
                calendar::ID_PREV => (Role::Button, "Previous month".into()),
                calendar::ID_NEXT => (Role::Button, "Next month".into()),
                calendar::ID_TODAY => (Role::Button, "Today".into()),
                _ => (Role::Button, String::new()),
            }
        } else {
            (Role::Button, String::new())
        };
        // What is written on it is its name, but on a slider that is only its value, and in the search what was typed.
        let sign = matches!(role, Role::Slider(..) | Role::Switch(_)) || CALLED.contains(&(kind, h.id));
        let item = UiaItem::new(id_of(&("pan", kind, h.id, idx)), role, area);
        out.push(if sign { item.called(&name) } else { item.named(&name) });
    }
    out
}
