//! The advanced page: everything the installer can decide, on four tabs. Nothing scrolls.

use super::*;
use crate::installer::plan::{Setting, OTHER, PROGRAMS, SETTINGS};

pub const TABS: [(&str, &str); 4] = [
    ("Setup", "Where AetherRS goes and how it starts"),
    ("Programs", "Turn off what you don't need"),
    ("Look", "You can change all of this later in Settings"),
    ("Behavior", "You can change all of this later in Settings"),
];
/// The other texts of the page, for the check of the translations.
#[cfg(test)]
pub const TEXTS: [&str; 11] = [
    "Folder", "Change", "Start with Windows", "AetherRS is there as soon as you sign in", "Start menu shortcut", "Find AetherRS in the Windows Start menu",
    "Restore point", "A way back for the whole PC. Windows asks first", "All", "None", "Use defaults",
];

/// Switches of the first tab, after the settings.
pub const START: u8 = 0;
pub const SHORTCUT: u8 = 1;
pub const RESTORE: u8 = 2;
pub const WIN_WIDGETS: u8 = 3;

const PANEL: (f32, f32, f32, f32) = (28.0, 46.0, 1024.0, 588.0);
const NAV: f32 = 44.0;
const NAV_W: f32 = 192.0;
const LEFT: f32 = 264.0;
const WIDE: f32 = 764.0;
const TOP: f32 = 124.0;
const FOOT: f32 = 578.0;
const ACCENT: u32 = 0x7B55F5;

fn megabytes(b: u64) -> String {
    let mb = b as f64 / 1_048_576.0;
    if mb >= 1024.0 { format!("{:.0} GB", mb / 1024.0) } else { format!("{:.0} MB", mb.max(1.0)) }
}

impl View {
    pub(super) fn advanced(&self, st: &State, tab: u8, a: f32) {
        let (x, y, w, h) = PANEL;
        let panel = rect(x, y, w, h);
        self.round(panel, 16.0, 0x0E0C1B, 0.88 * a);
        self.edge(panel, 16.0, WHITE, 0.12 * a, 1.0);

        // Back, and the name of the page.
        let back = rect(NAV - 4.0, 58.5, 34.0, 34.0);
        if st.hover == Some(Hit::Back) {
            self.round(back, 8.0, WHITE, 0.10 * a);
        }
        let (cx, cy) = (back.left + 17.0, back.top + 17.0);
        self.lines(&[(cx + 3.0, cy - 6.0), (cx - 3.0, cy), (cx + 3.0, cy + 6.0)], 1.8, WHITE, a);
        self.offer(st, back, Hit::Back, 8.0);
        if let Some((l, _, h)) = self.layout(&tr(st.title()), Style::Head, NAV_W - 40.0, true) {
            self.put(&l, back.right + 4.0, cy - h * 0.5, WHITE, a);
        }
        for (i, (name, _)) in TABS.iter().enumerate() {
            let hit = Hit::Tab(i as u8);
            let r = rect(NAV, TOP - 6.0 + 44.0 * i as f32, NAV_W, 40.0);
            let on = i as u8 == tab;
            if on || st.hover == Some(hit) {
                self.round(r, 9.0, WHITE, if on { 0.12 } else { 0.06 } * a);
            }
            if on {
                self.round(rect(r.left, r.top + 11.0, 3.0, 18.0), 1.5, 0x9B7BFF, a);
            }
            self.offer(st, r, hit, 9.0);
            if let Some((l, _, h)) = self.layout(&tr(name), Style::Row, NAV_W - 28.0, true) {
                self.put(&l, r.left + 15.0, r.top + (40.0 - h) * 0.5, if on { WHITE } else { SOFT }, a);
            }
        }
        self.lines(&[(LEFT - 14.0, 64.0), (LEFT - 14.0, y + h - 18.0)], 1.0, WHITE, 0.10 * a);

        let (name, about) = TABS[tab as usize % TABS.len()];
        if let Some((l, ..)) = self.layout(&tr(name), Style::Head, 380.0, true) {
            self.put(&l, LEFT, 62.0, WHITE, a);
        }
        if let Some((l, ..)) = self.layout(&tr(about), Style::Small, 420.0, true) {
            self.put(&l, LEFT, 89.0, SOFT, 0.9 * a);
        }
        match tab {
            0 => self.setup(st, a),
            1 => self.programs(st, a),
            _ => {
                self.settings(st, tab, TOP, a);
            }
        }
        self.foot(st, a);
    }

    fn setup(&self, st: &State, a: f32) {
        let mut y = TOP;
        let change = 104.0;
        self.words_of(&tr("Folder"), None, y, WIDE - 20.0, a);
        let (line, color) = match st.folder_note {
            Some(note) => (tr(note).to_string(), 0xFF9AA8),
            None => (st.folder.clone(), SOFT),
        };
        if let Some((l, ..)) = self.layout(&line, Style::Small, WIDE - change - 24.0, true) {
            self.put(&l, LEFT, y + 26.0, color, 0.95 * a);
        }
        // An installation stays where it is.
        if !st.again {
            self.chip(st, rect(LEFT + WIDE - change, y + 9.0, change, 32.0), &tr("Change"), Hit::Folder, false, a);
        }
        y += 58.0;
        y = self.settings(st, 0, y, a);
        for (i, name, about) in [
            (START, "Start with Windows", "AetherRS is there as soon as you sign in"),
            (SHORTCUT, "Start menu shortcut", "Find AetherRS in the Windows Start menu"),
            (RESTORE, "Restore point", "A way back for the whole PC. Windows asks first"),
            (WIN_WIDGETS, "Turn off the widgets of Windows", "AetherRS has its own widgets. Applies to all accounts on this PC"),
        ] {
            self.switch_row(st, y, name, about, Hit::Extra(i), st.knobs[State::EXTRAS + i as usize], a);
            y += 52.0;
        }
    }

    fn programs(&self, st: &State, a: f32) {
        // All or none, beside the headline.
        let mut right = LEFT + WIDE;
        for (label, hit) in [("None", Hit::Programs(false)), ("All", Hit::Programs(true))] {
            let Some((_, w, _)) = self.layout(&tr(label), Style::Row, 120.0, true) else { continue };
            right -= w + 26.0;
            self.chip(st, rect(right, 66.0, w + 26.0, 30.0), &tr(label), hit, false, a);
            right -= 8.0;
        }
        // Group A: Independent Applications (can run without Windows Explorer, O2).
        let indep: Vec<(usize, &crate::installer::plan::Program)> =
            PROGRAMS.iter().enumerate().filter(|(_, p)| !p.explorer_dep).collect();
        let shell_dep: Vec<(usize, &crate::installer::plan::Program)> =
            PROGRAMS.iter().enumerate().filter(|(_, p)| p.explorer_dep).collect();

        if let Some((l, ..)) = self.layout(&tr("Independent Applications \u{2014} run with AetherRS without requiring Windows Explorer"), Style::Small, WIDE, true) {
            self.put(&l, LEFT, TOP - 10.0, 0xA9C8FF, 0.95 * a);
        }
        const ROW: f32 = 32.0;
        const COLUMN: f32 = 374.0;
        let half = indep.len().div_ceil(2);
        let grid_top = TOP + 10.0;
        for (slot, &(i, p)) in indep.iter().enumerate() {
            let x = LEFT + if slot < half { 0.0 } else { COLUMN + 16.0 };
            let y = grid_top + ROW * (slot % half) as f32;
            let hit = Hit::Program(i as u8);
            let r = rect(x - 8.0, y, COLUMN + 8.0, ROW - 1.5);
            if st.hover == Some(hit) {
                self.round(r, 8.0, WHITE, 0.07 * a);
            }
            self.offer(st, r, hit, 8.0);
            let k = st.knobs[State::PARTS + i];
            if let Some((l, ..)) = self.layout(&tr(p.name), Style::Row, COLUMN - 56.0, true) {
                self.put(&l, x, y + 0.5, WHITE, (0.62 + 0.38 * k) * a);
            }
            if let Some((l, ..)) = self.layout(&tr(p.about), Style::Small, COLUMN - 56.0, true) {
                self.put(&l, x, y + 16.5, SOFT, (0.55 + 0.35 * k) * a);
            }
            self.switch(x + COLUMN - 40.0, y + (ROW - 23.5) * 0.5, k, a);
        }

        // Group B: Applications Requiring Windows Explorer / Shell Components (Side-by-Side coexistence, O2).
        let sec_y = grid_top + ROW * half as f32 + 12.0;
        self.lines(&[(LEFT, sec_y - 4.0), (LEFT + WIDE, sec_y - 4.0)], 1.0, WHITE, 0.10 * a);
        if let Some((l, ..)) = self.layout(&tr("Applications Requiring Windows Explorer or Shell Components"), Style::Small, WIDE, true) {
            self.put(&l, LEFT, sec_y + 2.0, 0xFFD28E, 0.95 * a);
        }
        let mut cy = sec_y + 20.0;
        for (i, p) in shell_dep {
            let hit = Hit::Program(i as u8);
            let r = rect(LEFT - 8.0, cy, WIDE + 8.0, 36.0);
            if st.hover == Some(hit) {
                self.round(r, 8.0, WHITE, 0.07 * a);
            }
            self.offer(st, r, hit, 8.0);
            let k = st.knobs[State::PARTS + i];
            if let Some((l, ..)) = self.layout(&tr(p.name), Style::Row, WIDE - 60.0, true) {
                self.put(&l, LEFT, cy + 1.0, WHITE, (0.62 + 0.38 * k) * a);
            }
            if let Some((l, ..)) = self.layout(&tr(p.about), Style::Small, WIDE - 60.0, true) {
                self.put(&l, LEFT, cy + 17.5, SOFT, (0.55 + 0.35 * k) * a);
            }
            self.switch(LEFT + WIDE - 40.0, cy + 6.0, k, a);
            cy += 38.0;
        }
        let note = tr("Some Windows apps depend on Windows Explorer or shell components. When opened, AetherRS and Windows Explorer operate side by side \u{2014} this is expected compatibility behavior, not an installation failure.");
        if let Some((l, ..)) = self.layout(&note, Style::Small, WIDE, false) {
            self.put(&l, LEFT, cy + 2.0, SOFT, 0.85 * a);
        }
    }

    /// The settings of a tab from `y` down; returns where they end.
    fn settings(&self, st: &State, tab: u8, mut y: f32, a: f32) -> f32 {
        let n = SETTINGS.iter().filter(|s| s.tab == tab).count();
        let row = if n > 5 { 58.0 } else { 58.0_f32.max(60.0 - n as f32) };
        for (i, s) in SETTINGS.iter().enumerate().filter(|(_, s)| s.tab == tab) {
            if s.is_switch() {
                self.switch_row(st, y, s.name, s.about, Hit::Setting(i as u8), st.knobs[State::SETTINGS + i], a);
            } else {
                self.choice_row(st, y, i, s, a);
            }
            y += row;
        }
        y
    }

    /// Name and explanation at the left of a row, the explanation on up to two lines.
    fn words_of(&self, name: &str, about: Option<&str>, y: f32, wide: f32, a: f32) {
        if let Some((l, ..)) = self.layout(name, Style::Row, wide, true) {
            self.put(&l, LEFT, y + 6.0, WHITE, a);
        }
        let Some(about) = about else { return };
        if let Some((l, _, h)) = self.layout(about, Style::Small, wide, false) {
            if h > 36.0 {
                // Longer in another language: smaller instead of a third line.
                for size in [11.5, 10.5, 9.5] {
                    let whole = DWRITE_TEXT_RANGE { startPosition: 0, length: u32::MAX };
                    let mut m = DWRITE_TEXT_METRICS::default();
                    unsafe {
                        let _ = l.SetFontSize(size, whole);
                        let _ = l.GetMetrics(&mut m);
                    }
                    if m.lineCount <= 2 {
                        break;
                    }
                }
            }
            self.put(&l, LEFT, y + 25.0, SOFT, 0.9 * a);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn switch_row(&self, st: &State, y: f32, name: &str, about: &str, hit: Hit, knob: f32, a: f32) {
        let r = rect(LEFT - 8.0, y, WIDE + 8.0, 56.0);
        if st.hover == Some(hit) {
            self.round(r, 8.0, WHITE, 0.07 * a);
        }
        self.offer(st, r, hit, 8.0);
        self.words_of(&tr(name), Some(&tr(about)), y, WIDE - 80.0, a);
        self.switch(LEFT + WIDE - 40.0, y + 17.0, knob, a);
    }

    fn choice_row(&self, st: &State, y: f32, i: usize, s: &Setting, a: f32) {
        const GAP: f32 = 4.0;
        const ROOM: f32 = 384.0;
        let n = s.opts.len() as f32;
        let mut wide: Vec<f32> = s.opts.iter().map(|o| self.layout(&tr(o.1), Style::Row, 400.0, true).map_or(60.0, |l| l.1) + 24.0).collect();
        let sum: f32 = wide.iter().sum::<f32>() + GAP * (n - 1.0);
        if sum > ROOM {
            // Too long in this language: all of them shrink by the same part, and so does their text.
            let k = (ROOM - GAP * (n - 1.0)) / (sum - GAP * (n - 1.0));
            wide.iter_mut().for_each(|w| *w *= k);
        }
        let mut x = LEFT + WIDE - (wide.iter().sum::<f32>() + GAP * (n - 1.0));
        self.words_of(&tr(s.name), Some(&tr(s.about)), y, x - LEFT - 18.0, a);
        for (k, o) in s.opts.iter().enumerate() {
            let on = st.plan.picks[i] == k as u8 && st.plan.picks[i] != OTHER;
            self.chip(st, rect(x, y + 11.0, wide[k], 32.0), &tr(o.1), Hit::Option(i as u8, k as u8), on, a);
            x += wide[k] + GAP;
        }
    }

    /// A small button; filled when it is the chosen one.
    fn chip(&self, st: &State, r: D2D_RECT_F, label: &str, hit: Hit, on: bool, a: f32) {
        let hover = st.hover == Some(hit);
        if on {
            self.round(r, 8.0, ACCENT, a);
        } else {
            self.round(r, 8.0, WHITE, if hover { 0.17 } else { 0.08 } * a);
        }
        self.offer(st, r, hit, 8.0);
        let room = r.right - r.left - 14.0;
        if let Some((l, w, h)) = self.layout(label, Style::Row, room, true) {
            let (x, y) = ((r.left + r.right - w) * 0.5, (r.top + r.bottom - h) * 0.5 - 0.5);
            self.put(&l, x, y, WHITE, if on || hover { 1.0 } else { 0.82 } * a);
        }
    }

    /// What it needs, back to the defaults, and the big button.
    fn foot(&self, st: &State, a: f32) {
        self.lines(&[(LEFT, FOOT - 9.0), (LEFT + WIDE, FOOT - 9.0)], 1.0, WHITE, 0.10 * a);
        let need: u64 = st.sizes.iter().filter(|(name, _)| st.plan.mods.includes(name)).map(|s| s.1).sum();
        let mut line = String::new();
        if need > 0 {
            line = tr(&format!("Needed: {}", megabytes(need))).into();
        }
        if let Some(free) = st.free {
            line += if line.is_empty() { "" } else { "  \u{B7}  " };
            line += &tr(&format!("Free: {}", megabytes(free)));
        }
        let short = st.free.is_some_and(|f| f < need + (64 << 20));
        if let Some((l, _, h)) = self.layout(&line, Style::Small, WIDE - 224.0, true) {
            self.put(&l, LEFT, FOOT + 20.0 - h * 0.5, if short { 0xFF9AA8 } else { SOFT }, 0.95 * a);
        }
        if let Some((l, w, h)) = self.layout(&tr("Use defaults"), Style::Small, NAV_W - 20.0, true) {
            let on = st.hover == Some(Hit::Defaults);
            self.offer(st, rect(NAV + 8.0, FOOT + 6.0, w + 14.0, 28.0), Hit::Defaults, 6.0);
            self.put(&l, NAV + 15.0, FOOT + 20.0 - h * 0.5, if on { WHITE } else { SOFT }, a);
        }
        self.big(st, rect(LEFT + WIDE - 208.0, FOOT, 208.0, 40.0), if st.again { "Update" } else { "Install" }, Look::Fill, a);
    }
}
