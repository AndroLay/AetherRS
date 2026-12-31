//! What Quick Settings remembers while it is open, without Windows.

use aether_shell_core::media::qr::QrMatrix;
use aether_shell_core::quick::display::DisplaySummary;
use aether_shell_core::quick::secret::Secret;

use super::brightness::Brightness;
use super::form::Form;
use super::pages::SUB_NONE;
use super::sound::Sound;
use super::vpn::Login;
use std::rc::Rc;
use std::time::Instant;

/// How long a page slides in.
const SLIDE_MS: f32 = 175.0;
/// How long a short message stays.
const TOAST_MS: u64 = 1800;

/// Something that scrolls: where it has to be, and where it is on the way there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroll {
    pub to: i32,
    pub at: f32,
    last: Option<Instant>,
}

impl Scroll {
    pub const NEW: Scroll = Scroll { to: 0, at: 0.0, last: None };

    /// To the beginning, without a movement.
    pub fn top(&mut self) {
        (self.to, self.at) = (0, 0.0);
    }

    pub fn go(&mut self, to: i32, most: i32, now: Instant) {
        self.to = to.clamp(0, most);
        self.last = Some(now);
    }

    /// The content has become shorter: `most` is the furthest it can go now.
    pub fn fit(&mut self, most: i32) {
        self.to = self.to.clamp(0, most);
    }

    /// One picture further. True while it moves.
    fn tick(&mut self, now: Instant) -> bool {
        let dt = self.last.map_or(0.008, |t| now.duration_since(t).as_secs_f32());
        self.last = Some(now);
        let to = self.to as f32;
        let moves = (to - self.at).abs() > 0.35;
        self.at = if moves { aether_core::anim::exp_smooth(self.at, to, 20.0, dt) } else { to };
        moves
    }
}

pub struct State {
    /// The pencil was clicked: tiles are shown or hidden with a click.
    pub editing: bool,
    /// The height the tiles have, in px. 0 until the panel was measured.
    pub viewport: i32,
    pub tiles: Scroll,
    /// The name of the playback device, read when the panel opens.
    pub out: String,
    pub bri: Brightness,
    /// The warmth of Night Light was moved and is not in the settings yet.
    pub warmth_moved: bool,
    // Where the sliders were drawn: left and right of the track, top and bottom of the rows.
    pub track: (f32, f32),
    pub vol_row: (f32, f32),
    pub bri_row: (f32, f32),
    /// The sound page: its lists, and left and right of the programs' sliders.
    pub sound: Option<Rc<Sound>>,
    pub app_bar: (f32, f32),
    /// Left and right of the slider for warmth.
    pub warmth_bar: (f32, f32),
    /// The screen, which screens are used, and the printers, as Windows gave them when the page was opened.
    pub screen: Option<DisplaySummary>,
    pub projecting: i32,
    pub printers: Vec<String>,
    /// (power mode, a plan of its own); -1 = not read.
    pub power: (i32, bool),
    /// The PIN that is being typed for a new Bluetooth device.
    pub pin: Secret,
    /// Signing in to a VPN.
    pub login: Login,
    /// The form that is open on a page.
    pub form: Form,
    /// The VPN whose removal waits for a second click.
    pub sure: String,
    /// The password of the hotspot is readable, and its QR code is shown.
    pub plain: bool,
    /// The QR code with the text it was made from.
    pub code: Option<(String, QrMatrix)>,
    /// Small steps of a touchpad above a slider, until they make a whole one.
    wheel: i32,
    toast: String,
    toast_until: u64,
    // What Windows said when the panel was opened, or what was chosen since.
    pub dark: bool,
    pub saver: bool,
    pub airplane: bool,
    /// As the radio thread has read it; -1 = not yet.
    pub bluetooth: i32,
    /// The page that covers the tiles; `SUB_NONE` = none.
    pub page: i32,
    pub page_scroll: Scroll,
    /// How far the page can be scrolled; known once it was drawn.
    page_most: i32,
    /// The page slides in since then.
    opened: Option<Instant>,
}

impl State {
    pub const NEW: State = State {
        editing: false,
        viewport: 0,
        tiles: Scroll::NEW,
        out: String::new(),
        bri: Brightness::NEW,
        warmth_moved: false,
        track: (0.0, 0.0),
        vol_row: (0.0, 0.0),
        bri_row: (0.0, 0.0),
        sound: None,
        app_bar: (0.0, 0.0),
        warmth_bar: (0.0, 0.0),
        screen: None,
        projecting: 0,
        printers: Vec::new(),
        power: (-1, false),
        pin: Secret::NEW,
        login: Login::NEW,
        form: Form::NEW,
        sure: String::new(),
        plain: false,
        code: None,
        wheel: 0,
        toast: String::new(),
        toast_until: 0,
        dark: false,
        saver: false,
        airplane: false,
        bluetooth: -1,
        page: SUB_NONE,
        page_scroll: Scroll::NEW,
        page_most: 0,
        opened: None,
    };

    /// Another page, or the same one again: it begins at its top and slides in.
    pub fn open_page(&mut self, page: i32, now: Instant) {
        self.page = page;
        self.page_scroll = Scroll { last: Some(now), ..Scroll::NEW };
        self.opened = Some(now);
    }

    /// A page opens or closes, or a form is done: nothing half typed or half confirmed stays.
    pub fn forget_typed(&mut self) {
        self.form.end();
        self.sure.clear();
        self.plain = false;
        self.code = None;
    }

    pub fn close_page(&mut self) {
        self.page = SUB_NONE;
        self.page_scroll = Scroll::NEW;
        self.opened = None;
    }

    /// 0..1: how far the page has slid in, `ms` with the speed the person chose. `None` = it stands still.
    pub fn slid(&self, now: Instant, ms: f32) -> Option<f32> {
        let t0 = self.opened.filter(|_| ms > 0.0)?;
        Some((now.duration_since(t0).as_secs_f32() * 1000.0 / ms).clamp(0.0, 1.0))
    }

    /// The page was drawn: it can be scrolled this far. A page that has become shorter goes back.
    pub fn page_fits(&mut self, most: i32) {
        self.page_most = most;
        if self.page_scroll.to > most {
            self.page_scroll.to = most;
            self.page_scroll.at = self.page_scroll.at.min(most as f32);
        }
    }

    /// The wheel above a page.
    pub fn page_wheel(&mut self, step: i32, now: Instant) {
        self.page_scroll.go(self.page_scroll.to - step, self.page_most, now);
    }

    /// One picture further. True while something moves; the timer stops with the first `false`.
    pub fn tick(&mut self, now: Instant, ms: f32) -> bool {
        if self.page == SUB_NONE {
            return self.tiles.tick(now);
        }
        let slides = self.slid(now, ms).is_some_and(|p| p < 1.0);
        if !slides {
            self.opened = None;
        }
        self.page_scroll.tick(now) || slides
    }

    /// Wheel units above a slider in whole steps of `unit`; the rest waits for the next ones.
    pub fn steps(&mut self, delta: i32, unit: i32) -> i32 {
        let all = self.wheel + delta;
        self.wheel = all % unit;
        all / unit
    }

    /// A short message, at most 63 characters.
    pub fn say(&mut self, msg: &str, now_ms: u64) {
        self.toast = msg.chars().take(63).collect();
        self.toast_until = now_ms + TOAST_MS;
    }

    pub fn toast(&self, now_ms: u64) -> Option<String> {
        (now_ms < self.toast_until && !self.toast.is_empty()).then(|| self.toast.clone())
    }
}

/// The duration of the slide with the speed of animations that the person chose; 0 = no animations.
pub fn slide_ms() -> f32 {
    aether_core::anim::scale_ms(SLIDE_MS)
}

#[cfg(test)]
mod tests {
    use super::super::pages::{SUB_BT, SUB_VPN};
    use super::*;
    use std::time::Duration;

    fn after(t: Instant, ms: u64) -> Instant {
        t + Duration::from_millis(ms)
    }

    #[test]
    fn a_page_slides_in_and_then_the_timer_can_stop() {
        let (mut s, t) = (State::NEW, Instant::now());
        s.open_page(SUB_BT, t);
        assert_eq!(s.slid(t, 100.0), Some(0.0));
        assert!(s.tick(after(t, 50), 100.0));
        assert!(!s.tick(after(t, 100), 100.0));
        assert_eq!(s.slid(after(t, 120), 100.0), None);
    }

    #[test]
    fn without_animations_a_page_stands_at_once() {
        let (mut s, t) = (State::NEW, Instant::now());
        s.open_page(SUB_BT, t);
        assert_eq!(s.slid(t, 0.0), None);
        assert!(!s.tick(t, 0.0));
    }

    #[test]
    fn a_page_opened_again_begins_at_its_top() {
        let (mut s, t) = (State::NEW, Instant::now());
        s.open_page(SUB_BT, t);
        s.page_fits(300);
        s.page_wheel(-120, t);
        assert_eq!(s.page_scroll.to, 120);
        s.open_page(SUB_BT, after(t, 5));
        assert_eq!((s.page_scroll.to, s.page_scroll.at), (0, 0.0));
        s.open_page(SUB_VPN, after(t, 9));
        assert_eq!(s.page, SUB_VPN);
        s.close_page();
        assert_eq!(s.page, SUB_NONE);
    }

    #[test]
    fn the_wheel_stays_within_the_page_and_follows_when_it_shrinks() {
        let (mut s, t) = (State::NEW, Instant::now());
        s.open_page(SUB_BT, t);
        s.page_fits(100);
        s.page_wheel(-500, t);
        assert_eq!(s.page_scroll.to, 100);
        s.page_scroll.at = 100.0;
        s.page_fits(40);
        assert_eq!((s.page_scroll.to, s.page_scroll.at), (40, 40.0));
        s.page_wheel(500, t);
        assert_eq!(s.page_scroll.to, 0);
    }

    #[test]
    fn scrolling_arrives_and_ends() {
        let t = Instant::now();
        let mut s = State::NEW;
        s.tiles.go(80, 200, t);
        let mut n = 0;
        while s.tick(after(t, 16 * (n + 1)), 100.0) {
            n += 1;
            assert!(n < 200);
        }
        assert_eq!(s.tiles.at, 80.0);
    }

    #[test]
    fn small_wheel_steps_add_up_in_both_directions() {
        let mut s = State::NEW;
        assert_eq!((s.steps(20, 60), s.steps(20, 60), s.steps(25, 60)), (0, 0, 1));
        assert_eq!((s.steps(-65, 60), s.steps(-120, 60)), (-1, -2));
    }

    #[test]
    fn a_message_is_short_and_goes_away() {
        let mut s = State::NEW;
        assert_eq!(s.toast(0), None);
        s.say(&"x".repeat(90), 1000);
        assert_eq!(s.toast(1000).unwrap().len(), 63);
        assert!(s.toast(2799).is_some());
        assert_eq!(s.toast(2800), None);
    }
}
