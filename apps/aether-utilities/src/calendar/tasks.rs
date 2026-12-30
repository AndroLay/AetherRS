//! The panel on the right: the tasks of today, those not sorted yet, those for later, and what comes tomorrow. And the
//! small window of one task.

use aether_core::lang::tr;
use aether_shell_core::agenda::{new_id, say_changed, Agenda, List, Task};
use aether_ui::widgets::draw_toggle;
use aether_ui::{ButtonKind, Color, Effect, FontSpec, IconId, Rect, ScrollArea, ScrollMode, Size, TextAlign, WindowCtx};

use super::form::{buttons, frame, head, middle, Over, Typing, LENGTHS};
use super::paint::{Hit, Painter, SMALL_MIDDLE};
use super::{side, top, when, App, Effects, Undo};

pub const WIDE: f32 = 292.0;
/// In a smaller window the panel comes only when it is asked for.
const ROOM: f32 = 1100.0;
/// The calendar keeps so much. The panel on the left goes first.
const CALENDAR: f32 = 560.0;

/// Text fields, after those of `form`.
pub const ADD: u16 = 7;
pub const TASK: u16 = 8;
pub const TAGS: u16 = 9;

const ROW: f32 = 50.0;
const SOON: f32 = 38.0;

pub struct Panel {
    /// None: when there is room for it.
    pub open: Option<bool>,
    pub list: List,
    /// What is typed in "Add a task".
    pub adding: String,
    pub scroll: ScrollArea,
}

impl Panel {
    pub fn new() -> Self {
        let open = aether_core::ini::IniStore::new().get("calendar", "tasks").map(|v| v.trim() != "0");
        Self { open, list: List::Today, adding: String::new(), scroll: ScrollArea::new(ScrollMode::OverlayAutoHide) }
    }
}

/// The small window of a task.
pub struct TaskForm {
    pub draft: Task,
    pub first: Task,
    /// As they are typed.
    pub tags: String,
    pub error: Option<&'static str>,
}

impl TaskForm {
    fn new(task: Task) -> Self {
        Self { tags: task.tags.join(" "), first: task.clone(), draft: task, error: None }
    }

    pub fn typed(&mut self, id: u16, text: String) {
        self.error = None;
        match id {
            TASK => self.draft.title = text,
            TAGS => {
                self.draft.tags = tags(&text);
                self.tags = text;
            }
            _ => {}
        }
    }
}

/// `dev, #home dev` is "dev" and "home".
fn tags(text: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for t in text.split([' ', ',', ';', '#', '\n']).map(str::trim).filter(|t| !t.is_empty()) {
        if !all.iter().any(|a| a == t) {
            all.push(t.to_string());
        }
    }
    all
}

/// Those of one list, by their place in `all`: open ones first, and important ones before the others.
fn order(all: &[Task], list: List) -> Vec<usize> {
    let mut of: Vec<usize> = (0..all.len()).filter(|i| all[*i].list == list).collect();
    of.sort_by_key(|i| (all[*i].done, !all[*i].high));
    of
}

/// How many percent of today's tasks are done. None: there are none.
pub fn progress(all: &[Task]) -> Option<usize> {
    let today = all.iter().filter(|t| t.list == List::Today);
    let (n, done) = today.fold((0, 0), |(n, done), t| (n + 1, done + usize::from(t.done)));
    (n > 0).then(|| done * 100 / n)
}

/// Puts tasks back as they were, or where they were.
fn put_back(all: &mut Vec<Task>, old: Vec<(usize, Task)>) {
    for (i, t) in old {
        match all.iter_mut().find(|o| o.id == t.id) {
            Some(o) => *o = t,
            None => all.insert(i.min(all.len()), t),
        }
    }
}

// ---- where things are

impl App {
    pub(super) fn tasks_open(&self, size: Size) -> bool {
        self.panel.open.unwrap_or(size.w >= ROOM)
    }

    /// How wide the panel on the left and the one on the right are.
    pub(super) fn sides(&self, size: Size) -> (f32, f32) {
        let right = if self.tasks_open(size) { WIDE } else { 0.0 };
        let left = size.w >= top::NARROW && size.w - right - side::WIDE >= CALENDAR;
        (if left { side::WIDE } else { 0.0 }, right)
    }
}

/// The parts of the panel.
struct Places {
    all: Rect,
    lists: Rect,
    add: Rect,
    tasks: Rect,
    soon: Rect,
}

fn places(app: &App, size: Size) -> Places {
    let all = Rect::new(size.w - WIDE, top::HIGH, WIDE, size.h - top::HIGH);
    let (x, wide) = (all.x + 14.0, all.w - 28.0);
    let soon = if all.h < 420.0 || app.soon.is_empty() { 0.0 } else { 38.0 + SOON * app.soon.len() as f32 };
    let from = all.y + 134.0;
    Places {
        all,
        lists: Rect::new(x, all.y + 48.0, wide, 32.0),
        add: Rect::new(x, all.y + 90.0, wide, 34.0),
        tasks: Rect::new(x, from, wide, (all.bottom() - soon - from - 6.0).max(0.0)),
        soon: Rect::new(x, all.bottom() - soon, wide, soon),
    }
}

/// Where the tasks stand, for the scroll bar.
pub fn seen(app: &App, size: Size) -> (Rect, f32) {
    if app.tasks_open(size) {
        (places(app, size).tasks, ROW * order(&app.data.tasks, app.panel.list).len() as f32)
    } else {
        (Rect::default(), 0.0)
    }
}

// ---- drawing

pub fn draw(p: &mut Painter, app: &App, size: Size) {
    if !app.tasks_open(size) {
        return;
    }
    let th = p.th;
    let at = places(app, size);
    let r = at.all;
    p.dc.fill_rect(r, th.sidebar_bg);
    p.dc.draw_line(r.x, r.y, r.x, r.bottom(), th.sidebar_border, 1.0);
    let of = order(&app.data.tasks, app.panel.list);
    let mut right = r.right() - 14.0;
    if of.iter().any(|i| app.data.tasks[*i].done) {
        let label = "Clear finished";
        let wide = p.dc.measure_text_width(&tr(label), FontSpec::small()) + 18.0;
        right -= wide;
        let place = Rect::new(right, r.y + 12.0, wide, 26.0);
        let hot = p.hit(place, Hit::ClearDone);
        if hot {
            p.dc.fill_rounded(place, th.radius_control, th.pill_hover);
        }
        p.text(&tr(label), place, SMALL_MIDDLE, if hot { th.text_primary } else { th.text_muted });
    }
    p.text(&tr("Tasks"), Rect::new(at.lists.x + 2.0, r.y + 10.0, right - at.lists.x - 8.0, 30.0), FontSpec::heading(), th.text_primary);

    lists(p, at.lists, app.panel.list, |list| app.data.tasks.iter().filter(|t| t.list == list && !t.done).count());
    frame(p, app, add_line(app, at.add));

    if of.is_empty() {
        let text = if app.panel.list == List::Backlog { "What can wait goes here" } else { "Nothing to do here" };
        let middle = Rect::new(at.tasks.x, at.tasks.y + 14.0, at.tasks.w, 44.0);
        p.text(&tr(text), middle, FontSpec::small().aligned(TextAlign::Center), th.text_muted);
    }
    let dc = p.dc;
    p.clip = Some(at.tasks);
    dc.clipped(at.tasks, || {
        for (n, i) in of.iter().enumerate() {
            let r = Rect::new(at.tasks.x, at.tasks.y + ROW * n as f32 - app.panel.scroll.offset_y, at.tasks.w, ROW - 6.0);
            if r.bottom() > at.tasks.y && r.y < at.tasks.bottom() {
                task(p, *i, &app.data.tasks[*i], r);
            }
        }
    });
    p.clip = None;
    app.panel.scroll.draw(p.dc, th, None);
    if at.soon.h > 0.0 {
        soon(p, app, &at);
    }
}

/// Today, Inbox, Backlog, and how many are in each.
fn lists(p: &mut Painter, r: Rect, now: List, count: impl Fn(List) -> usize) {
    p.dc.fill_rounded(r, p.th.radius_control, p.th.pill_bg);
    let one = (r.w - 6.0) / List::ALL.len() as f32;
    for (i, list) in List::ALL.into_iter().enumerate() {
        let n = count(list);
        let name = tr(list.name());
        let label = if n > 0 { format!("{name}  {n}") } else { name.into_owned() };
        p.choice(Rect::new(r.x + 3.0 + one * i as f32, r.y + 3.0, one, r.h - 6.0), &label, list == now, Hit::List(list));
    }
}

fn task(p: &mut Painter, i: usize, t: &Task, r: Rect) {
    let th = p.th;
    let hot = p.hit(r, Hit::Task(i));
    let tick = Rect::new(r.x, r.y, 36.0, r.h);
    let hot_tick = p.hit(tick, Hit::Tick(i));
    p.dc.fill_rounded(r, 8.0, if hot { th.card_hover } else { th.card_bg });
    p.dc.stroke_rounded(r, 8.0, th.card_border, 1.0);
    let (cx, cy) = (tick.center_x(), tick.center_y());
    if t.done {
        p.dc.fill_circle(cx, cy, 9.0, th.accent);
        p.dc.draw_icon(IconId::Check, Rect::new(cx - 5.0, cy - 5.0, 10.0, 10.0), th.accent_ink);
    } else {
        p.dc.stroke_circle(cx, cy, 8.5, if hot_tick { th.accent } else { th.text_muted }, 1.5);
    }
    let line = Rect::new(tick.right() + 2.0, r.y + 4.0, r.right() - tick.right() - 10.0, 19.0);
    let ink = if t.done { th.text_muted } else { th.text_primary };
    p.text(&t.title, line, FontSpec::body(), ink);
    if t.done {
        let wide = p.dc.measure_text_width(&t.title, FontSpec::body()).min(line.w);
        p.dc.draw_line(line.x, line.center_y() + 1.0, line.x + wide, line.center_y() + 1.0, ink, 1.0);
    }
    // Under it: how long, whether it is important, and its tags, as many as there is room for.
    let mut x = line.x;
    let mut badge = |text: &str, back: Color, ink: Color| {
        let wide = p.dc.measure_text_width(text, FontSpec::caption()) + 12.0;
        if x + wide <= line.right() {
            let r = Rect::new(x, line.bottom() + 1.0, wide, 16.0);
            p.dc.fill_rounded(r, 5.0, back);
            p.dc.draw_text(text, r, FontSpec::caption().aligned(TextAlign::Center), ink);
        }
        x += wide + 4.0;
    };
    badge(&when::long(t.minutes.into()), th.pill_bg, th.text_secondary);
    if t.high {
        badge(&tr("High"), th.danger.with_alpha(0.18), th.danger);
    }
    for tag in &t.tags {
        badge(&format!("#{tag}"), th.accent_soft.with_alpha(0.5), th.text_secondary);
    }
}

fn soon(p: &mut Painter, app: &App, at: &Places) {
    let th = p.th;
    let r = at.soon;
    p.dc.draw_line(at.all.x, r.y, at.all.right(), r.y, th.sidebar_border, 1.0);
    p.text(&tr("Tomorrow"), Rect::new(r.x + 2.0, r.y + 6.0, r.w, 22.0), FontSpec::small(), th.text_muted);
    for (i, t) in app.soon.iter().enumerate() {
        let line = Rect::new(r.x, r.y + 30.0 + SOON * i as f32, r.w, SOON - 4.0);
        let hot = p.hit(line, Hit::Soon(i));
        if hot {
            p.dc.fill_rounded(line, 6.0, th.pill_bg);
        }
        p.dc.fill_rounded(Rect::new(line.x + 2.0, line.y + 4.0, 3.0, line.h - 8.0), 1.5, p.colors(app.data.color(t.of), true).1);
        // One that began before tomorrow has no beginning there.
        let hour = if t.all_day || t.first_day() <= app.today { tr("All day").into_owned() } else { when::time(t.start) };
        let wide = p.dc.measure_text_width(&hour, FontSpec::small()) + 10.0;
        p.text(&app.title(t.of), Rect::new(line.x + 12.0, line.y, line.w - wide - 18.0, line.h), FontSpec::body(), th.text_primary);
        p.text(&hour, Rect::new(line.right() - wide, line.y, wide - 4.0, line.h), FontSpec::small().aligned(TextAlign::Right), th.text_secondary);
    }
}

// ---- the small window of a task

/// Window, title, lists, lengths, tags, important, buttons.
fn form_places(size: Size) -> [Rect; 7] {
    let w = middle(size, 440.0, 314.0);
    let (x, wide) = (w.x + 22.0, w.w - 44.0);
    let line = |i: usize| w.y + 56.0 + 46.0 * i as f32;
    [
        w,
        Rect::new(x, line(0), wide, 36.0),
        Rect::new(x, line(1), wide, 34.0),
        Rect::new(x, line(2), wide, 30.0),
        Rect::new(x, line(3), wide * 0.55, 36.0),
        Rect::new(x + wide * 0.55 + 14.0, line(3), wide * 0.45 - 14.0, 36.0),
        Rect::new(x, w.bottom() - 52.0, wide, 34.0),
    ]
}

fn add_line(app: &App, r: Rect) -> Typing<'_> {
    (ADD, r, &app.panel.adding, "Add a task, like: Call Sam 15m #home !high", false)
}

/// The fields that can be typed in now.
pub fn typing(app: &App, size: Size) -> Vec<Typing<'_>> {
    match &app.over {
        Over::Task(f) => {
            let [_, title, _, _, tags, ..] = form_places(size);
            vec![(TASK, title, &f.draft.title, "Title", false), (TAGS, tags, &f.tags, "Tags", false)]
        }
        Over::None if app.tasks_open(size) => vec![add_line(app, places(app, size).add)],
        _ => Vec::new(),
    }
}

pub fn form(p: &mut Painter, app: &App, f: &TaskForm, size: Size, all: Rect) {
    let th = p.th;
    let [window, title, list, length, tags, high, end] = form_places(size);
    p.cover(true);
    p.window(window, all, true);
    head(p, window, &tr("Edit task"));
    frame(p, app, (TASK, title, &f.draft.title, "Title", false));
    lists(p, list, f.draft.list, |_| 0);
    let one = length.w / LENGTHS.len() as f32;
    for (i, m) in LENGTHS.into_iter().enumerate() {
        let r = Rect::new(length.x + one * i as f32 + 2.0, length.y, one - 4.0, length.h);
        p.choice(r, &when::long(m), m == i64::from(f.draft.minutes), Hit::Length(i));
    }
    frame(p, app, (TAGS, tags, &f.tags, "Tags", false));
    let hot = p.hit(high, Hit::High);
    draw_toggle(p.dc, th, Rect::new(high.x, high.y, 40.0, high.h), f.draft.high, hot);
    p.text(&tr("Important"), Rect::new(high.x + 50.0, high.y, high.w - 50.0, high.h), FontSpec::body(), th.text_primary);
    if let Some(why) = f.error {
        p.text(&tr(why), Rect::new(end.x, end.y - 24.0, end.w, 20.0), FontSpec::small(), th.danger);
    }
    let wide = (p.dc.measure_text_width(&tr("Delete"), FontSpec::body_semi()) + 32.0).max(80.0);
    p.button(Rect::new(end.x, end.y, wide, end.h), "Delete", None, ButtonKind::Secondary, Hit::Delete);
    buttons(p, end, &[("Cancel", ButtonKind::Secondary, Hit::Close), ("Save", ButtonKind::Primary, Hit::Save)]);
}

// ---- using

impl App {
    pub(super) fn read_tasks(&mut self) {
        let new = Agenda::here().tasks();
        let same = new.len() == self.data.tasks.len() && new.iter().zip(&self.data.tasks).all(|(a, b)| a.id == b.id);
        self.data.tasks = new;
        if !same {
            // The numbers mean other tasks now, until the next picture.
            self.hits.iter_mut().filter(|(_, h)| matches!(h, Hit::Task(_) | Hit::Tick(_))).for_each(|(r, _)| *r = Rect::default());
            if matches!(self.focus, Some(Hit::Task(_) | Hit::Tick(_))) {
                self.focus = None;
            }
        }
    }

    /// `said`: empty when what happened can be seen anyway. False: it could not be written.
    fn change_tasks(&mut self, undo: Option<Undo>, said: &str, f: impl FnOnce(&mut Vec<Task>)) -> bool {
        match Agenda::here().change_tasks(f) {
            Ok(()) => {
                if !said.is_empty() {
                    self.undo = undo;
                    self.say(said);
                }
                self.read_tasks();
                say_changed();
                true
            }
            Err(e) => {
                aether_core::log::log(&format!("calendar: the tasks could not be saved: {e}"));
                self.undo = None;
                self.say("The task could not be saved");
                false
            }
        }
    }

    pub(super) fn undo_tasks(&mut self, old: Vec<(usize, Task)>) {
        self.change_tasks(None, "Undone", |all| put_back(all, old));
    }

    /// The panel comes, and the keyboard goes to "Add a task".
    pub(super) fn begin_task(&mut self, fx: &mut Effects) {
        self.panel.open = Some(true);
        self.focus = Some(Hit::Field(ADD));
        fx.push(Effect::Focus(Some(ADD)));
    }

    pub(super) fn add_task(&mut self, fx: &mut Effects) {
        let Some(mut task) = Task::typed(&self.panel.adding) else { return };
        (task.id, task.list) = (new_id(), self.panel.list);
        if self.change_tasks(None, "", |all| all.insert(0, task)) {
            self.panel.adding.clear();
            self.panel.scroll.jump_y(0.0);
            self.focus = Some(Hit::Field(ADD));
            fx.push(Effect::FillField(ADD));
        }
    }

    pub(super) fn tick_task(&mut self, i: usize) {
        let Some(id) = self.data.tasks.get(i).map(|t| t.id.clone()) else { return };
        self.change_tasks(None, "", |all| all.iter_mut().filter(|t| t.id == id).for_each(|t| t.done = !t.done));
    }

    fn open_task(&mut self, i: usize, fx: &mut Effects) {
        let Some(t) = self.data.tasks.get(i) else { return };
        self.over = Over::Task(Box::new(TaskForm::new(t.clone())));
        self.focus = Some(Hit::Field(TASK));
        fx.push(Effect::Focus(Some(TASK)));
    }

    pub(super) fn save_task(&mut self, fx: &mut Effects) {
        let Over::Task(f) = &mut self.over else { return };
        f.draft.title = f.draft.title.trim().to_string();
        if f.draft.title.is_empty() {
            f.error = Some("The task needs a title");
            return;
        }
        let (new, old) = (f.draft.clone(), f.first.clone());
        if new == old {
            return self.close(fx);
        }
        let i = self.data.tasks.iter().position(|t| t.id == old.id).unwrap_or(0);
        let done = self.change_tasks(Some(Undo::Tasks(vec![(i, old)])), "Saved", |all| {
            // It may have been ticked on the desktop meanwhile.
            let done = all.iter().find(|t| t.id == new.id).map_or(new.done, |t| t.done);
            put_back(all, vec![(i, Task { done, ..new })]);
        });
        if done {
            self.close(fx);
        }
    }

    pub(super) fn delete_task(&mut self, id: &str, fx: &mut Effects) {
        let Some(i) = self.data.tasks.iter().position(|t| t.id == id) else { return self.close(fx) };
        let old = self.data.tasks[i].clone();
        if self.change_tasks(Some(Undo::Tasks(vec![(i, old)])), "Task deleted", |all| all.retain(|t| t.id != id)) {
            self.close(fx);
        }
    }

    fn clear_done(&mut self) {
        let list = self.panel.list;
        let gone = |t: &Task| t.done && t.list == list;
        let old: Vec<_> = self.data.tasks.iter().cloned().enumerate().filter(|(_, t)| gone(t)).collect();
        // Only those that were seen: another one may have been ticked on the desktop meanwhile.
        let ids: Vec<String> = old.iter().map(|(_, t)| t.id.clone()).collect();
        self.change_tasks(Some(Undo::Tasks(old)), "Finished tasks cleared", |all| all.retain(|t| !ids.contains(&t.id)));
    }

    /// The next task, up or down, also when it can't be seen yet.
    pub(super) fn walk(&mut self, by: i64) {
        let Some(Hit::Task(now)) = self.focus else { return };
        let of = order(&self.data.tasks, self.panel.list);
        let Some(at) = of.iter().position(|i| *i == now) else { return };
        let to = (at as i64 + by).clamp(0, of.len() as i64 - 1) as usize;
        self.focus = Some(Hit::Task(of[to]));
        self.keyboard = true;
        let (y, s) = (ROW * to as f32, &mut self.panel.scroll);
        if y < s.offset_y {
            s.jump_y(y);
        } else if y + ROW > s.offset_y + s.viewport.h {
            s.jump_y(y + ROW - s.viewport.h);
        }
    }

    /// What belongs to tasks. False: it was for something else.
    pub(super) fn act_on_tasks(&mut self, hit: Hit, ctx: &WindowCtx, fx: &mut Effects) -> bool {
        match (hit, &mut self.over) {
            (Hit::List(list), Over::Task(f)) => f.draft.list = list,
            (Hit::Length(i), Over::Task(f)) => f.draft.minutes = LENGTHS[i] as u16,
            (Hit::High, Over::Task(f)) => f.draft.high = !f.draft.high,
            (Hit::List(list), _) => {
                self.panel.list = list;
                self.panel.scroll.jump_y(0.0);
            }
            (Hit::Tasks, _) => {
                let open = !self.tasks_open(ctx.size);
                self.panel.open = Some(open);
                let _ = aether_core::ini::IniStore::new().set("calendar", "tasks", if open { "1" } else { "0" });
                if matches!(self.focus, Some(Hit::Field(_))) {
                    self.focus = None;
                }
            }
            (Hit::Tick(i), _) => self.tick_task(i),
            (Hit::Task(i), _) => self.open_task(i, fx),
            (Hit::ClearDone, _) => self.clear_done(),
            (Hit::Soon(i), _) => {
                if let Some(t) = self.soon.get(i).copied() {
                    self.open_time(t, fx);
                }
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, list: List, done: bool, high: bool) -> Task {
        Task { id: id.into(), title: id.into(), list, done, high, ..Default::default() }
    }

    #[test]
    fn open_and_important_ones_come_first() {
        let all = [
            task("a", List::Today, true, true),
            task("b", List::Today, false, false),
            task("c", List::Inbox, false, false),
            task("d", List::Today, false, true),
        ];
        assert_eq!(order(&all, List::Today), [3, 1, 0]);
        assert_eq!(progress(&all), Some(33));
        assert_eq!(progress(&all[2..3]), None);
    }

    #[test]
    fn undo_puts_them_where_they_were() {
        let all = vec![task("a", List::Today, true, false), task("b", List::Today, false, false), task("c", List::Today, true, false)];
        let mut now = vec![Task { title: "changed".into(), ..all[1].clone() }];
        put_back(&mut now, vec![(0, all[0].clone()), (2, all[2].clone())]);
        assert_eq!(now.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
        put_back(&mut now, vec![(1, all[1].clone())]);
        assert_eq!(now, all);
    }

    #[test]
    fn tags_as_they_are_typed() {
        assert_eq!(tags("dev, #home dev  "), ["dev", "home"]);
        assert!(tags(" # ,").is_empty());
    }

    #[test]
    fn the_form_fits() {
        for size in [Size::new(1180.0, 760.0), Size::new(720.0, 480.0)] {
            let [w, rest @ ..] = form_places(size);
            assert!(rest.iter().all(|r| r.x >= w.x && r.right() <= w.right() && r.bottom() <= w.bottom()), "{size:?}");
            assert!(rest[4].bottom() + 24.0 <= rest[5].y, "{size:?}");
        }
    }
}
