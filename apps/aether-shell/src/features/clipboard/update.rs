//! What happens to the history and its window, and what has to be done because of it. The functions change the state and
//! give back effects; `effects.rs` carries them out once the state is free again.

use std::rc::Rc;

use super::state::{Clip, Clipboard, Entry, Filter, Found, Hit, Part, HEIGHT, MOST_PICTURES, MOST_PINNED, MOST_QUERY, STEP};

pub enum Effect {
    /// Read the clipboard on a thread and bring the result with this number.
    Read(u32),
    Draw,
    ShowPanel,
    /// Put the clip on the clipboard, give the focus to the window `into`, and paste there.
    Paste { clip: Rc<Clip>, into: isize },
    /// Destroy this window.
    ClosePanel(isize),
}

#[derive(Clone, Copy)]
pub enum Key {
    Escape,
    Enter,
    Up,
    Down,
    Backspace,
    Delete,
}

impl Clipboard {
    pub fn start(&mut self) {
        self.on = true;
        self.round = self.round.wrapping_add(1);
    }

    /// Switched off: nothing that was copied stays in memory.
    pub fn stop(&mut self) -> Vec<Effect> {
        let todo = self.close();
        (self.on, self.reading, self.again) = (false, false, false);
        self.round = self.round.wrapping_add(1);
        self.entries = Vec::new();
        todo
    }

    /// Something was copied. One thread reads at a time; it looks again when more came meanwhile.
    pub fn changed(&mut self) -> Vec<Effect> {
        if !self.on {
            return Vec::new();
        }
        if self.reading {
            self.again = true;
            return Vec::new();
        }
        self.reading = true;
        vec![Effect::Read(self.round)]
    }

    /// The thread of `round` is done. `now` in milliseconds since Windows started.
    pub fn arrived(&mut self, round: u32, found: Option<Found>, now: u64) -> Vec<Effect> {
        if round != self.round || !self.on {
            return Vec::new();
        }
        self.reading = false;
        let mut todo = if std::mem::take(&mut self.again) { self.changed() } else { Vec::new() };
        if let Some(found) = found {
            self.add(found, now);
            todo.extend(self.redraw());
        }
        todo
    }

    fn add(&mut self, found: Found, now: u64) {
        // The same thing copied again moves to the front.
        let old = self.entries.iter().position(|e| e.clip.holds(&found));
        let pinned = old.is_some_and(|k| self.entries.remove(k).pinned);
        self.last_id += 1;
        self.entries.insert(0, Entry { clip: Rc::new(Clip::new(self.last_id, found, now)), pinned });
        self.trim();
    }

    fn redraw(&mut self) -> Vec<Effect> {
        self.refresh();
        if self.panel.open { vec![Effect::Draw] } else { Vec::new() }
    }

    /// Win+V. `before` is the window in front, `room` the height of the screen (96 DPI).
    pub fn toggle(&mut self, before: isize, room: i32) -> Vec<Effect> {
        if self.panel.open {
            return self.close();
        }
        let p = &mut self.panel;
        (p.open, p.before, p.height) = (true, before, HEIGHT.min(room));
        (p.filter, p.selected, p.scroll, p.hot) = (Filter::All, 0, 0, None);
        p.query.clear();
        self.refresh();
        vec![Effect::ShowPanel]
    }

    pub fn close(&mut self) -> Vec<Effect> {
        let p = &mut self.panel;
        if !std::mem::take(&mut p.open) {
            return Vec::new();
        }
        p.shown = Vec::new();
        p.query = String::new();
        vec![Effect::ClosePanel(std::mem::take(&mut p.window))]
    }

    pub fn key(&mut self, key: Key) -> Vec<Effect> {
        let p = &mut self.panel;
        match key {
            Key::Escape if p.query.is_empty() => self.close(),
            Key::Escape => {
                p.query.clear();
                self.redraw()
            }
            Key::Enter => self.pick(self.panel.selected),
            Key::Up => self.select(self.panel.selected.saturating_sub(1)),
            Key::Down => self.select(self.panel.selected + 1),
            Key::Backspace => if p.query.pop().is_some() { self.redraw() } else { Vec::new() },
            Key::Delete => match p.shown.get(p.selected) {
                Some(&id) => self.remove(id),
                None => Vec::new(),
            },
        }
    }

    pub fn typed(&mut self, c: char) -> Vec<Effect> {
        if c.is_control() || self.panel.query.chars().count() >= MOST_QUERY {
            return Vec::new();
        }
        self.panel.query.push(c);
        self.redraw()
    }

    fn select(&mut self, k: usize) -> Vec<Effect> {
        let p = &mut self.panel;
        p.selected = k.min(p.shown.len().saturating_sub(1));
        p.show_selected();
        vec![Effect::Draw]
    }

    /// `turn` is the part of a full step of the wheel, above 0 for upwards.
    pub fn wheel(&mut self, turn: f32) -> Vec<Effect> {
        let p = &mut self.panel;
        let before = p.scroll;
        p.scroll_to(before - (turn * STEP as f32 / 2.0).round() as i32);
        if p.scroll == before { Vec::new() } else { vec![Effect::Draw] }
    }

    pub fn hover(&mut self, y: i32) -> Vec<Effect> {
        let k = self.panel.card_at(y);
        if std::mem::replace(&mut self.panel.hot, k) == k { Vec::new() } else { vec![Effect::Draw] }
    }

    pub fn click(&mut self, x: i32, y: i32) -> Vec<Effect> {
        match self.panel.hit(x, y) {
            None => Vec::new(),
            Some(Hit::Close) => self.close(),
            Some(Hit::Clear) => {
                self.entries.retain(|e| e.pinned);
                self.redraw()
            }
            Some(Hit::Filter(f)) => {
                (self.panel.filter, self.panel.scroll) = (f, 0);
                self.redraw()
            }
            Some(Hit::Card(k, part)) => match (part, self.panel.shown.get(k).copied()) {
                (Part::Remove, Some(id)) => self.remove(id),
                (Part::Pin, Some(id)) => self.pin(id),
                _ => self.pick(k),
            },
        }
    }

    fn remove(&mut self, id: u64) -> Vec<Effect> {
        self.entries.retain(|e| e.clip.id != id);
        self.redraw()
    }

    /// Pins an entry, or lets it go. Nothing happens when too many are pinned already.
    fn pin(&mut self, id: u64) -> Vec<Effect> {
        let pinned = self.entries.iter().filter(|e| e.pinned).count();
        let pictures = self.pinned_pictures();
        let Some(e) = self.entries.iter_mut().find(|e| e.clip.id == id) else { return Vec::new() };
        let room = pinned < MOST_PINNED && (e.clip.picture.is_none() || pictures < MOST_PICTURES);
        if !e.pinned && !room {
            return Vec::new();
        }
        e.pinned = !e.pinned;
        self.trim();
        self.redraw()
    }

    /// The card is chosen: it is pasted and the window goes.
    fn pick(&mut self, k: usize) -> Vec<Effect> {
        let into = self.panel.before;
        let Some(clip) = self.card(k).map(|e| e.clip.clone()) else { return self.close() };
        let mut todo = vec![Effect::Paste { clip, into }];
        todo.extend(self.close());
        todo
    }
}

#[cfg(test)]
mod tests {
    use super::super::state::{Picture, FILTERS, MOST_ENTRIES, MOST_TEXT, TOP, WIDTH};
    use super::*;

    fn copy(c: &mut Clipboard, text: &str) -> Vec<Effect> {
        assert!(matches!(c.changed()[..], [Effect::Read(_)]));
        c.arrived(c.round, Some(Found::Text(text.into())), 0)
    }

    fn started(texts: &[&str]) -> Clipboard {
        let mut c = Clipboard::new();
        c.start();
        for t in texts {
            copy(&mut c, t);
        }
        c
    }

    fn texts(c: &Clipboard) -> Vec<&str> {
        c.entries.iter().map(|e| e.clip.text.as_str()).collect()
    }

    /// A picture of 32 bits per pixel whose header names `w` x `h`, with room for `rows` rows.
    fn dib(w: i32, h: i32, rows: usize) -> Vec<u8> {
        let mut d = vec![0; 40 + w.unsigned_abs() as usize * 4 * rows];
        d[0] = 40;
        d[4..8].copy_from_slice(&w.to_le_bytes());
        d[8..12].copy_from_slice(&h.to_le_bytes());
        (d[12], d[14]) = (1, 32);
        d
    }

    #[test]
    fn copied_again_moves_to_the_front_and_stays_pinned() {
        let mut c = started(&["one", "two"]);
        c.toggle(7, 900);
        let id = c.entries[1].clip.id;
        c.pin(id);
        copy(&mut c, "one");
        assert_eq!(texts(&c), ["one", "two"]);
        assert!(c.entries[0].pinned && !c.entries[1].pinned);
    }

    #[test]
    fn one_thread_reads_at_a_time() {
        let mut c = started(&[]);
        assert_eq!(c.changed().len(), 1);
        assert!(c.changed().is_empty() && c.changed().is_empty());
        // The copies meanwhile are read once more, together.
        assert!(matches!(c.arrived(c.round, None, 0)[..], [Effect::Read(_)]));
        assert!(c.arrived(c.round, None, 0).is_empty());
    }

    #[test]
    fn what_was_read_before_switching_off_is_dropped() {
        let mut c = started(&["old"]);
        c.changed();
        let round = c.round;
        c.stop();
        assert!(c.entries.is_empty() && c.changed().is_empty());
        c.start();
        assert!(c.arrived(round, Some(Found::Text("late".into())), 0).is_empty());
        assert!(c.entries.is_empty());
        assert_eq!(c.changed().len(), 1);
    }

    #[test]
    fn too_much_drops_the_oldest_but_never_a_pinned_one() {
        let mut c = started(&["keep"]);
        let id = c.entries[0].clip.id;
        c.pin(id);
        for k in 0..MOST_ENTRIES + 5 {
            copy(&mut c, &format!("text {k}"));
        }
        assert_eq!(c.entries.len(), MOST_ENTRIES + 1);
        assert!(texts(&c).contains(&"keep"));
        copy(&mut c, &"x".repeat(MOST_TEXT + 1));
        assert_eq!(c.entries.len(), 2);
    }

    #[test]
    fn a_picture_with_a_false_header_is_refused() {
        assert_eq!(Picture::check(dib(10, 10, 10)).map(|p| (p.w, p.h, p.pixels)), Some((10, 10, 40)));
        assert_eq!(Picture::check(dib(10, -10, 10)).map(|p| p.h), Some(10));
        for (w, h, rows) in [(10, 10, 9), (0, 10, 10), (-10, 10, 10), (10, i32::MIN, 1), (100_000, 100_000, 0)] {
            assert_eq!(Picture::check(dib(w, h, rows)), None, "{w} x {h}");
        }
        assert_eq!(Picture::check(vec![0; 20]), None);
        let mut masks = dib(10, 10, 10);
        masks[16] = 3;
        // Three masks need 12 bytes more.
        assert_eq!(Picture::check(masks.clone()), None);
        masks.extend([0; 12]);
        assert_eq!(Picture::check(masks).map(|p| p.pixels), Some(52));
    }

    #[test]
    fn picking_pastes_into_the_window_before_and_closes_once() {
        let mut c = started(&["one"]);
        assert!(matches!(c.toggle(7, 900)[..], [Effect::ShowPanel]));
        c.panel.window = 9;
        let todo = c.key(Key::Enter);
        assert!(matches!(&todo[..], [Effect::Paste { clip, into: 7 }, Effect::ClosePanel(9)] if clip.text == "one"));
        // The window loses the focus while it is being closed.
        assert!(c.close().is_empty());
    }

    #[test]
    fn deleting_and_searching_keep_the_selection_inside() {
        let mut c = started(&["alpha", "beta", "gamma"]);
        c.toggle(0, 900);
        c.key(Key::Down);
        c.key(Key::Down);
        c.key(Key::Down);
        assert_eq!(c.panel.selected, 2);
        c.key(Key::Delete);
        assert_eq!((texts(&c), c.panel.selected), (vec!["gamma", "beta"], 1));
        "GAM".chars().for_each(|ch| drop(c.typed(ch)));
        assert_eq!((c.panel.shown.len(), c.panel.selected), (1, 0));
        c.key(Key::Escape);
        assert!(c.panel.open && c.panel.shown.len() == 2);
        c.key(Key::Escape);
        assert!(!c.panel.open);
    }

    #[test]
    fn something_copied_while_the_window_is_open_is_drawn() {
        let mut c = started(&["one"]);
        c.toggle(0, 900);
        assert!(matches!(copy(&mut c, "two")[..], [Effect::Draw]));
        assert_eq!(c.panel.shown.len(), 2);
    }

    #[test]
    fn clicks_find_the_filters_and_the_buttons_of_a_card() {
        let mut c = started(&["text", "https://example.com"]);
        c.toggle(0, 900);
        let (f, _, l, _) = FILTERS[4];
        c.click(l + 1, 90);
        assert!(c.panel.filter == f && c.panel.shown.len() == 1);
        c.click(WIDTH - 50, TOP + 70);
        assert!(c.entries[0].pinned);
        c.click(WIDTH - 20, TOP + 70);
        assert_eq!(texts(&c), ["text"]);
        assert!(c.click(WIDTH - 20, TOP + 70).is_empty());
    }
}
