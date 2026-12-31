//! What keeps a video running: one press counts once, only a click on the picture itself pauses it, and a graphics
//! card that was reset gets a new player at the same place. The reason of every pause goes into the log.

use std::time::{Duration, Instant};

use super::commands::{C_PAUSE, C_PLAY, C_PLAY_PAUSE, C_STOP};
use super::engine::Engine;
use super::render::{inside, Gpu};
use super::{Player, BAR};

/// A press of a media key arrives through all its ways within this time.
const SAME_PRESS: Duration = Duration::from_millis(400);
/// A picture that comes later than this after the one before it is seen as a stop.
const LATE: Duration = Duration::from_millis(120);
/// A graphics card that stays away is asked again after this time.
const TRY_AGAIN: Duration = Duration::from_secs(2);

/// Nobody asked for a pause.
pub const NOBODY: &str = "nobody asked";

/// Play, Pause and the key for both are one button.
fn button(id: u32) -> u32 {
    if id == C_PLAY || id == C_PAUSE { C_PLAY_PAUSE } else { id }
}

/// The ways a press of a media key arrives: as a key, as a command for the window, and from the media controls.
pub const KEY: u32 = 1;
pub const WINDOW: u32 = 2;
pub const CONTROLS: u32 = 4;

/// The last press of a media key: which button, the ways it came through, and when it began.
pub struct LastPress(u32, u32, Option<Instant>);

impl LastPress {
    pub const NONE: LastPress = LastPress(0, 0, None);

    /// The same press, now through another way. A second press through the same way counts.
    pub fn again(&mut self, id: u32, way: u32, now: Instant) -> bool {
        let fresh = self.2.is_some_and(|t| now.duration_since(t) < SAME_PRESS);
        if fresh && self.0 == button(id) && self.1 & way == 0 {
            self.1 |= way;
            return true;
        }
        *self = LastPress(button(id), way, Some(now));
        false
    }
}

/// Pictures that came late since playing began.
#[derive(Default)]
pub struct Late {
    last: Option<Instant>,
    count: u32,
    longest: Duration,
}

impl Late {
    fn picture(&mut self, now: Instant) {
        if let Some(gap) = self.last.map(|t| now.duration_since(t)).filter(|g| *g > LATE) {
            self.count += 1;
            self.longest = self.longest.max(gap);
        }
        self.last = Some(now);
    }

    /// A stop that was asked for (pause, another place) isn't a late picture.
    pub fn restart(&mut self) {
        self.last = None;
    }

    fn report(&mut self) {
        let l = std::mem::take(self);
        if l.count > 0 {
            crate::log::log(&format!("media: {} pictures came late, the longest after {} ms", l.count, l.longest.as_millis()));
        }
    }
}

impl Player {
    /// Take the newest picture of a video that plays. True when there is a new one.
    pub fn take_frame(&mut self) -> bool {
        let Some(pts) = self.eng.as_ref().and_then(|e| e.new_frame()) else { return false };
        self.seen = pts as f64 / 1e7;
        if self.playing {
            self.late.picture(Instant::now());
        }
        self.fresh = true;
        true
    }

    /// The point is on the picture, not on the bar or a list over it.
    pub fn on_picture(&self, x: f32, y: f32) -> bool {
        let (_, h) = self.client();
        self.video_mode()
            && !(self.queue_open && inside(&self.queue_rect, x, y))
            && !(self.lib_open && inside(&self.lib_rect, x, y))
            && !(self.bar_visible() && y >= h - BAR * self.scale)
    }

    /// Remember who asks, when this command can stop the video.
    pub fn stops_by(&mut self, id: u32, who: &'static str) {
        if matches!(id, C_PLAY_PAUSE | C_PAUSE | C_STOP) {
            self.why = who;
        }
    }

    /// The engine says that it plays or not.
    pub fn engine_plays(&mut self, on: bool) {
        self.late.restart();
        if !on {
            let why = self.why;
            if self.has_video {
                crate::log::log(&format!("media: paused at {:.1} s ({why})", self.time()));
            }
            self.late.report();
        }
        self.why = NOBODY;
        self.set_playing(on);
    }

    /// The graphics card was reset or its driver restarted: everything made with it is useless. Make it again and
    /// go on where the video was.
    pub fn revive(&mut self) {
        if self.revived.is_some_and(|t| t.elapsed() < TRY_AGAIN) {
            return;
        }
        self.revived = Some(Instant::now());
        let (at, plays) = (self.time(), self.playing);
        let at = if at > 0.0 { at } else { self.seen };
        crate::log::log(&format!("media: the graphics card was reset at {at:.1} s, starting it again"));
        self.eng = None;
        self.gpu.lost();
        let Ok(gpu) = Gpu::new(self.hwnd) else { return };
        self.gpu = gpu;
        self.lib_thumbs.clear();
        self.lib_thumb_lru.clear();
        self.lib_thumbs_requested.clear();
        self.art = self.art_px.as_ref().and_then(|a| self.gpu.bitmap(&a.px, a.w, a.h));
        self.eng = Engine::new(self.hwnd, &self.gpu.dev).ok();
        self.apply_volume();
        if self.loaded {
            self.pending_seek = Some(at);
            self.load(plays);
        }
        self.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::commands::C_NEXT;

    #[test]
    fn one_press_through_all_ways_counts_once() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut l = LastPress::NONE;
        assert!(!l.again(C_PLAY_PAUSE, KEY, ms(0)));
        assert!(l.again(C_PLAY_PAUSE, WINDOW, ms(2)));
        assert!(l.again(C_PAUSE, CONTROLS, ms(30)), "Windows sends the same press as Pause");
        assert!(!l.again(C_PLAY_PAUSE, KEY, ms(200)), "a new press");
        assert!(l.again(C_PLAY, CONTROLS, ms(220)));
        assert!(!l.again(C_NEXT, WINDOW, ms(300)));
        assert!(!l.again(C_NEXT, WINDOW, ms(400)), "two quick presses are two tracks");
        assert!(!l.again(C_NEXT, CONTROLS, ms(900)), "too late to be the same press");
    }

    #[test]
    fn only_long_gaps_are_late() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut l = Late::default();
        for n in [0, 16, 33, 83, 283] {
            l.picture(ms(n));
        }
        assert_eq!((l.count, l.longest.as_millis()), (1, 200));
        l.restart();
        l.picture(ms(5000));
        assert_eq!(l.count, 1, "a pause isn't late");
    }
}
