//! The brightness of the screen with the taskbar. A laptop's own screen is set through WMI, another one through its cable
//! (`ddc.rs`). A thread does it, and only while the panel is open. Both kinds of screen keep their level themselves.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize,
    EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::Win32::System::Variant::{VT_BSTR, VT_I2, VT_I4, VT_UI1, VariantClear, VariantInit};
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemClassObject, IWbemContext, IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_GENERIC_FLAG_TYPE, WBEM_S_NO_ERROR, WbemLocator,
};
use windows::core::BSTR;
use aether_core::screens::Screen;
use aether_shell_rt::bar::{PAN, PANEL_OPEN, PN_QS};
use aether_shell_rt::ids::WM_W12_BRI;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::w12_invalidate;
use crate::features::panel_area::ids::PAN_DRAG;
use crate::features::panel_area::{Ask, ask};
use super::{ddc, with};

/// What the slider shows, and the thread that makes the screen follow.
pub struct Brightness {
    /// 0..100; -1 = the screen can't be dimmed, or the panel is closed.
    pub value: i32,
    /// What the panel showed when it was closed.
    last: Option<i32>,
    job: Option<Arc<BriJob>>,
    /// The number of the newest thread; answers of an older one are left out.
    gen: i32,
}

impl Brightness {
    pub const NEW: Brightness = Brightness { value: -1, last: None, job: None, gen: 0 };

    /// What thread `gen` has read from the screen. `false` = nobody waits for it any more.
    fn heard(&mut self, gen: i32, value: i32) -> bool {
        let ours = self.job.is_some() && self.gen == gen;
        if ours {
            self.value = value;
        }
        ours
    }

    /// The panel closes. Gives the thread, which has to be told.
    fn end(&mut self) -> Option<Arc<BriJob>> {
        if self.job.is_some() {
            self.last = Some(self.value);
        }
        self.value = -1;
        self.job.take()
    }
}

/// The brightness worker, shared by UI and thread through an Arc; the wake handle is closed with the last one.
struct BriJob {
    wake: HANDLE,
    notify: HWND,
    gen: i32,
    screen: Screen,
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

impl BriJob {
    fn wake(&self) {
        // SAFETY: the handle is open as long as the job is there.
        let _ = unsafe { SetEvent(self.wake) };
    }
}

/// What the thread dims.
enum Light {
    /// The screen of a laptop.
    Own(IWbemServices, BriSetter),
    Other(ddc::Monitor),
}

impl Light {
    fn find(screen: &Screen) -> Option<Self> {
        let svc = bri_connect();
        let own = svc.as_ref().and_then(|s| bri_text(s, "SELECT * FROM WmiMonitorBrightness WHERE Active=TRUE", w!("InstanceName")));
        let other = || ddc::Monitor::open(screen).map(Self::Other);
        let device = aether_core::screens::device_of(screen).unwrap_or_default();
        let light = |svc| Self::Own(svc, BriSetter { path: None, input: None });
        match (svc, own) {
            (Some(svc), Some(own)) if same_device(&device, &own.to_string()) => Some(light(svc)),
            // Not the one with the taskbar, and that one can't be dimmed: better the laptop's than none.
            (Some(svc), Some(_)) => other().or_else(|| Some(light(svc))),
            _ => other(),
        }
    }

    fn level(&mut self) -> i32 {
        match self {
            Self::Own(svc, _) => bri_get(svc),
            Self::Other(m) => m.level(),
        }
    }

    fn set(&mut self, v: i32) -> bool {
        match self {
            Self::Own(svc, st) => bri_set(svc, st, v),
            Self::Other(m) => m.set(v),
        }
    }

    /// From `cur` towards `t`. A laptop's screen glides: half of the way each time, at least 2 points. Another one needs
    /// far longer for each step, so it goes there at once.
    fn step(&self, cur: i32, t: i32) -> i32 {
        let far = (t - cur).abs();
        match self {
            Self::Own(..) if far > 2 => cur + (far / 2).max(2) * (t - cur).signum(),
            _ => t,
        }
    }
}

/// `\\?\DISPLAY#MODEL#CONNECTION#{...}` and WMI's `DISPLAY\MODEL\CONNECTION_0`.
fn same_device(device: &str, wmi: &str) -> bool {
    let mut parts = device.trim_start_matches(r"\\?\").split('#');
    let (Some(kind), Some(model), Some(connection)) = (parts.next(), parts.next(), parts.next()) else { return false };
    let name = format!("{kind}\\{model}\\{connection}").to_lowercase();
    wmi.to_lowercase().strip_prefix(&name).is_some_and(|rest| rest.is_empty() || rest.starts_with('_'))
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

/// A text of the first object of a WQL query.
fn bri_text(svc: &IWbemServices, wql: &str, name: PCWSTR) -> Option<BSTR> {
    let o = bri_first(svc, wql)?;
    let mut p = unsafe { VariantInit() };
    let mut out = None;
    if unsafe { o.Get(name, 0, &mut p, None, None) }.is_ok()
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
        st.path = bri_text(svc, "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active=TRUE", w!("__PATH"));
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

/// Tells the panel what the screen has; -1 = it can't be dimmed.
fn tell(j: &BriJob, v: i32) {
    if !j.stop.load(Ordering::SeqCst) {
        let _ = unsafe { PostMessageW(Some(j.notify), WM_W12_BRI, WPARAM(v as usize), LPARAM(j.gen as isize)) };
    }
}

/// The worker's loop: follows the target with an ease-out, then reads the real value every second.
fn bri_run(mut light: Light, j: &BriJob) {
    let mut cur = light.level();
    remember(cur);
    // Somebody was quicker and has moved the slider already: then the screen follows the slider.
    if cur < 0 || j.target.load(Ordering::SeqCst) < 0 {
        tell(j, cur);
    }
    let mut last_set = unsafe { GetTickCount64() };
    while cur >= 0 {
        let t = j.target.load(Ordering::SeqCst);
        if j.stop.load(Ordering::SeqCst) {
            // The final value is always set before stopping.
            if t >= 0 && t != cur {
                light.set(t);
            }
            break;
        }
        if t >= 0 && t != cur {
            let nv = light.step(cur, t);
            // It failed: don't keep trying; the next reading corrects the value.
            cur = if light.set(nv) { nv } else { t };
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
        if matches!(light, Light::Other(_)) {
            continue; // nobody else changes it, except with the buttons on it
        }
        let r = light.level();
        if r >= 0
            && r != cur
            && j.target
                .compare_exchange(t0, -1, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        {
            cur = r;
            tell(j, r);
        }
    }
}

/// The worker thread's entry; the Arc is released at the end.
fn bri_thread(job: Arc<BriJob>) {
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok() {
        match Light::find(&job.screen) {
            Some(light) => bri_run(light, &job),
            None => {
                remember(-1);
                tell(&job, -1);
            }
        }
        unsafe { CoUninitialize() };
    }
}

/// Starts the thread when there is none.
fn start() {
    if with(|s| s.bri.job.is_some()) || PAN.get().0.is_null() {
        return;
    }
    let wake = match unsafe { CreateEventW(None, false, false, PCWSTR::null()) } {
        Ok(h) => h,
        Err(_) => return,
    };
    let gen = with(|s| {
        s.bri.gen += 1;
        s.bri.gen
    });
    let job = Arc::new(BriJob {
        wake,
        notify: PAN.get(),
        gen,
        screen: aether_shell_rt::monitors::target_monitor(),
        target: AtomicI32::new(-1),
        stop: AtomicBool::new(false),
        drag: AtomicBool::new(false),
    });
    let worker = Arc::clone(&job);
    // The thread couldn't start: closure and Arc go away, and BriJob closes the wake handle.
    if !aether_core::background::aside("w12-bri", move || bri_thread(worker)) {
        return;
    }
    with(|s| s.bri.job = Some(job));
}

/// Where the last level is kept, so that the first panel after signing in has the right size at once.
const KEPT: (&str, &str) = (r"Software\AetherRS", "ScreenLevel");
/// Kept instead of a level: the screen can't be dimmed.
const NO_LEVEL: u32 = 255;

fn kept() -> i32 {
    aether_core::reg::get_dword(KEPT.0, KEPT.1).filter(|v| *v <= 100).map_or(-1, |v| v as i32)
}

fn remember(v: i32) {
    let v = u32::try_from(v).unwrap_or(NO_LEVEL);
    if aether_core::reg::get_dword(KEPT.0, KEPT.1) != Some(v) {
        aether_core::reg::set_dword(KEPT.0, KEPT.1, v);
    }
}

/// The panel opens: shows the last level, and the thread asks the screen. Asking takes up to a second.
pub fn read() {
    if with(|s| s.bri.job.is_some()) {
        return;
    }
    let last = with(|s| s.bri.last).unwrap_or_else(kept);
    with(|s| s.bri.value = last);
    start();
}

/// A request from the UI: the slider shows it at once, the thread follows.
pub fn set(v: i32) {
    if with(|s| s.bri.value) < 0 {
        return;
    }
    let nv = v.clamp(0, 100);
    with(|s| s.bri.value = nv);
    start();
    if let Some(job) = with(|s| s.bri.job.clone()) {
        job.target.store(nv, Ordering::SeqCst);
        job.wake();
    }
}

/// What a widget wants the screen to be, for [`aside`]; -1 = only look.
static WANTED: AtomicI32 = AtomicI32::new(-1);
static ASIDE: AtomicBool = AtomicBool::new(false);

/// For the slider on the desktop: sets the level and gives the one to show. The panel may be closed.
pub fn from_desktop(to: Option<i32>) -> i32 {
    let known = with(|s| if s.bri.value >= 0 { Some(s.bri.value) } else { s.bri.last });
    let Some(to) = to.map(|v| v.clamp(0, 100)) else {
        return known.unwrap_or_else(|| {
            // Asked once; the answer is there for the next picture of the widget.
            if aether_core::reg::get_dword(KEPT.0, KEPT.1).is_none() {
                aside(-1);
            }
            kept()
        });
    };
    if with(|s| s.bri.job.is_some()) {
        set(to);
    } else {
        with(|s| s.bri.last = Some(to));
        aside(to);
    }
    to
}

/// Finds the screen, sets it to the newest wish and ends. One thread at a time; clicks meanwhile are its next wish.
fn aside(to: i32) {
    WANTED.store(to, Ordering::SeqCst);
    if ASIDE.swap(true, Ordering::SeqCst) {
        return;
    }
    let screen = aether_shell_rt::monitors::target_monitor();
    let started = aether_core::background::aside("w12-bri", move || {
        // SAFETY: a thread of our own, which leaves COM again below.
        if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok() {
            {
                let mut light = Light::find(&screen);
                loop {
                    let to = WANTED.load(Ordering::SeqCst);
                    let now = light.as_mut().map_or(-1, |l| if to >= 0 && l.set(to) { to } else { l.level() });
                    remember(now);
                    ASIDE.store(false, Ordering::SeqCst);
                    // A wish that came while this one was set is ours, unless another thread took it.
                    if WANTED.load(Ordering::SeqCst) == to || ASIDE.swap(true, Ordering::SeqCst) {
                        break;
                    }
                }
            }
            // SAFETY: after the last COM object of this thread is gone.
            unsafe { CoUninitialize() };
        } else {
            ASIDE.store(false, Ordering::SeqCst);
        }
    });
    if !started {
        ASIDE.store(false, Ordering::SeqCst);
    }
}

/// While the slider is dragged, the thread doesn't read the value back; it does after a pause.
pub fn dragged(on: bool) {
    if let Some(job) = with(|s| s.bri.job.clone()) {
        job.drag.store(on, Ordering::SeqCst);
        if !on {
            job.wake();
        }
    }
}

/// The real value from the thread (WM_W12_BRI); ignored during a drag.
pub fn arrived(wp: WPARAM, lp: LPARAM) {
    if PANEL_OPEN.get() != PN_QS || PAN_DRAG.get() {
        return;
    }
    let had = with(|s| s.bri.value >= 0);
    if with(|s| s.bri.heard(lp.0 as i32, wp.0 as i32)) {
        if had != with(|s| s.bri.value >= 0) {
            ask(Ask::Resize); // the slider comes or goes
        }
        w12_invalidate(PAN.get(), None, false);
    }
}

/// Stops the thread when Quick Settings closes; the UI doesn't wait. The last value still reaches the screen.
pub fn end() {
    if let Some(job) = with(|s| s.bri.end()) {
        job.stop.store(true, Ordering::SeqCst);
        job.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(gen: i32) -> Arc<BriJob> {
        let none = || AtomicBool::new(false);
        let r = RECT::default();
        let screen = Screen { monitor: r, work: r, primary: true };
        Arc::new(BriJob { wake: HANDLE::default(), notify: HWND::default(), gen, screen, target: AtomicI32::new(-1), stop: none(), drag: none() })
    }

    #[test]
    fn the_screen_of_a_laptop_is_found_by_its_name() {
        let device = r"\\?\DISPLAY#SHP1515#5&2f1b&0&UID43#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        assert!(same_device(device, r"DISPLAY\SHP1515\5&2F1B&0&UID43_0"));
        assert!(!same_device(device, r"DISPLAY\SHP1515\5&2F1B&0&UID4352_0"));
        assert!(!same_device(device, r"DISPLAY\DEL40A9\5&2F1B&0&UID43_0"));
        assert!(!same_device("", ""));
    }

    #[test]
    fn an_answer_of_an_older_thread_is_left_out() {
        let mut b = Brightness { value: 40, last: None, job: Some(job(2)), gen: 2 };
        assert!(!b.heard(1, 90) && b.value == 40);
        assert!(b.heard(2, 55) && b.value == 55);
    }

    #[test]
    fn after_the_panel_has_closed_nothing_changes_any_more() {
        let mut b = Brightness { value: 40, last: None, job: Some(job(1)), gen: 1 };
        assert!(b.end().is_some());
        assert!(!b.heard(1, 90) && b.value == -1);
        assert!(b.end().is_none() && b.last == Some(40));
    }
}
