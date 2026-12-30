//! What the clicks, the worker's results and the radio change. A function that gives back a `Request` wants it started; the
//! mark for "busy" is set and taken back in `worker.rs`.

use std::rc::Rc;

use super::state::*;

impl State {
    /// Asks for a command. `net` = the chosen network, if any; `busy` = the worker runs.
    pub fn ask(&mut self, cmd: Cmd, net: Option<&Net>, busy: bool) -> Option<Request> {
        if busy && cmd == Cmd::Scan {
            return None; // the running worker will send the latest list too
        }
        let q = Request { cmd, bss: net.map_or(0, |n| n.bss), prof: net.map_or(String::new(), |n| n.prof.clone()) };
        if busy {
            self.waiting = Some(q); // replaces what was waiting before
            return None;
        }
        self.running = Some(cmd);
        Some(q)
    }

    /// Connects to a network that Windows knows already.
    pub fn join(&mut self, net: &Net, busy: bool) -> Option<Request> {
        self.joining = net.ssid.chars().take(32).collect();
        self.failed.clear();
        self.ask(Cmd::Connect, Some(net), busy)
    }

    /// The worker sent a result. When it was the last one of its command, the one that waited comes next.
    pub fn arrived(&mut self, found: Found) -> Option<Request> {
        let mut next = None;
        if found.fin {
            let was = self.running.take();
            if was == Some(Cmd::Connect) && !self.joining.is_empty() && (!found.con || found.con_ssid != self.joining) {
                self.failed = self.joining.clone();
            }
            next = self.waiting.take();
            if next.as_ref().is_none_or(|q| q.cmd != Cmd::Connect) {
                self.joining.clear();
            }
            self.running = next.as_ref().map(|q| q.cmd);
        }
        self.found = Some(Rc::new(found));
        next
    }

    /// The radio changed: 1 on, 0 off, -1 unknown. `true`: scan, because somebody is looking.
    pub fn radio(&mut self, was: i32, now: i32, open: bool) -> bool {
        if now == 0 {
            if let Some(f) = self.found.as_mut() {
                let f = Rc::make_mut(f);
                f.con = false;
                f.net.clear(); // the old list no longer counts
            }
        }
        now == 1 && was == 0 && open
    }

    pub fn wheel(&mut self, delta: i32, row: i32) {
        self.scroll = (self.scroll - delta * row / 120).min(self.scroll_max).max(0);
    }

    pub fn net(&self, row: i32) -> Option<Net> {
        usize::try_from(row).ok().and_then(|i| self.found.as_ref()?.net.get(i).cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::ERROR_SUCCESS;

    fn net(name: &str) -> Net {
        Net { ssid: name.into(), prof: name.into(), sig: 50, bss: 1, sec: true, saved: true }
    }

    fn found(fin: bool, on: &str) -> Found {
        let mut f = Found::new(ERROR_SUCCESS, fin);
        f.con = !on.is_empty();
        f.con_ssid = on.into();
        f.net = vec![net("Home"), net("Work")];
        f
    }

    #[test]
    fn connecting_during_a_scan_waits_for_it() {
        let mut s = State::new();
        assert!(s.ask(Cmd::Scan, None, false).is_some());
        assert_eq!(s.join(&net("Home"), true), None);
        assert_eq!(s.arrived(found(false, "")), None); // the list from the cache
        assert_eq!(s.running, Some(Cmd::Scan));
        let q = s.arrived(found(true, "")).unwrap();
        assert_eq!((q.cmd, q.prof.as_str()), (Cmd::Connect, "Home"));
        // Still connecting: the scan that ended says nothing about it.
        assert_eq!((s.joining.as_str(), s.failed.as_str()), ("Home", ""));
        assert_eq!(s.arrived(found(true, "Home")), None);
        assert_eq!((s.running, s.joining.as_str(), s.failed.as_str()), (None, "", ""));
    }

    #[test]
    fn only_the_last_of_several_commands_waits() {
        let mut s = State::new();
        s.join(&net("Home"), false);
        s.join(&net("Work"), true);
        s.ask(Cmd::Scan, None, true);
        let q = s.arrived(found(true, "Home")).unwrap();
        assert_eq!(q.prof, "Work");
        assert_eq!(s.joining, "Work");
        assert_eq!(s.arrived(found(true, "Home")), None);
        assert_eq!((s.joining.as_str(), s.failed.as_str()), ("", "Work"));
    }

    #[test]
    fn disconnecting_is_no_failure() {
        let mut s = State::new();
        s.ask(Cmd::Disconnect, None, false);
        s.arrived(found(true, ""));
        assert_eq!(s.failed, "");
    }

    #[test]
    fn switching_the_radio_off_empties_the_list() {
        let mut s = State::new();
        s.arrived(found(true, "Home"));
        let drawn = s.found.clone().unwrap();
        assert!(!s.radio(1, 0, true));
        let f = s.found.clone().unwrap();
        assert!(!f.con && f.net.is_empty() && s.net(0).is_none());
        // What is being drawn is not changed under the hands of the drawing.
        assert_eq!(drawn.net.len(), 2);
        assert!(s.radio(0, 1, true));
        assert!(!s.radio(0, 1, false) && !s.radio(-1, 1, true));
    }

    #[test]
    fn rows_that_are_gone_are_nothing() {
        let mut s = State::new();
        s.arrived(found(true, ""));
        assert_eq!(s.net(1).unwrap().ssid, "Work");
        assert!(s.net(2).is_none() && s.net(-5).is_none());
    }

    #[test]
    fn the_wheel_stays_inside_the_list() {
        let mut s = State::new();
        s.scroll_max = 60;
        s.wheel(-240, 48);
        assert_eq!(s.scroll, 60);
        s.wheel(360, 48);
        assert_eq!(s.scroll, 0);
    }
}
