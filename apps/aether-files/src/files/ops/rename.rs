//! Renames one file in the list, or many with a pattern.

use aether_core::contrast;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::Shell::IFolderView2;
use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, SetWindowTextW};
use windows::core::{HSTRING, Interface};

use crate::files::ops::create::{file_op, split_name};
use crate::files::ops::undo::{ingest_copy_journal, item_of, now_ms, push_undo, UndoOp};
use crate::files::state::{FmWin, Prompt};
use crate::files::win::{fm_active, fm_current_view, fm_status, selection_paths};

/// Interactive theme-aware Batch Rename dialog with live `old -> new` preview and collision check (`B2`).
pub(crate) fn show_batch_rename_dialog(owner: HWND, paths: &[PathBuf]) -> Option<String> {
    use std::cell::RefCell;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateFontW, CreateSolidBrush, DeleteObject, GetStockObject, SetBkColor, SetTextColor,
        CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_GUI_FONT,
        DEFAULT_PITCH, FF_SWISS, FW_NORMAL, FW_SEMIBOLD, HBRUSH, HDC, HFONT, OUT_DEFAULT_PRECIS,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::*;

    if paths.len() < 2 {
        return None;
    }

    const ID_EDIT: i32 = 101;
    const ID_PREVIEW: i32 = 102;
    const ID_STATUS: i32 = 103;
    const ID_OK: i32 = 1;
    const ID_CANCEL: i32 = 2;

    struct State {
        paths: Vec<PathBuf>,
        edit: HWND,
        preview: HWND,
        status: HWND,
        ok_btn: HWND,
        dark: bool,
        bg_brush: HBRUSH,
        edit_brush: HBRUSH,
        result: Option<String>,
        done: bool,
    }

    thread_local! {
        static DLG_STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    fn refresh_preview() {
        DLG_STATE.with(|s| {
            let Ok(st) = s.try_borrow() else { return };
            let Some(st) = st.as_ref() else { return };
            let mut buf = [0u16; 512];
            let len = unsafe { GetWindowTextW(st.edit, &mut buf) } as usize;
            let pat = String::from_utf16_lossy(&buf[..len.min(buf.len())]);
            match batch_rename_plan(&st.paths, &pat) {
                Ok(plan) => {
                    let mut lines = String::new();
                    for (old, new_name) in plan.iter().take(200) {
                        let old_name = old.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
                        lines.push_str(&format!("{old_name}  \u{2192}  {new_name}\r\n"));
                    }
                    if plan.len() > 200 {
                        lines.push_str(&format!("... and {} more items\r\n", plan.len() - 200));
                    }
                    let w_lines = crate::wide::to_wide_z(&lines);
                    let w_ok = crate::wide::to_wide_z(&format!("Ready to rename {} items (Undo supported)", plan.len()));
                    unsafe {
                        let _ = SetWindowTextW(st.preview, crate::wide::pcw(&w_lines));
                        let _ = SetWindowTextW(st.status, crate::wide::pcw(&w_ok));
                        let _ = EnableWindow(st.ok_btn, true);
                    }
                }
                Err(err) => {
                    let w_err = crate::wide::to_wide_z(&err);
                    unsafe {
                        let _ = SetWindowTextW(st.status, crate::wide::pcw(&w_err));
                        let _ = EnableWindow(st.ok_btn, false);
                    }
                }
            }
        });
    }

    unsafe extern "system" fn dlg_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        crate::files::win::guard_wndproc(
            "ops::rename::dlg_proc",
            || unsafe { dlg_proc_inner(h, m, wp, lp) },
            || unsafe { DefWindowProcW(h, m, wp, lp) },
        )
    }

    unsafe fn dlg_proc_inner(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match m {
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC => {
                let hdc = HDC(wp.0 as *mut _);
                let out = DLG_STATE.with(|s| {
                    let g = s.borrow();
                    let st = g.as_ref()?;
                    let (fg, bg, br) = if st.dark { (0x00F0_F0F0, 0x0020_2020, st.bg_brush) } else { (0x001A_1A1A, 0x00F6_F6F6, st.bg_brush) };
                    let (fg, bg) = (contrast::bgr(fg, |c| c.ink), contrast::bgr(bg, |c| c.ground));
                    unsafe {
                        SetTextColor(hdc, windows::Win32::Foundation::COLORREF(fg));
                        SetBkColor(hdc, windows::Win32::Foundation::COLORREF(bg));
                    }
                    Some(LRESULT(br.0 as isize))
                });
                if let Some(r) = out {
                    return r;
                }
            }
            WM_CTLCOLOREDIT => {
                let hdc = HDC(wp.0 as *mut _);
                let out = DLG_STATE.with(|s| {
                    let g = s.borrow();
                    let st = g.as_ref()?;
                    let (fg, bg, br) = if st.dark { (0x00F4_F4F4, 0x002A_2A2A, st.edit_brush) } else { (0x0011_1111, 0x00FF_FFFF, st.edit_brush) };
                    let (fg, bg) = (contrast::bgr(fg, |c| c.ink), contrast::bgr(bg, |c| c.ground));
                    unsafe {
                        SetTextColor(hdc, windows::Win32::Foundation::COLORREF(fg));
                        SetBkColor(hdc, windows::Win32::Foundation::COLORREF(bg));
                    }
                    Some(LRESULT(br.0 as isize))
                });
                if let Some(r) = out {
                    return r;
                }
            }
            WM_COMMAND => {
                let id = (wp.0 & 0xFFFF) as i32;
                let code = ((wp.0 >> 16) & 0xFFFF) as u32;
                if id == ID_EDIT && code == EN_CHANGE {
                    refresh_preview();
                    return LRESULT(0);
                }
                if id == ID_OK {
                    let pat = DLG_STATE.with(|s| {
                        let g = s.borrow();
                        let st = g.as_ref()?;
                        let mut buf = [0u16; 512];
                        let len = unsafe { GetWindowTextW(st.edit, &mut buf) } as usize;
                        let p = String::from_utf16_lossy(&buf[..len.min(buf.len())]);
                        batch_rename_plan(&st.paths, &p).ok().map(|_| p)
                    });
                    if let Some(p) = pat {
                        DLG_STATE.with(|s| {
                            if let Some(st) = s.borrow_mut().as_mut() {
                                st.result = Some(p);
                                st.done = true;
                            }
                        });
                        let _ = unsafe { DestroyWindow(h) };
                    }
                    return LRESULT(0);
                }
                if id == ID_CANCEL {
                    DLG_STATE.with(|s| {
                        if let Some(st) = s.borrow_mut().as_mut() {
                            st.done = true;
                        }
                    });
                    let _ = unsafe { DestroyWindow(h) };
                    return LRESULT(0);
                }
            }
            WM_CLOSE => {
                DLG_STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        st.done = true;
                    }
                });
                let _ = unsafe { DestroyWindow(h) };
                return LRESULT(0);
            }
            _ => {}
        }
        unsafe { DefWindowProcW(h, m, wp, lp) }
    }

    let dark = crate::app_frame::want_dark();
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96) as i32;
    let sc = |v: i32| (v * dpi) / 96;
    let cls = w!("AetherRSBatchRenameDlg");
    let hinst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(dlg_proc),
        hInstance: hinst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: cls,
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dw = sc(560);
    let dh = sc(400);
    let mut orc = RECT::default();
    let _ = unsafe { GetWindowRect(owner, &mut orc) };
    let x = orc.left + ((orc.right - orc.left) - dw) / 2;
    let y = orc.top + ((orc.bottom - orc.top) - dh) / 2;
    let title = crate::wide::to_wide_z(&format!("Batch Rename ({} items)", paths.len()));
    let Ok(dlg) = (unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            cls,
            crate::wide::pcw(&title),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
            x.max(40),
            y.max(40),
            dw,
            dh,
            Some(owner),
            None,
            Some(hinst.into()),
            None,
        )
    }) else {
        return None;
    };
    crate::app_frame::apply_frame(dlg, dark, false);

    let font: HFONT = unsafe {
        let f = CreateFontW(
            -sc(14),
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
            w!("Segoe UI"),
        );
        if f.0.is_null() { HFONT(GetStockObject(DEFAULT_GUI_FONT).0) } else { f }
    };
    let font_b: HFONT = unsafe {
        CreateFontW(
            -sc(14),
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
            w!("Segoe UI"),
        )
    };

    let mut crc = RECT::default();
    let _ = unsafe { GetClientRect(dlg, &mut crc) };
    let cw = crc.right;
    let ch = crc.bottom;
    let pad = sc(16);

    let set_f = |hw: HWND, f: HFONT| unsafe {
        let _ = SendMessageW(hw, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
    };
    let mk = |class: PCWSTR, text: &str, style: WINDOW_STYLE, ex: WINDOW_EX_STYLE, x: i32, y: i32, w: i32, h: i32, id: i32| -> HWND {
        let wt = crate::wide::to_wide_z(text);
        let hw = unsafe {
            CreateWindowExW(
                ex,
                class,
                crate::wide::pcw(&wt),
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                w,
                h,
                Some(dlg),
                Some(HMENU(id as isize as *mut _)),
                Some(hinst.into()),
                None,
            )
        }
        .unwrap_or_default();
        set_f(hw, font);
        hw
    };

    let lbl1 = mk(w!("STATIC"), "Rename pattern:", WINDOW_STYLE(0), WINDOW_EX_STYLE(0), pad, sc(12), cw - 2 * pad, sc(20), 0);
    if !font_b.0.is_null() {
        set_f(lbl1, font_b);
    }
    let digits = paths.len().to_string().len().max(2);
    let def_pat = format!("{} {}", split_name(&paths[0]).0, "#".repeat(digits));
    let edit = mk(
        w!("EDIT"),
        &def_pat,
        WINDOW_STYLE(ES_AUTOHSCROLL as u32) | WS_TABSTOP | WS_BORDER,
        WINDOW_EX_STYLE(0),
        pad,
        sc(36),
        cw - 2 * pad,
        sc(28),
        ID_EDIT,
    );
    let _hint = mk(
        w!("STATIC"),
        "Patterns:  photo_##   |   2026_{name}   |   s/old/new/   |   lower:   |   upper:",
        WINDOW_STYLE(0),
        WINDOW_EX_STYLE(0),
        pad,
        sc(70),
        cw - 2 * pad,
        sc(18),
        0,
    );
    let lbl2 = mk(w!("STATIC"), "Live preview:", WINDOW_STYLE(0), WINDOW_EX_STYLE(0), pad, sc(96), cw - 2 * pad, sc(20), 0);
    if !font_b.0.is_null() {
        set_f(lbl2, font_b);
    }
    let preview = mk(
        w!("EDIT"),
        "",
        WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | ES_AUTOHSCROLL) as u32) | WS_VSCROLL | WS_BORDER,
        WINDOW_EX_STYLE(0),
        pad,
        sc(118),
        cw - 2 * pad,
        (ch - sc(196)).max(sc(80)),
        ID_PREVIEW,
    );
    let status = mk(w!("STATIC"), "", WINDOW_STYLE(0), WINDOW_EX_STYLE(0), pad, ch - sc(68), cw - 2 * pad, sc(20), ID_STATUS);
    let btn_w = sc(96);
    let btn_h = sc(30);
    let ok_btn = mk(
        w!("BUTTON"),
        "Rename",
        WINDOW_STYLE(BS_DEFPUSHBUTTON as u32) | WS_TABSTOP,
        WINDOW_EX_STYLE(0),
        cw - pad - btn_w * 2 - sc(8),
        ch - pad - btn_h,
        btn_w,
        btn_h,
        ID_OK,
    );
    let _cancel_btn = mk(
        w!("BUTTON"),
        "Cancel",
        WINDOW_STYLE(BS_PUSHBUTTON as u32) | WS_TABSTOP,
        WINDOW_EX_STYLE(0),
        cw - pad - btn_w,
        ch - pad - btn_h,
        btn_w,
        btn_h,
        ID_CANCEL,
    );

    let bg_brush = unsafe { CreateSolidBrush(windows::Win32::Foundation::COLORREF(contrast::bgr(if dark { 0x0020_2020 } else { 0x00F6_F6F6 }, |c| c.ground))) };
    let edit_brush = unsafe { CreateSolidBrush(windows::Win32::Foundation::COLORREF(contrast::bgr(if dark { 0x002A_2A2A } else { 0x00FF_FFFF }, |c| c.ground))) };
    DLG_STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            paths: paths.to_vec(),
            edit,
            preview,
            status,
            ok_btn,
            dark,
            bg_brush,
            edit_brush,
            result: None,
            done: false,
        });
    });
    refresh_preview();

    unsafe {
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(dlg, SW_SHOW);
        let _ = SetFocus(Some(edit));
        let _ = SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
    let mut msg = MSG::default();
    while !DLG_STATE.with(|s| s.borrow().as_ref().is_none_or(|st| st.done)) {
        if unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 <= 0 {
            break;
        }
        if msg.message == WM_KEYDOWN {
            if msg.wParam.0 == 0x1B {
                let _ = unsafe { PostMessageW(Some(dlg), WM_COMMAND, WPARAM(ID_CANCEL as usize), LPARAM(0)) };
                continue;
            }
            if msg.wParam.0 == 0x0D {
                let _ = unsafe { PostMessageW(Some(dlg), WM_COMMAND, WPARAM(ID_OK as usize), LPARAM(0)) };
                continue;
            }
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    unsafe {
        let _ = EnableWindow(owner, true);
        let _ = SetForegroundWindow(owner);
        let _ = DeleteObject(bg_brush.into());
        let _ = DeleteObject(edit_brush.into());
        if !font_b.0.is_null() {
            let _ = DeleteObject(font_b.into());
        }
        let _ = DeleteObject(font.into());
    }
    DLG_STATE.with(|s| s.borrow_mut().take().and_then(|st| st.result))
}

/// F2 with more than one item selected (or right-click "Batch rename..."): open live-preview Batch Rename dialog.
pub(crate) fn rename_begin(w: &mut FmWin) -> bool {
    if w.n_sel < 2 {
        return false;
    }
    let paths = selection_paths(w);
    if paths.len() < 2 {
        return false;
    }
    if let Some(pattern) = show_batch_rename_dialog(w.h, &paths) {
        w.ops.prompt = Some(Prompt::Rename(paths));
        rename_apply(w, &pattern);
    }
    true
}

/// Lets the person type a new name for the focused item, in its place.
pub(crate) fn rename_focused(w: &mut FmWin) {
    use windows::Win32::UI::Shell::SVSI_EDIT;
    if crate::files::asks::found(w.h).is_some() {
        fm_status(w, "Use \"Open file location\" to rename a search result", true);
        return;
    }
    let Some(fv) = fm_active(w).and_then(|t| fm_current_view(t)).and_then(|sv| sv.cast::<IFolderView2>().ok()) else { return };
    // SAFETY: active view owned by the UI thread.
    unsafe {
        if let Ok(i) = fv.GetFocusedItem() {
            let _ = fv.SelectItem(i, SVSI_EDIT.0 as u32);
        }
    }
}

/// Use the address box as input `text` (all selected) for `p`.
pub(crate) fn prompt_begin(w: &mut FmWin, p: Prompt, text: &str) {
    w.ops.prompt = Some(p);
    crate::files::chrome::addr_edit(w, true);
    let t = crate::wide::to_wide_z(text);
    // SAFETY: address box owned by this window.
    unsafe {
        let _ = SetWindowTextW(w.addr, crate::wide::pcw(&t));
        let _ = SendMessageW(w.addr, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
}

pub(crate) fn rename_pending(w: &FmWin) -> bool {
    w.ops.prompt.is_some()
}

/// Esc / the address box lost focus.
pub(crate) fn rename_cancel(w: &mut FmWin) {
    if w.ops.prompt.take().is_some() {
        fm_status(w, "", false);
    }
}

/// Name `i` (starting at 1) from the pattern: a run of `#` becomes a zero-padded number; without `#` the number is appended.
pub(crate) fn expand(pattern: &str, i: usize) -> String {
    let Some(start) = pattern.find('#') else { return format!("{pattern} {i}") };
    let len = pattern[start..].chars().take_while(|&c| c == '#').count();
    format!("{}{:0len$}{}", &pattern[..start], i, &pattern[start + len..])
}

/// Build a validated, collision-checked batch rename plan (`B2` / `71-2`).
/// Supported patterns:
/// - `prefix_##` (zero-padded counter at `#` run)
/// - `{name}` (original stem), `{n}` (1-based counter) — e.g. `2026_{name}` or `{name}_{n}`
/// - `s/find/replace/` (replace substring in original stem)
/// - `lower:` / `upper:` (case transform on original stem)
pub fn batch_rename_plan(paths: &[PathBuf], pattern: &str) -> Result<Vec<(PathBuf, String)>, String> {
    let pat = pattern.trim();
    if pat.is_empty() {
        return Err("Empty rename pattern".into());
    }
    let mut plan = Vec::with_capacity(paths.len());
    let mut seen: Vec<(PathBuf, String)> = Vec::with_capacity(paths.len());

    let replace_pair = pat
        .strip_prefix("s/")
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|inner| inner.split_once('/'));

    for (idx, p) in paths.iter().enumerate() {
        let (stem, ext) = split_name(p);
        let new_stem = if let Some((from, to)) = replace_pair {
            if from.is_empty() {
                return Err("Find text cannot be empty".into());
            }
            stem.replace(from, to)
        } else if pat.eq_ignore_ascii_case("lower:") {
            stem.to_lowercase()
        } else if pat.eq_ignore_ascii_case("upper:") {
            stem.to_uppercase()
        } else if pat.contains("{name}") || pat.contains("{n}") {
            // The numbers first: a name may have a # of its own.
            let numbered = if pat.contains('#') { expand(pat, idx + 1) } else { pat.to_string() };
            numbered.replace("{n}", &(idx + 1).to_string()).replace("{name}", &stem)
        } else {
            expand(pat, idx + 1)
        };
        if new_stem.is_empty() || new_stem.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
            return Err(format!("Invalid resulting name: {new_stem}"));
        }
        let full_name = format!("{new_stem}{ext}");
        if full_name.ends_with('.') || full_name.ends_with(' ') {
            return Err(format!("Invalid resulting name: {full_name}"));
        }
        const RESERVED: &[&str] = &[
            "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
            "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
        ];
        let base_upper = full_name.split('.').next().unwrap_or(&full_name).to_ascii_uppercase();
        if RESERVED.contains(&base_upper.as_str()) {
            return Err(format!("Reserved Windows device name: {full_name}"));
        }
        let parent = p.parent().unwrap_or(Path::new("")).to_path_buf();
        let low = full_name.to_lowercase();
        if seen.iter().any(|(d, n)| *d == parent && *n == low) {
            return Err(format!("Name collision: \"{full_name}\" would be produced twice"));
        }
        seen.push((parent, low));
        plan.push((p.clone(), full_name));
    }
    Ok(plan)
}

/// Enter in the address box during batch rename.
pub(crate) fn rename_apply(w: &mut FmWin, pattern: &str) {
    let paths = match w.ops.prompt.take() {
        Some(Prompt::Rename(p)) => p,
        Some(Prompt::Tags(p)) => return crate::files::ops::rating::tags_apply(w, p, pattern),
        None => return,
    };
    let plan = match batch_rename_plan(&paths, pattern) {
        Ok(p) => p,
        Err(msg) => {
            fm_status(w, &msg, true);
            return;
        }
    };
    ingest_copy_journal();
    let mut rename_pairs: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut skipped_init = 0usize;
    let res = (|| -> windows::core::Result<bool> {
        let op = file_op(w.h, 0)?;
        for (p, name) in &plan {
            let Some(item) = item_of(p) else {
                skipped_init += 1;
                continue;
            };
            if let Some(parent) = p.parent() {
                rename_pairs.push((p.clone(), parent.join(name)));
            }
            // SAFETY: valid item; the name is copied by IFileOperation.
            unsafe { op.RenameItem(&item, &HSTRING::from(name.as_str()), None)? };
        }
        // SAFETY: operation owned by the UI thread.
        unsafe { op.PerformOperations()? };
        let aborted = unsafe { op.GetAnyOperationsAborted() }.map(|b| b.as_bool()).unwrap_or(false);
        Ok(aborted)
    })();
    let done: Vec<(PathBuf, PathBuf)> = rename_pairs
        .into_iter()
        // Skipped items keep their old name; the new name then belongs to another file.
        .filter(|(old, np)| np.exists() && !old.exists())
        .collect();
    let done_count = done.len();
    if !done.is_empty() {
        push_undo(now_ms(), UndoOp::Rename { pairs: done });
    }
    match res {
        Ok(false) if skipped_init == 0 && done_count == paths.len() => {
            fm_status(w, &format!("{done_count} item(s) renamed"), false);
        }
        Ok(_) => {
            fm_status(w, &format!("{done_count} of {} item(s) renamed", paths.len()), done_count == 0);
        }
        Err(e) => {
            if done_count > 0 {
                fm_status(w, &format!("{done_count} of {} item(s) renamed ({})", paths.len(), e.message()), true);
            } else {
                fm_status(w, &format!("Could not rename: {}", e.message()), true);
            }
        }
    }
}
