//! Accurate Windows "Open with" handler enumeration (`SHAssocEnumHandlers` + installed app
//! discovery), menu icon loading (Win32 icons + WIC UWP PNG logos), and an aesthetic,
//! centered Win11 Mica "Open with" picker with live search, smooth draggable scrolling,
//! and "Always" / "Just once" actions.

use aether_core::uia::{Item, Role};
use aether_core::few::SortFew;
use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, GENERIC_READ, HWND, LPARAM, LRESULT, POINT, RECT, S_OK, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint,
    GetMonitorInfoW, InvalidateRect, MonitorFromPoint, MonitorFromWindow, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    IWICPalette, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IDataObject, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE,
    TRACKMOUSEEVENT, VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR,
    VK_RETURN, VK_UP,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    ExtractIconExW, FileOpenDialog, IAssocHandler, IFileOpenDialog, SHAssocEnumHandlers,
    SHGetFileInfoW, SHLoadIndirectString, ShellExecuteW, ASSOC_FILTER_NONE, SHFILEINFOW,
    SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, want_dark};
use crate::wide::{from_wide, pcw, to_wide_z};

/// Menu command ID range reserved for our enriched "Open with" submenu (no overlap with shell CM).
/// Above the ids of the menu helper (`menu_link::LAST`), because both are in one menu.
pub const OW_CMD_FIRST: u32 = 0x8000;
pub const OW_CMD_CHOOSE: u32 = 0x9F00;

/// One registered or discovered application that can open a file type.
#[derive(Clone)]
pub struct AssocApp {
    pub ui_name: String,
    pub raw_name: String,
    pub icon_path: String,
    pub icon_idx: i32,
    pub recommended: bool,
    pub subtitle: String,
    pub aumid: Option<String>,
    pub cmd_template: Option<String>,
    pub handler: Option<IAssocHandler>,
}

fn take_cotask_pwstr(p: PWSTR) -> String {
    if p.0.is_null() {
        return String::new();
    }
    // SAFETY: p is a COM-allocated NUL-terminated UTF-16 string freed right below.
    let s = unsafe {
        let mut n = 0usize;
        while *p.0.add(n) != 0 {
            n += 1;
        }
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(p.0, n));
        CoTaskMemFree(Some(p.0 as *const c_void));
        out
    };
    s
}

/// Percent-decode a UTF-8 URI path component (e.g. `file:///D:/My%20Docs/a.md` -> `D:\My Docs\a.md`).
fn percent_decode_utf8(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let h1 = (bytes[i + 1] as char).to_digit(16);
            let h2 = (bytes[i + 2] as char).to_digit(16);
            if let (Some(a), Some(b)) = (h1, h2) {
                out.push(((a << 4) | b) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Normalize a file target passed by Windows `ShellExecuteExW`, terminals, AI IDEs, or browsers:
/// - trims surrounding whitespace and quotes;
/// - converts `file:///D:/dir/note%201.md#L10-L20` (and `file://localhost/...` / `file://server/share/...`)
///   into a real Windows filesystem path;
/// - strips trailing `#fragment`, `?query`, or `:line[:col]` ONLY when the raw path does not exist on disk
///   and the stripped candidate is an existing file or directory.
pub fn normalize_openwith_target(raw: &str) -> PathBuf {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return PathBuf::new();
    }
    let low = trimmed.to_ascii_lowercase();
    let mut cand = if low.starts_with("file://") {
        let rest = &trimmed[7..];
        let body = if let Some(after_local) = rest
            .strip_prefix("localhost/")
            .or_else(|| rest.strip_prefix("LOCALHOST/"))
            .or_else(|| rest.strip_prefix("localhost\\"))
            .or_else(|| rest.strip_prefix("LOCALHOST\\"))
        {
            after_local.trim_start_matches(['/', '\\']).to_string()
        } else if let Some(after_slash) = rest.strip_prefix('/').or_else(|| rest.strip_prefix('\\')) {
            after_slash.trim_start_matches(['/', '\\']).to_string()
        } else {
            // UNC `file://server/share/file.md` -> `\\server\share\file.md`
            format!(r"\\{}", rest.trim_start_matches(['/', '\\']))
        };
        let decoded = percent_decode_utf8(&body).replace('/', "\\");
        // Strip leading `\` before a drive letter (`\D:\...` -> `D:\...`).
        let dbytes = decoded.as_bytes();
        if dbytes.len() >= 3 && dbytes[0] == b'\\' && dbytes[1].is_ascii_alphabetic() && dbytes[2] == b':' {
            decoded[1..].to_string()
        } else {
            decoded
        }
    } else {
        trimmed.to_string()
    };

    let p = PathBuf::from(&cand);
    if p.exists() {
        return p;
    }
    // Strip URL fragment (`#L10-L20`) or query (`?foo=bar`) when the base path exists on disk.
    for sep in ['#', '?'] {
        if let Some((before, _)) = cand.split_once(sep) {
            let bp = PathBuf::from(before);
            if bp.exists() {
                return bp;
            }
            if low.starts_with("file://") {
                cand = before.to_string();
            }
        }
    }
    // Strip terminal `:line` or `:line:col` suffix (e.g. `D:\path\notes.md:42:5`) if base file exists.
    let mut probe = cand.as_str();
    for _ in 0..2 {
        let Some((left, right)) = probe.rsplit_once(':') else { break };
        if left.len() <= 2 || right.is_empty() || !right.bytes().all(|b| b.is_ascii_digit()) {
            break;
        }
        let lp = PathBuf::from(left);
        if lp.exists() {
            return lp;
        }
        probe = left;
    }
    PathBuf::from(cand)
}

/// Returns `true` if `file_path` should be opened by an AetherRS replacement app on default `open`,
/// respecting any 3rd-party default app the user explicitly configured (e.g. mpv, VLC, Photoshop).
pub fn should_aether_handle_open(file_path: &Path) -> bool {
    let Some(ext) = file_path.extension().and_then(|e| e.to_str()).filter(|e| !e.is_empty()) else {
        return false;
    };
    if !has_default_assoc(file_path) {
        return true;
    }
    let Some(def) = default_app_name(&format!(".{ext}")) else {
        return true;
    };
    let low = def.trim().to_ascii_lowercase();
    low.is_empty()
        || low.starts_with("aetherrs")
        || low == "photos"
        || low == "microsoft photos"
        || low == "photo viewer"
        || low == "windows photo viewer"
        || low.contains("photo viewer")
        || low == "media player"
        || low == "windows media player"
        || low == "windows media player legacy"
        || low == "movies & tv"
        || low == "films & tv"
        || low == "notepad"
}

/// Expand `%ENVVAR%` in a Windows path string.
fn expand_env_str(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let w = to_wide_z(s);
    let mut buf = [0u16; 1024];
    let n = unsafe {
        windows::Win32::System::Environment::ExpandEnvironmentStringsW(pcw(&w), Some(&mut buf))
    } as usize;
    if n > 1 && n <= buf.len() {
        String::from_utf16_lossy(&buf[..n - 1])
    } else {
        s.to_string()
    }
}

/// Parse `"C:\path\app.exe",0` or `%SystemRoot%\app.exe,-101` into `(clean_path, optional_index)`.
fn split_icon_spec(raw: &str) -> (String, Option<i32>) {
    let expanded = expand_env_str(raw.trim());
    let s = expanded.trim();
    if let Some((left, right)) = s.rsplit_once(',') {
        if let Ok(idx) = right.trim().parse::<i32>() {
            return (left.trim().trim_matches('"').to_string(), Some(idx));
        }
    }
    (s.trim_matches('"').to_string(), None)
}

/// Resolve the real executable path for an `AssocApp` from `raw_name`, `icon_path`, App Paths,
/// `Applications\<name>\shell\open\command`, or `PATH`.
fn resolve_app_exe(raw_name: &str, icon_path: &str) -> Option<String> {
    let raw = expand_env_str(raw_name.trim().trim_matches('"'));
    if !raw.is_empty() && Path::new(&raw).is_file() {
        return Some(raw);
    }
    let (icon_clean, _) = split_icon_spec(icon_path);
    if !icon_clean.is_empty()
        && icon_clean.to_ascii_lowercase().ends_with(".exe")
        && Path::new(&icon_clean).is_file()
    {
        return Some(icon_clean);
    }
    let exe_leaf = Path::new(&raw).file_name().and_then(|n| n.to_str()).unwrap_or(&raw);
    if exe_leaf.to_ascii_lowercase().ends_with(".exe") {
        // 1. App Paths in HKCU / HKLM
        let sub = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe_leaf}");
        let sub_w = to_wide_z(&sub);
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            let mut hk = HKEY::default();
            if unsafe { RegOpenKeyExW(root, pcw(&sub_w), Some(0), KEY_READ, &mut hk) }.is_ok() {
                let p = reg_read_default_str(hk);
                let _ = unsafe { RegCloseKey(hk) };
                if let Some(p) = p {
                    let ep = expand_env_str(p.trim().trim_matches('"'));
                    if Path::new(&ep).is_file() {
                        return Some(ep);
                    }
                }
            }
        }
        // 2. HKCR\Applications\<exe>\shell\open\command
        let app_cmd = format!(r"Applications\{exe_leaf}\shell\open\command");
        let app_cmd_w = to_wide_z(&app_cmd);
        let mut hk = HKEY::default();
        if unsafe { RegOpenKeyExW(windows::Win32::System::Registry::HKEY_CLASSES_ROOT, pcw(&app_cmd_w), Some(0), KEY_READ, &mut hk) }.is_ok() {
            let cmd = reg_read_default_str(hk);
            let _ = unsafe { RegCloseKey(hk) };
            if let Some(cmd) = cmd {
                let c = cmd.trim();
                let exe = if let Some(rest) = c.strip_prefix('"') {
                    rest.split('"').next().unwrap_or("")
                } else {
                    c.split_whitespace().next().unwrap_or("")
                };
                let ep = expand_env_str(exe);
                if Path::new(&ep).is_file() {
                    return Some(ep);
                }
            }
        }
        // 3. Search PATH (handles scoop/winget/choco apps like mpv.exe)
        if let Ok(path_env) = std::env::var("PATH") {
            for dir in path_env.split(';') {
                let d = dir.trim();
                if d.is_empty() {
                    continue;
                }
                let cand = Path::new(d).join(exe_leaf);
                if cand.is_file() {
                    return Some(cand.to_string_lossy().into_owned());
                }
            }
        }
    }
    None
}

const USER_ASSOC_KEY: &str = r"Software\AetherRS\FileAssoc";

/// Returns `true` when an executable path or shell command would loop back into Windows's broken
/// `OpenWith.exe` / `OpenAs_RunDLL` or AetherRS's own `--openwith` picker.
pub fn is_looping_openwith_target(exe_or_cmd: &str) -> bool {
    let low = exe_or_cmd.trim().to_ascii_lowercase();
    if low.is_empty() {
        return true;
    }
    low.contains("openwith.exe")
        || low.contains("pickerhost.exe")
        || low.contains("openas_rundll")
        || (low.contains("aetherfiles.exe") && (low.contains("--openwith") || !low.contains("--open ")))
        || low.ends_with("\\shell32.dll")
        || low == "shell32.dll"
}

/// Pure, unit-testable expansion of a Windows `shell\open\command` template into `(exe_path, params)`.
/// Preserves flags like `/e`, `/n`, `--single-argument`, `-o`, strips legacy `/dde` & unused Office
/// placeholders (`/o "%u"`, `%u`, `%2`..`%9`, `%I`/`%S`/`%W`/`%D`/`%H`), replaces `%1`/`%L`/`%V`/`%*`
/// cleanly without double-quoting, appends `"<file_path>"` when no placeholder exists, and rejects
/// self-looping OpenWith targets.
pub fn expand_command_template(template: &str, file_path: &Path) -> Option<(String, String)> {
    let trimmed = template.trim();
    if trimmed.is_empty() || is_looping_openwith_target(trimmed) {
        return None;
    }
    let (raw_exe, rest) = if let Some(after_q) = trimmed.strip_prefix('"') {
        let end = after_q.find('"')?;
        (&after_q[..end], after_q[end + 1..].trim())
    } else {
        // Unquoted command: handle paths containing spaces by locating `.exe` boundary first.
        let low = trimmed.to_ascii_lowercase();
        if let Some(pos) = low.find(".exe") {
            let end = pos + 4;
            (&trimmed[..end], trimmed[end..].trim())
        } else {
            let mut sp = trimmed.splitn(2, char::is_whitespace);
            (sp.next().unwrap_or(""), sp.next().unwrap_or("").trim())
        }
    };
    let exe = expand_env_str(raw_exe.trim().trim_matches('"'));
    if exe.is_empty() || is_looping_openwith_target(&exe) {
        return None;
    }
    let fp = file_path.to_string_lossy();
    let quoted_fp = format!("\"{fp}\"");
    let mut params = rest.to_string();
    let mut substituted = false;
    for ph in ["\"%1\"", "\"%L\"", "\"%l\"", "\"%V\"", "\"%v\"", "\"%*\""] {
        if params.contains(ph) {
            params = params.replace(ph, &quoted_fp);
            substituted = true;
        }
    }
    for ph in ["%1", "%L", "%l", "%V", "%v", "%*"] {
        if params.contains(ph) {
            params = params.replace(ph, &quoted_fp);
            substituted = true;
        }
    }
    // Strip Office DDE-only flags when launching directly via CLI (otherwise Excel/Word/PowerPoint
    // wait for a DDE conversation and ignore the file argument on the command line).
    if !substituted {
        let cleaned: Vec<&str> = params
            .split_whitespace()
            .filter(|tok| !tok.eq_ignore_ascii_case("/dde") && !tok.eq_ignore_ascii_case("-dde"))
            .collect();
        params = cleaned.join(" ");
    }
    // Strip unused Office URL (`/o "%u"`) and secondary shell placeholders (`%2`..`%9`, `%I`, etc.).
    for d in [
        "/o \"%u\"", "/o \"%U\"", "/o %u", "/o %U",
        "/O \"%u\"", "/O \"%U\"", "/O %u", "/O %U",
        "\"%u\"", "\"%U\"", "%u", "%U",
        "\"%2\"", "%2", "\"%3\"", "%3", "\"%4\"", "%4", "\"%5\"", "%5",
        "\"%I\"", "%I", "\"%S\"", "%S", "\"%W\"", "%W", "\"%D\"", "%D", "\"%H\"", "%H",
    ] {
        if params.contains(d) {
            params = params.replace(d, "");
        }
    }
    let params = params.split_whitespace().collect::<Vec<_>>().join(" ");
    let params = if substituted {
        params
    } else if params.is_empty() {
        quoted_fp
    } else {
        format!("{params} {quoted_fp}")
    };
    Some((exe, params))
}

fn reg_read_value_str(root: HKEY, subkey: &str, value_name: Option<&str>) -> Option<String> {
    let sw = to_wide_z(subkey);
    let mut hk = HKEY::default();
    if unsafe { RegOpenKeyExW(root, pcw(&sw), Some(0), KEY_READ, &mut hk) }.is_err() {
        return None;
    }
    let vw = value_name.map(to_wide_z);
    let vptr = vw.as_ref().map_or(PCWSTR::null(), |v| pcw(v));
    let mut ty = REG_VALUE_TYPE(0);
    let mut sz = 0u32;
    let r = unsafe { RegQueryValueExW(hk, vptr, None, Some(&mut ty), None, Some(&mut sz)) };
    if r.is_err() || sz < 2 || (ty != REG_SZ && ty != REG_EXPAND_SZ) {
        let _ = unsafe { RegCloseKey(hk) };
        return None;
    }
    let mut buf = vec![0u16; (sz as usize / 2) + 2];
    let r = unsafe {
        RegQueryValueExW(
            hk,
            vptr,
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut sz),
        )
    };
    let _ = unsafe { RegCloseKey(hk) };
    if r.is_err() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let raw = String::from_utf16_lossy(&buf[..len]).trim().to_string();
    if raw.is_empty() {
        return None;
    }
    Some(if ty == REG_EXPAND_SZ || raw.contains('%') { expand_env_str(&raw) } else { raw })
}

fn follow_curver(progid: &str) -> String {
    use windows::Win32::System::Registry::HKEY_CLASSES_ROOT;
    let cur = format!(r"{progid}\CurVer");
    reg_read_value_str(HKEY_CLASSES_ROOT, &cur, None)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| progid.to_string())
}

/// Resolve a ProgId's packaged ApplicationUserModelID (works for `AppX...`, Store Office/Excel, Photos, Notepad, Edge, etc.).
fn resolve_progid_aumid(progid: &str) -> Option<String> {
    use windows::Win32::System::Registry::HKEY_CLASSES_ROOT;
    let pid = follow_curver(progid.trim());
    if pid.is_empty() {
        return None;
    }
    if pid.contains('!') {
        return Some(pid);
    }
    for (root, path) in [
        (HKEY_CURRENT_USER, format!(r"Software\Classes\{pid}\Application")),
        (HKEY_CLASSES_ROOT, format!(r"{pid}\Application")),
    ] {
        if let Some(aumid) = reg_read_value_str(root, &path, Some("AppUserModelID")) {
            if aumid.contains('!') {
                return Some(aumid);
            }
        }
    }
    assoc_query_str(&pid, windows::Win32::UI::Shell::ASSOCSTR_APPID)
        .filter(|s| s.contains('!'))
}

/// Resolve a ProgId's Win32 shell open command template (honoring default verb, `open`, `play`,
/// `view`, `edit`), skipping OpenWith/self-looping commands.
fn resolve_progid_command(progid: &str) -> Option<String> {
    use windows::Win32::System::Registry::HKEY_CLASSES_ROOT;
    let pid = follow_curver(progid.trim());
    if pid.is_empty() {
        return None;
    }
    let mut verbs: Vec<String> = Vec::new();
    for (root, path) in [
        (HKEY_CURRENT_USER, format!(r"Software\Classes\{pid}\shell")),
        (HKEY_CLASSES_ROOT, format!(r"{pid}\shell")),
    ] {
        if let Some(def) = reg_read_value_str(root, &path, None) {
            let v = def.trim().to_string();
            if !v.is_empty() && !verbs.iter().any(|x| x.eq_ignore_ascii_case(&v)) {
                verbs.push(v);
            }
        }
    }
    for fallback in ["open", "play", "view", "edit"] {
        if !verbs.iter().any(|x| x.eq_ignore_ascii_case(fallback)) {
            verbs.push(fallback.to_string());
        }
    }
    for verb in verbs {
        for (root, path) in [
            (HKEY_CURRENT_USER, format!(r"Software\Classes\{pid}\shell\{verb}\command")),
            (HKEY_CLASSES_ROOT, format!(r"{pid}\shell\{verb}\command")),
        ] {
            if let Some(cmd) = reg_read_value_str(root, &path, None) {
                if !is_looping_openwith_target(&cmd) {
                    return Some(cmd);
                }
            }
        }
    }
    None
}

fn assoc_query_str(target: &str, kind: windows::Win32::UI::Shell::ASSOCSTR) -> Option<String> {
    let e = to_wide_z(target);
    let mut n: u32 = 1024;
    let mut buf = vec![0u16; 1024];
    let hr = unsafe {
        windows::Win32::UI::Shell::AssocQueryStringW(
            windows::Win32::UI::Shell::ASSOCF_NONE,
            kind,
            pcw(&e),
            PCWSTR::null(),
            Some(PWSTR(buf.as_mut_ptr())),
            &mut n,
        )
    };
    if hr.is_err() {
        return None;
    }
    let s = from_wide(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Launch a packaged (UWP / MSIX / Store) app on `file_path` natively via `IApplicationActivationManager::ActivateForFile`.
/// Works reliably even in `AetherRS only` mode when `explorer.exe` is NOT running.
pub fn activate_uwp_for_file(aumid: &str, file_path: &Path) -> bool {
    use windows::Win32::UI::Shell::{
        ApplicationActivationManager, IApplicationActivationManager, IShellItem, IShellItemArray,
        SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem,
    };
    let aumid = aumid.trim();
    if aumid.is_empty() || !aumid.contains('!') || !file_path.exists() {
        return false;
    }
    let aumid_w = to_wide_z(aumid);
    let verb_w = to_wide_z("open");
    let Ok(item) = (unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(file_path.as_os_str()), None) }) else {
        return false;
    };
    let Ok(arr) = (unsafe { SHCreateShellItemArrayFromShellItem::<_, IShellItemArray>(&item) }) else {
        return false;
    };
    for ctx in [CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER] {
        let Ok(mgr) = (unsafe { CoCreateInstance::<_, IApplicationActivationManager>(&ApplicationActivationManager, None, ctx) }) else {
            continue;
        };
        if let Ok(pid) = unsafe { mgr.ActivateForFile(pcw(&aumid_w), &arr, pcw(&verb_w)) } {
            if pid != 0 {
                let _ = unsafe { AllowSetForegroundWindow(pid) };
            }
            return true;
        }
    }
    false
}

/// Launch a desktop app using an expanded Windows `shell\open\command` template without touching `OpenWith.exe`.
fn launch_command_template(owner: HWND, template: &str, file_path: &Path) -> bool {
    let Some((exe, params)) = expand_command_template(template, file_path) else {
        return false;
    };
    let resolved_exe = if Path::new(&exe).is_file() {
        exe
    } else if let Some(found) = aether_shell_core::programs::terminal_shell::find_program(&exe) {
        found
    } else {
        return false;
    };
    if is_looping_openwith_target(&resolved_exe) {
        return false;
    }
    let verb = to_wide_z("open");
    let exe_w = to_wide_z(&resolved_exe);
    let params_w = to_wide_z(&params);
    let dir = file_path.parent().map(|d| to_wide_z(&d.to_string_lossy()));
    let dir_p = dir.as_ref().map_or(PCWSTR::null(), |v| pcw(v));
    let r = unsafe {
        ShellExecuteW(
            if owner.0.is_null() { None } else { Some(owner) },
            pcw(&verb),
            pcw(&exe_w),
            pcw(&params_w),
            dir_p,
            SW_SHOWNORMAL,
        )
    };
    (r.0 as isize) > 32
}

/// Read our per-user "Always" override for `file_path`'s extension (`HKCU\Software\AetherRS\FileAssoc\.ext`).
/// Format: `exe_path|ui_name`, `exe_path|ui_name|aumid`, or `exe_path|ui_name|aumid|cmd_template`.
fn user_default_override(file_path: &Path) -> Option<(String, String, String, String)> {
    let ext = file_path.extension().and_then(|e| e.to_str()).filter(|e| !e.is_empty())?;
    let val = crate::reg::get_string(USER_ASSOC_KEY, &format!(".{}", ext.to_ascii_lowercase()))?;
    let mut parts = val.splitn(4, '|');
    let exe = parts.next().unwrap_or("").trim();
    let ui = parts.next().unwrap_or("").trim();
    let aumid = parts.next().unwrap_or("").trim();
    let cmd = parts.next().unwrap_or("").trim();
    let valid_cmd = (!cmd.is_empty() && !is_looping_openwith_target(cmd)).then(|| cmd.to_string()).unwrap_or_default();
    if !exe.is_empty() && !is_looping_openwith_target(exe) && Path::new(exe).is_file() {
        Some((exe.to_string(), ui.to_string(), aumid.to_string(), valid_cmd))
    } else if !valid_cmd.is_empty() {
        Some((String::new(), ui.to_string(), aumid.to_string(), valid_cmd))
    } else if !aumid.is_empty() && aumid.contains('!') {
        Some((String::new(), ui.to_string(), aumid.to_string(), String::new()))
    } else if exe.is_empty() && !ui.is_empty() {
        Some((String::new(), ui.to_string(), String::new(), String::new()))
    } else {
        None
    }
}

/// Persist the user's explicit "Always" default app choice so changing defaults works reliably
/// for ALL file types (desktop `.exe`, Office command templates, and packaged UWP/MSIX apps)
/// even under Windows 11 UCPD protection and without `explorer.exe`.
fn save_user_default(file_path: &Path, exe_path: &str, ui_name: &str, aumid: &str, cmd_template: &str) {
    let Some(ext) = file_path.extension().and_then(|e| e.to_str()).filter(|e| !e.is_empty()) else {
        return;
    };
    let clean_cmd = if !cmd_template.is_empty() && !is_looping_openwith_target(cmd_template) {
        cmd_template
    } else {
        ""
    };
    let val = if !clean_cmd.is_empty() {
        format!("{exe_path}|{ui_name}|{aumid}|{clean_cmd}")
    } else if !aumid.is_empty() {
        format!("{exe_path}|{ui_name}|{aumid}")
    } else {
        format!("{exe_path}|{ui_name}")
    };
    let _ = crate::reg::set_string(USER_ASSOC_KEY, &format!(".{}", ext.to_ascii_lowercase()), &val);
}

/// Open `file_path` using the user's saved AetherRS "Always" default app, if one is set.
/// Desktop apps launch by command template or path; packaged Store/UWP apps launch directly via `ActivateForFile` without Explorer.
pub fn open_with_user_default(owner: HWND, file_path: &Path) -> bool {
    let Some((exe, ui, aumid, cmd)) = user_default_override(file_path) else {
        return false;
    };
    if !cmd.is_empty() && launch_command_template(owner, &cmd, file_path) {
        return true;
    }
    if !exe.is_empty() && launch_exe_with_file(owner, &exe, file_path) {
        return true;
    }
    if !aumid.is_empty() && activate_uwp_for_file(&aumid, file_path) {
        return true;
    }
    let Some(ext) = file_path.extension().and_then(|e| e.to_str()) else { return false };
    let (mut rec, mut other, mut seen) = (Vec::new(), Vec::new(), Vec::new());
    enum_sh_assoc(&format!(".{ext}"), false, &mut rec, &mut other, &mut seen);
    rec.extend(other);
    match rec.iter().find(|a| a.ui_name.eq_ignore_ascii_case(&ui)) {
        Some(app) => invoke_handler(owner, app, None, file_path),
        None => false,
    }
}

/// Launch `file_path` with its registered Windows handler silently (`SEE_MASK_FLAG_NO_UI`)
/// so Windows NEVER pops up its broken UWP `OpenWith.exe` dialog on failure.
fn shell_exec_no_ui(owner: HWND, file_path: &Path) -> bool {
    use windows::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    };
    let verb = to_wide_z("open");
    let file_w = to_wide_z(&file_path.to_string_lossy());
    let dir = file_path.parent().map(|d| to_wide_z(&d.to_string_lossy()));
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        hwnd: owner,
        lpVerb: pcw(&verb),
        lpFile: pcw(&file_w),
        lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |v| pcw(v)),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut sei) }.is_ok()
}

/// Universal loop-free launcher for a file's registered Windows default association.
/// Works identically in `AetherRS only` (no `explorer.exe`), `Side by side`, and `Apps only`:
/// resolves UserChoice / ProgId Win32 command templates AND UWP/MSIX `AppX` AUMIDs directly
/// before ever falling back to `ShellExecuteExW`.
fn launch_default_windows_handler(owner: HWND, file_path: &Path) -> bool {
    use windows::Win32::System::Registry::HKEY_CLASSES_ROOT;
    let Some(ext) = file_path.extension().and_then(|e| e.to_str()).filter(|e| !e.is_empty()) else {
        return false;
    };
    let dot_ext = format!(".{}", ext.to_ascii_lowercase());

    // 1. UserChoice ProgId (highest priority in Windows 10/11 — handles Excel.CSV, MSEdgeHTM, AppX Photos/Notepad, etc.)
    if let Some(pid) = user_choice_progid(&dot_ext) {
        if let Some(cmd) = resolve_progid_command(&pid) {
            if launch_command_template(owner, &cmd, file_path) {
                return true;
            }
        }
        if let Some(aumid) = resolve_progid_aumid(&pid) {
            if activate_uwp_for_file(&aumid, file_path) {
                return true;
            }
        }
    }

    // 2. Classic HKCU / HKCR `.ext` default ProgId
    for (root, key) in [
        (HKEY_CURRENT_USER, format!(r"Software\Classes\{dot_ext}")),
        (HKEY_CLASSES_ROOT, dot_ext.clone()),
    ] {
        if let Some(pid) = reg_read_value_str(root, &key, None) {
            if let Some(cmd) = resolve_progid_command(&pid) {
                if launch_command_template(owner, &cmd, file_path) {
                    return true;
                }
            }
            if let Some(aumid) = resolve_progid_aumid(&pid) {
                if activate_uwp_for_file(&aumid, file_path) {
                    return true;
                }
            }
        }
    }

    // 3. SystemFileAssociations\.ext\shell\open\command
    if let Some(cmd) = reg_read_value_str(
        HKEY_CLASSES_ROOT,
        &format!(r"SystemFileAssociations\{dot_ext}\shell\open\command"),
        None,
    ) {
        if launch_command_template(owner, &cmd, file_path) {
            return true;
        }
    }

    // 4. AssocQueryStringW command template (covers PerceivedType & SystemFileAssociations cleanly)
    if let Some(cmd) = assoc_query_str(&dot_ext, windows::Win32::UI::Shell::ASSOCSTR_COMMAND) {
        if launch_command_template(owner, &cmd, file_path) {
            return true;
        }
    }

    // 5. AssocQueryStringW AppID (packaged app without explicit UserChoice)
    if let Some(aumid) = assoc_query_str(&dot_ext, windows::Win32::UI::Shell::ASSOCSTR_APPID) {
        if aumid.contains('!') && activate_uwp_for_file(&aumid, file_path) {
            return true;
        }
    }

    // 6. Fallback to direct ShellExecuteExW only when Explorer is running (never trigger broken OpenWith.exe in shell mode).
    if crate::files::win::explorer_process_running() && has_default_assoc(file_path) {
        return shell_exec_no_ui(owner, file_path);
    }
    false
}

/// Unified file activation for Explorer, Details pane, Context Menu, and Shell/Desktop:
/// 1. Leaves folders & executable/script types to Windows.
/// 2. Honors the user's explicit AetherRS "Always" default app override first.
/// 3. Routes built-in Windows/UWP or unassociated media/photo/text types to enabled AetherRS apps.
/// 4. Launches the real Windows default handler directly (Win32 command template OR UWP `ActivateForFile`)
///    without ever triggering Windows 11's broken `OpenWith.exe` loop in `AetherRS only`.
/// 5. Only when no valid default app exists at all, opens our crisp AetherRS Open With picker.
/// Detect deceptive double extensions where a document/image/archive extension precedes an
/// executable or script extension (e.g. `invoice.pdf.exe`, `photo.jpg.scr`, `archive.zip.bat`).
pub fn suspicious_double_extension(path: &Path) -> Option<(&'static str, &'static str)> {
    const EXEC_EXTS: &[&str] = &[
        "exe", "scr", "bat", "cmd", "com", "pif", "msi", "vbs", "vbe", "js", "jse", "wsf", "hta", "ps1", "lnk",
    ];
    const DECOY_EXTS: &[&str] = &[
        "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "rtf", "csv", "odt",
        "jpg", "jpeg", "png", "gif", "webp", "bmp", "svg",
        "mp3", "wav", "mp4", "mkv", "avi", "mov", "zip", "rar", "7z", "iso",
    ];
    let name = path.file_name()?.to_str()?;
    let (stem, outer) = name.rsplit_once('.')?;
    let outer_low = outer.to_ascii_lowercase();
    let &outer_static = EXEC_EXTS.iter().find(|&&e| e == outer_low)?;
    let (_, inner) = stem.rsplit_once('.')?;
    let inner_low = inner.to_ascii_lowercase();
    let &inner_static = DECOY_EXTS.iter().find(|&&e| e == inner_low)?;
    Some((inner_static, outer_static))
}

fn confirm_double_extension(owner: HWND, path: &Path, decoy: &str, actual: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO};
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
    let msg = format!(
        "\"{name}\" looks like a .{decoy} file, but it is actually an executable (.{actual}) program.\n\nOnly run it if you trust the source. Run this file anyway?"
    );
    let title = to_wide_z("AetherRS Security Warning");
    let body = to_wide_z(&msg);
    // SAFETY: null-terminated strings outlive modal MessageBoxW; No is default (MB_DEFBUTTON2).
    unsafe { MessageBoxW(Some(owner), pcw(&body), pcw(&title), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES }
}

pub fn activate_file(owner: HWND, file_path: &Path) -> bool {
    if !file_path.is_file() {
        return false;
    }
    // Choosing a file for another app: hand it over instead of opening it.
    if crate::files::win::is_dialog() {
        return crate::files::picker::accept(vec![file_path.to_string_lossy().into_owned()]);
    }
    // P0.4: Warn before executing deceptive double-extension files (e.g., invoice.pdf.exe).
    if let Some((decoy, actual)) = suspicious_double_extension(file_path) {
        if !confirm_double_extension(owner, file_path, decoy, actual) {
            return true; // blocked safely
        }
    }
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(
        ext.as_str(),
        "exe" | "lnk" | "bat" | "cmd" | "com" | "msi" | "msc" | "cpl" | "url" | "ps1" | "scr"
    ) {
        return false;
    }
    if open_with_user_default(owner, file_path) {
        return true;
    }
    if should_aether_handle_open(file_path) && aether_shell_core::programs::apps::open_file(&file_path.to_string_lossy()) {
        return true;
    }
    if launch_default_windows_handler(owner, file_path) {
        return true;
    }
    if aether_shell_core::devices::printers::is_3d_model_ext(&ext) && aether_shell_core::devices::printers::open_in_slicer(file_path, None) {
        return true;
    }
    let pdo = data_object_for_path(file_path);
    show_dialog(owner, file_path, pdo);
    true
}

/// Query Windows's active user choice ProgId for `ext` (e.g. `".csv"` or `".xlsx"`).
/// Checks Windows 11 24H2/25H2 `UserChoiceLatest\ProgId` FIRST, then classic `UserChoice`.
fn user_choice_progid(ext: &str) -> Option<String> {
    let latest = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\UserChoiceLatest\ProgId");
    if let Some(p) = crate::reg::get_string(&latest, "ProgId").filter(|s| !s.trim().is_empty()) {
        return Some(p);
    }
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\UserChoice");
    crate::reg::get_string(&key, "ProgId").filter(|s| !s.trim().is_empty())
}

/// Query the resolved executable path for `ext` via `AssocQueryStringW(ASSOCSTR_EXECUTABLE)`.
fn assoc_executable(ext: &str) -> Option<String> {
    assoc_query_str(ext, windows::Win32::UI::Shell::ASSOCSTR_EXECUTABLE)
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
}

/// Returns `true` if Windows currently has a *working* default association for `file_path`'s extension
/// (supporting both Win32 desktop commands AND packaged UWP/MSIX `AppX` apps via `ActivateForFile`).
pub fn has_default_assoc(file_path: &Path) -> bool {
    use windows::Win32::System::Registry::HKEY_CLASSES_ROOT;
    let Some(ext) = file_path.extension().and_then(|e| e.to_str()).filter(|e| !e.is_empty()) else {
        return false;
    };
    let ext_low = ext.to_ascii_lowercase();
    if matches!(
        ext_low.as_str(),
        "exe" | "lnk" | "bat" | "cmd" | "com" | "msi" | "msc" | "cpl" | "url" | "ps1" | "scr"
    ) {
        return true;
    }
    if user_default_override(file_path).is_some() {
        return true;
    }
    let dot_ext = format!(".{ext_low}");
    if let Some(pid) = user_choice_progid(&dot_ext) {
        if resolve_progid_command(&pid).is_some() || resolve_progid_aumid(&pid).is_some() {
            return true;
        }
    }
    for (root, key) in [
        (HKEY_CURRENT_USER, format!(r"Software\Classes\{dot_ext}")),
        (HKEY_CLASSES_ROOT, dot_ext.clone()),
    ] {
        if let Some(pid) = reg_read_value_str(root, &key, None) {
            if resolve_progid_command(&pid).is_some() || resolve_progid_aumid(&pid).is_some() {
                return true;
            }
        }
    }
    if let Some(cmd) = reg_read_value_str(HKEY_CLASSES_ROOT, &format!(r"SystemFileAssociations\{dot_ext}\shell\open\command"), None) {
        if expand_command_template(&cmd, file_path).is_some() {
            return true;
        }
    }
    if let Some(cmd) = assoc_query_str(&dot_ext, windows::Win32::UI::Shell::ASSOCSTR_COMMAND) {
        if expand_command_template(&cmd, file_path).is_some() {
            return true;
        }
    }
    if let Some(aumid) = assoc_query_str(&dot_ext, windows::Win32::UI::Shell::ASSOCSTR_APPID) {
        if aumid.contains('!') {
            return true;
        }
    }
    if let Some(exe) = assoc_executable(&dot_ext) {
        if is_looping_openwith_target(&exe) {
            return false;
        }
        return Path::new(&exe).is_file();
    }
    false
}

fn clean_subtitle(raw: &str, recommended: bool) -> String {
    let base = Path::new(raw.trim().trim_matches('"'))
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    if !base.is_empty() && base.to_ascii_lowercase().ends_with(".exe") {
        base.to_string()
    } else if recommended {
        "Recommended app".into()
    } else {
        "Installed app".into()
    }
}

fn enum_sh_assoc(ext: &str, mark_recommended: bool, rec: &mut Vec<AssocApp>, other: &mut Vec<AssocApp>, seen: &mut Vec<String>) {
    let ext_w = to_wide_z(ext);
    let Ok(en) = (unsafe { SHAssocEnumHandlers(pcw(&ext_w), ASSOC_FILTER_NONE) }) else {
        return;
    };
    for _ in 0..128 {
        let mut slot: [Option<IAssocHandler>; 1] = [None];
        let mut got = 0u32;
        if unsafe { en.Next(&mut slot, Some(&mut got)) }.is_err() || got == 0 {
            break;
        }
        let Some(h) = slot[0].take() else { break };
        let ui_name = unsafe { h.GetUIName() }.map(take_cotask_pwstr).unwrap_or_default();
        if ui_name.trim().is_empty() {
            continue;
        }
        let key = ui_name.trim().to_ascii_lowercase();
        let raw_name = unsafe { h.GetName() }.map(take_cotask_pwstr).unwrap_or_default();
        let (icon_path, icon_idx) = {
            let mut p = PWSTR::null();
            let mut idx = 0i32;
            if unsafe { h.GetIconLocation(&mut p, &mut idx) }.is_ok() {
                (take_cotask_pwstr(p), idx)
            } else {
                (String::new(), 0)
            }
        };
        let is_rec = mark_recommended && (unsafe { h.IsRecommended() } == S_OK);
        if is_looping_openwith_target(&raw_name) || is_looping_openwith_target(&icon_path) {
            continue;
        }
        let aumid = if raw_name.contains('!') {
            Some(raw_name.trim().to_string())
        } else {
            resolve_progid_aumid(&raw_name)
        };
        let cmd_template = resolve_progid_command(&raw_name);
        let subtitle = clean_subtitle(&raw_name, is_rec);
        let app = AssocApp {
            ui_name: ui_name.trim().to_string(),
            raw_name,
            icon_path,
            icon_idx,
            recommended: is_rec,
            subtitle,
            aumid,
            cmd_template,
            handler: Some(h),
        };
        if seen.contains(&key) {
            if app.recommended {
                if let Some(oi) = other.iter().position(|a| a.ui_name.eq_ignore_ascii_case(&app.ui_name)) {
                    other.remove(oi);
                    rec.push(app);
                }
            }
            continue;
        }
        seen.push(key);
        if app.recommended {
            rec.push(app);
        } else {
            other.push(app);
        }
    }
}

fn reg_read_default_str(hkey: HKEY) -> Option<String> {
    let mut ty = REG_VALUE_TYPE(0);
    let mut sz = 0u32;
    let r = unsafe { RegQueryValueExW(hkey, PCWSTR::null(), None, Some(&mut ty), None, Some(&mut sz)) };
    if r.is_err() || sz < 2 || (ty != REG_SZ && ty != REG_EXPAND_SZ) {
        return None;
    }
    let mut buf = vec![0u16; (sz as usize / 2) + 2];
    let r = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR::null(),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut sz),
        )
    };
    if r.is_err() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let raw = String::from_utf16_lossy(&buf[..len]).trim().trim_matches('"').to_string();
    if raw.is_empty() {
        return None;
    }
    if raw.contains('%') {
        let mut out = vec![0u16; 1024];
        let src = to_wide_z(&raw);
        let n = unsafe {
            windows::Win32::System::Environment::ExpandEnvironmentStringsW(pcw(&src), Some(&mut out))
        } as usize;
        if n > 1 && n <= out.len() {
            return Some(String::from_utf16_lossy(&out[..n - 1]).trim().trim_matches('"').to_string());
        }
    }
    Some(raw)
}

fn friendly_name_for_exe(exe_path: &Path) -> String {
    let stem = exe_path.file_stem().and_then(|s| s.to_str()).unwrap_or("App");
    let lower = stem.to_ascii_lowercase();
    match lower.as_str() {
        "aethernotepad" => "AetherRS Notepad".into(),
        "aetherphotos" => "AetherRS Photos".into(),
        "aethermedia" => "AetherRS Media Player".into(),
        "aethersnip" => "AetherRS Snipping Tool".into(),
        "code" => "Visual Studio Code".into(),
        "cursor" => "Cursor".into(),
        "notepad++" => "Notepad++".into(),
        "chrome" => "Google Chrome".into(),
        "msedge" => "Microsoft Edge".into(),
        "firefox" => "Mozilla Firefox".into(),
        "brave" => "Brave Browser".into(),
        "vlc" => "VLC media player".into(),
        "7zfm" => "7-Zip File Manager".into(),
        "winrar" => "WinRAR".into(),
        "mspaint" => "Paint".into(),
        "notepad" => "Notepad".into(),
        "wordpad" => "WordPad".into(),
        "winword" => "Microsoft Word".into(),
        "excel" => "Microsoft Excel".into(),
        "powerpnt" => "Microsoft PowerPoint".into(),
        "acrord32" | "acrobat" => "Adobe Acrobat".into(),
        "sublime_text" => "Sublime Text".into(),
        "devenv" => "Visual Studio".into(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => "App".into(),
            }
        }
    }
}

fn skip_helper_exe(stem_low: &str) -> bool {
    matches!(
        stem_low,
        "cmd" | "powershell" | "pwsh" | "conhost" | "regedit" | "taskmgr" | "mmc"
            | "rundll32" | "msiexec" | "setup" | "unins000" | "uninstall" | "update"
            | "updater" | "crashhandler" | "aethershell" | "aetherboot" | "aethergov"
            | "aetherguard" | "aetherfiles" | "aethersetup" | "aethercopy" | "aethersettings"
            | "aethertaskmgr" | "aethervolmixer" | "aethercleanup"
            | "aethersearch" | "aethercam" | "aetherrecorder" | "aethercalc" | "aethercalendar" | "aetherclock" | "explorer"
            | "iexplore" | "wmplayer" | "write" | "pbrush" | "cmmgr32" | "table30"
    ) || stem_low.contains("uninst")
        || stem_low.contains("helper")
        || stem_low.contains("daemon")
        || stem_low.contains("service")
}

/// Read an executable path from a shell open command string (handles quotes & `%1` args).
fn extract_exe_from_command(cmd: &str) -> Option<String> {
    let s = cmd.trim();
    if s.is_empty() {
        return None;
    }
    let raw = if let Some(rest) = s.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else {
        s.split_whitespace().next().unwrap_or("")
    };
    let expanded = expand_env_vars(raw);
    let p = Path::new(&expanded);
    if p.is_file() && expanded.to_ascii_lowercase().ends_with(".exe") {
        return Some(expanded);
    }
    if let Some(found) = aether_shell_core::programs::terminal_shell::find_program(&expanded) {
        return Some(found);
    }
    None
}

fn expand_env_vars(input: &str) -> String {
    if !input.contains('%') {
        return input.to_string();
    }
    let wide = to_wide_z(input);
    let mut buf = [0u16; 520];
    let n = unsafe {
        windows::Win32::System::Environment::ExpandEnvironmentStringsW(pcw(&wide), Some(&mut buf))
    } as usize;
    if n > 1 && n <= buf.len() {
        from_wide(&buf[..n - 1])
    } else {
        input.to_string()
    }
}

fn push_exe_candidate(
    exe_str: String,
    recommended: bool,
    rec: &mut Vec<AssocApp>,
    other: &mut Vec<AssocApp>,
    seen: &mut Vec<String>,
) {
    let exe_p = Path::new(&exe_str);
    if !exe_p.is_file() {
        return;
    }
    let stem_low = exe_p
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if stem_low.is_empty() || skip_helper_exe(&stem_low) {
        return;
    }
    let ui_name = friendly_name_for_exe(exe_p);
    let key = ui_name.to_ascii_lowercase();
    if seen.contains(&key) {
        return;
    }
    seen.push(key);
    let kname = exe_p.file_name().and_then(|s| s.to_str()).unwrap_or("app.exe").to_string();
    let app = AssocApp {
        ui_name,
        raw_name: exe_str.clone(),
        icon_path: exe_str,
        icon_idx: 0,
        recommended,
        subtitle: kname,
        aumid: None,
        cmd_template: None,
        handler: None,
    };
    if recommended {
        rec.push(app);
    } else {
        other.push(app);
    }
}

/// Enumerate ProgId value names from a registry `OpenWithProgids` key into `progids`.
fn collect_reg_value_names(root: HKEY, sub: &str, out: &mut Vec<String>) {
    let sw = to_wide_z(sub);
    let mut hk = HKEY::default();
    if unsafe { RegOpenKeyExW(root, pcw(&sw), Some(0), KEY_READ, &mut hk) }.is_err() {
        return;
    }
    for idx in 0..96u32 {
        let mut nb = [0u16; 260];
        let mut nl = nb.len() as u32;
        if unsafe {
            windows::Win32::System::Registry::RegEnumValueW(
                hk,
                idx,
                Some(PWSTR(nb.as_mut_ptr())),
                &mut nl,
                None,
                None,
                None,
                None,
            )
        }
        .is_err()
        {
            break;
        }
        let name = String::from_utf16_lossy(&nb[..nl as usize]).trim().to_string();
        if !name.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
            out.push(name);
        }
    }
    let _ = unsafe { RegCloseKey(hk) };
}

/// Enumerate `.exe` string values from a registry `OpenWithList` key into `app_exes`.
fn collect_openwith_list_exes(root: HKEY, sub: &str, out: &mut Vec<String>) {
    let sw = to_wide_z(sub);
    let mut hk = HKEY::default();
    if unsafe { RegOpenKeyExW(root, pcw(&sw), Some(0), KEY_READ, &mut hk) }.is_err() {
        return;
    }
    for idx in 0..48u32 {
        let mut nb = [0u16; 64];
        let mut nl = nb.len() as u32;
        let mut data = [0u16; 1024];
        let mut dl = (data.len() * 2) as u32;
        let mut ty = REG_VALUE_TYPE(0);
        if unsafe {
            windows::Win32::System::Registry::RegEnumValueW(
                hk,
                idx,
                Some(PWSTR(nb.as_mut_ptr())),
                &mut nl,
                None,
                Some(&mut ty.0),
                Some(data.as_mut_ptr() as *mut u8),
                Some(&mut dl),
            )
        }
        .is_err()
        {
            break;
        }
        if ty == REG_SZ && dl >= 2 {
            let s = from_wide(&data[..(dl as usize / 2).min(data.len())]).trim().to_string();
            if s.to_ascii_lowercase().ends_with(".exe") && !out.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
                out.push(s);
            }
        }
    }
    // Some OpenWithList keys store `.exe` names as subkeys (`HKCR\.ext\OpenWithList\app.exe`).
    for idx in 0..48u32 {
        let mut nb = [0u16; 260];
        let mut nl = nb.len() as u32;
        if unsafe {
            RegEnumKeyExW(hk, idx, Some(PWSTR(nb.as_mut_ptr())), &mut nl, None, None, None, None)
        }
        .is_err()
        {
            break;
        }
        let s = String::from_utf16_lossy(&nb[..nl as usize]).trim().to_string();
        if s.to_ascii_lowercase().ends_with(".exe") && !out.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
            out.push(s);
        }
    }
    let _ = unsafe { RegCloseKey(hk) };
}

/// Scan `HKLM` & `HKCU\SOFTWARE\RegisteredApplications` -> `<Capabilities>\FileAssociations`
/// for any installed Windows app (Microsoft Excel/Word/PowerPoint, LibreOffice, Chrome, Edge,
/// Firefox, VLC, mpv, Photoshop, GIMP, Audacity, Blender, WinRAR, 7-Zip, CAD, DAWs, etc.) that
/// explicitly declares support for `ext` (e.g. `.xlsx`, `.xlsm`, `.xlsb`, `.csv`, `.tsv`, `.ods`,
/// `.fods`, `.dif`, `.slk`, `.prn`, `.dbf`, `.mkv`, `.m2ts`, `.wav`, `.cr3`, `.psd`, ...).
fn collect_registered_app_progids(ext: &str, progids: &mut Vec<String>) {
    let sub = to_wide_z(r"SOFTWARE\RegisteredApplications");
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut hk = HKEY::default();
        if unsafe { RegOpenKeyExW(root, pcw(&sub), Some(0), KEY_READ, &mut hk) }.is_err() {
            continue;
        }
        for idx in 0..256u32 {
            let mut nb = [0u16; 260];
            let mut nl = nb.len() as u32;
            let mut data = [0u16; 520];
            let mut dl = (data.len() * 2) as u32;
            let mut ty = REG_VALUE_TYPE(0);
            if unsafe {
                windows::Win32::System::Registry::RegEnumValueW(
                    hk,
                    idx,
                    Some(PWSTR(nb.as_mut_ptr())),
                    &mut nl,
                    None,
                    Some(&mut ty.0),
                    Some(data.as_mut_ptr() as *mut u8),
                    Some(&mut dl),
                )
            }
            .is_err()
            {
                break;
            }
            if (ty == REG_SZ || ty == REG_EXPAND_SZ) && dl >= 2 {
                let cap_path = from_wide(&data[..(dl as usize / 2).min(data.len())]).trim().to_string();
                if cap_path.is_empty() {
                    continue;
                }
                let fa_key = format!(r"{cap_path}\FileAssociations");
                if let Some(pid) = reg_read_value_str(root, &fa_key, Some(ext)) {
                    if !pid.is_empty() && !progids.iter().any(|x| x.eq_ignore_ascii_case(&pid)) {
                        progids.push(pid);
                    }
                }
            }
        }
        let _ = unsafe { RegCloseKey(hk) };
    }
}

/// Universal, data-driven registry discovery across ALL 6 official Windows association sources
/// (`UserChoiceLatest`/`UserChoice`, `HKCU`/`HKCR\.ext` default ProgId, `OpenWithProgids`,
/// `OpenWithList`, `RegisteredApplications\Capabilities\FileAssociations`, and `PerceivedType` /
/// `SystemFileAssociations`) so ANY format supported by ANY installed Windows app opens cleanly
/// and appears in the `Open with >` hover submenu without hardcoding.
fn append_registry_ext_apps(ext: &str, rec: &mut Vec<AssocApp>, other: &mut Vec<AssocApp>, seen: &mut Vec<String>) {
    use windows::Win32::System::Registry::HKEY_CLASSES_ROOT;
    let mut progids: Vec<String> = Vec::new();
    let mut app_exes: Vec<String> = Vec::new();

    // 1. UserChoiceLatest / UserChoice ProgId (highest priority)
    if let Some(uc) = user_choice_progid(ext) {
        if !progids.iter().any(|x| x.eq_ignore_ascii_case(&uc)) {
            progids.push(uc);
        }
    }
    // 2. Classic HKCU / HKCR `.ext` default ProgId (handles Office, LibreOffice, CAD, RAW, video, archive formats)
    for (root, key) in [
        (HKEY_CURRENT_USER, format!(r"Software\Classes\{ext}")),
        (HKEY_CLASSES_ROOT, ext.to_string()),
    ] {
        if let Some(pid) = reg_read_value_str(root, &key, None) {
            if !pid.is_empty() && !progids.iter().any(|x| x.eq_ignore_ascii_case(&pid)) {
                progids.push(pid);
            }
        }
    }
    // 3. OpenWithProgids (per-user, HKCR, and SystemFileAssociations\.ext)
    for (root, sub) in [
        (HKEY_CURRENT_USER, format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\OpenWithProgids")),
        (HKEY_CLASSES_ROOT, format!(r"{ext}\OpenWithProgids")),
        (HKEY_CLASSES_ROOT, format!(r"SystemFileAssociations\{ext}\OpenWithProgids")),
    ] {
        collect_reg_value_names(root, &sub, &mut progids);
    }
    // 4. OpenWithList (per-user, HKCR, and SystemFileAssociations\.ext)
    for (root, sub) in [
        (HKEY_CURRENT_USER, format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\OpenWithList")),
        (HKEY_CLASSES_ROOT, format!(r"{ext}\OpenWithList")),
        (HKEY_CLASSES_ROOT, format!(r"SystemFileAssociations\{ext}\OpenWithList")),
    ] {
        collect_openwith_list_exes(root, &sub, &mut app_exes);
    }
    // 5. RegisteredApplications -> Capabilities\FileAssociations\.ext (every installed Windows app!)
    collect_registered_app_progids(ext, &mut progids);
    // 6. PerceivedType -> SystemFileAssociations\<PerceivedType> (covers specialized video/audio/photo/text formats)
    let perceived = reg_read_value_str(HKEY_CLASSES_ROOT, ext, Some("PerceivedType"))
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    if let Some(ref pt) = perceived {
        collect_reg_value_names(HKEY_CLASSES_ROOT, &format!(r"SystemFileAssociations\{pt}\OpenWithProgids"), &mut progids);
        collect_openwith_list_exes(HKEY_CLASSES_ROOT, &format!(r"SystemFileAssociations\{pt}\OpenWithList"), &mut app_exes);
    }
    // Direct SystemFileAssociations\.ext\shell\open\command (if any)
    if let Some(cmd) = reg_read_value_str(HKEY_CLASSES_ROOT, &format!(r"SystemFileAssociations\{ext}\shell\open\command"), None) {
        if let Some(exe) = extract_exe_from_command(&cmd) {
            let before = rec.len();
            push_exe_candidate(exe, true, rec, other, seen);
            if rec.len() > before && !is_looping_openwith_target(&cmd) {
                rec[before].cmd_template = Some(cmd);
            }
        }
    }

    for pid in progids {
        if let Some(cmd) = resolve_progid_command(&pid) {
            if let Some(exe) = extract_exe_from_command(&cmd) {
                let before = rec.len();
                push_exe_candidate(exe, true, rec, other, seen);
                if rec.len() > before {
                    rec[before].cmd_template = Some(cmd);
                }
                continue;
            }
        }
        if let Some(aumid) = resolve_progid_aumid(&pid) {
            // Packaged UWP/MSIX ProgId (e.g. AppX Photos, Store Excel, Windows Notepad): add with resolved AUMID
            // so activating it works directly via IApplicationActivationManager::ActivateForFile without Explorer.
            let raw_ui = reg_read_value_str(HKEY_CLASSES_ROOT, &format!(r"{pid}\Application"), Some("ApplicationName"))
                .or_else(|| reg_read_value_str(HKEY_CLASSES_ROOT, &pid, Some("FriendlyTypeName")))
                .or_else(|| assoc_query_str(&pid, windows::Win32::UI::Shell::ASSOCSTR_FRIENDLYAPPNAME));
            let ui_name = raw_ui
                .as_deref()
                .and_then(|s| if s.starts_with('@') { expand_indirect_string(s) } else { Some(s.to_string()) })
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| aumid.split('_').next().unwrap_or(&pid).to_string());
            let key = ui_name.trim().to_ascii_lowercase();
            if !key.is_empty() {
                if let Some(existing) = rec.iter_mut().chain(other.iter_mut()).find(|a| a.ui_name.eq_ignore_ascii_case(&ui_name)) {
                    if existing.aumid.is_none() {
                        existing.aumid = Some(aumid);
                    }
                } else if !seen.contains(&key) {
                    let icon_raw = reg_read_value_str(HKEY_CLASSES_ROOT, &format!(r"{pid}\Application"), Some("ApplicationIcon"))
                        .or_else(|| reg_read_value_str(HKEY_CLASSES_ROOT, &format!(r"{pid}\DefaultIcon"), None))
                        .unwrap_or_default();
                    let (icon_path, icon_idx) = split_icon_spec(&icon_raw);
                    seen.push(key);
                    rec.push(AssocApp {
                        ui_name: ui_name.trim().to_string(),
                        raw_name: aumid.clone(),
                        icon_path,
                        icon_idx: icon_idx.unwrap_or(0),
                        recommended: true,
                        subtitle: "Recommended app".into(),
                        aumid: Some(aumid),
                        cmd_template: None,
                        handler: None,
                    });
                }
            }
        }
    }

    for exe_name in app_exes {
        let cmd_key = to_wide_z(&format!(r"Applications\{exe_name}\shell\open\command"));
        let mut hk = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, pcw(&cmd_key), Some(0), KEY_READ, &mut hk) }.is_ok() {
            if let Some(cmd) = reg_read_default_str(hk) {
                if let Some(exe) = extract_exe_from_command(&cmd) {
                    let before = rec.len();
                    push_exe_candidate(exe, true, rec, other, seen);
                    if rec.len() > before && !is_looping_openwith_target(&cmd) {
                        rec[before].cmd_template = Some(cmd);
                    }
                }
            }
            let _ = unsafe { RegCloseKey(hk) };
        }
    }

    // Supplemental fallback for well-known built-in / portable desktop apps (including PerceivedType matches)
    let ext_low = ext.trim_start_matches('.').to_ascii_lowercase();
    let is_img = perceived.as_deref() == Some("image")
        || aether_shell_core::programs::apps::PHOTOS.exts().any(|(_, e)| e == ext_low)
        || matches!(ext_low.as_str(), "svg" | "psd" | "psb" | "eps" | "ai" | "tga" | "dds" | "exr" | "hdr" | "qoi");
    let is_txt = perceived.as_deref() == Some("text")
        || aether_shell_core::programs::apps::NOTEPAD.exts().any(|(_, e)| e == ext_low)
        || matches!(
            ext_low.as_str(),
            "prn" | "dif" | "slk" | "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "html" | "htm" | "css"
                | "sql" | "ps1" | "bat" | "sh" | "nu" | "env" | "c" | "cpp" | "h" | "hpp" | "java" | "go"
        );
    let is_sheet = matches!(
        ext_low.as_str(),
        "xlsx" | "xls" | "xlsm" | "xlsb" | "xltx" | "xltm" | "xlt" | "xla" | "xlam"
            | "csv" | "tsv" | "ods" | "fods" | "xml" | "prn" | "dif" | "slk" | "dbf"
    );
    let is_doc = matches!(ext_low.as_str(), "doc" | "docx" | "docm" | "dotx" | "rtf" | "odt" | "fodt");
    let is_web = is_img || matches!(ext_low.as_str(), "pdf" | "html" | "htm" | "svg" | "xml" | "json" | "mhtml" | "mht");
    let is_vid = matches!(perceived.as_deref(), Some("video" | "audio"))
        || crate::media::AUDIO.contains(&ext_low.as_str())
        || crate::media::VIDEO.contains(&ext_low.as_str())
        || matches!(ext_low.as_str(), "flv" | "f4v" | "vob" | "rmvb" | "rm" | "mxf" | "divx" | "mid" | "midi" | "ape" | "wv");
    let builtin_candidates: [(&str, bool); 11] = [
        ("excel.exe", is_sheet),
        ("scalc.exe", is_sheet),
        ("winword.exe", is_doc),
        ("swriter.exe", is_doc),
        ("code.exe", is_txt || is_sheet),
        ("notepad++.exe", is_txt),
        ("mspaint.exe", is_img),
        ("notepad.exe", is_txt),
        ("msedge.exe", is_web),
        ("chrome.exe", is_web),
        ("firefox.exe", is_web),
    ];
    for (bin, is_rec) in builtin_candidates {
        if let Some(p) = aether_shell_core::programs::terminal_shell::find_program(bin) {
            push_exe_candidate(p, is_rec, rec, other, seen);
        }
    }
    if is_vid {
        for bin in ["vlc.exe", "mpv.exe"] {
            if let Some(p) = aether_shell_core::programs::terminal_shell::find_program(bin) {
                push_exe_candidate(p, true, rec, other, seen);
            }
        }
    }
}

/// Whether AetherRS built-in app `exe` directly supports `cur_ext` (single source of truth
/// synced with `aether_shell_core::programs::apps` + `crate::media`).
fn aether_app_supports_ext(exe: &str, cur_ext: &str) -> bool {
    if cur_ext.is_empty() {
        return false;
    }
    match exe {
        "aethernotepad.exe" => {
            aether_shell_core::programs::apps::NOTEPAD.exts().any(|(_, e)| e == cur_ext)
                || matches!(
                    cur_ext,
                    "prn" | "dif" | "slk" | "html" | "htm" | "css" | "js" | "ts" | "tsx" | "jsx"
                        | "rs" | "py" | "c" | "cpp" | "h" | "hpp" | "java" | "go" | "sql"
                        | "ps1" | "bat" | "cmd" | "sh" | "nu" | "env" | "svg"
                )
        }
        "aetherphotos.exe" => aether_shell_core::programs::apps::PHOTOS.exts().any(|(_, e)| e == cur_ext),
        "aethermedia.exe" => {
            crate::media::AUDIO.contains(&cur_ext)
                || crate::media::VIDEO.contains(&cur_ext)
                || matches!(cur_ext, "flv" | "f4v" | "vob" | "mxf" | "rmvb")
        }
        "aethertools.exe" => cur_ext == "pdf",
        "aethersnip.exe" => matches!(cur_ext, "png" | "jpg" | "jpeg" | "bmp" | "webp"),
        _ => false,
    }
}

/// Add AetherRS native file-capable apps + registered desktop App Paths so the Open With picker
/// always offers a comprehensive, selectable, scrollable list of real installed apps.
fn append_installed_apps(ext_hint: &str, rec: &mut Vec<AssocApp>, other: &mut Vec<AssocApp>, seen: &mut Vec<String>) {
    append_registry_ext_apps(ext_hint, rec, other, seen);
    // Always check AetherRS install dir in addition to current exe_dir so apps are found regardless of launch path.
    let mut app_dirs = vec![crate::log::exe_dir()];
    if let Some(la) = std::env::var_os("LOCALAPPDATA") {
        let inst = PathBuf::from(la).join("AetherRS");
        if inst.is_dir() && !app_dirs.contains(&inst) {
            app_dirs.push(inst);
        }
    }
    let aether_apps = [
        ("AetherRS Notepad", "aethernotepad.exe"),
        ("AetherRS Photos", "aetherphotos.exe"),
        ("AetherRS Media Player", "aethermedia.exe"),
        ("AetherRS Daily Tools", "aethertools.exe"),
        ("AetherRS Snipping Tool", "aethersnip.exe"),
    ];
    let cur_ext = ext_hint.trim_start_matches('.').to_ascii_lowercase();
    for (ui, exe) in aether_apps {
        let key = ui.to_ascii_lowercase();
        let found = app_dirs.iter().map(|d| d.join(exe)).find(|p| p.is_file());
        if let Some(p) = found {
            if !seen.contains(&key) {
                seen.push(key);
                let ps = p.to_string_lossy().into_owned();
                let is_rec = aether_app_supports_ext(exe, &cur_ext);
                let app = AssocApp {
                    ui_name: ui.into(),
                    raw_name: ps.clone(),
                    icon_path: ps,
                    icon_idx: 0,
                    recommended: is_rec,
                    subtitle: if is_rec { "AetherRS app".into() } else { exe.into() },
                    aumid: None,
                    cmd_template: None,
                    handler: None,
                };
                if is_rec {
                    rec.push(app);
                } else {
                    other.push(app);
                }
            }
        }
    }

    let subkey = to_wide_z(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths");
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut hparent = HKEY::default();
        if unsafe { RegOpenKeyExW(root, pcw(&subkey), Some(0), KEY_READ, &mut hparent) }.is_err() {
            continue;
        }
        for idx in 0..256u32 {
            let mut name_buf = [0u16; 260];
            let mut name_len = name_buf.len() as u32;
            let er = unsafe {
                RegEnumKeyExW(
                    hparent,
                    idx,
                    Some(PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if er.is_err() {
                break;
            }
            let kname = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            if !kname.to_ascii_lowercase().ends_with(".exe") {
                continue;
            }
            let stem_low = Path::new(&kname)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if stem_low.is_empty() || skip_helper_exe(&stem_low) {
                continue;
            }
            let kw = to_wide_z(&kname);
            let mut hsub = HKEY::default();
            if unsafe { RegOpenKeyExW(hparent, pcw(&kw), Some(0), KEY_READ, &mut hsub) }.is_err() {
                continue;
            }
            let path_opt = reg_read_default_str(hsub);
            let _ = unsafe { RegCloseKey(hsub) };
            let Some(exe_str) = path_opt else { continue };
            let exe_p = Path::new(&exe_str);
            if !exe_p.is_file() {
                continue;
            }
            let ui_name = friendly_name_for_exe(exe_p);
            let key = ui_name.to_ascii_lowercase();
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            other.push(AssocApp {
                ui_name,
                raw_name: exe_str.clone(),
                icon_path: exe_str,
                icon_idx: 0,
                recommended: false,
                subtitle: kname,
                aumid: None,
                cmd_template: None,
                handler: None,
            });
        }
        let _ = unsafe { RegCloseKey(hparent) };
    }
}

/// Enumerate all applications Windows knows can open `file_path`, split cleanly into
/// Recommended apps first (in Windows order) followed by Other apps (alphabetical), deduplicated,
/// supplemented with installed desktop apps so the picker is never empty.
pub fn enumerate_handlers(file_path: &Path) -> Vec<AssocApp> {
    let ext = match file_path.extension().and_then(|e| e.to_str()) {
        Some(e) if !e.is_empty() => format!(".{e}"),
        // Extensionless files: fall back to .txt so text editors and general apps are offered.
        _ => ".txt".to_string(),
    };

    let mut rec: Vec<AssocApp> = Vec::new();
    let mut other: Vec<AssocApp> = Vec::new();
    let mut seen: Vec<String> = Vec::new();

    if let Some(raw_ext) = file_path.extension().and_then(|e| e.to_str()) {
        if aether_shell_core::devices::printers::is_3d_model_ext(raw_ext) {
            for s in aether_shell_core::devices::printers::installed_slicers() {
                let exe_str = s.exe.to_string_lossy().into_owned();
                let key = s.name.to_ascii_lowercase();
                if !seen.contains(&key) {
                    seen.push(key);
                    rec.push(AssocApp {
                        ui_name: s.name.to_string(),
                        raw_name: exe_str.clone(),
                        icon_path: exe_str,
                        icon_idx: 0,
                        recommended: true,
                        subtitle: "3D Slicer".to_string(),
                        aumid: None,
                        cmd_template: None,
                        handler: None,
                    });
                }
            }
        }
    }

    enum_sh_assoc(&ext, true, &mut rec, &mut other, &mut seen);
    // If Windows returned few handlers for an uncommon/unknown extension, also include text/general handlers.
    if rec.len() + other.len() < 8 && !ext.eq_ignore_ascii_case(".txt") {
        enum_sh_assoc(".txt", false, &mut rec, &mut other, &mut seen);
    }
    append_installed_apps(&ext, &mut rec, &mut other, &mut seen);

    other.sort_few_by(|a, b| a.ui_name.to_ascii_lowercase().cmp(&b.ui_name.to_ascii_lowercase()));
    rec.extend(other);
    rec
}

/// Fast list of genuinely compatible apps for the cascading `Open with >` hover submenu.
/// Unlike `enumerate_handlers`, does NOT include unrelated fallback apps for brand-new unknown extensions
/// so unknown extensions without a default/compatible app open the picker directly (matching Windows).
pub fn quick_submenu_apps(file_path: &Path) -> Vec<AssocApp> {
    let Some(raw_ext) = file_path.extension().and_then(|e| e.to_str()).filter(|e| !e.is_empty()) else {
        return Vec::new();
    };
    let ext = format!(".{}", raw_ext.to_ascii_lowercase());
    let mut rec: Vec<AssocApp> = Vec::new();
    let mut other: Vec<AssocApp> = Vec::new();
    let mut seen: Vec<String> = Vec::new();

    if aether_shell_core::devices::printers::is_3d_model_ext(raw_ext) {
        for s in aether_shell_core::devices::printers::installed_slicers() {
            let exe_str = s.exe.to_string_lossy().into_owned();
            let key = s.name.to_ascii_lowercase();
            if !seen.contains(&key) {
                seen.push(key);
                rec.push(AssocApp {
                    ui_name: s.name.to_string(),
                    raw_name: exe_str.clone(),
                    icon_path: exe_str,
                    icon_idx: 0,
                    recommended: true,
                    subtitle: "3D Slicer".to_string(),
                    aumid: None,
                    cmd_template: None,
                    handler: None,
                });
            }
        }
    }

    enum_sh_assoc(&ext, true, &mut rec, &mut other, &mut seen);
    append_registry_ext_apps(&ext, &mut rec, &mut other, &mut seen);

    // Include AetherRS built-in apps ONLY when they explicitly match this extension.
    let mut app_dirs = vec![crate::log::exe_dir()];
    if let Some(la) = std::env::var_os("LOCALAPPDATA") {
        let inst = PathBuf::from(la).join("AetherRS");
        if inst.is_dir() && !app_dirs.contains(&inst) {
            app_dirs.push(inst);
        }
    }
    let aether_apps = [
        ("AetherRS Notepad", "aethernotepad.exe"),
        ("AetherRS Photos", "aetherphotos.exe"),
        ("AetherRS Media Player", "aethermedia.exe"),
        ("AetherRS Daily Tools", "aethertools.exe"),
        ("AetherRS Snipping Tool", "aethersnip.exe"),
    ];
    let cur_ext = raw_ext.to_ascii_lowercase();
    for (ui, exe) in aether_apps {
        if !aether_app_supports_ext(exe, &cur_ext) {
            continue;
        }
        let key = ui.to_ascii_lowercase();
        if seen.contains(&key) {
            continue;
        }
        if let Some(p) = app_dirs.iter().map(|d| d.join(exe)).find(|p| p.is_file()) {
            seen.push(key);
            let ps = p.to_string_lossy().into_owned();
            rec.push(AssocApp {
                ui_name: ui.into(),
                raw_name: ps.clone(),
                icon_path: ps,
                icon_idx: 0,
                recommended: true,
                subtitle: "AetherRS app".into(),
                aumid: None,
                cmd_template: None,
                handler: None,
            });
        }
    }

    // Keep only genuinely compatible (recommended) handlers, capped cleanly for the side menu.
    rec.truncate(10);
    rec
}

/// Pure rule matching Windows: show the cascading `Open with >` hover submenu when the file type
/// has a default app or compatible handlers; hide the flyout (open dialog directly) for first-time
/// unknown extensions that have neither a default app nor compatible handlers.
pub fn should_show_openwith_submenu(file_path: &Path, compatible_apps: &[AssocApp]) -> bool {
    !compatible_apps.is_empty() && (has_default_assoc(file_path) || compatible_apps.iter().any(|a| a.recommended))
}

/// Pure helper: filter apps by case-insensitive query matching `ui_name` or `subtitle`.
pub fn matches_app_filter(ui_name: &str, subtitle: &str, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    ui_name.to_ascii_lowercase().contains(&q) || subtitle.to_ascii_lowercase().contains(&q)
}

/// Pure helper: footer button labels for the Open With dialog.
/// When an app is selected, show ("Always", "Just once"); when no app is available/matched,
/// show ("Close", "Browse Microsoft Store").
pub fn footer_labels(has_selection: bool) -> (&'static str, &'static str) {
    if has_selection {
        ("Always", "Just once")
    } else {
        ("Close", "Browse Microsoft Store")
    }
}

/// Expand a Windows PRI / indirect resource string (`@{PackageFullName?ms-resource://...}`)
/// to a real filesystem path via `SHLoadIndirectString`.
fn expand_indirect_string(s: &str) -> Option<String> {
    if !s.starts_with('@') {
        return None;
    }
    let src = to_wide_z(s);
    let mut out = vec![0u16; 1024];
    if unsafe { SHLoadIndirectString(pcw(&src), &mut out, None) }.is_ok() {
        let len = out.iter().position(|&c| c == 0).unwrap_or(out.len());
        let resolved = String::from_utf16_lossy(&out[..len]).trim().trim_matches('"').to_string();
        if !resolved.is_empty() {
            return Some(resolved);
        }
    }
    None
}

/// Resolve a UWP/MSIX resource logo path (including `@{...}` indirect strings and paths
/// missing `.scale-100` / `.targetsize-24` suffixes).
fn resolve_image_path(path: &str) -> Option<PathBuf> {
    let raw = path.trim().trim_matches('"');
    if raw.is_empty() {
        return None;
    }
    let expanded;
    let clean = if raw.starts_with('@') {
        expanded = expand_indirect_string(raw)?;
        expanded.as_str()
    } else {
        raw
    };
    let p = Path::new(clean);
    if p.is_file() {
        return Some(p.to_path_buf());
    }
    let ext = p.extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("png") && !ext.eq_ignore_ascii_case("jpg") {
        return None;
    }
    let stem = p.file_stem()?.to_str()?;
    let dir = p.parent()?;
    for suffix in [
        ".targetsize-48_altform-unplated",
        ".targetsize-48",
        ".targetsize-64_altform-unplated",
        ".targetsize-64",
        ".scale-200",
        ".scale-150",
        ".targetsize-32_altform-unplated",
        ".targetsize-32",
        ".scale-125",
        ".scale-100",
        ".targetsize-24_altform-unplated",
        ".targetsize-24",
    ] {
        let cand = dir.join(format!("{stem}{suffix}.{ext}"));
        if cand.is_file() {
            return Some(cand);
        }
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        let prefix = format!("{}.", stem.to_ascii_lowercase());
        let ext_dot = format!(".{}", ext.to_ascii_lowercase());
        let mut best: Option<(i32, PathBuf)> = None;
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().into_owned();
            let low = name.to_ascii_lowercase();
            if low.starts_with(&prefix) && low.ends_with(&ext_dot) {
                let score = if low.contains("unplated") { 20 } else { 0 }
                    + if low.contains("48") || low.contains("scale-200") {
                        100
                    } else if low.contains("64") || low.contains("scale-150") {
                        90
                    } else if low.contains("32") || low.contains("scale-125") {
                        70
                    } else if low.contains("256") || low.contains("scale-400") {
                        60
                    } else if low.contains("scale-100") {
                        40
                    } else if low.contains("24") {
                        20
                    } else {
                        10
                    };
                if best.as_ref().is_none_or(|(s, _)| score > *s) {
                    best = Some((score, ent.path()));
                }
            }
        }
        if let Some((_, p)) = best {
            return Some(p);
        }
    }
    None
}

/// Decode an image file (PNG/JPG/BMP) via WIC into a top-down 32-bit premultiplied BGRA DIB.
fn decode_wic_dib(path: &Path, size: i32) -> Option<(HBITMAP, Vec<u32>)> {
    let f: IWICImagingFactory = unsafe {
        CoCreateInstance(&CLSID_WICImagingFactory, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER)
    }
    .ok()?;
    let wp = to_wide_z(&path.to_string_lossy());
    let dec = unsafe {
        f.CreateDecoderFromFilename(pcw(&wp), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
    }
    .ok()?;
    let fr = unsafe { dec.GetFrame(0) }.ok()?;
    let fsrc: &IWICBitmapSource = &fr;
    let scl = unsafe { f.CreateBitmapScaler() }.ok()?;
    unsafe { scl.Initialize(fsrc, size as u32, size as u32, WICBitmapInterpolationModeFant) }.ok()?;
    let cv = unsafe { f.CreateFormatConverter() }.ok()?;
    unsafe {
        cv.Initialize(
            &scl,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
    }
    .ok()?;

    let stride = (size * 4) as u32;
    let mut pixels = vec![0u32; (size * size) as usize];
    // SAFETY: the same memory, seen as bytes.
    let buf = unsafe {
        std::slice::from_raw_parts_mut(pixels.as_mut_ptr() as *mut u8, pixels.len() * 4)
    };
    unsafe { cv.CopyPixels(std::ptr::null(), stride, buf) }.ok()?;

    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let bmp = unsafe { CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    if bits.is_null() {
        let _ = unsafe { DeleteObject(HGDIOBJ(bmp.0)) };
        return None;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u32, pixels.len());
    }
    Some((bmp, pixels))
}

/// Convert a 32-bit DIB HBITMAP into an HICON (caller owns and destroys the HICON).
fn dib_to_hicon(color_bmp: HBITMAP, size: i32) -> Option<HICON> {
    let mask_bytes = (((size + 31) / 32) * 4 * size) as usize;
    let zeros = vec![0u8; mask_bytes.max(4)];
    let mask = unsafe {
        windows::Win32::Graphics::Gdi::CreateBitmap(size, size, 1, 1, Some(zeros.as_ptr() as *const c_void))
    };
    if mask.is_invalid() {
        return None;
    }
    let ii = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color_bmp };
    let icon = unsafe { CreateIconIndirect(&ii) }.ok();
    let _ = unsafe { DeleteObject(HGDIOBJ(mask.0)) };
    icon.filter(|h| !h.is_invalid())
}

/// Render an HICON into a 32-bit premultiplied BGRA top-down HBITMAP for Win32 menus.
fn hicon_to_menu_bmp(icon: HICON, size: i32) -> Option<HBITMAP> {
    if !(1..=1024).contains(&size) {
        return None;
    }
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return None;
    }
    let Ok(bmp) = (unsafe { CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) }) else {
        let _ = unsafe { DeleteDC(dc) };
        return None;
    };
    if bits.is_null() {
        let _ = unsafe { DeleteObject(HGDIOBJ(bmp.0)) };
        let _ = unsafe { DeleteDC(dc) };
        return None;
    }
    let n = (size as usize).checked_mul(size as usize)?;
    // SAFETY: `bits` belongs to the bitmap of `n` pixels, which lives until the end.
    unsafe {
        std::slice::from_raw_parts_mut(bits as *mut u32, n).fill(0);
        let old = SelectObject(dc, HGDIOBJ(bmp.0));
        let _ = DrawIconEx(dc, 0, 0, icon, size, size, 0, None, DI_NORMAL);
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        let px = std::slice::from_raw_parts_mut(bits as *mut u32, n);
        let has_alpha = px.iter().any(|&p| (p >> 24) != 0);
        if !has_alpha {
            for p in px.iter_mut() {
                if (*p & 0x00FF_FFFF) != 0 {
                    *p |= 0xFF00_0000;
                }
            }
        }
    }
    Some(bmp)
}

/// Extract a crisp shell icon via `SHGetImageList` at the best native resolution for `size` px.
pub(crate) fn shell_imagelist_hicon(target: &str, use_attrs: bool, size: i32) -> Option<HICON> {
    use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
    use windows::Win32::UI::Shell::{
        SHGetImageList, SHGFI_SYSICONINDEX, SHIL_EXTRALARGE, SHIL_JUMBO, SHIL_LARGE, SHIL_SMALL,
    };
    let w = to_wide_z(target);
    let mut sfi = SHFILEINFOW::default();
    let flags = SHGFI_SYSICONINDEX | if use_attrs { SHGFI_USEFILEATTRIBUTES } else { Default::default() };
    let attrs = if use_attrs {
        windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL
    } else {
        windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0)
    };
    let r = unsafe {
        SHGetFileInfoW(pcw(&w), attrs, Some(&mut sfi), std::mem::size_of::<SHFILEINFOW>() as u32, flags)
    };
    if r == 0 {
        return None;
    }
    let list_id = if size > 48 {
        SHIL_JUMBO as i32
    } else if size > 32 {
        SHIL_EXTRALARGE as i32
    } else if size > 20 {
        SHIL_LARGE as i32
    } else {
        SHIL_SMALL as i32
    };
    let il: IImageList = unsafe { SHGetImageList::<IImageList>(list_id) }.ok()?;
    let h = unsafe { il.GetIcon(sfi.iIcon, ILD_TRANSPARENT.0) }.ok()?;
    (!h.is_invalid()).then_some(h)
}

/// Extract an icon at exact `size x size` pixels directly from an EXE/DLL/ICO resource using `PrivateExtractIconsW`.
fn extract_exact_hicon(path: &str, idx: i32, size: i32) -> Option<HICON> {
    let w = to_wide_z(path);
    if w.len() > 260 {
        return shell_imagelist_hicon(path, false, size);
    }
    let mut fixed = [0u16; 260];
    fixed[..w.len()].copy_from_slice(&w);
    let mut icons = [HICON::default()];
    let n = unsafe { PrivateExtractIconsW(&fixed, idx, size, size, Some(&mut icons), None, 0) };
    (n > 0 && !icons[0].is_invalid()).then_some(icons[0])
}

/// Load a file's shell icon at crisp native DPI resolution (`size` px) for the dialog header.
fn load_file_hicon(file_path: &Path, size: i32) -> Option<HICON> {
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .map(|e| format!(".{e}"))
        .unwrap_or_else(|| ".txt".into());
    if let Some(hi) = shell_imagelist_hicon(&ext, true, size) {
        return Some(hi);
    }
    let w = to_wide_z(&ext);
    let mut sfi = SHFILEINFOW::default();
    let r = unsafe {
        SHGetFileInfoW(
            pcw(&w),
            windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_USEFILEATTRIBUTES,
        )
    };
    (r != 0 && !sfi.hIcon.is_invalid()).then_some(sfi.hIcon)
}

/// Extract a razor-sharp HICON for an `AssocApp` at exact `size` px (supports UWP PNG logos & Win32 EXE/DLL icons).
pub fn load_app_hicon(app: &AssocApp, size: i32) -> Option<HICON> {
    let size = size.clamp(16, 128);
    if let Some(img) = resolve_image_path(&app.icon_path) {
        let ext = img.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext.eq_ignore_ascii_case("png") || ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("bmp") {
            if let Some((bmp, _)) = decode_wic_dib(&img, size) {
                let icon = dib_to_hicon(bmp, size);
                let _ = unsafe { DeleteObject(HGDIOBJ(bmp.0)) };
                if icon.is_some() {
                    return icon;
                }
            }
        }
    }
    let raw_src = if !app.icon_path.is_empty() { &app.icon_path } else { &app.raw_name };
    let (clean, parsed_idx) = split_icon_spec(raw_src);
    let icon_idx = parsed_idx.unwrap_or(app.icon_idx);
    if !clean.is_empty() {
        if let Some(hi) = extract_exact_hicon(&clean, icon_idx, size) {
            return Some(hi);
        }
        if let Some(hi) = shell_imagelist_hicon(&clean, false, size) {
            return Some(hi);
        }
        let w = to_wide_z(&clean);
        let mut small = HICON::default();
        let mut large = HICON::default();
        let n = unsafe {
            ExtractIconExW(
                pcw(&w),
                icon_idx,
                if size >= 24 { Some(&mut large) } else { None },
                if size < 24 { Some(&mut small) } else { None },
                1,
            )
        };
        let picked = if size >= 24 { large } else { small };
        if n > 0 && !picked.is_invalid() {
            return Some(picked);
        }
    }
    if let Some(resolved_exe) = resolve_app_exe(&app.raw_name, &app.icon_path) {
        if let Some(hi) = extract_exact_hicon(&resolved_exe, 0, size) {
            return Some(hi);
        }
        if let Some(hi) = shell_imagelist_hicon(&resolved_exe, false, size) {
            return Some(hi);
        }
        let w = to_wide_z(&resolved_exe);
        let mut small = HICON::default();
        let mut large = HICON::default();
        let n = unsafe {
            ExtractIconExW(
                pcw(&w),
                0,
                if size >= 24 { Some(&mut large) } else { None },
                if size < 24 { Some(&mut small) } else { None },
                1,
            )
        };
        let picked = if size >= 24 { large } else { small };
        if n > 0 && !picked.is_invalid() {
            return Some(picked);
        }
    }
    if let Some(hi) = shell_imagelist_hicon(".exe", true, size) {
        return Some(hi);
    }
    let mut sfi = SHFILEINFOW::default();
    let exe_w = to_wide_z(".exe");
    let flags = SHGFI_ICON | SHGFI_USEFILEATTRIBUTES | if size < 24 { SHGFI_SMALLICON } else { Default::default() };
    let r = unsafe {
        SHGetFileInfoW(
            pcw(&exe_w),
            windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    (r != 0 && !sfi.hIcon.is_invalid()).then_some(sfi.hIcon)
}

/// Load a 32-bit premultiplied BGRA menu bitmap for an `AssocApp`.
pub fn load_app_menu_bitmap(app: &AssocApp, size: i32) -> Option<HBITMAP> {
    if let Some(img) = resolve_image_path(&app.icon_path) {
        let ext = img.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext.eq_ignore_ascii_case("png") || ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("bmp") {
            if let Some((bmp, _)) = decode_wic_dib(&img, size) {
                return Some(bmp);
            }
        }
    }
    let icon = load_app_hicon(app, size)?;
    let bmp = hicon_to_menu_bmp(icon, size);
    let _ = unsafe { DestroyIcon(icon) };
    bmp
}

/// Built submenu + owned resources (`handlers` and `bitmaps` must be freed after menu tracking).
pub struct OpenWithMenu {
    pub menu: HMENU,
    pub more_menu: Option<HMENU>,
    pub handlers: Vec<AssocApp>,
    pub bitmaps: Vec<HBITMAP>,
}

impl OpenWithMenu {
    pub fn cleanup_bitmaps(&mut self) {
        for b in self.bitmaps.drain(..) {
            let _ = unsafe { DeleteObject(HGDIOBJ(b.0)) };
        }
    }
}

fn append_app_item(menu: HMENU, id: u32, app: &AssocApp, icon_px: i32, bitmaps: &mut Vec<HBITMAP>) {
    let label = app.ui_name.replace('&', "&&");
    let w = to_wide_z(&label);
    let _ = unsafe { crate::lang::AppendMenuW(menu, MF_STRING, id as usize, pcw(&w)) };
    if let Some(bmp) = load_app_menu_bitmap(app, icon_px) {
        let mii = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_BITMAP,
            hbmpItem: bmp,
            ..Default::default()
        };
        let _ = unsafe { SetMenuItemInfoW(menu, id, false, &mii) };
        bitmaps.push(bmp);
    }
}

/// Build an accurate "Open with" submenu containing all recommended apps, other installed apps,
/// and "Choose another app..." which opens our centered Win11 Mica picker dialog.
pub fn build_submenu(file_path: &Path, icon_px: i32) -> Option<OpenWithMenu> {
    let handlers = enumerate_handlers(file_path);
    let menu = unsafe { CreatePopupMenu() }.ok()?;
    let mut bitmaps: Vec<HBITMAP> = Vec::new();
    let mut more_menu: Option<HMENU> = None;

    let rec_count = handlers.iter().filter(|a| a.recommended).count();
    let other_count = handlers.len().saturating_sub(rec_count);

    for (i, app) in handlers.iter().enumerate().take(rec_count.min(14)) {
        append_app_item(menu, OW_CMD_FIRST + i as u32, app, icon_px, &mut bitmaps);
    }

    if other_count > 0 {
        let inline_other = if rec_count <= 2 { other_count.min(6) } else { 0 };
        if inline_other > 0 {
            if rec_count > 0 {
                let _ = unsafe { crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
            }
            for i in rec_count..(rec_count + inline_other) {
                append_app_item(menu, OW_CMD_FIRST + i as u32, &handlers[i], icon_px, &mut bitmaps);
            }
        }
        let rest_start = rec_count + inline_other;
        if rest_start < handlers.len() {
            if rec_count > 0 || inline_other > 0 {
                let _ = unsafe { crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
            }
            if let Ok(sub) = unsafe { CreatePopupMenu() } {
                for i in rest_start..handlers.len().min(64) {
                    append_app_item(sub, OW_CMD_FIRST + i as u32, &handlers[i], icon_px, &mut bitmaps);
                }
                let lbl = to_wide_z("More apps");
                let _ = unsafe { crate::lang::AppendMenuW(menu, MF_POPUP, sub.0 as usize, pcw(&lbl)) };
                more_menu = Some(sub);
            }
        }
    }

    if !handlers.is_empty() {
        let _ = unsafe { crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
    }
    let choose = to_wide_z("&Choose another app...");
    let _ = unsafe { crate::lang::AppendMenuW(menu, MF_STRING, OW_CMD_CHOOSE as usize, pcw(&choose)) };

    Some(OpenWithMenu { menu, more_menu, handlers, bitmaps })
}

/// Launch `file_path` with `exe_path` via ShellExecuteW.
fn launch_exe_with_file(owner: HWND, exe_path: &str, file_path: &Path) -> bool {
    let verb = to_wide_z("open");
    let exe_w = to_wide_z(exe_path);
    let params = format!("\"{}\"", file_path.to_string_lossy());
    let params_w = to_wide_z(&params);
    let dir = file_path.parent().map(|d| to_wide_z(&d.to_string_lossy()));
    let dir_p = dir.as_ref().map_or(PCWSTR::null(), |v| pcw(v));
    let r = unsafe {
        ShellExecuteW(
            if owner.0.is_null() { None } else { Some(owner) },
            pcw(&verb),
            pcw(&exe_w),
            pcw(&params_w),
            dir_p,
            SW_SHOWNORMAL,
        )
    };
    (r.0 as isize) > 32
}

/// Create an `IDataObject` for a single file path (needed by `IAssocHandler::Invoke`).
pub fn data_object_for_path(path: &Path) -> Option<IDataObject> {
    use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, BHID_DataObject};
    let item: IShellItem = unsafe {
        SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)
    }
    .ok()?;
    unsafe { item.BindToHandler::<_, IDataObject>(None, &BHID_DataObject) }.ok()
}

/// Invoke `app` on `file_path` without ever looping back into Windows's broken `OpenWith.exe`
/// (critical in `AetherRS only` mode where `explorer.exe` is not running):
/// 1. Direct expanded Win32 `shell\open\command` template (preserves app flags).
/// 2. Resolved desktop `.exe` path (rejecting `OpenWith.exe` / `aetherfiles.exe`).
/// 3. Native UWP / MSIX `IApplicationActivationManager::ActivateForFile` (works without Explorer!).
/// 4. Raw desktop `.exe` path.
/// 5. Only as last resort (or when Explorer is running): `IAssocHandler::Invoke`.
pub fn invoke_handler(owner: HWND, app: &AssocApp, data_obj: Option<&IDataObject>, file_path: &Path) -> bool {
    if let Some(ref cmd) = app.cmd_template {
        if launch_command_template(owner, cmd, file_path) {
            return true;
        }
    }
    if let Some(exe) = resolve_app_exe(&app.raw_name, &app.icon_path) {
        if !is_looping_openwith_target(&exe) && launch_exe_with_file(owner, &exe, file_path) {
            return true;
        }
    }
    if let Some(ref aumid) = app.aumid {
        if activate_uwp_for_file(aumid, file_path) {
            return true;
        }
    }
    let raw = app.raw_name.trim().trim_matches('"');
    if !raw.is_empty()
        && !is_looping_openwith_target(raw)
        && Path::new(raw).is_file()
        && launch_exe_with_file(owner, raw, file_path)
    {
        return true;
    }
    if crate::files::win::explorer_process_running() {
        if let Some(ref handler) = app.handler {
            let owned_do;
            let pdo = match data_obj {
                Some(d) => Some(d),
                None => {
                    owned_do = data_object_for_path(file_path);
                    owned_do.as_ref()
                }
            };
            if let Some(d) = pdo {
                if unsafe { handler.Invoke(d) }.is_ok() {
                    return true;
                }
            }
        }
    }
    false
}

/// Register a per-user HKCU `Applications\<exe>` + `OpenWithProgids` entry for a direct desktop EXE
/// when the user picks "Always" on a supplemental app without an `IAssocHandler`.
fn register_user_exe_default(exe_path: &str, ui_name: &str, file_path: &Path) {
    let Some(ext) = file_path.extension().and_then(|e| e.to_str()).filter(|e| !e.is_empty()) else {
        return;
    };
    let Some(exe_name) = Path::new(exe_path).file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let progid = format!("AetherRS.Custom.{}", ext.to_ascii_lowercase());
    let cmd = format!("\"{exe_path}\" \"%1\"");
    let _ = crate::reg::set_string(&format!(r"Software\Classes\Applications\{exe_name}"), "FriendlyAppName", ui_name);
    let _ = crate::reg::set_string(&format!(r"Software\Classes\Applications\{exe_name}\shell\open\command"), "", &cmd);
    let _ = crate::reg::set_string(&format!(r"Software\Classes\{progid}"), "", ui_name);
    let _ = crate::reg::set_string(&format!(r"Software\Classes\{progid}\DefaultIcon"), "", &format!("{exe_path},0"));
    let _ = crate::reg::set_string(&format!(r"Software\Classes\{progid}\shell\open\command"), "", &cmd);
    let _ = crate::reg::set_string(&format!(r"Software\Classes\.{ext}\OpenWithProgids"), &progid, "");
    // Only set HKCU default if no stronger UserChoice already owns the extension.
    if default_app_name(&format!(".{ext}")).is_none() {
        let _ = crate::reg::set_string(&format!(r"Software\Classes\.{ext}"), "", &progid);
    }
}

/// Set `app` as default handler (when Windows permits `MakeDefault` + our reliable per-user override)
/// and invoke it on `file_path`.
pub fn make_default_and_invoke(
    owner: HWND,
    app: &AssocApp,
    data_obj: Option<&IDataObject>,
    file_path: &Path,
) -> bool {
    if let Some(ref handler) = app.handler {
        let desc = to_wide_z(&app.ui_name);
        let _ = unsafe { handler.MakeDefault(pcw(&desc)) };
    }
    let aumid_str = app.aumid.as_deref().unwrap_or("");
    let cmd_str = app.cmd_template.as_deref().unwrap_or("");
    let resolved_exe = resolve_app_exe(&app.raw_name, &app.icon_path)
        .filter(|e| !is_looping_openwith_target(e))
        .or_else(|| {
            app.cmd_template
                .as_deref()
                .and_then(extract_exe_from_command)
                .filter(|e| !is_looping_openwith_target(e) && Path::new(e).is_file())
        })
        .or_else(|| {
            let raw = app.raw_name.trim().trim_matches('"');
            (!raw.is_empty() && !is_looping_openwith_target(raw) && Path::new(raw).is_file())
                .then(|| raw.to_string())
        });
    if let Some(ref exe) = resolved_exe {
        register_user_exe_default(exe, &app.ui_name, file_path);
        save_user_default(file_path, exe, &app.ui_name, aumid_str, cmd_str);
    } else if !cmd_str.is_empty() || !aumid_str.is_empty() || app.handler.is_some() {
        // Packaged (Store/UWP) app or template-only handler without a direct desktop .exe:
        // persist AUMID / command template & UI name so opening launches directly without Explorer.
        save_user_default(file_path, "", &app.ui_name, aumid_str, cmd_str);
    }
    unsafe {
        windows::Win32::UI::Shell::SHChangeNotify(
            windows::Win32::UI::Shell::SHCNE_ASSOCCHANGED,
            windows::Win32::UI::Shell::SHCNF_IDLIST,
            None,
            None,
        );
    }
    crate::files::icon_pipeline::bump_assoc_epoch();
    invoke_handler(owner, app, data_obj, file_path)
}

/// Show a file picker owned by `owner` and return the chosen file-system path.
/// `filter` is `(label, pattern)`; `start_dir` is the folder the picker opens in.
fn pick_path(owner: HWND, title: &str, filter: Option<(&str, &str)>, start_dir: Option<&str>) -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName};
    let dlg: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let title_w = to_wide_z(title);
    let spec = filter.map(|(n, s)| (to_wide_z(n), to_wide_z(s)));
    // SAFETY: every wide string outlives the dialog calls that read it.
    unsafe {
        let _ = dlg.SetTitle(pcw(&title_w));
        if let Some((ref n, ref s)) = spec {
            let _ = dlg.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: pcw(n), pszSpec: pcw(s) }]);
        }
        if let Some(dir) = start_dir.filter(|d| Path::new(d).is_dir()) {
            let folder: windows::core::Result<IShellItem> = SHCreateItemFromParsingName(&HSTRING::from(dir), None);
            if let Ok(folder) = folder {
                let _ = dlg.SetFolder(&folder);
            }
        }
        dlg.Show(if owner.0.is_null() { None } else { Some(owner) }).ok()?;
        let item = dlg.GetResult().ok()?;
        let p = take_cotask_pwstr(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?);
        (!p.is_empty()).then(|| PathBuf::from(p))
    }
}

/// "Choose an app on your PC": pick a program and turn it into a list entry. Like Windows, the
/// program is not launched yet; it joins the list selected and waits for "Always" / "Just once".
fn browse_for_app(owner: HWND) -> Option<AssocApp> {
    let start = std::env::var("ProgramFiles").ok();
    let exe = pick_path(owner, "Choose an app on your PC", Some(("Programs", "*.exe;*.com;*.bat;*.cmd")), start.as_deref())?;
    let exe_s = exe.to_string_lossy().to_string();
    let stem = exe.file_stem().and_then(|s| s.to_str()).unwrap_or("App").to_string();
    let ui_name = crate::taskmgr::model::version_field(&exe_s, "FileDescription")
        .filter(|d| !d.trim().is_empty())
        .unwrap_or(stem);
    Some(AssocApp {
        ui_name,
        raw_name: exe_s.clone(),
        icon_path: exe_s,
        icon_idx: 0,
        recommended: true,
        subtitle: exe.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string(),
        aumid: None,
        cmd_template: None,
        handler: None,
    })
}

include!("dialog.rs");
include!("server.rs");
