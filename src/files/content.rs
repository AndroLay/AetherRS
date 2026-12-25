//! Finding words inside files, without the Windows Search service.
//!
//! Windows reads plain text, web pages and PDF files itself during a search, but skips every type that has no
//! reader installed: Word, Excel and PowerPoint files, Markdown, code, JSON, logs. This module reads those.
//! Files that exist only in the cloud are skipped, because reading them would download them.

use std::collections::VecDeque;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

/// Larger files are skipped, as are results beyond `MAX_HITS`.
const MAX_FILE: u64 = 32 << 20;
pub const MAX_HITS: usize = 500;
/// Upper limit for the unpacked text of one document part.
const MAX_PART: usize = 48 << 20;

const DIRECTORY: u32 = 0x10;
const REPARSE: u32 = 0x400;
/// OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS.
const CLOUD_ONLY: u32 = 0x1000 | 0x4_0000 | 0x40_0000;

/// The words after `content:` in a search, and the rest of the search without them.
pub fn split_query(text: &str) -> Option<(String, String)> {
    let low = text.to_ascii_lowercase();
    let at = low.match_indices("content:").map(|m| m.0).find(|&i| i == 0 || text.as_bytes()[i - 1] == b' ')?;
    let after = &text[at + 8..];
    let (needle, rest) = match after.strip_prefix('"') {
        Some(q) => q.split_once('"').unwrap_or((q, "")),
        None => after.split_once(' ').unwrap_or((after, "")),
    };
    let needle = needle.trim();
    if needle.is_empty() {
        return None;
    }
    let rest = format!("{} {}", text[..at].trim(), rest.trim());
    Some((needle.to_string(), rest.trim().to_string()))
}

#[derive(Default)]
pub struct Found {
    pub paths: Vec<String>,
    /// Files left alone because they are only in the cloud.
    pub cloud: usize,
    /// More than `MAX_HITS` files matched.
    pub more: bool,
}

/// Every file below `root` whose text contains `needle`, ignoring case. Blocks: call it from a worker thread.
pub fn find(root: &Path, needle: &str, stop: &AtomicBool) -> Found {
    let needle = needle.to_lowercase();
    let root = &long_path(root);
    let mut files: Vec<PathBuf> = Vec::new();
    let mut cloud = 0;
    let mut dirs = VecDeque::from([root.to_path_buf()]);
    while let Some(d) = dirs.pop_front() {
        if stop.load(Ordering::Relaxed) {
            return Found::default();
        }
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            let a = m.file_attributes();
            if a & DIRECTORY != 0 {
                // Links could lead in circles; .git holds packed data only.
                if a & REPARSE == 0 || a & CLOUD_ONLY != 0 {
                    if e.file_name() != ".git" {
                        dirs.push_back(e.path());
                    }
                }
            } else if a & CLOUD_ONLY != 0 {
                cloud += 1;
            } else if m.len() > 0 && m.len() <= MAX_FILE && !known_binary(&e.path()) {
                files.push(e.path());
            }
        }
    }
    let next = AtomicUsize::new(0);
    let hits: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let full = AtomicBool::new(false);
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                while !stop.load(Ordering::Relaxed) && !full.load(Ordering::Relaxed) {
                    let Some(p) = files.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
                    if file_has(p, &needle) {
                        let mut h = hits.lock().unwrap_or_else(|e| e.into_inner());
                        if h.len() == MAX_HITS {
                            full.store(true, Ordering::Relaxed);
                        } else {
                            h.push(p.to_string_lossy().into_owned());
                        }
                    }
                }
            });
        }
    });
    let mut paths = hits.into_inner().unwrap_or_else(|e| e.into_inner());
    paths.sort();
    Found { paths, cloud, more: full.into_inner() }
}

/// `C:\Users\RUNNER~1` in full, the way Windows names the files it lists.
fn long_path(p: &Path) -> PathBuf {
    use windows::Win32::Storage::FileSystem::GetLongPathNameW;
    let w = windows::core::HSTRING::from(p.as_os_str());
    let mut b = vec![0u16; 1024];
    // SAFETY: both buffers live for the call; the length is checked.
    let n = unsafe { GetLongPathNameW(&w, Some(&mut b)) } as usize;
    if n == 0 || n >= b.len() { p.to_path_buf() } else { PathBuf::from(String::from_utf16_lossy(&b[..n])) }
}

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Types that never hold readable text, so they aren't opened at all.
pub(crate) fn known_binary(p: &Path) -> bool {
    const SKIP: &str = " exe dll sys lib obj o pdb rlib rmeta msi cab iso img vhd vhdx vmdk zip 7z rar gz xz bz2 zst tar jar apk \
        jpg jpeg jfif png gif bmp webp heic heif avif tif tiff ico psd raw cr2 nef arw \
        mp3 flac wav ogg m4a aac opus wma mp4 mkv avi mov webm wmv m4v flv \
        ttf otf woff woff2 db sqlite wasm bin dat pak pdf ";
    let e = ext_of(p);
    !e.is_empty() && SKIP.contains(&format!(" {e} "))
}

pub(crate) fn file_has(p: &Path, needle: &str) -> bool {
    if known_binary(p) {
        return false;
    }
    if let Ok(md) = std::fs::metadata(p) {
        use std::os::windows::fs::MetadataExt;
        if md.is_dir() || md.len() == 0 || md.len() > MAX_FILE || (md.file_attributes() & CLOUD_ONLY) != 0 {
            return false;
        }
    }
    let e = ext_of(p);
    let parts: fn(&str) -> bool = match e.as_str() {
        "docx" | "docm" | "dotx" => |n| n.starts_with("word/") && n.ends_with(".xml") && !n.contains("/theme/") && !n.contains("tyles"),
        "xlsx" | "xlsm" => |n| n == "xl/sharedStrings.xml" || n.starts_with("xl/worksheets/sheet"),
        "pptx" | "pptm" => |n| n.starts_with("ppt/slides/slide") || n.starts_with("ppt/notesSlides/notes"),
        "odt" | "ods" | "odp" => |n| n == "content.xml",
        "epub" => |n| n.ends_with(".xhtml") || n.ends_with(".html") || n.ends_with(".htm"),
        _ => return std::fs::read(p).is_ok_and(|b| text_has(&b, needle)),
    };
    let Ok(b) = std::fs::read(p) else { return false };
    zip_entries(&b).iter().filter(|z| parts(&z.name)).any(|z| {
        z.unpack(&b).is_some_and(|x| xml_text(&String::from_utf8_lossy(&x)).to_lowercase().contains(needle))
    })
}

/// `needle` must be lower case. False for binary data.
pub fn text_has(b: &[u8], needle: &str) -> bool {
    let wide = |big: bool| {
        let u: Vec<u16> = b[2..].chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&u).to_lowercase().contains(needle)
    };
    if b.starts_with(&[0xFF, 0xFE]) {
        return wide(false);
    }
    if b.starts_with(&[0xFE, 0xFF]) {
        return wide(true);
    }
    if b[..b.len().min(8192)].contains(&0) {
        return false;
    }
    match std::str::from_utf8(b) {
        Ok(s) => s.to_lowercase().contains(needle),
        // Older files in a Windows code page: Western letters match, which covers nearly all of them.
        Err(_) => b.iter().map(|&c| c as char).collect::<String>().to_lowercase().contains(needle),
    }
}

/// The text of a document part: tags removed, paragraphs and cells kept apart.
pub fn xml_text(x: &str) -> String {
    let mut out = String::with_capacity(x.len() / 2);
    let mut rest = x;
    while let Some(i) = rest.find('<') {
        unescape(&rest[..i], &mut out);
        let Some(j) = rest[i..].find('>') else { return out };
        let tag = &rest[i + 1..i + j];
        let name = tag.trim_start_matches('/').split([' ', '/']).next().unwrap_or("");
        if matches!(name, "w:p" | "a:p" | "si" | "c" | "row" | "p" | "div" | "br" | "w:br" | "w:tab" | "text:p" | "text:h" | "table:table-cell" | "li" | "h1" | "h2" | "h3") {
            out.push(if name == "w:tab" { ' ' } else { '\n' });
        }
        rest = &rest[i + j + 1..];
    }
    unescape(rest, &mut out);
    out
}

fn unescape(s: &str, out: &mut String) {
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(12).find(|c| c.1 == ';').map(|c| c.0);
        let c = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            n => {
                let n = n.strip_prefix('#')?;
                let v = match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok()?,
                    None => n.parse().ok()?,
                };
                char::from_u32(v)
            }
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
}

// ---------------------------------------------------------------- zip

struct Entry {
    name: String,
    method: u16,
    packed: usize,
    size: usize,
    at: usize,
}

fn u16_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize)
}

fn u32_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}

fn zip_entries(b: &[u8]) -> Vec<Entry> {
    let read = || -> Option<Vec<Entry>> {
        // The directory is at the end, before a comment of at most 64 KB.
        let from = b.len().saturating_sub(66_000);
        let end = (from..b.len().checked_sub(21)?).rev().find(|&i| b[i..].starts_with(b"PK\x05\x06"))?;
        let (n, mut at) = (u16_at(b, end + 10)?, u32_at(b, end + 16)?);
        let mut out = Vec::new();
        for _ in 0..n {
            if !b.get(at..)?.starts_with(b"PK\x01\x02") {
                break;
            }
            let name_len = u16_at(b, at + 28)?;
            out.push(Entry {
                method: u16_at(b, at + 10)? as u16,
                packed: u32_at(b, at + 20)?,
                size: u32_at(b, at + 24)?,
                at: u32_at(b, at + 42)?,
                name: String::from_utf8_lossy(b.get(at + 46..at + 46 + name_len)?).into_owned(),
            });
            at += 46 + name_len + u16_at(b, at + 30)? + u16_at(b, at + 32)?;
        }
        Some(out)
    };
    read().unwrap_or_default()
}

/// The files in a ZIP: the name, and a function that unpacks it.
pub fn unzip(b: &[u8]) -> impl Iterator<Item = (String, impl FnOnce() -> Option<Vec<u8>> + '_)> + '_ {
    zip_entries(b).into_iter().map(move |e| (e.name.clone(), move || e.unpack(b)))
}

impl Entry {
    fn unpack(&self, b: &[u8]) -> Option<Vec<u8>> {
        if !b.get(self.at..)?.starts_with(b"PK\x03\x04") || self.size > MAX_PART {
            return None;
        }
        let from = self.at + 30 + u16_at(b, self.at + 26)? + u16_at(b, self.at + 28)?;
        let data = b.get(from..from.checked_add(self.packed)?)?;
        match self.method {
            0 => Some(data.to_vec()),
            8 => inflate(data, MAX_PART),
            _ => None,
        }
    }
}

struct Bits<'a> {
    b: &'a [u8],
    at: usize,
    hold: u32,
    n: u32,
}

impl Bits<'_> {
    fn get(&mut self, want: u32) -> Option<u32> {
        while self.n < want {
            self.hold |= (*self.b.get(self.at)? as u32) << self.n;
            self.at += 1;
            self.n += 8;
        }
        let v = self.hold & ((1u32 << want) - 1);
        self.hold >>= want;
        self.n -= want;
        Some(v)
    }
}

/// Canonical Huffman code: how many codes there are of each length, and the symbols in code order.
struct Huff {
    count: [u16; 16],
    symbol: Vec<u16>,
}

impl Huff {
    fn new(lengths: &[u8]) -> Option<Huff> {
        let mut count = [0u16; 16];
        for &l in lengths {
            count[l as usize] += 1;
        }
        count[0] = 0;
        let mut left = 1i32;
        let mut offs = [0usize; 16];
        for i in 1..16 {
            left = left * 2 - count[i] as i32;
            if left < 0 {
                return None;
            }
            offs[i] = offs[i - 1] + count[i - 1] as usize;
        }
        let mut symbol = vec![0u16; lengths.len()];
        for (s, &l) in lengths.iter().enumerate().filter(|x| *x.1 != 0) {
            symbol[offs[l as usize]] = s as u16;
            offs[l as usize] += 1;
        }
        Some(Huff { count, symbol })
    }

    fn read(&self, r: &mut Bits) -> Option<usize> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= r.get(1)? as i32;
            let n = self.count[len] as i32;
            if code - n < first {
                return Some(self.symbol[(index + code - first) as usize] as usize);
            }
            index += n;
            first = (first + n) << 1;
            code <<= 1;
        }
        None
    }
}

/// Unpack DEFLATE data (RFC 1951), at most `limit` bytes. None when it is damaged.
pub fn inflate(data: &[u8], limit: usize) -> Option<Vec<u8>> {
    const LEN: [(u16, u32); 29] = [
        (3, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 0), (9, 0), (10, 0), (11, 1), (13, 1), (15, 1), (17, 1), (19, 2), (23, 2), (27, 2),
        (31, 2), (35, 3), (43, 3), (51, 3), (59, 3), (67, 4), (83, 4), (99, 4), (115, 4), (131, 5), (163, 5), (195, 5), (227, 5), (258, 0),
    ];
    const DIST: [(u16, u32); 30] = [
        (1, 0), (2, 0), (3, 0), (4, 0), (5, 1), (7, 1), (9, 2), (13, 2), (17, 3), (25, 3), (33, 4), (49, 4), (65, 5), (97, 5), (129, 6),
        (193, 6), (257, 7), (385, 7), (513, 8), (769, 8), (1025, 9), (1537, 9), (2049, 10), (3073, 10), (4097, 11), (6145, 11), (8193, 12),
        (12289, 12), (16385, 13), (24577, 13),
    ];
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let mut r = Bits { b: data, at: 0, hold: 0, n: 0 };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = r.get(1)? == 1;
        let (lit, dist) = match r.get(2)? {
            0 => {
                (r.hold, r.n) = (0, 0);
                let n = u16_at(data, r.at)?;
                out.extend_from_slice(data.get(r.at + 4..r.at + 4 + n)?);
                r.at += 4 + n;
                if out.len() > limit {
                    return None;
                }
                if last {
                    return Some(out);
                }
                continue;
            }
            1 => {
                let mut l = [8u8; 288];
                l[144..256].fill(9);
                l[256..280].fill(7);
                (Huff::new(&l)?, Huff::new(&[5; 30])?)
            }
            2 => {
                let (nl, nd, nc) = (r.get(5)? as usize + 257, r.get(5)? as usize + 1, r.get(4)? as usize + 4);
                let mut cl = [0u8; 19];
                for &i in &ORDER[..nc] {
                    cl[i] = r.get(3)? as u8;
                }
                let codes = Huff::new(&cl)?;
                let mut l: Vec<u8> = Vec::with_capacity(nl + nd);
                while l.len() < nl + nd {
                    let (v, n) = match codes.read(&mut r)? {
                        16 => (*l.last()?, 3 + r.get(2)?),
                        17 => (0, 3 + r.get(3)?),
                        18 => (0, 11 + r.get(7)?),
                        s => (s as u8, 1),
                    };
                    l.extend(std::iter::repeat_n(v, n as usize));
                }
                if l.len() != nl + nd {
                    return None;
                }
                (Huff::new(&l[..nl])?, Huff::new(&l[nl..])?)
            }
            _ => return None,
        };
        loop {
            let s = lit.read(&mut r)?;
            if s < 256 {
                out.push(s as u8);
            } else if s == 256 {
                break;
            } else {
                let (base, extra) = *LEN.get(s - 257)?;
                let n = base as usize + r.get(extra)? as usize;
                let (base, extra) = *DIST.get(dist.read(&mut r)?)?;
                let from = out.len().checked_sub(base as usize + r.get(extra)? as usize)?;
                for i in from..from + n {
                    out.push(out[i]);
                }
            }
            if out.len() > limit {
                return None;
            }
        }
        if last {
            return Some(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_is_split() {
        let s = |t: &str| split_query(t);
        assert_eq!(s("content:\"two words\" kind:document"), Some(("two words".into(), "kind:document".into())));
        assert_eq!(s("size:>1MB content:zebra date:today"), Some(("zebra".into(), "size:>1MB date:today".into())));
        assert_eq!(s("content:\"open"), Some(("open".into(), "".into())));
        assert_eq!(s("content:"), None);
        assert_eq!(s("report"), None);
        assert_eq!(s("mycontent:x"), None);
    }

    #[test]
    fn document_text() {
        assert_eq!(xml_text("<w:p><w:r><w:t>ze</w:t></w:r><w:r><w:t>bra &amp; co</w:t></w:r></w:p>").trim(), "zebra & co");
        assert_eq!(xml_text("a &#233; &#x41; &bogus; b"), "a é A &bogus; b");
        assert!(text_has(b"\xFF\xFEZ\0e\0b\0", "zeb"));
        assert!(!text_has(b"ze\0bra zebra", "zebra"));
        assert!(text_has("Crème BRÛLÉE".as_bytes(), "brûlée"));
    }

    #[test]
    fn damaged_data_is_refused() {
        assert_eq!(inflate(&[0x07], 10), None);
        assert_eq!(inflate(&[], 10), None);
        // Stored block "hi".
        assert_eq!(inflate(&[1, 2, 0, 0xFD, 0xFF, b'h', b'i'], 10).as_deref(), Some(&b"hi"[..]));
        for n in 0..64u8 {
            let _ = inflate(&[n.wrapping_mul(37) | 5, n, 0xA5, n ^ 0x5A, 0xFF, 1, 2, 3], 1 << 16);
        }
        assert!(zip_entries(b"PK\x05\x06").is_empty());
    }
}
