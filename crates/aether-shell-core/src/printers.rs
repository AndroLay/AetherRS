//! Printers, mini printers, 3D printer USB bridges, slicer detection, and unified USB/Wi-Fi/Bluetooth discovery.
//!
//! Uses Windows' native Spooler API (`winspool.drv`), SetupAPI (`SetupDi*`), and lightweight UDP mDNS queries
//! with zero external runtime dependencies. Never adds a network printer or installs a driver without explicit
//! user action, and never prints a test page unless requested.

use aether_core::few::SortFew;
use std::ffi::c_void;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_Status, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
    SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceRegistryPropertyW, CM_DEVNODE_STATUS_FLAGS, CM_PROB, CR_SUCCESS,
    DIGCF_ALLCLASSES, DIGCF_PRESENT, SPDRP_CLASS, SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME, SPDRP_HARDWAREID, SPDRP_MFG,
    SP_DEVINFO_DATA,
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::wide::{pcw, to_wide_z};

/// Minimal Bluetooth device descriptor used by printer discovery without coupling to shell Quick Settings.
#[derive(Clone, Debug)]
pub struct BtDeviceLite {
    pub name: String,
    pub address: u64,
    pub cod: u32,
    pub connected: bool,
    pub remembered: bool,
}

static BT_DEVICES_HOOK: std::sync::OnceLock<fn() -> Vec<BtDeviceLite>> = std::sync::OnceLock::new();

/// Register a Bluetooth device enumeration callback (wired by shell / Settings at startup).
pub fn set_bt_devices_hook(f: fn() -> Vec<BtDeviceLite>) {
    let _ = BT_DEVICES_HOOK.set(f);
}

// ---- Win32 Spooler FFI (`winspool.drv`) ----

const PRINTER_ENUM_LOCAL: u32 = 0x0000_0002;
const PRINTER_ENUM_CONNECTIONS: u32 = 0x0000_0004;

const PRINTER_ATTRIBUTE_WORK_OFFLINE: u32 = 0x0000_0400;

const PRINTER_STATUS_PAUSED: u32 = 0x0000_0001;
const PRINTER_STATUS_ERROR: u32 = 0x0000_0002;
const PRINTER_STATUS_PAPER_JAM: u32 = 0x0000_0008;
const PRINTER_STATUS_PAPER_OUT: u32 = 0x0000_0010;
const PRINTER_STATUS_PAPER_PROBLEM: u32 = 0x0000_0040;
const PRINTER_STATUS_OFFLINE: u32 = 0x0000_0080;
const PRINTER_STATUS_PRINTING: u32 = 0x0000_0400;
const PRINTER_STATUS_OUTPUT_BIN_FULL: u32 = 0x0000_0800;
const PRINTER_STATUS_NOT_AVAILABLE: u32 = 0x0000_1000;
const PRINTER_STATUS_TONER_LOW: u32 = 0x0002_0000;
const PRINTER_STATUS_NO_TONER: u32 = 0x0004_0000;
const PRINTER_STATUS_USER_INTERVENTION: u32 = 0x0010_0000;
const PRINTER_STATUS_OUT_OF_MEMORY: u32 = 0x0020_0000;
const PRINTER_STATUS_DOOR_OPEN: u32 = 0x0040_0000;

const PRINTER_CONTROL_PAUSE: u32 = 1;
const PRINTER_CONTROL_RESUME: u32 = 2;
const PRINTER_CONTROL_PURGE: u32 = 3;

const JOB_CONTROL_PAUSE: u32 = 1;
const JOB_CONTROL_RESUME: u32 = 2;
const JOB_CONTROL_CANCEL: u32 = 3;
const JOB_CONTROL_RESTART: u32 = 4;

const JOB_STATUS_PAUSED: u32 = 0x0000_0001;
const JOB_STATUS_ERROR: u32 = 0x0000_0002;
const JOB_STATUS_DELETING: u32 = 0x0000_0004;
const JOB_STATUS_SPOOLING: u32 = 0x0000_0008;
const JOB_STATUS_PRINTING: u32 = 0x0000_0010;
const JOB_STATUS_OFFLINE: u32 = 0x0000_0020;
const JOB_STATUS_PAPEROUT: u32 = 0x0000_0040;
const JOB_STATUS_PRINTED: u32 = 0x0000_0080;
const JOB_STATUS_BLOCKED_DEVQ: u32 = 0x0000_0200;
const JOB_STATUS_USER_INTERVENTION: u32 = 0x0000_0400;

const PRINTER_ACCESS_ADMINISTER: u32 = 0x0000_0004;
const PRINTER_ACCESS_USE: u32 = 0x0000_0008;
const STANDARD_RIGHTS_REQUIRED: u32 = 0x000F_0000;
const PRINTER_ALL_ACCESS: u32 = STANDARD_RIGHTS_REQUIRED | PRINTER_ACCESS_ADMINISTER | PRINTER_ACCESS_USE;

const PRINTER_CHANGE_ADD_PRINTER: u32 = 0x0000_0001;
const PRINTER_CHANGE_SET_PRINTER: u32 = 0x0000_0002;
const PRINTER_CHANGE_DELETE_PRINTER: u32 = 0x0000_0004;
const PRINTER_CHANGE_ADD_JOB: u32 = 0x0000_0100;
const PRINTER_CHANGE_SET_JOB: u32 = 0x0000_0200;
const PRINTER_CHANGE_DELETE_JOB: u32 = 0x0000_0400;
const PRINTER_CHANGE_WRITE_JOB: u32 = 0x0000_0800;
const PRINTER_CHANGE_WATCH_ALL: u32 = PRINTER_CHANGE_ADD_PRINTER
    | PRINTER_CHANGE_SET_PRINTER
    | PRINTER_CHANGE_DELETE_PRINTER
    | PRINTER_CHANGE_ADD_JOB
    | PRINTER_CHANGE_SET_JOB
    | PRINTER_CHANGE_DELETE_JOB
    | PRINTER_CHANGE_WRITE_JOB;

const FORM_USER: u32 = 0x0000_0000;

#[repr(C)]
struct PrinterInfo2W {
    p_server_name: *mut u16,
    p_printer_name: *mut u16,
    p_share_name: *mut u16,
    p_port_name: *mut u16,
    p_driver_name: *mut u16,
    p_comment: *mut u16,
    p_location: *mut u16,
    p_dev_mode: *mut c_void,
    p_sep_file: *mut u16,
    p_print_processor: *mut u16,
    p_datatype: *mut u16,
    p_parameters: *mut u16,
    p_security_descriptor: *mut c_void,
    attributes: u32,
    priority: u32,
    default_priority: u32,
    start_time: u32,
    until_time: u32,
    status: u32,
    c_jobs: u32,
    average_ppm: u32,
}

#[repr(C)]
struct JobInfo2W {
    job_id: u32,
    p_printer_name: *mut u16,
    p_machine_name: *mut u16,
    p_user_name: *mut u16,
    p_document: *mut u16,
    p_notify_name: *mut u16,
    p_datatype: *mut u16,
    p_print_processor: *mut u16,
    p_parameters: *mut u16,
    p_driver_name: *mut u16,
    p_dev_mode: *mut c_void,
    p_status: *mut u16,
    p_security_descriptor: *mut c_void,
    status: u32,
    priority: u32,
    position: u32,
    start_time: u32,
    until_time: u32,
    total_pages: u32,
    size: u32,
    submitted: [u16; 8],
    time: u32,
    pages_printed: u32,
}

#[repr(C)]
struct PrinterDefaultsW {
    p_datatype: *mut u16,
    p_dev_mode: *mut c_void,
    desired_access: u32,
}

#[repr(C)]
struct SizeL {
    cx: i32,
    cy: i32,
}

#[repr(C)]
struct RectL {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct FormInfo1W {
    flags: u32,
    p_name: *mut u16,
    size: SizeL,
    imageable_area: RectL,
}

#[link(name = "winspool")]
extern "system" {
    fn EnumPrintersW(
        flags: u32,
        name: *const u16,
        level: u32,
        p_printer_enum: *mut u8,
        cb_buf: u32,
        pcb_needed: *mut u32,
        pc_returned: *mut u32,
    ) -> i32;
    fn GetDefaultPrinterW(buf: *mut u16, cch: *mut u32) -> i32;
    fn SetDefaultPrinterW(name: *const u16) -> i32;
    fn OpenPrinterW(name: *const u16, ph_printer: *mut *mut c_void, p_default: *mut PrinterDefaultsW) -> i32;
    fn ClosePrinter(h_printer: *mut c_void) -> i32;
    fn EnumJobsW(
        h_printer: *mut c_void,
        first_job: u32,
        no_jobs: u32,
        level: u32,
        p_job: *mut u8,
        cb_buf: u32,
        pcb_needed: *mut u32,
        pc_returned: *mut u32,
    ) -> i32;
    fn SetPrinterW(h_printer: *mut c_void, level: u32, p_printer: *mut u8, command: u32) -> i32;
    fn SetJobW(h_printer: *mut c_void, job_id: u32, level: u32, p_job: *mut u8, command: u32) -> i32;
    fn AddFormW(h_printer: *mut c_void, level: u32, p_form: *mut u8) -> i32;
    fn FindFirstPrinterChangeNotification(
        h_printer: *mut c_void,
        fdw_filter: u32,
        fdw_options: u32,
        p_printer_notify_options: *mut c_void,
    ) -> *mut c_void;
    fn FindNextPrinterChangeNotification(
        h_change: *mut c_void,
        pdw_change: *mut u32,
        p_printer_notify_options: *mut c_void,
        pp_printer_notify_info: *mut *mut c_void,
    ) -> i32;
    fn FindClosePrinterChangeNotification(h_change: *mut c_void) -> i32;
}

unsafe fn ptr_wide(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while len < 512 && *p.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
}

struct SpoolHandle(*mut c_void);
impl Drop for SpoolHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: handle returned by `OpenPrinterW`.
            unsafe { ClosePrinter(self.0) };
        }
    }
}

fn open_printer(name: Option<&str>, admin: bool) -> Option<SpoolHandle> {
    let nw = name.map(to_wide_z);
    let ptr = nw.as_ref().map_or(std::ptr::null(), |w| w.as_ptr());
    let mut defs = PrinterDefaultsW {
        p_datatype: std::ptr::null_mut(),
        p_dev_mode: std::ptr::null_mut(),
        desired_access: if admin { PRINTER_ALL_ACCESS } else { PRINTER_ACCESS_USE },
    };
    let mut h: *mut c_void = std::ptr::null_mut();
    // SAFETY: pointers live for the duration of the call; `h` is closed in `SpoolHandle::drop`.
    let ok = unsafe { OpenPrinterW(ptr, &mut h, if admin { &mut defs } else { std::ptr::null_mut() }) };
    if ok != 0 && !h.is_null() {
        Some(SpoolHandle(h))
    } else if admin {
        // Fallback to standard access if the user lacks full spooler admin rights on a shared printer.
        let ok2 = unsafe { OpenPrinterW(ptr, &mut h, std::ptr::null_mut()) };
        (ok2 != 0 && !h.is_null()).then_some(SpoolHandle(h))
    } else {
        None
    }
}

/// Plain-language status for a Windows printer (`(message, has_problem)`).
pub fn status_explain(status: u32, attrs: u32) -> (&'static str, bool) {
    if (status & PRINTER_STATUS_PAPER_JAM) != 0 {
        return ("Paper jam", true);
    }
    if (status & PRINTER_STATUS_PAPER_OUT) != 0 {
        return ("Out of paper", true);
    }
    if (status & PRINTER_STATUS_PAPER_PROBLEM) != 0 {
        return ("Paper problem — check the tray", true);
    }
    if (status & PRINTER_STATUS_DOOR_OPEN) != 0 {
        return ("Cover or door is open", true);
    }
    if (status & PRINTER_STATUS_NO_TONER) != 0 {
        return ("Out of ink or toner", true);
    }
    if (status & PRINTER_STATUS_OUTPUT_BIN_FULL) != 0 {
        return ("Output tray is full", true);
    }
    if (status & PRINTER_STATUS_OUT_OF_MEMORY) != 0 {
        return ("Printer memory is full", true);
    }
    if (status & PRINTER_STATUS_ERROR) != 0 || (status & PRINTER_STATUS_USER_INTERVENTION) != 0 {
        return ("Needs attention — check the printer", true);
    }
    if (status & (PRINTER_STATUS_OFFLINE | PRINTER_STATUS_NOT_AVAILABLE)) != 0
        || (attrs & PRINTER_ATTRIBUTE_WORK_OFFLINE) != 0
    {
        return ("Offline — check power, cable, or Wi-Fi", true);
    }
    if (status & PRINTER_STATUS_PAUSED) != 0 {
        return ("Paused", false);
    }
    if (status & PRINTER_STATUS_TONER_LOW) != 0 {
        return ("Ink or toner is low", false);
    }
    if (status & PRINTER_STATUS_PRINTING) != 0 {
        return ("Printing", false);
    }
    ("Ready", false)
}

/// Plain-language job status.
pub fn job_status_explain(status: u32) -> &'static str {
    if (status & JOB_STATUS_PAPEROUT) != 0 {
        "Out of paper"
    } else if (status & JOB_STATUS_OFFLINE) != 0 {
        "Printer offline"
    } else if (status & (JOB_STATUS_ERROR | JOB_STATUS_BLOCKED_DEVQ | JOB_STATUS_USER_INTERVENTION)) != 0 {
        "Needs attention"
    } else if (status & JOB_STATUS_DELETING) != 0 {
        "Cancelling…"
    } else if (status & JOB_STATUS_PAUSED) != 0 {
        "Paused"
    } else if (status & JOB_STATUS_PRINTING) != 0 {
        "Printing"
    } else if (status & JOB_STATUS_SPOOLING) != 0 {
        "Preparing…"
    } else if (status & JOB_STATUS_PRINTED) != 0 {
        "Done"
    } else {
        "Queued"
    }
}

/// True for pocket/instant photo printers that manufacturers lock to mobile apps rather than Windows printing.
pub fn is_mobile_only_photo_printer(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    [
        "instax mini link",
        "instax square link",
        "instax link wide",
        "hp sprocket",
        "canon ivy",
        "canon zoemini",
        "polaroid hi-print",
        "polaroid zip",
        "mi pocket photo",
        "xiaomi pocket photo",
    ]
    .iter()
    .any(|k| l.contains(k))
}

/// True when a printer name or driver suggests a thermal receipt, label, or mini printer.
pub fn is_mini_printer(name: &str, driver: &str) -> bool {
    let n = format!("{} {}", name.to_ascii_lowercase(), driver.to_ascii_lowercase());
    [
        "pos-58", "pos58", "pos-80", "pos80", "58mm", "80mm", "xp-58", "xp-80", "xprinter", "thermal",
        "receipt", "rpp", "bixolon", "star tsp", "epson tm-", "zebra", "zd2", "zd4", "gk420", "dymo",
        "brother ql-", "munbyn", "phomemo", "niimbot", "peripage", "label",
    ]
    .iter()
    .any(|k| n.contains(k))
}

#[derive(Clone, Debug)]
pub struct PrinterInfo {
    pub name: String,
    pub port: String,
    pub driver: String,
    pub location: String,
    pub status: u32,
    pub attributes: u32,
    pub jobs: u32,
    pub is_default: bool,
    pub status_text: &'static str,
    pub has_problem: bool,
    pub is_paused: bool,
    pub is_mini: bool,
    pub mobile_only: bool,
}

#[derive(Clone, Debug)]
pub struct PrintJob {
    pub id: u32,
    pub document: String,
    pub user: String,
    pub status: u32,
    pub status_text: &'static str,
    pub pages_printed: u32,
    pub total_pages: u32,
    pub size_bytes: u32,
    pub paused: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum JobCmd {
    Pause,
    Resume,
    Cancel,
    Restart,
}

/// Built-in custom paper presets for mini/thermal/label/photo printers (zero clipped margins).
#[derive(Clone, Copy)]
pub struct PaperPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub form_name: &'static str,
    pub width_mm: f32,
    pub height_mm: f32,
}

pub const MINI_PAPER_PRESETS: &[PaperPreset] = &[
    PaperPreset { id: "58mm", label: "58 mm receipt", form_name: "AetherRS 58mm Receipt", width_mm: 58.0, height_mm: 297.0 },
    PaperPreset { id: "80mm", label: "80 mm receipt", form_name: "AetherRS 80mm Receipt", width_mm: 80.0, height_mm: 297.0 },
    PaperPreset { id: "label100", label: "100×150 mm label", form_name: "AetherRS Label 100x150mm", width_mm: 100.0, height_mm: 150.0 },
    PaperPreset { id: "photo4x6", label: "4×6 in photo", form_name: "AetherRS Photo 4x6in", width_mm: 101.6, height_mm: 152.4 },
];

pub fn default_printer_name() -> String {
    let mut len = 0u32;
    // SAFETY: size query.
    unsafe { GetDefaultPrinterW(std::ptr::null_mut(), &mut len) };
    if len == 0 || len > 512 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize];
    // SAFETY: `buf` matches `len`.
    let ok = unsafe { GetDefaultPrinterW(buf.as_mut_ptr(), &mut len) };
    if ok == 0 {
        return String::new();
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Enumerate installed local and network printers with live status and queue counts.
pub fn list_printers() -> Vec<PrinterInfo> {
    let def = default_printer_name();
    let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    let (mut needed, mut returned) = (0u32, 0u32);
    // SAFETY: buffer size query.
    unsafe { EnumPrintersW(flags, std::ptr::null(), 2, std::ptr::null_mut(), 0, &mut needed, &mut returned) };
    if needed == 0 || needed > 2 * 1024 * 1024 {
        return Vec::new();
    }
    let mut buf = vec![0u8; needed as usize];
    // SAFETY: `buf` holds `needed` bytes.
    let ok = unsafe { EnumPrintersW(flags, std::ptr::null(), 2, buf.as_mut_ptr(), needed, &mut needed, &mut returned) };
    if ok == 0 || returned == 0 {
        return Vec::new();
    }
    let ptr = buf.as_ptr() as *const PrinterInfo2W;
    let mut out = Vec::with_capacity(returned as usize);
    for i in 0..(returned as usize).min(128) {
        // SAFETY: `returned` structs are guaranteed valid inside `buf`.
        let info = unsafe { &*ptr.add(i) };
        let name = unsafe { ptr_wide(info.p_printer_name) };
        if name.is_empty() {
            continue;
        }
        let port = unsafe { ptr_wide(info.p_port_name) };
        let driver = unsafe { ptr_wide(info.p_driver_name) };
        let location = unsafe { ptr_wide(info.p_location) };
        let (status_text, has_problem) = status_explain(info.status, info.attributes);
        let is_default = !def.is_empty() && name.eq_ignore_ascii_case(&def);
        let is_mini = is_mini_printer(&name, &driver);
        let mobile_only = is_mobile_only_photo_printer(&name);
        out.push(PrinterInfo {
            name,
            port,
            driver,
            location,
            status: info.status,
            attributes: info.attributes,
            jobs: info.c_jobs,
            is_default,
            status_text,
            has_problem,
            is_paused: (info.status & PRINTER_STATUS_PAUSED) != 0,
            is_mini,
            mobile_only,
        });
    }
    // Problems and active queues first, then default printer, then alphabetical.
    out.sort_few_by(|a, b| {
        b.has_problem
            .cmp(&a.has_problem)
            .then_with(|| (b.jobs > 0).cmp(&(a.jobs > 0)))
            .then_with(|| b.is_default.cmp(&a.is_default))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    out
}

/// Total queued jobs across all printers and the first active problem message (if any).
pub fn summary() -> (u32, Option<(String, &'static str)>) {
    let printers = list_printers();
    let jobs: u32 = printers.iter().map(|p| p.jobs).sum();
    let problem = printers
        .iter()
        .find(|p| p.has_problem && (p.jobs > 0 || (p.status & (PRINTER_STATUS_PAPER_JAM | PRINTER_STATUS_PAPER_OUT | PRINTER_STATUS_DOOR_OPEN | PRINTER_STATUS_ERROR | PRINTER_STATUS_NO_TONER)) != 0))
        .map(|p| (p.name.clone(), p.status_text));
    (jobs, problem)
}

/// Anything in a print queue, also what waits or is paused: Windows should not restart for an update then.
pub fn has_active_print_jobs() -> bool {
    list_printers().iter().any(|p| p.jobs > 0)
}

/// The jobs that are really being printed or prepared, as a number that changes with every step they make. None = there
/// are none: paused, failed, and waiting for a printer that is off does not count.
pub fn working() -> Option<u64> {
    use std::hash::{Hash, Hasher};
    const STUCK: u32 = JOB_STATUS_PAUSED | JOB_STATUS_ERROR | JOB_STATUS_DELETING | JOB_STATUS_OFFLINE | JOB_STATUS_PAPEROUT | JOB_STATUS_BLOCKED_DEVQ | JOB_STATUS_USER_INTERVENTION;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut any = false;
    for p in list_printers().iter().filter(|p| p.jobs > 0 && !p.has_problem) {
        for j in list_jobs(&p.name).iter().filter(|j| j.status & STUCK == 0 && j.status & (JOB_STATUS_PRINTING | JOB_STATUS_SPOOLING) != 0) {
            (&p.name, j.id, j.status, j.pages_printed, j.total_pages, j.size_bytes).hash(&mut h);
            any = true;
        }
    }
    any.then(|| h.finish())
}

pub fn list_jobs(printer_name: &str) -> Vec<PrintJob> {
    let Some(h) = open_printer(Some(printer_name), false) else { return Vec::new() };
    let (mut needed, mut returned) = (0u32, 0u32);
    // SAFETY: size query on valid spooler handle.
    unsafe { EnumJobsW(h.0, 0, 64, 2, std::ptr::null_mut(), 0, &mut needed, &mut returned) };
    if needed == 0 || needed > 2 * 1024 * 1024 {
        return Vec::new();
    }
    let mut buf = vec![0u8; needed as usize];
    // SAFETY: `buf` holds `needed` bytes.
    let ok = unsafe { EnumJobsW(h.0, 0, 64, 2, buf.as_mut_ptr(), needed, &mut needed, &mut returned) };
    if ok == 0 || returned == 0 {
        return Vec::new();
    }
    let ptr = buf.as_ptr() as *const JobInfo2W;
    let mut out = Vec::with_capacity(returned as usize);
    for i in 0..(returned as usize).min(64) {
        let j = unsafe { &*ptr.add(i) };
        let doc = unsafe { ptr_wide(j.p_document) };
        let user = unsafe { ptr_wide(j.p_user_name) };
        out.push(PrintJob {
            id: j.job_id,
            document: if doc.is_empty() { format!("Document #{}", j.job_id) } else { doc },
            user,
            status: j.status,
            status_text: job_status_explain(j.status),
            pages_printed: j.pages_printed,
            total_pages: j.total_pages,
            size_bytes: j.size,
            paused: (j.status & JOB_STATUS_PAUSED) != 0,
        });
    }
    out
}

pub fn set_default(printer_name: &str) -> Result<(), String> {
    let w = to_wide_z(printer_name);
    // SAFETY: NUL-terminated wide string.
    if unsafe { SetDefaultPrinterW(w.as_ptr()) } != 0 {
        Ok(())
    } else {
        Err("Could not set default printer".into())
    }
}

pub fn pause_printer(printer_name: &str, pause: bool) -> Result<(), String> {
    let h = open_printer(Some(printer_name), true).ok_or_else(|| "Could not open printer".to_string())?;
    let cmd = if pause { PRINTER_CONTROL_PAUSE } else { PRINTER_CONTROL_RESUME };
    // SAFETY: valid printer handle with command-only call (`level = 0`, `p_printer = null`).
    if unsafe { SetPrinterW(h.0, 0, std::ptr::null_mut(), cmd) } != 0 {
        Ok(())
    } else {
        Err("Windows did not allow changing this queue (try as administrator)".into())
    }
}

pub fn purge_printer(printer_name: &str) -> Result<(), String> {
    let h = open_printer(Some(printer_name), true).ok_or_else(|| "Could not open printer".to_string())?;
    // SAFETY: valid printer handle with command-only call.
    if unsafe { SetPrinterW(h.0, 0, std::ptr::null_mut(), PRINTER_CONTROL_PURGE) } != 0 {
        Ok(())
    } else {
        Err("Windows did not allow clearing this queue".into())
    }
}

pub fn control_job(printer_name: &str, job_id: u32, cmd: JobCmd) -> Result<(), String> {
    let h = open_printer(Some(printer_name), true).ok_or_else(|| "Could not open printer".to_string())?;
    let code = match cmd {
        JobCmd::Pause => JOB_CONTROL_PAUSE,
        JobCmd::Resume => JOB_CONTROL_RESUME,
        JobCmd::Cancel => JOB_CONTROL_CANCEL,
        JobCmd::Restart => JOB_CONTROL_RESTART,
    };
    // SAFETY: valid printer handle and job id.
    if unsafe { SetJobW(h.0, job_id, 0, std::ptr::null_mut(), code) } != 0 {
        Ok(())
    } else {
        Err("Could not change this print job".into())
    }
}

/// Register a custom paper size (e.g. 58 mm or 80 mm receipt, label, pocket photo) in micrometers with zero margin crop.
pub fn add_custom_form(printer_name: &str, form_name: &str, width_mm: f32, height_mm: f32) -> Result<(), String> {
    let h = open_printer(Some(printer_name), true).ok_or_else(|| "Could not open printer".to_string())?;
    let mut name_w = to_wide_z(form_name);
    let w_um = (width_mm.clamp(15.0, 5000.0) * 1000.0).round() as i32;
    let h_um = (height_mm.clamp(15.0, 15000.0) * 1000.0).round() as i32;
    let mut form = FormInfo1W {
        flags: FORM_USER,
        p_name: name_w.as_mut_ptr(),
        size: SizeL { cx: w_um, cy: h_um },
        imageable_area: RectL { left: 0, top: 0, right: w_um, bottom: h_um },
    };
    // SAFETY: `form` and `name_w` live for the call.
    if unsafe { AddFormW(h.0, 1, std::ptr::from_mut(&mut form).cast()) } != 0 {
        Ok(())
    } else {
        Err("Paper size already exists or requires administrator rights".into())
    }
}

/// Run a `printui.dll` action (`PrintUIEntry`). Works cleanly without `explorer.exe`.
fn run_printui(args: &str) -> Result<(), String> {
    let exe = to_wide_z("rundll32.exe");
    let params = to_wide_z(&format!("printui.dll,PrintUIEntry {args}"));
    // SAFETY: NUL-terminated wide strings.
    let r = unsafe { ShellExecuteW(None, PCWSTR::null(), pcw(&exe), pcw(&params), PCWSTR::null(), SW_SHOWNORMAL) };
    if r.0 as usize > 32 {
        Ok(())
    } else {
        Err("Could not open Windows Print UI".into())
    }
}

pub fn print_test_page(printer_name: &str) -> Result<(), String> {
    let safe = printer_name.replace('"', "");
    run_printui(&format!("/k /n \"{safe}\""))
}

pub fn open_preferences(printer_name: &str) -> Result<(), String> {
    let safe = printer_name.replace('"', "");
    run_printui(&format!("/e /n \"{safe}\""))
}

pub fn open_properties(printer_name: &str) -> Result<(), String> {
    let safe = printer_name.replace('"', "");
    run_printui(&format!("/p /n \"{safe}\""))
}

pub fn open_windows_add_printer() -> Result<(), String> {
    run_printui("/il")
}

/// Open Windows Print Server Properties (Drivers, Ports, Forms, and Advanced settings).
pub fn open_print_server_properties() -> Result<(), String> {
    run_printui("/s")
}

/// Open the native Windows Print Queue window for a specific printer.
pub fn open_print_queue(printer_name: &str) -> Result<(), String> {
    let safe = printer_name.replace('"', "");
    run_printui(&format!("/o /n \"{safe}\""))
}

/// Detect previously used (currently disconnected) printer devices known to Windows PnP.
/// Returns `(display_name, manufacturer)` for devices NOT currently connected.
pub fn list_previous_printers() -> Vec<(String, String)> {
    let mut present_ids = std::collections::HashSet::<String>::new();
    if let Ok(hpres) = unsafe { SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES) } {
        let mut idx = 0u32;
        while idx < 1200 {
            let mut data = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if unsafe { SetupDiEnumDeviceInfo(hpres, idx, &mut data) }.is_err() {
                break;
            }
            idx += 1;
            let mut id_buf = [0u16; 260];
            if unsafe { SetupDiGetDeviceInstanceIdW(hpres, &data, Some(&mut id_buf), None) }.is_ok() {
                let end = id_buf.iter().position(|&c| c == 0).unwrap_or(id_buf.len());
                present_ids.insert(String::from_utf16_lossy(&id_buf[..end]).to_ascii_uppercase());
            }
        }
        let _ = unsafe { SetupDiDestroyDeviceInfoList(hpres) };
    }
    let Ok(hall) = (unsafe { SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_ALLCLASSES) }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::<String>::new();
    let mut idx = 0u32;
    while idx < 2000 {
        let mut data = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        if unsafe { SetupDiEnumDeviceInfo(hall, idx, &mut data) }.is_err() {
            break;
        }
        idx += 1;
        let class = read_dev_str(hall, &data, SPDRP_CLASS);
        if !class.eq_ignore_ascii_case("Printer") && !class.eq_ignore_ascii_case("USBPrint") && !class.eq_ignore_ascii_case("PrintQueue") {
            continue;
        }
        let mut id_buf = [0u16; 260];
        if unsafe { SetupDiGetDeviceInstanceIdW(hall, &data, Some(&mut id_buf), None) }.is_err() {
            continue;
        }
        let end = id_buf.iter().position(|&c| c == 0).unwrap_or(id_buf.len());
        let id = String::from_utf16_lossy(&id_buf[..end]).to_ascii_uppercase();
        if present_ids.contains(&id) {
            continue;
        }
        let friendly = read_dev_str(hall, &data, SPDRP_FRIENDLYNAME);
        let desc = read_dev_str(hall, &data, SPDRP_DEVICEDESC);
        let name = if !friendly.is_empty() { friendly } else { desc };
        let mfg = read_dev_str(hall, &data, SPDRP_MFG);
        if !name.is_empty() && seen.insert(name.to_ascii_lowercase()) {
            out.push((name, mfg));
        }
    }
    let _ = unsafe { SetupDiDestroyDeviceInfoList(hall) };
    out.sort_few_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
    out
}

/// Detect installed official printer vendor utilities (Epson, MyEpson, HP Smart, Canon, Brother).
/// Returns `(display_name, shortcut_path)` — never fabricates entries.
pub fn detect_vendor_apps() -> Vec<(String, PathBuf)> {
    const NEEDLES: &[&str] = &["epson", "myepson", "hp smart", "hp printer", "canon", "brother"];
    let mut dirs = Vec::new();
    for env_key in ["ProgramData", "APPDATA"] {
        if let Some(base) = std::env::var_os(env_key) {
            dirs.push(PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs"));
        }
    }
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::<String>::new();
    fn walk(dir: &Path, depth: usize, out: &mut Vec<(String, PathBuf)>, seen: &mut std::collections::HashSet<String>) {
        if depth > 3 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                walk(&p, depth + 1, out, seen);
                continue;
            }
            if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
                continue;
            }
            let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let low = stem.to_ascii_lowercase();
            if low.contains("uninstall") || low.contains("readme") || low.contains("manual") {
                continue;
            }
            if NEEDLES.iter().any(|k| low.contains(k)) && seen.insert(low) {
                out.push((stem, p));
            }
        }
    }
    for d in &dirs {
        walk(d, 0, &mut found, &mut seen);
    }
    found.sort_few_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
    found
}

/// Event-driven waiter on the local print spooler (zero polling!). Calls `on_change` whenever a printer or job changes.
pub fn watch_spooler(on_change: impl Fn() + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("aether-spool-watch".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            use windows::Win32::Foundation::{WAIT_OBJECT_0};
            use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};
            let Some(h) = open_printer(None, false) else { return };
            // SAFETY: local print server handle, closed when `h` drops.
            let ch = unsafe { FindFirstPrinterChangeNotification(h.0, PRINTER_CHANGE_WATCH_ALL, 0, std::ptr::null_mut()) };
            if ch.is_null() || ch as isize == -1 {
                return;
            }
            loop {
                let wait = unsafe { WaitForSingleObject(HANDLE(ch), INFINITE) };
                if wait != WAIT_OBJECT_0 {
                    break;
                }
                let mut changed = 0u32;
                let ok = unsafe { FindNextPrinterChangeNotification(ch, &mut changed, std::ptr::null_mut(), std::ptr::null_mut()) };
                on_change();
                if ok == 0 {
                    break;
                }
            }
            // SAFETY: closes change notification handle.
            unsafe { FindClosePrinterChangeNotification(ch) };
        });
}

// ---- 3D Printers (USB-serial bridges) & Slicer Recognition ----

#[derive(Clone, Debug)]
pub struct ThreeDDevice {
    pub name: String,
    pub chip: &'static str,
    pub com_port: String,
    pub driver_ok: bool,
    pub problem_code: u32,
    pub official_url: &'static str,
}

#[derive(Clone, Debug)]
pub struct SlicerApp {
    pub name: &'static str,
    pub exe: PathBuf,
}

pub fn is_3d_model_ext(ext: &str) -> bool {
    matches!(ext.to_ascii_lowercase().as_str(), "stl" | "3mf" | "obj" | "gcode" | "gco")
}

/// Detect installed 3D printing slicers on this PC (fast, read-only path checks).
pub fn installed_slicers() -> Vec<SlicerApp> {
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let candidates: &[(&str, Vec<String>)] = &[
        ("Bambu Studio", vec![format!(r"{pf}\Bambu Studio\bambu-studio.exe")]),
        ("OrcaSlicer", vec![format!(r"{pf}\OrcaSlicer\orca-slicer.exe"), format!(r"{local}\Programs\OrcaSlicer\orca-slicer.exe")]),
        ("PrusaSlicer", vec![format!(r"{pf}\Prusa3D\PrusaSlicer\prusa-slicer.exe")]),
        ("UltiMaker Cura", vec![format!(r"{pf}\UltiMaker Cura\UltiMaker-Cura.exe"), format!(r"{pf}\Ultimaker Cura\Cura.exe")]),
        ("CHITUBOX", vec![format!(r"{pf}\CHITUBOX\CHITUBOX.exe"), format!(r"{pf}\CHITUBOX_Basic\CHITUBOX.exe")]),
        ("Lychee Slicer", vec![format!(r"{pf}\LycheeSlicer\LycheeSlicer.exe"), format!(r"{local}\Programs\LycheeSlicer\LycheeSlicer.exe")]),
        ("ideaMaker", vec![format!(r"{pf}\Raise3D\ideaMaker\ideaMaker.exe"), format!(r"{pf86}\Raise3D\ideaMaker\ideaMaker.exe")]),
    ];
    let mut out = Vec::new();
    for (name, paths) in candidates {
        if let Some(p) = paths.iter().map(PathBuf::from).find(|p| p.is_file()) {
            out.push(SlicerApp { name, exe: p });
        }
    }
    out
}

/// Open a `.stl`, `.3mf`, `.obj`, or `.gcode` file with the first installed slicer (or a chosen slicer).
pub fn open_in_slicer(path: &Path, slicer: Option<&SlicerApp>) -> bool {
    let list = installed_slicers();
    let target = slicer.or_else(|| list.first());
    let Some(app) = target else { return false };
    std::process::Command::new(&app.exe).arg(path).spawn().is_ok()
}

fn read_dev_str(
    hdev: windows::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO,
    data: &SP_DEVINFO_DATA,
    prop: windows::Win32::Devices::DeviceAndDriverInstallation::SETUP_DI_REGISTRY_PROPERTY,
) -> String {
    let mut buf = vec![0u8; 512];
    let mut req = 0u32;
    let ok = unsafe { SetupDiGetDeviceRegistryPropertyW(hdev, data, prop, None, Some(&mut buf), Some(&mut req)) }.is_ok();
    if !ok {
        return String::new();
    }
    let u16s: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    String::from_utf16_lossy(&u16s)
}

fn read_dev_multisz(
    hdev: windows::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO,
    data: &SP_DEVINFO_DATA,
    prop: windows::Win32::Devices::DeviceAndDriverInstallation::SETUP_DI_REGISTRY_PROPERTY,
) -> String {
    let mut buf = vec![0u8; 1024];
    let mut req = 0u32;
    let ok = unsafe { SetupDiGetDeviceRegistryPropertyW(hdev, data, prop, None, Some(&mut buf), Some(&mut req)) }.is_ok();
    if !ok {
        return String::new();
    }
    let u16s: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&u16s).replace('\0', " ")
}

fn match_3d_usb_bridge(hwids: &str) -> Option<(&'static str, &'static str)> {
    let h = hwids.to_ascii_uppercase();
    if h.contains("VID_1A86") {
        Some(("WCH CH340 / CH341 USB-Serial", "https://www.wch-ic.com/downloads/CH341SER_EXE.html"))
    } else if h.contains("VID_10C4") {
        Some(("Silicon Labs CP210x USB-UART", "https://www.silabs.com/developers/usb-to-uart-bridge-vcp-drivers"))
    } else if h.contains("VID_0403") {
        Some(("FTDI USB-Serial", "https://ftdichip.com/drivers/vcp-drivers/"))
    } else if h.contains("VID_2C99") {
        Some(("Prusa 3D Printer (USB)", "https://help.prusa3d.com/downloads"))
    } else if h.contains("VID_2341") {
        Some(("Arduino / Marlin USB-Serial", "https://www.arduino.cc/en/software"))
    } else if h.contains("VID_0483&PID_5740") {
        Some(("STM32 Virtual COM (3D Printer)", "https://www.st.com/en/development-tools/stsw-stm32102.html"))
    } else {
        None
    }
}

fn extract_com_port(text: &str) -> String {
    if let Some(i) = text.find("(COM") {
        let rest = &text[i + 1..];
        if let Some(end) = rest.find(')') {
            return rest[..end].to_string();
        }
    }
    String::new()
}

/// Detect connected USB-serial bridges commonly used by 3D printers (CH340, CP210x, FTDI, Prusa, Marlin).
pub fn detect_3d_usb_devices() -> Vec<ThreeDDevice> {
    let Ok(hdev) = (unsafe { SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES) }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut idx = 0u32;
    while idx < 1200 {
        let mut data = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        if unsafe { SetupDiEnumDeviceInfo(hdev, idx, &mut data) }.is_err() {
            break;
        }
        idx += 1;
        let hw = read_dev_multisz(hdev, &data, SPDRP_HARDWAREID);
        let Some((chip, url)) = match_3d_usb_bridge(&hw) else { continue };
        let friendly = read_dev_str(hdev, &data, SPDRP_FRIENDLYNAME);
        let desc = read_dev_str(hdev, &data, SPDRP_DEVICEDESC);
        let name = if !friendly.is_empty() { friendly } else if !desc.is_empty() { desc } else { chip.to_string() };
        let com_port = extract_com_port(&name);
        let (mut status, mut prob) = (CM_DEVNODE_STATUS_FLAGS(0), CM_PROB(0));
        let cr = unsafe { CM_Get_DevNode_Status(&mut status, &mut prob, data.DevInst, 0) };
        let problem_code = if cr == CR_SUCCESS { prob.0 } else { 0 };
        out.push(ThreeDDevice {
            name,
            chip,
            com_port,
            driver_ok: problem_code == 0,
            problem_code,
            official_url: url,
        });
    }
    let _ = unsafe { SetupDiDestroyDeviceInfoList(hdev) };
    out
}

// ---- Unified Printer Discovery (USB + Wi-Fi/Network + Bluetooth) ----

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConnKind {
    Usb,
    WifiNetwork,
    Bluetooth,
    ThreeDUsb,
}

impl ConnKind {
    pub fn label(self) -> &'static str {
        match self {
            ConnKind::Usb => "USB",
            ConnKind::WifiNetwork => "Wi-Fi / Network",
            ConnKind::Bluetooth => "Bluetooth",
            ConnKind::ThreeDUsb => "3D Printer (USB)",
        }
    }
}

#[derive(Clone, Debug)]
pub struct DiscoveredPrinter {
    pub name: String,
    pub kind: ConnKind,
    pub address: String,
    pub note: String,
    pub mobile_only: bool,
}

/// Discover USB printers, 3D USB-serial bridges, Wi-Fi/LAN IPP printers (mDNS), and Bluetooth printers
/// into one list. Runs on a background thread; never installs or adds any printer automatically.
pub fn discover_all() -> Vec<DiscoveredPrinter> {
    let mut out = Vec::new();
    // 1) USB printers present on the system
    if let Ok(hdev) = unsafe { SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES) } {
        let mut idx = 0u32;
        while idx < 1200 {
            let mut data = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if unsafe { SetupDiEnumDeviceInfo(hdev, idx, &mut data) }.is_err() {
                break;
            }
            idx += 1;
            let class = read_dev_str(hdev, &data, SPDRP_CLASS);
            let hw = read_dev_multisz(hdev, &data, SPDRP_HARDWAREID);
            let is_usb_printer = class.eq_ignore_ascii_case("Printer")
                || class.eq_ignore_ascii_case("USBPrint")
                || hw.to_ascii_uppercase().contains("USBPRINT\\");
            if !is_usb_printer {
                continue;
            }
            let friendly = read_dev_str(hdev, &data, SPDRP_FRIENDLYNAME);
            let desc = read_dev_str(hdev, &data, SPDRP_DEVICEDESC);
            let name = if !friendly.is_empty() { friendly } else { desc };
            if name.is_empty() {
                continue;
            }
            let mut id_buf = [0u16; 260];
            let id = if unsafe { SetupDiGetDeviceInstanceIdW(hdev, &data, Some(&mut id_buf), None) }.is_ok() {
                let end = id_buf.iter().position(|&c| c == 0).unwrap_or(id_buf.len());
                String::from_utf16_lossy(&id_buf[..end])
            } else {
                String::new()
            };
            let (mut status, mut prob) = (CM_DEVNODE_STATUS_FLAGS(0), CM_PROB(0));
            let prob = if unsafe { CM_Get_DevNode_Status(&mut status, &mut prob, data.DevInst, 0) } == CR_SUCCESS { prob.0 } else { 0 };
            let note = if prob == 28 {
                "Needs a driver".to_string()
            } else if prob != 0 {
                format!("Device problem (code {prob})")
            } else {
                "Connected by USB".to_string()
            };
            let mobile_only = is_mobile_only_photo_printer(&name);
            out.push(DiscoveredPrinter { name, kind: ConnKind::Usb, address: id, note, mobile_only });
        }
        let _ = unsafe { SetupDiDestroyDeviceInfoList(hdev) };
    }

    // 2) 3D printer USB-serial bridges
    for d in detect_3d_usb_devices() {
        let note = if !d.driver_ok {
            format!("{} — needs driver (code {})", d.chip, d.problem_code)
        } else if !d.com_port.is_empty() {
            format!("{} ({}) — use with your slicer", d.chip, d.com_port)
        } else {
            format!("{} — not a Windows printer; use with a slicer", d.chip)
        };
        out.push(DiscoveredPrinter {
            name: d.name,
            kind: ConnKind::ThreeDUsb,
            address: d.official_url.to_string(),
            note,
            mobile_only: false,
        });
    }

    // 3) Wi-Fi / LAN IPP printers via lightweight mDNS query (1.2s bounded listen)
    out.extend(discover_mdns_printers());

    // 4) Bluetooth printers from paired/nearby Bluetooth devices
    for bt in BT_DEVICES_HOOK.get().map(|f| f()).unwrap_or_default() {
        let major_imaging = (bt.cod & 0x1F00) == 0x0600 && (bt.cod & 0x0080) != 0;
        let by_name = is_mini_printer(&bt.name, "") || is_mobile_only_photo_printer(&bt.name) || bt.name.to_ascii_lowercase().contains("printer");
        if !major_imaging && !by_name {
            continue;
        }
        let mobile_only = is_mobile_only_photo_printer(&bt.name);
        let note = if mobile_only {
            "This pocket photo printer usually prints only from its phone app".to_string()
        } else if bt.connected {
            "Connected over Bluetooth".to_string()
        } else if bt.remembered {
            "Paired over Bluetooth".to_string()
        } else {
            "Found nearby over Bluetooth".to_string()
        };
        out.push(DiscoveredPrinter {
            name: bt.name,
            kind: ConnKind::Bluetooth,
            address: format!("{:012X}", bt.address),
            note,
            mobile_only,
        });
    }

    out
}

/// Minimal RFC 6762 mDNS PTR query for `_ipp._tcp.local`, `_ipps._tcp.local`, and `_pdl-datastream._tcp.local`.
fn discover_mdns_printers() -> Vec<DiscoveredPrinter> {
    let Ok(sock) = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)) else {
        return Vec::new();
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(250)));
    let mcast = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);
    for svc in ["_ipp._tcp.local", "_ipps._tcp.local", "_pdl-datastream._tcp.local"] {
        let pkt = build_dns_ptr_query(svc);
        let _ = sock.send_to(&pkt, mcast);
    }
    let mut found: Vec<DiscoveredPrinter> = Vec::new();
    let mut buf = [0u8; 2048];
    let deadline = Instant::now() + Duration::from_millis(1100);
    while Instant::now() < deadline && found.len() < 24 {
        let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
        let ip = from.ip().to_string();
        if found.iter().any(|p| p.address == ip) {
            continue;
        }
        let label = extract_mdns_printer_name(&buf[..n]).unwrap_or_else(|| format!("Network printer ({ip})"));
        let mobile_only = is_mobile_only_photo_printer(&label);
        found.push(DiscoveredPrinter {
            name: label,
            kind: ConnKind::WifiNetwork,
            address: ip.clone(),
            note: format!("IP {ip} — uses Windows IPP driver"),
            mobile_only,
        });
    }
    found
}

fn build_dns_ptr_query(name: &str) -> Vec<u8> {
    let mut p = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.split('.') {
        let b = label.as_bytes();
        p.push(b.len() as u8);
        p.extend_from_slice(b);
    }
    p.push(0);
    p.extend_from_slice(&[0, 12, 0, 1]); // QTYPE=PTR (12), QCLASS=IN (1)
    p
}

fn extract_mdns_printer_name(pkt: &[u8]) -> Option<String> {
    // Look for a human-readable instance label preceding `._ipp` / `._ipps` / `._pdl-datastream`.
    let text = String::from_utf8_lossy(pkt);
    for marker in ["_ipp", "_ipps", "_pdl-datastream"] {
        if let Some(pos) = text.find(marker) {
            let prefix = &pkt[..pos.min(pkt.len())];
            // Scan backwards for the length-prefixed label right before the marker.
            if prefix.len() >= 2 {
                for start in (0..prefix.len().saturating_sub(2)).rev().take(64) {
                    let len = prefix[start] as usize;
                    if len >= 3 && start + 1 + len == prefix.len() {
                        let slice = &prefix[start + 1..];
                        if slice.iter().all(|&b| b >= 0x20 && b < 0x7F) {
                            let s = String::from_utf8_lossy(slice).trim().to_string();
                            if !s.is_empty() && !s.starts_with('_') {
                                return Some(s);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Add a Wi-Fi / LAN printer by its address with the IPP support of Windows, only after a click.
/// Falls back to Windows' Add Printer wizard if permissions or driver binding require user elevation.
pub fn add_network_printer_ip(ip: &str, name: &str) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let ip = ip.trim();
    if ip.parse::<std::net::IpAddr>().is_err() {
        return Err("Enter a valid IP address (for example 192.168.1.50)".into());
    }
    let safe_name = if name.trim().is_empty() {
        format!("Printer ({ip})")
    } else {
        name.trim().replace(['\'', '"'], "")
    };
    let host = if ip.contains(':') { format!("[{ip}]") } else { ip.to_string() };
    let ps = format!(
        // Windows talks to nearly every newer printer by IPP itself. The old way needs a driver made for that printer: one
        // that prints anything on anything ("Generic / Text Only") would only fill the paper with strange letters.
        "$ErrorActionPreference='Stop'; \
         if ((Get-Command Add-Printer).Parameters.ContainsKey('IppURL')) {{ \
             foreach ($u in 'ipp://{host}/ipp/print','ipps://{host}/ipp/print','ipp://{host}/') {{ try {{ Add-Printer -IppURL $u; exit 0 }} catch {{ }} }} \
         }}; \
         throw 'no answer by IPP'"
    );
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match out {
        Ok(o) if o.status.success() => Ok(format!("Added {safe_name}")),
        _ => {
            // An older printer, or one that needs the driver of its maker: the dialog of Windows can do that.
            let _ = open_windows_add_printer();
            Err("Opened Windows Add Printer wizard to finish setup".into())
        }
    }
}

/// Inspect recently arrived USB printers, 3D bridges, or devices missing drivers (CM_PROB_FAILED_INSTALL = 28).
/// Returns `(instance_id, display_name, needs_driver, is_printer_or_3d)` for event-driven arrival notices.
pub fn scan_present_usb_notables() -> Vec<(String, String, bool, bool)> {
    let Ok(hdev) = (unsafe { SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES) }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut idx = 0u32;
    while idx < 1200 {
        let mut data = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        if unsafe { SetupDiEnumDeviceInfo(hdev, idx, &mut data) }.is_err() {
            break;
        }
        idx += 1;
        let mut id_buf = [0u16; 260];
        if unsafe { SetupDiGetDeviceInstanceIdW(hdev, &data, Some(&mut id_buf), None) }.is_err() {
            continue;
        }
        let end = id_buf.iter().position(|&c| c == 0).unwrap_or(id_buf.len());
        let id = String::from_utf16_lossy(&id_buf[..end]);
        let id_u = id.to_ascii_uppercase();
        if !id_u.starts_with("USB\\") && !id_u.starts_with("USBPRINT\\") {
            continue;
        }
        let class = read_dev_str(hdev, &data, SPDRP_CLASS);
        let hw = read_dev_multisz(hdev, &data, SPDRP_HARDWAREID);
        let is_printer = class.eq_ignore_ascii_case("Printer")
            || class.eq_ignore_ascii_case("USBPrint")
            || id_u.starts_with("USBPRINT\\");
        let is_3d = match_3d_usb_bridge(&hw).is_some();
        let (mut st, mut prob) = (CM_DEVNODE_STATUS_FLAGS(0), CM_PROB(0));
        let prob = if unsafe { CM_Get_DevNode_Status(&mut st, &mut prob, data.DevInst, 0) } == CR_SUCCESS { prob.0 } else { 0 };
        let needs_driver = prob == 28 || prob == 1 || prob == 18;
        if !is_printer && !is_3d && !needs_driver {
            continue;
        }
        let friendly = read_dev_str(hdev, &data, SPDRP_FRIENDLYNAME);
        let desc = read_dev_str(hdev, &data, SPDRP_DEVICEDESC);
        let name = if !friendly.is_empty() { friendly } else if !desc.is_empty() { desc } else { id.clone() };
        out.push((id, name, needs_driver, is_printer || is_3d));
    }
    let _ = unsafe { SetupDiDestroyDeviceInfoList(hdev) };
    out
}

/// Official support URL for a manufacturer name (never third-party driver download sites).
pub fn official_maker_url(mfg_or_name: &str) -> Option<&'static str> {
    let l = mfg_or_name.to_ascii_lowercase();
    let table: &[(&[&str], &str)] = &[
        (&["epson", "seiko epson"], "https://epson.com/Support/sl/s"),
        (&["canon"], "https://www.usa.canon.com/support"),
        (&["nikon"], "https://downloadcenter.nikonimglib.com/"),
        (&["hewlett-packard", "hp inc", "hp "], "https://support.hp.com/drivers"),
        (&["brother"], "https://support.brother.com/"),
        (&["intel"], "https://www.intel.com/content/www/us/en/download-center/home.html"),
        (&["nvidia"], "https://www.nvidia.com/Download/index.aspx"),
        (&["amd", "advanced micro devices"], "https://www.amd.com/en/support"),
        (&["realtek"], "https://www.realtek.com/Download/Index"),
        (&["wch", "ch340", "ch341", "qinheng"], "https://www.wch-ic.com/downloads/CH341SER_EXE.html"),
        (&["silicon labs", "cp210"], "https://www.silabs.com/developers/usb-to-uart-bridge-vcp-drivers"),
        (&["ftdi", "future technology"], "https://ftdichip.com/drivers/vcp-drivers/"),
        (&["logitech"], "https://support.logi.com/"),
        (&["zebra"], "https://www.zebra.com/us/en/support-downloads.html"),
        (&["bixolon"], "https://www.bixolon.com/download_center.php"),
        (&["star micronics"], "https://starmicronics.com/support/"),
        (&["ricoh"], "https://support.ricoh.com/"),
        (&["xerox"], "https://www.support.xerox.com/"),
        (&["kyocera"], "https://www.kyoceradocumentsolutions.com/support/"),
        (&["samsung"], "https://www.samsung.com/support/"),
        (&["asus"], "https://www.asus.com/support/download-center/"),
        (&["lenovo"], "https://pcsupport.lenovo.com/"),
        (&["dell"], "https://www.dell.com/support/home/"),
        (&["acer"], "https://www.acer.com/support"),
        (&["msi", "micro-star"], "https://www.msi.com/support"),
    ];
    for (keys, url) in table {
        if keys.iter().any(|k| l.contains(k)) {
            return Some(*url);
        }
    }
    None
}
