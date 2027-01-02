//! The guide of a page: what can be done here, at the bottom and with F1.

use super::*;

impl App {
    /// Back, how far it is, and the way on: always in sight.
    pub(super) fn draw_bottom_guide(&self, x0: f32, x1: f32, h: f32) {
        let p = self.pal;
        let gh = 128.0;
        let top = h - gh;
        let bg = alpha(p.menu, 0.98);
        self.fill(rf(self.rail_w(), top, x1 + 32.0, h), 0.0, bg);
        self.line(self.rail_w(), top, x1 + 32.0, top, p.line, 1.0);

        let steps = self.guide_steps();
        let total = steps.len().max(1);
        let idx = self.guide_step.min(total - 1);
        let (_, ref st_title, ref st_desc) = steps[idx];

        let card_r = rf(x0, top + 10.0, x1, h - 10.0);
        self.fill(card_r, 12.0, p.card);
        self.stroke(rf(card_r.left + 0.5, card_r.top + 0.5, card_r.right - 0.5, card_r.bottom - 0.5), 11.5, alpha(p.accent, 0.48), 1.2);

        // Header row: Guide badge + step title + step counter + Prev / Next / Close
        let hy0 = card_r.top + 8.0;
        let hy1 = hy0 + 26.0;
        let badge_r = rf(card_r.left + 12.0, hy0 + 2.0, card_r.left + 74.0, hy1 - 2.0);
        self.glow(badge_r, 11.0, 1.0);
        self.text("GUIDE", &self.fonts.pill, badge_r, p.on_accent);

        // Right action buttons: Close | Next | Prev | counter
        let close_r = rf(card_r.right - 74.0, hy0, card_r.right - 10.0, hy1);
        let ck = self.heat(Hit::GuideClose);
        self.fill(close_r, 7.0, mix(p.btn, p.btn_hot, ck));
        self.stroke(rf(close_r.left + 0.5, close_r.top + 0.5, close_r.right - 0.5, close_r.bottom - 0.5), 6.5, mix(p.line, alpha(p.accent, 0.45), ck), 1.0);
        self.text("Close", &self.fonts.center, close_r, p.text);
        self.push_hit(Hit::GuideClose, close_r);

        let next_r = rf(close_r.left - 68.0, hy0, close_r.left - 6.0, hy1);
        let nk = self.heat(Hit::GuideNext);
        self.fill(next_r, 7.0, mix(p.btn, p.btn_hot, nk));
        self.stroke(rf(next_r.left + 0.5, next_r.top + 0.5, next_r.right - 0.5, next_r.bottom - 0.5), 6.5, mix(p.line, alpha(p.accent, 0.45), nk), 1.0);
        self.text("Next \u{203A}", &self.fonts.center, next_r, p.text);
        self.push_hit(Hit::GuideNext, next_r);

        let prev_r = rf(next_r.left - 68.0, hy0, next_r.left - 6.0, hy1);
        let pk = self.heat(Hit::GuidePrev);
        self.fill(prev_r, 7.0, mix(p.btn, p.btn_hot, pk));
        self.stroke(rf(prev_r.left + 0.5, prev_r.top + 0.5, prev_r.right - 0.5, prev_r.bottom - 0.5), 6.5, mix(p.line, alpha(p.accent, 0.45), pk), 1.0);
        self.text("\u{2039} Prev", &self.fonts.center, prev_r, p.text);
        self.push_hit(Hit::GuidePrev, prev_r);

        let cnt = format!("{} / {}", idx + 1, total);
        let cnt_r = rf(prev_r.left - 54.0, hy0, prev_r.left - 6.0, hy1);
        self.text(&cnt, &self.fonts.center, cnt_r, p.sub);

        let title_r = rf(badge_r.right + 10.0, hy0, cnt_r.left - 8.0, hy1);
        self.text(st_title, &self.fonts.group, title_r, p.text);

        // Body guidance text (2 wrapped lines)
        let bw = (card_r.right - card_r.left - 24.0).max(120.0);
        let (l1, l2) = self.wrap2(st_desc, &self.fonts.body, bw);
        self.text(&l1, &self.fonts.body, rf(card_r.left + 12.0, hy1 + 8.0, card_r.right - 12.0, hy1 + 30.0), p.sub);
        if let Some(l2) = l2 {
            self.text(&l2, &self.fonts.body, rf(card_r.left + 12.0, hy1 + 30.0, card_r.right - 12.0, hy1 + 52.0), p.sub);
        }
    }

    /// F1, or the question mark beside the title: toggle the docked bottom Guide panel.
    pub(super) fn help(&mut self) {
        self.guide_open = !self.guide_open;
        if self.guide_open {
            self.guide_step = 0;
            if let Some(e) = self.guide_target_entry() {
                self.reveal(e);
            }
        }
        self.kick_anim();
    }

    /// Guide steps built from the real controls on the active Settings page so highlights always match live controls.
    pub(super) fn guide_steps(&self) -> Vec<(usize, String, String)> {
        let mut steps = Vec::new();
        for (idx, ent) in self.entries.iter().enumerate() {
            let Entry::Row(p, i) = *ent else { continue };
            let it = self.item(p, i);
            let title = crate::lang::tr(it.title).into_owned();
            let desc = {
                let d = self.row_desc(it);
                let t = d.trim();
                if t.is_empty() {
                    format!("Use this control to configure {title} directly from Settings.")
                } else if t.ends_with('.') || t.ends_with('!') || t.ends_with('?') {
                    t.to_string()
                } else {
                    format!("{t}.")
                }
            };
            let action_hint = match &it.kind {
                Kind::Toggle { .. } | Kind::LiveToggle(_) | Kind::ListMember { .. } => "Toggle the switch on or off to apply immediately.",
                Kind::Slider { min, max, unit, .. } => {
                    steps.push((
                        idx,
                        title,
                        format!("{desc} Use − / +, click the number to type directly ({min}–{max}{unit}), or drag the slider."),
                    ));
                    continue;
                }
                Kind::Choice { .. } | Kind::LiveChoice { .. } => "Choose an option from the selector to switch modes immediately.",
                Kind::HotspotCard => "Scan the QR code on the left, or edit Network name, Password, and Band on the right then click Save changes.",
                Kind::AccountHero => "Displays your active Windows user identity, computer name, and privilege level.",
                _ => "Click this row to open or run the corresponding action.",
            };
            steps.push((idx, title, format!("{desc} {action_hint}")));
            if steps.len() >= 8 {
                break;
            }
        }
        if steps.is_empty() {
            let pg = &self.pages[self.page];
            steps.push((usize::MAX, crate::lang::tr(pg.title).into_owned(), crate::lang::tr(pg.subtitle).into_owned()));
        }
        steps
    }

    pub(super) fn guide_target_entry(&self) -> Option<usize> {
        if !self.guide_open {
            return None;
        }
        let steps = self.guide_steps();
        let idx = self.guide_step.min(steps.len().saturating_sub(1));
        let e = steps[idx].0;
        (e != usize::MAX && e < self.entries.len()).then_some(e)
    }
}
