//! What Windows lets programs change about a precision touchpad (Windows 11 24H2 and newer). Gestures with three and
//! four fingers are not among it; they stay on Windows' own page.

use windows::Win32::UI::WindowsAndMessaging::{
    SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

/// `TOUCHPAD_PARAMETERS_V1`: eleven numbers. The first is its version, the fourth says what there is, and the fifth
/// holds the switches.
type Pad = [u32; 11];
const SIZE: u32 = size_of::<Pad>() as u32;
const VERSION: u32 = 1;
const HAS: usize = 3;
const SWITCHES: usize = 4;
const PRESENT: u32 = 1;
const ASK: u32 = 0xAE;
const TELL: u32 = 0xAF;

/// One of its settings.
#[derive(Clone, Copy)]
pub(super) enum Part {
    /// A bit of the switches; `true` = 0 there means on here.
    Switch(u32, bool),
    /// A number by its place.
    Number(usize),
}

fn talk(what: u32, p: &mut Pad, how: u32) -> bool {
    let what = SYSTEM_PARAMETERS_INFO_ACTION(what);
    // SAFETY: the structure lives for the call and its size is given; an older Windows refuses the question.
    unsafe { SystemParametersInfoW(what, SIZE, Some(p.as_mut_ptr().cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(how)) }.is_ok()
}

fn ask() -> Option<Pad> {
    let mut p: Pad = [0; 11];
    p[0] = VERSION;
    talk(ASK, &mut p, 0).then_some(p)
}

/// Whether there is a touchpad whose settings can be changed here.
pub fn there() -> bool {
    ask().is_some_and(|p| p[HAS] & PRESENT != 0)
}

pub(super) fn read(part: Part) -> Option<i32> {
    let p = ask()?;
    Some(match part {
        Part::Switch(bit, flip) => i32::from((p[SWITCHES] & 1 << bit != 0) != flip),
        Part::Number(at) => p[at] as i32,
    })
}

pub(super) fn write(part: Part, n: i32) -> bool {
    // Everything else stays as it is.
    let Some(mut p) = ask() else { return false };
    match part {
        Part::Switch(bit, flip) if (n != 0) != flip => p[SWITCHES] |= 1 << bit,
        Part::Switch(bit, _) => p[SWITCHES] &= !(1 << bit),
        Part::Number(at) => p[at] = n.max(0) as u32,
    }
    talk(TELL, &mut p, SPIF_UPDATEINIFILE.0 | SPIF_SENDCHANGE.0)
}
