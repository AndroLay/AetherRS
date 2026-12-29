//! Quick Settings (QS) and the screen's brightness through WMI.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, GetDisplayConfigBufferSizes, QueryDisplayConfig,
    QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Devices::Radios::{Radio, RadioState};
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, STGM_READ,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::Win32::System::Variant::{
    VariantClear, VariantInit, VARIANT, VT_BSTR, VT_I2, VT_I4, VT_LPWSTR, VT_UI1,
};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::core::{Interface, BSTR};
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemClassObject, IWbemContext, IWbemLocator, IWbemServices, WbemLocator,
    WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_GENERIC_FLAG_TYPE, WBEM_S_NO_ERROR,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;

use super::prelude::*;
use super::qs_sub::{SUB_ACCESS, SUB_AIR, SUB_BT, SUB_DARK, SUB_DEVICES, SUB_DISPLAY, SUB_HOTSPOT, SUB_NEARBY, SUB_NIGHT, SUB_NONE, SUB_POWER, SUB_PRIVACY, SUB_PROJECT, SUB_VPN};

// Sizes in dip (before the DPI scale).
const QS_W: i32 = 400;
const QS_PAD: i32 = 16;
const QS_HEADH: i32 = 32;
const QS_ROWH: i32 = 36;
const QS_VGAP: i32 = 10;
// Every tile is visible at once when the screen has room; four in a row keep the panel low.
const QS_VPH: i32 = QS_TROWS * QS_TILEH + (QS_TROWS - 1) * QS_TGAP;
const QS_AUDH: i32 = 44;
const QS_TILEH: i32 = 58;
const QS_TGAP: i32 = 8;
const QS_TROWS: i32 = 4;
const QS_TCOLS: i32 = 4;
const QS_NTILE: usize = 16;

// What a tile does.
const QK_DARK: i32 = 2;
const QK_RADIO: i32 = 3;
const QK_AIRPLANE: i32 = 4;
const QK_HOTSPOT: i32 = 5;
const QK_NIGHT: i32 = 6;
const QK_DND: i32 = 7;
const QK_NEARBY: i32 = 8;
const QK_SAVER: i32 = 9;
const QK_MIC: i32 = 10;
const QK_LOC: i32 = 11;
/// Opens its page; there is nothing to switch.
const QK_SUB: i32 = 12;

// Where a tile's on/off state comes from.
const QST_NONE: i32 = 0;
const QST_WIFI: i32 = 1;
const QST_DARK: i32 = 2;
const QST_SAVER: i32 = 3;
const QST_BT: i32 = 4;
const QST_AIRPLANE: i32 = 5;
const QST_HOTSPOT: i32 = 6;
const QST_NIGHT: i32 = 7;
const QST_DND: i32 = 8;
const QST_NEARBY: i32 = 9;
const QST_MIC: i32 = 10;
const QST_LOC: i32 = 11;
const QST_CAST: i32 = 12;
const QST_VPN: i32 = 13;

// Short message: a timer of 1900 ms; it expires after 1800 ms.
const QS_TOAST_TIMER: usize = 88;
const QS_TOAST_TIMER_MS: u32 = 1900;
const QS_TOAST_LIFE_MS: u64 = 1800;

/// Wi-Fi has a panel of its own.
const PAGE_WIFI: i32 = -1;

/// One tile.
struct QsTileDef {
    label: &'static str,
    glyph: u16,
    kind: i32,
    st: i32,
    /// What opens when the tile is held or clicked with the right button; `SUB_NONE` = it has no page and is switched.
    page: i32,
    /// The kind of radio: 1 = Wi-Fi, 3 = Bluetooth.
    radio: i32,
}

const fn tile(label: &'static str, glyph: u16, kind: i32, st: i32, page: i32, radio: i32) -> QsTileDef {
    QsTileDef { label, glyph, kind, st, page, radio }
}

/// Everything here is set in this panel. Windows' own Settings are not opened from it.
static G_QS_TILES: [QsTileDef; QS_NTILE] = [
    tile("Wi-Fi", 0xE701, QK_RADIO, QST_WIFI, PAGE_WIFI, 1),
    tile("Bluetooth", 0xE702, QK_RADIO, QST_BT, SUB_BT, 3),
    tile("Airplane mode", 0xE709, QK_AIRPLANE, QST_AIRPLANE, SUB_AIR, 0),
    tile("Mobile hotspot", 0xE704, QK_HOTSPOT, QST_HOTSPOT, SUB_HOTSPOT, 0),
    tile("VPN", 0xE705, QK_SUB, QST_VPN, SUB_VPN, 0),
    tile("Dark mode", 0xE793, QK_DARK, QST_DARK, SUB_DARK, 0),
    tile("Night light", 0xE708, QK_NIGHT, QST_NIGHT, SUB_NIGHT, 0),
    tile("Display", 0xE7F4, QK_SUB, QST_NONE, SUB_DISPLAY, 0),
    tile("Do not disturb", 0xE7ED, QK_DND, QST_DND, SUB_NONE, 0),
    tile("Project", 0xE7F8, QK_SUB, QST_CAST, SUB_PROJECT, 0),
    tile("Energy saver", 0x0000, QK_SAVER, QST_SAVER, SUB_POWER, 0),
    tile("Accessibility", 0xE776, QK_SUB, QST_NONE, SUB_ACCESS, 0),
    tile("Microphone", 0xE720, QK_MIC, QST_MIC, SUB_PRIVACY, 0),
    tile("Location", 0xE81D, QK_LOC, QST_LOC, SUB_PRIVACY, 0),
    tile("Nearby sharing", 0xE72D, QK_NEARBY, QST_NEARBY, SUB_NEARBY, 0),
    tile("Devices", 0xE770, QK_SUB, QST_NONE, SUB_DEVICES, 0),
];

// The state of Quick Settings. Only used on the UI thread, except BriJob.
pub(crate) static QS_DARK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub(super) static QS_SAVER: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub(super) static QS_AIRPLANE: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static QS_DND: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static QS_TOAST_MSG: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
static QS_TOAST_EXPIRY: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
static QS_TRK_L: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static QS_TRK_R: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static QS_OUT: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
static QS_VOL_T: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static QS_VOL_B: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static QS_BRI_T: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static QS_BRI_B: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
/// The brightness shown, 0..100; -1 = not supported.
static BRI_VAL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
/// The brightness worker; only while Quick Settings is open.
static BRI_JOB: SyncCell<RefCell<Option<Arc<BriJob>>>> = SyncCell::new(RefCell::new(None));
/// The worker's generation; messages of an older one are ignored.
static BRI_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// Bluetooth's state from the radio worker; -1 = not read yet.
pub(crate) static RAD_BT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
/// True when the user clicked the pencil icon in Quick Settings to show/hide tiles.
static QS_EDIT_TILES: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// Scales dip to px (integers).
fn sd(v: i32) -> i32 {
    s(v as f32)
}

/// Scales dip to px (floats).
fn sdf(v: i32) -> f32 {
    sf(v as f32)
}

fn qs_vp_top() -> i32 {
    sd(QS_PAD) + sd(QS_HEADH) + sd(QS_VGAP)
}

// Viewport height chosen by qs_measure (0 until the first measure: fall back to the full grid).
static QS_VP_H: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

fn qs_vp_h() -> i32 {
    let v = QS_VP_H.get();
    if v > 0 { v } else { sd(QS_VPH) }
}

fn qs_vp_bot() -> i32 {
    qs_vp_top() + qs_vp_h()
}

fn qs_hidden_labels() -> Vec<String> {
    let hidden = ini_string("qs", "hidden", "", 256);
    hidden
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn qs_is_hidden(i: usize) -> bool {
    let lbl = G_QS_TILES[i].label;
    qs_hidden_labels().iter().any(|b| b.eq_ignore_ascii_case(lbl))
}

fn qs_toggle_hidden(i: usize) {
    let lbl = G_QS_TILES[i].label;
    let mut blocked = qs_hidden_labels();
    if let Some(pos) = blocked.iter().position(|b| b.eq_ignore_ascii_case(lbl)) {
        blocked.remove(pos);
    } else {
        let vis_count = (0..QS_NTILE)
            .filter(|&k| !blocked.iter().any(|b| G_QS_TILES[k].label.eq_ignore_ascii_case(b)))
            .count();
        if vis_count <= 1 {
            qs_show_toast("Keep at least one Quick Settings tile visible");
            return;
        }
        blocked.push(lbl.to_string());
    }
    if blocked.is_empty() {
        let _ = ini_delete("qs", "hidden");
    } else {
        let _ = ini_write("qs", "hidden", &blocked.join(","));
    }
    qs_clamp_scroll();
    if !PAN.get().0.is_null() {
        w12_invalidate(PAN.get(), None, false);
    }
}

fn qs_reset_hidden() {
    let _ = ini_delete("qs", "hidden");
    qs_clamp_scroll();
    qs_show_toast("All Quick Settings tiles restored");
    if !PAN.get().0.is_null() {
        w12_invalidate(PAN.get(), None, false);
    }
}

/// Return indices of Quick Settings tiles visible according to `[qs] hidden` in `settings.ini` (`71-23`).
fn qs_visible_tiles() -> Vec<usize> {
    let blocked = qs_hidden_labels();
    if blocked.is_empty() {
        return (0..QS_NTILE).collect();
    }
    let vis: Vec<usize> = (0..QS_NTILE)
        .filter(|&i| !blocked.iter().any(|b| G_QS_TILES[i].label.eq_ignore_ascii_case(b)))
        .collect();
    if vis.is_empty() { (0..QS_NTILE).collect() } else { vis }
}

fn qs_content_h() -> i32 {
    if QS_EDIT_TILES.get() {
        let pinned = (0..QS_NTILE).filter(|&i| !qs_is_hidden(i)).count() as i32;
        let hidden = (QS_NTILE as i32) - pinned;
        let p_rows = ((pinned + QS_TCOLS - 1) / QS_TCOLS).max(1);
        let h_rows = if hidden > 0 { ((hidden + QS_TCOLS - 1) / QS_TCOLS).max(1) } else { 0 };
        let mut h = sd(24) + p_rows * sd(QS_TILEH) + (p_rows - 1).max(0) * sd(QS_TGAP);
        h += sd(14) + sd(24);
        if h_rows > 0 {
            h += h_rows * sd(QS_TILEH) + (h_rows - 1).max(0) * sd(QS_TGAP);
        } else {
            h += sd(32);
        }
        return h + sd(6);
    }
    let items = qs_visible_tiles();
    let has_hero = items.contains(&0) && items.contains(&1);
    if has_hero {
        let rest = items.iter().filter(|&&i| i != 0 && i != 1).count() as i32;
        let rest_rows = ((rest + QS_TCOLS - 1) / QS_TCOLS).max(1);
        let rows = 1 + rest_rows;
        return rows * sd(QS_TILEH) + (rows - 1) * sd(QS_TGAP);
    }
    let n = items.len() as i32;
    let rows = ((n + QS_TCOLS - 1) / QS_TCOLS).max(1);
    rows * sd(QS_TILEH) + (rows - 1) * sd(QS_TGAP)
}

fn qs_max_scroll() -> i32 {
    (qs_content_h() - qs_vp_h()).max(0)
}

/// Vertical layout of the Quick Settings panel in px at `dpi` (96 = 100%). Pure, so tests can check it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QsVLayout {
    pub vp_top: i32,
    pub vp_h: i32,
    pub content_h: i32,
    pub tail: i32,
    pub total_h: i32,
}

/// `work_h` is the work-area height in px; `has_bri` is true when the brightness slider is shown.
pub fn qs_vlayout(dpi: i32, work_h: i32, has_bri: bool) -> QsVLayout {
    let p = |v: i32| (v as f32 * dpi as f32 / 96.0).round() as i32;
    let vp_top = p(QS_PAD) + p(QS_HEADH) + p(QS_VGAP);
    let bri = if has_bri { p(4) + p(QS_ROWH) } else { 0 };
    // everything below the tiles is fixed; the tile viewport takes the rest
    let tail = p(QS_VGAP) + 1 + p(QS_VGAP) + p(QS_ROWH) + bri + p(QS_VGAP) + p(QS_AUDH) + p(QS_PAD);
    let max_h = (work_h - p(24)).max(p(420));
    let content_h = QS_TROWS * p(QS_TILEH) + (QS_TROWS - 1) * p(QS_TGAP);
    let room = (max_h - vp_top - tail).max(p(QS_TILEH));
    let vp_h = p(QS_VPH).min(room);
    QsVLayout { vp_top, vp_h, content_h, tail, total_h: vp_top + vp_h + tail }
}

/// Vertical rects of the Quick Settings footer in px: divider line, volume row, optional
/// brightness row and the audio output row. `sc` scales a design value to px (the shell passes
/// `sd`, tests pass their own DPI scale), so drawing and hit testing read the same numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QsFooterRects {
    pub div_y: i32,
    pub vol: (i32, i32),
    pub bri: Option<(i32, i32)>,
    pub audio: (i32, i32),
}

pub fn qs_footer_rects(sc: impl Fn(i32) -> i32, vp_b: i32, has_bri: bool) -> QsFooterRects {
    let div_y = vp_b + sc(QS_VGAP);
    let mut y = div_y + 1 + sc(QS_VGAP);
    let vol = (y, y + sc(QS_ROWH));
    y += sc(QS_ROWH);
    let bri = if has_bri {
        y += sc(4);
        let r = (y, y + sc(QS_ROWH));
        y += sc(QS_ROWH);
        Some(r)
    } else {
        None
    };
    y += sc(QS_VGAP);
    QsFooterRects { div_y, vol, bri, audio: (y, y + sc(QS_AUDH)) }
}

/// Slider track (left, right) in px for a row of content width `cw`; the label sits left of it
/// and the percent text in the last 50 px. Drawing and hit testing both use these columns.
pub fn qs_slider_cols(dpi: i32, cw: i32) -> (i32, i32) {
    let p = |v: i32| (v as f32 * dpi as f32 / 96.0).round() as i32;
    (p(QS_PAD) + p(118), cw - p(QS_PAD) - p(50))
}

fn qs_clamp_scroll() {
    let m = qs_max_scroll();
    QS_SCROLL.set(QS_SCROLL.get().clamp(0, m));
}

/// The brightness worker, shared by UI and thread through an Arc; the wake handle is closed with the last one.
struct BriJob {
    wake: HANDLE,
    notify: HWND,
    gen: i32,
    target: AtomicI32,
    stop: AtomicBool,
    drag: AtomicBool,
}

// SAFETY: HANDLE and HWND are only used through Win32 calls; everything else is atomic.
unsafe impl Send for BriJob {}
unsafe impl Sync for BriJob {}

impl Drop for BriJob {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.wake) };
    }
}

/// What the worker needs for WmiSetBrightness, used again each time.
struct BriSetter {
    path: Option<BSTR>,
    input: Option<IWbemClassObject>,
}

/// A WMI connection to ROOT\WMI.
fn bri_connect() -> Option<IWbemServices> {
    let loc: IWbemLocator =
        unsafe { CoCreateInstance(&WbemLocator, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let svc = unsafe {
        loc.ConnectServer(
            &BSTR::from("ROOT\\WMI"),
            &BSTR::new(),
            &BSTR::new(),
            &BSTR::new(),
            0,
            &BSTR::new(),
            None::<&IWbemContext>,
        )
    }
    .ok()?;
    // RPC_C_AUTHN_WINNT (10) and RPC_C_AUTHZ_NONE (0) as numbers; the feature Win32_System_Rpc isn't enabled.
    let _ = unsafe {
        CoSetProxyBlanket(
            &svc,
            10,
            0,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
    };
    Some(svc)
}

/// The first object of a WQL query; None when there is none or on failure.
fn bri_first(svc: &IWbemServices, wql: &str) -> Option<IWbemClassObject> {
    let lang = BSTR::from("WQL");
    let q = BSTR::from(wql);
    let en: IEnumWbemClassObject = unsafe {
        svc.ExecQuery(
            &lang,
            &q,
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None::<&IWbemContext>,
        )
    }
    .ok()?;
    let mut arr: [Option<IWbemClassObject>; 1] = [None];
    let mut got: u32 = 0;
    let hr = unsafe { en.Next(800, &mut arr, &mut got as *mut u32) };
    if hr.0 == WBEM_S_NO_ERROR.0 && got == 1 {
        arr[0].take()
    } else {
        None
    }
}

/// The real brightness, 0..100; -1 when it isn't supported.
fn bri_get(svc: &IWbemServices) -> i32 {
    let Some(o) = bri_first(svc, "SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active=TRUE") else {
        return -1;
    };
    let mut v = unsafe { VariantInit() };
    let mut r = -1;
    if unsafe { o.Get(w!("CurrentBrightness"), 0, &mut v, None, None) }.is_ok() {
        let vt = unsafe { v.Anonymous.Anonymous.vt };
        r = if vt == VT_UI1 {
            unsafe { v.Anonymous.Anonymous.Anonymous.bVal as i32 }
        } else if vt == VT_I4 {
            unsafe { v.Anonymous.Anonymous.Anonymous.lVal }
        } else if vt == VT_I2 {
            unsafe { v.Anonymous.Anonymous.Anonymous.iVal as i32 }
        } else {
            -1
        };
    }
    let _ = unsafe { VariantClear(&mut v) };
    r.min(100)
}

/// The instance path of WmiMonitorBrightnessMethods.
fn bri_path(svc: &IWbemServices) -> Option<BSTR> {
    let o = bri_first(svc, "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active=TRUE")?;
    let mut p = unsafe { VariantInit() };
    let mut out = None;
    if unsafe { o.Get(w!("__PATH"), 0, &mut p, None, None) }.is_ok()
        && unsafe { p.Anonymous.Anonymous.vt } == VT_BSTR
    {
        let b = unsafe { (*p.Anonymous.Anonymous.Anonymous.bstrVal).clone() };
        if b.len() > 0 {
            out = Some(b);
        }
    }
    let _ = unsafe { VariantClear(&mut p) };
    out
}

/// The parameter object of WmiSetBrightness, from SpawnInstance.
fn bri_input(svc: &IWbemServices) -> Option<IWbemClassObject> {
    let cn = BSTR::from("WmiMonitorBrightnessMethods");
    let mut cls: Option<IWbemClassObject> = None;
    unsafe {
        svc.GetObject(
            &cn,
            WBEM_GENERIC_FLAG_TYPE(0),
            None::<&IWbemContext>,
            Some(&mut cls as *mut Option<IWbemClassObject>),
            None,
        )
    }
    .ok()?;
    let cls = cls?;
    let mut def: Option<IWbemClassObject> = None;
    unsafe {
        cls.GetMethod(
            w!("WmiSetBrightness"),
            0,
            &mut def as *mut Option<IWbemClassObject>,
            std::ptr::null_mut(),
        )
    }
    .ok()?;
    let def = def?;
    unsafe { def.SpawnInstance(0).ok() }
}

/// Sets the brightness (0..100) through WMI.
fn bri_set(svc: &IWbemServices, st: &mut BriSetter, v: i32) -> bool {
    let v = v.clamp(0, 100);
    if st.path.is_none() {
        st.path = bri_path(svc);
    }
    if st.input.is_none() {
        st.input = bri_input(svc);
    }
    let (Some(path), Some(inp)) = (st.path.as_ref(), st.input.as_ref()) else {
        return false;
    };
    let mut a = unsafe { VariantInit() };
    unsafe {
        // A union field in ManuallyDrop needs an explicit deref.
        (*a.Anonymous.Anonymous).vt = VT_I4;
        (*a.Anonymous.Anonymous).Anonymous.lVal = 0; // Timeout 0: takes effect at once
    }
    let mut b = unsafe { VariantInit() };
    unsafe {
        (*b.Anonymous.Anonymous).vt = VT_UI1;
        (*b.Anonymous.Anonymous).Anonymous.bVal = v as u8;
    }
    let _ = unsafe { inp.Put(w!("Timeout"), 0, &a, 0) };
    let _ = unsafe { inp.Put(w!("Brightness"), 0, &b, 0) };
    let mn = BSTR::from("WmiSetBrightness");
    unsafe {
        svc.ExecMethod(
            path,
            &mn,
            WBEM_GENERIC_FLAG_TYPE(0),
            None::<&IWbemContext>,
            inp,
            None,
            None,
        )
        .is_ok()
    }
}

/// The worker's loop: follows the target with an ease-out, then reads the real value every second.
fn bri_run(svc: &IWbemServices, j: &BriJob) {
    // Declared after svc, so that st is released first.
    let mut st = BriSetter { path: None, input: None };
    let mut cur = bri_get(svc);
    let mut last_set = unsafe { GetTickCount64() };
    while cur >= 0 {
        let t = j.target.load(Ordering::SeqCst);
        if j.stop.load(Ordering::SeqCst) {
            // The final value is always set before stopping.
            if t >= 0 && t != cur {
                bri_set(svc, &mut st, t);
            }
            break;
        }
        if t >= 0 && t != cur {
            // Ease-out: half of the remaining distance per step (at least 2 points).
            let d = t - cur;
            let a = d.abs();
            let m = if a <= 2 { a } else { (a / 2).max(2) };
            let nv = if d < 0 { cur - m } else { cur + m };
            // It failed: don't keep trying; the next reading corrects the value.
            cur = if bri_set(svc, &mut st, nv) { nv } else { t };
            last_set = unsafe { GetTickCount64() };
            let _ = unsafe { WaitForSingleObject(j.wake, 12) };
            continue;
        }
        let _ = unsafe { WaitForSingleObject(j.wake, 1000) };
        let now = unsafe { GetTickCount64() };
        if j.stop.load(Ordering::SeqCst)
            || j.drag.load(Ordering::SeqCst)
            || now.saturating_sub(last_set) < 600
        {
            continue;
        }
        let t0 = j.target.load(Ordering::SeqCst);
        if t0 >= 0 && t0 != cur {
            continue; // a new request came in: do that first
        }
        let r = bri_get(svc);
        if r >= 0
            && r != cur
            && j.target
                .compare_exchange(t0, -1, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        {
            cur = r;
            if !j.stop.load(Ordering::SeqCst) {
                let _ = unsafe {
                    PostMessageW(Some(j.notify), WM_W12_BRI, WPARAM(r as usize), LPARAM(j.gen as isize))
                };
            }
        }
    }
}

/// The worker thread's entry; the Arc is released at the end.
fn bri_thread(job: Arc<BriJob>) {
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok() {
        if let Some(svc) = bri_connect() {
            bri_run(&svc, &job);
        }
        unsafe { CoUninitialize() };
    }
}

/// Starts the worker when there is none and brightness is supported.
fn qs_bri_start() {
    if BRI_JOB.borrow().is_some() || BRI_VAL.get() < 0 || PAN.get().0.is_null() {
        return;
    }
    let wake = match unsafe { CreateEventW(None, false, false, PCWSTR::null()) } {
        Ok(h) => h,
        Err(_) => return,
    };
    let gen = BRI_GEN.get() + 1;
    BRI_GEN.set(gen);
    let job = Arc::new(BriJob {
        wake,
        notify: PAN.get(),
        gen,
        target: AtomicI32::new(-1),
        stop: AtomicBool::new(false),
        drag: AtomicBool::new(false),
    });
    let worker = Arc::clone(&job);
    // The thread couldn't start: closure and Arc go away, and BriJob closes the wake handle.
    if std::thread::Builder::new()
        .name("w12-bri".into())
        .spawn(move || bri_thread(worker))
        .is_err()
    {
        return;
    }
    *BRI_JOB.borrow_mut() = Some(job);
}

/// Reads the brightness and prepares the worker.
fn qs_bri_read() {
    BRI_VAL.set(-1);
    let Some(svc) = bri_connect() else {
        return;
    };
    BRI_VAL.set(bri_get(&svc));
    qs_bri_start();
}

fn monitor_bri_key() -> String {
    let m = super::monitors::target_monitor().monitor;
    format!("mon_{}x{}_{}_{}", m.right - m.left, m.bottom - m.top, m.left, m.top)
}

/// A request from the UI: the screen shows it at once, the worker follows,
/// and remembers the level per monitor in `[display_bri]` (`71-18` / `D6`).
fn qs_bri_set(v: i32) {
    if BRI_VAL.get() < 0 {
        return;
    }
    let nv = v.clamp(0, 100);
    BRI_VAL.set(nv);
    let store = crate::aether_settings::model::Store::new();
    let _ = store.set("display_bri", &monitor_bri_key(), Some(&nv.to_string()));
    if BRI_JOB.borrow().is_none() {
        qs_bri_start();
    }
    let job = BRI_JOB.borrow().as_ref().cloned();
    let Some(job) = job else {
        return;
    };
    job.target.store(nv, Ordering::SeqCst);
    let _ = unsafe { SetEvent(job.wake) };
}

/// The real value from the worker (WM_W12_BRI); ignored during a drag.
pub fn qs_bri_notify(wp: WPARAM, lp: LPARAM) {
    if PANEL_OPEN.get() != PN_QS || PAN_DRAG.get() {
        return;
    }
    let gen_ok = match BRI_JOB.borrow().as_ref() {
        Some(j) => j.gen == lp.0 as i32,
        None => false,
    };
    if !gen_ok {
        return;
    }
    BRI_VAL.set(wp.0 as i32);
    w12_invalidate(PAN.get(), None, false);
}

/// Stops the worker when Quick Settings closes; the UI doesn't wait.
pub fn qs_release() {
    let job = BRI_JOB.borrow_mut().take();
    if let Some(job) = job {
        job.stop.store(true, Ordering::SeqCst);
        let _ = unsafe { SetEvent(job.wake) };
    }
    BRI_VAL.set(-1);
}

// ---------------------------------------------------------------- night light, microphone, location, nearby sharing, switches

pub(super) const QS_MIC_SUB: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
pub(super) const QS_LOC_SUB: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location";
const QS_CDP_SUB: &str = r"Software\Microsoft\Windows\CurrentVersion\CDP";

/// Native Night Light state (src/shell/nightlight.rs).
fn qs_is_night_light_on() -> bool {
    crate::shell::nightlight::is_on()
}

/// Permission to use a device: `Deny` means blocked; without a key or value it is allowed.
pub(super) fn qs_consent_allowed(sub: &str) -> bool {
    match reg::get_string(sub, "Value") {
        Some(v) => !v.trim_end_matches('\0').eq_ignore_ascii_case("Deny"),
        None => true,
    }
}

/// Changes a permission: writes `Deny` when it is allowed and `Allow` when it is blocked.
pub(super) fn qs_toggle_consent(sub: &str) {
    let val = if qs_consent_allowed(sub) { "Deny" } else { "Allow" };
    reg::set_string(sub, "Value", val);
}

/// Nearby sharing is on when the DWORD `NearShareChannelUserAuthzPolicy` isn't zero.
fn qs_is_nearby_on() -> bool {
    reg::get_dword(QS_CDP_SUB, "NearShareChannelUserAuthzPolicy").is_some_and(|v| v != 0)
}

fn qs_toggle_nearby() {
    let nv: u32 = if qs_is_nearby_on() { 0 } else { 1 };
    reg::set_dword(QS_CDP_SUB, "NearShareChannelUserAuthzPolicy", nv);
}

/// The screen is being cast (technology 15/17), or this is a remote session.
fn qs_is_casting_active() -> bool {
    if unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0 {
        return true;
    }
    let mut path_count: u32 = 0;
    let mut mode_count: u32 = 0;
    let rc = unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) };
    if rc != ERROR_SUCCESS || path_count == 0 {
        return false;
    }
    // Zeroed buffers with the sizes from GetDisplayConfigBufferSizes.
    let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = (0..path_count).map(|_| unsafe { std::mem::zeroed() }).collect();
    let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = (0..mode_count).map(|_| unsafe { std::mem::zeroed() }).collect();
    let rc = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if rc != ERROR_SUCCESS {
        return false;
    }
    paths
        .iter()
        .take(path_count as usize)
        .any(|p| matches!(p.targetInfo.outputTechnology.0, 15 | 17))
}

pub(super) fn qs_toggle_airplane() {
    let on = !QS_AIRPLANE.get();
    QS_AIRPLANE.set(on);
    // kind == 99 switches both Wi-Fi and Bluetooth radios together in one worker pass
    rad_start(99, !on);
    qs_show_toast(if on { "Airplane mode: On" } else { "Airplane mode: Off" });
}

fn qs_toggle_hotspot() {
    let on = !super::qs_link::hotspot().on;
    super::qs_link::hotspot_set(on);
    qs_show_toast(if on { "Mobile hotspot: Turning on..." } else { "Mobile hotspot: Turning off..." });
}

fn qs_toggle_dnd() {
    let on = !super::qs_ops::dnd_is_on();
    QS_DND.set(on);
    super::qs_ops::dnd_set(on);
    qs_show_toast(if on { "Do not disturb: On" } else { "Do not disturb: Off" });
}

pub(super) fn qs_toggle_saver() {
    let on = !super::qs_ops::battery_saver_on();
    if !super::qs_ops::apply_battery_saver(on) {
        return qs_show_toast("Battery saver could not be changed");
    }
    QS_SAVER.set(on);
    qs_show_toast(if on { "Battery saver: On" } else { "Battery saver: Off" });
}

/// Dark or light, for programs and for Windows itself.
pub(crate) fn qs_toggle_dark() {
    let dark = !QS_DARK.get();
    if super::theme_fade::set_dark(dark, dark) {
        QS_DARK.set(dark);
    }
}

/// Master mute: reads the state and flips it.
pub(crate) fn qs_toggle_mute() {
    let ep = EP_VOL.borrow().clone();
    let Some(ep) = ep else {
        return;
    };
    let m = unsafe { ep.GetMute() }.map(|b| b.as_bool()).unwrap_or(false);
    let _ = unsafe { ep.SetMute(!m, std::ptr::null()) };
    MUTE.set(!m);
}

/// Dragging a slider: `lx` in content coordinates (without the panel's margin); PAN_DOWN says which slider.
pub fn qs_drag(lx: f32) {
    if super::qs_sub::drag(lx) {
        return;
    }
    let (l, r) = (QS_TRK_L.get(), QS_TRK_R.get());
    if r <= l {
        return;
    }
    let f = ((lx - l) / (r - l)).clamp(0.0, 1.0);
    if PAN_DOWN.get() == PAN_ID_BRI_TRACK {
        if BRI_VAL.get() < 0 {
            return;
        }
        if let Some(job) = BRI_JOB.borrow().as_ref() {
            // The worker doesn't read the value back during a drag.
            job.drag.store(true, Ordering::SeqCst);
        }
        qs_bri_set((f * 100.0).round() as i32);
    } else {
        let ep = EP_VOL.borrow().clone();
        let Some(ep) = ep else {
            return;
        };
        let _ = unsafe { ep.SetMasterVolumeLevelScalar(f, std::ptr::null()) };
        let v = (f * 100.0).round() as i32;
        VOL.set(v);
        if MUTE.get() && v > 0 {
            let _ = unsafe { ep.SetMute(false, std::ptr::null()) };
            MUTE.set(false);
        }
    }
    w12_invalidate(PAN.get(), None, false);
}

/// The end of a brightness drag: the worker reads the final value after a pause.
pub fn qs_drag_end() {
    if PAN_DOWN.get() != PAN_ID_BRI_TRACK {
        return;
    }
    if let Some(job) = BRI_JOB.borrow().as_ref() {
        job.drag.store(false, Ordering::SeqCst);
        let _ = unsafe { SetEvent(job.wake) };
    }
}

// ---------------------------------------------------------------- Wi-Fi and Bluetooth radios
// (Windows.Devices.Radios)
// Every WinRT call is on an MTA worker thread; async calls are polled briefly. The result is sent as WM_W12_RADIO.

/// Waits for an async operation, at most about 6 seconds; `true` on success.
fn rad_wait<T: Interface>(op: &T) -> bool {
    for _ in 0..300 {
        let st = async_status(op);
        if st == 1 {
            return true;
        }
        if st >= 2 {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    false
}

/// The radio worker: asks for access when needed, changes the radio `kind`, then reads the state.
fn rad_work(kind: i32, on: bool, wifi: &mut i32, bt: &mut i32) {
    if kind != 0 {
        if let Ok(op) = Radio::RequestAccessAsync() {
            rad_wait(&op);
        }
    }
    let Ok(op) = Radio::GetRadiosAsync() else {
        return;
    };
    if !rad_wait(&op) {
        return;
    }
    let Ok(radios) = op.GetResults() else {
        return;
    };
    let n = radios.Size().unwrap_or(0);
    for i in 0..n {
        let Ok(r) = radios.GetAt(i) else {
            continue;
        };
        let k = r.Kind().map(|k| k.0).unwrap_or(0);
        if k == kind || (kind == 99 && (k == 1 || k == 3)) {
            if let Ok(so) = r.SetStateAsync(RadioState(if on { 1 } else { 2 })) {
                rad_wait(&so);
            }
        }
        let rs = r.State().map(|v| v.0).unwrap_or(0);
        if k == 1 {
            *wifi = if *wifi == 1 || rs == 1 { 1 } else { 0 };
        } else if k == 3 {
            *bt = if *bt == 1 || rs == 1 { 1 } else { 0 };
        }
    }
}

/// The radio worker's result (Wi-Fi, Bluetooth) goes to the main window; +1, so that -1 (unknown) fits into WPARAM.
fn rad_thread(kind: i32, on: bool) {
    let mut wifi = -1;
    let mut bt = -1;
    if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
        rad_work(kind, on, &mut wifi, &mut bt);
        unsafe { RoUninitialize() };
    }
    let posted = unsafe {
        PostMessageW(
            Some(MSG.get()),
            WM_W12_RADIO,
            WPARAM((wifi + 1) as usize),
            LPARAM((bt + 1) as isize),
        )
    };
    if posted.is_err() {
        RAD_BUSY.store(0, Ordering::SeqCst);
    }
}

/// Starts the radio worker: `kind` 0 only reads, 1 Wi-Fi, 3 Bluetooth. `false` while the worker is busy.
pub fn rad_start(kind: i32, on: bool) -> bool {
    if RAD_BUSY.compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return false;
    }
    let spawned = std::thread::Builder::new()
        .name("w12-radio".into())
        .spawn(move || rad_thread(kind, on))
        .is_ok();
    if !spawned {
        RAD_BUSY.store(0, Ordering::SeqCst);
        return false;
    }
    if kind != 0 {
        RAD_PEND_KIND.set(kind);
        RAD_PEND_ON.set(on as i32);
    }
    true
}

/// A notch message when a radio changed. Only when the old and new state are known (0 = off, 1 = on, -1 = unknown). A
/// failed reading looks like off, so a wrong message is possible.
fn radio_toast(was: i32, now: i32, name: &str, glyph: u16) {
    if (was == 0 || was == 1) && (now == 0 || now == 1) && was != now {
        let text = format!("{name}: {}", if now == 1 { "On" } else { "Off" });
        super::hotkeys::hk_toast(&text, glyph);
    }
}

/// The radio worker's result (WM_W12_RADIO), from the window procedure.
pub fn qs_radio_notify(wp: WPARAM, lp: LPARAM) {
    let was = RAD_WIFI.get();
    let bt_was = RAD_BT.get();
    RAD_WIFI.set(wp.0 as i32 - 1);
    RAD_BT.set(lp.0 as i32 - 1);
    RAD_PEND_KIND.set(0);
    RAD_BUSY.store(0, Ordering::SeqCst);
    wifi_radio_changed(was);
    radio_toast(was, RAD_WIFI.get(), "Wi-Fi", 0xE701);
    radio_toast(bt_was, RAD_BT.get(), "Bluetooth", 0xE702);
    let open = PANEL_OPEN.get();
    if (open == PN_QS || open == PN_WIFI) && !PAN.get().0.is_null() {
        w12_invalidate(PAN.get(), None, false);
    }
}

// ---------------------------------------------------------------- what tiles and controls do

/// A tap on a tile.
fn qs_tile_act(d: &QsTileDef) {
    match d.kind {
        QK_DARK => {
            qs_toggle_dark();
            qs_show_toast(if QS_DARK.get() { "Dark mode: On" } else { "Dark mode: Off" });
        }
        QK_AIRPLANE => qs_toggle_airplane(),
        QK_HOTSPOT => qs_toggle_hotspot(),
        QK_NIGHT => {
            let on = crate::shell::nightlight::toggle();
            if on {
                qs_show_toast(&format!("Night light: On ({}K)", crate::shell::nightlight::current_kelvin()));
            } else {
                qs_show_toast("Night light: Off");
            }
        }
        QK_DND => qs_toggle_dnd(),
        QK_NEARBY => {
            qs_toggle_nearby();
            qs_show_toast(if qs_is_nearby_on() { "Nearby sharing: On" } else { "Nearby sharing: Off" });
        }
        QK_SAVER => qs_toggle_saver(),
        QK_MIC => {
            qs_toggle_consent(QS_MIC_SUB);
            let allowed = qs_consent_allowed(QS_MIC_SUB);
            super::qs_ops::set_mic_endpoint_mute(!allowed);
            qs_show_toast(if allowed { "Microphone: Active" } else { "Microphone: Muted & blocked" });
        }
        QK_LOC => {
            qs_toggle_consent(QS_LOC_SUB);
            qs_show_toast(if qs_consent_allowed(QS_LOC_SUB) { "Location access: Allowed" } else { "Location access: Blocked" });
        }
        QK_SUB => {
            super::qs_sub::open(d.page);
        }
        QK_RADIO => {
            let known = if d.radio == 1 { RAD_WIFI.get() } else { RAD_BT.get() };
            if known < 0 && RAD_BUSY.load(Ordering::SeqCst) == 0 {
                return qs_show_toast(if d.radio == 1 { "This PC has no Wi-Fi that can be switched" } else { "This PC has no Bluetooth that can be switched" });
            }
            let will_be_on = !qs_on(d);
            if rad_start(d.radio, will_be_on) {
                if d.radio == 1 {
                    qs_show_toast(if will_be_on { "Wi-Fi: On" } else { "Wi-Fi: Off" });
                } else if d.radio == 3 {
                    qs_show_toast(if will_be_on { "Bluetooth: On" } else { "Bluetooth: Off" });
                }
                w12_invalidate(PAN.get(), None, false);
            }
        }
        _ => {}
    }
}

/// Is `id` a Quick Settings tile?
pub fn qs_is_tile(id: i32) -> bool {
    id >= PAN_ID_QS_TILE && (id - PAN_ID_QS_TILE) < QS_NTILE as i32
}

/// Holding a tile: its page opens in this panel.
pub fn qs_tile_hold(id: i32) {
    if QS_EDIT_TILES.get() || !qs_is_tile(id) {
        return;
    }
    let d = &G_QS_TILES[(id - PAN_ID_QS_TILE) as usize];
    match d.page {
        PAGE_WIFI => panel_open(PN_WIFI, PAN_ANCHOR.get(), PAN_BAR.get()),
        SUB_NONE => qs_tile_act(d),
        page => super::qs_sub::open(page),
    }
}

/// A click on something in Quick Settings.
pub fn qs_activate(id: i32) {
    if super::qs_sub::activate(id) {
        return;
    }
    if qs_is_tile(id) {
        let idx = (id - PAN_ID_QS_TILE) as usize;
        if QS_EDIT_TILES.get() {
            qs_toggle_hidden(idx);
        } else {
            qs_tile_act(&G_QS_TILES[idx]);
        }
        return;
    }
    match id {
        PAN_ID_VOL_MUTE => qs_toggle_mute(),
        PAN_ID_QS_EDIT => {
            QS_EDIT_TILES.set(!QS_EDIT_TILES.get());
            qs_clamp_scroll();
            if !PAN.get().0.is_null() {
                w12_invalidate(PAN.get(), None, false);
            }
        }
        PAN_ID_QS_RESET => qs_reset_hidden(),
        PAN_ID_QS_SET => {
            QS_EDIT_TILES.set(false);
            panel_close();
            super::core_c3b::open_aether_settings(None);
        }
        PAN_ID_QS_WINDOWS => {
            panel_close();
            crate::to_windows::ask();
        }
        PAN_ID_QS_AUDIO => {
            super::qs_sub::open(super::qs_sub::SUB_AUDIO);
        }
        PAN_ID_BRI_ICON => super::qs_sub::open(SUB_DISPLAY),
        _ => {} // PAN_ID_VOL_TRACK and PAN_ID_BRI_TRACK: qs_drag has handled a click on the track
    }
}

// ---------------------------------------------------------------- audio, sizes, wheel and pop-ups

/// The name of the default playback device, at most 127 UTF-16 units.
fn qs_audio_name() {
    QS_OUT.borrow_mut().clear();
    let Some(en) = DEV_ENUM.borrow().clone() else {
        return;
    };
    let Ok(dev) = (unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }) else {
        return;
    };
    let Ok(ps) = (unsafe { dev.OpenPropertyStore(STGM_READ) }) else {
        return;
    };
    if let Ok(mut v) = unsafe { ps.GetValue(&PKEY_Device_FriendlyName) } {
        unsafe {
            let p = v.Anonymous.Anonymous.Anonymous.pwszVal.0;
            if v.Anonymous.Anonymous.vt.0 == VT_LPWSTR.0 && !p.is_null() {
                let mut len = 0usize;
                while len < 127 && *p.add(len) != 0 {
                    len += 1;
                }
                *QS_OUT.borrow_mut() = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
            }
            let _ = PropVariantClear(&mut v);
        }
    }
}

/// The size of Quick Settings; reads theme, energy saver, brightness and the audio name first.
pub fn qs_measure(cw: &mut i32, ch: &mut i32) {
    *cw = sd(QS_W);
    QS_DARK.set(!windows_uses_light());
    let mut sps = SYSTEM_POWER_STATUS::default();
    let ok = unsafe { GetSystemPowerStatus(&mut sps) }.is_ok();
    QS_SAVER.set(ok && (sps.SystemStatusFlag & 1) != 0 || super::qs_ops::battery_saver_on());
    QS_DND.set(super::qs_ops::dnd_is_on());
    qs_bri_read();
    qs_audio_name();
    super::qs_sub::refresh_bt();
    super::qs_ops::vpn_refresh();
    super::qs_link::hotspot_refresh();
    super::nightlight::follow_windows();
    rad_start(0, false); // the radios are read in the background; the tiles change when the result arrives
    let work = super::monitors::target_monitor().work;
    let lay = qs_vlayout(s(96.0), work.bottom - work.top, BRI_VAL.get() >= 0);
    QS_VP_H.set(lay.vp_h);
    *ch = lay.total_h;
    QS_EDIT_TILES.set(false);
    QS_SCROLL.set(0);
    QS_SCROLL_CUR.set(0.0);
    qs_clamp_scroll();
}

/// Size of the panel with every row, for the pictures.
#[cfg(debug_assertions)]
pub fn sample_size() -> (i32, i32) {
    (BRI_VAL.set(70), QS_DARK.set(true));
    *QS_OUT.borrow_mut() = "Speakers (Realtek Audio)".into();
    let l = qs_vlayout(s(96.0), 1040, true);
    QS_VP_H.set(l.vp_h);
    (sd(QS_W), l.total_h)
}

/// Collects small wheel steps for volume and brightness.
static QS_WHEEL_ACC: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static QS_SCROLL_CUR: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static QS_SCROLL_T: SyncCell<Cell<Option<std::time::Instant>>> = SyncCell::new(Cell::new(None));

pub fn qs_scroll_tick() -> bool {
    if super::qs_sub::is_open() {
        return false;
    }
    let now = std::time::Instant::now();
    let dt = QS_SCROLL_T
        .get()
        .map(|p| now.duration_since(p).as_secs_f32())
        .unwrap_or(0.008);
    QS_SCROLL_T.set(Some(now));
    let tgt = QS_SCROLL.get() as f32;
    let cur = QS_SCROLL_CUR.get();
    if (tgt - cur).abs() > 0.35 {
        QS_SCROLL_CUR.set(aether_core::anim::exp_smooth(cur, tgt, 20.0, dt));
        true
    } else {
        QS_SCROLL_CUR.set(tgt);
        false
    }
}

/// Mouse wheel. Over Volume or Brightness it changes the value by 2% per notch (small touchpad steps are collected),
/// elsewhere it scrolls the tiles. `ly` = y in content coordinates.
pub fn qs_wheel(delta: i32, ly: i32) {
    let y = ly as f32;
    let on_vol = y >= QS_VOL_T.get() && y < QS_VOL_B.get();
    let on_bri = BRI_VAL.get() >= 0 && y >= QS_BRI_T.get() && y < QS_BRI_B.get();
    if on_vol || on_bri {
        let unit = WHEEL_DELTA as i32 / 2;
        let acc = QS_WHEEL_ACC.get() + delta;
        let d = acc / unit;
        QS_WHEEL_ACC.set(acc - d * unit);
        if d == 0 {
            return;
        }
        if on_bri {
            qs_bri_set(BRI_VAL.get() + d);
            return;
        }
        let Some(ep) = EP_VOL.borrow().clone() else {
            return;
        };
        let v = (VOL.get() + d).clamp(0, 100);
        let _ = unsafe { ep.SetMasterVolumeLevelScalar(v as f32 / 100.0, std::ptr::null()) };
        VOL.set(v);
        if MUTE.get() && v > 0 {
            let _ = unsafe { ep.SetMute(false, std::ptr::null()) };
            MUTE.set(false);
        }
        return;
    }
    // One notch = 56 dip; delta * 56 / WHEEL_DELTA, rounded to the nearest.
    let steps = (delta as f64 * sd(56) as f64 / WHEEL_DELTA as f64).round() as i32;
    QS_SCROLL.set(QS_SCROLL.get() - steps);
    qs_clamp_scroll();
    QS_SCROLL_T.set(Some(std::time::Instant::now()));
    super::panel::panel_sub_anim_kick();
    PAN_HOV.set(-1); // the old click boxes don't fit the new scroll position
}

/// Short message: at most 63 characters; it expires after 1800 ms, with a timer of 1900 ms.
pub(super) fn qs_show_toast(msg: &str) {
    *QS_TOAST_MSG.borrow_mut() = msg.chars().take(63).collect();
    QS_TOAST_EXPIRY.set(unsafe { GetTickCount64() } + QS_TOAST_LIFE_MS);
    if !PAN.get().0.is_null() {
        unsafe { SetTimer(Some(PAN.get()), QS_TOAST_TIMER, QS_TOAST_TIMER_MS, None) };
        w12_invalidate(PAN.get(), None, false);
    }
}

// ---------------------------------------------------------------- drawing

/// Is a tile on? The radio tiles use the worker's expected result while it runs.
fn qs_on(d: &QsTileDef) -> bool {
    match d.st {
        QST_WIFI => {
            if RAD_PEND_KIND.get() == 1 {
                return RAD_PEND_ON.get() != 0;
            }
            let w = RAD_WIFI.get();
            if w >= 0 {
                w == 1
            } else {
                NET.get() == NET_WIFI
            }
        }
        QST_BT => {
            if RAD_PEND_KIND.get() == 3 {
                return RAD_PEND_ON.get() != 0;
            }
            RAD_BT.get() == 1
        }
        QST_DARK => QS_DARK.get(),
        QST_SAVER => QS_SAVER.get(),
        QST_AIRPLANE => QS_AIRPLANE.get(),
        QST_HOTSPOT => super::qs_link::hotspot().on,
        QST_NIGHT => qs_is_night_light_on(),
        QST_DND => super::qs_ops::dnd_is_on(),
        QST_NEARBY => qs_is_nearby_on(),
        QST_MIC => qs_consent_allowed(QS_MIC_SUB),
        QST_LOC => qs_consent_allowed(QS_LOC_SUB),
        QST_CAST => qs_is_casting_active(),
        QST_VPN => super::qs_ops::vpn_is_any_connected(),
        _ => false,
    }
}

/// One slider: icon (can be clicked when `icon_id` >= 0), label, track and percentage.
#[allow(clippy::too_many_arguments)]
fn qs_slider(
    cw: i32,
    t: i32,
    b: i32,
    glyph_ch: u16,
    icon_id: i32,
    label: &str,
    val: i32,
    dim: bool,
    track_id: i32,
) {
    let c = *PALETTE.borrow();
    let pad = sd(QS_PAD);
    let cy = (t + b) as f32 * 0.5;
    let (tf, bf) = (t as f32, b as f32);
    if icon_id >= 0 {
        pan_hover((pad - sd(4)) as f32, tf, (pad + sd(26)) as f32, bf, sf(10.0), icon_id);
    }
    glyph(
        glyph_ch,
        TF_GLYPH_MD.borrow().as_ref(),
        (pad + sd(11)) as f32,
        cy,
        sd(12) as f32,
        if dim { c.sub2 } else { c.glyph },
        1.0,
    );
    text(
        label,
        TF_S.borrow().as_ref(),
        (pad + sd(34)) as f32,
        tf,
        (pad + sd(112)) as f32,
        bf,
        c.text,
        1.0,
    );
    let (trk_li, trk_ri) = qs_slider_cols(s(96.0), cw);
    let trk_l = trk_li as f32;
    let trk_r = trk_ri as f32;
    QS_TRK_L.set(trk_l);
    QS_TRK_R.set(trk_r);
    pan_hit(trk_l - sf(10.0), tf, trk_r + sf(10.0), bf, track_id);
    let press = PAN_DOWN.get() == track_id;
    let hot = press || PAN_HOV.get() == track_id;
    let bh = sf(4.0);
    let frac = if val < 0 {
        0.0
    } else if val > 100 {
        1.0
    } else {
        val as f32 / 100.0
    };
    let kx = (trk_l + frac * (trk_r - trk_l)).round();
    let fill = if dim { c.sub2 } else { c.accent };
    fill_rr(trk_l, cy - bh * 0.5, trk_r, cy + bh * 0.5, bh * 0.5, c.track, 1.0);
    if kx - trk_l > bh {
        fill_rr(trk_l, cy - bh * 0.5, kx, cy + bh * 0.5, bh * 0.5, fill, 1.0);
    }
    // A handle like in Windows 11: a solid neutral disc with a thin edge and a soft shadow; the dot inside grows
    // under the pointer.
    let ko = sf(10.0);
    let ki = if press {
        sf(4.5)
    } else if hot {
        sf(6.5)
    } else {
        sf(5.5)
    };
    let disc = if LIGHT.get() {
        rgba(255, 255, 255, 1.0)
    } else {
        rgba(66, 72, 110, 1.0)
    };
    fill_rr(kx - ko, cy - ko + sf(1.0), kx + ko, cy + ko + sf(1.0), ko, c.shadow, 0.6);
    fill_rr(kx - ko, cy - ko, kx + ko, cy + ko, ko, disc, 1.0);
    let ring = D2D1_ELLIPSE {
        point: Vector2 { X: kx, Y: cy },
        radiusX: ko - 0.5,
        radiusY: ko - 0.5,
    };
    set_color(c.line, 1.0);
    {
        let rt_g = RT.borrow();
        let br_g = BR.borrow();
        if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
            let brush: &ID2D1Brush = br;
            unsafe { rt.DrawEllipse(&ring, brush, 1.0, None::<&ID2D1StrokeStyle>) };
        }
    }
    fill_rr(kx - ki, cy - ki, kx + ki, cy + ki, ki, fill, 1.0);
    let pct = if val < 0 {
        "--".to_string()
    } else {
        format!("{}%", val)
    };
    text(
        &pct,
        TF_SSC.borrow().as_ref(),
        (cw - pad - sd(38)) as f32,
        tf,
        (cw - pad) as f32,
        bf,
        if press { c.text } else { c.sub },
        1.0,
    );
}

/// Bottom row: ~72% Audio output selector pill on left + compact Mute toggle switch pill on right.
fn qs_audio_row(cw: i32, t: i32, b: i32) {
    let c = *PALETTE.borrow();
    let l = sd(QS_PAD) as f32;
    let total_r = (cw - sd(QS_PAD)) as f32;
    let gap = sf(8.0);
    let mute_w = sf(102.0);
    let aud_r = total_r - mute_w - gap;
    let cy = (t + b) as f32 * 0.5;
    let (tf, bf) = (t as f32, b as f32);

    // Left: Audio output pill
    fill_rr(l, tf, aud_r, bf, sf(12.0), c.chip, 1.0);
    stroke_rr(l, tf, aud_r, bf, sf(12.0), c.sep, 0.9, sf(1.0));
    pan_hover(l, tf, aud_r, bf, sf(12.0), PAN_ID_QS_AUDIO);
    glyph(0xE7F5, TF_GLYPH_MD.borrow().as_ref(), l + sf(20.0), cy, sf(9.5), c.glyph, 1.0);
    text(
        "Audio output",
        TF_XS.borrow().as_ref(),
        l + sf(38.0),
        tf + sf(4.0),
        aud_r - sf(24.0),
        cy,
        c.sub,
        1.0,
    );
    let out = QS_OUT.borrow().clone();
    let shown: &str = if out.is_empty() {
        "No output device"
    } else {
        &out
    };
    text(
        shown,
        TF_S.borrow().as_ref(),
        l + sf(38.0),
        cy,
        aud_r - sf(24.0),
        bf - sf(4.0),
        c.text,
        1.0,
    );
    glyph(0xE76C, TF_GLYPH_SM.borrow().as_ref(), aud_r - sf(14.0), cy, sf(7.5), c.sub, 1.0);

    // Right: Compact Mute toggle switch pill (matching conoth bagian quick settings.jpeg)
    let ml = aud_r + gap;
    let muted = MUTE.get();
    fill_rr(ml, tf, total_r, bf, sf(12.0), if muted { c.accent_soft } else { c.chip }, 1.0);
    stroke_rr(ml, tf, total_r, bf, sf(12.0), if muted { c.accent } else { c.sep }, 0.9, sf(1.0));
    pan_hover(ml, tf, total_r, bf, sf(12.0), PAN_ID_VOL_MUTE);
    text("Mute", TF_XS.borrow().as_ref(), ml + sf(10.0), tf, ml + sf(52.0), bf, if muted { c.accent } else { c.text }, 1.0);
    // Pill toggle switch track + circular knob
    let sw_w = sf(34.0);
    let sw_h = sf(18.0);
    let sw_r = total_r - sf(10.0);
    let sw_l = sw_r - sw_w;
    let sw_t = cy - sw_h * 0.5;
    let sw_b = cy + sw_h * 0.5;
    fill_rr(sw_l, sw_t, sw_r, sw_b, sw_h * 0.5, if muted { c.accent } else { c.track }, 1.0);
    let knob_r = sf(6.5);
    let kx = if muted { sw_r - sf(9.0) } else { sw_l + sf(9.0) };
    fill_rr(kx - knob_r, cy - knob_r, kx + knob_r, cy + knob_r, knob_r, if muted { QS_ON_INK } else { c.text }, 0.95);
}

/// One tile: icon at the top center, label below. The click box is only the part visible in the viewport `[vt, vb]`.
/// Only tiles that are on use the accent.
fn qs_tile(i: usize, x0: f32, y0: f32, x1: f32, y1: f32, vt: f32, vb: f32) {
    let d = &G_QS_TILES[i];
    let c = *PALETTE.borrow();
    let id = PAN_ID_QS_TILE + i as i32;
    let editing = QS_EDIT_TILES.get();
    let hidden = editing && qs_is_hidden(i);
    let on = if editing { !hidden } else { qs_on(d) };
    let rad = sf(12.0);
    let ct = if y0 < vt { vt } else { y0 };
    let cb = if y1 > vb { vb } else { y1 };
    if cb > ct {
        pan_hit(x0, ct, x1, cb, id);
    }
    let bg_alpha = if hidden { 0.42 } else { 1.0 };
    let fg_alpha = if hidden { 0.50 } else { 1.0 };
    let bg_col = if editing {
        c.chip
    } else if on {
        c.accent
    } else {
        c.chip
    };
    fill_rr(x0, y0, x1, y1, rad, bg_col, bg_alpha);
    if editing && !hidden {
        stroke_rr(x0 + 0.5, y0 + 0.5, x1 - 0.5, y1 - 0.5, rad, c.accent, 0.85, sf(1.3));
    } else if editing {
        stroke_rr(x0 + 0.5, y0 + 0.5, x1 - 0.5, y1 - 0.5, rad, c.sep, 0.65, sf(1.0));
    } else if !on {
        stroke_rr(x0 + 0.5, y0 + 0.5, x1 - 0.5, y1 - 0.5, rad, c.sep, 0.85, sf(1.0));
    }
    if PAN_DOWN.get() == id {
        fill_rr(x0, y0, x1, y1, rad, c.press, 1.0);
    } else if PAN_HOV.get() == id {
        fill_rr(x0, y0, x1, y1, rad, c.hover, 1.0);
    }
    // 6-dot drag grip on top-left for Pinned tiles in Edit Mode (matching conoth bagian quick settings.jpeg)
    if editing && !hidden {
        for r_dot in 0..3 {
            for c_dot in 0..2 {
                let dx = x0 + sf(7.0) + c_dot as f32 * sf(3.5);
                let dy = y0 + sf(7.0) + r_dot as f32 * sf(3.5);
                fill_rr(dx, dy, dx + sf(1.8), dy + sf(1.8), sf(0.9), c.sub2, 0.85);
            }
        }
    }
    let ink = if !editing && on { QS_ON_INK } else { c.text };
    let mid = (x0 + x1) * 0.5;
    if d.glyph != 0 {
        let gc = if !editing && on { QS_ON_INK } else { c.glyph };
        glyph(d.glyph, TF_GLYPH_MD.borrow().as_ref(), mid, y0 + sf(20.0), sf(9.5), gc, fg_alpha);
    } else {
        // Energy saver: a battery icon on a background in the theme's color.
        let bg = if !editing && on {
            c.accent
        } else if LIGHT.get() {
            rgba(251, 250, 254, 1.0)
        } else {
            rgba(30, 35, 66, 1.0)
        };
        let gc = if !editing && on { QS_ON_INK } else { c.glyph };
        draw_battery(mid, y0 + sf(20.0), sf(19.0), gc, bg);
    }
    let dyn_lbl;
    let lbl = if d.st == QST_BT {
        dyn_lbl = super::qs_sub::bt_tile_label(on);
        dyn_lbl.as_str()
    } else {
        d.label
    };
    text(
        lbl,
        TF_XSC.borrow().as_ref(),
        x0 + sf(3.0),
        y1 - sf(25.0),
        x1 - sf(3.0),
        y1 - sf(7.0),
        ink,
        fg_alpha,
    );
    if editing {
        let br = sf(8.0);
        let bx = x1 - sf(12.0);
        let by = y0 + sf(12.0);
        fill_rr(
            bx - br,
            by - br,
            bx + br,
            by + br,
            br,
            if hidden { c.line } else { c.accent },
            if hidden { 0.8 } else { 1.0 },
        );
        glyph(
            if hidden { 0xE710 } else { 0xE73E },
            TF_GLYPH_SM.borrow().as_ref(),
            bx,
            by,
            sf(5.5),
            if hidden { c.text } else { QS_ON_INK },
            1.0,
        );
    }
}

/// Wide single-piece hero pill for Wi-Fi or Bluetooth (Part F1: NO `|` divider and NO `>` chevron).
/// Single click toggles ON/OFF; ~350ms hold or right-click opens its in-place sub-page.
fn qs_hero_pill(i: usize, x0: f32, y0: f32, x1: f32, y1: f32, vt: f32, vb: f32) {
    let d = &G_QS_TILES[i];
    let c = *PALETTE.borrow();
    let id = PAN_ID_QS_TILE + i as i32;
    let on = qs_on(d);
    let rad = sf(14.0);
    let ct = if y0 < vt { vt } else { y0 };
    let cb = if y1 > vb { vb } else { y1 };
    if cb > ct {
        pan_hit(x0, ct, x1, cb, id);
    }
    fill_rr(x0, y0, x1, y1, rad, if on { c.accent } else { c.chip }, 1.0);
    if !on {
        stroke_rr(x0 + 0.5, y0 + 0.5, x1 - 0.5, y1 - 0.5, rad, c.sep, 0.9, sf(1.0));
    } else {
        stroke_rr(x0 + 0.5, y0 + 0.5, x1 - 0.5, y1 - 0.5, rad, rgba(255, 255, 255, 0.22), 1.0, sf(1.0));
    }
    if PAN_DOWN.get() == id {
        fill_rr(x0, y0, x1, y1, rad, c.press, 1.0);
    } else if PAN_HOV.get() == id {
        fill_rr(x0, y0, x1, y1, rad, c.hover, 1.0);
    }
    let ink = if on { QS_ON_INK } else { c.text };
    let sub_ink = if on { rgba(255, 255, 255, 0.80) } else { c.sub };
    let gc = if on { QS_ON_INK } else { c.glyph };
    let cy = (y0 + y1) * 0.5;
    glyph(d.glyph, TF_GLYPH_MD.borrow().as_ref(), x0 + sf(22.0), cy, sf(10.5), gc, 1.0);
    let sub = if d.st == QST_WIFI {
        if on {
            let ssid = SSID.borrow().clone();
            if ssid.is_empty() { "Available".to_string() } else { ssid }
        } else {
            "Off".to_string()
        }
    } else if d.st == QST_BT {
        if on {
            let lbl = super::qs_sub::bt_tile_label(true);
            if lbl.eq_ignore_ascii_case("Bluetooth") { "On".to_string() } else { lbl }
        } else {
            "Off".to_string()
        }
    } else {
        String::new()
    };
    text(d.label, TF_SS.borrow().as_ref(), x0 + sf(42.0), y0 + sf(9.0), x1 - sf(10.0), cy + sf(1.0), ink, 1.0);
    text(&sub, TF_XS.borrow().as_ref(), x0 + sf(42.0), cy + sf(1.0), x1 - sf(10.0), y1 - sf(8.0), sub_ink, 1.0);
}

/// The grid of tiles: 2 wide hero pills (Wi-Fi & Bluetooth) + 4-column scrollable grid;
/// in Edit Mode, split clearly into "Pinned on Top" and "Scrollable Drawer (Hidden / Scroll to View)".
fn qs_tiles(cw: i32, vp_t: i32, vp_b: i32) {
    let pad = sd(QS_PAD);
    let gap = sd(QS_TGAP);
    let th = sd(QS_TILEH);
    let tw = (cw - 2 * pad - (QS_TCOLS - 1) * gap) / QS_TCOLS;
    let scroll = QS_SCROLL_CUR.get();
    let pal = *PALETTE.borrow();

    if QS_EDIT_TILES.get() {
        let pinned: Vec<usize> = (0..QS_NTILE).filter(|&i| !qs_is_hidden(i)).collect();
        let hidden: Vec<usize> = (0..QS_NTILE).filter(|&i| qs_is_hidden(i)).collect();
        let mut cy = vp_t as f32 - scroll;

        // Section 1: Pinned on Top
        text("Pinned on Top", TF_SS.borrow().as_ref(), pad as f32, cy, (cw - pad) as f32, cy + sf(20.0), pal.sub, 1.0);
        cy += sf(24.0);
        for (slot, i) in pinned.iter().copied().enumerate() {
            let r = slot as i32 / QS_TCOLS;
            let c = slot as i32 % QS_TCOLS;
            let x0 = (pad + c * (tw + gap)) as f32;
            let y0 = cy + (r * (th + gap)) as f32;
            qs_tile(i, x0, y0, x0 + tw as f32, y0 + th as f32, vp_t as f32, vp_b as f32);
        }
        let p_rows = ((pinned.len() as i32 + QS_TCOLS - 1) / QS_TCOLS).max(1);
        cy += (p_rows * th + (p_rows - 1).max(0) * gap) as f32 + sf(12.0);
        fill_rr(pad as f32, cy, (cw - pad) as f32, cy + sf(1.0), 0.0, pal.sep, 0.85);
        cy += sf(8.0);

        // Section 2: Scrollable Drawer (Hidden / Scroll to View)
        text(
            "Scrollable Drawer (Hidden / Scroll to View)",
            TF_SS.borrow().as_ref(),
            pad as f32,
            cy,
            (cw - pad) as f32,
            cy + sf(20.0),
            pal.sub,
            1.0,
        );
        cy += sf(24.0);
        if hidden.is_empty() {
            text(
                "Click any pinned tile above to move it here.",
                TF_XS.borrow().as_ref(),
                pad as f32,
                cy,
                (cw - pad) as f32,
                cy + sf(24.0),
                pal.sub2,
                1.0,
            );
        } else {
            for (slot, i) in hidden.iter().copied().enumerate() {
                let r = slot as i32 / QS_TCOLS;
                let c = slot as i32 % QS_TCOLS;
                let x0 = (pad + c * (tw + gap)) as f32;
                let y0 = cy + (r * (th + gap)) as f32;
                qs_tile(i, x0, y0, x0 + tw as f32, y0 + th as f32, vp_t as f32, vp_b as f32);
            }
        }
        return;
    }

    let items = qs_visible_tiles();
    let has_hero = items.contains(&0) && items.contains(&1);
    if has_hero {
        let hero_w = (cw - 2 * pad - gap) as f32 * 0.5;
        let hy0 = vp_t as f32 - scroll;
        qs_hero_pill(0, pad as f32, hy0, pad as f32 + hero_w, hy0 + th as f32, vp_t as f32, vp_b as f32);
        qs_hero_pill(1, pad as f32 + hero_w + gap as f32, hy0, (cw - pad) as f32, hy0 + th as f32, vp_t as f32, vp_b as f32);
        let rest_y0 = vp_t + th + gap;
        for (slot, i) in items.into_iter().filter(|&idx| idx != 0 && idx != 1).enumerate() {
            let r = slot as i32 / QS_TCOLS;
            let c = slot as i32 % QS_TCOLS;
            let x0 = (pad + c * (tw + gap)) as f32;
            let y0 = (rest_y0 + r * (th + gap)) as f32 - scroll;
            qs_tile(i, x0, y0, x0 + tw as f32, y0 + th as f32, vp_t as f32, vp_b as f32);
        }
        return;
    }
    for (slot, i) in items.into_iter().enumerate() {
        let r = slot as i32 / QS_TCOLS;
        let c = slot as i32 % QS_TCOLS;
        let x0 = (pad + c * (tw + gap)) as f32;
        let y0 = (vp_t + r * (th + gap)) as f32 - scroll;
        qs_tile(i, x0, y0, x0 + tw as f32, y0 + th as f32, vp_t as f32, vp_b as f32);
    }
}

/// Scroll indicator: only when the content is taller than the viewport.
fn qs_scroll_bar(w: f32, vp_t: i32, vp_b: i32) {
    let m = qs_max_scroll();
    if m <= 0 {
        return;
    }
    let c = *PALETTE.borrow();
    let vh = (vp_b - vp_t) as f32;
    let total = qs_content_h() as f32;
    let mut th = vh * vh / total;
    if th < sf(28.0) {
        th = sf(28.0);
    }
    let ty = vp_t as f32 + (vh - th) * QS_SCROLL_CUR.get() / m as f32;
    let x0 = w - sf(9.0);
    let x1 = w - sf(6.0);
    fill_rr(x0, ty, x1, ty + th, (x1 - x0) * 0.5, c.sub2, 0.8);
}

/// The title "Quick Settings" and the edit / settings icons.
fn qs_header(cw: i32, t: i32, b: i32) {
    let c = *PALETTE.borrow();
    let l = sd(QS_PAD) as f32;
    let r = (cw - sd(QS_PAD)) as f32;
    if QS_EDIT_TILES.get() {
        text(
            "Edit Quick Settings",
            TF_T2.borrow().as_ref(),
            l,
            t as f32,
            r - sf(132.0),
            b as f32,
            c.text,
            1.0,
        );
        let (rx0, rx1) = (r - sf(126.0), r - sf(66.0));
        fill_rr(rx0, t as f32 + sf(3.0), rx1, b as f32 - sf(3.0), sf(10.0), c.chip, 1.0);
        pan_hover(rx0, t as f32 + sf(3.0), rx1, b as f32 - sf(3.0), sf(10.0), PAN_ID_QS_RESET);
        text("Reset", TF_SSC.borrow().as_ref(), rx0, t as f32, rx1, b as f32, c.text, 1.0);
        let (dx0, dx1) = (r - sf(60.0), r);
        fill_rr(dx0, t as f32 + sf(3.0), dx1, b as f32 - sf(3.0), sf(10.0), c.accent, 1.0);
        pan_hover(dx0, t as f32 + sf(3.0), dx1, b as f32 - sf(3.0), sf(10.0), PAN_ID_QS_EDIT);
        text("Done", TF_SSC.borrow().as_ref(), dx0, t as f32, dx1, b as f32, QS_ON_INK, 1.0);
        return;
    }
    text(
        "Quick Settings",
        TF_T2.borrow().as_ref(),
        l,
        t as f32,
        r - sf(74.0),
        b as f32,
        c.text,
        1.0,
    );
    pan_hover(r - sf(66.0), t as f32, r - sf(34.0), b as f32, sf(10.0), PAN_ID_QS_EDIT);
    glyph(
        0xE70F,
        TF_GLYPH_MD.borrow().as_ref(),
        r - sf(50.0),
        (t + b) as f32 * 0.5,
        sf(9.5),
        c.glyph,
        1.0,
    );
    pan_hover(r - sf(32.0), t as f32, r, b as f32, sf(10.0), PAN_ID_QS_SET);
    glyph(
        0xE713,
        TF_GLYPH_MD.borrow().as_ref(),
        r - sf(16.0),
        (t + b) as f32 * 0.5,
        sf(10.0),
        c.glyph,
        1.0,
    );
}

/// Clips drawing to `clip`.
fn qs_clip_push(clip: D2D_RECT_F) {
    let rt_g = RT.borrow();
    if let Some(rt) = rt_g.as_ref() {
        unsafe { rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }
}

fn qs_clip_pop() {
    let rt_g = RT.borrow();
    if let Some(rt) = rt_g.as_ref() {
        unsafe { rt.PopAxisAlignedClip() };
    }
}

/// Draws all of Quick Settings. Called from `panel_content` (panel.rs).
pub fn qs_draw(w: f32, h: f32) {
    if super::qs_sub::is_open() {
        super::qs_sub::draw(w, h);
        return;
    }
    let cw = (w + 0.5) as i32;
    let c = *PALETTE.borrow();
    let pad = sd(QS_PAD);
    let vp_t = qs_vp_top();
    let vp_b = qs_vp_bot();
    qs_header(cw, pad, pad + sd(QS_HEADH));
    let toast_on = unsafe { GetTickCount64() } < QS_TOAST_EXPIRY.get();
    let msg = QS_TOAST_MSG.borrow().clone();
    if toast_on && !msg.is_empty() {
        let tw = measure_text(&msg, TF_S.borrow().as_ref()) + sf(32.0);
        let tx0 = (w - tw) * 0.5;
        let tx1 = tx0 + tw;
        let ty0 = pad as f32;
        let ty1 = (pad + sd(QS_HEADH)) as f32;
        fill_rr(tx0 - sf(2.0), ty0 - sf(1.0), tx1 + sf(2.0), ty1 + sf(1.0), sf(14.0), c.shadow, 0.35);
        fill_rr(tx0, ty0, tx1, ty1, sf(13.0), c.accent, 1.0);
        text(&msg, TF_S.borrow().as_ref(), tx0 + sf(12.0), ty0, tx1 - sf(12.0), ty1, QS_ON_INK, 1.0);
    }
    let clip = rf(0.0, vp_t as f32, w, vp_b as f32);
    qs_clip_push(clip);
    qs_tiles(cw, vp_t, vp_b);
    qs_clip_pop();
    qs_scroll_bar(w, vp_t, vp_b);
    // One rect set for drawing and hit testing (QS_VOL_*, QS_BRI_*, audio row).
    let ft = qs_footer_rects(sd, vp_b, BRI_VAL.get() >= 0);
    fill_rr(
        pad as f32,
        ft.div_y as f32,
        (cw - pad) as f32,
        ft.div_y as f32 + 1.0,
        0.0,
        c.sep,
        1.0,
    );
    QS_VOL_T.set(ft.vol.0 as f32);
    QS_VOL_B.set(ft.vol.1 as f32);
    qs_slider(
        cw,
        ft.vol.0,
        ft.vol.1,
        vol_glyph(),
        PAN_ID_VOL_MUTE,
        "Volume",
        VOL.get(),
        MUTE.get(),
        PAN_ID_VOL_TRACK,
    );
    QS_BRI_T.set(0.0);
    QS_BRI_B.set(0.0);
    if let Some((bt, bb)) = ft.bri {
        QS_BRI_T.set(bt as f32);
        QS_BRI_B.set(bb as f32);
        // The sun icon opens the Display page in this panel.
        qs_slider(
            cw,
            bt,
            bb,
            0xE706,
            PAN_ID_BRI_ICON,
            "Brightness",
            BRI_VAL.get(),
            false,
            PAN_ID_BRI_TRACK,
        );
    }
    qs_audio_row(cw, ft.audio.0, ft.audio.1);
}
