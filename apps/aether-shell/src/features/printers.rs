//! Event-driven taskbar printer tray icon and USB printer/device arrival notifications.
//!
//! - Uses Windows `RegisterDeviceNotificationW` (`WM_DEVICECHANGE`) and `FindFirstPrinterChangeNotification`
//!   instead of polling loops.
//! - Active ONLY when AetherRS runs as the desktop (`SHELL_MODE == true`): in side-by-side and Apps-only modes,
//!   Windows' own notifications and printer tray icon handle this so nothing appears twice.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DEVICE_NOTIFY_WINDOW_HANDLE, DEV_BROADCAST_DEVICEINTERFACE_W, DestroyMenu, HDEVNOTIFY,
    MF_GRAYED, MF_SEPARATOR, MF_STRING, RegisterDeviceNotificationW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, UnregisterDeviceNotification,
};
use aether_shell_rt::ids::WM_W12_PRINTER_UPD;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{DIR, SHELL_MODE};
use aether_shell_rt::theme::LIGHT;
use aether_shell_rt::win::MSG;

/// Active queued print jobs across all printers (updated event-driven by the spooler watcher).
static JOBS: AtomicU32 = AtomicU32::new(0);
/// True when any printer currently reports a problem (out of paper, jam, offline while printing, etc.).
static PROBLEM: AtomicBool = AtomicBool::new(false);

static WATCH_STARTED: AtomicBool = AtomicBool::new(false);
static SLEEP_HELD: AtomicBool = AtomicBool::new(false);
static KNOWN_USB: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static DEV_NOTIF_USB: SyncCell<Cell<isize>> = SyncCell::new(Cell::new(0));
static DEV_NOTIF_PRN: SyncCell<Cell<isize>> = SyncCell::new(Cell::new(0));

/// GUID_DEVINTERFACE_USB_DEVICE (`A5DCBF10-6530-11D2-901F-00C04FB951ED`).
const GUID_USB_DEVICE: GUID = GUID::from_u128(0xA5DCBF10_6530_11D2_901F_00C04FB951ED);
/// GUID_DEVINTERFACE_PRINTER (`28D78FAD-5A12-11D1-AE5B-0000F803A8C2`).
const GUID_PRINTER_DEV: GUID = GUID::from_u128(0x28D78FAD_5A12_11D1_AE5B_0000F803A8C2);

const DBT_DEVTYP_DEVICEINTERFACE: u32 = 0x0000_0005;
const DBT_DEVNODES_CHANGED: u32 = 0x0007;

/// What the icon shows: documents that wait, and whether a printer needs attention.
pub fn state() -> (u32, bool) {
    (JOBS.load(Ordering::Relaxed), PROBLEM.load(Ordering::Relaxed))
}

/// Configured visibility of the taskbar printer icon: `"auto"` (default), `"always"`, `"off"`.
fn icon_mode() -> String {
    let st = crate::ini::IniStore::new();
    st.get("shell", "printericon")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "auto".into())
}

/// Whether the taskbar printer icon should be shown right now.
/// In side-by-side mode, Windows' own tray icon is used so it never appears twice.
pub fn should_show_icon() -> bool {
    if !SHELL_MODE.get() {
        return false;
    }
    match icon_mode().as_str() {
        "off" => false,
        "always" => true,
        _ => JOBS.load(Ordering::Relaxed) > 0 || PROBLEM.load(Ordering::Relaxed),
    }
}

/// Tooltip text for the taskbar printer icon.
pub fn tooltip() -> String {
    let (jobs, prob) = state();
    if prob && jobs > 0 {
        format!("Printers: {jobs} queued (needs attention)")
    } else if prob {
        "Printer needs attention".to_string()
    } else if jobs == 1 {
        "1 document printing".to_string()
    } else if jobs > 1 {
        format!("{jobs} documents in print queue")
    } else {
        "Printers & devices".to_string()
    }
}

/// Register event-driven device interface notifications + local print spooler watcher once the shell starts.
/// The spooler watcher also runs in side-by-side mode purely to prevent Windows sleep while printing (Q36),
/// while USB arrival notices and the taskbar printer icon stay active ONLY in `SHELL_MODE`.
pub fn start(msg_wnd: HWND) {
    if msg_wnd.0.is_null() {
        return;
    }
    if SHELL_MODE.get() {
        register_dev_iface(msg_wnd, GUID_USB_DEVICE, &DEV_NOTIF_USB);
        register_dev_iface(msg_wnd, GUID_PRINTER_DEV, &DEV_NOTIF_PRN);
    }

    if !WATCH_STARTED.swap(true, Ordering::SeqCst) {
        let hwnd_raw = msg_wnd.0 as isize;
        let shell_mode = SHELL_MODE.get();
        aether_core::background::aside("aether-usb-seed", move || {
            if shell_mode {
                let baseline: HashSet<String> = aether_shell_core::devices::printers::scan_present_usb_notables()
                    .into_iter()
                    .map(|(id, ..)| id)
                    .collect();
                if let Ok(mut g) = KNOWN_USB.lock() {
                    *g = Some(baseline);
                }
            }
            refresh_spool_state(hwnd_raw);
        });
        aether_shell_core::devices::printers::watch_spooler(move || {
            refresh_spool_state(hwnd_raw);
        });
    }
}

pub fn stop() {
    // The thread sees it within a minute.
    SLEEP_HELD.store(false, Ordering::SeqCst);
    for slot in [&DEV_NOTIF_USB, &DEV_NOTIF_PRN] {
        let raw = slot.get();
        if raw != 0 {
            slot.set(0);
            // SAFETY: handle returned by `RegisterDeviceNotificationW`.
            let _ = unsafe { UnregisterDeviceNotification(HDEVNOTIFY(raw as *mut std::ffi::c_void)) };
        }
    }
}

/// A job that makes no step for this long is stuck, whatever its status says.
const NO_STEP: std::time::Duration = std::time::Duration::from_secs(20 * 60);

/// Keeps the PC awake while something is really being printed. The request to stay awake belongs to a thread, so one
/// thread makes it, looks once a minute as long as the printing lasts, and gives it back.
fn stay_awake_for_printing() {
    use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
    if aether_shell_core::devices::printers::working().is_none() || SLEEP_HELD.swap(true, Ordering::SeqCst) {
        return;
    }
    let started = aether_core::background::aside("aether-print-awake", || {
        // SAFETY: a wish of this thread; it ends with the second call.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        crate::log::log("print: the PC stays awake while it prints");
        let mut last = (None, std::time::Instant::now());
        while SLEEP_HELD.load(Ordering::SeqCst) {
            let now = aether_shell_core::devices::printers::working();
            if now.is_none() || now == last.0 && last.1.elapsed() > NO_STEP {
                break;
            }
            if now != last.0 {
                last = (now, std::time::Instant::now());
            }
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
        // SAFETY: see above.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        SLEEP_HELD.store(false, Ordering::SeqCst);
        crate::log::log("print: the PC may sleep again");
    });
    if !started {
        SLEEP_HELD.store(false, Ordering::SeqCst);
    }
}

fn register_dev_iface(hwnd: HWND, guid: GUID, slot: &SyncCell<Cell<isize>>) {
    if slot.get() != 0 {
        return;
    }
    let mut filter = DEV_BROADCAST_DEVICEINTERFACE_W {
        dbcc_size: std::mem::size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
        dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE,
        dbcc_reserved: 0,
        dbcc_classguid: guid,
        dbcc_name: [0],
    };
    // SAFETY: `filter` has valid `dbcc_size` and lives for the call.
    if let Ok(h) = unsafe {
        RegisterDeviceNotificationW(
            HANDLE(hwnd.0),
            std::ptr::from_mut(&mut filter).cast(),
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )
    } {
        slot.set(h.0 as isize);
    }
}

fn refresh_spool_state(msg_hwnd: isize) {
    let (jobs, prob) = aether_shell_core::devices::printers::summary();
    if jobs > 0 {
        stay_awake_for_printing();
    }
    let old_jobs = JOBS.swap(jobs, Ordering::Relaxed);
    let old_prob = PROBLEM.swap(prob.is_some(), Ordering::Relaxed);
    if (old_jobs == 0) != (jobs == 0) || old_prob != prob.is_some() || old_jobs != jobs {
        // Trigger a lightweight taskbar refresh on the UI thread.
        // SAFETY: posting a registered harmless wake message to our shell message window.
        let _ = unsafe { PostMessageW(Some(HWND(msg_hwnd as *mut _)), WM_W12_PRINTER_UPD, WPARAM(0), LPARAM(0)) };
    }
}

/// Handle `WM_DEVICECHANGE` for non-volume USB/printer arrivals in `Only AetherRS` mode.
/// Deduplicates per device instance ID so notifications never stack for the same device.
pub fn on_device_change(ev: u32, lp: LPARAM) {
    if !SHELL_MODE.get() {
        return;
    }
    if ev != DBT_DEVICEARRIVAL && ev != DBT_DEVICEREMOVECOMPLETE && ev != DBT_DEVNODES_CHANGED {
        return;
    }
    let is_arrival = ev == DBT_DEVICEARRIVAL || ev == DBT_DEVNODES_CHANGED;
    if ev == DBT_DEVICEARRIVAL && lp.0 != 0 {
        // Skip plain storage volumes (already handled by `usb.rs`).
        let devtype = unsafe { (*(lp.0 as usize as *const DEV_BROADCAST_HDR)).dbch_devicetype };
        if devtype.0 == DBT_DEVTYP_VOLUME.0 {
            return;
        }
    }
    let msg_hwnd = MSG.get().0 as isize;
    aether_core::background::aside("aether-dev-arrive", move || {
        // Brief settle so Windows finishes creating the DevNode before we query its status.
        std::thread::sleep(std::time::Duration::from_millis(600));
        let now_list = aether_shell_core::devices::printers::scan_present_usb_notables();
        let now_ids: HashSet<String> = now_list.iter().map(|(id, ..)| id.clone()).collect();
        let mut arrived: Vec<(String, String, bool)> = Vec::new();
        if let Ok(mut g) = KNOWN_USB.lock() {
            let known = g.get_or_insert_with(HashSet::new);
            if is_arrival {
                for (id, name, needs_driver, _) in &now_list {
                    if !known.contains(id) {
                        arrived.push((id.clone(), name.clone(), *needs_driver));
                    }
                }
            }
            *known = now_ids;
        }
        refresh_spool_state(msg_hwnd);
        if arrived.is_empty() {
            return;
        }
        // Notify once for the newly connected device (replaces previous state; never stacked).
        let (id, name, needs_driver) = arrived.remove(0);
        if needs_driver {
            push_device_notif(
                &format!("AetherRS.Printer.Driver:{id}"),
                format!("{name}"),
                "Needs a driver — click to install".into(),
            );
        } else {
            push_device_notif(
                &format!("AetherRS.Printer.Ready:{name}"),
                format!("Setting up {name}…"),
                "Preparing device for use".into(),
            );
            std::thread::sleep(std::time::Duration::from_millis(2000));
            let after = aether_shell_core::devices::printers::scan_present_usb_notables();
            let still_missing = after.iter().find(|(i, ..)| i == &id).is_some_and(|(_, _, nd, _)| *nd);
            if still_missing {
                push_device_notif(
                    &format!("AetherRS.Printer.Driver:{id}"),
                    format!("{name}"),
                    "Needs a driver — click to install".into(),
                );
            } else {
                push_device_notif(
                    &format!("AetherRS.Printer.Ready:{name}"),
                    format!("{name} is ready to use"),
                    "Click for Test Page or Printers & devices settings".into(),
                );
            }
        }
    });
}

fn push_device_notif(aumid: &str, title: String, body: String) {
    crate::log::log(&format!("devices: {title} — {body}"));
    // SAFETY: only reads tick counter.
    let t = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    crate::shell::notifications::push_replacing_aumid(crate::shell::notch::NtNotif {
        app: "Printers & devices".into(),
        title,
        body,
        aumid: aumid.to_string(),
        t,
        ..Default::default()
    });
}

/// Handle a click on a printer/device notification card in the Notch or Notification Center.
pub fn on_notif_click(aumid: &str) -> bool {
    if aumid.starts_with("AetherRS.Printer.Driver:") {
        let exe = crate::log::exe_dir().join("aetheradmin.exe");
        return std::process::Command::new(exe).arg("--page=devices").spawn().is_ok();
    }
    if let Some(name) = aumid.strip_prefix("AetherRS.Printer.Ready:") {
        let mut pt = POINT::default();
        // SAFETY: reads current cursor position on UI thread.
        let _ = unsafe { GetCursorPos(&mut pt) };
        crate::app_frame::menu_theme(!LIGHT.get());
        if let Ok(m) = unsafe { CreatePopupMenu() } {
            let add = |text: &str, id: usize| {
                let w = to_wide_z(text);
                let _ = unsafe { AppendMenuW(m, MF_STRING, id, pcw(&w)) };
            };
            add(&crate::lang::tr("Print test page"), 1);
            add(&crate::lang::tr("Printers & devices settings"), 2);
            add(&crate::lang::tr("Devices & drivers"), 3);
            let owner = MSG.get();
            let _ = unsafe { SetForegroundWindow(owner) };
            let cmd = unsafe {
                TrackPopupMenu(m, TPM_LEFTALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), owner, None).0 as usize
            };
            let _ = unsafe { DestroyMenu(m) };
            match cmd {
                1 => {
                    let target = name.to_string();
                    printer_do(move || aether_shell_core::devices::printers::print_test_page(&target));
                }
                2 => {
                    let exe = crate::log::exe_dir().join("aethersettings.exe");
                    let _ = std::process::Command::new(exe).arg("--page=printers").spawn();
                }
                3 => {
                    let exe = crate::log::exe_dir().join("aetheradmin.exe");
                    let _ = std::process::Command::new(exe).arg("--page=devices").spawn();
                }
                _ => {}
            }
            return true;
        }
        let exe = crate::log::exe_dir().join("aethersettings.exe");
        return std::process::Command::new(exe).arg("--page=printers").spawn().is_ok();
    }
    let exe = crate::log::exe_dir().join("aethersettings.exe");
    std::process::Command::new(exe).arg("--page=printers").spawn().is_ok()
}

/// What the menu shows. Reading it asks the printers, and a network printer that is off can take seconds.
struct MenuData {
    at: (i32, i32),
    right_click: bool,
    asked: std::time::Instant,
    printers: Vec<aether_shell_core::devices::printers::PrinterInfo>,
    /// The jobs of the printer with this index.
    jobs: Vec<(usize, Vec<aether_shell_core::devices::printers::PrintJob>)>,
}

static MENU_DATA: aether_core::sync::MsgQueue<MenuData> = aether_core::sync::MsgQueue::new();
static MENU_BUSY: AtomicBool = AtomicBool::new(false);
/// `wParam` of `WM_W12_PRINTER_UPD`: the menu can be shown.
const MENU_READY: usize = 1;

fn wants_attention(p: &aether_shell_core::devices::printers::PrinterInfo) -> bool {
    p.jobs > 0 || p.has_problem || p.is_paused
}

/// Left-click or right-click menu on the taskbar printer icon. It opens as soon as the printers have answered.
pub fn menu(ax: i32, ay: i32, right_click: bool) {
    if MENU_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let asked = std::time::Instant::now();
    let started = aether_core::background::aside("aether-print-menu", move || {
        let printers = aether_shell_core::devices::printers::list_printers();
        let jobs = if right_click {
            Vec::new()
        } else {
            let busy = printers.iter().enumerate().filter(|(_, p)| wants_attention(p)).take(4);
            busy.map(|(i, p)| (i, aether_shell_core::devices::printers::list_jobs(&p.name))).collect()
        };
        let data = MenuData { at: (ax, ay), right_click, asked, printers, jobs };
        let _ = MENU_DATA.post(MSG.get(), WM_W12_PRINTER_UPD, MENU_READY, data);
        MENU_BUSY.store(false, Ordering::SeqCst);
    });
    if !started {
        MENU_BUSY.store(false, Ordering::SeqCst);
    }
}

/// `WM_W12_PRINTER_UPD` (UI thread). False: only the icon has changed.
pub fn on_update(wp: WPARAM) -> bool {
    if wp.0 != MENU_READY {
        return false;
    }
    for data in MENU_DATA.drain() {
        // A menu that opens long after the click would be in the way of something else.
        if data.asked.elapsed().as_secs() < 5 {
            show_menu(&data);
        } else {
            crate::shell::toast::hk_toast("The printer takes long to answer. Please try again", 0xE749);
        }
    }
    true
}

/// A command to a printer, away from the UI thread.
fn printer_do(work: impl FnOnce() -> Result<(), String> + Send + 'static) {
    let msg = MSG.get().0 as isize;
    aether_core::background::aside("aether-print-do", move || {
        if let Err(e) = work() {
            log(&format!("printer: refused: {e}"));
            crate::shell::toast::toast_from_thread(crate::lang::tr("The printer did not accept this").into_owned(), 0xE749);
        }
        refresh_spool_state(msg);
    });
}

fn show_menu(data: &MenuData) {
    let (ax, ay) = data.at;
    let (printers, right_click) = (&data.printers, data.right_click);
    crate::app_frame::menu_theme(!LIGHT.get());
    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return };

    const CMD_SETTINGS: usize = 10;
    const CMD_DRIVERS: usize = 11;
    const CMD_TEST_BASE: usize = 100;
    const CMD_PAUSE_BASE: usize = 200;
    const CMD_PURGE_BASE: usize = 300;
    const CMD_CANCEL_JOB_BASE: usize = 1000;

    let mut job_actions: Vec<(String, u32)> = Vec::new();
    let add = |text: &str, id: usize, enabled: bool| {
        let w = to_wide_z(text);
        let flags = if enabled { MF_STRING } else { MF_STRING | MF_GRAYED };
        let _ = unsafe { AppendMenuW(m, flags, id, pcw(&w)) };
    };
    let sep = || {
        let _ = unsafe { AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    };

    if right_click {
        add(&crate::lang::tr("Printers & devices settings"), CMD_SETTINGS, true);
        if let Some((idx, p)) = printers.iter().enumerate().find(|(_, p)| p.is_default).or_else(|| printers.iter().enumerate().next()) {
            add(&format!("{}: {}", crate::lang::tr("Print test page"), p.name), CMD_TEST_BASE + idx, true);
        }
        sep();
        add(&crate::lang::tr("Devices & drivers"), CMD_DRIVERS, true);
    } else {
        if data.jobs.is_empty() {
            add(&crate::lang::tr("No active print jobs"), 0, false);
        } else {
            for (idx, jobs) in &data.jobs {
                let p = &printers[*idx];
                let head = format!("{} — {} ({})", p.name, crate::lang::tr(p.status_text), p.jobs);
                add(&head, 0, false);
                for j in jobs.iter().take(5) {
                    let jid = CMD_CANCEL_JOB_BASE + job_actions.len();
                    job_actions.push((p.name.clone(), j.id));
                    let lbl = format!("  {} {} ({})", crate::lang::tr("Cancel"), j.document, crate::lang::tr(j.status_text));
                    add(&lbl, jid, true);
                }
                let pause_lbl = if p.is_paused {
                    format!("  {}", crate::lang::tr("Resume printing"))
                } else {
                    format!("  {}", crate::lang::tr("Pause printing"))
                };
                add(&pause_lbl, CMD_PAUSE_BASE + *idx, true);
                if p.jobs > 0 {
                    add(&format!("  {}", crate::lang::tr("Cancel all documents")), CMD_PURGE_BASE + *idx, true);
                }
                sep();
            }
        }
        add(&crate::lang::tr("Printers & devices settings"), CMD_SETTINGS, true);
        add(&crate::lang::tr("Devices & drivers"), CMD_DRIVERS, true);
    }

    let owner = MSG.get();
    let _ = unsafe { SetForegroundWindow(owner) };
    let cmd = unsafe {
        TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN, ax, ay, Some(0), owner, None)
    }
    .0 as usize;
    let _ = unsafe { DestroyMenu(m) };

    match cmd {
        0 => {}
        CMD_SETTINGS => crate::shell::open::open_aether_settings(Some("--page=printers")),
        CMD_DRIVERS => {
            let exe = format!("{}\\aetheradmin.exe", DIR.borrow());
            crate::shell::open::start_aside(&exe, Some("--page=devices".into()), None);
        }
        c if (CMD_TEST_BASE..CMD_PAUSE_BASE).contains(&c) => {
            if let Some(p) = printers.get(c - CMD_TEST_BASE) {
                let name = p.name.clone();
                printer_do(move || aether_shell_core::devices::printers::print_test_page(&name));
            }
        }
        c if (CMD_PAUSE_BASE..CMD_PURGE_BASE).contains(&c) => {
            if let Some(p) = printers.get(c - CMD_PAUSE_BASE) {
                let (name, pause) = (p.name.clone(), !p.is_paused);
                printer_do(move || aether_shell_core::devices::printers::pause_printer(&name, pause));
            }
        }
        c if (CMD_PURGE_BASE..CMD_CANCEL_JOB_BASE).contains(&c) => {
            if let Some(p) = printers.get(c - CMD_PURGE_BASE) {
                let name = p.name.clone();
                printer_do(move || aether_shell_core::devices::printers::purge_printer(&name));
            }
        }
        c if c >= CMD_CANCEL_JOB_BASE => {
            if let Some((name, id)) = job_actions.get(c - CMD_CANCEL_JOB_BASE).cloned() {
                printer_do(move || aether_shell_core::devices::printers::control_job(&name, id, aether_shell_core::devices::printers::JobCmd::Cancel));
            }
        }
        _ => {}
    }
}
