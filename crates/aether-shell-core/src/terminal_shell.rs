//! Comprehensive Windows terminal & shell discovery, custom terminal registration,
//! and unified launcher shared across Settings, File Explorer, Desktop, Start, and Win+X.

use std::path::{Path, PathBuf};

use aether_core::proc::{start_as_admin, AdminStart, AdminTarget};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HWND};
use windows::Win32::Storage::FileSystem::SearchPathW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::wide::{pcw, to_wide_z};

#[derive(Clone, Debug)]
pub struct TerminalEntry {
    pub id: String,
    pub label: String,
    pub exe: String,
    /// Optional startup arguments template; `{dir}` is replaced with the working directory when present.
    pub args: String,
    pub is_conpty: bool,
    pub is_custom: bool,
}

/// Find an executable through the Windows search path.
pub fn find_program(exe: &str) -> Option<String> {
    let name: Vec<u16> = exe.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buffer = [0u16; 512];
    let len = unsafe {
        SearchPathW(PCWSTR::null(), PCWSTR(name.as_ptr()), PCWSTR::null(), Some(&mut buffer), None)
    } as usize;
    (len > 0 && len < buffer.len()).then(|| String::from_utf16_lossy(&buffer[..len]))
}

/// Look up an executable in Registry `App Paths` (HKCU then HKLM).
fn app_path_registry(exe: &str) -> Option<String> {
    let sub = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}");
    for root in [
        windows::Win32::System::Registry::HKEY_CURRENT_USER,
        windows::Win32::System::Registry::HKEY_LOCAL_MACHINE,
    ] {
        if let Some(p) = read_reg_default(root, &sub) {
            let clean = p.trim().trim_matches('"').to_string();
            if !clean.is_empty() && Path::new(&clean).is_file() {
                return Some(clean);
            }
        }
    }
    None
}

fn read_reg_default(root: windows::Win32::System::Registry::HKEY, sub: &str) -> Option<String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ};
    let sub_w = to_wide_z(sub);
    let mut buf = [0u16; 1024];
    let mut cb = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            root,
            pcw(&sub_w),
            PCWSTR::null(),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
            Some(&mut cb),
        )
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let n = (cb as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Find an executable across PATH, App Paths, WindowsApps, Scoop, Cargo, Chocolatey, and custom extra paths.
fn find_in_locations(exe: &str, extras: &[PathBuf]) -> Option<String> {
    if let Some(p) = find_program(exe) {
        return Some(p);
    }
    if let Some(p) = app_path_registry(exe) {
        return Some(p);
    }
    for c in extras {
        if c.is_file() {
            return Some(c.to_string_lossy().into_owned());
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let base = PathBuf::from(&local);
        for cand in [
            base.join("Microsoft").join("WindowsApps").join(exe),
            base.join("Microsoft").join("WinGet").join("Links").join(exe),
        ] {
            if cand.is_file() {
                return Some(cand.to_string_lossy().into_owned());
            }
        }
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let base = PathBuf::from(&profile);
        for cand in [
            base.join("scoop").join("shims").join(exe),
            base.join(".cargo").join("bin").join(exe),
        ] {
            if cand.is_file() {
                return Some(cand.to_string_lossy().into_owned());
            }
        }
    }
    let choco = PathBuf::from(r"C:\ProgramData\chocolatey\bin").join(exe);
    if choco.is_file() {
        return Some(choco.to_string_lossy().into_owned());
    }
    None
}

/// Resolve an installed Nushell executable across PATH, WinGet, Scoop, Cargo, Chocolatey, and Program Files.
pub fn nushell_path() -> Option<String> {
    let mut extras: Vec<PathBuf> = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let base = PathBuf::from(&local);
        extras.push(base.join("Programs").join("nu").join("bin").join("nu.exe"));
        let pkgs = base.join("Microsoft").join("WinGet").join("Packages");
        if let Ok(rd) = std::fs::read_dir(&pkgs) {
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
                if name.contains("nushell") {
                    extras.push(ent.path().join("nu.exe"));
                    extras.push(ent.path().join("bin").join("nu.exe"));
                }
            }
        }
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        extras.push(PathBuf::from(profile).join("scoop").join("apps").join("nu").join("current").join("nu.exe"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let base = PathBuf::from(&pf);
        extras.push(base.join("nu").join("bin").join("nu.exe"));
        extras.push(base.join("Nushell").join("bin").join("nu.exe"));
    }
    find_in_locations("nu.exe", &extras)
}

/// Resolve PowerShell 7 (`pwsh.exe`) across PATH, Program Files, WindowsApps, and WinGet/Scoop.
pub fn pwsh_path() -> Option<String> {
    let mut extras = Vec::new();
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let base = PathBuf::from(&pf).join("PowerShell");
        extras.push(base.join("7").join("pwsh.exe"));
        extras.push(base.join("7-preview").join("pwsh.exe"));
    }
    find_in_locations("pwsh.exe", &extras)
}

/// Resolve Git Bash (`bash.exe`) for ConPTY or external terminal launches.
pub fn git_bash_path() -> Option<String> {
    let mut extras = Vec::new();
    for env_k in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(pf) = std::env::var_os(env_k) {
            extras.push(PathBuf::from(&pf).join("Git").join("bin").join("bash.exe"));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        extras.push(PathBuf::from(&local).join("Programs").join("Git").join("bin").join("bash.exe"));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        extras.push(PathBuf::from(&profile).join("scoop").join("apps").join("git").join("current").join("bin").join("bash.exe"));
    }
    for c in extras {
        if c.is_file() {
            return Some(c.to_string_lossy().into_owned());
        }
    }
    None
}

/// Resolve Windows Subsystem for Linux (`wsl.exe`) when actually installed.
pub fn wsl_path() -> Option<String> {
    find_program("wsl.exe")
}

/// Resolve Windows Terminal (`wt.exe`).
pub fn wt_path() -> Option<String> {
    find_in_locations("wt.exe", &[])
}

fn wezterm_path() -> Option<String> {
    let mut extras = Vec::new();
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        extras.push(PathBuf::from(&pf).join("WezTerm").join("wezterm-gui.exe"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        extras.push(PathBuf::from(&local).join("Programs").join("WezTerm").join("wezterm-gui.exe"));
    }
    find_in_locations("wezterm-gui.exe", &extras).or_else(|| find_in_locations("wezterm.exe", &[]))
}

fn alacritty_path() -> Option<String> {
    let mut extras = Vec::new();
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        extras.push(PathBuf::from(&pf).join("Alacritty").join("alacritty.exe"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        extras.push(PathBuf::from(&local).join("Programs").join("Alacritty").join("alacritty.exe"));
    }
    find_in_locations("alacritty.exe", &extras)
}

fn tabby_path() -> Option<String> {
    let mut extras = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        extras.push(PathBuf::from(&local).join("Programs").join("Tabby").join("Tabby.exe"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        extras.push(PathBuf::from(&pf).join("Tabby").join("Tabby.exe"));
    }
    find_in_locations("Tabby.exe", &extras)
}

fn hyper_path() -> Option<String> {
    let mut extras = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        extras.push(PathBuf::from(&local).join("Programs").join("Hyper").join("Hyper.exe"));
    }
    find_in_locations("Hyper.exe", &extras)
}

fn conemu_path() -> Option<String> {
    let mut extras = Vec::new();
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        extras.push(PathBuf::from(&pf).join("ConEmu").join("ConEmu64.exe"));
        extras.push(PathBuf::from(&pf).join("Cmder").join("Cmder.exe"));
    }
    find_in_locations("ConEmu64.exe", &extras).or_else(|| find_in_locations("Cmder.exe", &[]))
}

/// Extract non-hidden profile names from Windows Terminal's `settings.json` (zero-dependency parser).
pub fn windows_terminal_profiles() -> Vec<String> {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else { return Vec::new() };
    let pkgs = PathBuf::from(&local).join("Packages");
    let mut settings_file = None;
    for dir_name in [
        "Microsoft.WindowsTerminal_8wekyb3d8bbwe",
        "Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe",
    ] {
        let cand = pkgs.join(dir_name).join("LocalState").join("settings.json");
        if cand.is_file() {
            settings_file = Some(cand);
            break;
        }
    }
    let Some(path) = settings_file else { return Vec::new() };
    let Ok(raw) = std::fs::read_to_string(path) else { return Vec::new() };
    // Locate `"profiles"` -> `"list"` array and scan each object `{ ... }` for `"name": "..."` unless `"hidden": true`.
    let Some(prof_idx) = raw.find("\"profiles\"") else { return Vec::new() };
    let after_prof = &raw[prof_idx..];
    let Some(list_idx) = after_prof.find("\"list\"") else { return Vec::new() };
    let after_list = &after_prof[list_idx..];
    let Some(arr_start) = after_list.find('[') else { return Vec::new() };
    let bytes = &after_list.as_bytes()[arr_start..];

    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut obj_start: Option<usize> = None;
    let mut in_str = false;
    let mut esc = false;
    for (i, &b) in bytes.iter().enumerate() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'[' if depth == 0 => depth = 1,
            b']' if depth == 1 => break,
            b'{' => {
                if depth == 1 {
                    obj_start = Some(i);
                }
                depth += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 1 {
                    if let Some(s) = obj_start.take() {
                        let chunk = &after_list[arr_start + s..=arr_start + i];
                        let hidden = chunk.contains("\"hidden\"") && chunk.contains("true");
                        if !hidden {
                            if let Some(name) = extract_json_str(chunk, "name") {
                                if !name.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(&name)) {
                                    out.push(name);
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn extract_json_str(obj: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let pos = obj.find(&pat)?;
    let rest = obj[pos + pat.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut esc = false;
    for ch in rest.chars() {
        if esc {
            out.push(ch);
            esc = false;
        } else if ch == '\\' {
            esc = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

// ----------------------------------------------------------------------------
// Custom user-registered terminals (`%LOCALAPPDATA%\AetherRS\terminals.ini`)
// ----------------------------------------------------------------------------

fn custom_ini_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("AetherRS").join("terminals.ini"))
        .unwrap_or_else(|| crate::log::exe_dir().join("terminals.ini"))
}

pub fn load_custom_terminals() -> Vec<TerminalEntry> {
    let Ok(raw) = std::fs::read_to_string(custom_ini_path()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in raw.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with(';') {
            continue;
        }
        // Format: name|exe_path|args_template
        let mut parts = l.splitn(3, '|');
        let name = parts.next().unwrap_or("").trim();
        let exe = parts.next().unwrap_or("").trim();
        let args = parts.next().unwrap_or("").trim();
        if !name.is_empty() && !exe.is_empty() && Path::new(exe).is_file() {
            out.push(TerminalEntry {
                id: format!("custom:{name}"),
                label: name.to_string(),
                exe: exe.to_string(),
                args: args.to_string(),
                is_conpty: false,
                is_custom: true,
            });
        }
    }
    out
}

fn save_custom_terminals(list: &[TerminalEntry]) -> std::io::Result<()> {
    let p = custom_ini_path();
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut out = String::from("# AetherRS Custom Terminals (name|exe_path|args_with_{dir})\r\n");
    for t in list {
        out.push_str(&format!("{}|{}|{}\r\n", t.label, t.exe, t.args));
    }
    let tmp = p.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, out)?;
    if std::fs::rename(&tmp, &p).is_err() {
        let _ = std::fs::remove_file(&tmp);
        std::fs::write(&p, "")?;
    }
    Ok(())
}

/// Validate and register a custom terminal executable for the current user.
pub fn add_custom_terminal(name: &str, exe_path: &str, args: &str) -> Result<String, String> {
    let clean_name = name.trim().replace(['|', '\r', '\n'], "");
    let clean_exe = exe_path.trim().trim_matches('"').to_string();
    let clean_args = args.trim().replace(['|', '\r', '\n'], "");
    if clean_name.is_empty() {
        return Err("Enter a display name for the terminal.".into());
    }
    let p = Path::new(&clean_exe);
    if !p.is_file() {
        return Err("The selected executable file does not exist.".into());
    }
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if !matches!(ext.as_str(), "exe" | "cmd" | "bat" | "com") {
        return Err("Choose a valid Windows program (.exe, .cmd, or .bat).".into());
    }
    let mut list = load_custom_terminals();
    list.retain(|t| !t.label.eq_ignore_ascii_case(&clean_name));
    list.push(TerminalEntry {
        id: format!("custom:{clean_name}"),
        label: clean_name.clone(),
        exe: clean_exe,
        args: clean_args,
        is_conpty: false,
        is_custom: true,
    });
    save_custom_terminals(&list).map_err(|e| format!("Could not save custom terminal: {e}"))?;
    Ok(format!("custom:{clean_name}"))
}

/// Remove a custom terminal by name. Returns true if one was removed.
pub fn remove_custom_terminal(name: &str) -> bool {
    let mut list = load_custom_terminals();
    let before = list.len();
    list.retain(|t| !t.label.eq_ignore_ascii_case(name) && !t.id.eq_ignore_ascii_case(name));
    if list.len() != before {
        let _ = save_custom_terminals(&list);
        true
    } else {
        false
    }
}

/// Detect every installed terminal emulator, Windows Terminal profile, CLI shell, and custom terminal.
pub fn detect_all() -> Vec<TerminalEntry> {
    let mut out = Vec::new();
    if let Some(wt) = wt_path() {
        out.push(TerminalEntry {
            id: "wt".into(),
            label: "Windows Terminal".into(),
            exe: wt.clone(),
            args: "-d \"{dir}\"".into(),
            is_conpty: false,
            is_custom: false,
        });
        for prof in windows_terminal_profiles().into_iter().take(12) {
            out.push(TerminalEntry {
                id: format!("wt:{prof}"),
                label: format!("Windows Terminal \u{2014} {prof}"),
                exe: wt.clone(),
                args: format!("-p \"{}\" -d \"{{dir}}\"", prof.replace('"', "")),
                is_conpty: false,
                is_custom: false,
            });
        }
    }
    if let Some(p) = wezterm_path() {
        out.push(TerminalEntry { id: "wezterm".into(), label: "WezTerm".into(), exe: p, args: "start --cwd \"{dir}\"".into(), is_conpty: false, is_custom: false });
    }
    if let Some(p) = alacritty_path() {
        out.push(TerminalEntry { id: "alacritty".into(), label: "Alacritty".into(), exe: p, args: "--working-directory \"{dir}\"".into(), is_conpty: false, is_custom: false });
    }
    if let Some(p) = find_in_locations("kitty.exe", &[]) {
        out.push(TerminalEntry { id: "kitty".into(), label: "Kitty".into(), exe: p, args: "--directory \"{dir}\"".into(), is_conpty: false, is_custom: false });
    }
    if let Some(p) = tabby_path() {
        out.push(TerminalEntry { id: "tabby".into(), label: "Tabby".into(), exe: p, args: "open \"{dir}\"".into(), is_conpty: false, is_custom: false });
    }
    if let Some(p) = hyper_path() {
        out.push(TerminalEntry { id: "hyper".into(), label: "Hyper".into(), exe: p, args: "\"{dir}\"".into(), is_conpty: false, is_custom: false });
    }
    if let Some(p) = conemu_path() {
        out.push(TerminalEntry { id: "conemu".into(), label: "ConEmu / Cmder".into(), exe: p, args: "-Dir \"{dir}\"".into(), is_conpty: false, is_custom: false });
    }
    if let Some(p) = pwsh_path() {
        out.push(TerminalEntry { id: "pwsh".into(), label: "PowerShell 7".into(), exe: p, args: "-NoLogo -WorkingDirectory \"{dir}\"".into(), is_conpty: true, is_custom: false });
    }
    if let Some(p) = find_program("powershell.exe") {
        out.push(TerminalEntry { id: "powershell".into(), label: "Windows PowerShell".into(), exe: p, args: "-NoLogo".into(), is_conpty: true, is_custom: false });
    }
    if let Some(p) = find_program("cmd.exe") {
        out.push(TerminalEntry { id: "cmd".into(), label: "Command Prompt".into(), exe: p, args: "".into(), is_conpty: true, is_custom: false });
    }
    if let Some(p) = nushell_path() {
        out.push(TerminalEntry { id: "nu".into(), label: "Nushell".into(), exe: p, args: "".into(), is_conpty: true, is_custom: false });
    }
    if let Some(p) = git_bash_path() {
        out.push(TerminalEntry { id: "gitbash".into(), label: "Git Bash".into(), exe: p, args: "--login -i".into(), is_conpty: true, is_custom: false });
    }
    if let Some(p) = wsl_path() {
        out.push(TerminalEntry { id: "wsl".into(), label: "WSL".into(), exe: p, args: "--cd \"{dir}\"".into(), is_conpty: true, is_custom: false });
    }
    out.extend(load_custom_terminals());
    out
}

/// Configured default external terminal ID (`[files] ext_terminal`), empty = Automatic.
pub fn selected_external_id() -> String {
    aether_core::ini::IniStore::new()
        .get("files", "ext_terminal")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Human-readable label of the active default terminal for Settings.
pub fn selected_external_label() -> String {
    let pref = selected_external_id();
    let all = detect_all();
    if pref.is_empty() {
        let best = all.first().map(|t| t.label.as_str()).unwrap_or("PowerShell");
        return format!("Automatic ({best})");
    }
    if let Some(found) = all.iter().find(|t| t.id.eq_ignore_ascii_case(&pref)) {
        return found.label.clone();
    }
    format!("Automatic (previous terminal not found)")
}

/// Open the user's configured default terminal in `cwd` (or user profile if empty).
/// Falls back automatically if a previously selected terminal was uninstalled or moved.
pub fn open_external(owner: Option<HWND>, cwd: &str) -> bool {
    launch_first(cwd, |exe, args, dir| {
        let (exe, args_w, dir_w) = (to_wide_z(exe), to_wide_z(args), to_wide_z(dir));
        let args_p = if args.is_empty() { PCWSTR::null() } else { pcw(&args_w) };
        let dir_p = if dir.is_empty() { PCWSTR::null() } else { pcw(&dir_w) };
        // SAFETY: the text lives until the call returns.
        let r = unsafe { ShellExecuteW(owner, w!("open"), pcw(&exe), args_p, dir_p, SW_SHOWNORMAL) };
        (r.0 as isize > 32).then_some(())
    })
    .is_some()
}

/// The same terminal as administrator, in the user's folder. A declined question ends it: the next terminal would
/// only ask again. See `start_as_admin` for the thread and `owner`.
pub fn open_external_as_admin(owner: HWND) -> AdminStart {
    let mut last = AdminStart::Failed(ERROR_FILE_NOT_FOUND.0);
    let done = launch_first("", |file, args, dir| {
        last = start_as_admin(owner, AdminTarget::File { file, args, dir });
        (!matches!(last, AdminStart::Failed(_))).then_some(last)
    });
    done.unwrap_or(last)
}

/// Offers `launch` (program, arguments, folder) one terminal after the other, the chosen one first, until it gives
/// an answer.
fn launch_first<R>(cwd: &str, mut launch: impl FnMut(&str, &str, &str) -> Option<R>) -> Option<R> {
    let dir = if !cwd.is_empty() && Path::new(cwd).is_dir() {
        cwd.to_string()
    } else {
        std::env::var("USERPROFILE").unwrap_or_else(|_| ".".to_string())
    };
    let pref = selected_external_id();
    let all = detect_all();
    // Order: exact preferred terminal first, then safe fallback chain.
    let mut order: Vec<&TerminalEntry> = Vec::new();
    if !pref.is_empty() {
        if let Some(e) = all.iter().find(|t| t.id.eq_ignore_ascii_case(&pref)) {
            order.push(e);
        }
    }
    for fallback in ["wt", "wezterm", "pwsh", "powershell", "cmd"] {
        if let Some(e) = all.iter().find(|t| t.id == fallback) {
            if !order.iter().any(|x| x.id == e.id) {
                order.push(e);
            }
        }
    }
    for e in &all {
        if !order.iter().any(|x| x.id == e.id) {
            order.push(e);
        }
    }

    for entry in order {
        if !Path::new(&entry.exe).is_file() && find_program(&entry.exe).is_none() {
            continue;
        }
        let args = if entry.id == "powershell" && !dir.is_empty() {
            format!("-NoLogo -NoExit -Command \"Set-Location -LiteralPath '{}'\"", dir.replace('\'', "''"))
        } else if entry.id == "cmd" && !dir.is_empty() {
            format!("/k cd /d \"{}\"", dir)
        } else if entry.args.contains("{dir}") {
            // "C:\" would take the closing quotation mark with it: the backslash before it has to be written twice.
            let last = if dir.ends_with('\\') { "\\" } else { "" };
            entry.args.replace("{dir}", &format!("{dir}{last}"))
        } else {
            entry.args.clone()
        };
        let done = launch(&entry.exe, &args, &dir);
        if done.is_some() {
            return done;
        }
    }
    None
}

/// Resolve the built-in F4 ConPTY shell command for `[files] terminal`.
pub fn resolve_conpty_shell(pref: &str) -> String {
    let default_win = || -> String {
        if let Some(p) = pwsh_path() {
            return format!("\"{p}\" -NoLogo");
        }
        if find_program("powershell.exe").is_some() {
            return "powershell.exe -NoLogo".to_string();
        }
        find_program("cmd.exe").unwrap_or_else(|| "cmd.exe".to_string())
    };
    let v = pref.trim();
    if v.is_empty() {
        return default_win();
    }
    if v.eq_ignore_ascii_case("nu") || v.eq_ignore_ascii_case("nu.exe") {
        return nushell_path().map(|p| format!("\"{p}\"")).unwrap_or_else(default_win);
    }
    if v.eq_ignore_ascii_case("pwsh") || v.eq_ignore_ascii_case("pwsh.exe") {
        return pwsh_path().map(|p| format!("\"{p}\" -NoLogo")).unwrap_or_else(default_win);
    }
    if v.eq_ignore_ascii_case("powershell") || v.eq_ignore_ascii_case("powershell.exe") {
        return if find_program("powershell.exe").is_some() {
            "powershell.exe -NoLogo".to_string()
        } else {
            find_program("cmd.exe").unwrap_or_else(|| "cmd.exe".to_string())
        };
    }
    if v.eq_ignore_ascii_case("cmd") || v.eq_ignore_ascii_case("cmd.exe") {
        return find_program("cmd.exe").unwrap_or_else(|| "cmd.exe".to_string());
    }
    if v.eq_ignore_ascii_case("gitbash") || v.eq_ignore_ascii_case("bash") {
        return git_bash_path().map(|p| format!("\"{p}\" --login -i")).unwrap_or_else(default_win);
    }
    if v.eq_ignore_ascii_case("wsl") || v.eq_ignore_ascii_case("wsl.exe") {
        return wsl_path().map(|p| format!("\"{p}\"")).unwrap_or_else(default_win);
    }
    if let Some(name) = v.strip_prefix("custom:") {
        if let Some(e) = load_custom_terminals().into_iter().find(|t| t.label.eq_ignore_ascii_case(name)) {
            return if e.args.is_empty() { format!("\"{}\"", e.exe) } else { format!("\"{}\" {}", e.exe, e.args) };
        }
        return default_win();
    }
    // Raw path/command: verify executable still exists before returning it.
    let first = v.trim_start_matches('"').split(['"', ' ']).next().unwrap_or("");
    if !first.is_empty() && (Path::new(first).is_file() || find_program(first).is_some()) {
        v.to_string()
    } else {
        default_win()
    }
}
