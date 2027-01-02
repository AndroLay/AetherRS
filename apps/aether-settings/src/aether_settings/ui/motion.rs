//! Everything that moves: the sky, scrolling, and what lights up. Nothing here runs while nothing changes.

use super::*;

impl App {
    /// Someone can see the sky: Home, in front, not scrolled away.
    pub(super) fn sky_seen(&self) -> bool {
        self.at_home() && self.active && self.scroll < HERO_H - TITLE_H && self.cv.is_some()
    }

    /// Start or stop looking after the sky, and let it go when Home is left.
    pub(super) fn sky_clock(&mut self) {
        let home = self.at_home() && self.active;
        if !self.at_home() {
            self.hero = None;
        }
        self.sky_since = match self.sky_since {
            t @ Some(_) if home => t,
            _ => home.then(std::time::Instant::now),
        };
        if !home {
            (self.flies, self.sky_moving) = (false, false);
        }
        // SAFETY: timer owned by this window.
        unsafe {
            if home {
                let _ = SetTimer(Some(self.h), T_SKY, SKY_MS, None);
            } else {
                let _ = KillTimer(Some(self.h), T_SKY);
            }
        }
    }

    pub(super) fn sky_check(&mut self) {
        // The cheap questions first: this is asked four times a second.
        self.flies = self.shell_ok
            && self.sky_seen()
            && aether_core::anim::is_enabled()
            && (self.sky_since.is_some_and(|t| t.elapsed() < SKY_FLIES) || self.mouse_in_sky())
            && scene::may_move();
    }

    pub(super) fn mouse_in_sky(&self) -> bool {
        let mut p = POINT::default();
        // SAFETY: a local variable and our own window.
        let there = unsafe { GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == self.h && windows::Win32::Graphics::Gdi::ScreenToClient(self.h, &mut p).as_bool() };
        there && p.x as f32 / self.scale > self.rail_w() && (p.y as f32 / self.scale) < HERO_H - self.scroll
    }

    /// Whether the next picture is wanted right away: `Some(true)` as fast as the screen, `Some(false)` for the sky alone.
    pub(super) fn wants_picture(&self) -> Option<bool> {
        if self.cv.is_none() {
            None
        } else if self.running {
            Some(true)
        } else {
            (self.sky_moving || self.flies).then_some(false)
        }
    }

    /// The next picture of what moves.
    pub(super) fn picture(&mut self) {
        let more = self.anim_step();
        self.paint();
        self.running = more || self.moving.get();
    }

    /// A value that glides to `to`; `rate` = how briskly. The first time it is there at once.
    pub(super) fn ease(&self, key: Key, to: f32, rate: f32) -> f32 {
        self.ease_from(key, to, to, rate)
    }

    /// The same, coming from `start` the first time.
    pub(super) fn ease_from(&self, key: Key, start: f32, to: f32, rate: f32) -> f32 {
        if !aether_core::anim::is_enabled() {
            return to;
        }
        let mut all = self.eased.borrow_mut();
        let v = all.entry(key).or_insert(start);
        *v = aether_core::anim::exp_smooth(*v, to, rate, self.dt.get());
        // Half a hundredth is less than anyone sees, also of a position on the screen.
        if (*v - to).abs() < 0.005 * to.abs().max(1.0).min(40.0) {
            *v = to;
        } else {
            self.moving.set(true);
        }
        *v
    }

    /// 0..1: how much something is lit by the pointer.
    pub(super) fn heat(&self, h: Hit) -> f32 {
        let (a, b) = match h {
            Hit::Nav(i) => (i, 1),
            Hit::NavToggle => (0, 19),
            Hit::NavClose => (0, 20),
            Hit::CrumbOverflow => (0, 21),
            Hit::CrumbClose => (0, 22),
            Hit::Link(i) => (i, 2),
            Hit::Drop(e) => (e, 3),
            Hit::DropItem(o) => (o, 4),
            Hit::Slider(e, ..) => (e, 5),
            Hit::Opt(e, o) => (e, 100 + o),
            Hit::Search => (0, 6),
            Hit::SearchClear(in_card) => (usize::from(in_card), 23),
            Hit::SearchSuggest(i) => (i, 24),
            Hit::Update => (0, 7),
            Hit::Studio => (0, 19),
            Hit::AppMgrOpt(c, o) => (c as usize, 2030 + o as usize),
            Hit::Reset => (0, 8),
            Hit::Step(n) => (n, 17),
            Hit::Help => (0, 18),
            Hit::Min => (0, 9),
            Hit::Max => (0, 10),
            Hit::Close => (0, 11),
            Hit::Bar => (0, 12),
            Hit::Status => (0, 13),
            Hit::Toast => (0, 14),
            Hit::Row(e) => (e, 15),
            Hit::DropClose => (0, 16),
            Hit::Near(e, id) => (e, 1000 + id),
            Hit::NumStep(e, dir) => (e, if dir < 0 { 2001 } else { 2002 }),
            Hit::NumEdit(e) => (e, 2003),
            Hit::NumReset(e) => (e, 2004),
            Hit::HotspotField(f) => (f as usize, 2010),
            Hit::HotspotEye => (0, 2011),
            Hit::StageScene(s) => (s as usize, 2020),
            Hit::HotspotBand(b) => (b as usize, 2012),
            Hit::HotspotSave => (0, 2013),
            Hit::HotspotRefresh => (0, 2014),
            Hit::GuidePrev => (0, 2015),
            Hit::GuideNext => (0, 2016),
            Hit::GuideClose => (0, 2017),
        };
        let on = match (h, self.hot) {
            (Hit::Slider(e, ..), Some(Hit::Slider(j, ..))) => e == j,
            (h, hot) => hot == Some(h),
        };
        self.ease((HOT, a, b), f32::from(on), 20.0)
    }

    /// Things start to move.
    pub(super) fn kick_anim(&mut self) {
        if !aether_core::anim::is_enabled() {
            self.scroll = self.scroll_to;
            self.page_t0 = None;
            self.drop_t = None;
            redraw_soon(self.h);
            return;
        }
        self.running = true;
    }

    pub(super) fn max_scroll(&self) -> f32 {
        (self.total_h + 40.0 - self.view_h()).max(0.0)
    }

    pub(super) fn scroll_by(&mut self, d: f32) {
        self.drop = None;
        self.scroll_to = (self.scroll_to + d).clamp(0.0, self.max_scroll());
        self.kick_anim();
    }

    /// Scrolling and what comes in, one step on. Returns false when it has arrived.
    pub(super) fn anim_step(&mut self) -> bool {
        let now = std::time::Instant::now();
        // After a pause the first step is a small one.
        let dt = self.anim_t.map_or(1.0, |p| now.duration_since(p).as_secs_f32());
        let dt = if dt > 0.12 { 0.008 } else { dt.clamp(0.001, 0.05) };
        self.anim_t = Some(now);
        let mut active = false;
        let d = self.scroll_to - self.scroll;
        if d.abs() < 0.25 {
            self.scroll = self.scroll_to;
        } else {
            self.scroll = aether_core::anim::exp_smooth(self.scroll, self.scroll_to, 14.0, dt);
            active = true;
        }
        for t in [&mut self.page_t0, &mut self.drop_t] {
            if t.is_some_and(|t0| now.duration_since(t0).as_secs_f32() * 1000.0 >= COME_IN_MS) {
                *t = None;
            }
            active |= t.is_some();
        }
        // The tick of a message is drawn while one watches.
        active |= self.toast_on && now.duration_since(self.toast_at).as_secs_f32() < 0.8;
        let flies = self.flies && self.sky_seen();
        self.sky_moving = self.hero.as_mut().is_some_and(|k| k.tick(flies, dt));
        active
    }

    /// Scroll so entry `e` is visible.
    pub(super) fn reveal(&mut self, e: usize) {
        let top = self.tops[e];
        let bottom = top + self.heights[e];
        let vh = self.view_h();
        let mut s = self.scroll_to;
        if top < s {
            s = (top - HEAD_H).max(0.0);
        } else if bottom > s + vh {
            s = bottom - vh + 8.0;
        }
        self.scroll_by(s - self.scroll_to);
    }
}
