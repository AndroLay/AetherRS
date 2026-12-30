//! What a click does. The functions change the state and say what has to be done; `effects.rs` does it once the state is
//! free again.

use super::state::*;

#[derive(PartialEq, Debug)]
pub enum Effect {
    /// Fetch the calendars.
    Sync,
    /// Do not disturb on or off.
    Dnd,
    Focus(Focus),
    ClearAll,
    Dismiss(u64),
    DismissGroup(String),
    Copy(u64),
    /// Open the program behind a notification. When it is gone, the panel is only drawn again.
    Source(u64),
    /// Open the file with the calendars.
    Feeds,
    Join(String),
    /// The form for an event of this day: the row in the list, or a new one.
    Edit((i32, i32, i32), Option<usize>),
}

#[derive(PartialEq, Debug)]
pub enum Focus {
    /// Longer or shorter, in minutes.
    Change(i32),
    Toggle,
    Stop,
}

/// What the panel does after the click.
#[derive(PartialEq, Debug)]
pub enum After {
    Nothing,
    Draw,
    Resize,
}

impl State {
    pub fn show_day(&mut self, y: i32, m: i32, d: i32) {
        self.month = (y, m);
        self.selected = (y, m, d);
    }

    /// The months from the one on screen, forward or back.
    fn step(&mut self, delta: i32) {
        let (y, m) = self.month;
        let months = y * 12 + (m - 1) + delta;
        self.month = (months.div_euclid(12), months.rem_euclid(12) + 1);
    }

    /// The wheel. `line` is how far one notch goes.
    pub fn wheel(&mut self, delta: i32, line: f32) {
        if self.scroll_max > 0.5 {
            self.scroll = (self.scroll - delta as f32 / 120.0 * line).clamp(0.0, self.scroll_max);
        }
    }

    fn fold(&mut self) {
        self.expanded = 0;
        self.scroll = 0.0;
    }

    /// `now` and `double_ms` in milliseconds: when it was clicked, and how fast two clicks are a double click.
    pub fn click(&mut self, id: i32, now: u64, double_ms: u64) -> (Option<Effect>, After) {
        use After::*;
        let row = |first: i32, n: i32| (first..first + n).contains(&id).then(|| (id - first) as usize);
        let card = |s: &Self, first: i32| row(first, CARDS_MAX).map(|i| s.shown_ids.get(i).copied().unwrap_or(0));
        match id {
            ID_PREV => self.step(-1),
            ID_NEXT => self.step(1),
            ID_SYNC => return (Some(Effect::Sync), Draw),
            ID_DND => return (Some(Effect::Dnd), Draw),
            ID_FOC_DN => return (Some(Effect::Focus(Focus::Change(-5))), Draw),
            ID_FOC_UP => return (Some(Effect::Focus(Focus::Change(5))), Draw),
            ID_FOC_GO => return (Some(Effect::Focus(Focus::Toggle)), Draw),
            ID_FOC_STOP => return (Some(Effect::Focus(Focus::Stop)), Draw),
            ID_FEEDS => return (Some(Effect::Feeds), Nothing),
            ID_NEW => return (Some(Effect::Edit(self.selected, None)), Nothing),
            ID_CLEAR => {
                let was = self.unfolded();
                self.open_group.clear();
                self.fold();
                return (Some(Effect::ClearAll), if was { Resize } else { Draw });
            }
            _ => {
                if let Some(i) = row(ID_DAY, 42) {
                    let d = self.grid[i];
                    if d.y > 0 {
                        self.selected = (d.y, d.m, d.d);
                        if !d.in_month {
                            self.month = (d.y, d.m);
                        }
                    }
                } else if let Some(i) = row(ID_EDIT, 3) {
                    return (Some(Effect::Edit(self.selected, Some(i))), Nothing);
                } else if let Some(i) = row(ID_EV, 3) {
                    let url = self.event_urls[i].clone();
                    return ((!url.is_empty()).then_some(Effect::Join(url)), Nothing);
                } else if let Some(i) = row(ID_GROUP, CARDS_MAX) {
                    let Some(key) = self.shown_groups.get(i).cloned() else { return (None, Draw) };
                    if self.open_group.eq_ignore_ascii_case(&key) {
                        self.open_group.clear();
                    } else {
                        self.open_group = key;
                    }
                    self.fold();
                    return (None, Resize);
                } else if let Some(i) = row(ID_GROUP_X, CARDS_MAX) {
                    let Some(key) = self.shown_groups.get(i).cloned() else { return (None, Draw) };
                    if self.open_group.eq_ignore_ascii_case(&key) {
                        self.open_group.clear();
                    }
                    self.fold();
                    return (Some(Effect::DismissGroup(key)), Resize);
                } else if let Some(n) = card(self, ID_CARD_ROW) {
                    return self.click_card(n, now, double_ms);
                } else if let Some(n) = card(self, ID_CARD_SRC).or(card(self, ID_CARD_OPEN)) {
                    return (Some(Effect::Source(n)), Nothing);
                } else if let Some(n) = card(self, ID_CARD_COPY) {
                    return ((n != 0).then_some(Effect::Copy(n)), Draw);
                } else if let Some(n) = card(self, ID_CARD_X) {
                    let was = n != 0 && self.expanded == n;
                    if was {
                        self.expanded = 0;
                    }
                    return ((n != 0).then_some(Effect::Dismiss(n)), if was { Resize } else { Draw });
                } else {
                    return (None, Nothing);
                }
            }
        }
        (None, Draw)
    }

    /// One click shows the notification in full or folds it again, two open its program.
    fn click_card(&mut self, n: u64, now: u64, double_ms: u64) -> (Option<Effect>, After) {
        if n == 0 {
            return (None, After::Draw);
        }
        let (before, at) = std::mem::replace(&mut self.last_click, (n, now));
        if before == n && now.saturating_sub(at) <= double_ms {
            self.last_click = (0, 0);
            return (Some(Effect::Source(n)), After::Nothing);
        }
        self.expanded = if self.expanded == n { 0 } else { n };
        (None, After::Resize)
    }

    /// The text of a notification is on the clipboard.
    pub fn copied(&mut self, n: u64, now: u64) {
        self.copied = (n, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown() -> State {
        let mut s = State::new();
        s.show_day(2026, 12, 30);
        s.shown_ids = vec![7, 8];
        s.shown_groups = vec!["Mail".into(), "Chat".into()];
        s
    }

    #[test]
    fn deleting_the_open_group_folds_it() {
        let mut s = shown();
        assert_eq!(s.click(ID_GROUP, 0, 500), (None, After::Resize));
        assert_eq!(s.open_group, "Mail");
        assert_eq!(s.click(ID_GROUP_X, 0, 500), (Some(Effect::DismissGroup("Mail".into())), After::Resize));
        assert!(!s.unfolded());
    }

    #[test]
    fn deleting_another_group_leaves_the_open_one() {
        let mut s = shown();
        s.click(ID_GROUP, 0, 500);
        s.click(ID_GROUP_X + 1, 0, 500);
        assert_eq!(s.open_group, "Mail");
    }

    #[test]
    fn one_click_unfolds_and_two_open_the_program() {
        let mut s = shown();
        assert_eq!(s.click(ID_CARD_ROW, 1000, 500), (None, After::Resize));
        assert_eq!(s.expanded, 7);
        assert_eq!(s.click(ID_CARD_ROW, 1500, 500), (Some(Effect::Source(7)), After::Nothing));
        // A third click starts over.
        assert_eq!(s.click(ID_CARD_ROW, 1600, 500), (None, After::Resize));
        assert_eq!(s.expanded, 0);
        // Too slow, or another notification: no double click.
        assert_eq!(s.click(ID_CARD_ROW + 1, 1700, 500), (None, After::Resize));
        assert_eq!(s.click(ID_CARD_ROW + 1, 2300, 500), (None, After::Resize));
    }

    #[test]
    fn a_click_on_something_that_is_gone_does_nothing() {
        let mut s = shown();
        for id in [ID_CARD_ROW + 5, ID_CARD_X + 5, ID_CARD_COPY + 5, ID_GROUP + 5, ID_GROUP_X + 5] {
            assert_eq!(s.click(id, 0, 500), (None, After::Draw), "{id}");
        }
        assert_eq!(s.click(ID_EV, 0, 500), (None, After::Nothing));
        assert_eq!(s.click(9999, 0, 500), (None, After::Nothing));
    }

    #[test]
    fn months_go_over_the_end_of_the_year() {
        let mut s = shown();
        s.click(ID_NEXT, 0, 500);
        assert_eq!(s.month, (2027, 1));
        s.click(ID_PREV, 0, 500);
        assert_eq!((s.month, s.selected), ((2026, 12), (2026, 12, 30)));
    }

    #[test]
    fn a_day_of_the_next_month_shows_that_month() {
        let mut s = shown();
        s.grid[41] = crate::cal_logic::W12Day { y: 2027, m: 1, d: 3, in_month: false };
        assert_eq!(s.click(ID_DAY + 41, 0, 500), (None, After::Draw));
        assert_eq!((s.month, s.selected), ((2027, 1), (2027, 1, 3)));
    }

    #[test]
    fn the_wheel_stays_inside_the_list() {
        let mut s = shown();
        s.wheel(-120, 48.0);
        assert_eq!(s.scroll, 0.0);
        s.scroll_max = 60.0;
        s.wheel(-240, 48.0);
        assert_eq!(s.scroll, 60.0);
        s.wheel(120, 48.0);
        assert_eq!(s.scroll, 12.0);
    }
}
