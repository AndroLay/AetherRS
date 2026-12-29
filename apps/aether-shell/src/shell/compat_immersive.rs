//! Windows' own dialogs in full shell mode: Microsoft sign-in, choosing an account, Bluetooth pairing, sharing, printing
//! from Store apps.
//!
//! All of them ask one COM class for help, `CLSID_ImmersiveShell`, which only the shell Explorer registers. Without
//! Explorer the call fails at once with 0x80040154 and the dialog never opens (measured: 37 ms after a sign-in starts).
//!
//! AetherRS registers the class while Explorer is away. A request for the service that opens dialogs starts the hidden
//! Explorer (uwp_host.rs), waits until it is ready, and hands over the real service. The caller only notices a few
//! seconds of waiting. Every other request gets the answer it had before: not available. The class is taken back
//! before Explorer starts, so the two never compete.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::log::log;
use windows::core::{implement, IUnknown, Interface, Ref, BOOL, GUID};
use windows::Win32::Foundation::{CLASS_E_NOAGGREGATION, E_NOINTERFACE, E_POINTER};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoRegisterClassObject, CoRevokeClassObject, CoUninitialize, IClassFactory,
    IClassFactory_Impl, IServiceProvider, IServiceProvider_Impl, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED,
    REGCLS_MULTIPLEUSE,
};

use super::uwp_host::{self, CLSID_IMMERSIVE_SHELL};

/// The service that shows a dialog on top of the window that asked for it (`IModalExperienceManager`).
pub const SID_DIALOGS: GUID = GUID::from_u128(0xfaacf24c_7de0_4ea3_9d2a_0dcc7475e219);

/// Longest wait for Explorer. It usually needs two to six seconds.
const WAIT: Duration = Duration::from_secs(40);

/// Ends the thread that holds the registration; None = not registered.
static HOLD: Mutex<Option<(Sender<()>, std::thread::JoinHandle<()>)>> = Mutex::new(None);
/// Only the first unknown request of a session is logged: some programs ask again and again.
static LOGGED: AtomicBool = AtomicBool::new(false);

/// Is Explorer started for this service? Only for what the user waits for; a program that merely looks around
/// must not start it.
pub fn starts_explorer(service: &GUID) -> bool {
    *service == SID_DIALOGS
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<'_, IUnknown>, iid: *const GUID, out: *mut *mut c_void) -> windows::core::Result<()> {
        if iid.is_null() || out.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: checked above.
        unsafe { *out = std::ptr::null_mut() };
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let p: IServiceProvider = Services.into();
        // SAFETY: iid and out are valid.
        unsafe { p.query(iid, out).ok() }
    }
    fn LockServer(&self, _lock: BOOL) -> windows::core::Result<()> {
        Ok(())
    }
}

#[implement(IServiceProvider)]
struct Services;

impl IServiceProvider_Impl for Services_Impl {
    /// Runs on a COM worker thread, so waiting here holds up nobody but the caller.
    fn QueryService(&self, service: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> windows::core::Result<()> {
        if service.is_null() || iid.is_null() || out.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: checked above; COM passes valid GUIDs.
        let (service, iid) = unsafe {
            *out = std::ptr::null_mut();
            (*service, *iid)
        };
        if !starts_explorer(&service) {
            if !LOGGED.swap(true, Ordering::Relaxed) {
                log(&format!("immersive shell: a program asked for {service:?}, which only Explorer has"));
            }
            return Err(E_NOINTERFACE.into());
        }
        let t = Instant::now();
        uwp_host::uwp_host_expect_dialog();
        if !bring_explorer() {
            log("immersive shell: a Windows dialog was asked for, but Explorer did not get ready");
            return Err(E_NOINTERFACE.into());
        }
        // SAFETY: this registration was taken back before Explorer started, so this is Explorer's own object. What
        // comes out is a proxy to Explorer; COM passes the caller straight on to it.
        let r = unsafe {
            CoCreateInstance::<_, IServiceProvider>(&CLSID_IMMERSIVE_SHELL, None, CLSCTX_LOCAL_SERVER)
                .and_then(|real| (Interface::vtable(&real).QueryService)(real.as_raw(), &service, &iid, out).ok())
        };
        match &r {
            Ok(()) => log(&format!("immersive shell: a Windows dialog opens through Explorer after {} ms", t.elapsed().as_millis())),
            Err(e) => log(&format!("immersive shell: Explorer refused the dialog, 0x{:08X}", e.code().0 as u32)),
        }
        r
    }
}

/// Start the hidden Explorer, or wait for one that is on its way. A request can arrive while Explorer is just
/// leaving; then it is asked for again once that is finished.
fn bring_explorer() -> bool {
    let t = Instant::now();
    let mut asked: Option<Instant> = None;
    while t.elapsed() < WAIT {
        if uwp_host::uwp_host_ready() {
            return true;
        }
        if uwp_host::uwp_host_off() && asked.is_none_or(|a| a.elapsed() > Duration::from_secs(3)) {
            uwp_host::uwp_host_rescue();
            asked = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    false
}

/// Register the class. Does nothing when it is registered already.
pub fn publish() {
    let mut hold = HOLD.lock().unwrap_or_else(|e| e.into_inner());
    if hold.is_some() {
        return;
    }
    let (tx, rx) = channel::<()>();
    let t = std::thread::Builder::new().name("w12-immersive-com".into()).stack_size(256 * 1024).spawn(move || {
        // SAFETY: paired with CoUninitialize; the registration is revoked in the apartment that made it.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let f: IClassFactory = Factory.into();
            match CoRegisterClassObject(&CLSID_IMMERSIVE_SHELL, &f, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE) {
                Ok(cookie) => {
                    let wallpaper = super::compat_wallpaper::offer();
                    let vdesk = super::compat_vdesk::offer();
                    let _ = rx.recv(); // until withdraw() or the end of the program
                    if let Some(v) = vdesk {
                        let _ = CoRevokeClassObject(v);
                    }
                    if let Some(w) = wallpaper {
                        let _ = CoRevokeClassObject(w);
                    }
                    let _ = CoRevokeClassObject(cookie);
                }
                Err(e) => log(&format!("immersive shell: not registered, 0x{:08X}", e.code().0 as u32)),
            }
            CoUninitialize();
        }
    });
    if let Ok(t) = t {
        *hold = Some((tx, t));
    }
}

/// Take the class back (Explorer brings its own, or AetherRS closes). Waits until it is really gone, at most 0.5 s:
/// Explorer must not find it.
pub fn withdraw() {
    let Some((tx, t)) = HOLD.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    let _ = tx.send(());
    let t0 = Instant::now();
    while !t.is_finished() && t0.elapsed() < Duration::from_millis(500) {
        std::thread::sleep(Duration::from_millis(2));
    }
}
