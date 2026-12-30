//! Quick Settings: the switches, brightness and volume, and a page for everything that has more to choose.
//! `README.md` in this folder says what it owns.

mod access;
mod bluetooth;
mod brightness;
mod form;
pub mod layout;
mod levels;
mod night;
pub mod pages;
mod parts;
#[cfg(debug_assertions)]
pub mod preview;
pub mod radio;
mod screen;
mod sound;
mod state;
mod switches;
mod tiles;
mod view;
mod vpn;

use std::time::Instant;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{eConsole, eRender};
use windows::Win32::System::Com::STGM_READ;
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Variant::VT_LPWSTR;
use aether_shell_rt::bar::PAN;
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::windows_uses_light;
use aether_shell_rt::volume::DEV_ENUM;
use aether_shell_rt::win::{s, w12_invalidate};
use crate::features::panel_area;
use crate::features::panel_area::ids::{
    PAN_ID_BRI_ICON, PAN_ID_QS_AUDIO, PAN_ID_QS_EDIT, PAN_ID_QS_RESET, PAN_ID_QS_SET, PAN_ID_QS_TILE, PAN_ID_QS_WINDOWS,
    PAN_ID_VOL_MUTE,
};
use crate::sync::SyncCell;
use layout::*;
use state::State;
use tiles::*;

pub use brightness::arrived as brightness_arrived;
pub use levels::{drag, drag_end, toggle_mute, wheel};
pub use tiles::{qs_is_tile as is_tile, qs_tile_hold as hold, qs_toggle_dark as toggle_dark};
pub use view::draw;

/// The timer that takes a short message away, a little after its time.
const TOAST_TIMER: usize = 88;
const TOAST_TIMER_MS: u32 = 1900;
/// The timer that writes a level after the wheel.
pub const SAVE_TIMER: usize = 89;
const SAVE_TIMER_MS: u32 = 600;

static STATE: SyncCell<RefCell<State>> = SyncCell::new(RefCell::new(State::NEW));

/// The only way to the data. `f` calls nothing that can send a message, and nothing that draws.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.borrow_mut())
}

fn repaint() {
    if !PAN.get().0.is_null() {
        w12_invalidate(PAN.get(), None, false);
    }
}

/// A short message over the header.
fn say(msg: &str) {
    let now = unsafe { GetTickCount64() };
    with(|s| s.say(msg, now));
    if !PAN.get().0.is_null() {
        unsafe { SetTimer(Some(PAN.get()), TOAST_TIMER, TOAST_TIMER_MS, None) };
        w12_invalidate(PAN.get(), None, false);
    }
}

/// One picture further, for a page that slides in and for scrolling. True while something moves.
pub fn tick() -> bool {
    let ms = state::slide_ms();
    with(|s| s.tick(Instant::now(), ms))
}

/// The wheel has moved a level: it is written when the wheel rests.
fn save_soon() {
    if !PAN.get().0.is_null() {
        unsafe { SetTimer(Some(PAN.get()), SAVE_TIMER, SAVE_TIMER_MS, None) };
    }
}

/// Writes the brightness and the warmth, if they were moved.
pub fn save() {
    brightness::save();
    if with(|s| std::mem::take(&mut s.warmth_moved)) {
        crate::shell::nightlight::keep();
    }
}

/// The panel closes: first the page with what was typed, then the brightness thread. Nothing keeps working after this.
pub fn leave() {
    save();
    pages::close();
    brightness::end();
}

/// Windows has changed between light and dark.
pub fn note_dark(dark: bool) {
    with(|s| s.dark = dark);
}

/// A click on something in Quick Settings.
pub fn activate(id: i32) {
    if pages::activate(id) {
        return;
    }
    if qs_is_tile(id) {
        let idx = (id - PAN_ID_QS_TILE) as usize;
        if with(|s| s.editing) {
            qs_toggle_hidden(idx);
        } else {
            qs_tile_act(&G_QS_TILES[idx]);
        }
        return;
    }
    match id {
        PAN_ID_VOL_MUTE => levels::toggle_mute(),
        PAN_ID_QS_EDIT => {
            with(|s| s.editing = !s.editing);
            qs_clamp_scroll();
            if !PAN.get().0.is_null() {
                w12_invalidate(PAN.get(), None, false);
            }
        }
        PAN_ID_QS_RESET => qs_reset_hidden(),
        PAN_ID_QS_SET => {
            with(|s| s.editing = false);
            panel_area::close_then(|| crate::shell::open::open_aether_settings(None));
        }
        PAN_ID_QS_WINDOWS => {
            panel_area::close_then(crate::to_windows::ask);
        }
        PAN_ID_QS_AUDIO => {
            pages::open(pages::SUB_AUDIO);
        }
        PAN_ID_BRI_ICON => pages::open(pages::SUB_DISPLAY),
        _ => {} // PAN_ID_VOL_TRACK and PAN_ID_BRI_TRACK: drag has handled a click on the track
    }
}

/// The name of the default playback device, at most 127 UTF-16 units; empty without one.
fn output_name() -> String {
    let Some(en) = DEV_ENUM.borrow().clone() else {
        return String::new();
    };
    let Ok(dev) = (unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }) else {
        return String::new();
    };
    let Ok(ps) = (unsafe { dev.OpenPropertyStore(STGM_READ) }) else {
        return String::new();
    };
    let mut name = String::new();
    if let Ok(mut v) = unsafe { ps.GetValue(&PKEY_Device_FriendlyName) } {
        unsafe {
            let p = v.Anonymous.Anonymous.Anonymous.pwszVal.0;
            if v.Anonymous.Anonymous.vt.0 == VT_LPWSTR.0 && !p.is_null() {
                let mut len = 0usize;
                while len < 127 && *p.add(len) != 0 {
                    len += 1;
                }
                name = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
            }
            let _ = PropVariantClear(&mut v);
        }
    }
    name
}

/// The size of Quick Settings; reads theme, energy saver, brightness and the audio name first.
pub fn measure(cw: &mut i32, ch: &mut i32) {
    *cw = sd(QS_W);
    let dark = !windows_uses_light();
    let mut sps = SYSTEM_POWER_STATUS::default();
    let ok = unsafe { GetSystemPowerStatus(&mut sps) }.is_ok();
    let saver = ok && (sps.SystemStatusFlag & 1) != 0 || crate::shell::qs_ops::battery_saver_on();
    brightness::read();
    let out = output_name();
    with(|s| s.out = out);
    crate::shell::qs_ops::bt_refresh_fast();
    crate::shell::qs_ops::vpn_refresh();
    crate::shell::qs_link::hotspot_refresh();
    crate::shell::nightlight::follow_windows();
    radio::start(0, false); // the radios are read in the background; the tiles change when the result arrives
    let work = crate::shell::monitors::target_monitor().work;
    let lay = qs_vlayout(s(96.0), work.bottom - work.top, with(|s| s.bri.value) >= 0);
    *ch = lay.total_h;
    with(|s| {
        (s.dark, s.saver, s.viewport) = (dark, saver, lay.vp_h);
        s.editing = false;
        s.tiles.top();
    });
}

/// Size of the panel with every row, for the pictures.
#[cfg(debug_assertions)]
pub fn sample_size() -> (i32, i32) {
    with(|s| s.out = "Speakers (Realtek Audio)".into());
    let l = qs_vlayout(s(96.0), 1040, true);
    with(|s| (s.dark, s.viewport, s.bri.value) = (true, l.vp_h, 70));
    (sd(QS_W), l.total_h)
}
