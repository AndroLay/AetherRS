//! What happens to the tray's state, and what has to be done because of it. The functions change the state and give
//! back effects; `effects.rs` carries them out once the state is free again.

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_DOWN, VK_LEFT, VK_RIGHT, VK_UP};
use windows::Win32::UI::Shell::NIN_SELECT;
use windows::Win32::UI::WindowsAndMessaging::{
    WM_CONTEXTMENU, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

use super::state::{From, Grid, Tray, TrayIcon, MOST_ICONS};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Add,
    Modify,
    Delete,
    Version,
}

/// One `Shell_NotifyIcon` call. What the program left out is None.
pub struct Change {
    pub kind: Kind,
    pub hwnd: u32,
    pub uid: u32,
    pub guid: Option<u128>,
    pub pid: u32,
    pub version: u32,
    pub callback: Option<u32>,
    /// The program's own HICON, 0 for "no picture".
    pub picture: Option<u32>,
    pub tip: Option<String>,
    pub hidden: Option<bool>,
}

pub enum Effect {
    /// A line for the log: the new icon, and how many there are now.
    Added(String),
    /// Copy the program's picture for icon `id`.
    Picture { id: u32, hicon: u32 },
    ForgetPicture(u32),
    /// The icons of the open flyout changed: arrange and draw them again.
    Arrange,
    /// Ask every program to register its icons again.
    AskAgain,
    ShowFlyout,
    HideFlyout,
    StopWatchingMenu,
}

impl Tray {
    /// A program adds, changes or removes its icon.
    pub fn apply(&mut self, c: Change) -> Vec<Effect> {
        let mut at = self.find(c.hwnd, c.uid, c.guid);
        if at.is_none() && c.kind == Kind::Add {
            at = self.take_over(&c);
        }
        match (c.kind, at) {
            (Kind::Delete, Some(k)) => {
                let id = self.icons.remove(k).id;
                self.changed(vec![Effect::ForgetPicture(id)])
            }
            (Kind::Version, Some(k)) => {
                self.icons[k].version = c.version;
                Vec::new()
            }
            (Kind::Modify, Some(k)) | (Kind::Add, Some(k)) => self.fill(k, c, Vec::new()),
            (Kind::Add, None) if self.icons.len() < MOST_ICONS => {
                self.last_id = self.last_id.wrapping_add(1);
                self.icons.push(TrayIcon {
                    id: self.last_id,
                    hwnd: c.hwnd,
                    uid: c.uid,
                    guid: c.guid,
                    pid: c.pid,
                    callback: 0,
                    version: 0,
                    hidden: false,
                    tip: String::new(),
                });
                let n = self.icons.len();
                let tip = c.tip.as_deref().unwrap_or("");
                let line = format!("tray: new icon pid={} uid={} guid={} tip={tip:?} (total {n})", c.pid, c.uid, c.guid.is_some());
                self.fill(n - 1, c, vec![Effect::Added(line)])
            }
            _ => Vec::new(),
        }
    }

    /// An icon of the same process with the same tooltip is a new registration (added again with another window,
    /// number or GUID), not a new icon. Without this, icons pile up while that process runs.
    fn take_over(&mut self, c: &Change) -> Option<usize> {
        let tip = c.tip.as_ref().filter(|t| !t.is_empty())?;
        let k = self.icons.iter().position(|t| t.pid == c.pid && t.tip == *tip)?;
        let t = &mut self.icons[k];
        (t.hwnd, t.uid, t.guid) = (c.hwnd, c.uid, c.guid);
        Some(k)
    }

    fn fill(&mut self, k: usize, c: Change, mut todo: Vec<Effect>) -> Vec<Effect> {
        let t = &mut self.icons[k];
        if t.hwnd == 0 {
            t.hwnd = c.hwnd;
        }
        if let Some(m) = c.callback {
            t.callback = m;
        }
        if let Some(tip) = c.tip {
            t.tip = tip;
        }
        let mut seen = !todo.is_empty();
        if let Some(h) = c.hidden {
            seen |= t.hidden != h;
            t.hidden = h;
        }
        if let Some(hicon) = c.picture {
            todo.push(Effect::Picture { id: t.id, hicon });
            seen = true;
        }
        if seen { self.changed(todo) } else { todo }
    }

    /// The icons look different: that matters only while they are on the screen.
    pub fn changed(&self, mut todo: Vec<Effect>) -> Vec<Effect> {
        if self.flyout.open {
            todo.push(Effect::Arrange);
        }
        todo
    }

    /// Icons from before a restart of the shell. Programs that registered an icon again are left alone; the others get
    /// theirs back. Gives the new `id` for each picture.
    pub fn put_back<P>(&mut self, old: Vec<(TrayIcon, P)>) -> Vec<(u32, P)> {
        let answered: Vec<u32> = self.icons.iter().map(|t| t.pid).collect();
        let mut pictures = Vec::new();
        for (mut t, p) in old {
            if !answered.contains(&t.pid) && self.icons.len() < MOST_ICONS {
                self.last_id = self.last_id.wrapping_add(1);
                t.id = self.last_id;
                pictures.push((t.id, p));
                self.icons.push(t);
            }
        }
        pictures
    }

    /// Drop the icons whose window is gone.
    pub fn sweep(&mut self, alive: impl Fn(&TrayIcon) -> bool) -> Vec<Effect> {
        let mut todo = Vec::new();
        self.icons.retain(|t| {
            let keep = alive(t);
            if !keep {
                todo.push(Effect::ForgetPicture(t.id));
            }
            keep
        });
        if todo.is_empty() { todo } else { self.changed(todo) }
    }

    /// The button on the taskbar: opens the flyout, or closes it. `slide` is the way it comes in from.
    pub fn toggle(&mut self, from: From, slide: f32) -> Vec<Effect> {
        if self.flyout.open {
            return self.close();
        }
        let f = &mut self.flyout;
        (f.open, f.hot, f.from, f.slide) = (true, None, from, slide);
        if std::mem::take(&mut self.lost) {
            vec![Effect::AskAgain, Effect::ShowFlyout]
        } else {
            vec![Effect::ShowFlyout]
        }
    }

    pub fn close(&mut self) -> Vec<Effect> {
        if !std::mem::take(&mut self.flyout.open) {
            return Vec::new();
        }
        self.flyout.hot = None;
        let mut todo = self.stop_hold();
        todo.push(Effect::HideFlyout);
        todo
    }

    /// The program's menu is no longer what keeps the flyout open.
    pub fn stop_hold(&mut self) -> Vec<Effect> {
        if std::mem::take(&mut self.flyout.hold) != 0 { vec![Effect::StopWatchingMenu] } else { Vec::new() }
    }

    /// The pointer is over another cell. False when it is still over the same one.
    pub fn hover(&mut self, k: Option<usize>) -> bool {
        std::mem::replace(&mut self.flyout.hot, k) != k
    }

    /// An arrow key: the icon it goes to, when that is another one.
    pub fn step(&mut self, key: VIRTUAL_KEY) -> Option<usize> {
        let (n, cols) = (self.flyout.cells.len() as i32, self.flyout.grid.cols);
        let by = match key {
            VK_LEFT => -1,
            VK_RIGHT => 1,
            VK_UP => -cols,
            VK_DOWN => cols,
            _ => return None,
        };
        let to = self.flyout.hot.map_or(0, |k| k as i32 + by);
        let to = usize::try_from(to).ok().filter(|_| to < n)?;
        self.hover(Some(to)).then_some(to)
    }

    /// Put the icons that can be shown into cells, and give the place of the flyout.
    ///
    /// The bar draws no tray icons, so the flyout is the only place for them. Icons that asked to be hidden are shown
    /// too, but after the others; otherwise they would be nowhere.
    pub fn arrange(&mut self, can_show: impl Fn(&TrayIcon) -> bool, sizes: &Sizes, screen: &Screen) -> RECT {
        let f = &mut self.flyout;
        f.cells.clear();
        for hidden in [false, true] {
            f.cells.extend(self.icons.iter().filter(|t| t.hidden == hidden && can_show(t)).map(|t| t.id));
        }
        f.grid = Grid::new(f.cells.len() as i32, sizes.cell, sizes.pad);
        f.rect = place(f.grid.size(sizes.empty), f.from, sizes, screen);
        f.rect
    }

    /// One frame of sliding in: `part` is how much of the way is done now. The offset from the final place, None when
    /// it stands still.
    pub fn slide(&mut self, part: f32) -> Option<f32> {
        let f = &mut self.flyout;
        if f.slide <= 0.0 {
            return None;
        }
        if !f.open {
            f.slide = 0.0;
            return None;
        }
        f.slide *= 1.0 - part;
        if f.slide < 0.5 {
            f.slide = 0.0;
        }
        Some(f.slide)
    }
}

/// Lengths of the flyout in pixels, for the size of the screen's text.
pub struct Sizes {
    pub cell: i32,
    pub pad: i32,
    /// Distance to the edge of the screen.
    pub edge: i32,
    /// Width without icons.
    pub empty: i32,
}

pub struct Screen {
    pub width: i32,
    pub monitor: RECT,
    /// Height of the bar at the top.
    pub top_bar: i32,
}

fn place((w, h): (i32, i32), from: From, z: &Sizes, screen: &Screen) -> RECT {
    let mon = screen.monitor;
    let (mut x, mut bottom) = ((from.x - w / 2).min(screen.width - z.edge - w).max(z.edge), from.bottom);
    if from.edge >= 2 {
        // Next to a taskbar that stands, level with the button.
        x = if from.edge == 2 { from.x + z.pad } else { from.x - z.pad - w };
        let highest = mon.top + z.edge + h;
        bottom = (bottom + z.pad + h / 2).clamp(highest, (mon.bottom - z.edge).max(highest));
    } else if from.edge == 1 {
        bottom = mon.top + screen.top_bar + z.edge + h; // below it
    }
    RECT { left: x, top: bottom - h, right: x + w, bottom }
}

/// The messages a program expects for a click, in the form of its NOTIFYICON version.
pub fn click_messages(version: u32, uid: u32, mouse: u32, at: POINT) -> Vec<(usize, isize)> {
    let down = match mouse {
        WM_RBUTTONUP => Some(WM_RBUTTONDOWN),
        WM_LBUTTONUP => Some(WM_LBUTTONDOWN),
        _ => None,
    };
    let after = match mouse {
        WM_LBUTTONUP if version >= 3 => Some(NIN_SELECT),
        WM_RBUTTONUP if version >= 3 => Some(WM_CONTEXTMENU),
        _ => None,
    };
    let pair = |lo: u32, hi: u32| (lo & 0xFFFF) | (hi & 0xFFFF) << 16;
    let events = down.into_iter().chain([mouse]).chain(after);
    if version >= 4 {
        let w = pair(at.x as u32, at.y as u32) as usize;
        events.map(|e| (w, pair(e, uid) as isize)).collect()
    } else {
        events.map(|e| (uid as usize, e as isize)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(kind: Kind, hwnd: u32, uid: u32, tip: &str) -> Change {
        Change { kind, hwnd, uid, guid: None, pid: hwnd / 10, version: 4, callback: None, picture: None, tip: Some(tip.into()), hidden: None }
    }

    fn add(t: &mut Tray, hwnd: u32, uid: u32, tip: &str) {
        t.apply(change(Kind::Add, hwnd, uid, tip));
    }

    #[test]
    fn an_icon_that_comes_again_is_the_same_one() {
        let mut t = Tray::new();
        assert!(matches!(t.apply(change(Kind::Add, 11, 1, "Mail"))[..], [Effect::Added(_)]));
        // Another window of the same process with the same text; then a second icon, and one of another process.
        add(&mut t, 12, 7, "Mail");
        assert_eq!((t.icons.len(), t.icons[0].hwnd, t.icons[0].uid, t.icons[0].id), (1, 12, 7, 1));
        add(&mut t, 12, 8, "Sync");
        add(&mut t, 31, 7, "Mail");
        assert_eq!(t.icons.len(), 3);
        // What the program leaves out stays, and icons nobody added are not made up.
        t.apply(Change { tip: None, callback: Some(99), ..change(Kind::Modify, 12, 7, "") });
        assert_eq!((t.icons[0].tip.as_str(), t.icons[0].callback), ("Mail", 99));
        assert!(t.apply(change(Kind::Modify, 50, 1, "x")).is_empty() && t.apply(change(Kind::Delete, 50, 1, "")).is_empty());
        assert!(matches!(t.apply(change(Kind::Delete, 12, 7, ""))[..], [Effect::ForgetPicture(1)]));
        assert_eq!(t.icons.len(), 2);
    }

    #[test]
    fn a_program_cannot_fill_the_tray_without_end() {
        let mut t = Tray::new();
        (0..500).for_each(|k| add(&mut t, 10, k, &format!("icon {k}")));
        assert_eq!(t.icons.len(), MOST_ICONS);
        assert_eq!(t.sweep(|i| i.uid % 2 == 0).len(), MOST_ICONS / 2);
        assert!(t.sweep(|_| true).is_empty());
    }

    #[test]
    fn only_programs_that_did_not_answer_get_their_icons_back() {
        let old = |hwnd, uid| (TrayIcon { id: 1, hwnd, uid, guid: None, pid: hwnd / 10, callback: 5, version: 4, hidden: false, tip: String::new() }, uid);
        let mut t = Tray::new();
        add(&mut t, 11, 1, "Mail");
        assert_eq!(t.put_back(vec![old(12, 1), old(31, 7), old(31, 8)]), [(2, 7), (3, 8)]);
        // It registers late after all: the same icon, not another one.
        add(&mut t, 31, 7, "Game");
        assert_eq!((t.icons.len(), t.icons[1].tip.as_str()), (3, "Game"));
    }

    #[test]
    fn hidden_icons_come_last_and_a_click_finds_its_icon() {
        let mut t = Tray::new();
        t.apply(Change { hidden: Some(true), ..change(Kind::Add, 10, 1, "hidden") });
        (2..9).for_each(|k| add(&mut t, 10, k, &format!("icon {k}")));
        t.toggle(From { x: 990, bottom: 700, edge: 0 }, 40.0);
        let sizes = Sizes { cell: 40, pad: 8, edge: 10, empty: 200 };
        let screen = Screen { width: 1000, monitor: RECT { left: 0, top: 0, right: 1000, bottom: 800 }, top_bar: 30 };
        let r = t.arrange(|i| i.uid != 3, &sizes, &screen);
        // Seven icons in two rows of five, kept on the screen.
        assert_eq!((r.left, r.top, r.right, r.bottom), (774, 604, 990, 700));
        assert_eq!(t.in_cell(6).map(|i| i.tip.as_str()), Some("hidden"));
        for k in 0..7 {
            let (x, y) = t.flyout.center(k);
            assert_eq!(t.flyout.grid.hit(x - r.left, y - r.top), Some(k));
        }
        assert_eq!((t.flyout.grid.hit(3, 3), t.flyout.grid.hit(8 + 3 * 40, 50)), (None, None));
    }

    #[test]
    fn it_opens_closes_and_slides_to_a_stop() {
        let mut t = Tray::new();
        t.lost = true;
        let from = From { x: 0, bottom: 0, edge: 1 };
        assert!(matches!(t.toggle(from, 40.0)[..], [Effect::AskAgain, Effect::ShowFlyout]));
        let steps = (0..100).take_while(|_| t.slide(0.5).is_some_and(|left| left > 0.0)).count();
        assert!(steps < 10 && t.slide(0.5).is_none());
        t.flyout.hold = 5;
        assert!(matches!(t.toggle(from, 40.0)[..], [Effect::StopWatchingMenu, Effect::HideFlyout]));
        assert!(t.close().is_empty());
        assert!(matches!(t.toggle(from, 40.0)[..], [Effect::ShowFlyout]));
    }

    #[test]
    fn clicks_have_the_form_the_program_knows() {
        let at = POINT { x: -2, y: 5 };
        assert_eq!(click_messages(0, 7, WM_LBUTTONUP, at), [(7, WM_LBUTTONDOWN as isize), (7, WM_LBUTTONUP as isize)]);
        assert_eq!(click_messages(3, 7, WM_RBUTTONUP, at).last(), Some(&(7, WM_CONTEXTMENU as isize)));
        let new = click_messages(4, 7, WM_LBUTTONUP, at);
        assert_eq!(new.last(), Some(&(0x0005_FFFE, (7 << 16 | NIN_SELECT) as isize)));
    }
}
