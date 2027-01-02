//! The files and folders in the right column.

use aether_shell_rt::bar::PAN;
use aether_shell_rt::drawing::{TF_GLYPH, TF_S, TF_SC, TF_SSC, fill_rr, glyph, stroke_rr, text};
use aether_shell_rt::hooks::panel_close;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::DIR;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::{sf, w12_invalidate};
use crate::features::panel_area::pan_hover;
use crate::features::panel_area::ids::{
    PAN_HOV, PAN_ID_START_QL_ADD, PAN_ID_START_QL_DEL, PAN_ID_START_QL_EDIT, PAN_ID_START_QL_OPEN,
};
use super::pan_uri;
use super::draw::st_text_wrap;
use super::folders::list_not_saved;
use super::state::START;

#[derive(Clone)]
pub(super) struct QuickLinkItem {
    pub(super) label: String,
    pub(super) target: String,
    pub(super) glyph: u16,
}

fn quick_links_path() -> String {
    format!("{}\\start-links.ini", DIR.borrow())
}

fn default_quick_links() -> Vec<QuickLinkItem> {
    let known = |p: Option<std::path::PathBuf>, fallback: &str| {
        let s = aether_core::folders::text(p);
        if s.is_empty() { fallback.into() } else { s }
    };
    vec![
        QuickLinkItem { label: "Documents".into(), target: known(aether_core::folders::documents(), "%USERPROFILE%\\Documents"), glyph: 0xE8B7 },
        QuickLinkItem { label: "Downloads".into(), target: known(aether_core::folders::downloads(), "%USERPROFILE%\\Downloads"), glyph: 0xE896 },
        QuickLinkItem { label: "Pictures".into(), target: known(aether_core::folders::pictures(), "%USERPROFILE%\\Pictures"), glyph: 0xEB9F },
        QuickLinkItem { label: "Terminal".into(), target: "wt.exe".into(), glyph: 0xE756 },
        QuickLinkItem { label: "Task Manager".into(), target: "aethertaskmgr.exe".into(), glyph: 0xE9D9 },
        QuickLinkItem { label: "AetherRS Settings".into(), target: "aethersettings.exe".into(), glyph: 0xE713 },
    ]
}

fn guess_ql_glyph(target: &str) -> u16 {
    let low = target.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        0xE774
    } else if low.starts_with("ms-settings:") || low.contains("settings") {
        0xE713
    } else if low.contains("wt.exe") || low.contains("powershell") || low.contains("cmd") || low.contains("pwsh") {
        0xE756
    } else if low.ends_with(".exe") {
        0xE71D
    } else {
        0xE8B7
    }
}

/// False when the file is there but can't be read: the list stays as it was, and nothing may be saved over the file.
pub(super) fn load_quick_links() -> bool {
    let items = match aether_core::ini::read_text(std::path::Path::new(&quick_links_path())) {
        Ok(Some(text)) => text.lines().filter_map(quick_link_of).collect(),
        Ok(None) => default_quick_links(),
        Err(e) => {
            log(&format!("start: the shortcuts can't be read now: {e}"));
            return false;
        }
    };
    *START.links.borrow_mut() = items;
    true
}

fn quick_link_of(line: &str) -> Option<QuickLinkItem> {
    let line = line.trim();
    if line.is_empty() || line.starts_with(['#', ';', '[']) {
        return None;
    }
    let mut parts = line.splitn(3, '|').map(str::trim);
    let (label, target) = (parts.next()?, parts.next()?);
    if label.is_empty() || target.is_empty() {
        return None;
    }
    let glyph = parts.next().and_then(|g| u16::from_str_radix(g.trim_start_matches("0x"), 16).ok()).unwrap_or_else(|| guess_ql_glyph(target));
    Some(QuickLinkItem { label: label.to_string(), target: target.to_string(), glyph })
}

fn save_quick_links(items: &[QuickLinkItem]) {
    let mut out = String::from(
        "# AetherRS Start Quick Access shortcuts (one per line: Label|Target|GlyphHex)\r\n\
         # Targets can be folder paths, %USERPROFILE%\\..., executables, or https:// URLs.\r\n",
    );
    for it in items {
        out.push_str(&format!("{}|{}|{:04X}\r\n", it.label, it.target, it.glyph));
    }
    if let Err(e) = aether_core::ini::write_text(std::path::Path::new(&quick_links_path()), &out) {
        list_not_saved(&format!("shortcuts: {e}"));
    }
}

pub(super) fn expand_env_str(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let src = to_wide_z(s);
    let mut buf = [0u16; 520];
    let n = unsafe {
        windows::Win32::System::Environment::ExpandEnvironmentStringsW(pcw(&src), Some(&mut buf[..]))
    };
    if n == 0 {
        s.to_string()
    } else {
        let len = (n as usize).saturating_sub(1).min(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }
}

pub(super) fn open_quick_link(target: &str) {
    let exp = expand_env_str(target.trim());
    let dir = DIR.borrow().clone();
    let local_exe = format!("{dir}\\{exp}");
    if !exp.contains('\\') && !exp.contains('/') && !exp.contains(':') && std::path::Path::new(&local_exe).is_file() {
        pan_uri(&local_exe);
        return;
    }
    if std::path::Path::new(&exp).is_dir() {
        panel_close();
        crate::shell::open::open_folder_window(&exp);
        return;
    }
    pan_uri(&exp);
}

pub(super) fn add_quick_link_interactive() {
    let owner = PAN.get();
    panel_close();
    let Some(label) = crate::app_frame::prompt_text(
        owner,
        "Add Start Shortcut",
        "Display name (e.g. Projects, GitHub, Spotify):",
        "",
    ) else {
        return;
    };
    let label = label.trim().replace('|', "-");
    if label.is_empty() {
        return;
    }
    let Some(target) = crate::app_frame::prompt_text(
        owner,
        "Add Start Shortcut",
        "Target path, executable, or URL (e.g. D:\\Projects, wt.exe, https://github.com):",
        "",
    ) else {
        return;
    };
    let target = target.trim().replace('|', "");
    if target.is_empty() {
        return;
    }
    if !load_quick_links() {
        return list_not_saved("shortcuts");
    }
    let mut items = START.links.borrow().clone();
    items.push(QuickLinkItem {
        glyph: guess_ql_glyph(&target),
        label,
        target,
    });
    save_quick_links(&items);
    *START.links.borrow_mut() = items;
}

pub(super) fn remove_quick_link(idx: usize) {
    let mut items = START.links.borrow().clone();
    if idx < items.len() {
        items.remove(idx);
        save_quick_links(&items);
        *START.links.borrow_mut() = items;
        if !PAN.get().0.is_null() {
            let _ = w12_invalidate(PAN.get(), None, false);
        }
    }
}

pub(super) fn open_quick_links_editor() {
    let path = quick_links_path();
    if !std::path::Path::new(&path).is_file() {
        let items = START.links.borrow().clone();
        let defaults = default_quick_links();
        save_quick_links(if items.is_empty() { &defaults } else { &items });
    }
    panel_close();
    if !aether_shell_core::programs::apps::edit_text(&path) {
        crate::shell::open::shell_open(&path);
    }
}

pub(super) fn start_hub_files_body(l: f32, t: f32, r: f32, b: f32, inn: f32) {
    let p = PALETTE.borrow();
    let cx0 = l + inn;
    let cx1 = r - inn;
    let b2b = b - sf(12.0);
    let b2t = b2b - sf(30.0);
    let b1b = b2t - sf(6.0);
    let b1t = b1b - sf(36.0);

    let items = START.links.borrow().clone();
    let mut y = t;
    let mut shown = 0;
    let row_h = sf(38.0);
    let row_gap = sf(4.0);
    if items.is_empty() {
        st_text_wrap(
            "No shortcuts yet. Click \"+ Add shortcut\" below to add folders, apps, or URLs.",
            &TF_S,
            cx0,
            y + sf(8.0),
            cx1,
            b1t - sf(10.0),
            p.sub,
        );
    } else {
        // 16 have an id for clicking.
        for (i, it) in items.iter().take(16).enumerate() {
            if y + row_h > b1t - sf(8.0) {
                break;
            }
            let open_id = PAN_ID_START_QL_OPEN + i as i32;
            let del_id = PAN_ID_START_QL_DEL + i as i32;
            let del_x0 = cx1 - sf(26.0);
            let hovered = PAN_HOV.get() == open_id || PAN_HOV.get() == del_id;
            pan_hover(cx0 - sf(2.0), y, del_x0 - sf(2.0), y + row_h, sf(10.0), open_id);
            fill_rr(cx0 + sf(2.0), y + sf(6.0), cx0 + sf(28.0), y + sf(32.0), sf(8.0), p.accent_soft, 1.0);
            glyph(it.glyph, TF_GLYPH.borrow().as_ref(), cx0 + sf(15.0), y + sf(19.0), sf(9.0), p.accent, 1.0);
            text(&it.label, TF_S.borrow().as_ref(), cx0 + sf(36.0), y, del_x0 - sf(4.0), y + row_h, p.text, 1.0);
            pan_hover(del_x0, y + sf(6.0), cx1, y + row_h - sf(6.0), sf(8.0), del_id);
            if hovered {
                text("\u{00D7}", TF_SC.borrow().as_ref(), del_x0, y + sf(6.0), cx1, y + row_h - sf(6.0), p.sub, 1.0);
            }
            y += row_h + row_gap;
            shown = i + 1;
        }
    }

    fill_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent_soft, 1.0);
    stroke_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent, 0.85, sf(1.4));
    pan_hover(cx0, b1t, cx1, b1b, sf(18.0), PAN_ID_START_QL_ADD);
    text("+ Add shortcut", TF_SSC.borrow().as_ref(), cx0, b1t, cx1, b1b, p.text, 1.0);

    pan_hover(cx0, b2t, cx1, b2b, sf(14.0), PAN_ID_START_QL_EDIT);
    let more = items.len() - shown;
    let edit = if more > 0 { format!("Edit shortcuts file ({more} more)") } else { "Edit shortcuts file".to_string() };
    text(&edit, TF_SC.borrow().as_ref(), cx0, b2t, cx1, b2b, p.sub, 1.0);
}
