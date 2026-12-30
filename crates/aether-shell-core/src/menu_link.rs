//! What the shell, or a File Explorer window, and the menu helper (`aetherfiles.exe --menu-host`) say to each other. The menu entries of other
//! programs are loaded and run in the helper; the shell only gets text and pictures and draws the menu itself. A faulty
//! entry can end the helper, never the desktop (docs/decisions/0002).
//!
//! One line of JSON for each question and answer, over the helper's standard input and output. An answer carries the
//! number of its question, so one that comes too late is recognized.

use aether_core::base64;
use aether_json::Json;

/// Ids of the entries: `FIRST..=LAST`.
pub const FIRST: u32 = 1;
pub const LAST: u32 = 0x7FFF;

pub const GRAYED: u32 = 1;
pub const CHECKED: u32 = 2;
pub const DEFAULT: u32 = 4;
pub const LINE: u32 = 8;

pub const SHIFT: u32 = 1;
pub const CTRL: u32 = 2;

/// What a menu or a command is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// Items of the desktop, as Windows' own ids relative to it.
    Items(Vec<Vec<u8>>),
    /// Items of any folder, as Windows' complete ids.
    Things(Vec<Vec<u8>>),
    /// The empty space in a folder, as Windows' complete id of it.
    Inside(Vec<u8>),
    /// One item by its full name.
    Name(String),
    /// The Desktop folder itself, for pasting.
    Desktop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The menu, without what is in its submenus. `flags` are Windows' `CMF_*`.
    Menu { what: What, flags: u32 },
    /// What is in a submenu of the last menu.
    Sub(u32),
    /// Run an entry of the last menu. `keys` are `SHIFT` and `CTRL`.
    Run { id: u32, x: i32, y: i32, keys: u32 },
    /// The last menu is closed; its entries are not needed any more. There is no answer.
    Close,
    /// Run a command by its name without a menu. Empty = what a double click does.
    Verb { what: What, verb: String, keys: u32 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    /// Rows from the top, 4 bytes each, colours already multiplied by their opacity.
    pub bgra: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub id: u32,
    pub text: String,
    /// The command's own name, such as "properties". Empty for many programs.
    pub verb: String,
    pub flags: u32,
    /// Not 0: a submenu; ask for it with `Ask::Sub`.
    pub sub: u32,
    pub pic: Option<Picture>,
}

impl Entry {
    pub fn is_line(&self) -> bool {
        self.flags & LINE != 0
    }
}

/// The largest side of a picture. More would only be a mistake or an attack.
const PIC_MAX: u32 = 64;
/// Longer menus are cut.
pub const ENTRIES_MAX: usize = 400;

fn obj(v: Vec<(&str, Json)>) -> Json {
    Json::Obj(v.into_iter().map(|(k, j)| (k.to_string(), j)).collect())
}

fn num(n: impl Into<f64>) -> Json {
    Json::Num(n.into())
}

fn small(j: &Json, key: &str) -> u32 {
    j.get_u64(key).and_then(|n| u32::try_from(n).ok()).unwrap_or(0)
}

fn ids(v: &[Vec<u8>]) -> Json {
    Json::Arr(v.iter().map(|b| Json::Str(base64::encode(b))).collect())
}

impl What {
    fn json(&self) -> Json {
        match self {
            What::Items(v) => obj(vec![("items", ids(v))]),
            What::Things(v) => obj(vec![("things", ids(v))]),
            What::Inside(b) => obj(vec![("inside", Json::Str(base64::encode(b)))]),
            What::Name(n) => obj(vec![("name", Json::Str(n.clone()))]),
            What::Desktop => obj(vec![]),
        }
    }

    fn read(j: &Json) -> Option<Self> {
        for (key, make) in [("items", What::Items as fn(_) -> _), ("things", What::Things)] {
            if let Some(v) = j.get(key).and_then(Json::as_array) {
                let ids: Option<Vec<Vec<u8>>> = v.iter().map(|b| base64::decode(b.as_str()?).ok()).collect();
                return ids.filter(|v| !v.is_empty()).map(make);
            }
        }
        if let Some(b) = j.get_str("inside") {
            return base64::decode(b).ok().map(What::Inside);
        }
        Some(j.get_str("name").map_or(What::Desktop, |n| What::Name(n.to_string())))
    }
}

pub fn ask_line(n: u64, ask: &Ask) -> String {
    let mut v = vec![("n", num(n as f64))];
    match ask {
        Ask::Menu { what, flags } => v.extend([("do", Json::Str("menu".into())), ("what", what.json()), ("flags", num(*flags))]),
        Ask::Close => v.push(("do", Json::Str("close".into()))),
        Ask::Sub(k) => v.extend([("do", Json::Str("sub".into())), ("sub", num(*k))]),
        Ask::Run { id, x, y, keys } => {
            v.extend([("do", Json::Str("run".into())), ("id", num(*id)), ("x", num(*x)), ("y", num(*y)), ("keys", num(*keys))])
        }
        Ask::Verb { what, verb, keys } => {
            v.extend([("do", Json::Str("verb".into())), ("what", what.json()), ("verb", Json::Str(verb.clone())), ("keys", num(*keys))])
        }
    }
    obj(v).to_string_compact()
}

pub fn read_ask(line: &str) -> Option<(u64, Ask)> {
    let j = Json::parse(line).ok()?;
    let at = |k: &str| j.get(k).and_then(Json::as_i64).and_then(|v| i32::try_from(v).ok()).unwrap_or(0);
    let ask = match j.get_str("do")? {
        "menu" => Ask::Menu { what: What::read(j.get("what")?)?, flags: small(&j, "flags") },
        "close" => Ask::Close,
        "sub" => Ask::Sub(small(&j, "sub")),
        "run" => Ask::Run { id: small(&j, "id"), x: at("x"), y: at("y"), keys: small(&j, "keys") },
        "verb" => Ask::Verb { what: What::read(j.get("what")?)?, verb: j.get_str("verb")?.to_string(), keys: small(&j, "keys") },
        _ => return None,
    };
    Some((j.get_u64("n")?, ask))
}

/// `None` = there is no such menu, or it could not be made.
pub fn answer_line(n: u64, entries: Option<&[Entry]>) -> String {
    let one = |e: &Entry| {
        let mut v = vec![("id", num(e.id)), ("flags", num(e.flags))];
        if !e.text.is_empty() {
            v.push(("text", Json::Str(e.text.clone())));
        }
        if !e.verb.is_empty() {
            v.push(("verb", Json::Str(e.verb.clone())));
        }
        if e.sub != 0 {
            v.push(("sub", num(e.sub)));
        }
        if let Some(p) = &e.pic {
            v.extend([("w", num(p.w)), ("h", num(p.h)), ("pic", Json::Str(base64::encode(&p.bgra)))]);
        }
        obj(v)
    };
    let mut v = vec![("n", num(n as f64))];
    if let Some(list) = entries {
        v.push(("menu", Json::Arr(list.iter().map(one).collect())));
    }
    obj(v).to_string_compact()
}

pub fn read_answer(line: &str) -> Option<(u64, Option<Vec<Entry>>)> {
    let j = Json::parse(line).ok()?;
    let one = |e: &Json| {
        let (w, h) = (small(e, "w"), small(e, "h"));
        let pic = e
            .get_str("pic")
            .filter(|_| (1..=PIC_MAX).contains(&w) && (1..=PIC_MAX).contains(&h))
            .and_then(|p| base64::decode(p).ok())
            .filter(|b| b.len() == (w * h * 4) as usize)
            .map(|bgra| Picture { w, h, bgra });
        let text = |k: &str| e.get_str(k).unwrap_or("").to_string();
        Entry { id: small(e, "id"), text: text("text"), verb: text("verb"), flags: small(e, "flags"), sub: small(e, "sub"), pic }
    };
    let list = j.get("menu").and_then(Json::as_array).map(|v| v.iter().take(ENTRIES_MAX).map(one).collect());
    Some((j.get_u64("n")?, list))
}

/// Removes lines at the ends and next to each other, which are left when entries go.
pub fn tidy_lines(v: &mut Vec<Entry>) {
    let mut line_before = true;
    v.retain(|e| {
        let drop = e.is_line() && line_before;
        line_before = e.is_line();
        !drop
    });
    if v.last().is_some_and(Entry::is_line) {
        v.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_and_answers_come_back_the_same() {
        let asks = [
            Ask::Menu { what: What::Items(vec![vec![4, 0, 1, 2, 0, 0], vec![0, 0]]), flags: 0x110 },
            Ask::Menu { what: What::Name("C:\\Größe \"x\".txt".into()), flags: 0 },
            Ask::Menu { what: What::Things(vec![vec![4, 0, 1, 2, 0, 0]]), flags: 0 },
            Ask::Menu { what: What::Inside(vec![0, 0]), flags: 0 },
            Ask::Sub(3),
            Ask::Close,
            Ask::Run { id: 77, x: -1920, y: 5, keys: SHIFT | CTRL },
            Ask::Verb { what: What::Desktop, verb: "paste".into(), keys: 0 },
        ];
        for (n, a) in asks.iter().enumerate() {
            let line = ask_line(n as u64, a);
            assert!(!line.contains('\n'));
            assert_eq!(read_ask(&line), Some((n as u64, a.clone())));
        }
        let menu = vec![
            Entry { id: 1, text: "Open &with\tCtrl+O".into(), verb: "openas".into(), flags: DEFAULT, sub: 2, pic: None },
            Entry { flags: LINE, ..Default::default() },
            Entry { id: 9, text: "開く".into(), pic: Some(Picture { w: 1, h: 2, bgra: vec![1, 2, 3, 4, 5, 6, 7, 8] }), ..Default::default() },
        ];
        assert_eq!(read_answer(&answer_line(8, Some(&menu))), Some((8, Some(menu))));
        assert_eq!(read_answer(&answer_line(9, None)), Some((9, None)));
    }

    #[test]
    fn a_wrong_picture_or_line_does_no_harm() {
        let e = Entry { id: 1, pic: Some(Picture { w: 5000, h: 5000, bgra: vec![0; 4] }), ..Default::default() };
        assert_eq!(read_answer(&answer_line(1, Some(&[e]))).unwrap().1.unwrap()[0].pic, None);
        assert_eq!(read_answer("{\"n\":"), None);
        assert_eq!(read_ask("{\"n\":1,\"do\":\"menu\",\"what\":{\"items\":[]}}"), None);
    }

    #[test]
    fn lines_are_tidied() {
        let l = Entry { flags: LINE, ..Default::default() };
        let e = |id| Entry { id, ..Default::default() };
        let mut v = vec![l.clone(), e(1), l.clone(), l.clone(), e(2), l];
        tidy_lines(&mut v);
        assert_eq!(v.iter().map(|e| e.id).collect::<Vec<_>>(), [1, 0, 2]);
    }
}
