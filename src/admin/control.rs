//! The Control Panel page: Windows' own tools in groups, each opened directly. Windows' Control Panel is a folder of
//! Explorer; half of its entries are Explorer pages. Here every entry is a program of its own or a page of Settings.

use std::path::PathBuf;

/// What an entry opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    /// A program in System32 and its arguments.
    Tool(&'static str, &'static str),
    /// A tool that runs inside Windows' management console.
    Console(&'static str),
    /// A classic settings window (`.cpl`), with the tab after it.
    Panel(&'static str),
    /// A page of Windows Settings.
    Page(&'static str),
    /// Windows' own classic Control Panel (launched directly via shell32 Control_RunDLL, never merged into File Explorer).
    Classic,
}

pub struct Item {
    pub group: u8,
    pub name: &'static str,
    pub icon: &'static str,
    pub open: Open,
    /// Other words people look for.
    pub words: &'static str,
}

pub const GROUPS: [&str; 5] = ["System", "Devices", "Network and security", "Time and appearance", "Advanced"];

const fn item(group: u8, name: &'static str, icon: &'static str, open: Open, words: &'static str) -> Item {
    Item { group, name, icon, open, words }
}

pub const ITEMS: [Item; 66] = [
    item(0, "About this PC", "\u{E946}", Open::Page("about"), "system processor memory ram version windows name"),
    item(0, "Installed apps", "\u{E71D}", Open::Page("appsfeatures"), "programs and features uninstall remove appwiz"),
    item(0, "Default apps", "\u{E7AC}", Open::Page("defaultapps"), "default programs browser open with"),
    item(0, "Startup apps", "\u{E7B5}", Open::Page("startupapps"), "start boot sign in"),
    item(0, "Power and sleep", "\u{E945}", Open::Page("powersleep"), "power options battery plan screen"),
    item(0, "Storage", "\u{EDA2}", Open::Page("storagesense"), "disk space clean storage spaces"),
    item(0, "Recovery", "\u{E777}", Open::Page("recovery"), "reset repair troubleshoot"),
    item(1, "Device Manager", "\u{E964}", Open::Console("devmgmt.msc"), "hardware driver devmgmt"),
    item(1, "Disk Management", "\u{EDA2}", Open::Console("diskmgmt.msc"), "partition volume drive letter format diskmgmt"),
    item(1, "Mouse", "\u{E962}", Open::Panel("main.cpl"), "pointer cursor double click"),
    item(1, "Keyboard", "\u{E765}", Open::Panel("main.cpl,@1"), "repeat typing"),
    item(1, "Sound", "\u{E767}", Open::Panel("mmsys.cpl"), "audio playback recording microphone speaker"),
    item(1, "Printers", "\u{E749}", Open::Page("printers"), "devices and printers scanner"),
    item(1, "Game controllers", "\u{E7FC}", Open::Panel("joy.cpl"), "gamepad joystick calibrate"),
    item(1, "Color management", "\u{E790}", Open::Tool("colorcpl.exe", ""), "colour profile icc monitor"),
    item(2, "Network connections", "\u{E839}", Open::Page("network-advancedsettings"), "adapter ethernet wifi ip dns sharing centre ncpa"),
    item(2, "Internet options", "\u{E774}", Open::Panel("inetcpl.cpl"), "proxy certificate browser"),
    item(2, "Windows Security", "\u{E83D}", Open::Page("windowsdefender"), "virus defender antivirus protection"),
    item(2, "Firewall rules", "\u{E72E}", Open::Console("wf.msc"), "firewall port allow block"),
    item(2, "Saved passwords", "\u{E8D7}", Open::Tool("rundll32.exe", "keymgr.dll,KRShowKeyMgr"), "credential manager"),
    item(2, "User accounts", "\u{E77B}", Open::Tool("netplwiz.exe", ""), "users password administrator"),
    item(3, "Date and time", "\u{E823}", Open::Panel("timedate.cpl"), "clock time zone"),
    item(3, "Region", "\u{E909}", Open::Panel("intl.cpl"), "country format number currency language"),
    item(3, "Fonts", "\u{E8D2}", Open::Page("fonts"), "typeface install font"),
    item(3, "Ease of access", "\u{E776}", Open::Page("easeofaccess-display"), "accessibility text size magnifier narrator"),
    item(4, "Advanced system settings", "\u{E713}", Open::Tool("SystemPropertiesAdvanced.exe", ""), "performance virtual memory environment profile"),
    item(4, "Restore points", "\u{E81C}", Open::Tool("SystemPropertiesProtection.exe", ""), "system protection restore"),
    item(4, "Task Scheduler", "\u{E787}", Open::Console("taskschd.msc"), "automatic task schedule taskschd"),
    item(4, "Performance Monitor", "\u{E9D9}", Open::Console("perfmon.msc"), "counter perfmon"),
    item(4, "System Information", "\u{E950}", Open::Tool("msinfo32.exe", ""), "hardware summary msinfo"),
    item(4, "System Configuration", "\u{E9F5}", Open::Tool("msconfig.exe", ""), "boot safe mode msconfig"),
    item(0, "Windows features", "\u{E71D}", Open::Tool("OptionalFeatures.exe", ""), "turn on off optional hyper-v wsl net framework"),
    item(0, "Windows version", "\u{E946}", Open::Tool("winver.exe", ""), "build number winver"),
    item(0, "Name of this PC", "\u{E977}", Open::Tool("SystemPropertiesComputerName.exe", ""), "rename domain workgroup computer"),
    item(0, "Backup and restore", "\u{E777}", Open::Tool("sdclt.exe", ""), "backup image files windows 7"),
    item(1, "Optimize drives", "\u{EDA2}", Open::Tool("dfrgui.exe", ""), "defragment trim ssd dfrgui"),
    item(1, "Recovery drive", "\u{E88E}", Open::Tool("recoverydrive.exe", ""), "usb stick repair"),
    item(1, "Bluetooth file transfer", "\u{E702}", Open::Tool("fsquirt.exe", ""), "send receive fsquirt"),
    item(1, "Screen colors", "\u{E790}", Open::Tool("dccw.exe", ""), "calibrate display gamma"),
    item(1, "Print Management", "\u{E749}", Open::Console("printmanagement.msc"), "printer driver port queue"),
    item(2, "Remote Desktop", "\u{E8AF}", Open::Tool("mstsc.exe", ""), "rdp connect other computer mstsc"),
    item(2, "Remote access to this PC", "\u{E8AF}", Open::Tool("SystemPropertiesRemote.exe", ""), "allow remote desktop assistance"),
    item(2, "Shared folders", "\u{E72D}", Open::Console("fsmgmt.msc"), "share session open files fsmgmt"),
    item(2, "My certificates", "\u{EB95}", Open::Console("certmgr.msc"), "certificate certmgr trusted root"),
    item(2, "Certificates of the PC", "\u{EB95}", Open::Console("certlm.msc"), "certificate certlm trusted root"),
    item(2, "Security chip (TPM)", "\u{E8D7}", Open::Console("tpm.msc"), "trusted platform module bitlocker"),
    item(2, "Local Security Policy", "\u{E72E}", Open::Console("secpol.msc"), "password rules audit secpol"),
    item(3, "Clear text", "\u{E8D2}", Open::Tool("cttune.exe", ""), "cleartype sharp letters"),
    item(3, "Character Map", "\u{E8C1}", Open::Tool("charmap.exe", ""), "symbols special letters charmap"),
    item(3, "On-Screen Keyboard", "\u{E765}", Open::Tool("osk.exe", ""), "touch typing osk"),
    item(4, "Computer Management", "\u{E977}", Open::Console("compmgmt.msc"), "compmgmt console"),
    item(4, "Resource Monitor", "\u{E9D9}", Open::Tool("resmon.exe", ""), "cpu disk network memory resmon"),
    item(4, "Group Policy", "\u{E9F5}", Open::Console("gpedit.msc"), "gpedit rules"),
    item(4, "Component Services", "\u{E74C}", Open::Console("comexp.msc"), "com dcom comexp"),
    item(4, "Data sources (ODBC)", "\u{E8F1}", Open::Tool("odbcad32.exe", ""), "database odbc"),
    item(4, "Memory test", "\u{E950}", Open::Tool("MdSched.exe", ""), "ram diagnostic mdsched"),
    item(4, "Graphics and sound report", "\u{E9D9}", Open::Tool("dxdiag.exe", ""), "directx dxdiag gpu"),
    item(4, "Hyper-V Manager", "\u{E977}", Open::Console("virtmgmt.msc"), "virtual machine"),
    item(4, "All Control Panel items", "\u{E8A9}", Open::Classic, "classic control panel windows old"),
    item(0, "Windows Update", "\u{E895}", Open::Page("windowsupdate"), "update patch security check"),
    item(0, "Task Manager", "\u{E9D9}", Open::Tool("Taskmgr.exe", ""), "processes cpu memory performance startup"),
    item(0, "Disk Cleanup", "\u{E74D}", Open::Tool("cleanmgr.exe", ""), "cleanmgr free space temporary files"),
    item(1, "Display settings", "\u{E7F4}", Open::Page("display"), "monitor resolution scale refresh rate night light"),
    item(1, "Bluetooth & devices", "\u{E702}", Open::Page("bluetooth"), "bluetooth pair headphones mouse keyboard"),
    item(4, "Services", "\u{E912}", Open::Console("services.msc"), "services background daemon startup"),
    item(4, "Event Viewer", "\u{E7BA}", Open::Console("eventvwr.msc"), "event log errors crashes audit"),
];

/// Launches a System32 executable directly (for example `msinfo32.exe` or `resmon.exe`).
pub fn open_sys32(exe_name: &'static str) -> Result<(), &'static str> {
    let (exe, args) = command(Open::Tool(exe_name, "")).ok_or(FAILED)?;
    start(&exe.to_string_lossy(), &args)
}

fn system32() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32")
}

/// The program and arguments behind an entry; none for pages of Settings.
pub fn command(open: Open) -> Option<(PathBuf, String)> {
    let sys = system32();
    Some(match open {
        Open::Tool(exe, args) => (sys.join(exe), args.to_string()),
        Open::Console(msc) => (sys.join("mmc.exe"), format!("\"{}\"", sys.join(msc).display())),
        Open::Panel(cpl) => (sys.join("rundll32.exe"), format!("shell32.dll,Control_RunDLL {}", sys.join(cpl).display())),
        Open::Classic => (sys.join("rundll32.exe"), "shell32.dll,Control_RunDLL".to_string()),
        Open::Page(_) => return None,
    })
}

const FAILED: &str = "Windows could not open this tool.";

fn start(file: &str, args: &str) -> Result<(), &'static str> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let (f, a) = (crate::wide::to_wide_z(file), crate::wide::to_wide_z(args));
    let args = if args.is_empty() { PCWSTR::null() } else { crate::wide::pcw(&a) };
    // SAFETY: both strings outlive the call. Windows asks for permission when a tool needs it.
    let r = unsafe { ShellExecuteW(None, w!("open"), crate::wide::pcw(&f), args, PCWSTR::null(), SW_SHOWNORMAL) };
    // 5: the question for permission was answered with No; that is not a failure.
    if r.0 as isize > 32 || r.0 as isize == 5 { Ok(()) } else { Err(FAILED) }
}

/// Opens an entry. The text is for the status line when it didn't work.
pub fn open(i: usize) -> Result<(), &'static str> {
    let what = ITEMS.get(i).ok_or(FAILED)?.open;
    if let Open::Page(p) = what {
        let uri = if p == "windowsdefender" { "windowsdefender:".to_string() } else { format!("ms-settings:{p}") };
        // The shell brings what Settings needs when Explorer isn't running.
        return if crate::shell_ipc::ask_shell_open(&uri) { Ok(()) } else { start(&uri, "") };
    }
    let (exe, args) = command(what).ok_or(FAILED)?;
    start(&exe.to_string_lossy(), &args)
}

/// Opens classic Windows Control Panel without spawning explorer.exe or merging into File Explorer.
pub fn open_classic() -> Result<(), &'static str> {
    let (exe, args) = command(Open::Classic).ok_or(FAILED)?;
    start(&exe.to_string_lossy(), &args)
}

pub fn open_console(msc: &'static str) -> Result<(), &'static str> {
    let (exe, args) = command(Open::Console(msc)).ok_or(FAILED)?;
    start(&exe.to_string_lossy(), &args)
}

/// Windows' Registry Editor lies beside System32.
pub fn open_registry() -> Result<(), &'static str> {
    let win = system32().parent().map(|p| p.join("regedit.exe")).ok_or(FAILED)?;
    start(&win.to_string_lossy(), "")
}

/// The window for environment variables inside Windows' system settings.
pub fn open_environment() -> Result<(), &'static str> {
    start(&system32().join("rundll32.exe").to_string_lossy(), "sysdm.cpl,EditEnvironmentVariables")
}

/// The file of an entry; none for pages of Settings.
fn file_of(open: Open) -> Option<&'static str> {
    match open {
        Open::Tool(f, _) | Open::Console(f) => Some(f),
        Open::Panel(f) => f.split(',').next(),
        Open::Page(_) | Open::Classic => None,
    }
}

/// Not every Windows has every tool: Home has no Group Policy, for example. What isn't there isn't shown.
fn is_there(i: usize) -> bool {
    static THERE: std::sync::OnceLock<Vec<bool>> = std::sync::OnceLock::new();
    THERE.get_or_init(|| {
        let sys = system32();
        ITEMS.iter().map(|it| file_of(it.open).is_none_or(|f| sys.join(f).is_file())).collect()
    })[i]
}

/// Entries that fit what was typed; every word must appear in the name (as shown or in English) or the other words.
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

/// A part of the page and where it is: (left, top, width, height), from the top of the list.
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

    /// Nothing is opened: only looks whether everything an entry needs is part of Windows.
    #[test]
    fn every_tool_exists() {
        // Parts of Pro, or things that can be added and taken away.
        let not_everywhere = ["gpedit.msc", "secpol.msc", "printmanagement.msc", "virtmgmt.msc", "tpm.msc", "sdclt.exe", "comexp.msc"];
        for (i, it) in ITEMS.iter().enumerate() {
            assert!((it.group as usize) < GROUPS.len(), "{}", it.name);
            if let Open::Page(p) = it.open {
                assert!(!p.is_empty() && !p.contains(':'));
            }
            assert!(is_there(i) || file_of(it.open).is_some_and(|f| not_everywhere.contains(&f)), "{}", it.name);
        }
    }

    #[test]
    fn commands_never_start_explorer() {
        for it in &ITEMS {
            if let Some((exe, args)) = command(it.open) {
                let all = format!("{} {args}", exe.display()).to_lowercase();
                assert!(!all.contains("explorer.exe") && !all.contains("control.exe"), "{all}");
            }
        }
        let (exe, args) = command(Open::Panel("main.cpl,@1")).unwrap();
        assert!(exe.ends_with("rundll32.exe") && args.ends_with(r"System32\main.cpl,@1"), "{args}");
    }

    #[test]
    fn typing_finds() {
        assert_eq!(found("").len(), (0..ITEMS.len()).filter(|&i| is_there(i)).count());
        let names = |s: &str| found(s).iter().map(|&i| ITEMS[i].name).collect::<Vec<_>>();
        assert_eq!(names("partition"), ["Disk Management"]);
        assert_eq!(names("DRIVER"), ["Device Manager"]);
        assert_eq!(names("virtual memory"), ["Advanced system settings"]);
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
        assert_eq!(first, Some(0));
        assert_eq!(step(&p, first, 1, 0), Some(1));
        assert_eq!(step(&p, first, 0, 1), Some(3), "three columns: straight down");
        assert_eq!(step(&p, Some(3), 0, -1), Some(0));
        let mut at = first;
        for _ in 0..100 {
            at = step(&p, at, 0, 1);
        }
        assert_eq!(at.map(|i| ITEMS[i].group), Some(4), "down ends in the last group");
    }
}
