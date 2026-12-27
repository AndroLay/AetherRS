//! Default Apps & File Association resolver (O5).
//!
//! Reads the actual registered Windows handler (`UserChoiceLatest\ProgId` -> `UserChoice\ProgId` ->
//! `AssocQueryStringW`) and reconciles AetherRS's per-extension `Always` override (`HKCU\Software\AetherRS\FileAssoc\.ext`)
//! so that the displayed file icon and the application that actually opens the file NEVER contradict each other.
//! Never bypasses Windows UserChoice/UCPD protection.

use std::path::Path;

use windows::Win32::UI::Shell::{
    AssocQueryStringW, SHChangeNotify, ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_EXECUTABLE, ASSOCSTR_FRIENDLYAPPNAME,
    SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
};

use crate::reg;
use crate::wide::{pcw, to_wide_z};

const AETHER_ASSOC_KEY: &str = r"Software\AetherRS\FileAssoc";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedAssoc {
    /// Extension (e.g. `".md"`) or protocol (e.g. `"https"`).
    pub target: String,
    pub prog_id: String,
    pub app_name: String,
    pub exe_path: String,
    /// True when `HKCU\Software\AetherRS\FileAssoc\.ext` holds an active `Always` override.
    pub from_aether_override: bool,
}

impl ResolvedAssoc {
    pub fn summary(&self) -> String {
        let name = if !self.app_name.is_empty() {
            self.app_name.clone()
        } else if !self.exe_path.is_empty() {
            Path::new(&self.exe_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&self.exe_path)
                .to_string()
        } else if !self.prog_id.is_empty() {
            self.prog_id.clone()
        } else {
            "No default app set".to_string()
        };
        if self.from_aether_override {
            format!("{name} (AetherRS default)")
        } else {
            name
        }
    }
}

fn assoc_query(target: &str, which: windows::Win32::UI::Shell::ASSOCSTR) -> String {
    let w = to_wide_z(target);
    let mut buf = [0u16; 520];
    let mut len = buf.len() as u32;
    // SAFETY: wide input and writable output buffer with explicit length.
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_IGNOREUNKNOWN,
            which,
            pcw(&w),
            windows::core::PCWSTR::null(),
            Some(windows::core::PWSTR(buf.as_mut_ptr())),
            &mut len,
        )
    };
    if hr.is_ok() && len > 1 {
        let end = buf.iter().position(|&c| c == 0).unwrap_or((len as usize).min(buf.len()));
        String::from_utf16_lossy(&buf[..end]).trim().to_string()
    } else {
        String::new()
    }
}

/// Read the active Windows `UserChoiceLatest\ProgId` (Win11 24H2/25H2) or `UserChoice\ProgId` for a file extension.
pub fn windows_ext_prog_id(ext_with_dot: &str) -> Option<String> {
    let ext = normalize_ext(ext_with_dot);
    let latest = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\UserChoiceLatest\ProgId");
    if let Some(p) = reg::get_string(&latest, "ProgId").filter(|s| !s.trim().is_empty()) {
        return Some(p);
    }
    let classic = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\UserChoice");
    reg::get_string(&classic, "ProgId").filter(|s| !s.trim().is_empty())
}

/// Read the active Windows `UserChoiceLatest\ProgId` or `UserChoice\ProgId` for a URL protocol (`http`, `https`, `mailto`).
pub fn windows_proto_prog_id(scheme: &str) -> Option<String> {
    let sc = scheme.trim().trim_end_matches(':').to_ascii_lowercase();
    let latest = format!(r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\{sc}\UserChoiceLatest\ProgId");
    if let Some(p) = reg::get_string(&latest, "ProgId").filter(|s| !s.trim().is_empty()) {
        return Some(p);
    }
    let classic = format!(r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\{sc}\UserChoice");
    reg::get_string(&classic, "ProgId").filter(|s| !s.trim().is_empty())
}

pub fn normalize_ext(ext: &str) -> String {
    let e = ext.trim().to_ascii_lowercase();
    if e.starts_with('.') { e } else { format!(".{e}") }
}

/// Parse stored AetherRS `Always` override value.
/// Canonical format written by `openwith::save_user_default`:
/// `exe_path|ui_name`, `exe_path|ui_name|aumid`, or `exe_path|ui_name|aumid|cmd_template`.
/// Also handles legacy `"app_name|exe_path"` and single plain path/ProgId values.
/// Returns `(ui_name, exe_or_aumid)`.
pub fn parse_aether_override(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.contains('|') {
        return Some((String::new(), trimmed.to_string()));
    }
    let mut parts = trimmed.splitn(4, '|');
    let p0 = parts.next().unwrap_or("").trim();
    let p1 = parts.next().unwrap_or("").trim();
    let p2 = parts.next().unwrap_or("").trim();
    let looks_like_target = |s: &str| {
        s.contains('\\')
            || s.contains('/')
            || s.contains('!')
            || s.to_ascii_lowercase().ends_with(".exe")
    };
    // Backwards-compatibility: legacy "App Name|C:\path\app.exe" order.
    if !p0.is_empty() && !looks_like_target(p0) && !p1.is_empty() && looks_like_target(p1) {
        return Some((p0.to_string(), p1.to_string()));
    }
    // Canonical openwith.rs order: "exe_path|ui_name|aumid|cmd_template".
    let target = if !p0.is_empty() {
        p0
    } else if !p2.is_empty() {
        p2
    } else {
        p1
    };
    if target.is_empty() {
        return None;
    }
    let name = if !p1.is_empty() { p1.to_string() } else { String::new() };
    Some((name, target.to_string()))
}

/// Save a per-user AetherRS default app override in the exact canonical format read by `openwith.rs`,
/// and immediately refresh File Explorer icon caches so displayed icons and file opening stay in sync.
pub fn set_aether_override(
    ext_with_dot: &str,
    exe_path: &str,
    ui_name: &str,
    aumid: &str,
    cmd_template: &str,
) -> Result<String, String> {
    let ext = normalize_ext(ext_with_dot);
    if ext.len() < 2 {
        return Err("Invalid file extension".into());
    }
    let clean_name = if !ui_name.trim().is_empty() {
        ui_name.trim().to_string()
    } else if !exe_path.trim().is_empty() {
        Path::new(exe_path.trim())
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("App")
            .to_string()
    } else {
        "App".to_string()
    };
    let val = if !cmd_template.trim().is_empty() {
        format!("{}|{}|{}|{}", exe_path.trim(), clean_name, aumid.trim(), cmd_template.trim())
    } else if !aumid.trim().is_empty() {
        format!("{}|{}|{}", exe_path.trim(), clean_name, aumid.trim())
    } else {
        format!("{}|{}", exe_path.trim(), clean_name)
    };
    if !reg::set_string(AETHER_ASSOC_KEY, &ext, &val) {
        return Err(format!("Could not save default app for {ext}"));
    }
    refresh_icon_caches();
    Ok(format!("Default app for {ext} set to {clean_name}"))
}

/// Clear the AetherRS override for one specific file extension so Windows default is used again.
pub fn clear_aether_override_for(ext_with_dot: &str) -> String {
    let ext = normalize_ext(ext_with_dot);
    let _ = reg::delete_value(AETHER_ASSOC_KEY, &ext);
    refresh_icon_caches();
    format!("Reset {ext} to Windows default")
}

/// Read an active, still-installed AetherRS `Always` override for `ext_with_dot`.
/// Automatically ignores stale overrides whose executable was uninstalled.
pub fn aether_override_for(ext_with_dot: &str) -> Option<(String, String)> {
    let ext = normalize_ext(ext_with_dot);
    let raw = reg::get_string(AETHER_ASSOC_KEY, &ext)?;
    let (name, target) = parse_aether_override(&raw)?;
    if target.contains('\\') && !Path::new(&target).is_file() {
        // Target executable was uninstalled: do not return a broken handler or stale icon.
        let _ = reg::delete_value(AETHER_ASSOC_KEY, &ext);
        return None;
    }
    Some((name, target))
}

/// Resolve the true effective default application for a file extension (e.g. `".md"`).
/// Guarantees both File Explorer icons and file opening follow the exact same source of truth.
pub fn resolve_extension(ext_with_dot: &str) -> ResolvedAssoc {
    let ext = normalize_ext(ext_with_dot);
    if let Some((ov_name, ov_target)) = aether_override_for(&ext) {
        let exe_path = if ov_target.contains('\\') {
            ov_target.clone()
        } else {
            assoc_query(&ov_target, ASSOCSTR_EXECUTABLE)
        };
        let app_name = if !ov_name.is_empty() {
            ov_name
        } else if !exe_path.is_empty() {
            Path::new(&exe_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string()
        } else {
            assoc_query(&ov_target, ASSOCSTR_FRIENDLYAPPNAME)
        };
        return ResolvedAssoc {
            target: ext,
            prog_id: ov_target,
            app_name,
            exe_path,
            from_aether_override: true,
        };
    }
    let prog_id = windows_ext_prog_id(&ext).unwrap_or_default();
    let query_key = if !prog_id.is_empty() { prog_id.as_str() } else { ext.as_str() };
    let mut app_name = assoc_query(query_key, ASSOCSTR_FRIENDLYAPPNAME);
    let mut exe_path = assoc_query(query_key, ASSOCSTR_EXECUTABLE);
    if app_name.is_empty() && query_key != ext.as_str() {
        app_name = assoc_query(&ext, ASSOCSTR_FRIENDLYAPPNAME);
    }
    if exe_path.is_empty() && query_key != ext.as_str() {
        exe_path = assoc_query(&ext, ASSOCSTR_EXECUTABLE);
    }
    ResolvedAssoc {
        target: ext,
        prog_id,
        app_name,
        exe_path,
        from_aether_override: false,
    }
}

/// Resolve the true effective default application for a protocol (`"https"`, `"http"`, `"mailto"`).
pub fn resolve_protocol(scheme: &str) -> ResolvedAssoc {
    let sc = scheme.trim().trim_end_matches(':').to_ascii_lowercase();
    let prog_id = windows_proto_prog_id(&sc).unwrap_or_default();
    let query_key = if !prog_id.is_empty() { prog_id.as_str() } else { sc.as_str() };
    let app_name = assoc_query(query_key, ASSOCSTR_FRIENDLYAPPNAME);
    let exe_path = assoc_query(query_key, ASSOCSTR_EXECUTABLE);
    ResolvedAssoc {
        target: sc,
        prog_id,
        app_name,
        exe_path,
        from_aether_override: false,
    }
}

/// Clear all AetherRS per-extension `Always` overrides and immediately refresh icon caches.
pub fn clear_aether_overrides() -> String {
    for &ext in COMMON_EXTS {
        let _ = reg::delete_value(AETHER_ASSOC_KEY, ext);
    }
    refresh_icon_caches();
    "Cleared AetherRS overrides and refreshed file icons".into()
}

/// Interactive dark/light-themed Default App Picker for a file extension (e.g. `".md"`).
/// Lists all discovered Windows + AetherRS apps for `ext_with_dot`, plus Browse (`.exe`),
/// Reset to Windows default, and Open Windows Default Apps.
/// Returns `Ok(Some(status_message))` when the user changed or reset the default, `Ok(None)` if cancelled.
pub fn show_default_app_picker(
    owner: windows::Win32::Foundation::HWND,
    ext_with_dot: &str,
) -> Result<Option<String>, String> {
    use std::cell::RefCell;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateFontW, CreateSolidBrush, DeleteObject, GetStockObject, SetBkColor, SetTextColor,
        CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_GUI_FONT, DEFAULT_PITCH,
        FF_SWISS, FW_NORMAL, FW_SEMIBOLD, HBRUSH, HDC, HFONT, OUT_DEFAULT_PRECIS,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH};
    use windows::Win32::UI::WindowsAndMessaging::*;

    let ext = normalize_ext(ext_with_dot);
    let current = resolve_extension(&ext);
    let dummy = format!("file{ext}");
    let apps = crate::files::openwith::enumerate_handlers(Path::new(&dummy));

    #[derive(Clone)]
    struct Entry {
        name: String,
        exe: String,
        aumid: String,
        cmd: String,
        label: String,
    }
    let mut entries: Vec<Entry> = Vec::new();
    for a in apps {
        let exe = if Path::new(&a.raw_name).is_file() {
            a.raw_name.clone()
        } else if Path::new(&a.icon_path).is_file() && a.icon_path.to_ascii_lowercase().ends_with(".exe") {
            a.icon_path.clone()
        } else {
            String::new()
        };
        let aumid = a.aumid.clone().unwrap_or_default();
        let cmd = a.cmd_template.clone().unwrap_or_default();
        if exe.is_empty() && aumid.is_empty() && cmd.is_empty() {
            continue;
        }
        let tag = if !a.subtitle.is_empty() {
            format!("{}  \u{2014}  {}", a.ui_name, a.subtitle)
        } else if !exe.is_empty() {
            format!("{}  ({})", a.ui_name, exe)
        } else {
            a.ui_name.clone()
        };
        entries.push(Entry {
            name: a.ui_name,
            exe,
            aumid,
            cmd,
            label: tag,
        });
    }

    const ID_LIST: i32 = 201;
    const ID_OK: i32 = 1;
    const ID_CANCEL: i32 = 2;
    const ID_BROWSE: i32 = 203;
    const ID_RESET: i32 = 204;
    const ID_WIN: i32 = 205;

    enum PickOutcome {
        Cancelled,
        Set(Entry),
        Browse,
        Reset,
        OpenWindows,
    }

    struct State {
        entries: Vec<Entry>,
        list: HWND,
        dark: bool,
        bg_brush: HBRUSH,
        list_brush: HBRUSH,
        outcome: PickOutcome,
        done: bool,
    }

    thread_local! {
        static PICK_STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn dlg_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match m {
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC => {
                let hdc = HDC(wp.0 as *mut _);
                let out = PICK_STATE.with(|s| {
                    let g = s.borrow();
                    let st = g.as_ref()?;
                    let (fg, bg) = if st.dark { (0x00F0_F0F0, 0x0020_2020) } else { (0x001A_1A1A, 0x00F6_F6F6) };
                    unsafe {
                        SetTextColor(hdc, COLORREF(fg));
                        SetBkColor(hdc, COLORREF(bg));
                    }
                    Some(LRESULT(st.bg_brush.0 as isize))
                });
                if let Some(r) = out {
                    return r;
                }
            }
            WM_CTLCOLORLISTBOX => {
                let hdc = HDC(wp.0 as *mut _);
                let out = PICK_STATE.with(|s| {
                    let g = s.borrow();
                    let st = g.as_ref()?;
                    let (fg, bg) = if st.dark { (0x00F4_F4F4, 0x002A_2A2A) } else { (0x0011_1111, 0x00FF_FFFF) };
                    unsafe {
                        SetTextColor(hdc, COLORREF(fg));
                        SetBkColor(hdc, COLORREF(bg));
                    }
                    Some(LRESULT(st.list_brush.0 as isize))
                });
                if let Some(r) = out {
                    return r;
                }
            }
            WM_COMMAND => {
                let id = (wp.0 & 0xFFFF) as i32;
                let code = ((wp.0 >> 16) & 0xFFFF) as u32;
                if id == ID_OK || (id == ID_LIST && code == LBN_DBLCLK) {
                    PICK_STATE.with(|s| {
                        if let Some(st) = s.borrow_mut().as_mut() {
                            let sel = unsafe { SendMessageW(st.list, LB_GETCURSEL, None, None) }.0;
                            if sel >= 0 && (sel as usize) < st.entries.len() {
                                st.outcome = PickOutcome::Set(st.entries[sel as usize].clone());
                                st.done = true;
                            }
                        }
                    });
                    if PICK_STATE.with(|s| s.borrow().as_ref().is_some_and(|st| st.done)) {
                        let _ = unsafe { DestroyWindow(h) };
                    }
                    return LRESULT(0);
                }
                if id == ID_BROWSE || id == ID_RESET || id == ID_WIN || id == ID_CANCEL {
                    PICK_STATE.with(|s| {
                        if let Some(st) = s.borrow_mut().as_mut() {
                            st.outcome = match id {
                                ID_BROWSE => PickOutcome::Browse,
                                ID_RESET => PickOutcome::Reset,
                                ID_WIN => PickOutcome::OpenWindows,
                                _ => PickOutcome::Cancelled,
                            };
                            st.done = true;
                        }
                    });
                    let _ = unsafe { DestroyWindow(h) };
                    return LRESULT(0);
                }
            }
            WM_CLOSE => {
                PICK_STATE.with(|s| {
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
    let cls = w!("AetherRSDefaultAppPickerDlg");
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

    let dw = sc(540);
    let dh = sc(450);
    let mut orc = RECT::default();
    let _ = unsafe { GetWindowRect(owner, &mut orc) };
    let x = orc.left + ((orc.right - orc.left) - dw) / 2;
    let y = orc.top + ((orc.bottom - orc.top) - dh) / 2;
    let title_w = to_wide_z(&format!("Choose default app for {ext}"));
    let Ok(dlg) = (unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            cls,
            pcw(&title_w),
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
        return Err("Could not open default app picker".into());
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
    let (cw, ch, pad) = (crc.right, crc.bottom, sc(16));
    let set_f = |hw: HWND, f: HFONT| unsafe {
        let _ = SendMessageW(hw, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
    };
    let mk = |class: PCWSTR, text: &str, style: WINDOW_STYLE, x: i32, y: i32, w: i32, h: i32, id: i32| -> HWND {
        let wt = to_wide_z(text);
        let hw = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                pcw(&wt),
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

    let cur_lbl = format!("Current default for {ext}: {}", current.summary());
    let hdr = mk(w!("STATIC"), &cur_lbl, WINDOW_STYLE(0), pad, sc(12), cw - 2 * pad, sc(22), 0);
    if !font_b.0.is_null() {
        set_f(hdr, font_b);
    }
    let _sub = mk(
        w!("STATIC"),
        "Select an installed app below, or browse for any .exe on your PC:",
        WINDOW_STYLE(0),
        pad,
        sc(36),
        cw - 2 * pad,
        sc(18),
        0,
    );
    let list_h = (ch - sc(160)).max(sc(140));
    let list = mk(
        w!("LISTBOX"),
        "",
        WINDOW_STYLE((LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32) | WS_VSCROLL | WS_BORDER | WS_TABSTOP,
        pad,
        sc(60),
        cw - 2 * pad,
        list_h,
        ID_LIST,
    );
    let mut initial_sel: Option<usize> = None;
    for (i, e) in entries.iter().enumerate() {
        let wl = to_wide_z(&e.label);
        unsafe {
            let _ = SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(wl.as_ptr() as isize)));
        }
        if initial_sel.is_none()
            && ((!current.exe_path.is_empty() && e.exe.eq_ignore_ascii_case(&current.exe_path))
                || (!current.app_name.is_empty() && e.name.eq_ignore_ascii_case(&current.app_name)))
        {
            initial_sel = Some(i);
        }
    }
    if !entries.is_empty() {
        let idx = initial_sel.unwrap_or(0);
        unsafe {
            let _ = SendMessageW(list, LB_SETCURSEL, Some(WPARAM(idx)), None);
        }
    }

    let row1_y = ch - sc(90);
    let row2_y = ch - sc(48);
    let bh = sc(30);
    let _browse = mk(w!("BUTTON"), "Choose app (.exe)...", WINDOW_STYLE(BS_PUSHBUTTON as u32) | WS_TABSTOP, pad, row1_y, sc(164), bh, ID_BROWSE);
    let _reset = mk(w!("BUTTON"), "Reset to Windows default", WINDOW_STYLE(BS_PUSHBUTTON as u32) | WS_TABSTOP, pad + sc(172), row1_y, sc(178), bh, ID_RESET);
    let _win = mk(w!("BUTTON"), "Windows Settings", WINDOW_STYLE(BS_PUSHBUTTON as u32) | WS_TABSTOP, cw - pad - sc(142), row1_y, sc(142), bh, ID_WIN);
    let ok = mk(w!("BUTTON"), "Set as default", WINDOW_STYLE(BS_DEFPUSHBUTTON as u32) | WS_TABSTOP, cw - pad - sc(224), row2_y, sc(120), bh, ID_OK);
    if entries.is_empty() {
        unsafe {
            let _ = EnableWindow(ok, false);
        }
    }
    let _cancel = mk(w!("BUTTON"), "Cancel", WINDOW_STYLE(BS_PUSHBUTTON as u32) | WS_TABSTOP, cw - pad - sc(96), row2_y, sc(96), bh, ID_CANCEL);

    let bg_brush = unsafe { CreateSolidBrush(COLORREF(if dark { 0x0020_2020 } else { 0x00F6_F6F6 })) };
    let list_brush = unsafe { CreateSolidBrush(COLORREF(if dark { 0x002A_2A2A } else { 0x00FF_FFFF })) };
    PICK_STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            entries,
            list,
            dark,
            bg_brush,
            list_brush,
            outcome: PickOutcome::Cancelled,
            done: false,
        });
    });

    unsafe {
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(dlg, SW_SHOW);
        let _ = SetFocus(Some(list));
    }
    let mut msg = MSG::default();
    while !PICK_STATE.with(|s| s.borrow().as_ref().is_none_or(|st| st.done)) {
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
        let _ = DeleteObject(list_brush.into());
        if !font_b.0.is_null() {
            let _ = DeleteObject(font_b.into());
        }
        let _ = DeleteObject(font.into());
    }

    let outcome = PICK_STATE
        .with(|s| s.borrow_mut().take().map(|st| st.outcome))
        .unwrap_or(PickOutcome::Cancelled);

    match outcome {
        PickOutcome::Cancelled => Ok(None),
        PickOutcome::Set(e) => set_aether_override(&ext, &e.exe, &e.name, &e.aumid, &e.cmd).map(Some),
        PickOutcome::Reset => Ok(Some(clear_aether_override_for(&ext))),
        PickOutcome::OpenWindows => {
            if !crate::shell_ipc::ask_shell_open("ms-settings:defaultapps") {
                let target = to_wide_z("ms-settings:defaultapps");
                unsafe {
                    let _ = windows::Win32::UI::Shell::ShellExecuteW(
                        Some(owner),
                        w!("open"),
                        pcw(&target),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SW_SHOWNORMAL,
                    );
                }
            }
            Ok(Some(format!("Opened Windows Default Apps for {ext}")))
        }
        PickOutcome::Browse => {
            let picked: Option<String> = (|| -> Option<String> {
                unsafe {
                    let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
                    let _ = dlg.SetOptions(FOS_FORCEFILESYSTEM);
                    let _ = dlg.SetTitle(w!("Choose program (.exe)"));
                    let spec = [COMDLG_FILTERSPEC { pszName: w!("Programs (*.exe)"), pszSpec: w!("*.exe") }];
                    let _ = dlg.SetFileTypes(&spec);
                    if dlg.Show(Some(owner)).is_ok() {
                        dlg.GetResult().ok().and_then(|it| {
                            let p = it.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                            let s = p.to_string().ok();
                            CoTaskMemFree(Some(p.0 as _));
                            s
                        })
                    } else {
                        None
                    }
                }
            })();
            if let Some(exe) = picked {
                let name = Path::new(&exe)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("App")
                    .to_string();
                set_aether_override(&ext, &exe, &name, "", "").map(Some)
            } else {
                Ok(None)
            }
        }
    }
}

/// Notify Windows Shell and AetherRS File Explorer's async icon pipeline that file associations changed.
pub fn refresh_icon_caches() {
    crate::files::icon_pipeline::bump_assoc_epoch();
    // SAFETY: standard Shell association change broadcast.
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

pub const COMMON_EXTS: &[&str] = &[
    ".md", ".txt", ".pdf", ".jpg", ".png", ".mp4", ".mp3", ".zip", ".html", ".csv", ".json",
];

pub const COMMON_PROTOS: &[(&str, &str)] = &[
    ("https", "Web browser (HTTPS)"),
    ("http", "Web links (HTTP)"),
    ("mailto", "Email links (mailto)"),
];
