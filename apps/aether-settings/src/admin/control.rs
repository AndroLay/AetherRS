//! 8-Category Windows Admin & Diagnostics Hub (`71-24` Option A).
//! Every tool launches Windows' native binary, MMC snap-in, Control Panel applet (`rundll32`),
//! or Settings URI directly with proper UAC — never spawning `explorer.exe` or hijacking native tools.

use std::path::PathBuf;

/// What an entry opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    /// A program in `System32` and its arguments.
    Tool(&'static str, &'static str),
    /// A program in `System32` that only works as administrator: Windows asks for permission first.
    Admin(&'static str, &'static str),
    /// A program in `%SystemRoot%` (e.g. `regedit.exe`) and its arguments.
    WinDir(&'static str, &'static str),
    /// A tool that runs inside Windows' Management Console (`mmc.exe`).
    Console(&'static str),
    /// A classic settings applet (`.cpl`), optionally with `,@tab`.
    Panel(&'static str),
    /// A page of Settings (`ms-settings:<page>` or `windowsdefender:` for `"windowsdefender"`).
    Page(&'static str),
    /// Windows' classic Control Panel launched directly via `rundll32 shell32.dll,Control_RunDLL`.
    Classic,
    /// Optional tool resolved on `PATH` or `%LOCALAPPDATA%\Microsoft\WindowsApps` (e.g. `wt.exe`, `autoruns.exe`).
    PathTool(&'static str, &'static str),
    /// An AetherRS replacement executable in the AetherRS install directory.
    Aether(&'static str, &'static str),
}

pub struct Item {
    pub group: u8,
    pub name: &'static str,
    pub icon: &'static str,
    pub open: Open,
    /// Search aliases (English, short CLI names, Indonesian).
    pub words: &'static str,
}

/// The 8 canonical administration & diagnostics categories (`71-24`).
pub const GROUPS: [&str; 8] = [
    "System Configuration",
    "Hardware & Devices",
    "Monitoring & Diagnostics",
    "Services & Automation",
    "Network & Connectivity",
    "Security & Recovery",
    "Disk & Storage",
    "Developer & Advanced",
];

const fn item(group: u8, name: &'static str, icon: &'static str, open: Open, words: &'static str) -> Item {
    Item { group, name, icon, open, words }
}

pub const ITEMS: &[Item] = &[
    // 0 — System Configuration & Administration
    item(0, "Control Panel", "\u{E8A9}", Open::Classic, "classic control panel windows old panel kontrol"),
    item(0, "System Properties", "\u{E946}", Open::Panel("sysdm.cpl"), "sysdm computer name hardware system protection remote"),
    item(0, "Advanced System Settings", "\u{E713}", Open::Tool("SystemPropertiesAdvanced.exe", ""), "performance virtual memory user profiles startup recovery"),
    item(0, "Environment Variables", "\u{E943}", Open::Tool("rundll32.exe", "sysdm.cpl,EditEnvironmentVariables"), "env path user system variables sdk java_home variabel lingkungan"),
    item(0, "Registry Editor", "\u{E74C}", Open::WinDir("regedit.exe", ""), "regedit hkcu hklm registry keys registri"),
    item(0, "Local Group Policy Editor", "\u{E9F5}", Open::Console("gpedit.msc"), "gpedit policy admin templates pro"),
    item(0, "System Configuration", "\u{E9F5}", Open::Tool("msconfig.exe", ""), "msconfig boot safe mode startup diagnosis"),
    item(0, "Computer Management", "\u{E977}", Open::Console("compmgmt.msc"), "compmgmt console management manajemen komputer"),
    item(0, "Local Users and Groups", "\u{E77B}", Open::Console("lusrmgr.msc"), "lusrmgr users accounts groups pro"),
    item(0, "User Accounts", "\u{E77B}", Open::Tool("netplwiz.exe", ""), "netplwiz users password administrator"),
    item(0, "Windows Features", "\u{E71D}", Open::Tool("OptionalFeatures.exe", ""), "optionalfeatures turn on off wsl hyper-v sandbox fitur windows"),
    item(0, "Component Services", "\u{E74C}", Open::Console("comexp.msc"), "dcomcnfg comexp com+ dcom component"),
    item(0, "Name of this PC", "\u{E977}", Open::Tool("SystemPropertiesComputerName.exe", ""), "rename computer domain workgroup"),
    item(0, "Windows Version", "\u{E946}", Open::Tool("winver.exe", ""), "winver build version about windows"),
    item(0, "Date and Time", "\u{E823}", Open::Panel("timedate.cpl"), "clock timezone timedate"),
    item(0, "Region & Formats", "\u{E909}", Open::Panel("intl.cpl"), "intl country format currency language"),
    item(0, "Fonts", "\u{E8D2}", Open::Page("fonts"), "typeface install font"),

    // 1 — Hardware & Device Management
    item(1, "Device Manager", "\u{E964}", Open::Console("devmgmt.msc"), "devmgmt hardware driver usb perangkat"),
    item(1, "Disk Management", "\u{EDA2}", Open::Console("diskmgmt.msc"), "diskmgmt partition volume drive letter format partisi"),
    item(1, "Print Management", "\u{E749}", Open::Console("printmanagement.msc"), "printmanagement printer driver queue port"),
    item(1, "Printers & Scanners", "\u{E749}", Open::Page("printers"), "devices and printers scanner"),
    item(1, "Bluetooth & Devices", "\u{E702}", Open::Page("bluetooth"), "bluetooth pair headphones mouse keyboard"),
    item(1, "Bluetooth File Transfer", "\u{E702}", Open::Tool("fsquirt.exe", ""), "fsquirt send receive bluetooth"),
    item(1, "Sound Control Panel", "\u{E767}", Open::Panel("mmsys.cpl"), "mmsys audio playback recording microphone speaker"),
    item(1, "Mouse Properties", "\u{E962}", Open::Panel("main.cpl"), "main.cpl pointer cursor double click"),
    item(1, "Keyboard Properties", "\u{E765}", Open::Panel("main.cpl,@1"), "keyboard repeat delay typing"),
    item(1, "Game Controllers", "\u{E7FC}", Open::Panel("joy.cpl"), "joy.cpl gamepad joystick calibrate"),
    item(1, "TPM Management", "\u{E8D7}", Open::Console("tpm.msc"), "tpm trusted platform module security chip"),
    item(1, "Storage Spaces", "\u{EDA2}", Open::Page("storagespaces"), "storage pool virtual disk"),
    item(1, "Color Management", "\u{E790}", Open::Tool("colorcpl.exe", ""), "colorcpl icc profile monitor"),
    item(1, "Display Calibration", "\u{E790}", Open::Tool("dccw.exe", ""), "dccw calibrate screen gamma"),

    // 2 — Monitoring & Diagnostics
    item(2, "Task Manager", "\u{E9D9}", Open::Aether("aethertaskmgr.exe", ""), "taskmgr processes cpu ram gpu startup"),
    item(2, "Windows Task Manager", "\u{E9D9}", Open::Tool("Taskmgr.exe", ""), "windows taskmgr processes performance"),
    item(2, "Resource Monitor", "\u{E9D9}", Open::Tool("resmon.exe", ""), "resmon cpu ram disk network live"),
    item(2, "Performance Monitor", "\u{E9D9}", Open::Console("perfmon.msc"), "perfmon counters data collector"),
    item(2, "Event Viewer", "\u{E7BA}", Open::Console("eventvwr.msc"), "eventvwr logs system application security errors crashes"),
    item(2, "Reliability Monitor", "\u{E9D9}", Open::Tool("perfmon.exe", "/rel"), "reliability monitor crash history stability"),
    item(2, "System Information", "\u{E950}", Open::Tool("msinfo32.exe", ""), "msinfo32 hardware software driver specs informasi sistem"),
    item(2, "Windows Memory Diagnostic", "\u{E950}", Open::Tool("MdSched.exe", ""), "mdsched ram memory test diagnostic"),
    item(2, "DirectX Diagnostic Tool", "\u{E9D9}", Open::Tool("dxdiag.exe", ""), "dxdiag directx gpu audio graphics report"),

    // 3 — Services, Startup & Automation
    item(3, "Services", "\u{E912}", Open::Console("services.msc"), "services.msc daemon background service manager"),
    item(3, "Task Scheduler", "\u{E787}", Open::Console("taskschd.msc"), "taskschd scheduled tasks automation jadwal tugas"),
    item(3, "Startup Apps", "\u{E7B5}", Open::Page("startupapps"), "startup autostart login boot apps"),
    item(3, "Autoruns (Sysinternals)", "\u{E7B5}", Open::PathTool("autoruns.exe", ""), "autoruns sysinternals autostart"),

    // 4 — Network & Connectivity
    item(4, "Network Connections", "\u{E839}", Open::Panel("ncpa.cpl"), "ncpa adapter ethernet wifi ip dns"),
    item(4, "Network & Internet Settings", "\u{E839}", Open::Page("network-status"), "network sharing center wifi ethernet vpn"),
    item(4, "Windows Defender Firewall", "\u{E72E}", Open::Panel("firewall.cpl"), "firewall.cpl allow block network"),
    item(4, "Firewall with Advanced Security", "\u{E72E}", Open::Console("wf.msc"), "wf.msc inbound outbound advanced firewall rules"),
    item(4, "Credential Manager", "\u{E8D7}", Open::Tool("rundll32.exe", "keymgr.dll,KRShowKeyMgr"), "keymgr saved passwords credentials"),
    item(4, "Internet Options", "\u{E774}", Open::Panel("inetcpl.cpl"), "inetcpl proxy certificate browser"),
    item(4, "ODBC Data Sources (64-bit)", "\u{E8F1}", Open::Tool("odbcad32.exe", ""), "odbcad32 database driver odbc"),
    item(4, "iSCSI Initiator", "\u{EDA2}", Open::Tool("iscsicpl.exe", ""), "iscsicpl iscsi storage network"),
    item(4, "Remote Desktop Connection", "\u{E8AF}", Open::Tool("mstsc.exe", ""), "mstsc rdp remote desktop"),
    item(4, "Remote Access Settings", "\u{E8AF}", Open::Tool("SystemPropertiesRemote.exe", ""), "remote desktop assistance"),
    item(4, "Shared Folders", "\u{E72D}", Open::Console("fsmgmt.msc"), "fsmgmt smb share session open files"),

    // 5 — Security & Recovery
    item(5, "Windows Security", "\u{E83D}", Open::Page("windowsdefender"), "defender antivirus virus threat protection"),
    item(5, "BitLocker Drive Encryption", "\u{E72E}", Open::Page("deviceencryption"), "bitlocker encryption drive lock"),
    item(5, "Local Security Policy", "\u{E72E}", Open::Console("secpol.msc"), "secpol security policy audit password pro"),
    item(5, "User Account Control Settings", "\u{E83D}", Open::Tool("UserAccountControlSettings.exe", ""), "uac elevation permission prompt"),
    item(5, "System Restore", "\u{E81C}", Open::Tool("rstrui.exe", ""), "rstrui restore point rollback recovery"),
    item(5, "Recovery Drive", "\u{E88E}", Open::Tool("RecoveryDrive.exe", ""), "recoverydrive usb recovery media"),
    item(5, "Windows Recovery Settings", "\u{E777}", Open::Page("recovery"), "winre reset repair advanced startup"),
    item(5, "Backup and Restore", "\u{E777}", Open::Tool("sdclt.exe", ""), "sdclt backup system image restore"),
    item(5, "My Certificates", "\u{EB95}", Open::Console("certmgr.msc"), "certmgr user certificates trusted root"),
    item(5, "PC Certificates", "\u{EB95}", Open::Console("certlm.msc"), "certlm machine certificates trusted root"),

    // 6 — Disk & Storage Utilities
    item(6, "AetherRS Disk Cleanup", "\u{E74D}", Open::Aether("aethercleanup.exe", ""), "disk cleanup storage map largest files temp"),
    item(6, "Windows Disk Cleanup", "\u{E74D}", Open::Tool("cleanmgr.exe", ""), "cleanmgr free space temporary files"),
    item(6, "Storage Settings & Sense", "\u{EDA2}", Open::Page("storagesense"), "storage sense cleanup space"),
    item(6, "Optimize Drives", "\u{EDA2}", Open::Tool("dfrgui.exe", ""), "dfrgui defragment trim ssd hdd"),
    item(6, "System Protection", "\u{E81C}", Open::Tool("SystemPropertiesProtection.exe", ""), "restore points shadow copy vss protection"),

    // 7 — Developer & Advanced Tools
    item(7, "Windows Terminal", "\u{E756}", Open::PathTool("wt.exe", ""), "wt terminal console shell modern"),
    item(7, "PowerShell", "\u{E756}", Open::Tool("WindowsPowerShell\\v1.0\\powershell.exe", ""), "powershell ps1 scripting administration"),
    item(7, "Command Prompt", "\u{E756}", Open::Tool("cmd.exe", ""), "cmd dos console shell"),
    item(7, "Windows Subsystem for Linux", "\u{E756}", Open::Tool("wsl.exe", ""), "wsl linux ubuntu bash"),
    item(7, "Hyper-V Manager", "\u{E977}", Open::Console("virtmgmt.msc"), "virtmgmt hyper-v virtual machine vm pro"),
    item(7, "Windows Sandbox", "\u{E977}", Open::Tool("WindowsSandbox.exe", ""), "sandbox isolated desktop vm pro"),
    item(7, "System File Checker (SFC)", "\u{E756}", Open::Admin("cmd.exe", "/k sfc /scannow"), "sfc scannow integrity repair"),
    item(7, "DISM Image Servicing", "\u{E756}", Open::Admin("cmd.exe", "/k dism /Online /Cleanup-Image /ScanHealth"), "dism image repair servicing"),
    item(7, "Character Map", "\u{E8C1}", Open::Tool("charmap.exe", ""), "charmap unicode symbols special characters"),
    item(7, "On-Screen Keyboard", "\u{E765}", Open::Tool("osk.exe", ""), "osk touch keyboard"),
    item(7, "ClearType Text Tuner", "\u{E8D2}", Open::Tool("cttune.exe", ""), "cttune cleartype font sharp"),
];

/// Launches a System32 executable directly (for example `msinfo32.exe` or `resmon.exe`).
pub fn open_sys32(exe_name: &'static str) -> Result<(), &'static str> {
    let (exe, args) = command(Open::Tool(exe_name, "")).ok_or(FAILED)?;
    start(&exe.to_string_lossy(), &args)
}

fn win_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
}

fn system32() -> PathBuf {
    win_dir().join("System32")
}

fn resolve_on_path(exe: &str) -> Option<PathBuf> {
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let cand = dir.join(exe);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        let app = PathBuf::from(la).join(r"Microsoft\WindowsApps").join(exe);
        if app.is_file() {
            return Some(app);
        }
    }
    None
}

/// The program and arguments behind an entry; none for Settings URIs.
pub fn command(open: Open) -> Option<(PathBuf, String)> {
    let sys = system32();
    Some(match open {
        Open::Tool(exe, args) | Open::Admin(exe, args) => (sys.join(exe), args.to_string()),
        Open::WinDir(exe, args) => (win_dir().join(exe), args.to_string()),
        Open::Console(msc) => (sys.join("mmc.exe"), format!("\"{}\"", sys.join(msc).display())),
        Open::Panel(cpl) => (sys.join("rundll32.exe"), format!("shell32.dll,Control_RunDLL {}", sys.join(cpl).display())),
        Open::Classic => (sys.join("rundll32.exe"), "shell32.dll,Control_RunDLL".to_string()),
        Open::PathTool(exe, args) => (resolve_on_path(exe).unwrap_or_else(|| PathBuf::from(exe)), args.to_string()),
        Open::Aether(exe, args) => (aether_core::ini::install_dir().join(exe), args.to_string()),
        Open::Page(_) => return None,
    })
}

const FAILED: &str = "Windows could not open this tool.";
const EDITION_MISSING: &str = "This tool is not installed on this Windows edition (Pro or optional feature required).";

fn start(file: &str, args: &str) -> Result<(), &'static str> {
    start_as(windows::core::w!("open"), file, args)
}

fn start_as(verb: windows::core::PCWSTR, file: &str, args: &str) -> Result<(), &'static str> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let (f, a) = (crate::wide::to_wide_z(file), crate::wide::to_wide_z(args));
    let args = if args.is_empty() { PCWSTR::null() } else { crate::wide::pcw(&a) };
    // SAFETY: both strings outlive the call. Windows prompts for UAC automatically when the tool manifest requires it.
    let r = unsafe { ShellExecuteW(None, verb, crate::wide::pcw(&f), args, PCWSTR::null(), SW_SHOWNORMAL) };
    // 5 = ERROR_ACCESS_DENIED (user cancelled UAC): not a crash/failure.
    if r.0 as isize > 32 || r.0 as isize == 5 { Ok(()) } else { Err(FAILED) }
}

/// Opens an entry. Returns an actionable status message when unavailable or failed.
pub fn open(i: usize) -> Result<(), &'static str> {
    if !is_there(i) {
        return Err(EDITION_MISSING);
    }
    let what = ITEMS.get(i).ok_or(FAILED)?.open;
    if let Open::Page(p) = what {
        let uri = if p == "windowsdefender" { "windowsdefender:".to_string() } else { format!("ms-settings:{p}") };
        return if aether_shell_core::links::shell_ipc::ask_shell_open(&uri) { Ok(()) } else { start(&uri, "") };
    }
    let (exe, args) = command(what).ok_or(FAILED)?;
    if let Open::Admin(..) = what {
        return start_as(windows::core::w!("runas"), &exe.to_string_lossy(), &args);
    }
    start(&exe.to_string_lossy(), &args)
}

/// Opens classic Windows Control Panel without spawning `explorer.exe`.
pub fn open_classic() -> Result<(), &'static str> {
    let (exe, args) = command(Open::Classic).ok_or(FAILED)?;
    start(&exe.to_string_lossy(), &args)
}

pub fn open_console(msc: &'static str) -> Result<(), &'static str> {
    let (exe, args) = command(Open::Console(msc)).ok_or(FAILED)?;
    start(&exe.to_string_lossy(), &args)
}

/// Opens Windows Registry Editor directly (`%SystemRoot%\regedit.exe`).
pub fn open_registry() -> Result<(), &'static str> {
    let (exe, args) = command(Open::WinDir("regedit.exe", "")).ok_or(FAILED)?;
    start(&exe.to_string_lossy(), &args)
}

/// Opens Windows Environment Variables dialog directly (`rundll32 sysdm.cpl,EditEnvironmentVariables`).
pub fn open_environment() -> Result<(), &'static str> {
    start(&system32().join("rundll32.exe").to_string_lossy(), "sysdm.cpl,EditEnvironmentVariables")
}

/// True when the backing tool exists on this Windows edition / installation.
pub fn is_there(i: usize) -> bool {
    static THERE: std::sync::OnceLock<Vec<bool>> = std::sync::OnceLock::new();
    let list = THERE.get_or_init(|| {
        let sys = system32();
        let win = win_dir();
        let inst = aether_core::ini::install_dir();
        ITEMS
            .iter()
            .map(|it| match it.open {
                Open::Tool(f, _) | Open::Admin(f, _) | Open::Console(f) => sys.join(f).is_file(),
                Open::WinDir(f, _) => win.join(f).is_file(),
                Open::Panel(f) => f.split(',').next().is_none_or(|cpl| sys.join(cpl).is_file()),
                Open::PathTool(f, _) => resolve_on_path(f).is_some(),
                Open::Aether(f, _) => inst.join(f).is_file() || crate::log::exe_dir().join(f).is_file(),
                Open::Page(_) | Open::Classic => true,
            })
            .collect()
    });
    list.get(i).copied().unwrap_or(false)
}

/// Entries that fit what was typed; every word must appear in the name or search aliases.
pub fn found(typed: &str) -> Vec<usize> {
    let words: Vec<String> = typed.split_whitespace().map(str::to_lowercase).collect();
    (0..ITEMS.len())
        .filter(|&i| {
            if !is_there(i) {
                return false;
            }
            let it = &ITEMS[i];
            let all = format!("{} {} {}", it.name, crate::lang::tr(it.name), it.words).to_lowercase();
            words.iter().all(|w| all.contains(w.as_str()))
        })
        .collect()
}

pub enum Part {
    Group(&'static str),
    Entry(usize),
}

/// A part of the page and where it is: `(left, top, width, height)`, from the top of the list.
pub type Placed = (Part, (f32, f32, f32, f32));

pub const TILE: f32 = 46.0;
const GAP: f32 = 8.0;

/// Where everything goes in `wide`, and how high it is.
pub fn layout(wide: f32, shown: &[usize]) -> (Vec<Placed>, f32) {
    let columns = ((wide + GAP) / (220.0 + GAP)).floor().clamp(1.0, 5.0);
    let tile = (wide - GAP * (columns - 1.0)) / columns;
    let mut out = Vec::new();
    let mut y = 0.0;
    for (g, name) in GROUPS.iter().enumerate() {
        let of: Vec<usize> = shown.iter().copied().filter(|&i| ITEMS[i].group as usize == g).collect();
        if of.is_empty() {
            continue;
        }
        out.push((Part::Group(name), (0.0, y, wide, 26.0)));
        y += 28.0;
        for (n, i) in of.iter().enumerate() {
            let (col, row) = (n % columns as usize, n / columns as usize);
            out.push((Part::Entry(*i), (col as f32 * (tile + GAP), y + row as f32 * (TILE + GAP), tile, TILE)));
        }
        y += of.len().div_ceil(columns as usize) as f32 * (TILE + GAP) + 8.0;
    }
    (out, y)
}

/// The entry after `at` in the direction of an arrow key.
pub fn step(places: &[Placed], at: Option<usize>, dx: i32, dy: i32) -> Option<usize> {
    let tiles: Vec<(usize, (f32, f32))> =
        places.iter().filter_map(|(p, r)| if let Part::Entry(i) = p { Some((*i, (r.0 + r.2 * 0.5, r.1))) } else { None }).collect();
    let Some(n) = at.and_then(|a| tiles.iter().position(|t| t.0 == a)) else { return tiles.first().map(|t| t.0) };
    if dy == 0 {
        return tiles.get((n as i32 + dx).clamp(0, tiles.len() as i32 - 1) as usize).map(|t| t.0);
    }
    let (x, y) = tiles[n].1;
    let line = tiles.iter().map(|t| t.1 .1).filter(|&o| if dy > 0 { o > y } else { o < y });
    let line = if dy > 0 { line.fold(f32::MAX, f32::min) } else { line.fold(f32::MIN, f32::max) };
    tiles.iter().filter(|t| t.1 .1 == line).min_by(|a, b| (a.1 .0 - x).abs().total_cmp(&(b.1 .0 - x).abs())).map(|t| t.0).or(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_has_tools_and_valid_commands() {
        assert_eq!(GROUPS.len(), 8);
        for g in 0..GROUPS.len() {
            assert!(ITEMS.iter().any(|it| it.group as usize == g), "empty group {g}");
        }
        for it in ITEMS {
            assert!((it.group as usize) < GROUPS.len(), "{}", it.name);
            if let Open::Page(p) = it.open {
                assert!(!p.is_empty() && !p.contains(':'));
            }
            if let Some((exe, args)) = command(it.open) {
                let all = format!("{} {args}", exe.display()).to_lowercase();
                assert!(!all.contains("explorer.exe") && !all.contains("control.exe"), "{all}");
            }
        }
        let (exe, args) = command(Open::Panel("main.cpl,@1")).unwrap();
        assert!(exe.ends_with("rundll32.exe") && args.ends_with(r"System32\main.cpl,@1"), "{args}");
    }

    #[test]
    fn typing_finds_across_categories() {
        let names = |s: &str| found(s).iter().map(|&i| ITEMS[i].name).collect::<Vec<_>>();
        assert!(names("partition").contains(&"Disk Management"));
        assert!(names("DRIVER").contains(&"Device Manager"));
        assert!(names("virtual memory").contains(&"Advanced System Settings"));
        assert!(names("regedit").contains(&"Registry Editor"));
        assert!(names("env").contains(&"Environment Variables"));
        assert!(names("no such thing").is_empty());
    }

    #[test]
    fn places_fit_and_arrows_walk() {
        for wide in [180.0, 460.0, 800.0, 1500.0] {
            let (p, high) = layout(wide, &found(""));
            assert_eq!(p.iter().filter(|x| matches!(x.0, Part::Entry(_))).count(), found("").len());
            assert!(p.iter().all(|(_, r)| r.0 >= 0.0 && r.0 + r.2 <= wide + 0.5 && r.1 + r.3 <= high), "{wide}");
        }
        let (p, _) = layout(700.0, &found(""));
        let first = step(&p, None, 0, 1);
        assert!(first.is_some());
        let mut at = first;
        for _ in 0..200 {
            at = step(&p, at, 0, 1);
        }
        assert_eq!(at.map(|i| ITEMS[i].group), Some((GROUPS.len() - 1) as u8), "down ends in the last group");
    }
}
