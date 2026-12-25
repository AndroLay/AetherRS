//! Takes pages out of PDF files and puts them into a new one as they are: text stays text, lines stay sharp, and nothing
//! is compressed again. Only the objects a page needs are copied. A file this cannot read (encrypted, damaged) is an
//! error; `pdf` then falls back to pictures of the pages and says so.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Seek, Write};
use std::path::Path;

type Name = Vec<u8>;

#[derive(Clone, Debug)]
enum Obj {
    /// Numbers, true, false, null, names, and strings, exactly as they were written.
    Plain(Vec<u8>),
    Ref(u32),
    List(Vec<Obj>),
    Dict(Vec<(Name, Obj)>),
    /// With its bytes in the file.
    Stream(Vec<(Name, Obj)>, usize, usize),
}

impl Obj {
    fn dict(&self) -> Option<&[(Name, Obj)]> {
        match self {
            Obj::Dict(d) | Obj::Stream(d, ..) => Some(d),
            _ => None,
        }
    }

    fn get(&self, key: &str) -> Option<&Obj> {
        find(self.dict()?, key)
    }

    fn is(&self, what: &[u8]) -> bool {
        matches!(self, Obj::Plain(p) if p == what)
    }

    fn number(&self) -> Option<usize> {
        match self {
            Obj::Plain(p) => std::str::from_utf8(p).ok()?.parse().ok(),
            _ => None,
        }
    }
}

fn find<'a>(d: &'a [(Name, Obj)], key: &str) -> Option<&'a Obj> {
    d.iter().find(|(k, _)| k == key.as_bytes()).map(|(_, v)| v)
}

fn white(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

fn ends(b: u8) -> bool {
    white(b) || matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn skip(&mut self) {
        while let Some(&c) = self.b.get(self.at) {
            if white(c) {
                self.at += 1;
            } else if c == b'%' {
                while self.b.get(self.at).is_some_and(|c| !matches!(c, 10 | 13)) {
                    self.at += 1;
                }
            } else {
                break;
            }
        }
    }

    fn word(&mut self) -> &[u8] {
        let from = self.at;
        while self.b.get(self.at).is_some_and(|&c| !ends(c)) {
            self.at += 1;
        }
        &self.b[from..self.at]
    }

    /// `depth`: a file cannot make this call itself without end.
    fn obj(&mut self, depth: u32) -> Option<Obj> {
        if depth > 60 {
            return None;
        }
        self.skip();
        let from = self.at;
        match *self.b.get(self.at)? {
            b'/' => {
                self.at += 1;
                self.word();
                Some(Obj::Plain(self.b[from..self.at].to_vec()))
            }
            b'(' => {
                let mut open = 0;
                loop {
                    match *self.b.get(self.at)? {
                        b'\\' => self.at += 1,
                        b'(' => open += 1,
                        b')' => open -= 1,
                        _ => {}
                    }
                    self.at += 1;
                    if open == 0 {
                        return Some(Obj::Plain(self.b[from..self.at].to_vec()));
                    }
                }
            }
            b'<' if self.b.get(self.at + 1) == Some(&b'<') => {
                self.at += 2;
                let mut d = Vec::new();
                loop {
                    self.skip();
                    if self.b.get(self.at..self.at + 2)? == b">>" {
                        self.at += 2;
                        return Some(Obj::Dict(d));
                    }
                    if self.b[self.at] != b'/' {
                        return None;
                    }
                    self.at += 1;
                    let k = self.word().to_vec();
                    d.push((k, self.obj(depth + 1)?));
                }
            }
            b'<' => {
                while *self.b.get(self.at)? != b'>' {
                    self.at += 1;
                }
                self.at += 1;
                Some(Obj::Plain(self.b[from..self.at].to_vec()))
            }
            b'[' => {
                self.at += 1;
                let mut v = Vec::new();
                loop {
                    self.skip();
                    if *self.b.get(self.at)? == b']' {
                        self.at += 1;
                        return Some(Obj::List(v));
                    }
                    v.push(self.obj(depth + 1)?);
                }
            }
            c if ends(c) => None,
            _ => {
                let w = self.word().to_vec();
                // "12 0 R" is a reference; a number alone is a number.
                if w.iter().all(u8::is_ascii_digit) {
                    let back = self.at;
                    self.skip();
                    let gen = self.word().to_vec();
                    self.skip();
                    if !gen.is_empty() && gen.iter().all(u8::is_ascii_digit) && self.word() == b"R" {
                        return Some(Obj::Ref(std::str::from_utf8(&w).ok()?.parse().ok()?));
                    }
                    self.at = back;
                }
                Some(Obj::Plain(w))
            }
        }
    }
}

fn next(b: &[u8], what: &[u8], from: usize) -> Option<usize> {
    let rest = b.get(from..)?;
    rest.windows(what.len()).position(|w| w == what).map(|i| i + from)
}

pub struct Pdf {
    data: Vec<u8>,
    objs: HashMap<u32, Obj>,
    root: u32,
    /// Number of the object and the dictionary of the page, with what it has from the nodes above.
    pages: Vec<(u32, Vec<(Name, Obj)>)>,
}

/// Pages this many levels deep or more than this many are no real file.
const DEEP: u32 = 64;
const MANY: usize = 50_000;

impl Pdf {
    /// Reads every object from the first byte to the last, a later one replaces an earlier one with its number. That is
    /// what the table at the end of the file says too, and it also works when that table is damaged.
    pub fn read(data: Vec<u8>) -> Result<Pdf, String> {
        let bad = |s: &str| Err(s.to_string());
        let mut objs = HashMap::new();
        let mut root = None;
        let mut at = 0;
        while let Some(i) = next(&data, b"obj", at) {
            at = i + 3;
            if i >= 3 && &data[i - 3..i] == b"end" {
                continue;
            }
            let Some(num) = number_before(&data, i) else { continue };
            let mut r = Reader { b: &data, at: i + 3 };
            let Some(o) = r.obj(0) else { continue };
            r.skip();
            let from = r.at;
            at = from;
            let Obj::Dict(d) = o else {
                objs.insert(num, o);
                continue;
            };
            if data.get(from..from + 6) != Some(b"stream") {
                objs.insert(num, Obj::Dict(d));
                continue;
            }
            let mut start = from + 6;
            if data.get(start) == Some(&13) {
                start += 1;
            }
            if data.get(start) == Some(&10) {
                start += 1;
            }
            // Its length, when that is true; otherwise up to the word that ends it.
            let told = find(&d, "Length").and_then(Obj::number).and_then(|n| start.checked_add(n)).filter(|&e| {
                let mut r = Reader { b: &data, at: e.min(data.len()) };
                r.skip();
                e <= data.len() && data[r.at..].starts_with(b"endstream")
            });
            let end = match told {
                Some(e) => e,
                None => {
                    let Some(mut e) = next(&data, b"endstream", start) else { continue };
                    if e > start && data[e - 1] == 10 {
                        e -= 1;
                    }
                    if e > start && data[e - 1] == 13 {
                        e -= 1;
                    }
                    e
                }
            };
            at = end;
            if find(&d, "Encrypt").is_some() {
                return bad("encrypted");
            }
            let kind = find(&d, "Type");
            if kind.is_some_and(|k| k.is(b"/ObjStm")) {
                let Some(inner) = packed(&d, &data[start..end]) else { return bad("packed objects could not be read") };
                objs.extend(inner);
            } else if let (true, Some(Obj::Ref(r))) = (kind.is_some_and(|k| k.is(b"/XRef")), find(&d, "Root")) {
                root = Some(*r);
            }
            objs.insert(num, Obj::Stream(d, start, end));
        }
        let mut at = 0;
        while let Some(i) = next(&data, b"trailer", at) {
            at = i + 7;
            if let Some(t) = (Reader { b: &data, at }).obj(0) {
                if t.get("Encrypt").is_some() {
                    return bad("encrypted");
                }
                if let Some(Obj::Ref(r)) = t.get("Root") {
                    root = Some(*r);
                }
            }
        }
        let Some(root) = root else { return bad("no document") };
        let mut p = Pdf { data, objs, root, pages: Vec::new() };
        let top = match p.objs.get(&root).and_then(|c| c.get("Pages")) {
            Some(Obj::Ref(n)) => *n,
            _ => return bad("no pages"),
        };
        let mut pages = Vec::new();
        p.walk(top, &[], &mut HashSet::new(), &mut pages, 0).ok_or("the list of pages is damaged")?;
        p.pages = pages;
        Ok(p)
    }

    pub fn count(&self) -> usize {
        self.pages.len()
    }

    fn walk(&self, n: u32, above: &[(Name, Obj)], seen: &mut HashSet<u32>, out: &mut Vec<(u32, Vec<(Name, Obj)>)>, depth: u32) -> Option<()> {
        if depth > DEEP || out.len() > MANY || !seen.insert(n) {
            return None;
        }
        let d = self.objs.get(&n)?.dict()?;
        // What a node says holds for all pages below that do not say it themselves.
        let mut has: Vec<(Name, Obj)> = above.to_vec();
        for (k, v) in d {
            if matches!(k.as_slice(), b"Resources" | b"MediaBox" | b"CropBox" | b"Rotate") {
                has.retain(|(h, _)| h != k);
                has.push((k.clone(), v.clone()));
            }
        }
        if let Some(kids) = find(d, "Kids") {
            let kids = match kids {
                Obj::Ref(r) => self.objs.get(r)?,
                k => k,
            };
            let Obj::List(kids) = kids else { return None };
            for k in kids {
                let Obj::Ref(k) = k else { return None };
                self.walk(*k, &has, seen, out, depth + 1)?;
            }
            return Some(());
        }
        // Its place in this file, the threads and the outline of the old document do not come along.
        let mut page: Vec<(Name, Obj)> = d.iter().filter(|(k, _)| !matches!(k.as_slice(), b"Parent" | b"B" | b"StructParents" | b"Resources" | b"MediaBox" | b"CropBox" | b"Rotate")).cloned().collect();
        page.extend(has);
        out.push((n, page));
        Some(())
    }
}

/// "12 0 obj": the 12 before `i`.
fn number_before(b: &[u8], i: usize) -> Option<u32> {
    let back = |mut i: usize| {
        let end = {
            while i > 0 && white(b[i - 1]) {
                i -= 1;
            }
            i
        };
        while i > 0 && b[i - 1].is_ascii_digit() {
            i -= 1;
        }
        (i < end).then_some((i, end))
    };
    let (gen, _) = back(i)?;
    if gen == 0 || !white(b[gen - 1]) {
        return None;
    }
    let (from, end) = back(gen)?;
    std::str::from_utf8(&b[from..end]).ok()?.parse().ok()
}

/// The objects in a compressed object stream.
fn packed(d: &[(Name, Obj)], raw: &[u8]) -> Option<Vec<(u32, Obj)>> {
    let plain = match find(d, "Filter") {
        None => raw.to_vec(),
        Some(f) => {
            let one = match f {
                Obj::List(l) if l.len() == 1 => &l[0],
                f => f,
            };
            if !one.is(b"/FlateDecode") || matches!(find(d, "DecodeParms"), Some(Obj::Dict(p)) if find(p, "Predictor").is_some_and(|n| n.number() != Some(1))) {
                return None;
            }
            // Two bytes of zlib before the packed data.
            crate::files::content::inflate(raw.get(2..)?, 64 << 20)?
        }
    };
    let (n, first) = (find(d, "N")?.number()?, find(d, "First")?.number()?);
    let mut head = Reader { b: plain.get(..first)?, at: 0 };
    let mut out = Vec::new();
    for _ in 0..n.min(100_000) {
        let mut num = || {
            head.skip();
            std::str::from_utf8(head.word()).ok()?.parse::<usize>().ok()
        };
        let (id, at) = (num()?, num()?);
        let o = Reader { b: &plain, at: first.checked_add(at)? }.obj(0)?;
        out.push((id as u32, o));
    }
    Some(out)
}

/// Writes the wanted pages, in this order, into a new file. Each entry: number of the file in `from`, page.
pub fn write(from: &[Pdf], wanted: &[(usize, usize)], out: &Path) -> Result<(), String> {
    let err = |e: std::io::Error| crate::tools::pdf::write_error(&e);
    let mut f = std::io::BufWriter::new(std::fs::File::create(out).map_err(err)?);
    f.write_all(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n").map_err(err)?;
    // 1 = catalog, 2 = list of pages, then the pages, then everything they use.
    let mut next_id = 3 + wanted.len() as u32;
    let mut ids: HashMap<(usize, u32), u32> = HashMap::new();
    for (i, &(doc, page)) in wanted.iter().enumerate() {
        let n = from.get(doc).and_then(|d| d.pages.get(page)).ok_or("This page does not exist")?.0;
        // The same page twice: links go to the first one.
        ids.entry((doc, n)).or_insert(3 + i as u32);
    }
    let mut places: HashMap<u32, u64> = HashMap::new();
    let mut todo: VecDeque<(usize, u32, u32)> = VecDeque::new();
    let mut b: Vec<u8> = Vec::new();
    for (i, &(doc, page)) in wanted.iter().enumerate() {
        let id = 3 + i as u32;
        b.clear();
        b.extend_from_slice(format!("{id} 0 obj\n<< /Parent 2 0 R").as_bytes());
        for (k, v) in &from[doc].pages[page].1 {
            b.extend_from_slice(b" /");
            b.extend_from_slice(k);
            b.push(b' ');
            put(&mut b, v, &from[doc], doc, &mut ids, &mut next_id, &mut todo);
        }
        b.extend_from_slice(b" >>\nendobj\n");
        places.insert(id, f.stream_position().map_err(err)?);
        f.write_all(&b).map_err(err)?;
    }
    // Which layers are hidden is written in the catalog; that only has a meaning with one file.
    let mut layers = Vec::new();
    if let ([one], Some(l)) = (from, from[0].objs.get(&from[0].root).and_then(|c| c.get("OCProperties"))) {
        layers.extend_from_slice(b" /OCProperties ");
        put(&mut layers, l, one, 0, &mut ids, &mut next_id, &mut todo);
    }
    while let Some((doc, n, id)) = todo.pop_front() {
        let d = &from[doc];
        b.clear();
        b.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        match d.objs.get(&n) {
            Some(Obj::Stream(dict, s, e)) => {
                b.extend_from_slice(format!("<< /Length {}", e - s).as_bytes());
                for (k, v) in dict.iter().filter(|(k, _)| k != b"Length") {
                    b.extend_from_slice(b" /");
                    b.extend_from_slice(k);
                    b.push(b' ');
                    put(&mut b, v, d, doc, &mut ids, &mut next_id, &mut todo);
                }
                b.extend_from_slice(b" >>\nstream\n");
                b.extend_from_slice(&d.data[*s..*e]);
                b.extend_from_slice(b"\nendstream");
            }
            Some(o) => put(&mut b, o, d, doc, &mut ids, &mut next_id, &mut todo),
            None => b.extend_from_slice(b"null"),
        }
        b.extend_from_slice(b"\nendobj\n");
        places.insert(id, f.stream_position().map_err(err)?);
        f.write_all(&b).map_err(err)?;
    }
    places.insert(2, f.stream_position().map_err(err)?);
    let kids: String = (0..wanted.len()).map(|i| format!("{} 0 R ", 3 + i)).collect();
    write!(f, "2 0 obj\n<< /Type /Pages /Count {} /Kids [ {kids}] >>\nendobj\n", wanted.len()).map_err(err)?;
    places.insert(1, f.stream_position().map_err(err)?);
    f.write_all(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R").map_err(err)?;
    f.write_all(&layers).map_err(err)?;
    f.write_all(b" >>\nendobj\n").map_err(err)?;
    let table = f.stream_position().map_err(err)?;
    write!(f, "xref\n0 {next_id}\n0000000000 65535 f \n").map_err(err)?;
    for id in 1..next_id {
        write!(f, "{:010} 00000 n \n", places.get(&id).copied().unwrap_or(0)).map_err(err)?;
    }
    write!(f, "trailer\n<< /Size {next_id} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n").map_err(err)?;
    f.flush().map_err(err)
}

/// An object as text; what it refers to gets a number in the new file and is written later.
fn put(b: &mut Vec<u8>, o: &Obj, from: &Pdf, doc: usize, ids: &mut HashMap<(usize, u32), u32>, next_id: &mut u32, todo: &mut VecDeque<(usize, u32, u32)>) {
    match o {
        Obj::Plain(p) => b.extend_from_slice(p),
        Obj::Ref(n) => {
            let id = match ids.get(&(doc, *n)) {
                Some(id) => *id,
                None => {
                    // A page that does not come along, and the list of all pages: a link there leads nowhere now.
                    let kind = from.objs.get(n).and_then(|o| o.get("Type"));
                    if !from.objs.contains_key(n) || kind.is_some_and(|k| k.is(b"/Page") || k.is(b"/Pages") || k.is(b"/Catalog") || k.is(b"/StructTreeRoot") || k.is(b"/StructElem")) {
                        return b.extend_from_slice(b"null");
                    }
                    let id = *next_id;
                    *next_id += 1;
                    ids.insert((doc, *n), id);
                    todo.push_back((doc, *n, id));
                    id
                }
            };
            b.extend_from_slice(format!("{id} 0 R").as_bytes());
        }
        Obj::List(l) => {
            b.push(b'[');
            for o in l {
                b.push(b' ');
                put(b, o, from, doc, ids, next_id, todo);
            }
            b.extend_from_slice(b" ]");
        }
        Obj::Dict(d) | Obj::Stream(d, ..) => {
            b.extend_from_slice(b"<<");
            for (k, v) in d {
                b.extend_from_slice(b" /");
                b.extend_from_slice(k);
                b.push(b' ');
                put(b, v, from, doc, ids, next_id, todo);
            }
            b.extend_from_slice(b" >>");
        }
    }
}
