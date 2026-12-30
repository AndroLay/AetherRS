//! What is known about the networks nearby, and what the person asked for. One command runs at a time.

use std::rc::Rc;

use windows::Win32::Foundation::WIN32_ERROR;

/// One network in the list.
#[derive(Clone)]
pub struct Net {
    pub ssid: String,
    pub prof: String,
    pub sig: i32,
    pub bss: i32,
    pub sec: bool,
    pub saved: bool,
}

/// The result of a scan.
#[derive(Clone)]
pub struct Found {
    pub err: WIN32_ERROR, // ERROR_SUCCESS; ERROR_ACCESS_DENIED: location permission refused; ERROR_NOT_FOUND: no adapter
    pub fin: bool,        // false: from the cache, a new scan is still running
    pub con: bool,
    pub con_sec: bool,
    pub need_login: bool,
    pub con_sig: i32,
    pub con_mbps: i32,
    pub con_band: i32, // band: 24 = 2.4 GHz, 5, 6; 0 unknown
    pub con_ssid: String,
    pub ip: String,
    pub net: Vec<Net>, // without the connected network; strongest first
}

impl Found {
    pub fn new(err: WIN32_ERROR, fin: bool) -> Self {
        Self {
            err,
            fin,
            con: false,
            con_sec: false,
            need_login: false,
            con_sig: 0,
            con_mbps: 0,
            con_band: 0,
            con_ssid: String::new(),
            ip: String::new(),
            net: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cmd {
    Scan,
    Connect,
    Disconnect,
}

/// A command for the worker. `prof` is empty unless it is `Connect`.
#[derive(PartialEq, Debug)]
pub struct Request {
    pub cmd: Cmd,
    pub bss: i32,
    pub prof: String,
}

pub struct State {
    /// What the worker found last. Shared, so that drawing holds nothing of the state.
    pub found: Option<Rc<Found>>,
    /// Runs when the worker is done.
    pub waiting: Option<Request>,
    pub running: Option<Cmd>,
    /// The network that is being connected, empty for none.
    pub joining: String,
    /// The network that could not be connected, empty for none.
    pub failed: String,
    /// How far the list is scrolled, and how far it can be, in pixels.
    pub scroll: i32,
    pub scroll_max: i32,
}

impl State {
    pub const fn new() -> Self {
        Self { found: None, waiting: None, running: None, joining: String::new(), failed: String::new(), scroll: 0, scroll_max: 0 }
    }
}
