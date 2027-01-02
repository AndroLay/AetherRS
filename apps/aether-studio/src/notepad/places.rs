//! What can be used in the window, for screen readers and the Tab key. In the text Tab stays a character of the text;
//! F6 goes to the buttons, as in other programs, and any key that is no Tab, Enter or space goes back.

use aether_core::lang::tr;
use aether_core::uia::{id_of, Area, Item, Role};

use crate::notepad::app::App;
use crate::notepad::diffview;
use crate::notepad::gfx::{Hit, R};
use crate::notepad::settings::{self, Ctrl};

fn area(r: R) -> Area {
    [r.l as f32, r.t as f32, r.r as f32, r.b as f32]
}

impl App {
    /// The Tab key belongs to what is in front: the text, a box, or the list with commands.
    pub fn wants_tab(&self) -> bool {
        self.overlay.is_some() || (self.find.open && self.pill_focus) || (self.editing() && !self.settings_open && self.diff.is_none())
    }

    pub fn places(&self) -> Vec<Item> {
        let mut all: Vec<Item> = Vec::new();
        for &(r, hit) in &self.hits {
            // A card in front: what is below it can't be reached now.
            let card = matches!(hit, Hit::SettingsBody | Hit::Diff(diffview::BG) | Hit::Ov(usize::MAX));
            if hit == Hit::SettingsBody {
                all.clear();
            } else if card {
                all.retain(|i| !r.has(((i.at[0] + i.at[2]) / 2.0) as i32, ((i.at[1] + i.at[3]) / 2.0) as i32));
            }
            if !card {
                all.extend(self.place(r, hit));
            }
        }
        all
    }

    fn place(&self, r: R, hit: Hit) -> Option<Item> {
        let new = |role| Item::new(id_of(&hit), role, area(r));
        let button = |name: &str| new(Role::Button).called(name);
        let field = |label: &str, text: &str, focused: bool| {
            let name = format!("{}: {text}", tr(label));
            Item { name, fixed: true, focused, ..new(Role::Edit) }
        };
        Some(match hit {
            // The frame of the window, and what the mouse wheel and the arrow keys do.
            Hit::Caption | Hit::Divider | Hit::Preview | Hit::VScroll | Hit::PScroll => return None,
            Hit::SettingsBody | Hit::Diff(diffview::BG) | Hit::Ov(usize::MAX) => return None,
            Hit::Min => button("Minimize"),
            Hit::Max => button("Maximize"),
            Hit::Close | Hit::SettingsClose => button("Close"),
            Hit::Tab(i) => new(Role::Tab(i == self.active)),
            Hit::TabClose(_) => button("Close tab"),
            Hit::TabScrollLeft => button("Scroll tabs left"),
            Hit::TabScrollRight => button("Scroll tabs right"),
            Hit::NewTab => button("New tab"),
            Hit::Fmt(k) => button(["Bold", "Italic", "Heading", "Code", "Checklist", "Strikethrough", "Bullet list"].get(usize::from(k))?),
            Hit::ViewMode(m) => button(["Edit", "Split", "Preview"].get(usize::from(m))?),
            Hit::Outline => button("Outline"),
            Hit::Status(k) => button(["Zoom", "Encoding", "Line endings", "Syntax mode"].get(usize::from(k))?),
            Hit::Lines => new(Role::Switch(self.cfg.line_numbers)).called("Line numbers"),
            Hit::Settings => button("Settings"),
            Hit::Editor => {
                // The line with the caret: with every arrow key the next line is the name.
                let d = self.doc()?;
                let line = d.buf.lines.get(d.buf.cur.line)?;
                Item { name: line.chars().take(500).collect(), fixed: true, focused: !self.wants_box(), ..new(Role::Edit) }
            }
            Hit::Task(n) => {
                let lines = &self.doc()?.buf.lines;
                let (line, at) = aether_text::md::find_task(lines, n)?;
                let text = lines.get(line)?;
                let on = text.as_bytes().get(at + 1).is_some_and(|b| *b != b' ');
                Item { name: text.get(at + 3..).unwrap_or("").trim().to_string(), fixed: true, ..new(Role::Switch(on)) }
            }
            Hit::Nav(i) => new(Role::Tab(i == self.nav)),
            Hit::Ctl(id) => self.control(id, r)?,
            Hit::Find(k) => match k {
                0 => button("Previous"),
                1 => button("Next"),
                2 => new(Role::Switch(self.find.replace)).called("Replace"),
                3 => button("Close"),
                6 => field("Find", &self.find.query, self.pill_focus && !self.find.focus_repl),
                7 => field("Replace with", &self.find.repl, self.pill_focus && self.find.focus_repl),
                8 => new(Role::Switch(self.find.case)).called("Match case"),
                9 => new(Role::Switch(self.find.word)).called("Whole word"),
                10 => new(Role::Switch(self.find.regex)).called("Regular expression"),
                _ => new(Role::Button),
            },
            Hit::Ov(i) => Item { focused: self.overlay.as_ref().is_some_and(|o| o.sel == i), ..new(Role::Button) },
            Hit::Menu(_) | Hit::Welcome(_) | Hit::Recent(_) | Hit::Diff(_) => new(Role::Button),
        })
    }

    /// Something in front of the text has the keyboard.
    fn wants_box(&self) -> bool {
        self.overlay.is_some() || self.settings_open || self.diff.is_some() || (self.find.open && self.pill_focus)
    }

    /// A control on the Settings card, called after the words of its row.
    fn control(&self, id: u8, r: R) -> Option<Item> {
        let new = |role, name: String| Item { name, fixed: true, ..Item::new(id_of(&Hit::Ctl(id)), role, area(r)) };
        self.settings_items().iter().find_map(|e| {
            let title = tr(e.title);
            Some(match &e.ctrl {
                Ctrl::Drop(i, value) if *i == id => new(Role::Button, format!("{title}: {}", tr(value))),
                Ctrl::Step(less, _, value) if *less == id => new(Role::Button, format!("{title}: {value} \u{2212}")),
                Ctrl::Step(_, more, value) if *more == id => new(Role::Button, format!("{title}: {value} +")),
                Ctrl::Slide(v) if id == settings::CTL_PAD => {
                    new(Role::Slider(f64::from(*v), 0.0, f64::from(settings::PAD_MAX)), title.to_string())
                }
                Ctrl::Toggle(i, on) if *i == id => new(Role::Switch(*on), title.to_string()),
                Ctrl::Button(i, text) if *i == id => new(Role::Button, format!("{title}: {}", tr(text))),
                Ctrl::Swatch(_) if settings::is_accent(id) => new(Role::Button, format!("{title} {}", id - settings::CTL_ACCENT0 + 1)),
                _ => return None,
            })
        })
    }
}
