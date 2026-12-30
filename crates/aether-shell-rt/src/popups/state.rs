//! What the cards and the display of volume, brightness, and messages know.

use crate::notifications::NtNotif;
use std::collections::VecDeque;
use std::rc::Rc;
use windows::Win32::Foundation::HWND;

/// `[shell] notifstyle` 1 = cards. `notifpos` 0 bottom right, 1 top right, 2 bottom left, 3 top left. `notifsecs`.
/// `hudstyle` 0 in the notch, 1 bar, 2 upright, 3 large. `poplook` 0 glass, 1 solid, 2 accent color.
#[derive(Clone, Copy)]
pub(super) struct Settings {
    pub cards: bool,
    pub place: i32,
    pub stay_ms: u64,
    pub hud: i32,
    pub look: i32,
}

#[derive(Clone, PartialEq)]
pub(super) enum What {
    Volume,
    Brightness(i32),
    Message(String, u16, bool),
}

/// The notification is shared, so that drawing takes no copy of its text.
#[derive(Clone)]
pub(super) struct Card {
    pub n: Rc<NtNotif>,
    pub until: u64,
}

/// One of the two windows. Null while nothing is shown.
#[derive(Clone, Copy)]
pub(super) struct Shown {
    pub h: HWND,
    /// 0 = gone, 1 = there; where it goes, and when that began.
    pub from: f32,
    pub to: f32,
    pub since: u64,
}

impl Shown {
    pub const NONE: Shown = Shown { h: HWND(std::ptr::null_mut()), from: 0.0, to: 0.0, since: 0 };
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Which {
    Hud,
    Cards,
}

/// What a click on a card does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Part {
    Open,
    Cross,
    /// The two buttons of a reminder.
    Snooze,
    Done,
}

/// Card under the mouse and which part of it; -1 = none.
pub(super) type Hit = (i32, Part);
pub(super) const NO_HIT: Hit = (-1, Part::Open);

pub(super) struct State {
    pub set: Settings,
    pub hud: Shown,
    pub cards: Shown,
    pub what: Option<What>,
    pub list: Vec<Card>,
    pub waiting: VecDeque<NtNotif>,
    pub hot: Hit,
}

impl State {
    pub const NEW: State = State {
        set: Settings { cards: false, place: 0, stay_ms: 5_000, hud: 0, look: 0 },
        hud: Shown::NONE,
        cards: Shown::NONE,
        what: None,
        list: Vec::new(),
        waiting: VecDeque::new(),
        hot: NO_HIT,
    };

    pub fn shown(&mut self, which: Which) -> &mut Shown {
        match which {
            Which::Hud => &mut self.hud,
            Which::Cards => &mut self.cards,
        }
    }

    pub fn which(&self, h: HWND) -> Which {
        if self.hud.h == h { Which::Hud } else { Which::Cards }
    }
}
