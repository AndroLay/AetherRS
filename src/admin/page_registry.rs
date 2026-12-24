//! What a program changed in the registry: remember how it is, install or change something, compare. And the texts of
//! values, for reading and for typing.

use super::regdiff::{self, Change, What};
use super::registry::{self as rg, Raw};
use super::ui::{Ask, News, Tool, Ui};
use super::{rgba, Rect};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

const ROWS: u32 = 1000;
const STOP: u32 = 28;
const REMEMBER: u32 = 35;
const COMPARE: u32 = 36;
const GO: u32 = 37;
const FORGET: u32 = 38;
const LIST: u32 = 39;
const EDITOR: u32 = 40;

/// A look at the registry before or after something was installed has ended.
enum Look {
    Remembered(bool),
    Compared(Option<(Vec<Change>, bool)>),
}

#[derive(Default)]
pub struct Page {
    news: Option<News>,
    turn: Arc<AtomicU64>,
    /// The comparison of two moments: what came out, which line is chosen, and the look that is being taken.
    changes: Option<Vec<Change>>,
    change: Option<usize>,
    look: Option<Receiver<Look>>,
    said: String,
}

fn units(b: &[u8]) -> Vec<u16> {
    b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

/// What a value says, for reading.
pub fn readable((k, b): &Raw) -> String {
    match (k, b.len()) {
        (1 | 2, _) => String::from_utf16_lossy(&units(b)).trim_end_matches('\0').to_string(),
        (7, _) => String::from_utf16_lossy(&units(b)).trim_end_matches('\0').replace('\0', "\n"),
        (4, 4) => {
            let n = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            format!("{n} (0x{n:X})")
        }
        (11, 8) => {
            let n = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
            format!("{n} (0x{n:X})")
        }
        _ => b.iter().take(4096).map(|x| format!("{x:02X} ")).collect::<String>().trim_end().to_string(),
    }
}

/// What was typed for a value of this kind; an error says what is expected.
pub fn typed_as(k: u32, s: &str) -> Result<Raw, String> {
    let number = |s: &str| {
        let s = s.trim();
        match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            Some(h) => u64::from_str_radix(h, 16).ok(),
            None => s.parse::<u64>().ok(),
        }
    };
    let text = |s: &str| s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    match k {
        1 | 2 => Ok((k, text(s))),
        4 => number(s).and_then(|n| u32::try_from(n).ok()).map(|n| (4, n.to_le_bytes().to_vec())).ok_or_else(|| "Type a number, for example 1 or 0x1F".into()),
        11 => number(s).map(|n| (11, n.to_le_bytes().to_vec())).ok_or_else(|| "Type a number, for example 1 or 0x1F".into()),
        3 => {
            let h: String = s.chars().filter(|c| !c.is_whitespace() && *c != ',').collect();
            let ok = h.is_ascii() && h.len() % 2 == 0;
            let b: Option<Vec<u8>> = ok.then(|| (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok()).collect()).flatten();
            b.map(|b| (3, b)).ok_or_else(|| "Type bytes as pairs, for example 01 A0 FF".into())
        }
        _ => Err("Values of this kind can't be changed here".into()),
    }
}

/// The Registry Editor in its own window, at this place.
pub fn open_editor(place: &str) {
    if let Ok(exe) = std::env::current_exe() {
        let mut c = std::process::Command::new(exe);
        c.arg("--page=regedit");
        if !place.is_empty() {
            c.arg(format!("--key={place}"));
        }
        let _ = c.spawn();
    }
}

impl Page {
    /// Look at the whole registry beside the window: remember it, or compare it with what was remembered.
    fn look(&mut self, compare: bool) {
        let turn = self.turn.fetch_add(1, Ordering::SeqCst) + 1;
        let (now, news) = (Arc::clone(&self.turn), self.news);
        let (tx, rx) = channel();
        self.look = Some(rx);
        self.said.clear();
        let go = move || {
            let told = std::cell::Cell::new(std::time::Instant::now());
            let goes_on = || {
                if told.get().elapsed().as_millis() > 300 {
                    told.set(std::time::Instant::now());
                    news.into_iter().for_each(News::tell);
                }
                now.load(Ordering::SeqCst) == turn
            };
            let file = regdiff::file();
            let done = if compare {
                Look::Compared(regdiff::compare(&file, &goes_on).ok())
            } else {
                Look::Remembered(regdiff::remember(&regdiff::PLACES, &file, &goes_on).is_ok())
            };
            let _ = tx.send(done);
            news.into_iter().for_each(News::tell);
        };
        // Keys can lie deep in each other.
        if std::thread::Builder::new().stack_size(16 << 20).spawn(go).is_err() {
            self.look = None;
        }
    }

    /// The page at the right for "Before and after".
    fn paint_changes(&self, ui: &mut Ui, p: &mut super::ui::Pen) {
        let before = regdiff::remembered(&regdiff::file());
        if self.look.is_some() {
            ui.title(p, "Before and after");
            ui.long(p, &format!("Reading the registry: {} keys so far", regdiff::KEYS.load(Ordering::Relaxed)), false);
            p.y = ui.buttons(p.r.left, p.r.right, p.y, &[("Stop", STOP, false)]);
            return;
        }
        if let Some(c) = self.change.and_then(|i| self.changes.as_ref()?.get(i)) {
            ui.title(p, c.value.as_deref().map_or_else(|| c.key.rsplit('\\').next().unwrap_or(""), shown_name));
            p.y = ui.buttons(p.r.left, p.r.right, p.y, &[("Go to the key", GO, true)]) + 6.0;
            ui.fact(p, "About", c.about.label(), false);
            ui.fact(p, "Key", &rg::join(c.root.label(), &c.key), true);
            match &c.what {
                What::NewKey(n) => ui.long(p, &format!("A new key with {n} keys in it"), false),
                What::GoneKey(n) => ui.long(p, &format!("This key was removed, with {n} keys in it"), false),
                What::New(v) => ui.fact(p, "New", &v.says(), true),
                What::Gone(v) => ui.fact(p, "Was", &v.says(), true),
                What::Changed(a, b) => {
                    ui.fact(p, "Before", &a.says(), true);
                    ui.fact(p, "After", &b.says(), true);
                }
            }
            p.y += 10.0;
        }
        ui.title(p, "Before and after");
        ui.long(p, "See what a program does to the registry. Remember how it is now, install or change something, then compare. A restart in between does no harm.", false);
        let mut b = vec![(if before.is_some() { "Remember again" } else { "Remember now" }, REMEMBER, before.is_none())];
        if let Some(at) = before {
            ui.fact(p, "Remembered", &crate::cleanup::growth::ago(at), false);
            b.insert(0, ("Compare", COMPARE, true));
            b.push(("Forget", FORGET, false));
        }
        if self.changes.as_ref().is_some_and(|c| !c.is_empty()) {
            b.push(("Save the list", LIST, false));
        }
        p.y = ui.buttons(p.r.left, p.r.right, p.y, &b) + 6.0;
        ui.long(p, "Windows writes here all the time as well, so not every line comes from the program. Nothing is changed by comparing.", false);
    }
}

fn shown_name(n: &str) -> &str {
    if n.is_empty() { "(Default)" } else { n }
}

impl Tool for Page {
    fn open(&mut self, news: News) {
        self.news = Some(news);
    }

    fn paint(&mut self, ui: &mut Ui, r: Rect) {
        let split = r.left + ((r.right - r.left) * 0.5).max(260.0);
        let list = Rect { left: r.left, top: r.top, right: split - 8.0, bottom: r.bottom };
        let value = rgba(86, 140, 226, 1.0);
        ui.c.set_clip(Some(list));
        {
        let l = self.changes.as_deref().unwrap_or_default();
        if l.is_empty() {
            ui.note(list, if self.look.is_some() { "Reading the registry\u{2026}" } else if self.changes.is_some() { "Nothing is different" } else { "Nothing compared yet" });
        }
        for (i, q) in ui.rows(list, l.len(), self.change, ROWS) {
            let c = &l[i];
            let name = c.value.as_deref().map_or_else(|| c.key.rsplit('\\').next().unwrap_or(""), shown_name);
            let dot = match c.what {
                What::NewKey(_) | What::New(_) => rgba(76, 175, 120, 1.0),
                What::GoneKey(_) | What::Gone(_) => rgba(214, 92, 92, 1.0),
                What::Changed(..) => value,
            };
            ui.two(q, dot, name, &rg::join(c.root.label(), &c.key), c.about.label(), true);
        }
        }
        ui.c.set_clip(None);
        let mut p = ui.page(Rect { left: split, ..r });
        p.y = ui.buttons(p.r.left, p.r.right, p.y, &[("Open the Registry Editor", EDITOR, false)]) + 6.0;
        self.paint_changes(ui, &mut p);
        ui.page_end(p);
    }

    fn click(&mut self, id: u32) -> Ask {
        let tr = |s: &str| crate::lang::tr(s).into_owned();
        match id {
            ROWS.. => {
                self.change = Some((id - ROWS) as usize);
                self.said.clear();
            }
            EDITOR => open_editor(""),
            REMEMBER if regdiff::remembered(&regdiff::file()).is_some() => {
                return Ask::Sure(tr("Remember again?"), tr("What was remembered before is replaced."), REMEMBER);
            }
            REMEMBER => self.look(false),
            COMPARE => {
                (self.changes, self.change) = (None, None);
                self.look(true);
            }
            FORGET => {
                self.said = if std::fs::remove_file(regdiff::file()).is_ok() { "Forgotten".into() } else { "The file could not be deleted".into() };
            }
            GO => {
                if let Some(c) = self.change.and_then(|i| self.changes.as_ref()?.get(i)) {
                    let gone = matches!(c.what, What::GoneKey(_));
                    let key = if gone { c.key.rsplit_once('\\').map_or("", |k| k.0) } else { &c.key };
                    open_editor(&rg::place(c.root, key));
                }
            }
            LIST => return Ask::Save("Registry before and after.txt".into(), regdiff::as_text(self.changes.as_deref().unwrap_or_default())),
            STOP => {
                self.turn.fetch_add(1, Ordering::SeqCst);
            }
            _ => {}
        }
        Ask::Nothing
    }

    fn answer(&mut self, id: u32, _: &str) -> Ask {
        if id == REMEMBER {
            self.look(false);
        }
        Ask::Nothing
    }

    fn news(&mut self) {
        match self.look.as_ref().map(Receiver::try_recv) {
            Some(Ok(l)) => {
                self.look = None;
                match l {
                    Look::Remembered(ok) => self.said = if ok { "Remembered. Now install or change something, then compare." } else { "Not remembered: it was stopped or the file could not be written" }.into(),
                    Look::Compared(Some((l, more))) => {
                        self.said = if more { "There are more changes than can be shown".into() } else { String::new() };
                        self.changes = Some(l);
                    }
                    Look::Compared(None) => self.said = "Not compared: it was stopped or the file could not be read".into(),
                }
            }
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => self.look = None,
            _ => {}
        }
    }

    fn status(&self) -> String {
        if !self.said.is_empty() {
            return self.said.clone();
        }
        self.changes.as_ref().map_or(String::new(), |c| format!("{} changes", c.len()))
    }
}
