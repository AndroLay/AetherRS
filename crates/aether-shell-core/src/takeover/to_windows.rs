//! "Switch to Windows" and the way back. One place for the question, the request and the shortcut; `aetherboot` does
//! the switching. The question is shown by `aethersettings.exe`, so it also works when the taskbar does not answer.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

use windows::core::{w, Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
use windows::Win32::UI::Controls::{
    TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDCBF_CANCEL_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_USE_COMMAND_LINKS,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT,
};

use crate::lang::tr;
use crate::log::{exe_dir, log};
use crate::reg::{self, OUR_KEY};

/// Set by a program that wants Windows back; `aetherboot` waits for it.
pub const EVENT: PCWSTR = w!("Local\\AetherRSToWindows");
/// `[shell]`: programs that always open with the Windows desktop, separated by `|`.
const ALWAYS: &str = "windowsapps";
/// `[shell]`: 0 = do not ask what did not work.
const ASK_WHY: &str = "askwhywindows";
/// The Run entry from before "From now on", so that coming back restores it.
const STARTUP_BEFORE: &str = "StartupBefore";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VAL: &str = "AetherRS";
/// Where the "Back to AetherRS" shortcuts are, separated by `|`.
const LINKS: &str = "BackLinks";
/// Start of a target that is a folder for File Explorer of Windows.
pub const FOLDER: &str = "explorer:";
const NO_WINDOW: u32 = 0x0800_0000;

fn run(exe: &str, args: &[String]) -> bool {
    let p = exe_dir().join(exe);
    p.is_file() && std::process::Command::new(p).args(args).creation_flags(NO_WINDOW).spawn().is_ok()
}

/// AetherRS is the desktop, so there is something to switch: `aetherboot` only waits for the event while AetherRS leads.
pub fn possible() -> bool {
    // SAFETY: the handle is closed again.
    unsafe { OpenEventW(EVENT_MODIFY_STATE, false, EVENT).map(|e| CloseHandle(e)) }.is_ok()
}

/// Tell `aetherboot` to bring Windows back. false = it does not wait for that.
pub fn signal() -> bool {
    // SAFETY: as above.
    unsafe {
        let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, EVENT) else { return false };
        let ok = SetEvent(e).is_ok();
        let _ = CloseHandle(e);
        ok
    }
}

/// Show the question "Switch to Windows".
pub fn ask() {
    aether_core::background::aside("to-windows", || {
        run("aethersettings.exe", &["--to-windows".into()]);
    });
}

/// A program did not work here (`code` = how it ended, 0 = unknown): offer to open it with the Windows desktop.
pub fn offer(target: &str, name: &str, code: u32) {
    let args = [format!("--windows-for={target}"), format!("--name={name}"), format!("--code={code}")];
    aether_core::background::aside("to-windows", move || {
        run("aethersettings.exe", &args);
    });
}

/// Can the Windows desktop help a program that ended like this? Missing or damaged parts stay missing there.
pub fn may_help(code: u32) -> bool {
    code == 0xE043_4352
        || (code >= 0xC000_0000
            && !matches!(code, 0xC000_0135 | 0xC06D_007E | 0xC000_0139 | 0xC06D_007F | 0xC000_007B | 0xC000_0142 | 0xC000_001D | 0xC000_0022 | 0xC000_0017 | 0xC000_012D))
}

// ---------------------------------------------------------------- programs that always open there

pub fn always_list() -> Vec<String> {
    let v = aether_core::ini::IniStore::new().get("shell", ALWAYS).unwrap_or_default();
    v.split('|').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

pub fn always(target: &str) -> bool {
    always_list().iter().any(|t| t.eq_ignore_ascii_case(target.trim().trim_matches('"')))
}

pub fn set_always(target: &str, on: bool) -> bool {
    let target = target.trim().trim_matches('"');
    let mut v = always_list();
    v.retain(|t| !t.eq_ignore_ascii_case(target));
    if on && !target.is_empty() && !target.contains(['|', '\r', '\n']) {
        v.push(target.to_string());
    }
    aether_core::ini::IniStore::new().set("shell", ALWAYS, &v.join("|")).is_ok()
}

/// How a target of the list is shown.
pub fn always_name(target: &str) -> String {
    let last = target.rsplit(['\\', '/']).next().unwrap_or(target);
    let last = last.split('!').next().unwrap_or(last);
    let last = last.split('_').next().unwrap_or(last);
    last.trim_end_matches(".exe").trim_end_matches(".lnk").to_string()
}

// ---------------------------------------------------------------- start with Windows

/// AetherRS no longer starts at sign-in; `came_back` undoes it.
pub fn startup_off() {
    if let Some(v) = reg::get_string(RUN_KEY, RUN_VAL).filter(|v| !v.trim().is_empty()) {
        reg::set_string(OUR_KEY, STARTUP_BEFORE, &v);
    }
    crate::takeover::logon_task::remove();
    let _ = reg::delete_value(RUN_KEY, RUN_VAL);
}

/// AetherRS is the desktop again. `by_hand`: the user asked for it, so it may start at sign-in again if it did before.
pub fn came_back(by_hand: bool) {
    remove_shortcuts();
    let Some(v) = reg::get_string(OUR_KEY, STARTUP_BEFORE).filter(|_| by_hand) else { return };
    let _ = reg::delete_value(OUR_KEY, STARTUP_BEFORE);
    if reg::get_string(RUN_KEY, RUN_VAL).is_none() && reg::set_string(RUN_KEY, RUN_VAL, &v) {
        if let Err(e) = crate::takeover::logon_task::create(&exe_dir()) {
            log(&format!("sign-in task: {e}; AetherRS starts with the other startup programs"));
        }
    }
}

// ---------------------------------------------------------------- the way back

/// "Back to AetherRS" on the desktop and in the Start menu.
pub fn leave_shortcuts() {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    // SAFETY: COM is balanced on this thread. It fails harmlessly when the thread has it in another way already.
    unsafe {
        let own = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        make_shortcuts();
        if own {
            CoUninitialize();
        }
    }
}

fn make_shortcuts() {
    remove_shortcuts();
    let boot = exe_dir().join("aetherboot.exe");
    if !boot.is_file() {
        return;
    }
    let file = format!("{}.lnk", tr("Back to AetherRS").replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], ""));
    let mut made = Vec::new();
    for id in [&FOLDERID_Desktop, &FOLDERID_Programs] {
        // SAFETY: the text belongs to us after the call and is freed once.
        let dir = unsafe {
            let Ok(p) = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) else { continue };
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        };
        let lnk = Path::new(&dir).join(&file);
        match shortcut(&lnk, &boot) {
            Ok(()) => made.push(lnk.to_string_lossy().into_owned()),
            Err(e) => log(&format!("Back to AetherRS: the shortcut could not be made: {e}")),
        }
    }
    reg::set_string(OUR_KEY, LINKS, &made.join("|"));
}

fn shortcut(lnk: &Path, boot: &Path) -> windows::core::Result<()> {
    // SAFETY: every text lives until its call returns; COM is ready on this thread.
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        sl.SetPath(&HSTRING::from(boot))?;
        sl.SetArguments(w!("--switch"))?;
        sl.SetWorkingDirectory(&HSTRING::from(boot.parent().unwrap_or(boot)))?;
        sl.SetIconLocation(&HSTRING::from(boot), 0)?;
        sl.SetDescription(&HSTRING::from(tr("Your open programs stay open").as_ref()))?;
        sl.cast::<IPersistFile>()?.Save(&HSTRING::from(lnk), true)
    }
}

pub fn remove_shortcuts() {
    let Some(v) = reg::get_string(OUR_KEY, LINKS) else { return };
    for p in v.split('|').map(PathBuf::from) {
        // Only what `leave_shortcuts` can have written.
        if p.is_absolute() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
            let _ = std::fs::remove_file(p);
        }
    }
    let _ = reg::delete_value(OUR_KEY, LINKS);
}

/// After a switch: ask once what did not work, unless the user does not want to be asked.
pub fn ask_why() {
    if aether_core::ini::IniStore::new().get("shell", ASK_WHY).is_none_or(|v| v.trim() != "0") {
        run("aethersettings.exe", &["--why-windows".into()]);
    }
}

// ---------------------------------------------------------------- the questions (aethersettings.exe)

/// Handles the command lines above. false = none of them.
pub fn command() -> bool {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let val = |k: &str| args.iter().find_map(|a| a.strip_prefix(k)).unwrap_or_default().to_string();
    if args.iter().any(|a| a == "--to-windows") {
        switch_dialog();
    } else if args.iter().any(|a| a == "--why-windows") {
        why_dialog();
    } else if args.iter().any(|a| a.starts_with("--windows-for=")) {
        app_dialog(&val("--windows-for="), &val("--name="), val("--code=").parse().unwrap_or(0));
    } else {
        return false;
    }
    true
}

/// (id of the button, check box). Nothing chosen = 0.
pub fn dialog(main: &str, text: &str, buttons: &[(i32, String)], check: Option<&str>) -> (i32, bool) {
    let (main, text) = (HSTRING::from(main), HSTRING::from(text));
    let check = check.map(HSTRING::from);
    let texts: Vec<HSTRING> = buttons.iter().map(|b| HSTRING::from(b.1.as_str())).collect();
    let list: Vec<TASKDIALOG_BUTTON> =
        buttons.iter().zip(&texts).map(|(b, t)| TASKDIALOG_BUTTON { nButtonID: b.0, pszButtonText: PCWSTR(t.as_ptr()) }).collect();
    let mut cfg = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_USE_COMMAND_LINKS,
        dwCommonButtons: TDCBF_CANCEL_BUTTON,
        pszWindowTitle: w!("AetherRS"),
        pszMainInstruction: PCWSTR(main.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        cButtons: list.len() as u32,
        pButtons: list.as_ptr(),
        ..Default::default()
    };
    if let Some(c) = &check {
        cfg.pszVerificationText = PCWSTR(c.as_ptr());
    }
    let (mut pressed, mut checked) = (0i32, windows::core::BOOL(0));
    // SAFETY: dynamically resolve TaskDialogIndirect (ComCtl32 v6) so unmanifested test runners also load cleanly.
    type TaskDialogIndirectFn = unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut windows::core::BOOL) -> windows::core::HRESULT;
    // SAFETY: the documented type of TaskDialogIndirect; everything it is given lives for the call.
    let ok = unsafe {
        let hmod = windows::Win32::System::LibraryLoader::LoadLibraryW(w!("comctl32.dll")).ok();
        let f: Option<TaskDialogIndirectFn> = hmod
            .and_then(|m| windows::Win32::System::LibraryLoader::GetProcAddress(m, windows::core::s!("TaskDialogIndirect")))
            .map(|p| std::mem::transmute(p));
        f.map(|func| func(&cfg, &mut pressed, std::ptr::null_mut(), &mut checked).is_ok()).unwrap_or(false)
    };
    if ok && buttons.iter().any(|b| b.0 == pressed) { (pressed, checked.as_bool()) } else { (0, checked.as_bool()) }
}

fn link(title: &str, more: &str) -> String {
    format!("{}\n{}", tr(title), tr(more))
}

fn switch_dialog() {
    let (b, _) = dialog(
        &tr("Switch to Windows?"),
        &tr("The Windows desktop and taskbar come back. Your open programs stay open, and nothing is restarted.\n\nTo return, open Back to AetherRS on the desktop or in the Start menu."),
        &[
            (100, link("For now", "AetherRS comes back when you sign in again")),
            (101, link("From now on", "Windows stays until you open Back to AetherRS")),
        ],
        None,
    );
    if b == 0 {
        return;
    }
    if b == 101 {
        startup_off();
    }
    // N5: Only ask once about optional Windows components if the user actually turned any off via AetherRS.
    if crate::takeover::win_components::any_modified_by_aether() {
        let (rc, _) = dialog(
            &tr("Restore optional Windows components?"),
            &tr("You turned off optional Windows components (such as Copilot, Phone Link, or Start web suggestions) in Save memory. Do you want to restore them to their original Windows state now?"),
            &[
                (200, link("Restore to Windows default", "Returns each component to how Windows had it before AetherRS")),
                (201, link("Keep off", "Leaves your Save memory choices as they are")),
            ],
            None,
        );
        if rc == 200 {
            crate::takeover::win_components::restore_all_to_original();
        }
    }
    log(&format!("switch to Windows: asked for, {}", if b == 101 { "from now on" } else { "for now" }));
    if !run("aetherboot.exe", &["--to-windows".into()]) {
        log("switch to Windows: aetherboot.exe is missing");
    }
}

fn app_dialog(target: &str, name: &str, code: u32) {
    if target.is_empty() {
        return;
    }
    let shown = if name.is_empty() { always_name(target) } else { name.to_string() };
    let help = tr("It may work with the Windows desktop. Your other programs stay open, and AetherRS comes back when you close it.");
    let text = match crate::why::ended(code) {
        Some((what, _)) => format!("{}\n{}\n\n{help}", tr(what), tr(&format!("Error code: {}", crate::why::number(code)))),
        None => help.into_owned(),
    };
    let (b, keep) = dialog(
        &tr("{} could not be opened").replace("{}", &shown),
        &text,
        &[(100, tr("Open with the Windows desktop").into_owned())],
        Some(&tr("Always do this for this app")),
    );
    if b == 0 {
        return;
    }
    if keep {
        set_always(target, true);
    }
    if !crate::links::shell_ipc::ask_shell_open(&format!("aether:windows-for={target}")) {
        log("open with the Windows desktop: the shell did not answer");
    }
}

fn why_dialog() {
    let (b, never) = dialog(
        &tr("What did not work?"),
        &tr("AetherRS can put together a report for you to read. Nothing is sent: you decide what happens with it."),
        &[(100, link("Prepare a report", "Opens as a text you can change"))],
        Some(&tr("Do not ask again")),
    );
    if never {
        let _ = aether_core::ini::IniStore::new().set("shell", ASK_WHY, "0");
    }
    if b == 100 {
        match report() {
            Ok(p) => {
                aether_core::proc::run(None, std::path::Path::new("notepad.exe"), &[p]);
            }
            Err(e) => log(&format!("the report could not be written: {e}")),
        }
    }
}

/// Writes the report and gives its path. The names of the user and the PC are taken out.
fn report() -> std::io::Result<PathBuf> {
    let last = |p: PathBuf, n: usize| {
        let t = std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let l: Vec<&str> = t.lines().collect();
        l[l.len().saturating_sub(n)..].join("\r\n")
    };
    let dir = exe_dir();
    let cv = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build = reg::get_string_lm(cv, "CurrentBuildNumber").unwrap_or_default();
    let mut logs = format!(
        "---- boot.log\r\n{}\r\n\r\n---- crash.log\r\n{}\r\n",
        last(dir.join("boot.log"), 250),
        last(dir.join("logs").join("crash.log"), 80)
    );
    for (k, to) in [("USERPROFILE", "<user folder>"), ("COMPUTERNAME", "<pc>"), ("USERNAME", "<user>")] {
        if let Ok(v) = std::env::var(k).map(|v| v.trim().to_string()) {
            if v.chars().count() > 2 {
                logs = replace_any_case(&logs, &v, to);
            }
        }
    }
    let text = format!(
        "{}\r\n\r\n{}\r\n\r\n\r\n\r\nAetherRS {}\r\nWindows {build}\r\n\r\n{logs}",
        tr("Nothing was sent. Read this first and delete what you do not want to share."),
        tr("What did not work:"),
        env!("CARGO_PKG_VERSION"),
    );
    let _ = std::fs::create_dir_all(dir.join("logs"));
    let p = dir.join("logs").join("report.txt");
    std::fs::write(&p, text)?;
    Ok(p)
}

/// Replaces every `what`, whatever its letters look like. Only plain letters are compared without case.
fn replace_any_case(s: &str, what: &str, to: &str) -> String {
    let (low, find) = (s.to_ascii_lowercase(), what.to_ascii_lowercase());
    let (mut out, mut at) = (String::with_capacity(s.len()), 0);
    while let Some(i) = low[at..].find(&find) {
        out.push_str(&s[at..at + i]);
        out.push_str(to);
        at += i + find.len();
    }
    out + &s[at..]
}
