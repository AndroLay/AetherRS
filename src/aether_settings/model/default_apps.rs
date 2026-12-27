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

/// Parse stored AetherRS `Always` override value (`"app_name|exe_or_aumid|cmd_template"` or plain exe/progid).
pub fn parse_aether_override(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split('|');
    let first = parts.next().unwrap_or("").trim();
    let second = parts.next().unwrap_or("").trim();
    if !second.is_empty() {
        Some((first.to_string(), second.to_string()))
    } else {
        Some((String::new(), first.to_string()))
    }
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
