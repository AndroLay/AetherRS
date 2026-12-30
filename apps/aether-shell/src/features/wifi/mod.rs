//! The Wi-Fi panel: the connection, the networks nearby, the switch for the radio, and the cable when there is one.
//! `README.md` in this folder says what it owns and how a click travels through it.

mod portal;
mod state;
mod update;
mod view;
mod wlan;
mod worker;

use std::cell::RefCell;
use std::sync::atomic::Ordering;
use aether_shell_rt::bar::{PAN, PANEL_OPEN, PN_WIFI};
use aether_shell_rt::network::{NET, NET_ETH_OK, NET_WIFI};
use aether_shell_rt::session::{RAD_BUSY, RAD_PEND_KIND, RAD_PEND_ON, RAD_WIFI};
use aether_shell_rt::win::{s, w12_invalidate};
use crate::features::panel_area;
use crate::features::quick_settings::{pages, radio};
use crate::shell::{open, toast};
use crate::sync::SyncCell;
use state::{Cmd, Request, State};

pub use view::draw;
pub use wlan::current_ssid;

const WIDTH: i32 = 380;
const HEIGHT: i32 = 460;
/// One network in the list.
const ROW: i32 = 48;

const ID_SET: i32 = 300;
const ID_ROW: i32 = 301;
const ID_TOG: i32 = 302;
const ID_SCAN: i32 = 303;
const ID_DISC: i32 = 304;
const ID_PERM: i32 = 305;
const ID_MORE: i32 = 306;
const ID_LOGIN: i32 = 307;
const ID_ETH_ROW: i32 = 308;
const ID_NET: i32 = 310; // 310..333: the networks

static WIFI: SyncCell<RefCell<State>> = SyncCell::new(RefCell::new(State::new()));

/// Read or change the state. `f` calls nothing in Windows and starts nothing; that comes after it.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut WIFI.borrow_mut())
}

/// Starts a command, if there is one to start.
fn run(q: Option<Request>) {
    if q.is_some_and(|q| !worker::start(q)) {
        with(|s| s.running = None);
    }
}

fn ask(cmd: Cmd) {
    run(with(|s| s.ask(cmd, None, worker::busy())));
}

/// `WM_W12_WLAN`: the worker sent something.
pub fn arrived() {
    let Some(found) = worker::take() else { return };
    run(with(|s| s.arrived(found)));
    let pan = PAN.get();
    if PANEL_OPEN.get() == PN_WIFI && !pan.0.is_null() {
        w12_invalidate(pan, None, false);
    }
}

/// The Wi-Fi radio: 1 on, 0 off, -1 not read yet. A running command shows its expected result.
fn radio() -> i32 {
    if RAD_PEND_KIND.get() == 1 {
        RAD_PEND_ON.get()
    } else {
        RAD_WIFI.get()
    }
}

/// The radio changed. `was` = the state before.
pub fn radio_changed(was: i32) {
    let (now, open) = (RAD_WIFI.get(), PANEL_OPEN.get() == PN_WIFI);
    if with(|s| s.radio(was, now, open)) {
        ask(Cmd::Scan);
    }
}

/// Size of the Wi-Fi flyout; starts a scan from the cache, then a new one.
pub fn measure(cw: &mut i32, ch: &mut i32) {
    *cw = s(WIDTH as f32);
    let tall = if NET_ETH_OK.get() {
        let con = with(|s| s.found.as_ref().is_some_and(|r| r.con));
        if con {
            540.0
        } else {
            490.0
        }
    } else {
        HEIGHT as f32
    };
    *ch = s(tall);
    with(|s| {
        s.scroll = 0;
        s.failed.clear();
    });
    radio::start(0, false); // read the radio's state for the switch
    ask(Cmd::Scan);
}

/// Scrolls the list with the mouse wheel.
pub fn wheel(delta: i32) {
    let row = s(ROW as f32);
    with(|s| s.wheel(delta, row));
}

pub fn activate(id: i32) {
    if matches!(id, ID_SET | ID_ETH_ROW | ID_ROW) {
        panel_area::own_settings("--page=network");
    } else if id == ID_PERM {
        // Windows only names the networks when apps may ask for the location.
        panel_area::quick_settings(pages::SUB_PRIVACY);
    } else if id == ID_MORE {
        panel_area::leave_for("ms-availablenetworks:");
    } else if id == ID_LOGIN {
        open::start_aside("http://www.msftconnecttest.com/redirect", None, None);
    } else if id == ID_SCAN {
        with(|s| s.failed.clear());
        ask(Cmd::Scan);
    } else if id == ID_DISC {
        ask(Cmd::Disconnect);
    } else if id == ID_TOG {
        if RAD_WIFI.get() < 0 && RAD_BUSY.load(Ordering::Relaxed) == 0 {
            toast::hk_toast("This PC has no Wi-Fi that can be switched", 0xE701);
            return;
        }
        let rs = radio();
        radio::start(1, !(rs == 1 || (rs < 0 && NET.get() == NET_WIFI)));
    } else if let Some(n) = with(|s| s.net(id - ID_NET)) {
        if n.saved {
            run(with(|s| s.join(&n, worker::busy())));
            return;
        }
        // A new network: its password is typed in AetherRS Settings.
        let exe = crate::log::exe_dir().join("aethersettings.exe");
        if exe.is_file() {
            open::start_aside(&exe.to_string_lossy(), Some("--page=wifi".into()), None);
        } else {
            panel_area::leave_for("ms-availablenetworks:");
        }
    }
}
