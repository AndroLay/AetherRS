//! The networks and Bluetooth devices around, right on the page. What is in use stands first, then what is known, then
//! the rest. A click opens a line where it stands: with the password box, the code to compare, or what else can be done.

use super::*;
use crate::shell::qs_ops::{self as bt, BtAuthKind, BtAuthPrompt, BtDevice, VpnEntry};
use crate::shell::qs_sub;
use crate::wifi::{self, Lock, Net};

const LINE: f32 = 50.0;
const HEAD: f32 = 34.0;
const EDGE: f32 = 10.0;
/// Room below an open line.
const MORE: f32 = 50.0;
/// Networks shown before "Show all".
const FEW: usize = 7;
/// Asks again while the page is open.
pub(super) const T_NEAR: usize = 0x4E;

/// Rows that are such a list.
pub(super) fn in_list(k: &Kind) -> bool {
    matches!(k, Kind::WifiList | Kind::BtList | Kind::VpnList | Kind::OutList)
}

#[derive(Clone)]
pub(super) enum What {
    /// Words above a group, and whether it is being looked for now.
    Head(&'static str, bool),
    Net(Net),
    Dev(BtDevice),
    Vpn(VpnEntry),
    /// Id, name, picture, and whether sound comes out of it now.
    Out(String, String, u16, bool),
    /// Windows or a device asks something.
    Ask(BtAuthPrompt),
    All(usize),
    Say(String),
}

#[derive(Clone)]
pub(super) struct Line {
    what: What,
    open: bool,
    y: f32,
    h: f32,
}

#[derive(Default)]
pub(super) struct Near {
    /// The open line: name of the network, or address of the device.
    open: String,
    /// Password or code being typed.
    q: String,
    show: bool,
    all: bool,
    /// What is on screen; clicks belong to these lines, whatever has changed since.
    nets: Vec<Line>,
    devs: Vec<Line>,
    vpns: Vec<Line>,
    outs: Vec<Line>,
    /// Line under the keyboard.
    at: usize,
}

/// Part of a line that can be used: the line itself, or one of its buttons.
const WHOLE: usize = 0;
const MAIN: usize = 1;
const SECOND: usize = 2;
const EYE: usize = 3;
const BOX: usize = 4;

fn key_of(w: &What) -> String {
    match w {
        What::Net(n) => format!("n{}", n.name),
        What::Dev(d) => format!("d{}{}", d.address, d.le),
        What::Vpn(v) => format!("v{}", v.name),
        What::Ask(_) => "ask".into(),
        _ => String::new(),
    }
}

fn wants_password(n: &Net) -> bool {
    !n.connected && n.profile.is_empty() && matches!(n.lock, Lock::Password { .. })
}

fn wants_code(a: &BtAuthPrompt) -> bool {
    matches!(a.kind, BtAuthKind::LegacyPin | BtAuthKind::PasskeyInput)
}

impl Near {
    fn lines(&self, kind: &Kind) -> &Vec<Line> {
        match kind {
            Kind::BtList => &self.devs,
            Kind::VpnList => &self.vpns,
            Kind::OutList => &self.outs,
            _ => &self.nets,
        }
    }

    fn put(&self, all: Vec<What>) -> Vec<Line> {
        let mut y = EDGE - 4.0;
        all.into_iter()
            .map(|what| {
                let open = !self.open.is_empty() && key_of(&what) == self.open || matches!(what, What::Ask(_));
                let h = match what {
                    What::Head(..) => HEAD,
                    What::Say(_) => 40.0,
                    _ => LINE + if open { MORE } else { 0.0 },
                };
                let l = Line { what, open, y, h };
                y += h;
                l
            })
            .collect()
    }

    fn measure(&mut self) {
        let nets = wifi::networks();
        let mut out = Vec::new();
        let n = nets.len();
        if n == 0 {
            out.push(What::Say(wifi::trouble().unwrap_or("Looking for networks\u{2026}").into()));
        } else {
            let (on, rest): (Vec<Net>, Vec<Net>) = nets.into_iter().partition(|n| n.connected);
            out.extend(on.into_iter().map(What::Net));
            out.push(What::Head("Networks nearby", wifi::looking()));
            let some = if self.all { rest.len() } else { FEW.min(rest.len()) };
            let more = rest.len() - some;
            out.extend(rest.into_iter().take(some).map(What::Net));
            if more > 0 {
                out.push(What::All(more));
            }
        }
        self.nets = self.put(out);

        let mut out = Vec::new();
        if model::live_switch_state(model::LiveSwitch::Bluetooth) {
            if let Some(a) = bt::bt_auth_prompt() {
                out.push(What::Ask(a));
            }
            let (known, new): (Vec<BtDevice>, Vec<BtDevice>) = bt::bt_devices().into_iter().filter(|d| !d.name.trim().is_empty()).partition(|d| d.remembered || d.connected);
            if !known.is_empty() {
                out.push(What::Head("My devices", false));
                out.extend(known.into_iter().map(What::Dev));
            }
            out.push(What::Head("Devices nearby", bt::bt_is_scanning()));
            if new.is_empty() {
                out.push(What::Say(if bt::bt_is_scanning() { "Looking for devices. Put the new one into pairing mode\u{2026}" } else { "No other devices found" }.into()));
            }
            out.extend(new.into_iter().map(What::Dev));
        } else {
            out.push(What::Say("Turn on Bluetooth to see devices".into()));
        }
        self.devs = self.put(out);

        let all = bt::vpn_entries();
        self.vpns = self.put(if all.is_empty() { vec![What::Say("No VPN yet. Add one in Quick Settings".into())] } else { all.into_iter().map(What::Vpn).collect() });
        let outs = OUTS.lock().map(|o| o.clone()).unwrap_or_default();
        let none = vec![What::Say("No speakers or headphones found".into())];
        self.outs = self.put(if outs.is_empty() { none } else { outs.into_iter().map(|(i, n, g, on)| What::Out(i, n, g, on)).collect() });
    }

    pub(super) fn height(&self, kind: &Kind) -> f32 {
        self.lines(kind).last().map_or(LINE, |l| l.y + l.h) + EDGE
    }
}

type Out = (String, String, u16, bool);
static OUTS: std::sync::Mutex<Vec<Out>> = std::sync::Mutex::new(Vec::new());

/// Read the speakers and headphones, after choosing one of them.
fn look_for_outputs(choose: Option<String>) {
    let _ = std::thread::Builder::new().name("sound-outputs".into()).spawn(move || {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
        // SAFETY: COM of this thread, ended after the last call.
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        if let Some(id) = choose {
            qs_sub::set_default_audio_output(&id);
        }
        let now = qs_sub::outputs();
        if let Ok(mut o) = OUTS.lock() {
            *o = now;
        }
        if com {
            unsafe { CoUninitialize() };
        }
        bt::invalidate_panel();
    });
}

/// Picture for a signal of 0 to 100.
fn bars(signal: u32) -> &'static str {
    match signal {
        0..=25 => "\u{E872}",
        26..=50 => "\u{E873}",
        51..=75 => "\u{E874}",
        _ => "\u{E701}",
    }
}

impl App {
    /// The lists belong to this page.
    pub(super) fn near_page(&self) -> bool {
        !self.searching() && self.pages.get(self.page).is_some_and(|p| matches!(p.id, "network" | "display"))
    }

    pub(super) fn near_measure(&mut self) {
        if self.near_page() {
            self.near.measure();
        }
    }

    /// The page was opened: look around, and again from time to time while it is open.
    pub(super) fn near_opened(&mut self) {
        self.near = Near::default();
        // SAFETY: a timer of our own window.
        unsafe {
            if !self.near_page() {
                bt::bt_tell(HWND::default());
                let _ = KillTimer(Some(self.h), T_NEAR);
                return;
            }
            let _ = SetTimer(Some(self.h), T_NEAR, 12_000, None);
        }
        bt::bt_tell(self.h);
        if self.pages[self.page].id == "display" {
            look_for_outputs(None);
            return self.near_changed();
        }
        wifi::look(self.h);
        bt::vpn_refresh();
        // Asking Windows for the paired devices can take a moment.
        let _ = std::thread::Builder::new().name("bt-known".into()).spawn(|| {
            bt::bt_refresh_fast();
            bt::invalidate_panel();
            if model::live_switch_state(model::LiveSwitch::Bluetooth) {
                bt::bt_start_scan();
            }
        });
        self.near_changed();
    }

    pub(super) fn near_tick(&mut self) {
        if !self.near_page() || !self.active {
            return;
        }
        if self.pages[self.page].id == "display" {
            return look_for_outputs(None);
        }
        bt::vpn_refresh();
        // While somebody types nothing should move under the pointer.
        if self.near.open.is_empty() {
            wifi::look(self.h);
        }
        let _ = std::thread::Builder::new().name("bt-known".into()).spawn(|| {
            bt::bt_refresh_fast();
            bt::invalidate_panel();
        });
    }

    /// Other networks or devices, or another state of one.
    pub(super) fn near_changed(&mut self) {
        if !self.near_page() {
            return;
        }
        self.near.measure();
        self.measure();
        self.scroll_to = self.scroll_to.min(self.max_scroll());
        self.scroll = self.scroll.min(self.max_scroll());
        let said = [bt::bt_status_text(), bt::vpn_status_text()].into_iter().find(|s| !s.is_empty() && *s != self.near_said).unwrap_or_default();
        if !said.is_empty() && said != self.near_said {
            self.near_said = said.clone();
            self.set_status(said, true);
        }
        redraw(self.h);
    }

    fn near_kind(&self, e: usize) -> Option<&Kind> {
        match self.entries.get(e) {
            Some(Entry::Row(p, i)) => Some(&self.item(*p, *i).kind).filter(|k| in_list(k)),
            _ => None,
        }
    }

    /// The box that receives typing now.
    pub(super) fn near_types(&self) -> bool {
        self.near_page() && self.drop.is_none() && !self.caret_on && {
            let open = |l: &&Line| l.open;
            self.near.nets.iter().find(open).is_some_and(|l| matches!(&l.what, What::Net(n) if wants_password(n)))
                || self.near.devs.iter().find(open).is_some_and(|l| matches!(&l.what, What::Ask(a) if wants_code(a)))
        }
    }

    pub(super) fn near_char(&mut self, unit: u16) {
        crate::text_edit::typed_secret(WIFI_BOX, &mut self.near.q, unit, 64);
    }

    /// Keys while a box is open. False = not used here.
    pub(super) fn near_key(&mut self, vk: u16) -> bool {
        match VIRTUAL_KEY(vk) {
            VK_RETURN => {
                let ask = self.near.devs.iter().find(|l| matches!(l.what, What::Ask(_))).cloned();
                let open = |l: &&Line| l.open;
                if let Some(l) = ask.or_else(|| self.near.nets.iter().find(open).cloned()) {
                    self.near_use(l, MAIN);
                }
                true
            }
            VK_ESCAPE => {
                if bt::bt_auth_prompt().is_some() {
                    bt::bt_cancel_auth();
                }
                self.near_open(String::new());
                true
            }
            VK_TAB => false,
            _ => crate::text_edit::key_secret(WIFI_BOX, &mut self.near.q, vk, 64),
        }
    }

    /// Up, down, and Enter on a list that has the keyboard.
    pub(super) fn near_walk(&mut self, e: usize, vk: u16) -> bool {
        let Some(kind) = self.near_kind(e) else { return false };
        let lines = self.near.lines(kind).clone();
        let usable = |l: &Line| !matches!(l.what, What::Head(..) | What::Say(_));
        let spots: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| usable(l)).map(|(i, _)| i).collect();
        let now = spots.iter().position(|i| *i == self.near.at);
        match VIRTUAL_KEY(vk) {
            VK_DOWN => match now.map_or(Some(0), |n| (n + 1 < spots.len()).then_some(n + 1)) {
                Some(n) if n < spots.len() => self.near.at = spots[n],
                _ => return false, // on to the next row
            },
            VK_UP => match now.and_then(|n| n.checked_sub(1)) {
                Some(n) => self.near.at = spots[n],
                None => return false,
            },
            VK_RETURN | VK_SPACE => {
                let Some(l) = now.and_then(|n| lines.get(spots[n])).cloned() else { return false };
                let part = if l.open { MAIN } else { WHOLE };
                self.near_use(l, part);
            }
            _ => return false,
        }
        true
    }

    fn near_open(&mut self, key: String) {
        // SAFETY: zeros are valid UTF-8 and the length stays.
        unsafe { self.near.q.as_bytes_mut().fill(0) };
        self.near.q.clear();
        self.near.show = false;
        self.near.open = key;
        self.near_changed();
    }

    pub(super) fn near_click(&mut self, e: usize, id: usize) {
        self.focus = Some(e);
        let Some(kind) = self.near_kind(e) else { return };
        if let Some(l) = self.near.lines(kind).get(id / 8).cloned() {
            self.near.at = id / 8;
            self.near_use(l, id % 8);
        }
    }

    fn near_use(&mut self, l: Line, part: usize) {
        let key = key_of(&l.what);
        match (l.what, part) {
            (_, BOX) => {}
            (_, EYE) => self.near.show = !self.near.show,
            (What::All(_), _) => {
                self.near.all = true;
                self.near_changed();
            }
            (What::Head(..), MAIN) => {
                wifi::look(self.h);
                bt::bt_start_scan();
                self.near_changed();
            }
            (What::Net(n), MAIN) if n.connected => {
                self.set_status(format!("Disconnected: {}", n.name), true);
                wifi::leave(self.h);
                self.near_open(String::new());
            }
            (What::Net(n), SECOND) => {
                self.set_status(format!("Forgotten: {}", n.name), true);
                wifi::forget(self.h, n);
                self.near_open(String::new());
            }
            // Known and open networks need nothing more; the buttons are only for changing something.
            (What::Net(n), MAIN) => self.near_join(n),
            (What::Net(n), _) if !l.open && !n.connected && n.lock == Lock::Other && n.profile.is_empty() => self.near_join(n),
            (What::Dev(d), MAIN) => {
                self.near_open(String::new());
                bt::bt_toggle_or_pair(d);
                self.near_changed();
            }
            (What::Dev(d), SECOND) => {
                self.near_open(String::new());
                bt::bt_unpair(d);
                self.near_changed();
            }
            (What::Dev(d), _) if !d.remembered && !d.connected => {
                bt::bt_toggle_or_pair(d);
                self.near_changed();
            }
            (What::Ask(a), MAIN) => {
                let code = if wants_code(&a) { std::mem::take(&mut self.near.q) } else { a.code.unwrap_or_default() };
                bt::bt_submit_auth(code);
                self.near_open(String::new());
            }
            (What::Ask(_), SECOND) => {
                bt::bt_cancel_auth();
                self.near_open(String::new());
            }
            (What::Vpn(v), MAIN) => {
                self.near_open(String::new());
                bt::vpn_toggle(v.name, v.connected, None, None);
                self.near_changed();
            }
            (What::Out(id, name, ..), _) => {
                self.set_status(format!("Sound comes out of {name}"), true);
                look_for_outputs(Some(id));
            }
            (What::Net(_) | What::Dev(_) | What::Vpn(_), _) => self.near_open(if l.open { String::new() } else { key }),
            _ => {}
        }
        self.kick_anim();
    }

    fn near_join(&mut self, n: Net) {
        if n.profile.is_empty() && n.lock == Lock::Other {
            // A user name or a certificate: Windows' own dialog.
            let said = model::run_action(model::Act::LaunchTarget("ms-availablenetworks:"));
            return self.set_status(said, true);
        }
        let password = if wants_password(&n) {
            if !wifi::password_fits(&self.near.q) {
                return self.set_status("A Wi-Fi password has at least 8 characters".into(), false);
            }
            std::mem::take(&mut self.near.q)
        } else {
            String::new()
        };
        self.set_status(format!("Connecting: {}", n.name), true);
        wifi::join(self.h, n, password);
        self.near_open(String::new());
    }

    pub(super) fn draw_near(&self, e: usize, kind: &Kind, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let (l, r) = (x0 + 14.0, x1 - 14.0);
        for (i, line) in self.near.lines(kind).iter().enumerate() {
            let top = y + line.y;
            let row = rf(l, top + 1.0, r, top + line.h - 1.0);
            let hit = |part: usize| Hit::Near(e, i * 8 + part);
            let (name, sub, on, glyph): (String, String, bool, String) = match &line.what {
                What::Head(t, busy) => {
                    self.text(t, &self.fonts.small, rf(l + 8.0, top + 9.0, r - 130.0, top + HEAD), p.sub);
                    if *t != "My devices" {
                        let b = rf(r - 118.0, top + 6.0, r - 6.0, top + HEAD - 2.0);
                        if *busy {
                            self.text("Searching\u{2026}", &self.fonts.center, b, p.faint);
                        } else {
                            self.near_button(hit(MAIN), b, "Look again", false);
                        }
                    }
                    continue;
                }
                What::Say(t) => {
                    self.text(t, &self.fonts.body, rf(l + 8.0, top, r, top + line.h), p.sub);
                    continue;
                }
                What::All(n) => {
                    self.near_button(hit(WHOLE), rf(l + 6.0, top + 9.0, l + 190.0, top + 41.0), &format!("Show {n} more"), false);
                    continue;
                }
                What::Net(n) => {
                    let joining = wifi::joining().is_some_and(|j| j == n.name);
                    let sub = match (joining, n.connected, n.profile.is_empty(), n.lock) {
                        (true, ..) => "Connecting\u{2026}",
                        (_, true, _, Lock::Open) => "Connected, not secured",
                        (_, true, ..) => "Connected, secured",
                        (_, _, false, _) => "Saved",
                        (_, _, _, Lock::Open) => "Open, anyone nearby could read along",
                        (_, _, _, Lock::OpenEncrypted) => "Open, encrypted",
                        _ => "",
                    };
                    (n.name.clone(), sub.into(), n.connected, bars(n.signal).into())
                }
                What::Dev(d) => {
                    let sub = if d.connected { "Connected" } else if d.remembered { "Not connected" } else { "" };
                    (d.name.clone(), sub.into(), d.connected, char::from_u32(u32::from(d.glyph)).unwrap_or('\u{E702}').to_string())
                }
                What::Vpn(v) => (v.name.clone(), if v.connected { "Connected" } else { "Not connected" }.into(), v.connected, "\u{E705}".into()),
                What::Out(_, name, g, on) => (name.clone(), if *on { "Used now" } else { "" }.into(), *on, char::from_u32(u32::from(*g)).unwrap_or('\u{E7F5}').to_string()),
                What::Ask(a) => {
                    let sub = match a.kind {
                        BtAuthKind::NumericCompare => "Does the device show the same code?",
                        BtAuthKind::PasskeyDisplay => "Type this code on the device, then press Enter there",
                        _ => "Type the code of the device. It is often 0000",
                    };
                    (a.device_name.clone(), sub.into(), true, "\u{E8D7}".into())
                }
            };
            let hot = matches!(self.hot, Some(Hit::Near(j, id)) if j == e && id / 8 == i);
            let warm = self.ease((CARD, e, i + 100), f32::from(hot || line.open), 18.0);
            self.fill(row, 9.0, alpha(p.hover, warm));
            if self.kb_focus && self.focus == Some(e) && self.near.at == i {
                self.stroke(rf(row.left + 1.0, row.top + 1.0, row.right - 1.0, row.bottom - 1.0), 8.0, p.accent, 2.0);
            }
            if !matches!(line.what, What::Ask(_)) {
                self.push_hit(hit(WHOLE), rf(l, top, r, top + LINE));
            }
            // What is in use has a filled disc, everything else only its picture.
            let cy = top + LINE * 0.5;
            let c = l + 25.0;
            if on {
                self.glow(rf(c - 15.0, cy - 15.0, c + 15.0, cy + 15.0), 15.0, 1.0);
            } else {
                self.circle(c, cy, 15.0, p.track);
            }
            self.text(&glyph, &self.fonts.icon_s, rf(c - 15.0, cy - 15.0, c + 15.0, cy + 15.0), if on { p.on_accent } else { p.text });
            let tx = l + 52.0;
            let mut right = r - 14.0;
            if let What::Net(n) = &line.what {
                if matches!(n.lock, Lock::Password { .. } | Lock::Other) {
                    self.text("\u{E72E}", &self.fonts.icon_s, rf(right - 22.0, cy - 12.0, right, cy + 12.0), p.faint);
                    right -= 30.0;
                }
            }
            if let (What::Dev(d), true) = (&line.what, hot && !line.open) {
                if !d.remembered && !d.connected {
                    let b = rf(right - 92.0, cy - 15.0, right, cy + 15.0);
                    self.near_button(hit(MAIN), b, "Pair", true);
                    right = b.left - 8.0;
                }
            }
            let two = !sub.is_empty();
            let t = if two { cy - 19.0 } else { cy - 11.0 };
            // Names of networks and devices are never translated.
            self.text(crate::lang::keep(&name), if on { &self.fonts.group } else { &self.fonts.body }, rf(tx, t, right, t + 22.0), p.text);
            if two {
                self.text(&sub, &self.fonts.small, rf(tx, cy + 1.0, right, cy + 19.0), if on { p.accent } else { p.sub });
            }
            if line.open {
                self.draw_near_open(&line.what, &hit, tx, r - 12.0, top + LINE);
            }
        }
        self.push_hit(Hit::Row(e), rf(0.0, 0.0, 0.0, 0.0)); // the row itself has nothing to click
    }

    /// What can be done with an open line.
    fn draw_near_open(&self, what: &What, hit: &dyn Fn(usize) -> Hit, l: f32, r: f32, y: f32) {
        let (t, b) = (y + 4.0, y + 38.0);
        let two = |main: &str, second: Option<&str>, strong: bool| {
            let mw = (self.text_w(main, &self.fonts.center) + 34.0).max(96.0);
            self.near_button(hit(MAIN), rf(l, t, l + mw, b), main, strong);
            if let Some(s) = second {
                let sw = (self.text_w(s, &self.fonts.center) + 34.0).max(96.0);
                self.near_button(hit(SECOND), rf(l + mw + 8.0, t, l + mw + 8.0 + sw, b), s, false);
            }
        };
        match what {
            What::Net(n) if wants_password(n) => {
                let w = (self.text_w("Connect", &self.fonts.center) + 34.0).max(96.0);
                self.near_button(hit(MAIN), rf(r - w, t, r, b), "Connect", true);
                self.near_box(hit, rf(l, t, r - w - 8.0, b), "Password", true);
            }
            What::Net(n) if n.connected => two("Disconnect", (!n.profile.is_empty()).then_some("Forget"), false),
            What::Net(n) => two("Connect", (!n.profile.is_empty()).then_some("Forget"), true),
            What::Dev(d) if d.remembered => two(if d.connected { "Disconnect" } else { "Connect" }, Some("Remove"), !d.connected),
            What::Dev(_) => two("Pair", None, true),
            What::Vpn(v) => two(if v.connected { "Disconnect" } else { "Connect" }, None, !v.connected),
            What::Ask(a) if wants_code(a) => {
                self.near_button(hit(SECOND), rf(r - 96.0, t, r, b), "Cancel", false);
                self.near_button(hit(MAIN), rf(r - 200.0, t, r - 104.0, b), "Pair", true);
                self.near_box(hit, rf(l, t, r - 208.0, b), "Code", false);
            }
            What::Ask(a) => {
                let code = a.code.clone().unwrap_or_default();
                let w = self.text_w(crate::lang::keep(&code), &self.fonts.h) + 24.0;
                self.text(crate::lang::keep(&code), &self.fonts.h, rf(l, t, l + w, b), self.pal.text);
                self.near_button(hit(SECOND), rf(r - 96.0, t, r, b), "Cancel", false);
                if a.kind == BtAuthKind::NumericCompare {
                    self.near_button(hit(MAIN), rf(r - 232.0, t, r - 104.0, b), "Yes, the same", true);
                }
            }
            _ => {}
        }
    }

    fn near_button(&self, h: Hit, r: D2D_RECT_F, label: &str, strong: bool) {
        let p = self.pal;
        let warm = self.ease((HOT, uia::id_of(&h) as usize, 1), f32::from(self.hot == Some(h)), 18.0);
        if strong {
            self.glow(r, 8.0, 1.0);
            self.fill(r, 8.0, alpha(p.hover, warm));
        } else {
            self.fill(r, 8.0, mix(p.btn, p.btn_hot, warm));
        }
        self.text(label, &self.fonts.center, r, if strong { p.on_accent } else { p.text });
        self.push_hit(h, r);
    }

    fn near_box(&self, hit: &dyn Fn(usize) -> Hit, r: D2D_RECT_F, hint: &str, secret: bool) {
        let p = self.pal;
        self.fill(r, 8.0, p.field);
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 7.5, p.accent, 1.5);
        let eye = if secret { 34.0 } else { 0.0 };
        let tx = rf(r.left + 12.0, r.top, r.right - 8.0 - eye, r.bottom);
        let q = &self.near.q;
        let hidden = secret && !self.near.show;
        let seen = |s: &str| if hidden { "\u{2022}".repeat(s.chars().count()) } else { s.to_string() };
        let x_of = |at: usize| tx.left + if at == 0 { 0.0 } else { self.text_w(crate::lang::keep(&seen(&q[..at])), &self.fonts.body) };
        let (caret, sel) = crate::text_edit::view(WIFI_BOX, q);
        if !sel.is_empty() {
            self.fill(rf(x_of(sel.start), tx.top + 7.0, x_of(sel.end).min(tx.right), tx.bottom - 7.0), 3.0, alpha(p.accent, 0.4));
        }
        if q.is_empty() {
            self.text(hint, &self.fonts.body, tx, p.faint);
        } else {
            self.text(crate::lang::keep(&seen(q)), &self.fonts.body, tx, p.text);
        }
        if sel.is_empty() {
            let cx = x_of(caret).min(tx.right) + 1.0;
            self.line(cx, tx.top + 8.0, cx, tx.bottom - 8.0, p.text, 1.0);
        }
        self.push_hit(hit(BOX), r);
        if secret {
            let e = rf(r.right - 36.0, r.top, r.right - 2.0, r.bottom);
            self.text(if self.near.show { "\u{ED1A}" } else { "\u{E7B3}" }, &self.fonts.icon_s, e, p.sub);
            self.push_hit(hit(EYE), e);
        }
    }

    /// What a screen reader is told about a part of a list.
    pub(super) fn near_said_of(&self, e: usize, id: usize) -> Option<(uia::Role, String)> {
        let l = self.near.lines(self.near_kind(e)?).get(id / 8)?;
        Some(match id % 8 {
            BOX => (uia::Role::Edit, "Password".into()),
            EYE => (uia::Role::Switch(self.near.show), "Show password".into()),
            WHOLE => match &l.what {
                What::Net(n) => (uia::Role::Choice(n.connected), n.name.clone()),
                What::Dev(d) => (uia::Role::Choice(d.connected), d.name.clone()),
                What::Vpn(v) => (uia::Role::Choice(v.connected), v.name.clone()),
                What::Out(_, n, _, on) => (uia::Role::Choice(*on), n.clone()),
                _ => (uia::Role::Button, String::new()),
            },
            _ => (uia::Role::Button, String::new()),
        })
    }
}
