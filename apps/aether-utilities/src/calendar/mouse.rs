//! The mouse over the window: what is under it, clicks, and the wheel. What is taken and moved is in `drag.rs`.

use aether_ui::{CursorKind, Effect, WindowCtx};

use super::form::Over;
use super::paint::Hit;
use super::{hours, layout, App, Effects, ROLL};

impl App {
    fn under(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h)
    }

    pub(super) fn hours(&self) -> bool {
        self.by_hours() && matches!(self.over, Over::None)
    }

    pub(super) fn moved(&mut self, x: f32, y: f32, ctx: &WindowCtx, fx: &mut Effects) {
        if self.drag_to(x, y, ctx, fx) {
            return;
        }
        self.pointer = (x, y);
        let hours = self.hours() && self.scroll.on_pointer_move(x, y);
        let tasks = matches!(self.over, Over::None) && self.panel.scroll.on_pointer_move(x, y);
        if hours || tasks {
            fx.push(Effect::Animate(true));
            fx.push(Effect::Redraw);
        }
        let hot = self.under(x, y);
        if hot != self.hot {
            self.hot = hot;
            fx.push(Effect::Redraw);
        }
        fx.push(Effect::SetCursor(match hot {
            None | Some(Hit::Outside | Hit::Day(_)) => CursorKind::Arrow,
            Some(Hit::Field(_)) => CursorKind::Beam,
            Some(Hit::End(_)) => CursorKind::ResizeV,
            Some(_) => CursorKind::Hand,
        }));
    }

    pub(super) fn pressed(&mut self, x: f32, y: f32, ctx: &WindowCtx, fx: &mut Effects) {
        if self.keyboard {
            self.keyboard = false;
            fx.push(Effect::Redraw);
        }
        if matches!(self.over, Over::None) && (self.hours() && self.scroll.on_pointer_down(x, y) || self.panel.scroll.on_pointer_down(x, y)) {
            fx.extend([Effect::Capture(true), Effect::Animate(true)]);
            return;
        }
        self.pressed = self.under(x, y);
        if !matches!(self.pressed, Some(Hit::Field(_))) {
            fx.push(Effect::Focus(None));
            if matches!(self.focus, Some(Hit::Field(_))) {
                self.focus = None;
                fx.push(Effect::Redraw);
            }
        }
        if let Some(hit) = self.pressed {
            if !self.take(hit, x, y, ctx, fx) {
                self.act(hit, ctx, fx);
            }
        } else if let Some((day, _)) = self.hour_at(x, y, ctx) {
            self.go(day);
            fx.push(Effect::Redraw);
        }
    }

    fn hour_at(&self, x: f32, y: f32, ctx: &WindowCtx) -> Option<(i64, f32)> {
        if self.hours() { hours::places(self, self.body(ctx)).at(self, x, y) } else { None }
    }

    pub(super) fn double(&mut self, x: f32, y: f32, ctx: &WindowCtx, fx: &mut Effects) {
        if let (Some(Hit::YearDay(day)), Over::Day(open, _)) = (self.pressed, &self.over) {
            // The first of the two clicks has opened the list of that day.
            if day == *open {
                return self.act(Hit::OpenDay(day), ctx, fx);
            }
        }
        match self.under(x, y).filter(|h| self.pressed == Some(*h)) {
            Some(Hit::Day(day)) if matches!(self.over, Over::None) => {
                self.go(day);
                self.new_event(day, self.next_hour(), 60, fx);
            }
            None if self.pressed.is_none() => {
                if let Some((day, minute)) = self.hour_at(x, y, ctx) {
                    // The quarter it was clicked in, not the nearest one.
                    let from = layout::snap(minute - 7.0).min(1425);
                    self.new_event(day, from, 60, fx);
                }
            }
            // The second of two quick clicks on a button.
            Some(hit @ (Hit::Previous | Hit::Next | Hit::MonthBefore | Hit::MonthAfter | Hit::Remind(_) | Hit::AllDay)) => self.act(hit, ctx, fx),
            _ => {}
        }
        fx.push(Effect::Redraw);
    }

    pub(super) fn wheel(&mut self, x: f32, y: f32, delta: f32, ctrl: bool, fx: &mut Effects) {
        if matches!(self.over, Over::None) && self.panel.scroll.viewport.contains(x, y) {
            if self.panel.scroll.wheel_y(-delta * ROLL) {
                fx.push(Effect::Animate(true));
            }
            return;
        }
        if !self.hours() {
            // One turn, one month or one year. A touchpad sends many small parts of a turn.
            if matches!(self.over, Over::None) {
                self.turned = if self.turned * delta < 0.0 { delta } else { self.turned + delta };
                if self.turned.abs() >= 1.0 {
                    self.step(if self.turned < 0.0 { 1 } else { -1 });
                    self.turned = 0.0;
                    fx.push(Effect::Redraw);
                }
            }
            return;
        }
        if ctrl {
            let old = self.hour;
            self.hour = (old + delta * 8.0).clamp(hours::SMALLEST_HOUR, hours::LARGEST_HOUR);
            // What is under the mouse stays there.
            let above = y - self.scroll.viewport.y;
            let to = (self.scroll.offset_y + above) * self.hour / old - above;
            self.scroll.set_bounds(self.scroll.viewport, hours::high(self));
            self.scroll.jump_y(to);
            fx.push(Effect::Redraw);
        } else if self.scroll.wheel_y(-delta * ROLL) {
            fx.push(Effect::Animate(true));
        }
    }
}
