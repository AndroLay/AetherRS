//! Everything the mouse can do, from the keyboard.

use aether_ui::{Effect, WindowCtx};

use super::form::{self, Open, Over};
use super::paint::{Hit, View};
use super::{tasks, when, App, Effects};

mod vk {
    pub const TAB: u16 = 0x09;
    pub const ENTER: u16 = 0x0D;
    pub const ESCAPE: u16 = 0x1B;
    pub const SPACE: u16 = 0x20;
    pub const PAGE_UP: u16 = 0x21;
    pub const PAGE_DOWN: u16 = 0x22;
    pub const LEFT: u16 = 0x25;
    pub const UP: u16 = 0x26;
    pub const RIGHT: u16 = 0x27;
    pub const DOWN: u16 = 0x28;
    pub const DELETE: u16 = 0x2E;
}

/// -1 or 1, and whether it is up or down.
fn arrow(key: u16) -> Option<(i64, bool)> {
    Some(match key {
        vk::LEFT => (-1, false),
        vk::RIGHT => (1, false),
        vk::UP => (-1, true),
        vk::DOWN => (1, true),
        _ => return None,
    })
}

impl App {
    pub(super) fn key(&mut self, key: u16, shift: bool, ctrl: bool, ctx: &WindowCtx, fx: &mut Effects) {
        fx.push(Effect::Redraw);
        match key {
            vk::TAB => self.tab(shift, fx),
            vk::ESCAPE if self.drag.take().is_some() => fx.push(Effect::Capture(false)),
            vk::ESCAPE => self.escape(fx),
            vk::ENTER if ctrl => self.save(fx),
            vk::ENTER | vk::SPACE => self.enter(key, ctx, fx),
            vk::UP | vk::DOWN if matches!(self.over, Over::Find(_) | Over::Menu | Over::Import(_)) => self.tab(key == vk::UP, fx),
            _ if self.in_form(key) => {}
            _ if !matches!(self.over, Over::None) => {}
            vk::DELETE => self.delete_here(fx),
            vk::UP | vk::DOWN if matches!(self.focus, Some(Hit::Task(_))) => self.walk(if key == vk::UP { -1 } else { 1 }),
            vk::PAGE_UP => self.step(-1),
            vk::PAGE_DOWN => self.step(1),
            _ if ctrl && arrow(key).is_some_and(|(by, down)| self.push(by, down, shift)) => self.keyboard = true,
            _ if ctrl => match key as u8 {
                b'N' => self.act(Hit::NewEvent, ctx, fx),
                b'Z' => self.take_back(),
                b'F' => self.begin_find(fx),
                _ => {}
            },
            _ => {
                if let Some((by, down)) = arrow(key) {
                    if down && self.by_hours() {
                        self.scroll.wheel_y(by as f32 * self.hour);
                        fx.push(Effect::Animate(true));
                    } else {
                        self.go(self.day + if down { by * 7 } else { by });
                    }
                    return;
                }
                match key as u8 {
                    b'T' => self.go(self.today),
                    b'N' => self.act(Hit::NewEvent, ctx, fx),
                    b'A' => self.begin_task(fx),
                    b'D' | b'1' => self.look_at(View::Day),
                    b'W' | b'2' => self.look_at(View::Week),
                    b'M' | b'3' => self.look_at(View::Month),
                    b'Y' | b'4' => self.look_at(View::Year),
                    b'F' => self.begin_find(fx),
                    _ => {}
                }
            }
        }
    }

    /// Arrows in a list or a small month. True: it was for them.
    fn in_form(&mut self, key: u16) -> bool {
        let Some((by, down)) = arrow(key) else { return false };
        if let Over::Task(f) = &mut self.over {
            let on_day = matches!(self.focus, Some(Hit::PickDay));
            return match f.days {
                Some(_) => f.move_day(if down { by * 7 } else { by }),
                None => on_day && !down && f.move_day(by),
            };
        }
        let Over::Form(f) = &mut self.over else { return false };
        match f.open {
            Some(Open::List(what)) => {
                let Over::Form(f) = &self.over else { return false };
                let all = f.choices(what, self).len() as i64;
                let now = if let Some(Hit::Choose(i)) = self.focus { i as i64 } else { 0 };
                self.focus = Some(Hit::Choose((now + by).rem_euclid(all.max(1)) as usize));
                self.keyboard = true;
                true
            }
            Some(Open::Days { last, .. }) => {
                let by = if down { by * 7 } else { by };
                let d = &mut f.draft;
                if last { d.last = (d.last + by).max(d.day) } else { d.move_to(d.day + by) }
                f.open = Some(Open::Days { last, month: when::month_of(if last { d.last } else { d.day }, 0) });
                true
            }
            // On the button itself: a day further.
            None if matches!(self.focus, Some(Hit::PickDay)) && !down => {
                f.draft.move_to(f.draft.day + by);
                true
            }
            None => false,
        }
    }

    /// To the next thing that can be used. Days are left out: the arrows go there. A task is ticked with the space bar.
    fn tab(&mut self, back: bool, fx: &mut Effects) {
        let mut all: Vec<Hit> = Vec::new();
        for (_, h) in &self.hits[self.layer.min(self.hits.len())..] {
            if !matches!(h, Hit::Outside | Hit::SmallDay(_) | Hit::Day(_) | Hit::YearDay(_) | Hit::OfYear(_) | Hit::Pick(_) | Hit::Tick(_) | Hit::Done(_) | Hit::End(_)) && !all.contains(h) {
                all.push(*h);
            }
        }
        if all.is_empty() {
            return;
        }
        let now = self.focus.and_then(|f| all.iter().position(|h| *h == f));
        let next = match (now, back) {
            (None, false) => 0,
            (None, true) => all.len() - 1,
            (Some(i), false) => (i + 1) % all.len(),
            (Some(i), true) => (i + all.len() - 1) % all.len(),
        };
        self.focus = Some(all[next]);
        self.keyboard = true;
        fx.push(Effect::Focus(if let Hit::Field(id) = all[next] { Some(id) } else { None }));
    }

    fn escape(&mut self, fx: &mut Effects) {
        match &mut self.over {
            Over::Form(f) if f.open.is_some() => {
                self.focus = Some(match f.open.take() {
                    Some(Open::List(what)) => Hit::Open(what),
                    Some(Open::Days { last: true, .. }) => Hit::PickLastDay,
                    _ => Hit::PickDay,
                });
            }
            Over::Form(f) if f.which => f.which = false,
            Over::Task(f) if f.days.is_some() => {
                f.days = None;
                self.focus = Some(Hit::PickDay);
            }
            Over::None => {
                (self.focus, self.said, self.undo) = (None, None, None);
                fx.push(Effect::Focus(None));
            }
            _ => self.close(fx),
        }
    }

    fn enter(&mut self, key: u16, ctx: &WindowCtx, fx: &mut Effects) {
        if let Over::Form(f) = &mut self.over {
            if let Some(Open::Days { last, .. }) = f.open {
                // The arrows have chosen the day already, unless one of the two buttons is meant.
                if !matches!(self.focus, Some(Hit::MonthBefore | Hit::MonthAfter)) {
                    f.open = None;
                    self.focus = Some(if last { Hit::PickLastDay } else { Hit::PickDay });
                    return;
                }
            }
        }
        if let Over::Task(f) = &mut self.over {
            if !matches!(self.focus, Some(Hit::MonthBefore | Hit::MonthAfter)) && f.days.take().is_some() {
                self.focus = Some(Hit::PickDay);
                return;
            }
        }
        if let (Some(Hit::Event(i)), vk::SPACE, Over::None) = (self.focus, key, &self.over) {
            if self.tick_time(i) {
                return;
            }
        }
        match self.focus {
            Some(Hit::Field(tasks::ADD)) if key == vk::ENTER => self.add_task(fx),
            Some(Hit::Task(i)) if key == vk::SPACE => self.tick_task(i),
            // Enter in a line of text means that all is typed.
            Some(Hit::Field(id)) if key == vk::ENTER && id != form::NOTES => self.save(fx),
            Some(Hit::Field(_)) => {}
            Some(hit) if self.hits[self.layer.min(self.hits.len())..].iter().any(|(_, h)| *h == hit) => self.act(hit, ctx, fx),
            _ if matches!(self.over, Over::None) => self.act(Hit::OpenDay(self.day), ctx, fx),
            _ => {}
        }
    }

    /// Delete on an event: its form asks when it is a series.
    fn delete_here(&mut self, fx: &mut Effects) {
        if let Some(Hit::Task(i)) = self.focus {
            let Some(id) = self.data.tasks.get(i).map(|t| t.id.clone()) else { return };
            return self.delete_task(&id, fx);
        }
        let Some(Hit::Event(i)) = self.focus else { return };
        let task = self.times.get(i).and_then(|t| self.data.task(t.of)).map(|t| t.id.clone());
        if let Some(id) = task {
            return self.delete_task(&id, fx);
        }
        self.open_event(i, fx);
        if let Over::Form(f) = &mut self.over {
            if f.old.as_ref().is_some_and(|e| e.rule.is_some()) {
                f.which = true;
                self.focus = Some(Hit::Choose(0));
                fx.push(Effect::Focus(None));
            } else {
                self.delete(true, fx);
            }
        }
    }
}
