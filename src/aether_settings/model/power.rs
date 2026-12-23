//! Settings > System > Power: when the screen and the PC go to sleep, and what the lid and the power button do.
//!
//! The values belong to the active Windows power plan, so Windows Settings shows the same ones. A normal user may change
//! them. A new value counts only after the plan is activated again; that happens once per change, never without one.

use windows::core::GUID;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::System::Power::{
    GetPwrCapabilities, GetSystemPowerStatus, PowerGetActiveScheme, PowerReadACValueIndex, PowerReadDCValueIndex,
    PowerSetActiveScheme, PowerWriteACValueIndex, PowerWriteDCValueIndex, SYSTEM_POWER_CAPABILITIES, SYSTEM_POWER_STATUS,
};

const SUB_VIDEO: GUID = GUID::from_u128(0x7516b95f_f776_4464_8c53_06167f40cc99);
const VIDEO_IDLE: GUID = GUID::from_u128(0x3c0bc021_c8a8_4e07_a973_6b14cbcb2b7e);
const SUB_SLEEP: GUID = GUID::from_u128(0x238c9fa8_0aad_41ed_83f4_97be242c8f20);
const SLEEP_IDLE: GUID = GUID::from_u128(0x29f6c1db_86da_48c5_9fdb_f2b67b1f44da);
const SUB_BUTTONS: GUID = GUID::from_u128(0x4f971e89_eebd_4455_a8de_9e59040e7347);
const LID_ACTION: GUID = GUID::from_u128(0x5ca83367_6e45_459f_a27b_476b1d01c936);
const POWER_BUTTON: GUID = GUID::from_u128(0x7648efa3_dd9c_4e3e_b566_50f929386280);

/// Seconds; 0 = never.
pub const IDLE_OPTS: &[(&str, &str)] = &[
    ("60", "1 minute"),
    ("180", "3 minutes"),
    ("300", "5 minutes"),
    ("600", "10 minutes"),
    ("900", "15 minutes"),
    ("1800", "30 minutes"),
    ("3600", "1 hour"),
    ("7200", "2 hours"),
    ("0", "Never"),
];
pub const BUTTON_OPTS: &[(&str, &str)] = &[("0", "Do nothing"), ("1", "Sleep"), ("2", "Hibernate"), ("3", "Shut down")];

/// One value of the active plan.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PowerValue {
    ScreenPlugged,
    ScreenBattery,
    SleepPlugged,
    SleepBattery,
    LidPlugged,
    LidBattery,
    Button,
}

impl PowerValue {
    fn place(self) -> (&'static GUID, &'static GUID) {
        use PowerValue::*;
        match self {
            ScreenPlugged | ScreenBattery => (&SUB_VIDEO, &VIDEO_IDLE),
            SleepPlugged | SleepBattery => (&SUB_SLEEP, &SLEEP_IDLE),
            LidPlugged | LidBattery => (&SUB_BUTTONS, &LID_ACTION),
            Button => (&SUB_BUTTONS, &POWER_BUTTON),
        }
    }

    /// Written for (plugged in, on battery).
    fn sides(self) -> (bool, bool) {
        use PowerValue::*;
        match self {
            ScreenPlugged | SleepPlugged | LidPlugged => (true, false),
            ScreenBattery | SleepBattery | LidBattery => (false, true),
            Button => (true, true),
        }
    }

    pub fn opts(self) -> &'static [(&'static str, &'static str)] {
        use PowerValue::*;
        match self {
            ScreenPlugged | ScreenBattery | SleepPlugged | SleepBattery => IDLE_OPTS,
            LidPlugged | LidBattery | Button => BUTTON_OPTS,
        }
    }
}

/// Position of `value` in the list; past the end when another program chose something else.
pub fn power_index(opts: &[(&str, &str)], value: Option<u32>) -> usize {
    opts.iter().position(|(v, _)| v.parse::<u32>().ok() == value).unwrap_or(opts.len())
}

/// Run `f` with the active plan.
fn with_plan<R>(f: impl FnOnce(&GUID) -> R) -> Option<R> {
    let mut p: *mut GUID = std::ptr::null_mut();
    // SAFETY: Windows allocates the plan id; it is copied and freed once.
    let g = unsafe {
        if PowerGetActiveScheme(None, &mut p).0 != 0 || p.is_null() {
            return None;
        }
        let g = *p;
        let _ = LocalFree(Some(HLOCAL(p.cast())));
        g
    };
    Some(f(&g))
}

fn read(plan: &GUID, v: PowerValue, plugged: bool) -> Option<u32> {
    let (sub, set) = v.place();
    let mut n = 0u32;
    // SAFETY: every pointer lives for the call.
    let ok = unsafe {
        if plugged {
            PowerReadACValueIndex(None, Some(plan), Some(sub), Some(set), &mut n).0 == 0
        } else {
            PowerReadDCValueIndex(None, Some(plan), Some(sub), Some(set), &mut n) == 0
        }
    };
    ok.then_some(n)
}

pub fn power_value(v: PowerValue) -> Option<u32> {
    with_plan(|g| read(g, v, v.sides().0)).flatten()
}

/// Text for a value that isn't in the list.
pub fn power_label(v: PowerValue) -> String {
    match power_value(v) {
        Some(s) if v.opts() == IDLE_OPTS => match (s / 3600, s % 3600 / 60) {
            (0, m) => format!("{} min", m.max(1)),
            (h, 0) => format!("{h} h"),
            (h, m) => format!("{h} h {m} min"),
        },
        _ => "Choose".into(),
    }
}

/// Write the chosen option. Nothing is touched when it is chosen already.
pub fn set_power_value(v: PowerValue, idx: usize) -> String {
    let Some((raw, label)) = v.opts().get(idx) else { return "Windows didn't accept the change".into() };
    let n = raw.parse::<u32>().unwrap_or(0);
    let (ac, dc) = v.sides();
    let done = with_plan(|g| {
        let (sub, set) = v.place();
        let mut changed = false;
        // SAFETY: every pointer lives for the calls.
        unsafe {
            if ac && read(g, v, true) != Some(n) {
                if PowerWriteACValueIndex(None, g, Some(sub), Some(set), n).0 != 0 {
                    return false;
                }
                changed = true;
            }
            if dc && read(g, v, false) != Some(n) {
                if PowerWriteDCValueIndex(None, g, Some(sub), Some(set), n) != 0 {
                    return false;
                }
                changed = true;
            }
            !changed || PowerSetActiveScheme(None, Some(g)).0 == 0
        }
    });
    if done == Some(true) {
        label.to_string()
    } else {
        "Windows didn't accept the change".into()
    }
}

/// Rows only make sense on a PC that has the part.
pub fn has_battery() -> bool {
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: s lives for the call. 128 = no battery, 255 = unknown.
    unsafe { GetSystemPowerStatus(&mut s) }.is_ok() && s.BatteryFlag != 255 && s.BatteryFlag & 128 == 0
}

pub fn has_lid() -> bool {
    let mut c = SYSTEM_POWER_CAPABILITIES::default();
    // SAFETY: c lives for the call.
    let known = unsafe { GetPwrCapabilities(&mut c) };
    known && c.LidPresent
}
