//! PDF files: look at them, search, print, take pages out, and join files. Pages are drawn by `Windows.Data.Pdf`.
//! Taking out and joining copies the pages as they are (`pdfcopy`); only where that is not possible they become
//! pictures, and the user is told.

use std::collections::HashMap;
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows::core::HSTRING;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::UI::Color as UiColor;
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

use super::img::{self, BgraImage};
use super::pdfcopy;

/// Serializes `Windows.Data.Pdf` rendering across background workers (pages, thumbnails, OCR)
/// to avoid WinRT/Direct2D resource contention that can produce blank white pages.
static PDF_RENDER_LOCK: Mutex<()> = Mutex::new(());

struct RoInitGuard(bool);

impl RoInitGuard {
    fn enter() -> Self {
        // SAFETY: initialize WinRT MTA on worker threads; paired with RoUninitialize only on Ok.
        let ok = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
        Self(ok)
    }
}

impl Drop for RoInitGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful RoInitialize in `enter`.
            unsafe { RoUninitialize() };
        }
    }
}

fn is_blank_white(im: &BgraImage) -> bool {
    if im.px.is_empty() {
        return true;
    }
    im.px.iter().all(|&c| {
        let r = (c >> 16) & 0xFF;
        let g = (c >> 8) & 0xFF;
        let b = c & 0xFF;
        r >= 252 && g >= 252 && b >= 252
    })
}

fn read_stream_bgra(stream: &InMemoryRandomAccessStream, page_idx: u32) -> Result<BgraImage, String> {
    let failed = |_: windows::core::Error| format!("Page {} could not be drawn", page_idx + 1);
    let size = stream.Size().map_err(failed)? as u32;
    if size == 0 {
        return Err(format!("Page {} produced an empty image", page_idx + 1));
    }
    stream.Seek(0).map_err(failed)?;
    let reader = DataReader::CreateDataReader(stream).map_err(failed)?;
    reader.LoadAsync(size).and_then(|a| a.get()).map_err(failed)?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes).map_err(failed)?;
    img::decode_bytes_bgra(&bytes)
}

#[derive(Clone, Debug)]
pub struct PdfMeta {
    pub path: PathBuf,
    pub page_count: u32,
    pub password: Option<String>,
    /// Page dimensions in points (at 72 DPI, or 1/96 in DIPs), one entry per page.
    pub page_sizes: Vec<(f32, f32)>,
}

/// One recognized word with normalized `[0.0, 1.0]` bounding box on the unrotated page.
#[derive(Clone, Debug)]
pub struct NormWord {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub line: u32,
}

/// Map an unrotated normalized word rect `[0,1]` to a clockwise-rotated page (`rot` in `0..=3`).
pub fn map_word_rect(word: &NormWord, rot: u8) -> (f32, f32, f32, f32) {
    match rot % 4 {
        1 => (1.0 - (word.y + word.h), word.x, word.h, word.w),
        2 => (1.0 - (word.x + word.w), 1.0 - (word.y + word.h), word.w, word.h),
        3 => (word.y, 1.0 - (word.x + word.w), word.h, word.w),
        _ => (word.x, word.y, word.w, word.h),
    }
}

fn no_cjk_space(c: char) -> bool {
    matches!(
        c as u32,
        0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF
    )
}

/// Join normalized words into CRLF lines in reading order.
pub fn join_words(words: &[NormWord]) -> String {
    let mut out = String::new();
    let mut prev: Option<&NormWord> = None;
    for w in words {
        if let Some(p) = prev {
            if p.line != w.line {
                out.push_str("\r\n");
            } else if !(p.text.ends_with(no_cjk_space) && w.text.starts_with(no_cjk_space)) {
                out.push(' ');
            }
        }
        out.push_str(&w.text);
        prev = Some(w);
    }
    out
}

/// Run offline Windows OCR on a page image and return normalized word bounding boxes.
pub fn ocr_words(im: &BgraImage) -> Result<Vec<NormWord>, String> {
    let raw = aether_ocr::read(&im.px, im.w, im.h)?;
    let iw = im.w.max(1) as f32;
    let ih = im.h.max(1) as f32;
    Ok(raw
        .into_iter()
        .map(|w| NormWord {
            text: w.text,
            x: (w.x / iw).clamp(0.0, 1.0),
            y: (w.y / ih).clamp(0.0, 1.0),
            w: (w.w / iw).clamp(0.0, 1.0),
            h: (w.h / ih).clamp(0.0, 1.0),
            line: w.line,
        })
        .collect())
}

/// Find word index ranges matching `query` (case-insensitive, supports multi-word phrases).
pub fn find_word_matches(words: &[NormWord], query: &str) -> Vec<std::ops::Range<usize>> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|s| s.to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if tokens.is_empty() || words.is_empty() {
        return Vec::new();
    }
    let lowered: Vec<String> = words.iter().map(|w| w.text.to_lowercase()).collect();
    let mut hits = Vec::new();
    if tokens.len() == 1 {
        let q = &tokens[0];
        for (i, wl) in lowered.iter().enumerate() {
            if wl.contains(q) {
                hits.push(i..i + 1);
            }
        }
        return hits;
    }
    let tlen = tokens.len();
    if lowered.len() < tlen {
        return hits;
    }
    let mut i = 0;
    while i + tlen <= lowered.len() {
        let ok = tokens.iter().enumerate().all(|(k, tk)| {
            if k == 0 {
                lowered[i].ends_with(tk) || lowered[i].contains(tk)
            } else if k + 1 == tlen {
                lowered[i + k].starts_with(tk) || lowered[i + k].contains(tk)
            } else {
                lowered[i + k] == *tk || lowered[i + k].contains(tk)
            }
        });
        if ok {
            hits.push(i..i + tlen);
            i += tlen;
        } else {
            i += 1;
        }
    }
    hits
}

/// Build search hits (with snippets and exact word ranges) from a page's normalized words.
pub fn build_page_hits(page_index: u32, words: &[NormWord], query: &str) -> Vec<PdfSearchHit> {
    let ranges = find_word_matches(words, query);
    ranges
        .into_iter()
        .map(|range| {
            let ctx_lo = range.start.saturating_sub(4);
            let ctx_hi = (range.end + 6).min(words.len());
            let snippet = words[ctx_lo..ctx_hi]
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            PdfSearchHit { page_index, word_start: range.start, word_end: range.end, snippet }
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct PdfSearchHit {
    pub page_index: u32,
    pub word_start: usize,
    pub word_end: usize,
    pub snippet: String,
}

/// The answer for a file that wants a password, or got a wrong one. Never shown.
pub const PASSWORD: &str = "\u{1}password";
const WRONG_PASSWORD: i32 = 0x8007_052Bu32 as i32;

fn open_pdf_doc(path: &Path, password: Option<&str>) -> Result<PdfDocument, String> {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    // Windows does not take the long form of a path here.
    let raw = abs.to_string_lossy();
    let clean = match raw.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string(),
    };
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(clean)).and_then(|a| a.get()).map_err(|_| "The PDF file could not be opened".to_string())?;
    let doc = match password {
        Some(p) => PdfDocument::LoadFromFileWithPasswordAsync(&file, &HSTRING::from(p)),
        None => PdfDocument::LoadFromFileAsync(&file),
    };
    doc.and_then(|a| a.get()).map_err(|e| if e.code().0 == WRONG_PASSWORD { PASSWORD.into() } else { "This is not a PDF file, or it is damaged".into() })
}

pub fn inspect_pdf(path: &Path, password: Option<&str>) -> Result<PdfMeta, String> {
    let _ro = RoInitGuard::enter();
    let doc = open_pdf_doc(path, password)?;
    let page_count = doc.PageCount().map_err(|e| e.to_string())?;
    if page_count == 0 {
        return Err("This PDF has no pages".into());
    }
    let mut page_sizes = Vec::with_capacity(page_count.min(2000) as usize);
    for idx in 0..page_count {
        let size = doc
            .GetPage(idx)
            .and_then(|p| {
                let sz = p.Size();
                let _ = p.Close();
                sz
            })
            .map(|sz| (sz.Width.max(100.0) * 0.75, sz.Height.max(100.0) * 0.75))
            .unwrap_or((595.0, 842.0));
        page_sizes.push(size);
    }
    Ok(PdfMeta { path: path.to_path_buf(), page_count, password: password.map(str::to_string), page_sizes })
}

/// Draw one page (the first is 0), `target_width` pixels wide.
pub fn render_pdf_page(m: &PdfMeta, page_idx: u32, target_width: u32) -> Result<BgraImage, String> {
    let _ro = RoInitGuard::enter();
    render_doc_page(&open_pdf_doc(&m.path, m.password.as_deref())?, page_idx, target_width).map(|p| p.0)
}

/// Open the PDF once and render several `(page_idx, target_width)` pairs, stopping early if `stop` is set.
pub fn render_pages_batch(
    m: &PdfMeta,
    requests: &[(u32, u32)],
    stop: &std::sync::atomic::AtomicBool,
    on_done: impl Fn(u32, u32, Result<BgraImage, String>),
) {
    let _ro = RoInitGuard::enter();
    let doc = match open_pdf_doc(&m.path, m.password.as_deref()) {
        Ok(d) => d,
        Err(e) => {
            if let Some(&(pg, tw)) = requests.first() {
                on_done(pg, tw, Err(e));
            }
            return;
        }
    };
    for &(pg, tw) in requests {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        let res = render_doc_page(&doc, pg, tw).map(|p| p.0);
        on_done(pg, tw, res);
    }
}

/// The picture, and the size of the page in points.
fn render_doc_page(doc: &PdfDocument, page_idx: u32, target_width: u32) -> Result<(BgraImage, f64, f64), String> {
    let _lock = PDF_RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let failed = |_: windows::core::Error| format!("Page {} could not be drawn", page_idx + 1);
    let page = doc.GetPage(page_idx).map_err(failed)?;
    let _ = page.PreparePageAsync().and_then(|a| a.get());
    let sz = page.Size().map_err(failed)?;
    let (pw, ph) = (f64::from(sz.Width.max(1.0)), f64::from(sz.Height.max(1.0)));
    // Within what a picture may have, and never out of shape.
    let k = (f64::from(target_width.clamp(240, 5000)) / pw).min(5000.0 / pw).min(7000.0 / ph);
    let opts = PdfPageRenderOptions::new().map_err(failed)?;
    opts.SetDestinationWidth((pw * k).round().max(1.0) as u32).map_err(failed)?;
    opts.SetDestinationHeight((ph * k).round().max(1.0) as u32).map_err(failed)?;
    let _ = opts.SetBackgroundColor(UiColor { A: 255, R: 255, G: 255, B: 255 });
    let _ = opts.SetIsIgnoringHighContrast(true);
    let stream = InMemoryRandomAccessStream::new().map_err(failed)?;
    let rendered = page.RenderWithOptionsToStreamAsync(&stream, &opts).and_then(|a| a.get());
    let mut img = match rendered {
        Ok(()) => read_stream_bgra(&stream, page_idx),
        Err(e) => Err(failed(e)),
    };
    // Fallback: some PDFs with non-standard CropBox/rotation or transparency render blank white
    // under RenderWithOptionsToStreamAsync; retry once with default RenderToStreamAsync.
    if img.as_ref().is_err() || img.as_ref().is_ok_and(is_blank_white) {
        if let Ok(fb_stream) = InMemoryRandomAccessStream::new() {
            if page.RenderToStreamAsync(&fb_stream).and_then(|a| a.get()).is_ok() {
                if let Ok(fb_img) = read_stream_bgra(&fb_stream, page_idx) {
                    if img.is_err() || !is_blank_white(&fb_img) {
                        img = Ok(fb_img);
                    }
                }
            }
        }
    }
    let _ = page.Close();
    // A page is measured in 1/96 inch, a point is 1/72.
    Ok((img?, pw * 0.75, ph * 0.75))
}

/// Looks for words on every page using cached words first, then offline Windows OCR for uncached pages.
/// Opens the PDF once and streams newly indexed words back so text selection becomes instant too.
pub fn search_pdf_with_words(
    m: &PdfMeta,
    query: &str,
    cached: &HashMap<u32, Vec<NormWord>>,
    on: impl Fn(u32, Option<Vec<NormWord>>, Vec<PdfSearchHit>) -> bool,
) -> Result<(), String> {
    let _ro = RoInitGuard::enter();
    let q = query.trim();
    if q.is_empty() {
        return Ok(());
    }
    let mut doc: Option<PdfDocument> = None;
    for idx in 0..m.page_count {
        if let Some(words) = cached.get(&idx) {
            let hits = build_page_hits(idx, words, q);
            if !on(idx, None, hits) {
                break;
            }
            continue;
        }
        if doc.is_none() {
            doc = Some(open_pdf_doc(&m.path, m.password.as_deref())?);
        }
        let d = doc.as_ref().unwrap();
        let words = match render_doc_page(d, idx, 1400) {
            Ok((p, ..)) => ocr_words(&p)?,
            Err(_) => Vec::new(),
        };
        let hits = build_page_hits(idx, &words, q);
        if !on(idx, Some(words), hits) {
            break;
        }
    }
    Ok(())
}

/// Looks for words on every page with the text recognition of Windows, so scanned files can be searched too. `on`
/// hears about every page and says whether to go on.
pub fn search_pdf_pages(m: &PdfMeta, query: &str, on: impl Fn(u32, Option<PdfSearchHit>) -> bool) -> Result<(), String> {
    let empty = HashMap::new();
    search_pdf_with_words(m, query, &empty, |idx, _words, hits| on(idx, hits.into_iter().next()))
}

/// Print the chosen pages one after the other; only one is in memory at a time.
pub fn print(m: &PdfMeta, job: img::PrintJob, title: &str) -> Result<(), String> {
    let _ro = RoInitGuard::enter();
    let doc = open_pdf_doc(&m.path, m.password.as_deref())?;
    img::print_pages(job, title, m.page_count, |i, wide| render_doc_page(&doc, i, wide).map(|p| p.0))
}

/// "1-3, 5, 8-10" as pages, counted from 0.
pub fn parse_page_range(spec: &str, total_pages: u32) -> Result<Vec<u32>, String> {
    let mut out = Vec::new();
    for p in spec.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let (a, b) = p.split_once(['-', '\u{2013}']).unwrap_or((p, p));
        let n = |s: &str| s.trim().parse::<u32>().map_err(|_| "Write pages like this: 1-3, 5".to_string());
        let (a, b) = (n(a)?, n(b)?);
        if a == 0 || a > b || b > total_pages {
            return Err(format!("This PDF has pages 1 to {total_pages}"));
        }
        out.extend(a - 1..b);
    }
    if out.is_empty() {
        return Err("Write pages like this: 1-3, 5".into());
    }
    Ok(out)
}

pub fn write_error(e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(112 | 39) => "There is not enough free space there",
        Some(5) => "Windows does not allow writing there",
        Some(32 | 33) => "The file is open in another program",
        _ => "The file could not be saved there",
    }
    .into()
}

/// The new file appears only when it is complete; one with the same name stays until then.
fn safely(out: &Path, make: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let mut part = out.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let done = make(&part).and_then(|()| std::fs::rename(&part, out).map_err(|e| write_error(&e)));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

/// A PDF of pictures, one on each page, written page by page.
struct PictureFile {
    f: std::io::BufWriter<std::fs::File>,
    places: Vec<u64>,
    pages: Vec<usize>,
}

impl PictureFile {
    fn new(path: &Path) -> std::io::Result<PictureFile> {
        let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
        f.write_all(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n")?;
        // Object 1 is the catalog, 2 the list of pages; both are written last.
        Ok(PictureFile { f, places: vec![0; 3], pages: Vec::new() })
    }

    fn object(&mut self, head: &str, data: &[u8]) -> std::io::Result<usize> {
        let id = self.places.len();
        let at = self.f.stream_position()?;
        self.places.push(at);
        write!(self.f, "{id} 0 obj\n{head}\nstream\n")?;
        self.f.write_all(data)?;
        self.f.write_all(b"\nendstream\nendobj\n")?;
        Ok(id)
    }

    /// `wide` and `high` in points.
    fn add(&mut self, jpeg: &[u8], w: u32, h: u32, wide: f64, high: f64) -> std::io::Result<()> {
        let picture = self.object(&format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>", jpeg.len()), jpeg)?;
        let draw = format!("q {wide:.2} 0 0 {high:.2} 0 0 cm /Im0 Do Q");
        let content = self.object(&format!("<< /Length {} >>", draw.len()), draw.as_bytes())?;
        let id = self.places.len();
        let at = self.f.stream_position()?;
        self.places.push(at);
        write!(self.f, "{id} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {wide:.2} {high:.2}] /Resources << /XObject << /Im0 {picture} 0 R >> >> /Contents {content} 0 R >>\nendobj\n")?;
        self.pages.push(id);
        Ok(())
    }

    fn finish(mut self) -> std::io::Result<()> {
        self.places[2] = self.f.stream_position()?;
        let kids: String = self.pages.iter().map(|i| format!("{i} 0 R ")).collect();
        write!(self.f, "2 0 obj\n<< /Type /Pages /Count {} /Kids [ {kids}] >>\nendobj\n", self.pages.len())?;
        self.places[1] = self.f.stream_position()?;
        self.f.write_all(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n")?;
        let table = self.f.stream_position()?;
        write!(self.f, "xref\n0 {}\n0000000000 65535 f \n", self.places.len())?;
        for at in &self.places[1..] {
            write!(self.f, "{at:010} 00000 n \n")?;
        }
        write!(self.f, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n", self.places.len())?;
        self.f.flush()
    }
}

/// Scanned pages as a PDF, each as wide as A4.
pub fn write_sheets_as_pdf(sheets: &[std::sync::Arc<img::Sheet>], out: &Path) -> Result<(), String> {
    safely(out, |to| {
        let mut f = PictureFile::new(to).map_err(|e| write_error(&e))?;
        for s in sheets {
            let wide = if s.w > s.h { 842.0 } else { 595.0 };
            f.add(&s.jpeg, s.w, s.h, wide, wide * f64::from(s.h) / f64::from(s.w.max(1))).map_err(|e| write_error(&e))?;
        }
        f.finish().map_err(|e| write_error(&e))
    })
}

/// How many pages there are in the new file, and whether they had to become pictures.
pub type Written = (u32, bool);

/// All pages of several files, one after the other.
pub fn merge_pdfs(inputs: &[PathBuf], out: &Path) -> Result<Written, String> {
    let mut all = Vec::new();
    for p in inputs {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        all.push(inspect_pdf(p, None).map_err(|e| if e == PASSWORD { format!("{name} has a password. Remove it first") } else { format!("{name} could not be read") })?);
    }
    let wanted: Vec<(usize, u32)> = all.iter().enumerate().flat_map(|(i, m)| (0..m.page_count).map(move |p| (i, p))).collect();
    compose(&all, &wanted, out)
}

/// The pages named in `spec` ("1-3, 5"), in that order.
pub fn split_pdf(m: &PdfMeta, spec: &str, out: &Path) -> Result<Written, String> {
    let wanted: Vec<(usize, u32)> = parse_page_range(spec, m.page_count)?.into_iter().map(|p| (0, p)).collect();
    compose(std::slice::from_ref(m), &wanted, out)
}

fn compose(from: &[PdfMeta], wanted: &[(usize, u32)], out: &Path) -> Result<Written, String> {
    let n = wanted.len() as u32;
    match safely(out, |to| copy(from, wanted, to)) {
        Ok(()) => return Ok((n, false)),
        // The place is the problem, not the file: pictures would not go there either.
        Err(e) if [112, 5, 32].iter().any(|c| e == write_error(&std::io::Error::from_raw_os_error(*c))) => return Err(e),
        Err(_) => {}
    }
    safely(out, |to| {
        let mut f = PictureFile::new(to).map_err(|e| write_error(&e))?;
        let mut open: Option<(usize, PdfDocument)> = None;
        for &(i, page) in wanted {
            if open.as_ref().is_none_or(|(o, _)| *o != i) {
                open = Some((i, open_pdf_doc(&from[i].path, from[i].password.as_deref())?));
            }
            let Some((_, doc)) = &open else { continue };
            let (p, wide, high) = render_doc_page(doc, page, 1650)?;
            f.add(&img::encode_jpeg_bytes(&p)?, p.w, p.h, wide, high).map_err(|e| write_error(&e))?;
        }
        f.finish().map_err(|e| write_error(&e))
    })?;
    Ok((n, true))
}

/// The pages themselves. Windows has to count the same pages before and after, or it is not used.
fn copy(from: &[PdfMeta], wanted: &[(usize, u32)], to: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    for m in from {
        if std::fs::metadata(&m.path).map_or(true, |d| d.len() > 600 << 20) {
            return Err("too large to be held in memory".into());
        }
        let p = pdfcopy::Pdf::read(std::fs::read(&m.path).map_err(|_| "unreadable")?)?;
        if p.count() != m.page_count as usize {
            return Err("another number of pages".into());
        }
        files.push(p);
    }
    let picks: Vec<(usize, usize)> = wanted.iter().map(|&(i, p)| (i, p as usize)).collect();
    pdfcopy::write(&files, &picks, to)?;
    drop(files);
    let doc = open_pdf_doc(to, None)?;
    if doc.PageCount().ok() != Some(wanted.len() as u32) {
        return Err("the copy is not complete".into());
    }
    Ok(())
}
