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
/// Modern Fluent Direct2D/Canvas Default App Picker dialog (`aether_core::canvas::Canvas`).
/// Replaces the legacy Win32 LISTBOX/BUTTON dialog with real app icons, live search filtering,
/// smooth scrolling, theme-aware Fluent cards, keyboard navigation, Browse (.exe), Reset, and Windows Settings.
pub fn show_default_app_picker(
    owner: windows::Win32::Foundation::HWND,
    ext_with_dot: &str,
) -> Result<Option<String>, String> {
    use std::cell::RefCell;
    use aether_core::canvas::{accent, tint, Canvas, Color, Font, Rect as CR};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, SHGetFileInfoW, FOS_FORCEFILESYSTEM, SHFILEINFOW,
        SHGFI_ICON, SHGFI_LARGEICON, SIGDN_FILESYSPATH,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;

    let ext = normalize_ext(ext_with_dot);
    let current = resolve_extension(&ext);
    let dummy = format!("file{ext}");
    let apps = crate::files::openwith::enumerate_handlers(Path::new(&dummy));

    #[derive(Clone)]
    struct Entry {
        name: String,
        subtitle: String,
        exe: String,
        aumid: String,
        cmd: String,
        is_current: bool,
        icon: HICON,
    }

    fn load_app_icon(path: &str) -> HICON {
        if path.is_empty() || !Path::new(path).exists() {
            return HICON::default();
        }
        let w = to_wide_z(path);
        let mut sfi = SHFILEINFOW::default();
        // SAFETY: SHGetFileInfoW fills sfi; caller owns returned hIcon and destroys it on Drop.
        let ok = unsafe {
            SHGetFileInfoW(
                pcw(&w),
                windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
                Some(&mut sfi),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            )
        };
        if ok != 0 { sfi.hIcon } else { HICON::default() }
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
        let is_current = (!current.exe_path.is_empty() && exe.eq_ignore_ascii_case(&current.exe_path))
            || (!current.app_name.is_empty() && a.ui_name.eq_ignore_ascii_case(&current.app_name));
        let subtitle = if !a.subtitle.is_empty() {
            a.subtitle.clone()
        } else if !exe.is_empty() {
            exe.clone()
        } else {
            "Windows Store / Packaged App".to_string()
        };
        let icon_src = if !exe.is_empty() {
            exe.as_str()
        } else if Path::new(&a.icon_path).is_file() {
            a.icon_path.as_str()
        } else {
            ""
        };
        let icon = load_app_icon(icon_src);
        entries.push(Entry {
            name: a.ui_name,
            subtitle,
            exe,
            aumid,
            cmd,
            is_current,
            icon,
        });
    }
    // Bubble current default to the top so user sees it immediately.
    if let Some(pos) = entries.iter().position(|e| e.is_current) {
        if pos > 0 {
            let cur = entries.remove(pos);
            entries.insert(0, cur);
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Hit {
        Row(usize),
        Browse,
        Reset,
        WinSettings,
        Cancel,
        Confirm,
    }

    enum PickOutcome {
        Cancelled,
        Set(Entry),
        Browse,
        Reset,
        OpenWindows,
    }

    struct State {
        ext: String,
        cur_summary: String,
        entries: Vec<Entry>,
        query: String,
        selected: usize,
        scroll: f32,
        max_scroll: f32,
        hover: Option<Hit>,
        hits: Vec<(CR, Hit)>,
        dark: bool,
        scale: f32,
        outcome: PickOutcome,
        done: bool,
    }

    impl State {
        fn filtered(&self) -> Vec<usize> {
            let q = self.query.trim().to_ascii_lowercase();
            if q.is_empty() {
                return (0..self.entries.len()).collect();
            }
            self.entries
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    e.name.to_ascii_lowercase().contains(&q)
                        || e.subtitle.to_ascii_lowercase().contains(&q)
                })
                .map(|(i, _)| i)
                .collect()
        }

        fn ensure_sel_visible(&mut self, view_h: f32) {
            let vis = self.filtered();
            let Some(pos) = vis.iter().position(|&i| i == self.selected) else {
                if let Some(&first) = vis.first() {
                    self.selected = first;
                }
                self.scroll = 0.0;
                return;
            };
            let step = 62.0f32;
            let row_t = pos as f32 * step;
            let row_b = row_t + 56.0;
            if row_t < self.scroll {
                self.scroll = row_t;
            } else if row_b > self.scroll + view_h {
                self.scroll = (row_b - view_h).max(0.0);
            }
        }
    }

    thread_local! {
        static PICK_STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    fn in_rect(r: CR, x: f32, y: f32) -> bool {
        x >= r.left && x < r.right && y >= r.top && y < r.bottom
    }

    fn paint_picker(h: HWND) {
        let mut ps = PAINTSTRUCT::default();
        let mut rc = RECT::default();
        let dc = unsafe { BeginPaint(h, &mut ps) };
        let _ = unsafe { GetClientRect(h, &mut rc) };
        let (pw, ph) = ((rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1));

        PICK_STATE.with(|cell| {
            let mut g = cell.borrow_mut();
            let Some(st) = g.as_mut() else { return };
            let k = st.scale.max(0.5);
            let (w, ht) = (pw as f32 / k, ph as f32 / k);
            let Some(c) = Canvas::new(pw, ph, k) else { return };

            let dark = st.dark;
            c.backdrop(dark);
            let acc = accent(dark);
            let on_acc = if 0.299 * acc.r + 0.587 * acc.g + 0.114 * acc.b > 0.60 {
                Color { r: 0.07, g: 0.08, b: 0.11, a: 1.0 }
            } else {
                Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }
            };
            let ink = |a: f32| {
                if dark {
                    Color { r: 1.0, g: 1.0, b: 1.0, a }
                } else {
                    Color { r: 0.08, g: 0.09, b: 0.13, a }
                }
            };
            let card = tint(dark, 0.055);
            let card_hov = tint(dark, 0.095);
            let card_sel = Color {
                r: card.r * 0.78 + acc.r * 0.22,
                g: card.g * 0.78 + acc.g * 0.22,
                b: card.b * 0.78 + acc.b * 0.22,
                a: 1.0,
            };
            let border = ink(if dark { 0.11 } else { 0.10 });
            let acc_soft = Color { r: acc.r, g: acc.g, b: acc.b, a: if dark { 0.22 } else { 0.14 } };

            let f_title = Font::new("Segoe UI Variable Display", 18.0, 600, true, k);
            let f_sub = Font::new("Segoe UI Variable Text", 12.0, 400, true, k);
            let f_name = Font::new("Segoe UI Variable Text", 13.5, 600, true, k);
            let f_btn = Font::new("Segoe UI Variable Text", 12.5, 600, true, k);
            let f_sm = Font::new("Segoe UI Variable Text", 11.0, 400, true, k);
            let f_sm_b = Font::new("Segoe UI Variable Text", 10.5, 600, true, k);
            let f_glyph = Font::new("Segoe Fluent Icons", 13.0, 400, true, k);

            let pad = 20.0f32;
            let mut hits: Vec<(CR, Hit)> = Vec::with_capacity(32);

            // Header: Extension pill + Title + Current Default subtitle
            let ext_txt = st.ext.to_ascii_uppercase();
            let ext_w = (c.text_w(&ext_txt, &f_sm_b) + 18.0).clamp(42.0, 90.0);
            let badge_r = CR { left: pad, top: 18.0, right: pad + ext_w, bottom: 42.0 };
            c.fill(badge_r, 8.0, acc_soft);
            c.stroke(badge_r, 8.0, Color { a: 0.45, ..acc }, 1.0);
            let tw_ext = c.text_w(&ext_txt, &f_sm_b);
            c.text(&ext_txt, &f_sm_b, CR { left: badge_r.left + (ext_w - tw_ext) * 0.5, top: badge_r.top, right: badge_r.right, bottom: badge_r.bottom }, acc);

            let hdr_title = format!("Choose default app for {}", st.ext);
            c.text(&hdr_title, &f_title, CR { left: badge_r.right + 10.0, top: 16.0, right: w - pad, bottom: 44.0 }, ink(0.96));
            let cur_sub = format!("Current default: {}", st.cur_summary);
            c.text(&cur_sub, &f_sub, CR { left: pad, top: 47.0, right: w - pad, bottom: 65.0 }, ink(0.64));

            // Search input pill
            let sr = CR { left: pad, top: 74.0, right: w - pad, bottom: 108.0 };
            c.fill(sr, 10.0, card);
            c.stroke(sr, 10.0, if !st.query.is_empty() { Color { a: 0.75, ..acc } } else { border }, 1.2);
            c.text("\u{E721}", &f_glyph, CR { left: sr.left + 12.0, top: sr.top, right: sr.left + 32.0, bottom: sr.bottom }, ink(0.55));
            if st.query.is_empty() {
                c.text("Type to filter installed apps...", &f_sub, CR { left: sr.left + 34.0, top: sr.top, right: sr.right - 12.0, bottom: sr.bottom }, ink(0.48));
            } else {
                let qdisp = format!("{}|", st.query);
                c.text(&qdisp, &f_sub, CR { left: sr.left + 34.0, top: sr.top, right: sr.right - 12.0, bottom: sr.bottom }, ink(0.95));
            }

            // Scrollable app cards list
            let list_t = 120.0f32;
            let foot_t = ht - 102.0;
            let list_b = (foot_t - 10.0).max(list_t + 80.0);
            let view_h = list_b - list_t;
            let vis = st.filtered();
            let row_h = 56.0f32;
            let row_gap = 6.0f32;
            let step = row_h + row_gap;
            let total_h = (vis.len() as f32 * step - row_gap).max(0.0);
            st.max_scroll = (total_h - view_h).max(0.0);
            st.scroll = st.scroll.clamp(0.0, st.max_scroll);

            c.set_clip(Some(CR { left: pad - 2.0, top: list_t, right: w - pad + 2.0, bottom: list_b }));
            if vis.is_empty() {
                c.text(
                    "No matching apps found. Use Browse PC (.exe) below to choose any executable.",
                    &f_sub,
                    CR { left: pad + 10.0, top: list_t + 24.0, right: w - pad - 10.0, bottom: list_t + 54.0 },
                    ink(0.58),
                );
            } else {
                let content_r = if st.max_scroll > 1.0 { w - pad - 10.0 } else { w - pad };
                for (pos, &idx) in vis.iter().enumerate() {
                    let y = list_t + pos as f32 * step - st.scroll;
                    if y + row_h < list_t - 2.0 || y > list_b + 2.0 {
                        continue;
                    }
                    let e = &st.entries[idx];
                    let is_sel = st.selected == idx;
                    let is_hov = st.hover == Some(Hit::Row(idx));
                    let rr = CR { left: pad, top: y, right: content_r, bottom: y + row_h };
                    c.fill(rr, 11.0, if is_sel { card_sel } else if is_hov { card_hov } else { card });
                    c.stroke(rr, 11.0, if is_sel { Color { a: 0.85, ..acc } } else { border }, if is_sel { 1.4 } else { 1.0 });

                    // Left active accent bar
                    if is_sel {
                        c.fill(CR { left: rr.left + 2.0, top: rr.top + 14.0, right: rr.left + 5.5, bottom: rr.bottom - 14.0 }, 2.0, acc);
                    }

                    // Crisp 32x32 app icon (real HICON or clean Fluent glyph fallback)
                    let ix = rr.left + 14.0;
                    let iy = rr.top + (row_h - 32.0) * 0.5;
                    if !e.icon.0.is_null() {
                        c.icon(e.icon, ix, iy, 32.0);
                    } else {
                        c.fill(CR { left: ix, top: iy, right: ix + 32.0, bottom: iy + 32.0 }, 8.0, acc_soft);
                        c.text("\u{E71D}", &f_glyph, CR { left: ix + 9.0, top: iy, right: ix + 30.0, bottom: iy + 32.0 }, acc);
                    }

                    let tx = ix + 44.0;
                    let mut tr = rr.right - 36.0;
                    if e.is_current {
                        let cw_pill = 64.0;
                        let pr = CR { left: tr - cw_pill - 6.0, top: rr.top + 17.0, right: tr - 6.0, bottom: rr.top + 39.0 };
                        c.fill(pr, 11.0, Color { r: 0.13, g: 0.77, b: 0.37, a: if dark { 0.22 } else { 0.16 } });
                        let clbl = "Current";
                        let clw = c.text_w(clbl, &f_sm_b);
                        c.text(clbl, &f_sm_b, CR { left: pr.left + (cw_pill - clw) * 0.5, top: pr.top, right: pr.right, bottom: pr.bottom }, Color { r: 0.13, g: 0.77, b: 0.37, a: 1.0 });
                        tr = pr.left - 8.0;
                    }

                    c.text(&e.name, &f_name, CR { left: tx, top: rr.top + 8.0, right: tr, bottom: rr.top + 29.0 }, ink(0.96));
                    c.text(&e.subtitle, &f_sm, CR { left: tx, top: rr.top + 30.0, right: tr, bottom: rr.bottom - 7.0 }, ink(0.58));

                    // Right radio / check indicator
                    let cx = rr.right - 20.0;
                    let cy = (rr.top + rr.bottom) * 0.5;
                    if is_sel {
                        c.circle(cx, cy, 9.0, acc);
                        c.text("\u{E73E}", &f_sm_b, CR { left: cx - 5.5, top: cy - 7.0, right: cx + 7.0, bottom: cy + 7.0 }, on_acc);
                    } else {
                        c.stroke(CR { left: cx - 8.5, top: cy - 8.5, right: cx + 8.5, bottom: cy + 8.5 }, 8.5, ink(0.28), 1.2);
                    }

                    let hit_r = CR { left: rr.left, top: rr.top.max(list_t), right: rr.right, bottom: rr.bottom.min(list_b) };
                    if hit_r.bottom > hit_r.top {
                        hits.push((hit_r, Hit::Row(idx)));
                    }
                }
            }
            c.set_clip(None);

            // Sleek scrollbar thumb
            if st.max_scroll > 1.0 {
                let th = ((view_h / total_h) * view_h).clamp(28.0, view_h);
                let ty = list_t + (view_h - th) * (st.scroll / st.max_scroll);
                c.fill(CR { left: w - pad - 4.0, top: ty, right: w - pad, bottom: ty + th }, 2.0, ink(0.28));
            }

            // Footer divider + clean 2-tier action bar
            c.line(pad, foot_t, w - pad, foot_t, border, 1.0);

            // Row 1: Secondary utilities (Browse PC, Reset to Windows, Windows Settings)
            let u_y0 = foot_t + 10.0;
            let u_y1 = u_y0 + 32.0;
            let mut ux = pad;
            for (lbl, hit) in [
                ("Browse PC (.exe)...", Hit::Browse),
                ("Reset to Windows", Hit::Reset),
                ("Windows Settings \u{2197}", Hit::WinSettings),
            ] {
                let bw = c.text_w(lbl, &f_sm_b) + 22.0;
                let br = CR { left: ux, top: u_y0, right: ux + bw, bottom: u_y1 };
                let hot = st.hover == Some(hit);
                c.fill(br, 8.0, if hot { card_hov } else { card });
                c.stroke(br, 8.0, border, 1.0);
                c.text(lbl, &f_sm_b, CR { left: br.left + 11.0, top: br.top, right: br.right - 6.0, bottom: br.bottom }, ink(0.86));
                hits.push((br, hit));
                ux += bw + 8.0;
            }

            // Row 2: Primary dialog controls (Cancel + Set as default)
            let p_y0 = u_y1 + 12.0;
            let p_y1 = p_y0 + 34.0;
            let can_ok = !vis.is_empty() && st.selected < st.entries.len();
            let ok_w = 128.0;
            let can_w = 92.0;
            let ok_r = CR { left: w - pad - ok_w, top: p_y0, right: w - pad, bottom: p_y1 };
            let can_r = CR { left: ok_r.left - 8.0 - can_w, top: p_y0, right: ok_r.left - 8.0, bottom: p_y1 };

            let can_hot = st.hover == Some(Hit::Cancel);
            c.fill(can_r, 9.0, if can_hot { card_hov } else { card });
            c.stroke(can_r, 9.0, border, 1.0);
            let clw = c.text_w("Cancel", &f_btn);
            c.text("Cancel", &f_btn, CR { left: can_r.left + (can_w - clw) * 0.5, top: can_r.top, right: can_r.right, bottom: can_r.bottom }, ink(0.90));
            hits.push((can_r, Hit::Cancel));

            let ok_hot = can_ok && st.hover == Some(Hit::Confirm);
            let ok_bg = if !can_ok {
                card
            } else if ok_hot {
                Color { r: acc.r * 0.90, g: acc.g * 0.90, b: acc.b * 0.90, a: 1.0 }
            } else {
                acc
            };
            c.fill(ok_r, 9.0, ok_bg);
            let olw = c.text_w("Set as default", &f_btn);
            c.text("Set as default", &f_btn, CR { left: ok_r.left + (ok_w - olw) * 0.5, top: ok_r.top, right: ok_r.right, bottom: ok_r.bottom }, if can_ok { on_acc } else { ink(0.38) });
            if can_ok {
                hits.push((ok_r, Hit::Confirm));
            }

            st.hits = hits;
            c.blit(dc);
        });

        let _ = unsafe { EndPaint(h, &ps) };
    }

    unsafe extern "system" fn dlg_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match m {
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                paint_picker(h);
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let (x, y) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
                let changed = PICK_STATE.with(|c| {
                    let mut g = c.borrow_mut();
                    let Some(st) = g.as_mut() else { return false };
                    let (lx, ly) = (x / st.scale.max(0.5), y / st.scale.max(0.5));
                    let next = st.hits.iter().rev().find(|(r, _)| in_rect(*r, lx, ly)).map(|(_, h)| *h);
                    if next != st.hover {
                        st.hover = next;
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    let _ = unsafe { InvalidateRect(Some(h), None, false) };
                }
                return LRESULT(0);
            }
            WM_SETCURSOR => {
                let over = PICK_STATE.with(|c| c.borrow().as_ref().is_some_and(|st| st.hover.is_some()));
                if over {
                    if let Ok(cur) = unsafe { LoadCursorW(None, IDC_HAND) } {
                        unsafe { SetCursor(Some(cur)) };
                        return LRESULT(1);
                    }
                }
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) as u16 as i16) as f32;
                PICK_STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.scroll = (st.scroll - delta * 0.45).clamp(0.0, st.max_scroll);
                    }
                });
                let _ = unsafe { InvalidateRect(Some(h), None, false) };
                return LRESULT(0);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (x, y) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
                let dbl = m == WM_LBUTTONDBLCLK;
                let close = PICK_STATE.with(|c| {
                    let mut g = c.borrow_mut();
                    let Some(st) = g.as_mut() else { return false };
                    let (lx, ly) = (x / st.scale.max(0.5), y / st.scale.max(0.5));
                    let hit = st.hits.iter().rev().find(|(r, _)| in_rect(*r, lx, ly)).map(|(_, h)| *h);
                    match hit {
                        Some(Hit::Row(idx)) => {
                            st.selected = idx;
                            if dbl {
                                st.outcome = PickOutcome::Set(st.entries[idx].clone());
                                st.done = true;
                                return true;
                            }
                            false
                        }
                        Some(Hit::Confirm) => {
                            if st.selected < st.entries.len() {
                                st.outcome = PickOutcome::Set(st.entries[st.selected].clone());
                                st.done = true;
                                return true;
                            }
                            false
                        }
                        Some(Hit::Browse) => { st.outcome = PickOutcome::Browse; st.done = true; true }
                        Some(Hit::Reset) => { st.outcome = PickOutcome::Reset; st.done = true; true }
                        Some(Hit::WinSettings) => { st.outcome = PickOutcome::OpenWindows; st.done = true; true }
                        Some(Hit::Cancel) => { st.outcome = PickOutcome::Cancelled; st.done = true; true }
                        None => false,
                    }
                });
                if close {
                    let _ = unsafe { DestroyWindow(h) };
                } else {
                    let _ = unsafe { InvalidateRect(Some(h), None, false) };
                }
                return LRESULT(0);
            }
            WM_CHAR => {
                if let Some(ch) = char::from_u32(wp.0 as u32) {
                    if !ch.is_control() {
                        PICK_STATE.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                if st.query.chars().count() < 40 {
                                    st.query.push(ch);
                                    let vis = st.filtered();
                                    if let Some(&first) = vis.first() {
                                        st.selected = first;
                                    }
                                    st.scroll = 0.0;
                                }
                            }
                        });
                        let _ = unsafe { InvalidateRect(Some(h), None, false) };
                    }
                }
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                let vk = wp.0 as u16;
                let mut close = false;
                PICK_STATE.with(|c| {
                    let mut g = c.borrow_mut();
                    let Some(st) = g.as_mut() else { return };
                    let view_h = 310.0;
                    match vk {
                        0x1B => {
                            if !st.query.is_empty() {
                                st.query.clear();
                                st.scroll = 0.0;
                            } else {
                                st.outcome = PickOutcome::Cancelled;
                                st.done = true;
                                close = true;
                            }
                        }
                        0x08 => {
                            st.query.pop();
                            let vis = st.filtered();
                            if let Some(&first) = vis.first() {
                                if !vis.contains(&st.selected) {
                                    st.selected = first;
                                }
                            }
                            st.scroll = 0.0;
                        }
                        0x0D => {
                            let vis = st.filtered();
                            if vis.contains(&st.selected) && st.selected < st.entries.len() {
                                st.outcome = PickOutcome::Set(st.entries[st.selected].clone());
                                st.done = true;
                                close = true;
                            }
                        }
                        0x26 | 0x28 => {
                            let vis = st.filtered();
                            if !vis.is_empty() {
                                let cur_pos = vis.iter().position(|&i| i == st.selected).unwrap_or(0);
                                let next_pos = if vk == 0x26 {
                                    cur_pos.saturating_sub(1)
                                } else {
                                    (cur_pos + 1).min(vis.len() - 1)
                                };
                                st.selected = vis[next_pos];
                                st.ensure_sel_visible(view_h);
                            }
                        }
                        _ => {}
                    }
                });
                if close {
                    let _ = unsafe { DestroyWindow(h) };
                } else {
                    let _ = unsafe { InvalidateRect(Some(h), None, false) };
                }
                return LRESULT(0);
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
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96) as f32;
    let scale = dpi / 96.0;
    let cls = w!("AetherRSDefaultAppPickerFluent");
    let hinst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_DBLCLKS,
        lpfnWndProc: Some(dlg_proc),
        hInstance: hinst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: cls,
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dw = (540.0 * scale).round() as i32;
    let dh = (560.0 * scale).round() as i32;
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
        for e in &entries {
            if !e.icon.0.is_null() {
                let _ = unsafe { DestroyIcon(e.icon) };
            }
        }
        return Err("Could not open default app picker".into());
    };
    crate::app_frame::apply_frame(dlg, dark, false);

    PICK_STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            ext: ext.clone(),
            cur_summary: current.summary(),
            entries,
            query: String::new(),
            selected: 0,
            scroll: 0.0,
            max_scroll: 0.0,
            hover: None,
            hits: Vec::new(),
            dark,
            scale,
            outcome: PickOutcome::Cancelled,
            done: false,
        });
    });

    unsafe {
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(dlg, SW_SHOW);
        let _ = SetFocus(Some(dlg));
        let _ = InvalidateRect(Some(dlg), None, false);
    }
    let mut msg = MSG::default();
    while !PICK_STATE.with(|s| s.borrow().as_ref().is_none_or(|st| st.done)) {
        if unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    unsafe {
        let _ = EnableWindow(owner, true);
        let _ = SetForegroundWindow(owner);
    }

    let state_done = PICK_STATE.with(|s| s.borrow_mut().take());
    let outcome = if let Some(st) = state_done {
        for e in &st.entries {
            if !e.icon.0.is_null() {
                let _ = unsafe { DestroyIcon(e.icon) };
            }
        }
        st.outcome
    } else {
        PickOutcome::Cancelled
    };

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
