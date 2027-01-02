//! Takes pages out of PDF files and puts them into a new one as they are: text stays text, lines stay sharp, and nothing
//! is compressed again. Only the objects a page needs are copied. A file this cannot read (encrypted, damaged) is an
//! error; `pdf` then falls back to pictures of the pages and says so.
//!
//! Also provides Table of Contents (`/Outlines`) extraction, lossless page reorder/delete/rotate (`write_with_ops`),
//! and pure-Rust ISO 32000-1 RC4-128 Standard Security Handler encryption (`encrypt_pdf_rc4_128`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Cursor, Seek, Write};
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

    fn signed_number(&self) -> Option<i32> {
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

/// One entry in a PDF's Table of Contents (`/Outlines`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineEntry {
    pub title: String,
    /// 0-based target page index in the document.
    pub page: usize,
    /// 0-based nesting depth (`0` = top-level chapter).
    pub depth: u8,
}

/// Lossless page selection and rotation specification for [`write_with_ops`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageSpec {
    pub file: usize,
    pub page: usize,
    /// Clockwise rotation delta in degrees (`0`, `90`, `180`, `270`), added modulo 360 to `/Rotate`.
    pub rotate_delta: u16,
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

    fn resolve<'a>(&'a self, mut o: &'a Obj) -> Option<&'a Obj> {
        for _ in 0..12 {
            match o {
                Obj::Ref(r) => o = self.objs.get(r)?,
                _ => return Some(o),
            }
        }
        None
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
        let mut page: Vec<(Name, Obj)> = d
            .iter()
            .filter(|(k, _)| !matches!(k.as_slice(), b"Parent" | b"B" | b"StructParents" | b"Resources" | b"MediaBox" | b"CropBox" | b"Rotate"))
            .cloned()
            .collect();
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
            if !one.is(b"/FlateDecode")
                || matches!(find(d, "DecodeParms"), Some(Obj::Dict(p)) if find(p, "Predictor").is_some_and(|n| n.number() != Some(1)))
            {
                return None;
            }
            // Two bytes of zlib before the packed data.
            crate::content::inflate(raw.get(2..)?, 64 << 20)?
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

// ---------------------------------------------------------------------------
// PDF string decoding & Outline / Table of Contents extraction
// ---------------------------------------------------------------------------

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Decode a PDF literal `(...)` or hex `<...>` string into its raw byte payload.
fn decode_pdf_string_bytes(raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() >= 2 && raw[0] == b'(' && raw[raw.len() - 1] == b')' {
        let inner = &raw[1..raw.len() - 1];
        let mut out = Vec::with_capacity(inner.len());
        let mut i = 0;
        while i < inner.len() {
            let b = inner[i];
            if b != b'\\' {
                out.push(b);
                i += 1;
                continue;
            }
            i += 1;
            if i >= inner.len() {
                break;
            }
            match inner[i] {
                b'n' => { out.push(b'\n'); i += 1; }
                b'r' => { out.push(b'\r'); i += 1; }
                b't' => { out.push(b'\t'); i += 1; }
                b'b' => { out.push(0x08); i += 1; }
                b'f' => { out.push(0x0C); i += 1; }
                b'(' | b')' | b'\\' => { out.push(inner[i]); i += 1; }
                b'\r' => {
                    i += 1;
                    if inner.get(i) == Some(&b'\n') {
                        i += 1;
                    }
                }
                b'\n' => { i += 1; }
                c @ b'0'..=b'7' => {
                    let mut val = u32::from(c - b'0');
                    i += 1;
                    for _ in 0..2 {
                        if let Some(&d @ b'0'..=b'7') = inner.get(i) {
                            val = val * 8 + u32::from(d - b'0');
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    out.push((val & 0xFF) as u8);
                }
                other => {
                    out.push(other);
                    i += 1;
                }
            }
        }
        Some(out)
    } else if raw.len() >= 2 && raw[0] == b'<' && raw[raw.len() - 1] == b'>' && raw.get(1) != Some(&b'<') {
        let mut out = Vec::with_capacity(raw.len() / 2);
        let mut hi: Option<u8> = None;
        for &b in &raw[1..raw.len() - 1] {
            if white(b) {
                continue;
            }
            let v = hex_val(b)?;
            if let Some(h) = hi.take() {
                out.push((h << 4) | v);
            } else {
                hi = Some(v);
            }
        }
        if let Some(h) = hi {
            out.push(h << 4);
        }
        Some(out)
    } else {
        None
    }
}

/// Convert raw PDF text string bytes (UTF-16BE BOM, UTF-8, or PDFDocEncoding) to a Rust `String`.
fn decode_pdf_text(raw: &[u8]) -> String {
    let Some(bytes) = decode_pdf_string_bytes(raw) else {
        return String::from_utf8_lossy(raw).into_owned();
    };
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        let units: Vec<u16> = bytes[2..]
            .chunks(2)
            .map(|c| if c.len() == 2 { u16::from_be_bytes([c[0], c[1]]) } else { u16::from(c[0]) << 8 })
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if bytes.len() >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if let Ok(s) = String::from_utf8(bytes.clone()) {
        return s;
    }
    // PDFDocEncoding fallback (ISO 32000-1 Annex D.2): 0x80..=0x9F map to specific Unicode code points; rest is Latin-1.
    const PDF_DOC_80_9F: [char; 32] = [
        '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{0192}', '\u{2044}',
        '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}', '\u{201D}', '\u{2018}',
        '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}', '\u{0141}', '\u{0152}', '\u{0160}',
        '\u{0178}', '\u{017D}', '\u{0131}', '\u{0142}', '\u{0153}', '\u{0161}', '\u{017E}', '\u{FFFD}',
    ];
    bytes
        .into_iter()
        .map(|b| match b {
            0x80..=0x9F => PDF_DOC_80_9F[(b - 0x80) as usize],
            _ => char::from(b),
        })
        .collect()
}

fn collect_name_tree_dests<'a>(pdf: &'a Pdf, node: &'a Obj, out: &mut HashMap<Vec<u8>, &'a Obj>, depth: u32) {
    if depth > 24 {
        return;
    }
    let Some(node) = pdf.resolve(node) else { return };
    if let Some(Obj::List(names)) = node.get("Names").and_then(|o| pdf.resolve(o)) {
        for pair in names.chunks_exact(2) {
            if let Obj::Plain(raw) = &pair[0] {
                let key = decode_pdf_string_bytes(raw).unwrap_or_else(|| raw.clone());
                out.insert(key, &pair[1]);
            }
        }
    }
    if let Some(Obj::List(kids)) = node.get("Kids").and_then(|o| pdf.resolve(o)) {
        for kid in kids {
            collect_name_tree_dests(pdf, kid, out, depth + 1);
        }
    }
}

fn resolve_dest_page(
    pdf: &Pdf,
    dest: &Obj,
    page_map: &HashMap<u32, usize>,
    named_dests: &HashMap<Vec<u8>, &Obj>,
    depth: u32,
) -> Option<usize> {
    if depth > 8 {
        return None;
    }
    let d = pdf.resolve(dest)?;
    match d {
        Obj::List(arr) => match arr.first()? {
            Obj::Ref(page_obj) => page_map.get(page_obj).copied(),
            Obj::Plain(_) => arr.first()?.number().filter(|&n| n < pdf.pages.len()),
            _ => None,
        },
        Obj::Dict(_) => {
            let inner = d.get("D")?;
            resolve_dest_page(pdf, inner, page_map, named_dests, depth + 1)
        }
        Obj::Plain(raw) => {
            let key = if raw.first() == Some(&b'/') {
                raw[1..].to_vec()
            } else {
                decode_pdf_string_bytes(raw).unwrap_or_else(|| raw.clone())
            };
            let target = named_dests.get(&key)?;
            resolve_dest_page(pdf, target, page_map, named_dests, depth + 1)
        }
        _ => None,
    }
}

/// Extract the Table of Contents (`/Outlines`) tree from a parsed PDF.
/// Resolves `/Title` (literal & UTF-16BE hex strings), `/Dest` or `/A << /S /GoTo /D ... >>`,
/// target 0-based page numbers, and nesting depth.
pub fn extract_outline(pdf: &Pdf) -> Vec<OutlineEntry> {
    let Some(catalog) = pdf.objs.get(&pdf.root) else {
        return Vec::new();
    };
    let Some(outlines_ref) = catalog.get("Outlines") else {
        return Vec::new();
    };
    let Some(outlines) = pdf.resolve(outlines_ref) else {
        return Vec::new();
    };
    let Some(first) = outlines.get("First") else {
        return Vec::new();
    };

    let page_map: HashMap<u32, usize> = pdf.pages.iter().enumerate().map(|(i, &(id, _))| (id, i)).collect();
    let mut named_dests: HashMap<Vec<u8>, &Obj> = HashMap::new();
    if let Some(dests_obj) = catalog.get("Dests").and_then(|o| pdf.resolve(o)) {
        if let Some(dict) = dests_obj.dict() {
            for (k, v) in dict {
                named_dests.insert(k.clone(), v);
            }
        }
    }
    if let Some(names_obj) = catalog.get("Names").and_then(|o| pdf.resolve(o)) {
        if let Some(dests_tree) = names_obj.get("Dests") {
            collect_name_tree_dests(pdf, dests_tree, &mut named_dests, 0);
        }
    }

    let mut out = Vec::new();
    let mut visited = HashSet::new();
    walk_outline(pdf, first, 0, &page_map, &named_dests, &mut visited, &mut out);
    out
}

fn walk_outline<'a>(
    pdf: &'a Pdf,
    mut cur_opt: &'a Obj,
    depth: u8,
    page_map: &HashMap<u32, usize>,
    named_dests: &HashMap<Vec<u8>, &Obj>,
    visited: &mut HashSet<u32>,
    out: &mut Vec<OutlineEntry>,
) {
    if depth > 16 || out.len() >= 2000 {
        return;
    }
    loop {
        if out.len() >= 2000 {
            return;
        }
        let item = match cur_opt {
            Obj::Ref(id) => {
                if !visited.insert(*id) {
                    return;
                }
                match pdf.objs.get(id) {
                    Some(o) => o,
                    None => return,
                }
            }
            o => o,
        };
        let title = item
            .get("Title")
            .and_then(|t| pdf.resolve(t))
            .and_then(|t| match t {
                Obj::Plain(raw) => Some(decode_pdf_text(raw)),
                _ => None,
            })
            .unwrap_or_default()
            .trim()
            .to_string();

        let dest_obj = item.get("Dest").or_else(|| {
            let act = item.get("A").and_then(|a| pdf.resolve(a))?;
            if act.get("S").and_then(|s| pdf.resolve(s)).is_some_and(|s| s.is(b"/GoTo")) {
                act.get("D")
            } else {
                None
            }
        });
        let page = dest_obj.and_then(|d| resolve_dest_page(pdf, d, page_map, named_dests, 0));

        if !title.is_empty() {
            if let Some(pg) = page {
                out.push(OutlineEntry { title, page: pg, depth });
            }
        }
        if let Some(child) = item.get("First") {
            walk_outline(pdf, child, depth.saturating_add(1), page_map, named_dests, visited, out);
        }
        match item.get("Next") {
            Some(next_item) => cur_opt = next_item,
            None => return,
        }
    }
}

// ---------------------------------------------------------------------------
// Lossless page copy / reorder / delete / extract / permanent rotate
// ---------------------------------------------------------------------------

/// Writes the wanted pages, in this order, into a new file. Each entry: number of the file in `from`, page.
pub fn write(from: &[Pdf], wanted: &[(usize, usize)], out: &Path) -> Result<(), String> {
    let specs: Vec<PageSpec> = wanted.iter().map(|&(file, page)| PageSpec { file, page, rotate_delta: 0 }).collect();
    write_with_ops(from, &specs, out)
}

/// Writes the wanted pages with optional per-page clockwise rotation deltas (`0/90/180/270` added mod 360
/// to `/Rotate` on each page dict) losslessly without re-rasterizing.
pub fn write_with_ops(from: &[Pdf], wanted: &[PageSpec], out: &Path) -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let err = |e: std::io::Error| crate::tools::pdf::write_error(&e);
    let mut tmp_os = out.as_os_str().to_owned();
    tmp_os.push(format!(".tmp-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let tmp = std::path::PathBuf::from(tmp_os);
    let write_res = (|| -> std::io::Result<()> {
        let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        write_with_ops_to(from, wanted, &mut f)?;
        f.flush()
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(err(e));
    }
    use std::os::windows::ffi::OsStrExt;
    let to_w = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(std::iter::once(0)).collect() };
    let src_w = to_w(&tmp);
    let dst_w = to_w(out);
    let mv = unsafe {
        windows::Win32::Storage::FileSystem::MoveFileExW(
            windows::core::PCWSTR(src_w.as_ptr()),
            windows::core::PCWSTR(dst_w.as_ptr()),
            windows::Win32::Storage::FileSystem::MOVEFILE_REPLACE_EXISTING,
        )
    };
    if let Err(e) = mv {
        let _ = std::fs::remove_file(&tmp);
        return Err(err(std::io::Error::from_raw_os_error(e.code().0)));
    }
    Ok(())
}

fn write_with_ops_to<W: Write + Seek>(from: &[Pdf], wanted: &[PageSpec], f: &mut W) -> std::io::Result<()> {
    f.write_all(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n")?;
    // 1 = catalog, 2 = list of pages, then the pages, then everything they use.
    let mut next_id = 3 + wanted.len() as u32;
    let mut ids: HashMap<(usize, u32), u32> = HashMap::new();
    for (i, spec) in wanted.iter().enumerate() {
        let n = from
            .get(spec.file)
            .and_then(|d| d.pages.get(spec.page))
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "This page does not exist"))?
            .0;
        // The same page twice: links go to the first one.
        ids.entry((spec.file, n)).or_insert(3 + i as u32);
    }
    let mut places: HashMap<u32, u64> = HashMap::new();
    let mut todo: VecDeque<(usize, u32, u32)> = VecDeque::new();
    let mut b: Vec<u8> = Vec::new();
    for (i, spec) in wanted.iter().enumerate() {
        let doc = spec.file;
        let page = spec.page;
        let id = 3 + i as u32;
        let rot_delta = spec.rotate_delta % 360;
        let cur_rot = find(&from[doc].pages[page].1, "Rotate")
            .and_then(|o| from[doc].resolve(o))
            .and_then(Obj::signed_number)
            .unwrap_or(0);
        b.clear();
        b.extend_from_slice(format!("{id} 0 obj\n<< /Parent 2 0 R").as_bytes());
        for (k, v) in &from[doc].pages[page].1 {
            if rot_delta != 0 && k == b"Rotate" {
                continue;
            }
            b.extend_from_slice(b" /");
            b.extend_from_slice(k);
            b.push(b' ');
            put(&mut b, v, &from[doc], doc, &mut ids, &mut next_id, &mut todo);
        }
        if rot_delta != 0 {
            let new_rot = (cur_rot + i32::from(rot_delta)).rem_euclid(360);
            b.extend_from_slice(format!(" /Rotate {new_rot}").as_bytes());
        }
        b.extend_from_slice(b" >>\nendobj\n");
        places.insert(id, f.stream_position()?);
        f.write_all(&b)?;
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
        places.insert(id, f.stream_position()?);
        f.write_all(&b)?;
    }
    places.insert(2, f.stream_position()?);
    let kids: String = (0..wanted.len()).map(|i| format!("{} 0 R ", 3 + i)).collect();
    write!(f, "2 0 obj\n<< /Type /Pages /Count {} /Kids [ {kids}] >>\nendobj\n", wanted.len())?;
    places.insert(1, f.stream_position()?);
    f.write_all(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R")?;
    f.write_all(&layers)?;
    f.write_all(b" >>\nendobj\n")?;
    let table = f.stream_position()?;
    write!(f, "xref\n0 {next_id}\n0000000000 65535 f \n")?;
    for id in 1..next_id {
        write!(f, "{:010} 00000 n \n", places.get(&id).copied().unwrap_or(0))?;
    }
    write!(f, "trailer\n<< /Size {next_id} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n")
}

/// An object as text; what it refers to gets a number in the new file and is written later.
fn put(
    b: &mut Vec<u8>,
    o: &Obj,
    from: &Pdf,
    doc: usize,
    ids: &mut HashMap<(usize, u32), u32>,
    next_id: &mut u32,
    todo: &mut VecDeque<(usize, u32, u32)>,
) {
    match o {
        Obj::Plain(p) => b.extend_from_slice(p),
        Obj::Ref(n) => {
            let id = match ids.get(&(doc, *n)) {
                Some(id) => *id,
                None => {
                    // A page that does not come along, and the list of all pages: a link there leads nowhere now.
                    let kind = from.objs.get(n).and_then(|o| o.get("Type"));
                    if !from.objs.contains_key(n)
                        || kind.is_some_and(|k| {
                            k.is(b"/Page")
                                || k.is(b"/Pages")
                                || k.is(b"/Catalog")
                                || k.is(b"/StructTreeRoot")
                                || k.is(b"/StructElem")
                        })
                    {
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

// ---------------------------------------------------------------------------
// Pure-Rust ISO 32000-1 Standard Security Handler V=2, R=3 (MD5 + RC4-128)
// ---------------------------------------------------------------------------

/// ISO 32000-1 Table 21 password padding string (32 bytes).
const PDF_PAD: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41,
    0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80,
    0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

/// Pure-Rust RFC 1321 MD5 digest.
fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];

    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x6745_2301;
    let mut b0: u32 = 0xEFCD_AB89;
    let mut c0: u32 = 0x98BA_DCFE;
    let mut d0: u32 = 0x1032_5476;

    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, w) in m.iter_mut().enumerate() {
            *w = u32::from_le_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

/// Pure-Rust RC4 stream cipher (XOR in place).
fn rc4_xor(key: &[u8], data: &mut [u8]) {
    if key.is_empty() || data.is_empty() {
        return;
    }
    let mut s = [0u8; 256];
    for (i, slot) in s.iter_mut().enumerate() {
        *slot = i as u8;
    }
    let mut j: u8 = 0;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, j as usize);
    }
    let (mut i, mut j): (u8, u8) = (0, 0);
    for b in data.iter_mut() {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[i as usize]);
        s.swap(i as usize, j as usize);
        let k = s[s[i as usize].wrapping_add(s[j as usize]) as usize];
        *b ^= k;
    }
}

fn pad_password(pw: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    let n = pw.len().min(32);
    out[..n].copy_from_slice(&pw[..n]);
    if n < 32 {
        out[n..].copy_from_slice(&PDF_PAD[..32 - n]);
    }
    out
}

/// ISO 32000-1 Algorithm 3 (R=3, 128-bit): compute `/O` (32 bytes).
fn compute_o_r3(user_pw: &[u8], owner_pw: &[u8]) -> [u8; 32] {
    let owner_src = if owner_pw.is_empty() { user_pw } else { owner_pw };
    let mut hash = md5(&pad_password(owner_src));
    for _ in 0..50 {
        hash = md5(&hash);
    }
    let mut out = pad_password(user_pw);
    rc4_xor(&hash, &mut out);
    for i in 1..=19u8 {
        let mut k = hash;
        for b in &mut k {
            *b ^= i;
        }
        rc4_xor(&k, &mut out);
    }
    out
}

/// ISO 32000-1 Algorithm 2 (R=3, 128-bit): compute file encryption key (16 bytes).
fn compute_file_key_r3(user_pw: &[u8], o: &[u8; 32], p: i32, file_id: &[u8; 16]) -> [u8; 16] {
    let mut buf = Vec::with_capacity(32 + 32 + 4 + 16);
    buf.extend_from_slice(&pad_password(user_pw));
    buf.extend_from_slice(o);
    buf.extend_from_slice(&p.to_le_bytes());
    buf.extend_from_slice(file_id);
    let mut hash = md5(&buf);
    for _ in 0..50 {
        hash = md5(&hash);
    }
    hash
}

/// ISO 32000-1 Algorithm 5 (R=3, 128-bit): compute `/U` (32 bytes).
fn compute_u_r3(file_key: &[u8; 16], file_id: &[u8; 16]) -> [u8; 32] {
    let mut buf = [0u8; 48];
    buf[..32].copy_from_slice(&PDF_PAD);
    buf[32..].copy_from_slice(file_id);
    let mut h = md5(&buf);
    rc4_xor(file_key, &mut h);
    for i in 1..=19u8 {
        let mut k = *file_key;
        for b in &mut k {
            *b ^= i;
        }
        rc4_xor(&k, &mut h);
    }
    let mut out = [0u8; 32];
    out[..16].copy_from_slice(&h);
    out[16..].copy_from_slice(&PDF_PAD[..16]);
    out
}

/// ISO 32000-1 Algorithm 1 (128-bit): per-object RC4 key (16 bytes).
fn object_key_128(file_key: &[u8; 16], obj_num: u32, gen_num: u16) -> [u8; 16] {
    let mut buf = [0u8; 21];
    buf[..16].copy_from_slice(file_key);
    let ob = obj_num.to_le_bytes();
    buf[16] = ob[0];
    buf[17] = ob[1];
    buf[18] = ob[2];
    let gb = gen_num.to_le_bytes();
    buf[19] = gb[0];
    buf[20] = gb[1];
    md5(&buf)
}

fn push_hex(out: &mut Vec<u8>, bytes: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push(b'<');
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize]);
        out.push(HEX[(b & 0x0F) as usize]);
    }
    out.push(b'>');
}

fn hex_string(bytes: &[u8]) -> String {
    let mut out = Vec::with_capacity(bytes.len() * 2 + 2);
    push_hex(&mut out, bytes);
    String::from_utf8(out).unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn put_encrypted(
    b: &mut Vec<u8>,
    o: &Obj,
    from: &Pdf,
    cur_obj_id: u32,
    file_key: &[u8; 16],
    ids: &mut HashMap<u32, u32>,
    next_id: &mut u32,
    todo: &mut VecDeque<(u32, u32)>,
) {
    match o {
        Obj::Plain(p) => {
            if matches!(p.first(), Some(b'(' | b'<')) {
                let mut raw = decode_pdf_string_bytes(p).unwrap_or_default();
                let key = object_key_128(file_key, cur_obj_id, 0);
                rc4_xor(&key, &mut raw);
                push_hex(b, &raw);
            } else {
                b.extend_from_slice(p);
            }
        }
        Obj::Ref(n) => {
            let id = match ids.get(n) {
                Some(&id) => id,
                None => {
                    let kind = from.objs.get(n).and_then(|o| o.get("Type"));
                    if !from.objs.contains_key(n)
                        || kind.is_some_and(|k| {
                            k.is(b"/Page")
                                || k.is(b"/Pages")
                                || k.is(b"/Catalog")
                                || k.is(b"/StructTreeRoot")
                                || k.is(b"/StructElem")
                        })
                    {
                        return b.extend_from_slice(b"null");
                    }
                    let id = *next_id;
                    *next_id += 1;
                    ids.insert(*n, id);
                    todo.push_back((*n, id));
                    id
                }
            };
            b.extend_from_slice(format!("{id} 0 R").as_bytes());
        }
        Obj::List(l) => {
            b.push(b'[');
            for item in l {
                b.push(b' ');
                put_encrypted(b, item, from, cur_obj_id, file_key, ids, next_id, todo);
            }
            b.extend_from_slice(b" ]");
        }
        Obj::Dict(d) | Obj::Stream(d, ..) => {
            b.extend_from_slice(b"<<");
            for (k, v) in d {
                b.extend_from_slice(b" /");
                b.extend_from_slice(k);
                b.push(b' ');
                put_encrypted(b, v, from, cur_obj_id, file_key, ids, next_id, todo);
            }
            b.extend_from_slice(b" >>");
        }
    }
}

/// Encrypt an unencrypted PDF using ISO 32000-1 Standard Security Handler V=2, R=3 (RC4-128, `/P -3904`).
/// Output is readable with `user_pw` in Microsoft Edge, Chrome, Adobe Acrobat, macOS Preview, and `Windows.Data.Pdf`.
pub fn encrypt_pdf_rc4_128(pdf_bytes: &[u8], user_pw: &str, owner_pw: &str) -> Result<Vec<u8>, String> {
    if user_pw.is_empty() && owner_pw.is_empty() {
        return Err("Password cannot be empty".into());
    }
    let pdf = Pdf::read(pdf_bytes.to_vec())?;
    let page_count = pdf.pages.len();
    if page_count == 0 {
        return Err("This PDF has no pages".into());
    }

    // Derive a 16-byte document /ID using MD5 over document length, sample bytes, and timestamp.
    let mut id_seed = Vec::with_capacity(300);
    id_seed.extend_from_slice(&(pdf_bytes.len() as u64).to_le_bytes());
    id_seed.extend_from_slice(&(page_count as u64).to_le_bytes());
    let now_nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    id_seed.extend_from_slice(&now_nanos.to_le_bytes());
    id_seed.extend_from_slice(&pdf_bytes[..pdf_bytes.len().min(256)]);
    let file_id = md5(&id_seed);

    let p_flags: i32 = -3904;
    let o_entry = compute_o_r3(user_pw.as_bytes(), owner_pw.as_bytes());
    let file_key = compute_file_key_r3(user_pw.as_bytes(), &o_entry, p_flags, &file_id);
    let u_entry = compute_u_r3(&file_key, &file_id);

    let mut f = Cursor::new(Vec::with_capacity(pdf_bytes.len() + 2048));
    let io_err = |e: std::io::Error| e.to_string();
    f.write_all(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n").map_err(io_err)?;

    // 1 = Catalog, 2 = Pages, 3..3+page_count = Page objects, then referenced objects, then Encrypt dict.
    let mut next_id = 3 + page_count as u32;
    let mut ids: HashMap<u32, u32> = HashMap::new();
    for (i, &(orig_id, _)) in pdf.pages.iter().enumerate() {
        ids.entry(orig_id).or_insert(3 + i as u32);
    }

    let mut places: HashMap<u32, u64> = HashMap::new();
    let mut todo: VecDeque<(u32, u32)> = VecDeque::new();
    let mut b: Vec<u8> = Vec::new();

    for (i, (_, page_dict)) in pdf.pages.iter().enumerate() {
        let id = 3 + i as u32;
        b.clear();
        b.extend_from_slice(format!("{id} 0 obj\n<< /Parent 2 0 R").as_bytes());
        for (k, v) in page_dict {
            b.extend_from_slice(b" /");
            b.extend_from_slice(k);
            b.push(b' ');
            put_encrypted(&mut b, v, &pdf, id, &file_key, &mut ids, &mut next_id, &mut todo);
        }
        b.extend_from_slice(b" >>\nendobj\n");
        places.insert(id, f.stream_position().map_err(io_err)?);
        f.write_all(&b).map_err(io_err)?;
    }

    // Preserve catalog extras (/OCProperties, /Outlines) with encrypted strings.
    let mut catalog_extras = Vec::new();
    if let Some(cat) = pdf.objs.get(&pdf.root) {
        if let Some(oc) = cat.get("OCProperties") {
            catalog_extras.extend_from_slice(b" /OCProperties ");
            put_encrypted(&mut catalog_extras, oc, &pdf, 1, &file_key, &mut ids, &mut next_id, &mut todo);
        }
        if let Some(ol) = cat.get("Outlines") {
            catalog_extras.extend_from_slice(b" /Outlines ");
            put_encrypted(&mut catalog_extras, ol, &pdf, 1, &file_key, &mut ids, &mut next_id, &mut todo);
        }
    }

    while let Some((orig_n, id)) = todo.pop_front() {
        b.clear();
        b.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        match pdf.objs.get(&orig_n) {
            Some(Obj::Stream(dict, s, e)) => {
                let mut encrypted_stream = pdf.data[*s..*e].to_vec();
                let key = object_key_128(&file_key, id, 0);
                rc4_xor(&key, &mut encrypted_stream);
                b.extend_from_slice(format!("<< /Length {}", encrypted_stream.len()).as_bytes());
                for (k, v) in dict.iter().filter(|(k, _)| k != b"Length") {
                    b.extend_from_slice(b" /");
                    b.extend_from_slice(k);
                    b.push(b' ');
                    put_encrypted(&mut b, v, &pdf, id, &file_key, &mut ids, &mut next_id, &mut todo);
                }
                b.extend_from_slice(b" >>\nstream\n");
                b.extend_from_slice(&encrypted_stream);
                b.extend_from_slice(b"\nendstream");
            }
            Some(o) => put_encrypted(&mut b, o, &pdf, id, &file_key, &mut ids, &mut next_id, &mut todo),
            None => b.extend_from_slice(b"null"),
        }
        b.extend_from_slice(b"\nendobj\n");
        places.insert(id, f.stream_position().map_err(io_err)?);
        f.write_all(&b).map_err(io_err)?;
    }

    // Write /Pages (2) and /Catalog (1)
    places.insert(2, f.stream_position().map_err(io_err)?);
    let kids: String = (0..page_count).map(|i| format!("{} 0 R ", 3 + i)).collect();
    write!(f, "2 0 obj\n<< /Type /Pages /Count {page_count} /Kids [ {kids}] >>\nendobj\n").map_err(io_err)?;

    places.insert(1, f.stream_position().map_err(io_err)?);
    f.write_all(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R").map_err(io_err)?;
    f.write_all(&catalog_extras).map_err(io_err)?;
    f.write_all(b" >>\nendobj\n").map_err(io_err)?;

    // Write unencrypted /Encrypt dictionary object
    let enc_id = next_id;
    next_id += 1;
    places.insert(enc_id, f.stream_position().map_err(io_err)?);
    write!(
        f,
        "{enc_id} 0 obj\n<< /Filter /Standard /V 2 /R 3 /Length 128 /P {p_flags} /O {} /U {} >>\nendobj\n",
        hex_string(&o_entry),
        hex_string(&u_entry),
    )
    .map_err(io_err)?;

    let table = f.stream_position().map_err(io_err)?;
    write!(f, "xref\n0 {next_id}\n0000000000 65535 f \n").map_err(io_err)?;
    for id in 1..next_id {
        write!(f, "{:010} 00000 n \n", places.get(&id).copied().unwrap_or(0)).map_err(io_err)?;
    }
    let id_hex = hex_string(&file_id);
    write!(
        f,
        "trailer\n<< /Size {next_id} /Root 1 0 R /Encrypt {enc_id} 0 R /ID [ {id_hex} {id_hex} ] >>\nstartxref\n{table}\n%%EOF\n"
    )
    .map_err(io_err)?;
    Ok(f.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn minimal_two_page_pdf_with_outline() -> Vec<u8> {
        let s = concat!(
            "%PDF-1.4\n",
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R >>\nendobj\n",
            "2 0 obj\n<< /Type /Pages /Count 2 /Kids [ 3 0 R 4 0 R ] >>\nendobj\n",
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Rotate 90 /Contents 8 0 R >>\nendobj\n",
            "4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 8 0 R >>\nendobj\n",
            "5 0 obj\n<< /Type /Outlines /First 6 0 R /Last 6 0 R >>\nendobj\n",
            "6 0 obj\n<< /Title (Chapter \\(1\\)) /Parent 5 0 R /Dest [ 3 0 R /Fit ] /First 7 0 R /Last 7 0 R >>\nendobj\n",
            "7 0 obj\n<< /Title <FEFF00530065006300200032> /Parent 6 0 R /A << /S /GoTo /D [ 4 0 R /Fit ] >> >>\nendobj\n",
            "8 0 obj\n<< /Length 2 >>\nstream\nBT\nendstream\nendobj\n",
            "trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n"
        );
        s.as_bytes().to_vec()
    }

    #[test]
    fn md5_rfc1321_vectors() {
        assert_eq!(to_hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(to_hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(to_hex(&md5(b"message digest")), "f96b697d7cb7938d525a2f31aaf161d0");
    }

    #[test]
    fn rc4_standard_vector() {
        let mut buf = b"Plaintext".to_vec();
        rc4_xor(b"Key", &mut buf);
        assert_eq!(to_hex(&buf), "bbf316e8d940af0ad3");
        // Self-inverse check
        rc4_xor(b"Key", &mut buf);
        assert_eq!(buf, b"Plaintext");
    }

    #[test]
    fn outline_extracts_literal_and_utf16be_and_goto() {
        let pdf = Pdf::read(minimal_two_page_pdf_with_outline()).expect("parse sample pdf");
        let toc = extract_outline(&pdf);
        assert_eq!(
            toc,
            vec![
                OutlineEntry { title: "Chapter (1)".into(), page: 0, depth: 0 },
                OutlineEntry { title: "Sec 2".into(), page: 1, depth: 1 },
            ]
        );
    }

    #[test]
    fn write_with_ops_reorders_and_rotates_mod_360() {
        let pdf = Pdf::read(minimal_two_page_pdf_with_outline()).expect("parse sample pdf");
        let mut cur = Cursor::new(Vec::new());
        let specs = [
            PageSpec { file: 0, page: 1, rotate_delta: 270 },
            PageSpec { file: 0, page: 0, rotate_delta: 90 }, // 90 + 90 = 180
        ];
        write_with_ops_to(&[pdf], &specs, &mut cur).expect("write_with_ops_to");
        let out_pdf = Pdf::read(cur.into_inner()).expect("re-parse output");
        assert_eq!(out_pdf.count(), 2);
        let r0 = find(&out_pdf.pages[0].1, "Rotate").and_then(Obj::signed_number);
        let r1 = find(&out_pdf.pages[1].1, "Rotate").and_then(Obj::signed_number);
        assert_eq!(r0, Some(270));
        assert_eq!(r1, Some(180));
    }

    #[test]
    fn encrypt_pdf_rc4_128_emits_valid_v2_r3_structure() {
        let raw = minimal_two_page_pdf_with_outline();
        let enc = encrypt_pdf_rc4_128(&raw, "secret123", "owner456").expect("encrypt pdf");
        let text = String::from_utf8_lossy(&enc);
        assert!(text.contains("/Filter /Standard"));
        assert!(text.contains("/V 2 /R 3 /Length 128 /P -3904"));
        assert!(text.contains("/Encrypt "));
        assert!(text.contains("/ID [ <"));
        // Pdf::read must detect encrypted trailer and refuse unencrypted copy
        assert_eq!(Pdf::read(enc).err().as_deref(), Some("encrypted"));
    }
}
