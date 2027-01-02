//! The first steps after installing, and running only the apps.

use super::*;

impl App {
    /// "Set up AetherRS" is open.
    pub(super) fn setting_up(&self) -> bool {
        self.pages[self.page].id == model::setup::PAGE && !self.searching()
    }

    pub(super) fn apps_only(&self) -> bool {
        model::smart_preset_state(&self.store) == 2
    }

    /// The page was opened: from its beginning, and it is not opened by itself again.
    pub(super) fn setup_opened(&mut self) {
        crate::reg::delete_value(crate::reg::OUR_KEY, model::setup::PENDING);
        self.step = Step::How;
        if self.before.is_none() {
            self.before = Some(model::setup::Before::now(&self.store));
        }
        self.themes_opened();
        self.background_opened();
        self.pages[self.page].items = model::setup::setup_items();
        if crate::updates::installed::list().is_none() {
            crate::updates::installed::look();
        }
    }

    /// A button of the bar below.
    pub(super) fn step_to(&mut self, n: usize) {
        if n == STEP_UNDO {
            if self.arm.take() != Some((usize::MAX, STEP_UNDO)) {
                self.arm = Some((usize::MAX, STEP_UNDO));
                self.set_status("Click again to put everything back as it was before".into(), false);
                // SAFETY: timer owned by this window.
                unsafe {
                    let _ = SetTimer(Some(self.h), T_ARM, 4000, None);
                }
                return;
            }
            let Some(b) = self.before.take() else { return };
            let ok = b.bring_back(&self.store);
            self.before = Some(b);
            self.themes_opened();
            self.background_opened();
            self.changed(if ok { "Everything is as it was" } else { "Not everything could be put back" });
            self.rebuild_keep_scroll();
            return;
        }
        let all = Step::all(self.apps_only());
        let at = all.iter().position(|s| *s == self.step).unwrap_or(0);
        let next = match n {
            STEP_BACK if at > 0 => at - 1,
            STEP_BACK => return,
            STEP_NEXT if at + 1 < all.len() => at + 1,
            _ => {
                // Done or skipped; what was chosen stays.
                self.before = None;
                let home = self.pages.iter().position(|p| p.id == "home").unwrap_or(0);
                return self.set_page(home);
            }
        };
        self.step = all[next];
        self.shown = None;
        self.rebuild();
        if self.kb_focus {
            self.focus = self.entries.len().checked_sub(1); // Enter goes on
        }
        self.hot = None;
        self.page_t0 = Some(std::time::Instant::now());
        self.kick_anim();
    }

    pub(super) fn draw_steps(&self, x0: f32, x1: f32, h: f32) {
        let p = self.pal;
        let top = h - STEPS_H;
        self.fill(rf(self.rail_w(), top, x1 + 32.0, h), 0.0, p.bg);
        self.line(x0, top, x1, top, p.line, 1.0);
        let all = Step::all(self.apps_only());
        let at = all.iter().position(|s| *s == self.step).unwrap_or(0);
        let (t, b) = (top + 16.0, top + 52.0);
        let focused = self.kb_focus && self.focus.and_then(|f| self.entries.get(f)) == Some(&Entry::Steps);
        let button = |hit: usize, label: &str, x: f32, from_right: bool, main: bool| {
            let w = (self.text_w(label, &self.fonts.pill) + 40.0).max(92.0);
            let r = if from_right { rf(x - w, t, x, b) } else { rf(x, t, x + w, b) };
            let k = self.heat(Hit::Step(hit));
            if main {
                self.glow(r, 9.0, 1.0);
                self.fill(r, 9.0, D2D1_COLOR_F { a: 0.12 * k, ..p.on_accent });
                self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 8.5, alpha(p.on_accent, 0.22), 1.0);
            } else {
                self.fill(r, 9.0, mix(p.btn, p.btn_hot, k));
                self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 8.5, mix(p.line, alpha(p.accent, 0.45), k), 1.0);
            }
            if main && focused {
                self.stroke(rf(r.left - 3.0, r.top - 3.0, r.right + 3.0, r.bottom + 3.0), 11.0, p.accent, 2.0);
            }
            self.text(label, &self.fonts.pill, r, if main { p.on_accent } else { p.text });
            self.push_hit(Hit::Step(hit), r);
            r
        };
        let last = at + 1 == all.len();
        let next = button(STEP_NEXT, if last { "Done" } else { "Next" }, x1, true, true);
        let mut left = next.left - 10.0;
        if !last {
            left = button(STEP_SKIP, "Skip", left, true, false).left - 10.0;
        }
        let mut x = x0;
        if at > 0 {
            x = button(STEP_BACK, "Back", x, false, false).right + 18.0;
        }
        for n in 0..all.len() {
            let k = self.ease((CHOICE, usize::MAX, n), f32::from(n == at), 14.0);
            let r = rf(x, (t + b) * 0.5 - 4.0, x + 8.0 + 14.0 * k, (t + b) * 0.5 + 4.0);
            self.fill(r, 4.0, mix(p.track, p.accent, k));
            x = r.right + 7.0;
        }
        let undo = "Undo everything";
        let w = self.text_w(undo, &self.fonts.small) + 24.0;
        if x + 10.0 + w < left {
            let r = rf(x + 10.0, t + 4.0, x + 10.0 + w, b - 4.0);
            self.fill(r, 8.0, alpha(p.btn_hot, self.heat(Hit::Step(STEP_UNDO))));
            self.text(undo, &self.fonts.small, rf(r.left + 12.0, (t + b) * 0.5 - 9.0, r.right, (t + b) * 0.5 + 9.0), p.sub);
            self.push_hit(Hit::Step(STEP_UNDO), r);
        }
    }
}
