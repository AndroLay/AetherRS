//! PDF files: look at them, search, print, take pages out, and join files. Pages are drawn by `Windows.Data.Pdf`.
//! Taking out and joining copies the pages as they are (`pdfcopy`); only where that is not possible they become
//! pictures, and the user is told.

use std::collections::HashMap;
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows::core::{w, HSTRING, PWSTR};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::UI::Color as UiColor;
use windows::Win32::Foundation::{COLORREF, GENERIC_WRITE, HGLOBAL, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
    SelectObject, SetBkMode, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY,
    DIB_RGB_COLORS, DT_LEFT, DT_NOCLIP, DT_SINGLELINE, DT_TOP, TRANSPARENT,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGRA, IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapEncoderNoCache, WICBitmapPaletteTypeCustom,
};
use windows::Win32::System::Com::StructuredStorage::PROPBAG2;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Variant::VARIANT;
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

/// Per-page markup / redaction entry in normalized `[0.0, 1.0]` unrotated page coordinates.
#[derive(Clone, Debug)]
pub enum PdfAnnotation {
    Highlight { x: f32, y: f32, w: f32, h: f32, color: u32 },
    Underline { x: f32, y: f32, w: f32, h: f32, color: u32 },
    Note { x: f32, y: f32, text: String },
    Text { x: f32, y: f32, text: String, color: u32 },
    Ink { pts: Vec<(f32, f32)>, color: u32 },
    /// Permanent redaction box: burns opaque black pixels over underlying content on save.
    Redact { x: f32, y: f32, w: f32, h: f32 },
}

/// Optional page stamping burned onto PDF pages when saving an edited copy.
#[derive(Clone, Debug, Default)]
pub struct SavePdfOptions {
    pub watermark: Option<String>,
    pub page_numbers: bool,
}

fn signature_store_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("AetherRS")
        .join("pdf-signature.txt")
}

/// Normalize a hand-drawn ink stroke into `[0.0, 1.0]` unit space and persist it for 1-click Fill & Sign stamping.
pub fn save_signature_strokes(pts: &[(f32, f32)]) -> Result<Vec<(f32, f32)>, String> {
    if pts.len() < 2 {
        return Err("Draw a signature first using the Sign tool".into());
    }
    let (mut min_x, mut max_x) = (f32::MAX, f32::MIN);
    let (mut min_y, mut max_y) = (f32::MAX, f32::MIN);
    for &(x, y) in pts {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    let span_x = (max_x - min_x).max(0.005);
    let span_y = (max_y - min_y).max(0.005);
    let norm: Vec<(f32, f32)> = pts
        .iter()
        .map(|&(x, y)| (((x - min_x) / span_x).clamp(0.0, 1.0), ((y - min_y) / span_y).clamp(0.0, 1.0)))
        .collect();
    let body: String = norm.iter().map(|(x, y)| format!("{x:.4},{y:.4}\n")).collect();
    let path = signature_store_path();
    aether_core::save::keep(&path, body);
    Ok(norm)
}

/// Load the user's saved Fill & Sign signature stroke (normalized `[0.0, 1.0]`).
pub fn load_signature_strokes() -> Vec<(f32, f32)> {
    let Ok(txt) = std::fs::read_to_string(signature_store_path()) else {
        return Vec::new();
    };
    txt.lines()
        .filter_map(|line| {
            let (a, b) = line.trim().split_once(',')?;
            let x: f32 = a.parse().ok()?;
            let y: f32 = b.parse().ok()?;
            Some((x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
        })
        .collect()
}

/// Format today's local date as `YYYY-MM-DD` via Win32 `GetLocalTime`.
pub fn today_date_string() -> String {
    // SAFETY: GetLocalTime writes to a valid local SYSTEMTIME struct.
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CompressPreset {
    Balanced,
    Compact,
    Small,
}

impl CompressPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Balanced => "Balanced (150 DPI)",
            Self::Compact => "Compact (110 DPI)",
            Self::Small => "Small (85 DPI)",
        }
    }

    fn params(self) -> (u32, f32) {
        match self {
            Self::Balanced => (1400, 0.76),
            Self::Compact => (1050, 0.58),
            Self::Small => (800, 0.42),
        }
    }
}

/// Extract PDF Table of Contents (`/Outlines`) entries via pure-Rust `pdfcopy`.
pub fn extract_outline(path: &Path) -> Vec<pdfcopy::OutlineEntry> {
    let Ok(meta) = std::fs::metadata(path) else { return Vec::new() };
    if meta.len() > 300 << 20 {
        return Vec::new();
    }
    let Ok(bytes) = std::fs::read(path) else { return Vec::new() };
    let Ok(parsed) = pdfcopy::Pdf::read(bytes) else { return Vec::new() };
    pdfcopy::extract_outline(&parsed)
}

/// Encode `BgraImage` to JPEG bytes with configurable quality (`0.1..=1.0`) via built-in Windows WIC.
fn encode_jpeg_quality(im: &BgraImage, quality: f32) -> Result<Vec<u8>, String> {
    if im.w == 0 || im.h == 0 {
        return Err("Empty image".into());
    }
    let mut raw = Vec::with_capacity(im.px.len() * 4);
    for &p in &im.px {
        raw.extend_from_slice(&p.to_le_bytes());
    }
    let tmp = std::env::temp_dir().join(format!(
        "aether-jpg-{}-{}.jpg",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let res: windows::core::Result<()> = (|| unsafe {
        // SAFETY: COM apartment initialization + WIC objects scoped to this call.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bmp = f.CreateBitmapFromMemory(im.w, im.h, &GUID_WICPixelFormat32bppBGRA, im.w * 4, &raw)?;
        let st = f.CreateStream()?;
        st.InitializeFromFilename(&HSTRING::from(tmp.as_os_str()), GENERIC_WRITE.0)?;
        let enc = f.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        enc.Initialize(&st, WICBitmapEncoderNoCache)?;
        let (mut frame, mut bag) = (None, None);
        enc.CreateNewFrame(&mut frame, &mut bag)?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        if let Some(ref b) = bag {
            let p = PROPBAG2 {
                pstrName: PWSTR(w!("ImageQuality").0 as *mut _),
                ..Default::default()
            };
            let _ = b.Write(1, &p, &VARIANT::from(quality.clamp(0.15, 0.98)));
        }
        frame.Initialize(bag.as_ref())?;
        frame.SetSize(im.w, im.h)?;
        let mut fmt = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut fmt)?;
        let cv = f.CreateFormatConverter()?;
        cv.Initialize(&bmp, &fmt, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        frame.WriteSource(&cv, std::ptr::null())?;
        frame.Commit()?;
        enc.Commit()
    })();
    let out = res
        .map_err(|_| "Could not compress PDF page".to_string())
        .and_then(|()| std::fs::read(&tmp).map_err(|e| write_error(&e)));
    let _ = std::fs::remove_file(&tmp);
    out
}

fn rotate_bgra_local(src: &BgraImage, steps: u8) -> BgraImage {
    let steps = steps % 4;
    if steps == 0 || src.w == 0 || src.h == 0 {
        return src.clone();
    }
    let (sw, sh) = (src.w as usize, src.h as usize);
    let (dw, dh) = if steps % 2 == 1 { (sh, sw) } else { (sw, sh) };
    let mut out = vec![0u32; dw * dh];
    for y in 0..sh {
        let row = y * sw;
        for x in 0..sw {
            let (nx, ny) = match steps {
                1 => (sh - 1 - y, x),
                2 => (sw - 1 - x, sh - 1 - y),
                _ => (y, sw - 1 - x),
            };
            out[ny * dw + nx] = src.px[row + x];
        }
    }
    BgraImage { w: dw as u32, h: dh as u32, px: out }
}

fn blend_px(dst: u32, color: u32, alpha: f32) -> u32 {
    let a = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    let dr = ((dst >> 16) & 0xFF) as f32;
    let dg = ((dst >> 8) & 0xFF) as f32;
    let db = (dst & 0xFF) as f32;
    let sr = ((color >> 16) & 0xFF) as f32;
    let sg = ((color >> 8) & 0xFF) as f32;
    let sb = (color & 0xFF) as f32;
    let r = (sr * a + dr * inv).round().clamp(0.0, 255.0) as u32;
    let g = (sg * a + dg * inv).round().clamp(0.0, 255.0) as u32;
    let b = (sb * a + db * inv).round().clamp(0.0, 255.0) as u32;
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

/// Rasterize crisp GDI text directly into `im` using a temporary top-down DIB mask (supports angled watermarks).
fn burn_text_gdi(im: &mut BgraImage, x: i32, y: i32, text: &str, font_px: i32, color: u32, alpha: f32, angle_tenths: i32) {
    if text.is_empty() || im.w == 0 || im.h == 0 {
        return;
    }
    let fpx = font_px.clamp(12, 160);
    let bw = ((text.chars().count() as i32 * fpx * 2) / 3 + fpx * 3).clamp(64, im.w as i32);
    let bh = if angle_tenths != 0 { bw.min(im.h as i32).max(fpx * 3) } else { (fpx * 2).clamp(24, im.h as i32) };
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bw,
            biHeight: -bh,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: GDI DC, DIB section, and font are created, selected, drawn, and released cleanly within this block.
    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return;
        }
        let Ok(hbmp) = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(hdc);
            return;
        };
        if !bits.is_null() {
            let old_bmp = SelectObject(hdc, hbmp.into());
            let slice = std::slice::from_raw_parts_mut(bits as *mut u32, (bw * bh) as usize);
            slice.fill(0);
            let font = CreateFontW(
                -fpx,
                0,
                angle_tenths,
                angle_tenths,
                if angle_tenths != 0 { 700 } else { 600 },
                0,
                0,
                0,
                windows::Win32::Graphics::Gdi::FONT_CHARSET(0),
                windows::Win32::Graphics::Gdi::FONT_OUTPUT_PRECISION(0),
                windows::Win32::Graphics::Gdi::FONT_CLIP_PRECISION(0),
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let old_font = SelectObject(hdc, font.into());
            let _ = SetBkMode(hdc, TRANSPARENT);
            let _ = SetTextColor(hdc, COLORREF(0x00FF_FFFF));
            let mut rc = if angle_tenths != 0 {
                RECT { left: bw / 8, top: (bh * 3) / 4, right: bw, bottom: bh }
            } else {
                RECT { left: 2, top: 2, right: bw - 2, bottom: bh - 2 }
            };
            let _ = DrawTextW(hdc, &mut wide, &mut rc, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOCLIP);
            let _ = SelectObject(hdc, old_font);
            let _ = DeleteObject(font.into());
            let _ = SelectObject(hdc, old_bmp);

            let (iw, ih) = (im.w as i32, im.h as i32);
            for sy in 0..bh {
                let dy = y + sy;
                if dy < 0 || dy >= ih {
                    continue;
                }
                let src_row = (sy * bw) as usize;
                let dst_row = (dy * iw) as usize;
                for sx in 0..bw {
                    let dx = x + sx;
                    if dx < 0 || dx >= iw {
                        continue;
                    }
                    let px = slice[src_row + sx as usize];
                    let lum = (((px >> 16) & 0xFF).max((px >> 8) & 0xFF).max(px & 0xFF)) as f32 / 255.0;
                    if lum > 0.04 {
                        im.px[dst_row + dx as usize] = blend_px(im.px[dst_row + dx as usize], color, lum * alpha);
                    }
                }
            }
        }
        let _ = DeleteObject(hbmp.into());
        let _ = DeleteDC(hdc);
    }
}

fn burn_annotations(im: &mut BgraImage, anns: &[PdfAnnotation]) {
    let (w, h) = (im.w as i32, im.h as i32);
    if w <= 0 || h <= 0 {
        return;
    }
    let fill_box = |px: &mut [u32], x0: i32, y0: i32, x1: i32, y1: i32, col: u32, alpha: f32| {
        let lx = x0.clamp(0, w);
        let rx = x1.clamp(0, w);
        let ty = y0.clamp(0, h);
        let by = y1.clamp(0, h);
        for y in ty..by {
            let row = (y * w) as usize;
            for x in lx..rx {
                let idx = row + x as usize;
                px[idx] = if alpha >= 0.999 { 0xFF00_0000 | (col & 0x00FF_FFFF) } else { blend_px(px[idx], col, alpha) };
            }
        }
    };
    let draw_seg = |px: &mut [u32], x0: f32, y0: f32, x1: f32, y1: f32, rad: i32, col: u32| {
        let dist = ((x1 - x0).hypot(y1 - y0)).max(1.0);
        let steps = dist.ceil() as i32;
        for s in 0..=steps {
            let t = s as f32 / steps.max(1) as f32;
            let cx = (x0 + (x1 - x0) * t).round() as i32;
            let cy = (y0 + (y1 - y0) * t).round() as i32;
            fill_box(px, cx - rad, cy - rad, cx + rad + 1, cy + rad + 1, col, 1.0);
        }
    };

    for ann in anns {
        match ann {
            PdfAnnotation::Highlight { x, y, w: rw, h: rh, color } => {
                fill_box(
                    &mut im.px,
                    (*x * w as f32) as i32,
                    (*y * h as f32) as i32,
                    ((*x + *rw) * w as f32) as i32,
                    ((*y + *rh) * h as f32) as i32,
                    *color,
                    0.34,
                );
            }
            PdfAnnotation::Underline { x, y, w: rw, h: rh, color } => {
                let by = ((*y + *rh) * h as f32) as i32;
                let thick = (h / 320).clamp(2, 5);
                fill_box(
                    &mut im.px,
                    (*x * w as f32) as i32,
                    by - thick,
                    ((*x + *rw) * w as f32) as i32,
                    by,
                    *color,
                    0.95,
                );
            }
            PdfAnnotation::Note { x, y, .. } => {
                let nx = (*x * w as f32) as i32;
                let ny = (*y * h as f32) as i32;
                let sz = (w / 44).clamp(16, 32);
                fill_box(&mut im.px, nx, ny, nx + sz, ny + sz, 0x00FACC15, 0.96);
                fill_box(&mut im.px, nx + 4, ny + sz / 3, nx + sz - 4, ny + sz / 3 + 2, 0x00422006, 0.9);
                fill_box(&mut im.px, nx + 4, ny + (sz * 2) / 3, nx + sz - 7, ny + (sz * 2) / 3 + 2, 0x00422006, 0.9);
            }
            PdfAnnotation::Text { x, y, text, color } => {
                let nx = (*x * w as f32) as i32;
                let ny = (*y * h as f32) as i32;
                let fpx = (h / 56).clamp(16, 36);
                burn_text_gdi(im, nx, ny, text, fpx, *color, 0.96, 0);
            }
            PdfAnnotation::Ink { pts, color } => {
                let rad = (w / 520).clamp(1, 3);
                for win in pts.windows(2) {
                    draw_seg(
                        &mut im.px,
                        win[0].0 * w as f32,
                        win[0].1 * h as f32,
                        win[1].0 * w as f32,
                        win[1].1 * h as f32,
                        rad,
                        *color,
                    );
                }
            }
            PdfAnnotation::Redact { x, y, w: rw, h: rh } => {
                // Permanently overwrite underlying page pixels with solid opaque black.
                fill_box(
                    &mut im.px,
                    (*x * w as f32) as i32,
                    (*y * h as f32) as i32,
                    ((*x + *rw) * w as f32) as i32,
                    ((*y + *rh) * h as f32) as i32,
                    0x0000_0000,
                    1.0,
                );
            }
        }
    }
}

/// Save edited PDF (reordered/deleted/permanently rotated pages, plus optional markups, redactions, watermark & page numbers).
/// Uses lossless `pdfcopy::write_with_ops` whenever no pixel stamping is requested.
pub fn save_edited_pdf(
    meta: &PdfMeta,
    order: &[(u32, u16)],
    annotations: &HashMap<u32, Vec<PdfAnnotation>>,
    out: &Path,
) -> Result<Written, String> {
    save_edited_pdf_with_opts(meta, order, annotations, &SavePdfOptions::default(), out)
}

pub fn save_edited_pdf_with_opts(
    meta: &PdfMeta,
    order: &[(u32, u16)],
    annotations: &HashMap<u32, Vec<PdfAnnotation>>,
    opts: &SavePdfOptions,
    out: &Path,
) -> Result<Written, String> {
    if order.is_empty() {
        return Err("Cannot save a PDF with zero pages".into());
    }
    let wm = opts.watermark.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let has_marks = wm.is_some()
        || opts.page_numbers
        || order
            .iter()
            .any(|(pg, _)| annotations.get(pg).is_some_and(|v| !v.is_empty()));

    if !has_marks {
        let lossless = safely(out, |to| {
            if std::fs::metadata(&meta.path).map_or(true, |d| d.len() > 600 << 20) {
                return Err("too large to be held in memory".into());
            }
            let parsed = pdfcopy::Pdf::read(std::fs::read(&meta.path).map_err(|_| "unreadable")?)?;
            if parsed.count() != meta.page_count as usize {
                return Err("another number of pages".into());
            }
            let specs: Vec<pdfcopy::PageSpec> = order
                .iter()
                .map(|&(page, rotate_delta)| pdfcopy::PageSpec { file: 0, page: page as usize, rotate_delta })
                .collect();
            pdfcopy::write_with_ops(&[parsed], &specs, to)?;
            let doc = open_pdf_doc(to, None)?;
            if doc.PageCount().ok() != Some(order.len() as u32) {
                return Err("the copy is not complete".into());
            }
            Ok(())
        });
        if lossless.is_ok() {
            return Ok((order.len() as u32, false));
        }
    }

    let total_pages = order.len();
    safely(out, |to| {
        let mut f = PictureFile::new(to).map_err(|e| write_error(&e))?;
        let doc = open_pdf_doc(&meta.path, meta.password.as_deref())?;
        for (slot_idx, &(page, rot_deg)) in order.iter().enumerate() {
            let (mut im, mut wide, mut high) = render_doc_page(&doc, page, 1650)?;
            if let Some(anns) = annotations.get(&page) {
                burn_annotations(&mut im, anns);
            }
            let steps = ((rot_deg / 90) % 4) as u8;
            if steps != 0 {
                im = rotate_bgra_local(&im, steps);
                if steps % 2 == 1 {
                    std::mem::swap(&mut wide, &mut high);
                }
            }
            if let Some(wm_text) = wm {
                let fpx = (im.w as i32 / 14).clamp(36, 128);
                let x = (im.w as i32 / 7).max(20);
                let y = (im.h as i32 / 5).max(40);
                burn_text_gdi(&mut im, x, y, wm_text, fpx, 0x0064_748B, 0.22, 350);
            }
            if opts.page_numbers {
                let lbl = format!("{} / {}", slot_idx + 1, total_pages);
                let fpx = (im.h as i32 / 64).clamp(16, 28);
                let est_w = (lbl.len() as i32 * fpx * 6) / 10;
                let x = ((im.w as i32 - est_w) / 2).max(16);
                let y = (im.h as i32 - fpx * 2).max(16);
                burn_text_gdi(&mut im, x, y, &lbl, fpx, 0x0033_4155, 0.85, 0);
            }
            f.add(&img::encode_jpeg_bytes(&im)?, im.w, im.h, wide, high).map_err(|e| write_error(&e))?;
        }
        f.finish().map_err(|e| write_error(&e))
    })?;
    Ok((order.len() as u32, true))
}

/// Compress PDF file size using the chosen DPI / JPEG quality preset. Returns `(old_bytes, new_bytes)`.
pub fn compress_pdf(meta: &PdfMeta, preset: CompressPreset, out: &Path) -> Result<(u64, u64), String> {
    let old_bytes = std::fs::metadata(&meta.path).map_or(0, |m| m.len());
    let (max_side, quality) = preset.params();
    safely(out, |to| {
        let mut f = PictureFile::new(to).map_err(|e| write_error(&e))?;
        let doc = open_pdf_doc(&meta.path, meta.password.as_deref())?;
        for page in 0..meta.page_count {
            let (im, wide, high) = render_doc_page(&doc, page, max_side)?;
            let jpg = encode_jpeg_quality(&im, quality)?;
            f.add(&jpg, im.w, im.h, wide, high).map_err(|e| write_error(&e))?;
        }
        f.finish().map_err(|e| write_error(&e))
    })?;
    let new_bytes = std::fs::metadata(out).map_or(0, |m| m.len());
    Ok((old_bytes, new_bytes))
}

/// Protect a PDF with a user password using ISO 32000-1 RC4-128 encryption.
pub fn encrypt_pdf_file(meta: &PdfMeta, user_pw: &str, out: &Path) -> Result<(), String> {
    if user_pw.is_empty() {
        return Err("Password cannot be empty".into());
    }
    let src_bytes = std::fs::read(&meta.path).map_err(|e| write_error(&e))?;
    let encrypted = match pdfcopy::encrypt_pdf_rc4_128(&src_bytes, user_pw, user_pw) {
        Ok(b) => b,
        Err(_) => {
            // Source was already encrypted or uses compressed xref streams: normalize via raster PDF first.
            let tmp = std::env::temp_dir().join(format!("aether-norm-{}.pdf", std::process::id()));
            let _ = save_edited_pdf(
                meta,
                &(0..meta.page_count).map(|p| (p, 0)).collect::<Vec<_>>(),
                &HashMap::new(),
                &tmp,
            )?;
            let norm_bytes = std::fs::read(&tmp).map_err(|e| write_error(&e))?;
            let _ = std::fs::remove_file(&tmp);
            pdfcopy::encrypt_pdf_rc4_128(&norm_bytes, user_pw, user_pw)?
        }
    };
    safely(out, |to| std::fs::write(to, &encrypted).map_err(|e| write_error(&e)))
}

/// Convert one or more BGRA images (e.g., clipboard screenshot or dropped images) into a clean PDF.
pub fn write_images_as_pdf(images: &[BgraImage], out: &Path) -> Result<(), String> {
    if images.is_empty() {
        return Err("No images to convert".into());
    }
    safely(out, |to| {
        let mut f = PictureFile::new(to).map_err(|e| write_error(&e))?;
        for im in images {
            let wide = if im.w > im.h { 842.0 } else { 595.0 };
            let high = wide * f64::from(im.h.max(1)) / f64::from(im.w.max(1));
            f.add(&img::encode_jpeg_bytes(im)?, im.w, im.h, wide, high).map_err(|e| write_error(&e))?;
        }
        f.finish().map_err(|e| write_error(&e))
    })
}

/// Read an image (`CF_DIBV5` or `CF_DIB`) from the Windows clipboard into a `BgraImage`.
pub fn clipboard_image_bgra() -> Result<BgraImage, String> {
    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    // SAFETY: OpenClipboard / GlobalLock / GlobalUnlock / CloseClipboard balanced cleanly on the calling thread.
    unsafe {
        if OpenClipboard(None).is_err() {
            return Err("Could not open clipboard".into());
        }
        let handle = GetClipboardData(CF_DIBV5).or_else(|_| GetClipboardData(CF_DIB));
        let Ok(h) = handle else {
            let _ = CloseClipboard();
            return Err("No image found in clipboard".into());
        };
        let hg = HGLOBAL(h.0);
        let total = GlobalSize(hg);
        let ptr = GlobalLock(hg) as *const u8;
        if ptr.is_null() || total < std::mem::size_of::<BITMAPINFOHEADER>() {
            if !ptr.is_null() {
                let _ = GlobalUnlock(hg);
            }
            let _ = CloseClipboard();
            return Err("Clipboard image data is empty".into());
        }
        let bytes = std::slice::from_raw_parts(ptr, total);
        let hdr = *(ptr as *const BITMAPINFOHEADER);
        let w = hdr.biWidth.unsigned_abs();
        let h_px = hdr.biHeight.unsigned_abs();
        let top_down = hdr.biHeight < 0;
        let bpp = hdr.biBitCount;
        let header_sz = hdr.biSize as usize;
        let mask_extra = if hdr.biCompression == 3 && header_sz == 40 { 12 } else { 0 };
        let clr_used = if hdr.biClrUsed > 0 { hdr.biClrUsed as usize * 4 } else { 0 };
        let offset = header_sz + mask_extra + clr_used;
        let parsed = if w == 0 || h_px == 0 || w > 12_000 || h_px > 12_000 || !matches!(bpp, 24 | 32) {
            Err("Unsupported clipboard image format".into())
        } else {
            let row_stride = ((w as usize * bpp as usize + 31) / 32) * 4;
            if offset + row_stride * h_px as usize > bytes.len() {
                Err("Clipboard image is truncated".into())
            } else {
                let mut px = vec![0u32; (w as usize) * (h_px as usize)];
                for y in 0..h_px as usize {
                    let src_y = if top_down { y } else { h_px as usize - 1 - y };
                    let row = &bytes[offset + src_y * row_stride..offset + (src_y + 1) * row_stride];
                    let dst_row = y * w as usize;
                    if bpp == 32 {
                        for x in 0..w as usize {
                            let b = row[x * 4] as u32;
                            let g = row[x * 4 + 1] as u32;
                            let r = row[x * 4 + 2] as u32;
                            px[dst_row + x] = 0xFF00_0000 | (r << 16) | (g << 8) | b;
                        }
                    } else {
                        for x in 0..w as usize {
                            let b = row[x * 3] as u32;
                            let g = row[x * 3 + 1] as u32;
                            let r = row[x * 3 + 2] as u32;
                            px[dst_row + x] = 0xFF00_0000 | (r << 16) | (g << 8) | b;
                        }
                    }
                }
                Ok(BgraImage { w, h: h_px, px })
            }
        };
        let _ = GlobalUnlock(hg);
        let _ = CloseClipboard();
        parsed
    }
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
