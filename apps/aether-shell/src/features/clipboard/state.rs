//! What the clipboard history knows. Only data and arithmetic: nothing here calls Windows, so all of it works without a
//! desktop.

use std::rc::Rc;
use std::sync::Arc;

use aether_index::search::Word;

/// Most entries kept that are not pinned.
pub const MOST_ENTRIES: usize = 30;
pub const MOST_PINNED: usize = 12;
/// Most pictures, pinned ones included.
pub const MOST_PICTURES: usize = 5;
/// The longest text that is kept, in UTF-16 units. A longer one is left out: half a text would be worse than none.
pub const MOST_UNITS: usize = 512 * 1024;
/// All texts that are not pinned together, in bytes.
pub const MOST_TEXT: usize = 2 * 1024 * 1024;
/// The largest picture that is kept as it is, in bytes. A larger one is packed.
pub const MOST_PICTURE_BYTES: usize = 2 * 1024 * 1024;
/// The largest picture that is looked at: two screens of 3840 x 2160 side by side.
pub const MOST_RAW_BYTES: usize = 68 * 1024 * 1024;
/// The largest packed picture.
pub const MOST_PACKED: usize = 4 * 1024 * 1024;
/// All pictures together, in bytes.
pub const MOST_PICTURES_BYTES: usize = 10 * 1024 * 1024;
pub const MOST_QUERY: usize = 48;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Text,
    Link,
    Code,
    Image,
}

/// A picture as it lies on the clipboard (`CF_DIB`): a header, sometimes colours, then the pixels.
#[derive(PartialEq, Eq, Debug)]
pub struct Picture {
    /// Only a small one to look at when `packed` holds the picture.
    pub dib: Vec<u8>,
    /// The size of the picture.
    pub w: i32,
    pub h: i32,
    /// The size of what is in `dib`.
    pub dw: i32,
    pub dh: i32,
    /// Where the pixels begin.
    pub pixels: usize,
    /// The whole picture as PNG (`pack.rs`), when it is too large to keep it as it was.
    pub packed: Option<Arc<[u8]>>,
}

/// What the reader found on the clipboard.
#[derive(PartialEq, Eq, Debug)]
pub enum Found {
    Text(String),
    Picture(Picture),
}

pub struct Clip {
    pub id: u64,
    pub kind: Kind,
    /// Empty for a picture.
    pub text: String,
    /// Characters in `text`, counted once.
    pub chars: usize,
    pub picture: Option<Picture>,
    /// Milliseconds since Windows started.
    pub added: u64,
}

/// `clip` is shared, so that drawing and pasting don't copy it.
#[derive(Clone)]
pub struct Entry {
    pub clip: Rc<Clip>,
    pub pinned: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Pinned,
    Text,
    Images,
    Links,
}

/// The window. All lengths are for a screen of 96 DPI; `view.rs` and `panel.rs` convert.
pub struct Panel {
    pub open: bool,
    pub window: isize,
    /// The window that was in front, which gets what is picked.
    pub before: isize,
    pub height: i32,
    /// How much larger the screen of the window shows things than at 96 DPI.
    pub scale: f32,
    pub filter: Filter,
    pub query: String,
    /// The entries that match, in the order on the screen.
    pub shown: Vec<u64>,
    pub selected: usize,
    pub scroll: i32,
    pub hot: Option<usize>,
}

pub struct Clipboard {
    /// The newest first. Empty while `on` is false.
    pub entries: Vec<Entry>,
    pub last_id: u64,
    pub on: bool,
    /// Counts how often the history was switched on or off. A reader that began before that brings nothing any more.
    pub round: u32,
    /// A thread is reading.
    pub reading: bool,
    /// The clipboard changed again meanwhile.
    pub again: bool,
    pub panel: Panel,
}

pub const WIDTH: i32 = 412;
pub const HEIGHT: i32 = 508;
/// Title, search box and filters.
pub const TOP: i32 = 114;
pub const FOOT: i32 = 28;
pub const CARD: i32 = 82;
/// From one card to the next.
pub const STEP: i32 = CARD + 8;
/// The filters with their left and right edges.
pub const FILTERS: [(Filter, &str, i32, i32); 5] = [
    (Filter::All, "All", 12, 74),
    (Filter::Pinned, "Pinned", 78, 166),
    (Filter::Text, "Text", 170, 236),
    (Filter::Images, "Images", 240, 320),
    (Filter::Links, "Links", 324, 400),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    /// Also the button "Plain": the history keeps only plain text, so every paste is one.
    Body,
    Pin,
    Remove,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Close,
    Clear,
    Filter(Filter),
    Card(usize, Part),
}

impl Kind {
    pub fn of(text: &str) -> Kind {
        let t = text.trim();
        if t.contains('\n') {
            let code = ["{", "fn ", "def ", "const ", "import ", "SELECT "];
            return if code.iter().any(|c| t.contains(c)) { Kind::Code } else { Kind::Text };
        }
        let link = ["http://", "https://", "www."].iter().any(|s| t.starts_with(s));
        if link { Kind::Link } else { Kind::Text }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Text => "Text",
            Kind::Link => "Link",
            Kind::Code => "Code",
            Kind::Image => "Image",
        }
    }
}

impl Filter {
    fn takes(self, e: &Entry) -> bool {
        match self {
            Filter::All => true,
            Filter::Pinned => e.pinned,
            Filter::Text => matches!(e.clip.kind, Kind::Text | Kind::Code),
            Filter::Images => e.clip.kind == Kind::Image,
            Filter::Links => e.clip.kind == Kind::Link,
        }
    }
}

impl Picture {
    /// Checks a picture from another program. GDI believes the header and reads as many pixels as it names, so a header
    /// that names more than there is would end the shell. Compressed kinds are left out.
    pub fn check(dib: Vec<u8>) -> Option<Picture> {
        let long = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
        let head = long(0)?;
        let (w, h) = (long(4)? as i32, long(8)? as i32);
        let bits = long(12)? >> 16;
        let (compression, used) = (long(16)?, long(32)?);
        if !(40..=1024).contains(&head) || w <= 0 || h == 0 || h == i32::MIN || used > 256 {
            return None;
        }
        let colours = match (bits, compression) {
            (1 | 4 | 8, 0) if used > 1 << bits => return None,
            (1 | 4 | 8, 0) => if used == 0 { 1 << bits } else { used },
            (16 | 24 | 32, 0) => used,
            // Three masks follow the short header; the longer ones contain them.
            (16 | 32, 3) => used + if head == 40 { 3 } else { 0 },
            _ => return None,
        };
        let pixels = head as usize + colours as usize * 4;
        let row = (w as u64 * bits as u64).div_ceil(32) * 4;
        let end = row.checked_mul(h.unsigned_abs() as u64)?.checked_add(pixels as u64)?;
        (end <= dib.len() as u64).then_some(Picture { w, h: h.abs(), dw: w, dh: h.abs(), pixels, dib, packed: None })
    }

    /// What it needs in memory.
    pub fn bytes(&self) -> usize {
        self.dib.len() + self.packed.as_ref().map_or(0, |p| p.len())
    }
}

impl Clip {
    pub fn new(id: u64, found: Found, added: u64) -> Clip {
        match found {
            Found::Text(text) => {
                Clip { id, kind: Kind::of(&text), chars: text.chars().count(), text, picture: None, added }
            }
            Found::Picture(p) => Clip { id, kind: Kind::Image, chars: 0, text: String::new(), picture: Some(p), added },
        }
    }

    pub fn holds(&self, found: &Found) -> bool {
        match found {
            Found::Text(t) => self.picture.is_none() && self.text == *t,
            Found::Picture(p) => self.picture.as_ref() == Some(p),
        }
    }
}

impl Entry {
    fn picture_bytes(&self) -> usize {
        self.clip.picture.as_ref().map_or(0, Picture::bytes)
    }
}

impl Panel {
    const fn new() -> Panel {
        Panel {
            open: false,
            window: 0,
            before: 0,
            height: HEIGHT,
            scale: 1.0,
            filter: Filter::All,
            query: String::new(),
            shown: Vec::new(),
            selected: 0,
            scroll: 0,
            hot: None,
        }
    }

    /// Height of the part with the cards.
    pub fn view(&self) -> i32 {
        self.height - TOP - FOOT
    }

    pub fn scroll_to(&mut self, to: i32) {
        // The space below the last card belongs to the list.
        let most = (self.shown.len() as i32 * STEP + 4 - self.view()).max(0);
        self.scroll = to.clamp(0, most);
    }

    /// Scrolls just as far as the selected card needs.
    pub fn show_selected(&mut self) {
        let top = self.selected as i32 * STEP;
        self.scroll_to(self.scroll.clamp((top + CARD - self.view()).max(0).min(top), top));
    }

    /// The card at a height of the window.
    pub fn card_at(&self, y: i32) -> Option<usize> {
        if y < TOP || y >= self.height - FOOT {
            return None;
        }
        let k = ((y - TOP + self.scroll) / STEP) as usize;
        (k < self.shown.len()).then_some(k)
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        if y < 38 {
            return match x {
                _ if x >= WIDTH - 36 => Some(Hit::Close),
                _ if x >= WIDTH - 122 => Some(Hit::Clear),
                _ => None,
            };
        }
        if (76..110).contains(&y) {
            return FILTERS.iter().find(|f| (f.2..=f.3).contains(&x)).map(|f| Hit::Filter(f.0));
        }
        let k = self.card_at(y)?;
        let inside = (y - TOP + self.scroll) % STEP;
        if inside > CARD {
            return None;
        }
        // The buttons are at the bottom of a card.
        let part = match WIDTH - x {
            _ if inside < CARD - 28 => Part::Body,
            ..=38 => Part::Remove,
            39..=68 => Part::Pin,
            _ => Part::Body,
        };
        Some(Hit::Card(k, part))
    }
}

impl Clipboard {
    pub const fn new() -> Clipboard {
        Clipboard {
            entries: Vec::new(),
            last_id: 0,
            on: false,
            round: 0,
            reading: false,
            again: false,
            panel: Panel::new(),
        }
    }

    pub fn find(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.clip.id == id)
    }

    /// The entry of a card.
    pub fn card(&self, k: usize) -> Option<&Entry> {
        self.find(*self.panel.shown.get(k)?)
    }

    /// Drops what is too much, the oldest first. Pinned entries stay.
    pub fn trim(&mut self) {
        let (mut plain, mut bytes) = (0, 0);
        let mut pictures = self.pinned_pictures();
        let mut picture_bytes: usize = self.entries.iter().filter(|e| e.pinned).map(Entry::picture_bytes).sum();
        self.entries.retain(|e| {
            if e.pinned {
                return true;
            }
            plain += 1;
            bytes += e.clip.text.len();
            let picture = e.clip.picture.is_some();
            let more = picture_bytes + e.picture_bytes();
            // The newest always gets a place, also when it is large or all pictures are pinned.
            let keep = plain == 1
                || plain <= MOST_ENTRIES
                    && bytes <= MOST_TEXT
                    && !(picture && (pictures >= MOST_PICTURES || more > MOST_PICTURES_BYTES));
            if keep && picture {
                (pictures, picture_bytes) = (pictures + 1, more);
            }
            keep
        });
    }

    pub fn pinned_pictures(&self) -> usize {
        self.entries.iter().filter(|e| e.pinned && e.clip.picture.is_some()).count()
    }

    /// Looks again at which entries match, the pinned ones first.
    pub fn refresh(&mut self) {
        let p = &mut self.panel;
        if !p.open {
            return;
        }
        let word = Word::new(p.query.trim());
        p.shown.clear();
        for pinned in [true, false] {
            let matching = self.entries.iter().filter(|e| {
                e.pinned == pinned
                    && p.filter.takes(e)
                    && word.is_in(&e.clip.text)
            });
            p.shown.extend(matching.map(|e| e.clip.id));
        }
        p.selected = p.selected.min(p.shown.len().saturating_sub(1));
        p.hot = p.hot.filter(|&k| k < p.shown.len());
        p.scroll_to(p.scroll);
    }
}
