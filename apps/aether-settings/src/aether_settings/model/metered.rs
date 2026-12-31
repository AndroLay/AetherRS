//! Whether the Wi-Fi network in use counts as metered: programs load less over it. Windows keeps this for each network.
//! For a cable only its own page can change it.

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Networking::Connectivity::NetworkInformation;
use windows::Win32::Foundation::HMODULE;
use windows::core::{GUID, HSTRING, PCWSTR};

type Any = unsafe extern "system" fn() -> isize;
type Get = unsafe extern "system" fn(*const GUID, PCWSTR, i32, *const c_void, *mut u32, *mut *mut Cost) -> u32;
type Set = unsafe extern "system" fn(*const GUID, PCWSTR, i32, *const c_void, u32, *const Cost) -> u32;
type Free = unsafe extern "system" fn(*const c_void);

/// Functions of `wcmapi.dll`, which a server without Wi-Fi doesn't have.
struct Wcm {
    get: Get,
    set: Set,
    free: Free,
}

fn wcm() -> Option<&'static Wcm> {
    static FOUND: OnceLock<Option<Wcm>> = OnceLock::new();
    let find = || {
        let dll = Cell::new(HMODULE::default());
        let of = |name| aether_core::lazy::w12_lazy_proc(&dll, "wcmapi.dll", name);
        // SAFETY: the types are those of `wcmapi.h`, and the library stays loaded.
        unsafe {
            Some(Wcm {
                get: std::mem::transmute::<Any, Get>(of("WcmQueryProperty")?),
                set: std::mem::transmute::<Any, Set>(of("WcmSetProperty")?),
                free: std::mem::transmute::<Any, Free>(of("WcmFreeMemory")?),
            })
        }
    };
    FOUND.get_or_init(find).as_ref()
}

/// `wcm_intf_property_connection_cost`.
const COST: i32 = 4;
const UNRESTRICTED: u32 = 1;
const FIXED: u32 = 2;
const VARIABLE: u32 = 4;
/// The user chose it.
const BY_USER: i32 = 2;

/// `WCM_CONNECTION_COST_DATA`.
#[repr(C)]
struct Cost {
    cost: u32,
    source: i32,
}

/// The adapter and the name of the Wi-Fi network in use.
fn network() -> Option<(GUID, HSTRING)> {
    let now = NetworkInformation::GetInternetConnectionProfile().ok()?;
    if !now.IsWlanConnectionProfile().ok()? {
        return None;
    }
    Some((now.NetworkAdapter().ok()?.NetworkAdapterId().ok()?, now.ProfileName().ok()?))
}

fn cost_of(g: &GUID, name: &HSTRING) -> Option<u32> {
    let wcm = wcm()?;
    let (mut size, mut data) = (0u32, std::ptr::null_mut::<Cost>());
    // SAFETY: Windows makes the answer; it is read when it is large enough, and freed once.
    unsafe {
        if (wcm.get)(g, PCWSTR(name.as_ptr()), COST, std::ptr::null(), &mut size, &mut data) != 0 || data.is_null() {
            return None;
        }
        let cost = (size as usize >= size_of::<Cost>()).then(|| (*data).cost);
        (wcm.free)(data.cast());
        cost
    }
}

pub fn state() -> bool {
    network().and_then(|(g, name)| cost_of(&g, &name)).is_some_and(|c| c & (FIXED | VARIABLE) != 0)
}

pub fn set(on: bool) -> Result<(), &'static str> {
    let (g, name) = network().ok_or("Connect to a Wi-Fi network first")?;
    let wcm = wcm().ok_or("Windows did not allow this change")?;
    let new = Cost { cost: if on { FIXED } else { UNRESTRICTED }, source: BY_USER };
    // SAFETY: the name and the structure live for the call, and its size is given.
    let said = unsafe { (wcm.set)(&g, PCWSTR(name.as_ptr()), COST, std::ptr::null(), size_of::<Cost>() as u32, &new) };
    if said != 0 {
        crate::log::log(&format!("metered connection: Windows said {said}"));
        return Err("Windows did not allow this change");
    }
    Ok(())
}
