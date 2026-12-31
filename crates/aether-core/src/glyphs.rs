//! Sharp text for the canvas. DirectWrite shapes the words and makes a small picture of their coverage, which the canvas
//! blends itself, over a solid ground or over Mica. No Direct2D and no graphics card: about as light as GDI text, but
//! with the same letters as Settings and the installer.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::OnceLock;
use windows::core::{implement, w, IUnknown, Interface, Ref, Result, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::DirectWrite::*;

/// Is a font with this family name installed?
fn installed(family: PCWSTR) -> bool {
    // SAFETY: DirectWrite shared factory + system font collection lookup, read-only.
    unsafe {
        let Ok(factory): Result<IDWriteFactory> = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) else {
            return false;
        };
        let mut coll: Option<IDWriteFontCollection> = None;
        if factory.GetSystemFontCollection(&mut coll, false).is_err() {
            return false;
        }
        let Some(coll) = coll else { return false };
        let (mut idx, mut exists) = (0u32, BOOL(0));
        coll.FindFamilyName(family, &mut idx, &mut exists).is_ok() && exists.as_bool()
    }
}

/// A font of Windows whose letters all have the same width: the one of its terminal, or on a PC without it Consolas.
pub fn mono_font() -> PCWSTR {
    if has_cascadia() { w!("Cascadia Mono") } else { w!("Consolas") }
}

/// Is the font of the Windows terminal there?
pub fn has_cascadia() -> bool {
    static NEW: OnceLock<bool> = OnceLock::new();
    *NEW.get_or_init(|| installed(w!("Cascadia Mono")))
}

static HAS_FLUENT_ICONS: OnceLock<bool> = OnceLock::new();

/// True when the Windows 11 `"Segoe Fluent Icons"` font is installed in the system font collection.
/// Cached once per process; returns `false` on stock Windows 10 so callers fall back cleanly to
/// `"Segoe MDL2 Assets"` instead of rendering tofu boxes (`▯`).
pub fn has_segoe_fluent_icons() -> bool {
    *HAS_FLUENT_ICONS.get_or_init(|| installed(w!("Segoe Fluent Icons")))
}

/// Authoritative icon font family: `"Segoe Fluent Icons"` on Windows 11+, `"Segoe MDL2 Assets"` on Windows 10.
pub fn icon_font_family() -> &'static str {
    if has_segoe_fluent_icons() {
        "Segoe Fluent Icons"
    } else {
        "Segoe MDL2 Assets"
    }
}

/// Wide-string variant of [`icon_font_family`] for DirectWrite/GDI callers expecting `PCWSTR`.
pub fn icon_font_family_pcwstr() -> PCWSTR {
    if has_segoe_fluent_icons() {
        w!("Segoe Fluent Icons")
    } else {
        w!("Segoe MDL2 Assets")
    }
}

/// Resolves `"Segoe Fluent Icons"` to `"Segoe MDL2 Assets"` when Fluent Icons is absent (Windows 10).
pub fn resolve_font_family(face: &str) -> &str {
    if face.eq_ignore_ascii_case("Segoe Fluent Icons") {
        icon_font_family()
    } else {
        face
    }
}

/// The words as coverage, 0 to 255 for each pixel.
pub struct Mask {
    pub px: Vec<u8>,
    pub w: i32,
    pub h: i32,
    /// Where the picture lies, seen from the left end of the line and from its top.
    pub x: i32,
    pub y: i32,
    /// The whole line.
    pub wide: f32,
    pub high: f32,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Face {
    pub name: Rc<str>,
    /// Hundredths of a pixel.
    pub size: u32,
    pub weight: i32,
}

struct Writer {
    make: IDWriteFactory2,
    formats: HashMap<Face, IDWriteTextFormat>,
    /// Lines that were drawn lately; most of a window stays the same from one picture to the next.
    lines: HashMap<(Face, String), (Rc<Mask>, u32)>,
    turn: u32,
}

thread_local! {
    static WRITER: RefCell<Option<Writer>> = RefCell::new(None);
}
const KEPT: usize = 700;

/// What `DrawGlyphRun` fills. The context pointer of the call leads here.
struct Page {
    make: IDWriteFactory2,
    runs: Vec<(RECT, Vec<u8>)>,
}

#[implement(IDWriteTextRenderer)]
struct Pen;

impl IDWritePixelSnapping_Impl for Pen_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(false.into())
    }
    fn GetCurrentTransform(&self, _: *const c_void, t: *mut DWRITE_MATRIX) -> Result<()> {
        // SAFETY: DirectWrite gives a place for the answer.
        unsafe { *t = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }
    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for Pen_Impl {
    fn DrawGlyphRun(&self, to: *const c_void, x: f32, y: f32, _: DWRITE_MEASURING_MODE, run: *const DWRITE_GLYPH_RUN, _: *const DWRITE_GLYPH_RUN_DESCRIPTION, _: Ref<'_, IUnknown>) -> Result<()> {
        // SAFETY: `to` is the Page that `line` passes to Draw, which calls this function and returns before it ends.
        let page = unsafe { &mut *to.cast_mut().cast::<Page>() };
        // SAFETY: `run` lives for the call; the picture is as large as its bounds say.
        unsafe {
            let a = page.make.CreateGlyphRunAnalysis(run, None, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_MEASURING_MODE_NATURAL, DWRITE_GRID_FIT_MODE_DEFAULT, DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE, x, y.round())?;
            let r = a.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?;
            if r.right > r.left && r.bottom > r.top {
                let mut px = vec![0u8; ((r.right - r.left) * (r.bottom - r.top)) as usize];
                a.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &r, &mut px)?;
                page.runs.push((r, px));
            }
        }
        Ok(())
    }
    fn DrawUnderline(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<'_, IUnknown>) -> Result<()> {
        Ok(())
    }
    fn DrawStrikethrough(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Ref<'_, IUnknown>) -> Result<()> {
        Ok(())
    }
    fn DrawInlineObject(&self, _: *const c_void, _: f32, _: f32, _: Ref<'_, IDWriteInlineObject>, _: BOOL, _: BOOL, _: Ref<'_, IUnknown>) -> Result<()> {
        Ok(())
    }
}

impl Writer {
    fn new() -> Result<Self> {
        // SAFETY: a factory shared by the whole process.
        let f: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Self { make: f.cast()?, formats: HashMap::new(), lines: HashMap::new(), turn: 0 })
    }

    fn layout(&mut self, f: &Face, s: &str) -> Result<IDWriteTextLayout> {
        if !self.formats.contains_key(f) {
            let name = HSTRING::from(&*f.name);
            // SAFETY: the texts live for the call.
            let t = unsafe { self.make.CreateTextFormat(&name, None, DWRITE_FONT_WEIGHT(f.weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, f.size as f32 / 100.0, w!(""))? };
            // SAFETY: a plain setting.
            unsafe { t.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
            self.formats.insert(f.clone(), t);
        }
        let u: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: the text is copied by the call.
        unsafe { self.make.CreateTextLayout(&u, &self.formats[f], 100_000.0, 1_000.0) }
    }

    fn line(&mut self, f: &Face, s: &str) -> Result<Rc<Mask>> {
        self.turn = self.turn.wrapping_add(1);
        let turn = self.turn;
        let key = (f.clone(), s.to_string());
        if let Some(m) = self.lines.get_mut(&key) {
            m.1 = turn;
            return Ok(Rc::clone(&m.0));
        }
        let l = self.layout(f, s)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        // SAFETY: `m` lives for the call.
        unsafe { l.GetMetrics(&mut m)? };
        let mut page = Page { make: self.make.clone(), runs: Vec::new() };
        let pen: IDWriteTextRenderer = Pen.into();
        // SAFETY: `page` outlives the call, and nothing else uses it meanwhile.
        unsafe { l.Draw(Some(std::ptr::from_mut(&mut page).cast()), &pen, 0.0, 0.0)? };
        let all = page.runs.iter().map(|r| r.0).reduce(|a, b| RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) }).unwrap_or_default();
        let (w, h) = (all.right - all.left, all.bottom - all.top);
        let mut px = vec![0u8; (w * h) as usize];
        for (r, src) in &page.runs {
            let rw = (r.right - r.left) as usize;
            for (i, row) in src.chunks_exact(rw).enumerate() {
                let at = ((r.top - all.top) as usize + i) * w as usize + (r.left - all.left) as usize;
                // Letters of different fonts can touch.
                px[at..at + rw].iter_mut().zip(row).for_each(|(d, s)| *d = (*d).max(*s));
            }
        }
        let mask = Rc::new(Mask { px, w, h, x: all.left, y: all.top, wide: m.widthIncludingTrailingWhitespace, high: m.height });
        if self.lines.len() >= KEPT {
            let old = turn.wrapping_sub(KEPT as u32 / 2);
            self.lines.retain(|_, v| v.1.wrapping_sub(old) < u32::MAX / 2);
        }
        self.lines.insert(key, (Rc::clone(&mask), turn));
        Ok(mask)
    }
}

fn with<R>(f: impl FnOnce(&mut Writer) -> Result<R>) -> Option<R> {
    WRITER.with(|w| {
        let mut w = w.try_borrow_mut().ok()?;
        if w.is_none() {
            *w = Writer::new().ok();
        }
        f(w.as_mut()?).ok()
    })
}

/// The line, cut with "…" when it is wider than `room` pixels.
pub fn line(f: &Face, s: &str, room: f32) -> Option<Rc<Mask>> {
    let whole = with(|w| w.line(f, s))?;
    if whole.wide <= room + 0.5 || s.chars().count() < 2 {
        return Some(whole);
    }
    let cuts: Vec<usize> = s.char_indices().map(|c| c.0).collect();
    let (mut lo, mut hi) = (0, cuts.len());
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        let wide = with(|w| w.line(f, &format!("{}\u{2026}", s[..cuts[mid]].trim_end())))?.wide;
        if wide <= room { lo = mid } else { hi = mid }
    }
    with(|w| w.line(f, &format!("{}\u{2026}", s[..cuts[lo]].trim_end())))
}

pub fn width(f: &Face, s: &str) -> Option<f32> {
    with(|w| w.line(f, s)).map(|m| m.wide)
}

/// Forget everything; the memory is made anew when a window is drawn again.
pub fn release() {
    WRITER.with(|w| {
        if let Ok(mut w) = w.try_borrow_mut() {
            *w = None;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(size: u32) -> Face {
        Face { name: "Segoe UI".into(), size, weight: 400 }
    }

    #[test]
    fn letters_have_smooth_edges_and_real_widths() {
        let m = line(&face(2000), "Hello", 1000.0).unwrap();
        assert!(m.w > 20 && m.h > 10 && m.px.len() == (m.w * m.h) as usize);
        assert!(m.px.iter().any(|p| *p > 240) && m.px.iter().any(|p| (30..200).contains(p)), "not only black and white");
        assert!(width(&face(2000), "Hello Hello").unwrap() > 2.0 * m.wide);
        assert!(line(&face(2000), "", 10.0).unwrap().px.is_empty());
    }

    #[test]
    fn long_lines_are_cut_to_fit() {
        let f = face(1500);
        let m = line(&f, "A rather long line that has no room", 90.0).unwrap();
        assert!(m.wide <= 90.5 && m.wide > 60.0, "{}", m.wide);
    }
}
