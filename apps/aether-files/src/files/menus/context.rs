//! Subclasses `SHELLDLL_DefView` inside `IExplorerBrowser` so right-clicking files or folders in
//! Aether File Explorer displays a sleek Win11 Mica rounded context menu (matching our desktop
//! context menu with quick Cut/Copy/Paste/Rename/Delete toolbar, Fluent icons, shortcut badges,
//! and a "Show more options" item that opens the full Windows menu (`foreign.rs`) with every
//! installed shell extension). Shift+Right-click jumps directly to the classic full menu.

use std::ffi::c_void;
use std::path::PathBuf;

use crate::files::{archive, foreign, openwith};
use crate::files::ops::unblock;
use crate::files::places::images;
use crate::files::win::{ask_enter_folder, fm_active, fm_current_view, fm_with_win};

use windows::core::Interface;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IDataObject};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, VK_SHIFT,
};
use windows::Win32::UI::Shell::{
    IFolderView2, BHID_DataObject,
    CMF_CANRENAME, CMF_EXTENDEDVERBS, CMF_NORMAL, SVSI_EDIT,
};
use windows::Win32::UI::WindowsAndMessaging::*;


use crate::files::openwith::{OW_CMD_CHOOSE, OW_CMD_FIRST};
use crate::wide::to_wide_z;
use crate::files::menus::info::{show_checksum_dialog, show_folder_size_dialog};
use crate::files::menus::list::{class_name, fs_path};
use crate::files::menus::modern::{
    ModAction, ModRow, QuickBtn, run_modern_popup, run_modern_popup_with_sub, SubMenuItem,
};

// ============================================================================
// Modern Win11 Mica Rounded Context Menu (Matching Desktop Menu Craft)
// ============================================================================

fn resolve_popup_pt(view_hwnd: HWND, fv2: &IFolderView2, lp: LPARAM) -> POINT {
    let mut pt = POINT { x: (lp.0 as i32) as i16 as i32, y: ((lp.0 as i32) >> 16) as i16 as i32 };
    if pt.x == -1 && pt.y == -1 {
        let mut rc = RECT::default();
        if unsafe { GetWindowRect(view_hwnd, &mut rc) }.is_ok() {
            pt = POINT { x: rc.left + 48, y: rc.top + 48 };
            if let Ok(fi) = unsafe { fv2.GetFocusedItem() } {
                if let Ok(pidl) = unsafe { fv2.Item(fi) } {
                    if let Ok(mut p) = unsafe { fv2.GetItemPosition(pidl) } {
                        p.x += 24;
                        p.y += 24;
                        let _ = unsafe { ClientToScreen(view_hwnd, &mut p) };
                        pt = p;
                    }
                    unsafe { CoTaskMemFree(Some(pidl as *const c_void)) };
                }
            }
        } else {
            let _ = unsafe { GetCursorPos(&mut pt) };
        }
    }
    pt
}

/// Everything Windows and other programs offer for the selection, with our own "Open with". What File Explorer does
/// itself comes back as an action.
fn show_windows_menu(
    view_hwnd: HWND,
    frame_hwnd: HWND,
    dark: bool,
    psia: &windows::Win32::UI::Shell::IShellItemArray,
    single_file: Option<&PathBuf>,
    pt: POINT,
) -> ModAction {
    let Some(what) = foreign::all(psia) else { return ModAction::None };
    let icon_px = 16 * unsafe { GetDpiForWindow(frame_hwnd) }.max(96) as i32 / 96;
    let mut ow = single_file.and_then(|f| openwith::build_submenu(f, icon_px));
    crate::app_frame::menu_theme(dark);
    let mut act = ModAction::None;
    foreign::show(view_hwnd, frame_hwnd, what, CMF_NORMAL | CMF_CANRENAME | CMF_EXTENDEDVERBS, pt, ow.as_ref().map(|o| o.menu), |id, verb| {
        if id >= OW_CMD_FIRST {
            if id == OW_CMD_CHOOSE {
                act = ModAction::OpenWith;
            } else if let (Some(f), Some(app)) = (single_file, ow.as_ref().and_then(|o| o.handlers.get((id - OW_CMD_FIRST) as usize))) {
                // SAFETY: the selection belongs to this thread.
                let data = unsafe { psia.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) }.ok();
                let _ = openwith::invoke_handler(frame_hwnd, app, data.as_ref(), f);
            }
            return true;
        }
        act = match verb {
            "open" => ModAction::Open,
            "openas" if single_file.is_some() => ModAction::OpenWith,
            "cut" => ModAction::Cut,
            "copy" => ModAction::Copy,
            "rename" => ModAction::Rename,
            "delete" => ModAction::Delete,
            _ => return false,
        };
        true
    });
    if let Some(mut o) = ow.take() {
        o.cleanup_bitmaps();
        // SAFETY: `show` took it out of its menu, so it is still ours.
        let _ = unsafe { DestroyMenu(o.menu) };
    }
    act
}

/// The same for the empty space of a folder. False: this place has no folder on disk, and Windows shows its own menu.
fn show_windows_background_menu(view_hwnd: HWND, frame_hwnd: HWND, dark: bool, pt: POINT) -> bool {
    let folder = fm_with_win(frame_hwnd, |w| {
        if crate::files::win::cur_path(w).is_empty() {
            return None;
        }
        fm_active(w).and_then(|t| foreign::inside(t.cur))
    })
    .flatten();
    let Some(what) = folder else { return false };
    crate::app_frame::menu_theme(dark);
    let mut paste = false;
    foreign::show(view_hwnd, frame_hwnd, what, CMF_NORMAL | CMF_EXTENDEDVERBS, pt, None, |_, verb| {
        paste = verb == "paste";
        paste
    });
    if paste {
        fm_with_win(frame_hwnd, |w| crate::files::commands::fm_run_verb(w, true, &to_wide_z("paste")));
    }
    true
}

/// The selected things that are files or folders on a disk.
fn paths_of(all: &windows::Win32::UI::Shell::IShellItemArray) -> impl Iterator<Item = PathBuf> + '_ {
    // SAFETY: the selection lives as long as the menu that asks for it.
    let n = unsafe { all.GetCount() }.unwrap_or(0);
    (0..n).filter_map(move |i| unsafe { all.GetItemAt(i) }.ok().and_then(|it| fs_path(&it)))
}

/// Show our modern Mica context menu (or classic menu directly when Shift is held).
pub(crate) fn show_selection_context_menu(view_hwnd: HWND, frame_hwnd: HWND, wp: WPARAM, lp: LPARAM) -> bool {
    let target = HWND(wp.0 as *mut c_void);
    if class_name(target).eq_ignore_ascii_case("SysHeader32") {
        return false;
    }
    let focused = unsafe { GetFocus() };
    if class_name(focused).eq_ignore_ascii_case("Edit") {
        return false;
    }

    let Some((dark, sv)) = fm_with_win(frame_hwnd, |w| {
        (w.dark, fm_active(w).and_then(|t| fm_current_view(t)))
    })
    .and_then(|(dark, sv)| sv.map(|s| (dark, s))) else {
        return false;
    };
    // Recycle Bin: the native DefView menu has Restore, Delete, Empty Recycle Bin and Properties.
    if fm_with_win(frame_hwnd, |w| crate::files::win::in_recycle_bin(w)).unwrap_or(false) {
        return false;
    }
    let Ok(fv2) = sv.cast::<IFolderView2>() else { return false };
    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
    let pt = resolve_popup_pt(view_hwnd, &fv2, lp);

    let sel_res = unsafe { fv2.GetSelection(false) };
    let count = sel_res.as_ref().ok().and_then(|a| unsafe { a.GetCount() }.ok()).unwrap_or(0);

    // ── Background right-click (no items selected) ──────────────────────────
    if count == 0 {
        if shift {
            return show_windows_background_menu(view_hwnd, frame_hwnd, dark, pt);
        }
        let rows = vec![
            ModRow { action: ModAction::NewFolder, glyph: "\u{E8F4}", label: "New folder", shortcut: "Ctrl+Shift+N", sep: false, has_submenu: false },
            ModRow { action: ModAction::NewTextFile, glyph: "\u{E8A5}", label: "New text document", shortcut: "", sep: false, has_submenu: false },
            ModRow { action: ModAction::None, glyph: "", label: "", shortcut: "", sep: true, has_submenu: false },
            ModRow { action: ModAction::Paste, glyph: "\u{E77F}", label: "Paste", shortcut: "Ctrl+V", sep: false, has_submenu: false },
            ModRow { action: ModAction::Refresh, glyph: "\u{E72C}", label: "Refresh", shortcut: "F5", sep: false, has_submenu: false },
            ModRow { action: ModAction::None, glyph: "", label: "", shortcut: "", sep: true, has_submenu: false },
            ModRow { action: ModAction::OpenTerminal, glyph: "\u{E756}", label: "Open in Terminal", shortcut: "F4", sep: false, has_submenu: false },
            ModRow { action: ModAction::TogglePreview, glyph: "\u{E89F}", label: "Details pane", shortcut: "Alt+P", sep: false, has_submenu: false },
            ModRow { action: ModAction::None, glyph: "", label: "", shortcut: "", sep: true, has_submenu: false },
            ModRow { action: ModAction::ShowMore, glyph: "\u{E712}", label: "Show more options", shortcut: "Shift+F10", sep: false, has_submenu: false },
        ];
        match run_modern_popup(frame_hwnd, pt, dark, Vec::new(), rows) {
            ModAction::NewFolder => {
                fm_with_win(frame_hwnd, crate::files::ops::create::new_folder);
                return true;
            }
            ModAction::NewTextFile => {
                fm_with_win(frame_hwnd, crate::files::ops::create::new_text_file);
                return true;
            }
            ModAction::Paste => {
                let v = to_wide_z("paste");
                fm_with_win(frame_hwnd, |w| crate::files::commands::fm_run_verb(w, true, &v));
                return true;
            }
            ModAction::Refresh => {
                fm_with_win(frame_hwnd, crate::files::nav::refresh::fm_nav_refresh);
                return true;
            }
            ModAction::OpenTerminal => {
                fm_with_win(frame_hwnd, crate::files::nav::terminal::term_toggle);
                return true;
            }
            ModAction::TogglePreview => {
                fm_with_win(frame_hwnd, |w| crate::files::nav::refresh::pane_toggle(w, true));
                return true;
            }
            ModAction::ShowMore => {
                return show_windows_background_menu(view_hwnd, frame_hwnd, dark, pt);
            }
            _ => return true,
        }
    }

    // ── Item(s) selected ────────────────────────────────────────────────────
    let Ok(psia) = sel_res else { return false };
    let first_path: Option<PathBuf> = unsafe { psia.GetItemAt(0) }.ok().and_then(|it| fs_path(&it));
    let single_file: Option<PathBuf> = if count == 1 {
        first_path.as_ref().filter(|p| p.is_file()).cloned()
    } else {
        None
    };
    let single_dir: Option<PathBuf> = if count == 1 {
        first_path.as_ref().filter(|p| p.is_dir()).cloned()
    } else {
        None
    };

    let mut act = ModAction::ShowMore;
    let mut ow_apps = Vec::new();
    if !shift {
        let quick = vec![
            QuickBtn { action: ModAction::Cut, glyph: "\u{E8C6}", label: "Cut" },
            QuickBtn { action: ModAction::Copy, glyph: "\u{E8C8}", label: "Copy" },
            QuickBtn { action: ModAction::Paste, glyph: "\u{E77F}", label: "Paste" },
            QuickBtn { action: ModAction::Rename, glyph: "\u{E8AC}", label: "Rename" },
            QuickBtn { action: ModAction::Delete, glyph: "\u{E74D}", label: "Delete" },
        ];
        ow_apps = single_file
            .as_ref()
            .map(|fp| openwith::quick_submenu_apps(fp))
            .unwrap_or_default();
        let ow_has_sub = single_file
            .as_ref()
            .is_some_and(|fp| openwith::should_show_openwith_submenu(fp, &ow_apps));
        let mut sub_items: Vec<SubMenuItem> = Vec::new();
        if ow_has_sub {
            let dpi = unsafe { GetDpiForWindow(frame_hwnd) }.max(96);
            let icon_px = ((16 * dpi as i32) / 96).max(16);
            for (idx, app) in ow_apps.iter().enumerate() {
                sub_items.push(SubMenuItem {
                    label: app.ui_name.clone(),
                    icon: openwith::load_app_hicon(app, icon_px),
                    action: ModAction::OpenWithApp(idx),
                    sep: false,
                });
            }
            sub_items.push(SubMenuItem { label: String::new(), icon: None, action: ModAction::None, sep: true });
            sub_items.push(SubMenuItem {
                label: "Choose another app".into(),
                icon: None,
                action: ModAction::OpenWith,
                sep: false,
            });
        }

        let mut rows = Vec::new();
        rows.push(ModRow { action: ModAction::Open, glyph: "\u{E8E5}", label: "Open", shortcut: "Enter", sep: false, has_submenu: false });
        if single_file.is_some() {
            rows.push(ModRow {
                action: ModAction::OpenWith,
                glyph: "\u{E7AC}",
                label: if ow_has_sub { "Open with" } else { "Open with..." },
                shortcut: "",
                sep: false,
                has_submenu: ow_has_sub,
            });
            rows.push(ModRow { action: ModAction::QuickLook, glyph: "\u{E890}", label: "Quick Look", shortcut: "Space", sep: false, has_submenu: false });
        }
        if single_dir.is_some() {
            rows.push(ModRow { action: ModAction::OpenNewTab, glyph: "\u{E737}", label: "Open in new tab", shortcut: "", sep: false, has_submenu: false });
        }
        if single_file.is_some() || single_dir.is_some() {
            rows.push(ModRow { action: ModAction::TagFile, glyph: "\u{E8EC}", label: "Add / Remove tag...", shortcut: "", sep: false, has_submenu: false });
            if single_file.as_ref().is_some_and(|p| archive::is_archive(p)) {
                rows.push(ModRow { action: ModAction::Extract, glyph: "\u{E8DE}", label: "Extract here", shortcut: "", sep: false, has_submenu: false });
                rows.push(ModRow { action: ModAction::ExtractTo, glyph: "\u{E8B7}", label: "Extract to...", shortcut: "", sep: false, has_submenu: false });
            }
        }
        if single_file.as_ref().is_some_and(|p| images::is_image(p)) {
            rows.push(ModRow { action: ModAction::Mount, glyph: "\u{E958}", label: "Mount", shortcut: "", sep: false, has_submenu: false });
        }
        if count >= 2 {
            rows.push(ModRow { action: ModAction::BatchRename, glyph: "\u{E8AC}", label: "Batch rename...", shortcut: "F2", sep: false, has_submenu: false });
        }
        if first_path.is_some() {
            rows.push(ModRow { action: ModAction::Compress, glyph: "\u{F012}", label: "Compress...", shortcut: "", sep: false, has_submenu: false });
        }
        rows.push(ModRow { action: ModAction::None, glyph: "", label: "", shortcut: "", sep: true, has_submenu: false });
        rows.push(ModRow { action: ModAction::CopyPath, glyph: "\u{E71B}", label: "Copy as path", shortcut: "Ctrl+Shift+C", sep: false, has_submenu: false });
        if first_path.is_some() {
            rows.push(ModRow { action: ModAction::CopyPathMore, glyph: "\u{E8C8}", label: "Copy path as...", shortcut: "", sep: false, has_submenu: false });
            rows.push(ModRow { action: ModAction::CheckLocks, glyph: "\u{E72E}", label: "What's using this file?", shortcut: "", sep: false, has_submenu: false });
        }
        if unblock::any_blocked(paths_of(&psia)) {
            rows.push(ModRow { action: ModAction::Unblock, glyph: "\u{E785}", label: "Unblock", shortcut: "", sep: false, has_submenu: false });
        }
        if single_file.is_some() {
            rows.push(ModRow { action: ModAction::Checksum, glyph: "\u{E73E}", label: "Verify checksum (SHA-256)...", shortcut: "", sep: false, has_submenu: false });
        }
        if single_dir.is_some() {
            rows.push(ModRow { action: ModAction::FolderSize, glyph: "\u{E9D9}", label: "Calculate folder size", shortcut: "", sep: false, has_submenu: false });
        }
        rows.push(ModRow { action: ModAction::OpenTerminal, glyph: "\u{E756}", label: "Open in Terminal", shortcut: "F4", sep: false, has_submenu: false });
        rows.push(ModRow { action: ModAction::Properties, glyph: "\u{E946}", label: "Properties", shortcut: "Alt+Enter", sep: false, has_submenu: false });
        rows.push(ModRow { action: ModAction::None, glyph: "", label: "", shortcut: "", sep: true, has_submenu: false });
        rows.push(ModRow { action: ModAction::ShowMore, glyph: "\u{E712}", label: "Show more options", shortcut: "Shift+F10", sep: false, has_submenu: false });

        act = run_modern_popup_with_sub(frame_hwnd, pt, dark, quick, rows, sub_items);
    }
    if act == ModAction::ShowMore {
        act = show_windows_menu(view_hwnd, frame_hwnd, dark, &psia, single_file.as_ref(), pt);
    }
    if act == ModAction::Compress {
        let row = |k, label| ModRow { action: ModAction::CompressAs(k), glyph: "\u{F012}", label, shortcut: "", sep: false, has_submenu: false };
        let mut ways = vec![
            row(archive::Kind::Zip, "ZIP: opens everywhere"),
            row(archive::Kind::Zst, "TAR.ZST: fastest, for Windows 11"),
            row(archive::Kind::Xz, "TAR.XZ: smallest, takes longer"),
        ];
        if archive::rar().is_some() {
            ways.push(row(archive::Kind::Rar, "RAR: with WinRAR"));
        }
        act = run_modern_popup(frame_hwnd, pt, dark, Vec::new(), ways);
    }
    if act == ModAction::CopyPathMore {
        use crate::files::commands::CopyPathKind;
        let row = |k, label| ModRow { action: ModAction::CopyPathAs(k), glyph: "\u{E71B}", label, shortcut: "", sep: false, has_submenu: false };
        let kinds = vec![
            row(CopyPathKind::Unquoted, "Unquoted path"),
            row(CopyPathKind::FileName, "File name only"),
            row(CopyPathKind::ParentDir, "Parent folder path"),
            row(CopyPathKind::FileUri, "File URI (file:///)"),
            row(CopyPathKind::WslPath, "WSL path (/mnt/...)"),
        ];
        act = run_modern_popup(frame_hwnd, pt, dark, Vec::new(), kinds);
    }
    let frame = frame_hwnd.0 as isize;
    let say = move |text: String, failed: bool| crate::files::status::post_note(frame, text, failed);
    match act {
        ModAction::None | ModAction::Compress => true,
        ModAction::CompressAs(kind) => {
            archive::compress(kind, paths_of(&psia).collect(), say);
            true
        }
        ModAction::Mount => {
            if let Some(f) = single_file.clone() {
                images::mount(frame, f);
            }
            true
        }
        ModAction::Unblock => {
            unblock::unblock(paths_of(&psia).collect(), say);
            true
        }
        ModAction::Extract => {
            if let Some(f) = single_file.clone() {
                archive::extract(f, say);
            }
            true
        }
        ModAction::ExtractTo => {
            if let Some(f) = single_file.clone() {
                let start = f.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                if let Some(dest) = crate::dialogs::pick_folder("Extract archive to...", &start) {
                    archive::extract_to(f, PathBuf::from(dest), say);
                }
            }
            true
        }
        ModAction::Open => {
            if let Some(ref fp) = single_file {
                if openwith::activate_file(frame_hwnd, fp) {
                    return true;
                }
            } else if let Some(ref dp) = single_dir {
                let s = dp.to_string_lossy().into_owned();
                fm_with_win(frame_hwnd, |w| { let _ = crate::files::nav::browse::fm_navigate(w, &s); });
                return true;
            } else if ask_enter_folder(frame_hwnd, &sv) {
                return true;
            }
            if let Some(what) = foreign::all(&psia) {
                crate::files::ops::undo::mark_shell_op();
                aether_shell_core::links::foreign_menu::verb(what, "open");
            }
            true
        }
        ModAction::OpenWith => {
            if let Some(ref fp) = single_file {
                let pdo = unsafe { psia.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) }.ok();
                openwith::show_dialog(frame_hwnd, fp, pdo);
            }
            true
        }
        ModAction::OpenWithApp(idx) => {
            if let (Some(ref fp), Some(app)) = (&single_file, ow_apps.get(idx)) {
                let pdo = unsafe { psia.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) }.ok();
                if !openwith::invoke_handler(frame_hwnd, app, pdo.as_ref(), fp) {
                    openwith::show_dialog(frame_hwnd, fp, pdo);
                }
            }
            true
        }
        ModAction::QuickLook => {
            if let Some(ref fp) = single_file {
                crate::files::quick_look::quick_look_toggle(frame_hwnd, fp);
            }
            true
        }
        ModAction::TagFile => {
            if let Some(target) = single_file.as_ref().or(single_dir.as_ref()) {
                let existing = crate::files::tags::list_tags();
                let hint: Vec<String> = existing
                    .iter()
                    .map(|t| {
                        if crate::files::tags::has_tag(&t.name, target) {
                            format!("*{}", t.name)
                        } else {
                            t.name.clone()
                        }
                    })
                    .collect();
                let prompt = format!("Toggle or create tag (current: {}):", hint.join(", "));
                if let Some(name) = crate::app_frame::prompt_text(frame_hwnd, "File Tag", &prompt, "Important") {
                    let clean = name.trim();
                    if !clean.is_empty() {
                        let added = if existing.iter().any(|t| t.name.eq_ignore_ascii_case(clean)) {
                            let canonical = existing
                                .iter()
                                .find(|t| t.name.eq_ignore_ascii_case(clean))
                                .map(|t| t.name.as_str())
                                .unwrap_or(clean);
                            crate::files::tags::toggle_tag(canonical, target)
                        } else {
                            crate::files::tags::add_custom_tag(clean, target)
                        };
                        fm_with_win(frame_hwnd, |w| {
                            crate::files::places::sidebar::refresh_drives(w.sidebar);
                            let msg = if added {
                                format!("Tagged with '{clean}'")
                            } else {
                                format!("Removed tag '{clean}'")
                            };
                            crate::files::win::fm_status(w, &msg, false);
                        });
                    }
                }
            }
            true
        }
        ModAction::OpenNewTab => {
            if let Some(ref dp) = single_dir {
                let s = dp.to_string_lossy().into_owned();
                fm_with_win(frame_hwnd, |w| crate::files::nav::tabs::fm_new_tab_at(w, &s));
            }
            true
        }
        ModAction::OpenTerminal => {
            if let Some(ref dp) = single_dir {
                let s = dp.to_string_lossy().into_owned();
                fm_with_win(frame_hwnd, |w| {
                    if !w.term_on {
                        crate::files::nav::terminal::term_toggle(w);
                    }
                    if !w.term.0.is_null() {
                        crate::files::term::term_sync(w.term, &s);
                    }
                });
            } else {
                fm_with_win(frame_hwnd, crate::files::nav::terminal::term_toggle);
            }
            true
        }
        ModAction::CopyPath => {
            let mut paths = Vec::new();
            for i in 0..count {
                if let Ok(it) = unsafe { psia.GetItemAt(i) } {
                    if let Some(p) = fs_path(&it) {
                        paths.push(format!("\"{}\"", p.display()));
                    }
                }
            }
            if !paths.is_empty() {
                aether_core::clipboard::set_text(frame_hwnd, &paths.join("\r\n"));
            }
            true
        }
        ModAction::Rename => {
            if count >= 2 {
                fm_with_win(frame_hwnd, |w| {
                    let _ = crate::files::ops::rename::rename_begin(w);
                });
            } else if let Ok(fi) = unsafe { fv2.GetFocusedItem() } {
                let _ = unsafe { fv2.SelectItem(fi, SVSI_EDIT.0 as u32) };
            }
            true
        }
        ModAction::BatchRename => {
            fm_with_win(frame_hwnd, |w| {
                let _ = crate::files::ops::rename::rename_begin(w);
            });
            true
        }
        ModAction::Cut => {
            let v = to_wide_z("cut");
            fm_with_win(frame_hwnd, |w| crate::files::commands::fm_run_verb(w, false, &v));
            true
        }
        ModAction::Copy => {
            let v = to_wide_z("copy");
            fm_with_win(frame_hwnd, |w| crate::files::commands::fm_run_verb(w, false, &v));
            true
        }
        ModAction::Paste => {
            let v = to_wide_z("paste");
            fm_with_win(frame_hwnd, |w| crate::files::commands::fm_run_verb(w, true, &v));
            true
        }
        ModAction::Delete => {
            let v = to_wide_z("delete");
            fm_with_win(frame_hwnd, |w| crate::files::commands::fm_run_verb(w, false, &v));
            true
        }
        ModAction::CopyPathMore => true,
        ModAction::CopyPathAs(kind) => {
            let mut lines = Vec::new();
            for i in 0..count {
                if let Ok(it) = unsafe { psia.GetItemAt(i) } {
                    if let Some(p) = fs_path(&it) {
                        lines.push(crate::files::commands::format_path_as(&p, kind));
                    }
                }
            }
            if !lines.is_empty() {
                aether_core::clipboard::set_text(frame_hwnd, &lines.join("\r\n"));
            }
            true
        }
        ModAction::Checksum => {
            if let Some(fp) = single_file {
                let owner_raw = frame_hwnd.0 as isize;
                std::thread::spawn(move || {
                    show_checksum_dialog(HWND(owner_raw as *mut c_void), &fp);
                });
            }
            true
        }
        ModAction::FolderSize => {
            if let Some(dp) = single_dir {
                let owner_raw = frame_hwnd.0 as isize;
                std::thread::spawn(move || {
                    show_folder_size_dialog(HWND(owner_raw as *mut c_void), &dp);
                });
            }
            true
        }
        ModAction::CheckLocks => {
            if let Some(p) = first_path {
                let owner_raw = frame_hwnd.0 as isize;
                std::thread::spawn(move || {
                    aether_shell_core::files::file_locks::show_locks_dialog(HWND(owner_raw as *mut c_void), &p);
                });
            }
            true
        }
        ModAction::Properties => {
            if let Some(what) = foreign::all(&psia) {
                aether_shell_core::links::foreign_menu::verb(what, "properties");
            }
            true
        }
        _ => true,
    }
}
