//! How Clock looks. Every page is made of the same few parts: cards, buttons, and one kind of field for all times.

use super::edit::{split, Kind};
use super::*;

const NAV: f32 = 172.0;
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const REST: Color = Color { r: 0.18, g: 0.77, b: 0.50, a: 1.0 };

/// The colors and places of one picture.
struct Ui<'a> {
    c: &'a Canvas,
    f: &'a ClockFonts,
    dark: bool,
    hover: Option<Hit>,
    edit: Option<Edit>,
    hits: Vec<(Rect, Hit)>,
    accent: Color,
    accent_hot: Color,
    on_accent: Color,
    text: Color,
    sub: Color,
    card: Color,
    line: Color,
    line_hot: Color,
    btn: Color,
    hot: Color,
}

fn rect(left: f32, top: f32, w: f32, h: f32) -> Rect {
    Rect { left, top, right: left + w, bottom: top + h }
}

/// Clips a text to its place without moving it.
fn row(l: f32, t: f32, r: f32, h: f32) -> Rect {
    Rect { left: l, top: t, right: r.max(l), bottom: t + h }
}

impl Ui<'_> {
    fn hit(&mut self, r: Rect, h: Hit) {
        self.hits.push((r, h));
    }

    fn panel(&self, r: Rect) {
        crate::chrome::draw_card(self.c, r, 12.0, self.dark, self.card, self.line);
    }

    fn button(&mut self, r: Rect, label: &str, strong: bool, h: Hit) {
        let hot = self.hover == Some(h);
        if strong {
            self.c.fill(r, 7.0, if hot { self.accent_hot } else { self.accent });
            self.c.stroke(r, 7.0, Color { a: if hot { 0.30 } else { 0.16 }, ..self.on_accent }, 1.0);
        } else {
            self.c.fill(r, 7.0, if hot { self.hot } else { self.btn });
            self.c.stroke(r, 7.0, if hot { self.line_hot } else { self.line }, 1.0);
        }
        self.c.text(label, &self.f.btn, r, if strong { self.on_accent } else { self.text });
        self.hit(r, h);
    }

    /// A button with a sign instead of words.
    fn sign(&mut self, r: Rect, glyph: &str, h: Hit) {
        let hot = self.hover == Some(h);
        if hot {
            self.c.fill(r, 6.0, self.hot);
            self.c.stroke(r, 6.0, self.line_hot, 1.0);
        }
        self.c.text(glyph, &self.f.ico, r, if hot { self.text } else { self.sub });
        self.hit(r, h);
    }

    /// Two arrows, one above the other.
    fn arrows(&mut self, r: Rect, up: Hit, down: Hit) {
        let mid = (r.top + r.bottom) * 0.5;
        for (q, g, h) in [(Rect { bottom: mid, ..r }, "\u{E70E}", up), (Rect { top: mid, ..r }, "\u{E70D}", down)] {
            if self.hover == Some(h) {
                self.c.fill(q, 4.0, self.hot);
            }
            self.c.text(g, &self.f.chevron, q, if self.hover == Some(h) { self.text } else { self.sub });
            self.hit(q, h);
        }
    }

    fn frame(&self, r: Rect) {
        self.c.fill(r, 7.0, self.btn);
        self.c.stroke(r, 7.0, self.line, 1.0);
    }

    fn field_width(kind: Kind, large: bool) -> f32 {
        let n = kind.cells() as f32;
        if large { n * 58.0 + (n - 1.0) * 12.0 + 34.0 } else { n * 28.0 + (n - 1.0) * 8.0 + 28.0 }
    }

    /// The field for a time. Click a cell and type; or use the arrows, or the mouse wheel.
    fn field(&mut self, left: f32, top: f32, large: bool, slot: Slot, secs: u32) -> Rect {
        let kind = slot.kind();
        let (cw, gap, h) = if large { (58.0, 12.0, 54.0) } else { (28.0, 8.0, 32.0) };
        let r = rect(left, top, Self::field_width(kind, large), h);
        self.frame(r);
        let v = split(secs);
        let mut x = left + 4.0;
        for (i, n) in v.iter().enumerate().take(kind.cells()) {
            let q = rect(x, top + 3.0, cw, h - 6.0);
            let chosen = self.edit.is_some_and(|e| e.slot == slot && e.cell == i);
            let hit = Hit::Cell(slot, i);
            if chosen {
                self.c.fill(q, 5.0, self.accent);
            } else if self.hover == Some(hit) {
                self.c.fill(q, 5.0, self.hot);
            }
            let font = if large { &self.f.cell } else { &self.f.small_cell };
            self.c.text(&format!("{n:02}"), font, q, if chosen { self.on_accent } else { self.text });
            self.hit(q, hit);
            x += cw;
            if i + 1 < kind.cells() {
                self.c.text(":", font, rect(x, top + 2.0, gap, h - 6.0), self.sub);
                x += gap;
            }
        }
        let w = if large { 24.0 } else { 18.0 };
        self.arrows(rect(r.right - w - 3.0, top + 3.0, w, h - 6.0), Hit::Step(slot, 1), Hit::Step(slot, -1));
        r
    }

    /// The same look for a plain number.
    fn number(&mut self, right: f32, top: f32, label: &str, up: Hit, down: Hit) {
        let r = rect(right - 80.0, top, 80.0, 32.0);
        self.frame(r);
        self.c.text(label, &self.f.small_cell, Rect { right: r.right - 22.0, ..r }, self.text);
        self.arrows(rect(r.right - 21.0, top + 3.0, 18.0, 26.0), up, down);
    }

    fn switch(&mut self, right: f32, cy: f32, on: bool, h: Hit) {
        let r = rect(right - 42.0, cy - 11.0, 42.0, 22.0);
        let hot = self.hover == Some(h);
        self.c.fill(r, 11.0, if on { if hot { self.accent_hot } else { self.accent } } else if hot { self.hot } else { self.btn });
        if !on {
            self.c.stroke(r, 11.0, if hot { self.line_hot } else { self.line }, 1.0);
        }
        self.c.circle(if on { r.right - 11.0 } else { r.left + 11.0 }, cy, 7.5, if on { self.on_accent } else { self.text });
        self.hit(r, h);
    }

    /// Seven small buttons for the days of a week.
    fn days(&mut self, left: f32, top: f32, w: f32, h: f32, days: u8, live: bool, hit: impl Fn(u8) -> Hit) {
        for (i, d) in DAYS.iter().enumerate() {
            let r = rect(left + i as f32 * (w + 4.0), top, w, h);
            let on = days >> i & 1 == 1;
            let ht = hit(i as u8);
            let hot = self.hover == Some(ht);
            let chosen = if live { Color { a: if hot { 0.56 } else { 0.40 }, ..self.accent } } else { self.hot };
            self.c.fill(r, 5.0, if on { chosen } else if hot { self.hot } else { self.btn });
            if on && live {
                self.c.stroke(r, 5.0, Color { a: if hot { 0.85 } else { 0.62 }, ..self.accent }, 1.0);
            } else if hot {
                self.c.stroke(r, 5.0, self.line_hot, 1.0);
            }
            let name = crate::lang::tr(d);
            let short: String = if w < 26.0 { name.chars().take(2).collect() } else { name.chars().take(3).collect() };
            let ink = if (on && live) || hot { self.text } else { self.sub };
            self.c.text(crate::lang::keep(&short), &self.f.ring, rect(r.left, r.top, w, h), ink);
            self.hit(r, ht);
        }
    }

    /// Lists move by whole rows. Gives the first row; a thin bar at the right shows the place.
    fn list(&self, top_row: &mut usize, rows: usize, area: Rect, row_h: f32) -> usize {
        let fit = (((area.bottom - area.top) / row_h).floor().max(1.0)) as usize;
        *top_row = (*top_row).min(rows.saturating_sub(fit));
        if rows > fit {
            let h = area.bottom - area.top;
            let len = (h * fit as f32 / rows as f32).max(24.0);
            let at = area.top + (h - len) * *top_row as f32 / (rows - fit) as f32;
            self.c.fill(rect(area.right + 7.0, at, 4.0, len), 2.0, self.sub);
        }
        *top_row
    }
}

impl AppState {
    pub(super) fn paint(&mut self, hdc: HDC) {
        if let Some(cv) = self.draw() {
            cv.blit_with(hdc, &self.hits);
            cv.keep();
        }
    }

    fn draw(&mut self) -> Option<Canvas> {
        let (pw, ph) = ((self.w * self.scale).round().max(1.0) as i32, (self.h * self.scale).round().max(1.0) as i32);
        if (self.fonts.scale - self.scale).abs() > 0.001 {
            self.fonts = ClockFonts::new(self.scale);
        }
        let cv = Canvas::lend(pw, ph, self.scale)?;
        cv.set_mica(true);
        cv.backdrop(self.dark);
        let (dark, a) = (self.dark, self.accent);
        let white = |n: f32| rgba(255, 255, 255, n);
        let accent_hot = if dark {
            Color {
                r: (a.r + (1.0 - a.r) * 0.14).clamp(0.0, 1.0),
                g: (a.g + (1.0 - a.g) * 0.14).clamp(0.0, 1.0),
                b: (a.b + (1.0 - a.b) * 0.14).clamp(0.0, 1.0),
                a: 1.0,
            }
        } else {
            Color { r: (a.r * 0.88).clamp(0.0, 1.0), g: (a.g * 0.88).clamp(0.0, 1.0), b: (a.b * 0.88).clamp(0.0, 1.0), a: 1.0 }
        };
        let mut u = Ui {
            c: &cv,
            f: &self.fonts,
            dark,
            hover: self.hover,
            edit: self.edit,
            hits: Vec::new(),
            accent: a,
            accent_hot,
            on_accent: if a.r * 0.299 + a.g * 0.587 + a.b * 0.114 > 0.58 { rgba(16, 16, 22, 1.0) } else { white(1.0) },
            text: if dark { rgba(245, 246, 250, 1.0) } else { rgba(22, 24, 30, 1.0) },
            sub: if dark { rgba(176, 181, 194, 1.0) } else { rgba(86, 92, 106, 1.0) },
            card: if dark { white(0.055) } else { white(0.84) },
            line: if dark { white(0.09) } else { rgba(0, 0, 0, 0.09) },
            line_hot: if dark { white(0.22) } else { rgba(0, 0, 0, 0.20) },
            btn: if dark { white(0.08) } else { rgba(0, 0, 0, 0.045) },
            hot: if dark { white(0.16) } else { rgba(0, 0, 0, 0.10) },
        };

        crate::chrome::draw_titlebar(
            &cv,
            self.hwnd,
            self.w,
            self.scale,
            dark,
            a,
            Some("\u{E823}"),
            "Clock",
            self.cap_hot,
        );

        u.c.line(NAV + 1.0, 40.0, NAV + 1.0, self.h - 14.0, u.line, 1.0);
        for (i, p) in Page::ALL.into_iter().enumerate() {
            let r = rect(10.0, 46.0 + i as f32 * 40.0, NAV - 20.0, 34.0);
            let on = self.page == p;
            let is_hot = u.hover == Some(Hit::Nav(p));
            if on {
                u.c.fill(r, 8.0, Color { a: if dark { 0.17 } else { 0.12 }, ..u.accent });
                u.c.stroke(r, 8.0, Color { a: if is_hot { 0.52 } else { 0.34 }, ..u.accent }, 1.0);
                u.c.fill(rect(r.left + 3.0, r.top + 7.0, 3.5, 20.0), 1.75, u.accent);
            } else if is_hot {
                u.c.fill(r, 8.0, u.hot);
                u.c.stroke(r, 8.0, u.line, 1.0);
            }
            u.c.text(p.icon(), &u.f.ico, rect(r.left + 12.0, r.top, 24.0, 34.0), if on { u.accent } else if is_hot { u.text } else { u.sub });
            let label_font = if on { &u.f.nav_active } else { &u.f.body };
            u.c.text(p.label(), label_font, row(r.left + 42.0, r.top + 7.0, r.right - 16.0, 20.0), if on || is_hot { u.text } else { u.sub });
            // A dot says that something counts there.
            let live = match p {
                Page::Focus => focus::current().running(),
                Page::Timer => self.timers.iter().any(|t| t.running),
                Page::Stopwatch => self.sw_running,
                _ => false,
            };
            if live {
                u.c.circle(r.right - 10.0, r.top + 17.0, 3.0, u.accent);
            }
            u.hit(r, Hit::Nav(p));
        }

        let (left, right) = (NAV + 14.0, self.w - 20.0);
        let mut y = 46.0;
        if let Some(says) = &self.banner {
            let b = Rect { left, top: y, right, bottom: y + 44.0 };
            u.c.fill(b, 8.0, u.accent);
            let mut x = b.right - 8.0;
            let more = self.ringing.is_some_and(|r| r.0 != Ringing::Focus);
            for (label, h) in [("Stop", Hit::RingStop)].into_iter().chain(more.then_some(("5 more minutes", Hit::RingMore))) {
                let w = u.c.text_w(label, &u.f.btn) + 24.0;
                let q = rect(x - w, b.top + 8.0, w, 28.0);
                let shade = if u.hover == Some(h) { 0.34 } else { 0.2 };
                u.c.fill(q, 5.0, rgba(0, 0, 0, shade));
                u.c.text(label, &u.f.btn, q, u.on_accent);
                u.hit(q, h);
                x = q.left - 6.0;
            }
            u.c.text(says, &u.f.body, row(b.left + 14.0, b.top + 13.0, x - 8.0, 22.0), u.on_accent);
            y += 54.0;
        }
        u.c.text(self.page.label(), &u.f.h1, row(left, y, right, 34.0), u.text);
        let area = Rect { left, top: y + 44.0, right, bottom: self.h - 18.0 };
        let mut top_row = self.top_row;
        match self.page {
            Page::Focus => self.focus_page(&mut u, area),
            Page::Timer => self.timer_page(&mut u, area, &mut top_row),
            Page::Alarm => self.alarm_page(&mut u, area, &mut top_row),
            Page::Stopwatch => self.stopwatch_page(&mut u, area, &mut top_row),
            Page::World => self.world_page(&mut u, area, &mut top_row),
            Page::Sound => sound_page(&mut u, area),
        }
        let hits = u.hits;
        (self.top_row, self.hits) = (top_row, hits);
        Some(cv)
    }

    fn focus_page(&self, u: &mut Ui, area: Rect) {
        u.panel(area);
        let f = focus::current();
        let now = focus::now_ms();
        let left_ms = f.left_ms(now);
        let idle = f.run == focus::Run::Idle;
        // The session at the left, how long everything takes at the right.
        let split_x = area.left + (area.right - area.left) * if area.right - area.left < 520.0 { 0.38 } else { 0.46 };
        let mid = (area.left + split_x) * 0.5;
        let (w, h) = (split_x - area.left, area.bottom - area.top);
        let r = ((h - 128.0) * 0.5).min(w * 0.5 - 22.0).clamp(60.0, 112.0);
        let top = area.top + (h - (2.0 * r + 104.0)) * 0.5;
        let cy = top + r;
        let tone = if f.phase == Phase::Work { u.accent } else { REST };
        u.c.ring(mid, cy, r, 6.8, left_ms as f32 / f.total_ms().max(1) as f32, u.hot, tone);
        u.c.text(f.phase.label(), &u.f.ring, rect(mid - r, cy - 46.0, 2.0 * r, 20.0), tone);
        u.c.text(&fmt_hms(left_ms), if left_ms > 3_599_000 { &u.f.cell } else { &u.f.big }, rect(mid - r, cy - 28.0, 2.0 * r, 56.0), u.text);
        let under = match f.run {
            focus::Run::Until(_) => {
                let (h, m) = clock_in(left_ms);
                format!("Until {h:02}:{m:02}")
            }
            focus::Run::Paused(_) => "Paused".into(),
            focus::Run::Idle => format!("Round {} of {}", f.round, f.rounds),
        };
        u.c.text(&under, &u.f.ring, rect(mid - r, cy + 28.0, 2.0 * r, 18.0), u.sub);
        // One dot for each round: done, this one, still to come.
        let dots = cy + r + 20.0;
        let done = if f.phase == Phase::Work { f.round - 1 } else { f.round };
        for i in 0..f.rounds {
            let x = mid + (i as f32 - (f.rounds - 1) as f32 * 0.5) * 15.0;
            let this = i + 1 == f.round && f.phase == Phase::Work;
            u.c.circle(x, dots, if this { 4.5 } else { 3.5 }, if i < done || this { tone } else { u.hot });
        }
        let by = dots + 18.0;
        let go = match f.run {
            focus::Run::Until(_) => "Pause",
            focus::Run::Paused(_) => "Resume",
            focus::Run::Idle => "Start",
        };
        let fresh = idle && f.phase == Phase::Work && f.round == 1;
        let more = if fresh { 1 } else { 2 };
        let x = mid - (120.0 + more as f32 * 42.0) * 0.5;
        u.button(rect(x, by, 120.0, 36.0), go, true, Hit::FocusToggle);
        u.sign(rect(x + 126.0, by, 36.0, 36.0), "\u{E893}", Hit::FocusSkip);
        if !fresh {
            u.sign(rect(x + 168.0, by, 36.0, 36.0), "\u{E71A}", Hit::FocusStop);
        }

        u.c.fill(rect(split_x, area.top + 20.0, 1.0, h - 40.0), 0.0, u.line);
        let (l, r) = (split_x + 16.0, area.right - 16.0);
        let step = ((h - 60.0) / 5.0).clamp(42.0, 52.0);
        let mut y = area.top + ((h - 34.0 - 5.0 * step) * 0.5).max(8.0);
        for p in [Phase::Work, Phase::Rest, Phase::Long] {
            let fw = Ui::field_width(Kind::Length, false);
            u.c.text(p.label(), &u.f.body, row(l, y + 8.0, r - fw - 8.0, 20.0), u.text);
            u.field(r - fw, y, false, Slot::Part(p), self.time_of(Slot::Part(p)));
            y += step;
        }
        u.c.text("Rounds", &u.f.body, row(l, y + 8.0, r - 88.0, 20.0), u.text);
        u.number(r, y, &f.rounds.to_string(), Hit::FocusRounds(1), Hit::FocusRounds(-1));
        y += step;
        u.c.text("Go on by itself", &u.f.body, row(l, y + 8.0, r - 50.0, 20.0), u.text);
        u.switch(r, y + 16.0, f.goes_on, Hit::FocusGoesOn);
        y += step;
        let foot = if idle { format!("Finished today: {}", f.done_on(focus::today())) } else { "New times count from the next part on".into() };
        u.c.text(&foot, &u.f.sub, row(l, y + 2.0, r, 18.0), u.sub);
    }

    fn timer_page(&self, u: &mut Ui, area: Rect, top_row: &mut usize) {
        let top = Rect { bottom: area.top + 104.0, ..area };
        u.panel(top);
        let f = u.field(top.left + 16.0, top.top + 14.0, true, Slot::NewTimer, self.time_of(Slot::NewTimer));
        for (i, s) in ["hours", "minutes", "seconds"].into_iter().enumerate() {
            u.c.text(s, &u.f.ring, rect(f.left + 4.0 + i as f32 * 70.0 - 6.0, f.bottom + 4.0, 70.0, 18.0), u.sub);
        }
        let w = (top.right - f.right - 32.0).min(130.0);
        u.button(rect(top.right - 16.0 - w, top.top + 22.0, w, 38.0), "Start", true, Hit::TimerNew);

        let area = Rect { top: top.bottom + 12.0, ..area };
        if self.timers.is_empty() {
            u.c.text("Set a time and press Start. Timers you used stay here.", &u.f.body, row(area.left + 4.0, area.top + 8.0, area.right, 22.0), u.sub);
        }
        let cols = if area.right - area.left >= 480.0 { 2 } else { 1 };
        let (w, h) = ((area.right - area.left - (cols as f32 - 1.0) * 12.0) / cols as f32, 122.0);
        let first = u.list(top_row, self.timers.len().div_ceil(cols), Rect { bottom: area.bottom + 12.0, ..area }, h + 12.0);
        for (i, t) in self.timers.iter().enumerate().skip(first * cols) {
            let r = rect(area.left + (i % cols) as f32 * (w + 12.0), area.top + (i / cols - first) as f32 * (h + 12.0), w, h);
            if r.bottom > area.bottom + 1.0 {
                break;
            }
            u.panel(r);
            let name = row(r.left + 14.0, r.top + 9.0, r.right - 42.0, 20.0);
            u.c.text(crate::lang::keep(&t.name), &u.f.body, name, if u.hover == Some(Hit::TimerName(i)) { u.accent } else { u.text });
            u.hit(name, Hit::TimerName(i));
            u.sign(rect(r.right - 34.0, r.top + 5.0, 28.0, 28.0), "\u{E711}", Hit::TimerDelete(i));
            let under_way = t.running || t.finished || t.rem_ms != t.total_ms;
            if under_way {
                let c = if t.finished { u.accent } else { u.text };
                u.c.text(&fmt_hms(t.rem_ms), &u.f.med, row(r.left + 14.0, r.top + 33.0, r.right - 14.0, 34.0), c);
            } else {
                u.field(r.left + 12.0, r.top + 34.0, false, Slot::Timer(i), self.time_of(Slot::Timer(i)));
            }
            let bar = rect(r.left + 14.0, r.top + 72.0, w - 28.0, 4.0);
            if under_way {
                u.c.fill(bar, 2.0, u.hot);
            }
            let part = t.rem_ms as f32 / t.total_ms.max(1) as f32;
            if under_way && part > 0.01 {
                u.c.fill(Rect { right: bar.left + (w - 28.0) * part.min(1.0), ..bar }, 2.0, u.accent);
            }
            let (by, bw) = (r.bottom - 38.0, (w - 40.0) / 3.0);
            let go = if t.running { "Pause" } else if under_way && !t.finished { "Resume" } else { "Start" };
            u.button(rect(r.left + 14.0, by, if under_way { bw } else { w - 28.0 }, 28.0), go, !t.running, Hit::TimerToggle(i));
            if under_way {
                u.button(rect(r.left + 20.0 + bw, by, bw, 28.0), "+1 min", false, Hit::TimerMore(i));
                u.button(rect(r.left + 26.0 + 2.0 * bw, by, bw, 28.0), "Reset", false, Hit::TimerReset(i));
            }
        }
    }

    fn alarm_page(&self, u: &mut Ui, area: Rect, top_row: &mut usize) {
        let top = Rect { bottom: area.top + 88.0, ..area };
        u.panel(top);
        let f = u.field(top.left + 16.0, top.top + 17.0, true, Slot::NewAlarm, self.time_of(Slot::NewAlarm));
        let room = top.right - 16.0 - f.right - 16.0;
        let dw = ((room - 24.0) / 7.0).clamp(20.0, 38.0);
        u.days(f.right + 16.0, top.top + 14.0, dw, 24.0, self.new_days, true, Hit::NewDay);
        u.button(rect(f.right + 16.0, top.top + 46.0, 7.0 * dw + 24.0, 28.0), "Add alarm", true, Hit::AlarmNew);

        let area = Rect { top: top.bottom + 12.0, bottom: area.bottom - 22.0, ..area };
        let first = u.list(top_row, self.alarms.len(), Rect { bottom: area.bottom + 10.0, ..area }, 72.0);
        for (i, a) in self.alarms.iter().enumerate().skip(first) {
            let r = Rect { top: area.top + (i - first) as f32 * 72.0, bottom: area.top + (i - first) as f32 * 72.0 + 62.0, ..area };
            if r.bottom > area.bottom + 1.0 {
                break;
            }
            u.panel(r);
            let f = u.field(r.left + 14.0, r.top + 15.0, false, Slot::Alarm(i), self.time_of(Slot::Alarm(i)));
            let x = f.right + 16.0;
            let name = row(x, r.top + 8.0, r.right - 100.0, 20.0);
            let c = if u.hover == Some(Hit::AlarmName(i)) { u.accent } else if a.enabled { u.text } else { u.sub };
            u.c.text(crate::lang::keep(&a.label), &u.f.body, name, c);
            u.hit(name, Hit::AlarmName(i));
            let dw = ((r.right - 100.0 - x - 24.0) / 7.0).clamp(18.0, 30.0);
            u.days(x, r.top + 32.0, dw, 20.0, a.days, a.enabled, |d| Hit::AlarmDay(i, d));
            u.switch(r.right - 46.0, r.top + 31.0, a.enabled, Hit::AlarmToggle(i));
            u.sign(rect(r.right - 38.0, r.top + 16.0, 30.0, 30.0), "\u{E711}", Hit::AlarmDelete(i));
        }
        u.c.text("Alarms ring as long as you are signed in, even when this window is closed.", &u.f.sub, row(area.left + 4.0, area.bottom + 6.0, area.right, 18.0), u.sub);
    }

    fn stopwatch_page(&self, u: &mut Ui, area: Rect, top_row: &mut usize) {
        u.panel(area);
        let mid = (area.left + area.right) * 0.5;
        u.c.text(&fmt_sw(self.sw_current()), &u.f.big, rect(mid - 170.0, area.top + 18.0, 340.0, 62.0), u.text);
        let by = area.top + 92.0;
        let zero = !self.sw_running && self.sw_elapsed.is_zero();
        let go = if self.sw_running { "Pause" } else if zero { "Start" } else { "Resume" };
        let more = if zero { 0.0 } else { 98.0 };
        let x = mid - (120.0 + more) * 0.5;
        u.button(rect(x, by, 120.0, 36.0), go, true, Hit::SwToggle);
        if self.sw_running {
            u.button(rect(x + 128.0, by, 90.0, 36.0), "Lap", false, Hit::SwLap);
        } else if !zero {
            u.button(rect(x + 128.0, by, 90.0, 36.0), "Reset", false, Hit::SwReset);
        }
        let y = by + 52.0;
        if self.sw_laps.is_empty() {
            return u.c.text("Space starts and pauses, L takes a lap", &u.f.ring, rect(area.left, y + 2.0, area.right - area.left, 18.0), u.sub);
        }
        let (l, r) = (area.left + 20.0, area.right - 20.0);
        let third = (r - l) / 3.0;
        u.c.text("Lap", &u.f.sub, row(l + 6.0, y, l + third, 20.0), u.sub);
        let hw_t = u.c.text_w("Time", &u.f.sub);
        u.c.text("Time", &u.f.sub, row((l + 2.0 * third - 12.0 - hw_t).max(l + third), y, l + 2.0 * third - 10.0, 20.0), u.sub);
        let hw_tot = u.c.text_w("Total", &u.f.sub);
        u.c.text("Total", &u.f.sub, row((r - 6.0 - hw_tot).max(l + 2.0 * third), y, r - 4.0, 20.0), u.sub);
        u.c.line(l, y + 21.0, r, y + 21.0, u.line, 1.0);
        // The quickest and the slowest, as soon as there is something to compare.
        let ends = (self.sw_laps.len() > 2).then(|| (self.sw_laps.iter().map(|x| x.0).min(), self.sw_laps.iter().map(|x| x.0).max()));
        let list = Rect { left: l, top: y + 26.0, right: r + 4.0, bottom: area.bottom - 8.0 };
        let first = u.list(top_row, self.sw_laps.len(), list, 26.0);
        for (i, (lap, total)) in self.sw_laps.iter().enumerate().skip(first) {
            let y = list.top + (i - first) as f32 * 26.0;
            if y + 26.0 > list.bottom + 1.0 {
                break;
            }
            if (i - first) % 2 == 1 {
                u.c.fill(rect(l, y, r - l, 24.0), 4.0, Color { a: if u.dark { 0.035 } else { 0.025 }, ..u.text });
            }
            let c = match ends {
                Some((min, _)) if min == Some(*lap) => REST,
                Some((_, max)) if max == Some(*lap) => rgba(232, 122, 74, 1.0),
                _ => u.text,
            };
            let idx_s = format!("#{:02}", self.sw_laps.len() - i);
            let lap_s = fmt_sw(*lap);
            let tot_s = fmt_sw(*total);
            u.c.text(&idx_s, &u.f.mono, row(l + 6.0, y + 2.0, l + third, 22.0), c);
            let lw = u.c.text_w(&lap_s, &u.f.mono);
            u.c.text(&lap_s, &u.f.mono, row((l + 2.0 * third - 12.0 - lw).max(l + third), y + 2.0, l + 2.0 * third - 10.0, 22.0), c);
            let tw = u.c.text_w(&tot_s, &u.f.mono);
            u.c.text(&tot_s, &u.f.mono, row((r - 6.0 - tw).max(l + 2.0 * third), y + 2.0, r - 4.0, 22.0), u.sub);
        }
    }

    fn world_page(&self, u: &mut Ui, area: Rect, top_row: &mut usize) {
        let bar = Rect { bottom: area.top + 36.0, ..area };
        u.frame(bar);
        u.c.stroke(bar, 7.0, u.accent, 1.0);
        u.c.text("\u{E721}", &u.f.ico, rect(bar.left + 6.0, bar.top, 28.0, 36.0), u.sub);
        let inner = row(bar.left + 38.0, bar.top + 9.0, bar.right - 40.0, 20.0);
        if self.find.is_empty() {
            u.c.text("Type a city or a country to add it", &u.f.body, inner, u.sub);
            u.c.text_cursor(inner.left, inner.top, inner.bottom);
        } else {
            let (caret, sel) = crate::text_edit::view(CITY_BOX, &self.find);
            let x = |at: usize| (inner.left + u.c.text_w(&self.find[..at], &u.f.body)).min(inner.right);
            if !sel.is_empty() {
                u.c.fill(Rect { left: x(sel.start), right: x(sel.end), top: inner.top - 2.0, bottom: inner.bottom }, 3.0, Color { a: 0.35, ..u.accent });
            }
            u.c.text(crate::lang::keep(&self.find), &u.f.body, inner, u.text);
            u.c.fill(rect(x(caret), inner.top, 1.2, 17.0), 0.0, u.text);
            u.c.text_cursor(x(caret), inner.top, inner.bottom);
            u.sign(rect(bar.right - 34.0, bar.top + 4.0, 28.0, 28.0), "\u{E711}", Hit::CityClear);
        }
        let area = Rect { top: bar.bottom + 12.0, ..area };
        if !self.find.trim().is_empty() {
            if self.found.is_empty() {
                let says = if self.places.is_some() { "Nothing found" } else { "The list of cities is missing. Install AetherRS again." };
                u.c.text(says, &u.f.body, row(area.left + 4.0, area.top + 6.0, area.right, 22.0), u.sub);
            }
            let first = u.list(top_row, self.found.len(), area, 42.0);
            for (i, p) in self.found.iter().enumerate().skip(first) {
                let r = Rect { top: area.top + (i - first) as f32 * 42.0, bottom: area.top + (i - first) as f32 * 42.0 + 38.0, ..area };
                if r.bottom > area.bottom + 1.0 {
                    break;
                }
                if u.hover == Some(Hit::CityAdd(i)) {
                    u.c.fill(r, 7.0, u.hot);
                    u.c.stroke(r, 7.0, u.line, 1.0);
                }
                u.c.text(crate::lang::keep(&p.name), &u.f.body, row(r.left + 14.0, r.top + 2.0, r.right - 90.0, 20.0), u.text);
                u.c.text(crate::lang::keep(&p.region), &u.f.sub, row(r.left + 14.0, r.top + 20.0, r.right - 90.0, 18.0), u.sub);
                if let Some(t) = zones::there(&p.zone) {
                    let s = format!("{:02}:{:02}", t.hour, t.minute);
                    let w = u.c.text_w(&s, &u.f.mono) + 2.0;
                    u.c.text(&s, &u.f.mono, row(r.right - 14.0 - w, r.top + 10.0, r.right - 10.0, 20.0), u.sub);
                }
                u.hit(r, Hit::CityAdd(i));
            }
            return;
        }
        // SAFETY: no parameters.
        let here = unsafe { GetLocalTime() };
        let home = aether_shell_core::places::last().map(|p| p.0.name);
        let first = u.list(top_row, self.cities.len() + 1, Rect { bottom: area.bottom + 8.0, ..area }, 62.0);
        for i in first..=self.cities.len() {
            let r = Rect { top: area.top + (i - first) as f32 * 62.0, bottom: area.top + (i - first) as f32 * 62.0 + 54.0, ..area };
            if r.bottom > area.bottom + 1.0 {
                break;
            }
            u.panel(r);
            let (name, more, hour, minute) = if i == 0 {
                (home.clone().unwrap_or_else(|| crate::lang::tr("Here").into_owned()), crate::lang::tr("Local time").into_owned(), here.wHour, here.wMinute)
            } else {
                let p = &self.cities[i - 1];
                let Some(t) = zones::there(&p.zone) else { continue };
                let day = crate::lang::tr(["Yesterday", "Today", "Tomorrow"][(t.day.clamp(-1, 1) + 1) as usize]);
                let ahead = zones::difference(t.ahead);
                let ahead = if ahead.is_empty() { crate::lang::tr("same time as here").into_owned() } else { ahead };
                (p.name.clone(), format!("{day}, {ahead}  \u{00B7}  {}", p.region), t.hour, t.minute)
            };
            let sun = (6..18).contains(&hour);
            let tone = if sun { rgba(240, 172, 60, 1.0) } else { rgba(126, 146, 220, 1.0) };
            u.c.text(if sun { "\u{E706}" } else { "\u{E708}" }, &u.f.ico, rect(r.left + 10.0, r.top, 30.0, 54.0), tone);
            let ts = format!("{hour:02}:{minute:02}");
            let tw = u.c.text_w(&ts, &u.f.med) + 4.0;
            let tx = r.right - 48.0 - tw;
            u.c.text(&ts, &u.f.med, row(tx, r.top + 10.0, r.right - 44.0, 34.0), u.text);
            u.c.text(crate::lang::keep(&name), &u.f.body, row(r.left + 48.0, r.top + 8.0, tx - 8.0, 20.0), u.text);
            u.c.text(crate::lang::keep(&more), &u.f.sub, row(r.left + 48.0, r.top + 29.0, tx - 8.0, 18.0), u.sub);
            if i > 0 {
                u.sign(rect(r.right - 38.0, r.top + 12.0, 30.0, 30.0), "\u{E711}", Hit::CityDelete(i - 1));
            }
        }
    }
}

fn sound_page(u: &mut Ui, area: Rect) {
    let chosen = tones::chosen();
    let own = chosen.contains('\\');
    // In a wide window the volume would stand far away from its name.
    let area = Rect { right: area.right.min(area.left + 680.0), ..area };
    let r = Rect { bottom: (area.top + 8.0 * 40.0 + 18.0).min(area.bottom), ..area };
    u.panel(r);
    let step = ((r.bottom - r.top - 16.0) / 8.0).min(40.0);
    let mut y = r.top + 8.0;
    let mut line = |u: &mut Ui, label: &str, on: bool, h: Hit| {
        let q = Rect { left: r.left + 6.0, right: r.right - 6.0, top: y, bottom: y + step - 2.0 };
        if u.hover == Some(h) {
            u.c.fill(q, 6.0, u.hot);
            u.c.stroke(q, 6.0, u.line, 1.0);
        }
        let cy = (q.top + q.bottom) * 0.5;
        u.c.circle(q.left + 18.0, cy, 8.0, if on { u.accent } else { u.hot });
        if on {
            u.c.circle(q.left + 18.0, cy, 3.5, u.on_accent);
        }
        u.c.text(label, &u.f.body, row(q.left + 38.0, cy - 9.0, q.right - 12.0, 20.0), u.text);
        u.hit(q, h);
        y += step;
    };
    for (i, (id, name)) in tones::TONES.iter().enumerate() {
        line(u, name, !own && chosen == *id, Hit::Tone(i));
    }
    let name = chosen.rsplit('\\').next().unwrap_or("").to_string();
    line(u, if own { crate::lang::keep(&name) } else { "Your own sound (WAV)\u{2026}" }, own, Hit::ToneFile);
    u.c.text("Volume", &u.f.body, row(r.left + 24.0, y + 8.0, r.right - 100.0, 20.0), u.text);
    u.number(r.right - 16.0, y + 1.0, &format!("{}%", tones::volume()), Hit::Volume(1), Hit::Volume(-1));
}

/// The time of day after so many milliseconds.
fn clock_in(ms: u64) -> (u32, u32) {
    // SAFETY: no parameters.
    let t = unsafe { GetLocalTime() };
    let s = (u64::from(t.wHour) * 3600 + u64::from(t.wMinute) * 60 + u64::from(t.wSecond) + ms.div_ceil(1000)) % 86_400;
    ((s / 3600) as u32, (s / 60 % 60) as u32)
}

/// Pictures of all pages, for looking at them without a window: `aetherclock --preview <folder>`.
#[cfg(debug_assertions)]
pub(super) fn preview(dir: &str) {
    let _ = std::fs::create_dir_all(dir);
    let mut n = 0;
    let mut shoot = |st: &mut AppState, name: &str| {
        let Some(c) = st.draw() else { return };
        n += 1;
        let _ = c.save_bmp(&std::path::Path::new(dir).join(format!("{n:02}-{name}.bmp")));
    };
    for (w, h, dark, tag) in [(806.0, 522.0, true, ""), (660.0, 462.0, false, "-small")] {
        let mut st = new_state(HWND::default(), first_state(), 1.5, (w, h));
        st.dark = dark;
        shoot(&mut st, &format!("focus{tag}"));
        st.page = Page::Timer;
        st.timers[0].start();
        st.timers[0].rem_ms = 134_000;
        st.timers[1].name = "Pasta".into();
        st.choose_cell(Slot::NewTimer, 1);
        shoot(&mut st, &format!("timer{tag}"));
        st.edit = None;
        st.page = Page::Alarm;
        st.alarms.push(AlarmItem::new(6 * 60 + 45, 0b1_1111, "Work".into()));
        shoot(&mut st, &format!("alarm{tag}"));
        st.page = Page::Stopwatch;
        st.sw_elapsed = Duration::from_millis(754_320);
        st.sw_laps = [(61_200, 754_320), (58_900, 693_120), (70_040, 634_220)].map(|(a, b)| (Duration::from_millis(a), Duration::from_millis(b))).to_vec();
        shoot(&mut st, &format!("stopwatch{tag}"));
        st.page = Page::World;
        shoot(&mut st, &format!("world{tag}"));
        st.find = "man".into();
        st.search_cities();
        shoot(&mut st, &format!("search{tag}"));
        st.page = Page::Sound;
        shoot(&mut st, &format!("sound{tag}"));
        st.page = Page::Timer;
        st.banner = Some("Time is up: Pasta".into());
        st.ringing = Some((Ringing::Timer(1), 0));
        shoot(&mut st, &format!("ringing{tag}"));
    }
}
