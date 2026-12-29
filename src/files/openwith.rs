//! Accurate Windows "Open with" handler enumeration (`SHAssocEnumHandlers` + installed app
//! discovery), menu icon loading (Win32 icons + WIC UWP PNG logos), and an aesthetic,
//! centered Win11 Mica "Open with" picker with live search, smooth draggable scrolling,
//! and "Always" / "Just once" actions.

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
    TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR,
    VK_RETURN, VK_UP,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    ExtractIconExW, FileOpenDialog, IAssocHandler, IFileOpenDialog, SHAssocEnumHandlers,
    SHGetFileInfoW, SHLoadIndirectString, ShellExecuteW, ASSOC_FILTER_NONE, SHFILEINFOW,
    SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, want_dark};
use crate::wide::{from_wide, pcw, to_wide_z};

/// Menu command ID range reserved for our enriched "Open with" submenu (no overlap with shell CM).
pub const OW_CMD_FIRST: u32 = 0x6000;
pub const OW_CMD_CHOOSE: u32 = 0x7F00;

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
    } else if let Some(found) = crate::terminal_shell::find_program(&exe) {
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
    if crate::files::frame::explorer_process_running() && has_default_assoc(file_path) {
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
    if crate::files::picker::active() {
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
    if should_aether_handle_open(file_path) && crate::apps::open_file(&file_path.to_string_lossy()) {
        return true;
    }
    if launch_default_windows_handler(owner, file_path) {
        return true;
    }
    if crate::printers::is_3d_model_ext(&ext) && crate::printers::open_in_slicer(file_path, None) {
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
            | "aethertaskmgr" | "aethervolmixer" | "aetheradmin" | "aethercleanup"
            | "aethersearch" | "aethercam" | "aetherrecorder" | "aethercalc" | "aetherclock" | "explorer"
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
    if let Some(found) = crate::terminal_shell::find_program(&expanded) {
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
        || crate::apps::PHOTOS.exts().any(|(_, e)| e == ext_low)
        || matches!(ext_low.as_str(), "svg" | "psd" | "psb" | "eps" | "ai" | "tga" | "dds" | "exr" | "hdr" | "qoi");
    let is_txt = perceived.as_deref() == Some("text")
        || crate::apps::NOTEPAD.exts().any(|(_, e)| e == ext_low)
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
        if let Some(p) = crate::terminal_shell::find_program(bin) {
            push_exe_candidate(p, is_rec, rec, other, seen);
        }
    }
    if is_vid {
        for bin in ["vlc.exe", "mpv.exe"] {
            if let Some(p) = crate::terminal_shell::find_program(bin) {
                push_exe_candidate(p, true, rec, other, seen);
            }
        }
    }
}

/// Whether AetherRS built-in app `exe` directly supports `cur_ext` (single source of truth
/// synced with `crate::apps` + `crate::media`).
fn aether_app_supports_ext(exe: &str, cur_ext: &str) -> bool {
    if cur_ext.is_empty() {
        return false;
    }
    match exe {
        "aethernotepad.exe" => {
            crate::apps::NOTEPAD.exts().any(|(_, e)| e == cur_ext)
                || matches!(
                    cur_ext,
                    "prn" | "dif" | "slk" | "html" | "htm" | "css" | "js" | "ts" | "tsx" | "jsx"
                        | "rs" | "py" | "c" | "cpp" | "h" | "hpp" | "java" | "go" | "sql"
                        | "ps1" | "bat" | "cmd" | "sh" | "nu" | "env" | "svg"
                )
        }
        "aetherphotos.exe" => crate::apps::PHOTOS.exts().any(|(_, e)| e == cur_ext),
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
        if crate::printers::is_3d_model_ext(raw_ext) {
            for s in crate::printers::installed_slicers() {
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

    other.sort_by(|a, b| a.ui_name.to_ascii_lowercase().cmp(&b.ui_name.to_ascii_lowercase()));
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

    if crate::printers::is_3d_model_ext(raw_ext) {
        for s in crate::printers::installed_slicers() {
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
    let n = (size * size) as usize;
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
        return None;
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
    if crate::files::frame::explorer_process_running() {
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

// ============================================================================
// Windows 11-style "Open with" dialog ("Always" / "Just once")
// ============================================================================

const DLG_CLASS: &str = "AetherRSOpenWithDlg";
const FOOTER_H: f32 = 72.0;
/// Icon sizes in DIPs: the file icon beside the file name, and the app icons in the list.
const FILE_ICON_DIP: f32 = 16.0;
const APP_ICON_DIP: f32 = 24.0;

struct RowEntry {
    /// None = section header or link row; Some(idx) = index into `apps`.
    app_idx: Option<usize>,
    label: String,
    /// Link rows: 2 = Choose an app on your PC, 5 = Browse apps in the Microsoft Store,
    /// 6 = Clear the search filter, 7 = Choose the file to open (Windows passed no file).
    action: i32,
}

struct DlgState {
    hwnd: HWND,
    owner: HWND,
    file_path: PathBuf,
    /// False when Windows started Open With without saying which file it is for.
    has_file: bool,
    file_name: String,
    ext_label: String,
    file_icon: Option<HICON>,
    apps: Vec<AssocApp>,
    default_idx: Option<usize>,
    icons: Vec<Option<HICON>>,
    data_obj: Option<IDataObject>,
    filter: String,
    rows: Vec<RowEntry>,
    selected: Option<usize>,
    hover_row: Option<usize>,
    hover_btn: i32, // 0=none, 1=caption close, 3=always, 4=once, 5=store, 6=clear search, 8=footer close
    hover_sb: bool,
    drag_sb: Option<(f32, f32)>, // (start_y_dip, start_scroll)
    scroll: f32,
    dark: bool,
    accent: Color,
    scale: f32,
    w_dip: f32,
    h_dip: f32,
    done: bool,
    tracking: bool,
}

impl Drop for DlgState {
    fn drop(&mut self) {
        if let Some(h) = self.file_icon.take() {
            let _ = unsafe { DestroyIcon(h) };
        }
        for h in self.icons.drain(..).flatten() {
            let _ = unsafe { DestroyIcon(h) };
        }
    }
}

thread_local! {
    static ACTIVE_DLG: RefCell<Option<Box<DlgState>>> = const { RefCell::new(None) };
}

fn c_rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(crate::app_frame::want_dark());
    c_rgba(r, g, b, 1.0)
}

fn icon_px(dip: f32, scale: f32) -> i32 {
    (dip * scale).round() as i32
}

/// File name and ".ext" label shown in the dialog header.
fn file_labels(path: &Path) -> (String, String) {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("File").to_string();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    (name, ext)
}

/// Handler list for `path`, the matching list icons, and the index of the current default app.
fn load_apps(path: &Path, ext_label: &str, scale: f32) -> (Vec<AssocApp>, Vec<Option<HICON>>, Option<usize>) {
    let apps = enumerate_handlers(path);
    let px = icon_px(APP_ICON_DIP, scale);
    let icons = apps.iter().map(|a| load_app_hicon(a, px)).collect();
    let default_idx =
        default_app_name(ext_label).and_then(|n| apps.iter().position(|a| a.ui_name.eq_ignore_ascii_case(&n)));
    (apps, icons, default_idx)
}

/// Bring an AetherRS "Open with" dialog that is already open to the front.
/// Returns false when none is open.
pub fn focus_existing_dialog() -> bool {
    let cls = to_wide_z(DLG_CLASS);
    let Ok(h) = (unsafe { FindWindowW(pcw(&cls), PCWSTR::null()) }) else { return false };
    if h.0.is_null() || !unsafe { IsWindowVisible(h) }.as_bool() {
        return false;
    }
    let _ = unsafe { SetForegroundWindow(h) };
    true
}

impl DlgState {
    fn rebuild_rows(&mut self) {
        self.rows.clear();
        let header = |label: String| RowEntry { app_idx: None, label, action: 0 };
        let link = |label: &str, action: i32| RowEntry { app_idx: None, label: label.to_string(), action };
        // With nothing to pick, the footer already offers "Browse Microsoft Store", so the list
        // doesn't repeat it.
        if !self.has_file {
            self.rows.push(link("Choose the file to open...", 7));
            self.selected = None;
            self.scroll = 0.0;
            return;
        }
        let app_row = |i: usize, apps: &[AssocApp]| RowEntry { app_idx: Some(i), label: apps[i].ui_name.clone(), action: 0 };
        let mut rec = Vec::new();
        let mut oth = Vec::new();
        for (i, a) in self.apps.iter().enumerate() {
            if Some(i) == self.default_idx || !matches_app_filter(&a.ui_name, &a.subtitle, &self.filter) {
                continue;
            }
            if a.recommended {
                rec.push(i);
            } else {
                oth.push(i);
            }
        }
        if let Some(d) = self.default_idx {
            if matches_app_filter(&self.apps[d].ui_name, &self.apps[d].subtitle, &self.filter) {
                self.rows.push(header("Current default".into()));
                self.rows.push(app_row(d, &self.apps));
            }
        }
        if !rec.is_empty() {
            self.rows.push(header("Suggested apps".into()));
            for i in rec {
                self.rows.push(app_row(i, &self.apps));
            }
        }
        if !oth.is_empty() {
            self.rows.push(header("More apps".into()));
            for i in oth {
                self.rows.push(app_row(i, &self.apps));
            }
        }
        let filtering = !self.filter.trim().is_empty();
        let has_apps = self.rows.iter().any(|r| r.app_idx.is_some());
        if has_apps {
            self.rows.push(header("Other options".into()));
        } else {
            self.rows.push(header(if filtering {
                format!("No apps match \"{}\"", self.filter.trim())
            } else if !self.ext_label.is_empty() {
                format!("No installed app opens {} files", self.ext_label)
            } else {
                "No installed app opens this file".into()
            }));
            if filtering {
                self.rows.push(link("Clear search", 6));
            }
        }
        self.rows.push(link("Choose an app on your PC", 2));
        if has_apps {
            self.rows.push(link("Browse apps in the Microsoft Store", 5));
        }

        let sel_ok = self.selected.is_some_and(|s| self.rows.iter().any(|r| r.app_idx == Some(s)));
        if !sel_ok {
            self.selected = self.rows.iter().find_map(|r| r.app_idx);
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    fn is_empty_state(&self) -> bool {
        self.selected.is_none()
    }

    fn title(&self) -> String {
        if self.has_file && !self.ext_label.is_empty() {
            format!("Select an app to open this {} file", self.ext_label)
        } else {
            "Select an app to open this file".into()
        }
    }

    fn header_h(&self) -> f32 {
        if self.filter.is_empty() { 96.0 } else { 128.0 }
    }

    fn list_start_offset(&self) -> f32 {
        4.0
    }

    /// Caption-style close button in the top-right corner (turns red on hover, like Windows).
    fn close_rect(&self) -> Rect {
        Rect { left: self.w_dip - 46.0, top: 0.0, right: self.w_dip, bottom: 32.0 }
    }

    /// Filter box; only shown (and hit-tested) while the user is typing to filter apps.
    fn search_rect(&self) -> Rect {
        Rect { left: 24.0, top: 90.0, right: self.w_dip - 24.0, bottom: 120.0 }
    }

    fn clear_search_rect(&self) -> Rect {
        let sr = self.search_rect();
        Rect { left: sr.right - 28.0, top: sr.top + 3.0, right: sr.right - 4.0, bottom: sr.bottom - 3.0 }
    }

    fn list_rect(&self) -> Rect {
        Rect { left: 0.0, top: self.header_h(), right: self.w_dip, bottom: self.h_dip - FOOTER_H }
    }

    fn scrollbar_track_rect(&self) -> Rect {
        let lr = self.list_rect();
        Rect { left: self.w_dip - 14.0, top: lr.top + 6.0, right: self.w_dip - 2.0, bottom: lr.bottom - 6.0 }
    }

    fn scrollbar_thumb_rect(&self) -> Option<Rect> {
        let max_s = self.max_scroll();
        if max_s <= 0.0 {
            return None;
        }
        let tr = self.scrollbar_track_rect();
        let vh = (tr.bottom - tr.top).max(1.0);
        let total = self.content_height().max(vh);
        let th = (vh * (vh / total)).max(32.0).min(vh);
        let ty = tr.top + (self.scroll / max_s) * (vh - th);
        let w = if self.hover_sb || self.drag_sb.is_some() { 6.0 } else { 3.0 };
        Some(Rect { left: self.w_dip - 5.0 - w, top: ty, right: self.w_dip - 5.0, bottom: ty + th })
    }

    /// Right-aligned footer buttons: (secondary, primary). Primary is "Just once", or
    /// "Browse Microsoft Store" when there is nothing to pick.
    fn footer_rects(&self) -> (Rect, Rect) {
        let (pad, gap, bh) = (24.0, 8.0, 32.0);
        let top = self.h_dip - FOOTER_H + (FOOTER_H - bh) / 2.0;
        let rw = if self.is_empty_state() { 196.0 } else { 124.0 };
        let primary = Rect { left: self.w_dip - pad - rw, top, right: self.w_dip - pad, bottom: top + bh };
        let secondary = Rect { left: primary.left - gap - 124.0, top, right: primary.left - gap, bottom: top + bh };
        (secondary, primary)
    }

    fn row_height(r: &RowEntry) -> f32 {
        match (r.app_idx, r.action) {
            (Some(_), _) => 44.0,
            (None, 0) => 36.0,
            _ => 40.0,
        }
    }

    fn content_height(&self) -> f32 {
        self.list_start_offset() + self.rows.iter().map(Self::row_height).sum::<f32>() + 10.0
    }

    fn max_scroll(&self) -> f32 {
        let lr = self.list_rect();
        (self.content_height() - (lr.bottom - lr.top)).max(0.0)
    }

    fn ensure_selected_visible(&mut self) {
        let Some(sel) = self.selected else { return };
        let lr = self.list_rect();
        let vh = lr.bottom - lr.top;
        let mut y = self.list_start_offset();
        for r in &self.rows {
            let h = Self::row_height(r);
            if r.app_idx == Some(sel) {
                if y < self.scroll {
                    self.scroll = y;
                } else if y + h > self.scroll + vh {
                    self.scroll = (y + h - vh).max(0.0);
                }
                break;
            }
            y += h;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    fn move_sel(&mut self, delta: i32) {
        let items: Vec<usize> = self.rows.iter().filter_map(|r| r.app_idx).collect();
        if items.is_empty() {
            return;
        }
        let cur = self.selected.and_then(|s| items.iter().position(|&x| x == s)).unwrap_or(0) as i32;
        let next = (cur + delta).clamp(0, items.len() as i32 - 1) as usize;
        self.selected = Some(items[next]);
        self.ensure_selected_visible();
    }

    fn hit_test_row(&self, x: f32, y: f32) -> Option<usize> {
        let lr = self.list_rect();
        if x < 12.0 || x > self.w_dip - 16.0 || y < lr.top || y > lr.bottom {
            return None;
        }
        let mut ry = lr.top + self.list_start_offset() - self.scroll;
        for (i, r) in self.rows.iter().enumerate() {
            let h = Self::row_height(r);
            if y >= ry && y < ry + h {
                return (r.app_idx.is_some() || r.action != 0).then_some(i);
            }
            ry += h;
        }
        None
    }

    fn hit_test_btn(&self, x: f32, y: f32) -> i32 {
        let in_r = |r: Rect| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
        if in_r(self.close_rect()) {
            return 1;
        }
        if !self.filter.is_empty() && in_r(self.clear_search_rect()) {
            return 6;
        }
        let (secondary, primary) = self.footer_rects();
        if in_r(secondary) {
            if self.is_empty_state() { 8 } else { 3 }
        } else if in_r(primary) {
            if self.is_empty_state() { 5 } else { 4 }
        } else {
            0
        }
    }

    fn paint(&self, hdc: HDC) {
        let pw = (self.w_dip * self.scale).round() as i32;
        let ph = (self.h_dip * self.scale).round() as i32;
        let Some(c) = Canvas::new(pw, ph, self.scale) else { return };
        c.set_mica(true);
        c.clear_transparent();

        let dark = self.dark;
        let white = c_rgba(255, 255, 255, 1.0);
        let body_bg = Color { a: 0.97, ..aether_core::canvas::tint(dark, 0.05) };
        let foot_bg = aether_core::canvas::tint(dark, 0.0);
        let hover_bg = if dark { c_rgba(255, 255, 255, 0.06) } else { c_rgba(0, 0, 0, 0.04) };
        let sel_bg = if dark { c_rgba(255, 255, 255, 0.09) } else { c_rgba(0, 0, 0, 0.06) };
        let btn_bg = if dark { c_rgba(255, 255, 255, 0.07) } else { c_rgba(255, 255, 255, 1.0) };
        let btn_hot = if dark { c_rgba(255, 255, 255, 0.11) } else { c_rgba(249, 249, 249, 1.0) };
        let border = if dark { c_rgba(255, 255, 255, 0.08) } else { c_rgba(0, 0, 0, 0.10) };
        let text = if dark { white } else { c_rgba(26, 26, 26, 1.0) };
        let sub = if dark { c_rgba(255, 255, 255, 0.64) } else { c_rgba(0, 0, 0, 0.61) };
        let faint = if dark { c_rgba(255, 255, 255, 0.40) } else { c_rgba(0, 0, 0, 0.40) };

        // Windows 11 uses a lighter accent shade in dark mode for links, pills and primary buttons.
        let acc = self.accent;
        let lift = |v: f32, k: f32| v + (1.0 - v) * k;
        let acc_ui = if dark { Color { r: lift(acc.r, 0.45), g: lift(acc.g, 0.45), b: lift(acc.b, 0.45), a: 1.0 } } else { acc };
        let acc_hov = Color { r: acc_ui.r * 0.9, g: acc_ui.g * 0.9, b: acc_ui.b * 0.9, a: 1.0 };
        let on_acc = if dark { c_rgba(0, 0, 0, 1.0) } else { white };

        let full = Rect { left: 0.0, top: 0.0, right: self.w_dip, bottom: self.h_dip };
        c.fill(full, 0.0, body_bg);

        let f_title = Font::new("Segoe UI Variable Display", 20.0, 600, false, self.scale);
        let f_file = Font::new("Segoe UI Variable Text", 12.0, 400, false, self.scale);
        let f_sec = Font::new("Segoe UI Variable Text", 12.0, 600, false, self.scale);
        let f_item = Font::new("Segoe UI Variable Text", 14.0, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 14.0, 400, true, self.scale);
        let f_cap = Font::new("Segoe Fluent Icons", 10.0, 400, true, self.scale);
        let f_glyph = Font::new("Segoe Fluent Icons", 16.0, 400, true, self.scale);
        let f_small_glyph = Font::new("Segoe Fluent Icons", 12.0, 400, true, self.scale);

        // Caption close button (unified icon-only semantic crimson hover, zero background box).
        let cr = self.close_rect();
        let (cr_r, cr_g, cr_b) = aether_ui::caption::CLOSE_HOVER_RGB;
        c.text(
            "\u{E8BB}",
            &f_cap,
            cr,
            if self.hover_btn == 1 { c_rgba(cr_r, cr_g, cr_b, 1.0) } else { text },
        );

        // Title and the file it is about.
        let tr = Rect { left: 24.0, top: 28.0, right: self.w_dip - 48.0, bottom: 58.0 };
        c.text(&self.title(), &f_title, tr, text);
        let fy = 62.0;
        if self.has_file {
            let mut fx = 24.0;
            if let Some(fi) = self.file_icon {
                c.icon(fi, 24.0, fy + 2.0, FILE_ICON_DIP);
                fx = 46.0;
            }
            c.text(crate::lang::keep(&self.file_name), &f_file, Rect { left: fx, top: fy, right: self.w_dip - 24.0, bottom: fy + 20.0 }, sub);
        } else {
            let note = "Windows didn't say which file to open. Choose it first.";
            c.text(note, &f_file, Rect { left: 24.0, top: fy, right: self.w_dip - 24.0, bottom: fy + 20.0 }, sub);
        }

        // Filter box, shown only while typing (Windows' dialog has no search box at rest).
        if !self.filter.is_empty() {
            let sr = self.search_rect();
            c.fill(sr, 4.0, btn_bg);
            c.stroke(sr, 4.0, border, 1.0);
            c.line(sr.left + 1.0, sr.bottom - 1.0, sr.right - 1.0, sr.bottom - 1.0, acc_ui, 2.0);
            c.text("\u{E721}", &f_small_glyph, Rect { left: sr.left + 6.0, top: sr.top, right: sr.left + 28.0, bottom: sr.bottom }, sub);
            let (caret, sel) = crate::text_edit::view("openwith", &self.filter);
            let (x0, x1) = (sr.left + 32.0, sr.right - 32.0);
            let x_of = |at: usize| (x0 + if at == 0 { 0.0 } else { c.text_w(&self.filter[..at], &f_file) }).min(x1);
            if sel.is_empty() {
                c.line(x_of(caret) + 0.5, sr.top + 7.0, x_of(caret) + 0.5, sr.bottom - 7.0, text, 1.0);
            } else {
                c.fill(Rect { left: x_of(sel.start), top: sr.top + 5.0, right: x_of(sel.end), bottom: sr.bottom - 5.0 }, 2.0, Color { a: 0.4, ..acc_ui });
            }
            c.text(crate::lang::keep(&self.filter), &f_file, Rect { left: x0, top: sr.top, right: x1, bottom: sr.bottom }, text);
            let xr = self.clear_search_rect();
            if self.hover_btn == 6 {
                c.fill(xr, 3.0, hover_bg);
            }
            c.text("\u{E711}", &f_small_glyph, xr, sub);
        }

        // App list.
        let lr = self.list_rect();
        c.set_clip(Some(lr));
        let mut ry = lr.top + self.list_start_offset() - self.scroll;
        for (i, row) in self.rows.iter().enumerate() {
            let rh = Self::row_height(row);
            if ry + rh >= lr.top && ry <= lr.bottom {
                let rr = Rect { left: 12.0, top: ry + 2.0, right: self.w_dip - 16.0, bottom: ry + rh - 2.0 };
                let my = (rr.top + rr.bottom) * 0.5;
                let is_hov = self.hover_row == Some(i);
                match (row.app_idx, row.action) {
                    (Some(ai), _) => {
                        let is_sel = self.selected == Some(ai);
                        if is_sel {
                            c.fill(rr, 4.0, sel_bg);
                            c.fill(Rect { left: rr.left, top: my - 8.0, right: rr.left + 3.0, bottom: my + 8.0 }, 1.5, acc_ui);
                        } else if is_hov {
                            c.fill(rr, 4.0, hover_bg);
                        }
                        if let Some(Some(ic)) = self.icons.get(ai) {
                            c.icon(*ic, rr.left + 14.0, my - APP_ICON_DIP * 0.5, APP_ICON_DIP);
                        }
                        c.text(&row.label, &f_item, Rect { left: rr.left + 50.0, top: rr.top, right: rr.right - 12.0, bottom: rr.bottom }, text);
                    }
                    (None, 0) => {
                        c.text(&row.label, &f_sec, Rect { left: 24.0, top: ry + 10.0, right: self.w_dip - 24.0, bottom: ry + rh }, sub);
                    }
                    (None, action) => {
                        let primary = action == 7;
                        if primary {
                            c.fill(rr, 4.0, if is_hov { acc_hov } else { acc_ui });
                        } else if is_hov {
                            c.fill(rr, 4.0, hover_bg);
                        }
                        let glyph = match action {
                            2 => "\u{E8E5}",
                            5 => "\u{E719}",
                            6 => "\u{E711}",
                            _ => "\u{E8E5}",
                        };
                        let col = if primary { on_acc } else { acc_ui };
                        c.text(glyph, &f_glyph, Rect { left: rr.left + 14.0, top: rr.top, right: rr.left + 38.0, bottom: rr.bottom }, col);
                        c.text(&row.label, &f_item, Rect { left: rr.left + 50.0, top: rr.top, right: rr.right - 12.0, bottom: rr.bottom }, col);
                    }
                }
            }
            ry += rh;
        }
        if let Some(thumb) = self.scrollbar_thumb_rect() {
            let sc = if self.drag_sb.is_some() || self.hover_sb { sub } else { faint };
            c.fill(thumb, 3.0, sc);
        }
        c.set_clip(None);

        // Footer: secondary + primary buttons, right-aligned like Windows.
        let foot = Rect { left: 0.0, top: self.h_dip - FOOTER_H, right: self.w_dip, bottom: self.h_dip };
        c.fill(foot, 0.0, foot_bg);
        c.line(0.0, foot.top, self.w_dip, foot.top, border, 1.0);
        let (sec_r, pri_r) = self.footer_rects();
        let has_sel = self.selected.is_some();
        let (sec_lbl, pri_lbl) = footer_labels(has_sel);
        let (sec_id, pri_id) = if has_sel { (3, 4) } else { (8, 5) };
        c.fill(sec_r, 4.0, if self.hover_btn == sec_id { btn_hot } else { btn_bg });
        c.stroke(sec_r, 4.0, border, 1.0);
        c.text(sec_lbl, &f_btn, sec_r, text);
        // Without a file, "Choose the file to open" is the main action, so the Store button stays plain.
        if self.has_file {
            c.fill(pri_r, 4.0, if self.hover_btn == pri_id { acc_hov } else { acc_ui });
            c.text(pri_lbl, &f_btn, pri_r, on_acc);
        } else {
            c.fill(pri_r, 4.0, if self.hover_btn == pri_id { btn_hot } else { btn_bg });
            c.stroke(pri_r, 4.0, border, 1.0);
            c.text(pri_lbl, &f_btn, pri_r, text);
        }

        c.blit(hdc);
    }
}

/// Mark the dialog finished and wake its modal loop even when no further input arrives.
fn dlg_set_done() {
    ACTIVE_DLG.with(|c| {
        if let Ok(mut b) = c.try_borrow_mut() {
            if let Some(st) = b.as_mut() {
                st.done = true;
                let _ = unsafe { PostMessageW(Some(st.hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
            }
        }
    });
}

fn dlg_trigger_action(action: i32) {
    enum Choice {
        None,
        Browse(HWND),
        PickFile(HWND, f32),
        Store(String),
        Run { owner: HWND, idx: usize, always: bool },
    }
    let choice = ACTIVE_DLG.with(|cell| {
        let b = cell.borrow();
        let Some(st) = b.as_ref() else { return Choice::None };
        match action {
            2 if st.has_file => Choice::Browse(st.hwnd),
            7 => Choice::PickFile(st.hwnd, st.scale),
            5 => Choice::Store(st.ext_label.trim_start_matches('.').to_string()),
            3 | 4 => match st.selected {
                Some(idx) => Choice::Run { owner: st.owner, idx, always: action == 3 },
                None => Choice::None,
            },
            _ => Choice::None,
        }
    });
    // Every branch below runs with the RefCell released: pickers, Store and app launches pump messages.
    match choice {
        Choice::None => {}
        Choice::Store(ext) => {
            let uri = if ext.is_empty() {
                "ms-windows-store://home".to_string()
            } else {
                format!("ms-windows-store://assoc/?FileExt={ext}")
            };
            let uri = to_wide_z(&uri);
            let verb = to_wide_z("open");
            unsafe {
                let _ = ShellExecuteW(None, pcw(&verb), pcw(&uri), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
            }
            dlg_set_done();
        }
        Choice::Browse(dlg_hwnd) => {
            let Some(app) = browse_for_app(dlg_hwnd) else { return };
            ACTIVE_DLG.with(|c| {
                let Ok(mut b) = c.try_borrow_mut() else { return };
                let Some(st) = b.as_mut() else { return };
                let idx = match st.apps.iter().position(|a| a.raw_name.eq_ignore_ascii_case(&app.raw_name)) {
                    Some(i) => i,
                    None => {
                        st.icons.push(load_app_hicon(&app, icon_px(APP_ICON_DIP, st.scale)));
                        st.apps.push(app);
                        st.apps.len() - 1
                    }
                };
                st.filter.clear();
                st.rebuild_rows();
                st.selected = Some(idx);
                st.ensure_selected_visible();
                let _ = unsafe { InvalidateRect(Some(st.hwnd), None, false) };
            });
        }
        Choice::PickFile(dlg_hwnd, scale) => {
            let downloads = std::env::var("USERPROFILE").ok().map(|u| format!(r"{u}\Downloads"));
            let Some(path) = pick_path(dlg_hwnd, "Choose the file to open", None, downloads.as_deref()) else { return };
            let (file_name, ext_label) = file_labels(&path);
            let (apps, icons, default_idx) = load_apps(&path, &ext_label, scale);
            let data_obj = data_object_for_path(&path);
            let file_icon = load_file_hicon(&path, icon_px(FILE_ICON_DIP, scale));
            ACTIVE_DLG.with(|c| {
                let Ok(mut b) = c.try_borrow_mut() else { return };
                let Some(st) = b.as_mut() else { return };
                if let Some(old) = st.file_icon.take() {
                    let _ = unsafe { DestroyIcon(old) };
                }
                for old in st.icons.drain(..).flatten() {
                    let _ = unsafe { DestroyIcon(old) };
                }
                st.file_path = path;
                st.has_file = true;
                st.file_name = file_name;
                st.ext_label = ext_label;
                st.file_icon = file_icon;
                st.apps = apps;
                st.icons = icons;
                st.default_idx = default_idx;
                st.data_obj = data_obj;
                st.filter.clear();
                st.selected = None;
                st.scroll = 0.0;
                st.rebuild_rows();
                let _ = unsafe { InvalidateRect(Some(st.hwnd), None, false) };
            });
        }
        Choice::Run { owner, idx, always } => {
            let job = ACTIVE_DLG.with(|c| {
                c.borrow().as_ref().and_then(|st| {
                    st.apps.get(idx).map(|app| (app.clone(), st.data_obj.clone(), st.file_path.clone()))
                })
            });
            let ok = match job {
                Some((app, data_obj, path)) => {
                    if always {
                        make_default_and_invoke(owner, &app, data_obj.as_ref(), &path)
                    } else {
                        invoke_handler(owner, &app, data_obj.as_ref(), &path)
                    }
                }
                None => false,
            };
            if ok {
                dlg_set_done();
            } else {
                let msg = to_wide_z("The selected app could not open this file. Choose another app.");
                let title = to_wide_z("Open with");
                unsafe {
                    let _ = crate::lang::MessageBoxW(None, pcw(&msg), pcw(&title), MB_OK | MB_ICONWARNING);
                }
            }
        }
    }
}

/// Longest text in the filter box.
const FILTER_MAX: usize = 48;

/// Edit the filter text; the list follows when it changed. True = the key was for the text.
fn dlg_filter(h: HWND, edit: impl FnOnce(&mut String) -> bool) -> bool {
    ACTIVE_DLG.with(|c| {
        let mut b = c.borrow_mut();
        let Some(st) = b.as_mut().filter(|st| st.has_file) else { return false };
        let old = st.filter.clone();
        let used = edit(&mut st.filter);
        if st.filter != old {
            st.scroll = 0.0;
            st.rebuild_rows();
        }
        if used {
            // SAFETY: our dialog window.
            let _ = unsafe { InvalidateRect(Some(h), None, false) };
        }
        used
    })
}

unsafe extern "system" fn dlg_wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        0x02E0 /* WM_DPICHANGED */ => {
            let dpi = ((wp.0 & 0xFFFF) as u32).max(96);
            let scale = dpi as f32 / 96.0;
            if lp.0 != 0 {
                let rc = *(lp.0 as *const RECT);
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                    h,
                    None,
                    rc.left,
                    rc.top,
                    (rc.right - rc.left).max(320),
                    (rc.bottom - rc.top).max(360),
                    windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                );
            }
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if (st.scale - scale).abs() > 0.01 {
                        st.scale = scale;
                        if let Some(old) = st.file_icon.take() {
                            let _ = DestroyIcon(old);
                        }
                        st.file_icon = load_file_hicon(&st.file_path, icon_px(FILE_ICON_DIP, scale));
                        for old in st.icons.drain(..).flatten() {
                            let _ = DestroyIcon(old);
                        }
                        let app_px = icon_px(APP_ICON_DIP, scale);
                        st.icons = st.apps.iter().map(|a| load_app_hicon(a, app_px)).collect();
                    }
                    let mut rc = RECT::default();
                    if GetClientRect(h, &mut rc).is_ok() {
                        st.w_dip = (rc.right - rc.left).max(320) as f32 / scale;
                        st.h_dip = (rc.bottom - rc.top).max(360) as f32 / scale;
                    }
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let (x, y) = (px / st.scale, py / st.scale);
                    if let Some((sy, sscroll)) = st.drag_sb {
                        let tr = st.scrollbar_track_rect();
                        let max_s = st.max_scroll();
                        if let Some(th) = st.scrollbar_thumb_rect() {
                            let travel = ((tr.bottom - tr.top) - (th.bottom - th.top)).max(1.0);
                            st.scroll = (sscroll + ((y - sy) / travel) * max_s).clamp(0.0, max_s);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                        return;
                    }
                    if !st.tracking {
                        st.tracking = true;
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    let nr = st.hit_test_row(x, y);
                    let nb = st.hit_test_btn(x, y);
                    let tr = st.scrollbar_track_rect();
                    let nsb = st.max_scroll() > 0.0 && x >= tr.left && x <= tr.right && y >= tr.top && y <= tr.bottom;
                    if nr != st.hover_row || nb != st.hover_btn || nsb != st.hover_sb {
                        st.hover_row = nr;
                        st.hover_btn = nb;
                        st.hover_sb = nsb;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    if st.hover_row.is_some() || st.hover_btn != 0 || st.hover_sb {
                        st.hover_row = None;
                        st.hover_btn = 0;
                        st.hover_sb = false;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as i16) as f32 / 120.0;
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.scroll = (st.scroll - delta * 62.0).clamp(0.0, st.max_scroll());
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut action = 0i32;
            let mut drag = false;
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let (x, y) = (px / st.scale, py / st.scale);
                    let btn = st.hit_test_btn(x, y);
                    if btn == 1 || btn == 8 {
                        st.done = true;
                        return;
                    } else if btn == 6 {
                        st.filter.clear();
                        st.scroll = 0.0;
                        st.rebuild_rows();
                        let _ = InvalidateRect(Some(h), None, false);
                        return;
                    } else if btn == 3 || btn == 4 || btn == 5 {
                        action = btn;
                        return;
                    }
                    // Interactive scrollbar click / drag
                    let tr = st.scrollbar_track_rect();
                    if st.max_scroll() > 0.0 && x >= tr.left && x <= tr.right && y >= tr.top && y <= tr.bottom {
                        if let Some(th) = st.scrollbar_thumb_rect() {
                            if y < th.top || y > th.bottom {
                                let frac = ((y - tr.top) / (tr.bottom - tr.top).max(1.0)).clamp(0.0, 1.0);
                                st.scroll = frac * st.max_scroll();
                            }
                            st.drag_sb = Some((y, st.scroll));
                            let _ = SetCapture(h);
                            let _ = InvalidateRect(Some(h), None, false);
                            return;
                        }
                    }
                    if let Some(ri) = st.hit_test_row(x, y) {
                        let link = st.rows.get(ri).map_or(0, |r| r.action);
                        if link == 6 {
                            st.filter.clear();
                            st.scroll = 0.0;
                            st.rebuild_rows();
                            let _ = InvalidateRect(Some(h), None, false);
                        } else if link != 0 {
                            action = link;
                        } else if let Some(ai) = st.rows.get(ri).and_then(|r| r.app_idx) {
                            st.selected = Some(ai);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    } else if y < 84.0 {
                        drag = true;
                    }
                }
            });
            if drag {
                let _ = ReleaseCapture();
                let _ = SendMessageW(h, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
            } else if action >= 2 {
                dlg_trigger_action(action);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.drag_sb.take().is_some() {
                        let _ = ReleaseCapture();
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let clicked_app = ACTIVE_DLG.with(|c| {
                let mut b = c.borrow_mut();
                let st = b.as_mut()?;
                let ri = st.hit_test_row(px / st.scale, py / st.scale)?;
                let ai = st.rows.get(ri)?.app_idx?;
                st.selected = Some(ai);
                Some(())
            });
            if clicked_app.is_some() {
                dlg_trigger_action(4); // Just once
            }
            return LRESULT(0);
        }
        WM_CHAR => {
            dlg_filter(h, |f| crate::text_edit::typed("openwith", f, wp.0 as u16, FILTER_MAX));
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            if dlg_filter(h, |f| crate::text_edit::key("openwith", f, vk, FILTER_MAX)) {
                return LRESULT(0);
            }
            if vk == VK_ESCAPE.0 {
                ACTIVE_DLG.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if !st.filter.is_empty() {
                            st.filter.clear();
                            st.scroll = 0.0;
                            st.rebuild_rows();
                            let _ = InvalidateRect(Some(h), None, false);
                        } else {
                            st.done = true;
                        }
                    }
                });
                return LRESULT(0);
            } else if vk == VK_RETURN.0 {
                dlg_trigger_action(if ctrl { 3 } else { 4 });
                return LRESULT(0);
            } else if matches!(vk, x if x == VK_UP.0 || x == VK_DOWN.0 || x == VK_PRIOR.0 || x == VK_NEXT.0 || x == VK_HOME.0 || x == VK_END.0) {
                let delta = if vk == VK_UP.0 {
                    -1
                } else if vk == VK_DOWN.0 {
                    1
                } else if vk == VK_PRIOR.0 {
                    -6
                } else if vk == VK_NEXT.0 {
                    6
                } else if vk == VK_HOME.0 {
                    -1000
                } else {
                    1000
                };
                ACTIVE_DLG.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.move_sel(delta);
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.done = true;
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// Show the centered, DPI-aware Windows 11-style "Open with" dialog: app list with type-to-filter,
/// "Always" / "Just once", or "Close" / "Browse Microsoft Store" when there is nothing to pick.
pub fn show_dialog(owner: HWND, file_path: &Path, data_obj: Option<IDataObject>) {
    show_dialog_opts(owner, file_path, data_obj, false);
}

/// Same as `show_dialog`, with `force_empty = true` to preview/display the no-matching-app state.
pub fn show_dialog_opts(owner: HWND, file_path: &Path, data_obj: Option<IDataObject>, force_empty: bool) {
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(DLG_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_DBLCLKS,
        lpfnWndProc: Some(dlg_wnd_proc),
        hInstance: inst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    let _ = unsafe { RegisterClassExW(&wc) };

    let mon = unsafe {
        if !owner.0.is_null() && IsWindow(Some(owner)).as_bool() {
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST)
        } else {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
        }
    };
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let work = if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
        mi.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: unsafe { GetSystemMetrics(SM_CXSCREEN) },
            bottom: unsafe { GetSystemMetrics(SM_CYSCREEN) },
        }
    };

    // Size for the monitor the dialog opens on. The system DPI can be stale (scaling changed since
    // sign-in), which made the dialog open at 100% on a 150% screen.
    let dpi = unsafe {
        let (mut dx, mut dy) = (0u32, 0u32);
        if windows::Win32::UI::HiDpi::GetDpiForMonitor(mon, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok()
            && dx > 0
        {
            dx
        } else if !owner.0.is_null() {
            GetDpiForWindow(owner)
        } else {
            windows::Win32::UI::HiDpi::GetDpiForSystem()
        }
    }
    .max(96);
    let scale = dpi as f32 / 96.0;
    let w_dip = 460.0f32;
    let h_dip = 600.0f32;
    let ww = (work.right - work.left).max(320);
    let wh = (work.bottom - work.top).max(320);
    let pw = ((w_dip * scale).round() as i32).min(ww - 32);
    let ph = ((h_dip * scale).round() as i32).min(wh - 32);
    let w_dip = pw as f32 / scale;
    let h_dip = ph as f32 / scale;

    let (mut x, mut y) = (work.left + (ww - pw) / 2, work.top + (wh - ph) / 2);
    if !owner.0.is_null() && unsafe { IsWindowVisible(owner) }.as_bool() && !unsafe { IsIconic(owner) }.as_bool() {
        let mut orc = RECT::default();
        if unsafe { GetWindowRect(owner, &mut orc) }.is_ok() {
            x = orc.left + ((orc.right - orc.left) - pw) / 2;
            y = orc.top + ((orc.bottom - orc.top) - ph) / 2;
        }
    }
    x = x.clamp(work.left + 8, (work.right - pw - 8).max(work.left + 8));
    y = y.clamp(work.top + 8, (work.bottom - ph - 8).max(work.top + 8));

    let title_w = to_wide_z("Open with");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y,
            pw,
            ph,
            if owner.0.is_null() { None } else { Some(owner) },
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let pref = DWMWCP_ROUND;
    let border_col = COLORREF(if dark { 0x0046_4852 } else { 0x00D0_D4DC });
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border_col as *const _ as _, 4);
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }

    let has_file = file_path.is_file();
    let (file_name, ext_label) = file_labels(file_path);
    let (apps, icons, default_idx) =
        if force_empty || !has_file { (Vec::new(), Vec::new(), None) } else { load_apps(file_path, &ext_label, scale) };
    let file_icon = if has_file { load_file_hicon(file_path, icon_px(FILE_ICON_DIP, scale)) } else { None };

    let mut state = Box::new(DlgState {
        hwnd,
        owner,
        file_path: file_path.to_path_buf(),
        has_file,
        file_name,
        ext_label,
        file_icon,
        apps,
        default_idx,
        icons,
        data_obj,
        filter: String::new(),
        rows: Vec::new(),
        selected: None,
        hover_row: None,
        hover_btn: 0,
        hover_sb: false,
        drag_sb: None,
        scroll: 0.0,
        dark,
        accent: accent_color(),
        scale,
        w_dip,
        h_dip,
        done: false,
        tracking: false,
    });
    state.rebuild_rows();
    ACTIVE_DLG.with(|c| *c.borrow_mut() = Some(state));

    let disabled_owner = !owner.0.is_null() && unsafe { IsWindow(Some(owner)) }.as_bool();
    if disabled_owner {
        let _ = unsafe { EnableWindow(owner, false) };
    }
    // First frame is painted while cloaked, so the dialog appears fully drawn.
    crate::app_frame::show_first(hwnd);
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }

    let mut msg = MSG::default();
    loop {
        let done = ACTIVE_DLG.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map_or(true, |s| s.done));
        if done || !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            break;
        }
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            if r.0 == 0 {
                unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            }
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }

    // Hide first so closing feels instant, then hand activation back to the owner.
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
    if disabled_owner {
        let _ = unsafe { EnableWindow(owner, true) };
        let _ = unsafe { SetForegroundWindow(owner) };
    }
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        let _ = unsafe { DestroyWindow(hwnd) };
    }
    ACTIVE_DLG.with(|c| *c.borrow_mut() = None);
}

/// Friendly name of the current default app for `ext` (".mp3"), if one is set.
/// Honors our reliable per-user override (`HKCU\Software\AetherRS\FileAssoc\.ext`) first.
fn default_app_name(ext: &str) -> Option<String> {
    if ext.is_empty() {
        return None;
    }
    if let Some(val) = crate::reg::get_string(USER_ASSOC_KEY, &ext.to_ascii_lowercase()) {
        let mut parts = val.splitn(4, '|');
        let exe = parts.next().unwrap_or("").trim();
        let ui = parts.next().unwrap_or("").trim();
        let aumid = parts.next().unwrap_or("").trim();
        let cmd = parts.next().unwrap_or("").trim();
        if !exe.is_empty() && Path::new(exe).is_file() {
            if !ui.is_empty() {
                return Some(ui.to_string());
            }
            return Some(friendly_name_for_exe(Path::new(exe)));
        }
        if (!aumid.is_empty() || !cmd.is_empty()) && !ui.is_empty() {
            return Some(ui.to_string());
        }
    }
    if let Some(s) = assoc_query_str(ext, windows::Win32::UI::Shell::ASSOCSTR_FRIENDLYAPPNAME) {
        return Some(s);
    }
    if let Some(pid) = user_choice_progid(ext)
        .or_else(|| reg_read_value_str(HKEY_CURRENT_USER, &format!(r"Software\Classes\{ext}"), None))
        .or_else(|| reg_read_value_str(windows::Win32::System::Registry::HKEY_CLASSES_ROOT, ext, None))
    {
        if let Some(s) = assoc_query_str(&pid, windows::Win32::UI::Shell::ASSOCSTR_FRIENDLYAPPNAME) {
            return Some(s);
        }
        if let Some(cmd) = resolve_progid_command(&pid) {
            if let Some(exe) = extract_exe_from_command(&cmd) {
                return Some(friendly_name_for_exe(Path::new(&exe)));
            }
        }
    }
    None
}

// ============================================================================
// Per-user COM out-of-proc `Execute Unknown` (`OpenWith`) LocalServer32
// (`CLSID {e44e9428-bdbc-4987-a099-40dc8fd255e7}`)
//
// Invoked directly by Windows `ShellExecuteExW` when ANY terminal/shell (CMD,
// PowerShell, pwsh, Nushell, Git Bash) or external app (Chrome, VS Code, Discord,
// Python `os.startfile`, etc.) opens a file whose association falls through to
// OpenWith in `AetherRS only` mode (no `explorer.exe`). Receives the exact
// `IShellItemArray` file paths via COM, activates them immediately with our
// 6-source universal launcher (or shows our full picker if genuinely unknown),
// and exits cleanly with zero idle daemon overhead.
// ============================================================================

/// Windows `CLSID_ExecuteUnknown` (`OpenWith.exe` COM server).
const CLSID_EXECUTE_UNKNOWN: windows::core::GUID =
    windows::core::GUID::from_u128(0xe44e_9428_bdbc_4987_a099_40dc_8fd2_55e7);

#[derive(Default)]
struct ExecRequest {
    paths: Vec<PathBuf>,
    force_dialog: bool,
    triggered: bool,
}

static EXEC_REQ: std::sync::Mutex<ExecRequest> = std::sync::Mutex::new(ExecRequest {
    paths: Vec::new(),
    force_dialog: false,
    triggered: false,
});

#[windows::core::implement(
    windows::Win32::UI::Shell::IExecuteCommand,
    windows::Win32::UI::Shell::IObjectWithSelection,
    windows::Win32::UI::Shell::IInitializeCommand,
    windows::Win32::System::Ole::IObjectWithSite
)]
struct ExecUnknownCmd {
    paths: std::sync::Mutex<Vec<PathBuf>>,
    site: std::sync::Mutex<Option<windows::core::IUnknown>>,
    main_tid: u32,
}

impl ExecUnknownCmd {
    fn new(main_tid: u32) -> Self {
        Self {
            paths: std::sync::Mutex::new(Vec::new()),
            site: std::sync::Mutex::new(None),
            main_tid,
        }
    }
}

impl windows::Win32::System::Ole::IObjectWithSite_Impl for ExecUnknownCmd_Impl {
    fn SetSite(&self, punksite: windows::core::Ref<'_, windows::core::IUnknown>) -> windows::core::Result<()> {
        if let Ok(mut g) = self.site.lock() {
            *g = punksite.as_ref().cloned();
        }
        Ok(())
    }

    fn GetSite(&self, riid: *const windows::core::GUID, ppvsite: *mut *mut c_void) -> windows::core::Result<()> {
        if ppvsite.is_null() {
            return Err(windows::Win32::Foundation::E_POINTER.into());
        }
        unsafe { *ppvsite = std::ptr::null_mut() };
        let site = self.site.lock().ok().and_then(|g| g.clone());
        match site {
            Some(s) => unsafe { s.query(riid, ppvsite) }.ok(),
            None => Err(windows::Win32::Foundation::E_FAIL.into()),
        }
    }
}

impl windows::Win32::UI::Shell::IObjectWithSelection_Impl for ExecUnknownCmd_Impl {
    fn SetSelection(
        &self,
        psia: windows::core::Ref<'_, windows::Win32::UI::Shell::IShellItemArray>,
    ) -> windows::core::Result<()> {
        let Some(arr) = psia.as_ref() else {
            return Ok(());
        };
        let count = unsafe { arr.GetCount() }.unwrap_or(0).min(32);
        let mut collected = Vec::new();
        for i in 0..count {
            let Ok(item) = (unsafe { arr.GetItemAt(i) }) else {
                continue;
            };
            let p = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }
                .or_else(|_| unsafe { item.GetDisplayName(windows::Win32::UI::Shell::SIGDN_DESKTOPABSOLUTEPARSING) });
            if let Ok(pw) = p {
                let s = take_cotask_pwstr(pw);
                let norm = normalize_openwith_target(&s);
                if !norm.as_os_str().is_empty() {
                    collected.push(norm);
                }
            }
        }
        if !collected.is_empty() {
            if let Ok(mut g) = self.paths.lock() {
                *g = collected;
            }
        }
        Ok(())
    }

    fn GetSelection(
        &self,
        _riid: *const windows::core::GUID,
        ppv: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if !ppv.is_null() {
            unsafe { *ppv = std::ptr::null_mut() };
        }
        Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl windows::Win32::UI::Shell::IInitializeCommand_Impl for ExecUnknownCmd_Impl {
    fn Initialize(
        &self,
        _pszcommandname: &PCWSTR,
        _ppb: windows::core::Ref<'_, windows::Win32::System::Com::StructuredStorage::IPropertyBag>,
    ) -> windows::core::Result<()> {
        // Windows passes "openas" even on normal ShellExecuteEx("open") fallthrough when an extension
        // has multiple OpenWithProgids and no UCPD-signed UserChoice; never suppress the user's saved
        // AetherRS "Always" default here (explicit "Open with..." calls `show_dialog` directly).
        Ok(())
    }
}

impl windows::Win32::UI::Shell::IExecuteCommand_Impl for ExecUnknownCmd_Impl {
    fn SetKeyState(&self, _grfkeystate: u32) -> windows::core::Result<()> {
        Ok(())
    }

    fn SetParameters(&self, pszparameters: &PCWSTR) -> windows::core::Result<()> {
        if !pszparameters.is_null() {
            if let Ok(s) = unsafe { pszparameters.to_string() } {
                let norm = normalize_openwith_target(&s);
                if norm.is_file() {
                    if let Ok(mut g) = self.paths.lock() {
                        if g.is_empty() {
                            g.push(norm);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn SetPosition(&self, _pt: &POINT) -> windows::core::Result<()> {
        Ok(())
    }

    fn SetShowWindow(&self, _nshow: i32) -> windows::core::Result<()> {
        Ok(())
    }

    fn SetNoShowUI(&self, _fnoshowui: windows::core::BOOL) -> windows::core::Result<()> {
        Ok(())
    }

    fn SetDirectory(&self, _pszdirectory: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn Execute(&self) -> windows::core::Result<()> {
        let paths = self.paths.lock().map(|g| g.clone()).unwrap_or_default();
        if let Ok(mut req) = EXEC_REQ.lock() {
            req.paths = paths;
            req.force_dialog = false;
            req.triggered = true;
        }
        unsafe {
            let _ = PostThreadMessageW(self.main_tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        Ok(())
    }
}

#[windows::core::implement(windows::Win32::System::Com::IClassFactory)]
struct ExecUnknownFactory {
    main_tid: u32,
}

impl windows::Win32::System::Com::IClassFactory_Impl for ExecUnknownFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: windows::core::Ref<'_, windows::core::IUnknown>,
        riid: *const windows::core::GUID,
        ppvobject: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if ppvobject.is_null() {
            return Err(windows::Win32::Foundation::E_POINTER.into());
        }
        unsafe { *ppvobject = std::ptr::null_mut() };
        if punkouter.is_some() {
            return Err(windows::Win32::Foundation::CLASS_E_NOAGGREGATION.into());
        }
        let obj: windows::core::IUnknown = ExecUnknownCmd::new(self.main_tid).into();
        unsafe { obj.query(riid, ppvobject) }.ok()
    }

    fn LockServer(&self, _flock: windows::core::BOOL) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Entry point for `aetherfiles.exe --openwith-server` (launched on-demand by Windows COM when
/// any terminal, shell, or external app triggers `CLSID_ExecuteUnknown` in `AetherRS only` mode).
pub fn run_execute_unknown_server() -> i32 {
    use windows::Win32::System::Com::{
        CoRegisterClassObject, CoRevokeClassObject, REGCLS_SINGLEUSE,
    };
    use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use windows::Win32::System::Threading::GetCurrentThreadId;

    let _ = unsafe { OleInitialize(None) };
    let main_tid = unsafe { GetCurrentThreadId() };
    let factory: windows::core::IUnknown = ExecUnknownFactory { main_tid }.into();
    let cookie = unsafe {
        CoRegisterClassObject(
            &CLSID_EXECUTE_UNKNOWN,
            &factory,
            CLSCTX_LOCAL_SERVER,
            REGCLS_SINGLEUSE,
        )
    };
    let Ok(cookie) = cookie else {
        unsafe { OleUninitialize() };
        return 1;
    };

    // Safety timer: exit cleanly if COM drops the call without invoking Execute() within 8 seconds.
    let timer_id = unsafe { SetTimer(None, 0, 8000, None) };
    let mut msg = MSG::default();
    loop {
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        if msg.message == WM_TIMER && msg.hwnd.0.is_null() && msg.wParam.0 == timer_id {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    if timer_id != 0 {
        let _ = unsafe { KillTimer(None, timer_id) };
    }
    let _ = unsafe { CoRevokeClassObject(cookie) };

    let (paths, force_dialog, triggered) = EXEC_REQ
        .lock()
        .map(|mut r| {
            let out = (std::mem::take(&mut r.paths), r.force_dialog, r.triggered);
            r.triggered = false;
            out
        })
        .unwrap_or_default();

    if triggered {
        let ext_tag = paths
            .first()
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .unwrap_or_else(|| "<none>".to_string());
        crate::log::log(&format!(
            "openwith-server: COM Execute count={} ext={}",
            paths.len(),
            ext_tag
        ));
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        if paths.is_empty() {
            show_dialog_opts(HWND::default(), Path::new(""), None, true);
        } else {
            for p in &paths {
                if force_dialog && !open_with_user_default(HWND::default(), p) {
                    let pdo = p.is_file().then(|| data_object_for_path(p)).flatten();
                    show_dialog(HWND::default(), p, pdo);
                } else if p.is_file() {
                    let _ = activate_file(HWND::default(), p);
                } else if p.is_dir() {
                    let exe = crate::log::exe_dir().join("aetherfiles.exe");
                    if exe.is_file() {
                        let _ = std::process::Command::new(exe).arg(p).spawn();
                    }
                } else {
                    let pdo = data_object_for_path(p);
                    show_dialog(HWND::default(), p, pdo);
                }
            }
        }
    }

    unsafe { OleUninitialize() };
    0
}
