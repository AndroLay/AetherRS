//! Printing, and saving as PDF. The page is laid out like the preview, with the printer's own resolution: letters stay
//! letters, so a PDF can be searched and copied from. Always dark on white, whatever theme is used on the screen.

use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{GlobalFree, HWND};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
use windows::Win32::UI::Controls::Dialogs::{PrintDlgW, PD_NOPAGENUMS, PD_NOSELECTION, PD_RETURNDC, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW};

use super::gfx::{Canvas, Ctx, Fonts, R};
use super::pics::Pics;
use super::preview::{self, Op, Style};
use super::theme::Theme;
use super::win::wide;
use aether_text::md::{Block, Span};

/// Windows' own printer that writes a PDF.
const PDF: &str = "Microsoft Print to PDF";

pub struct Job<'a> {
    pub title: String,
    pub text: String,
    pub markdown: bool,
    /// Folder of the note, for its pictures.
    pub dir: Option<&'a Path>,
    pub face: String,
    pub code: String,
    pub pt: i32,
}

/// Windows' print dialog, then the pages. `None` = cancelled.
pub fn ask_and_print(owner: HWND, job: &Job, th: &Theme) -> Option<Result<(), String>> {
    let mut d: PRINTDLGW = unsafe { std::mem::zeroed() };
    d.lStructSize = std::mem::size_of::<PRINTDLGW>() as u32;
    d.hwndOwner = owner;
    d.Flags = PD_RETURNDC | PD_NOSELECTION | PD_NOPAGENUMS | PD_USEDEVMODECOPIESANDCOLLATE;
    d.nCopies = 1;
    // SAFETY: a local structure; what it gives us is freed below.
    unsafe {
        if !PrintDlgW(&mut d).as_bool() || d.hDC.0.is_null() {
            return None;
        }
        let r = pages(d.hDC, job, th, None);
        let _ = DeleteDC(d.hDC);
        if !d.hDevMode.0.is_null() {
            let _ = GlobalFree(Some(d.hDevMode));
        }
        if !d.hDevNames.0.is_null() {
            let _ = GlobalFree(Some(d.hDevNames));
        }
        Some(r)
    }
}

pub fn save_pdf(to: &Path, job: &Job, th: &Theme) -> Result<(), String> {
    // SAFETY: constants and local texts; the device is given back.
    unsafe {
        let driver = wide("WINSPOOL");
        let dev = wide(PDF);
        let dc = CreateDCW(PCWSTR(driver.as_ptr()), PCWSTR(dev.as_ptr()), PCWSTR::null(), None);
        if dc.0.is_null() {
            return Err("The printer \"Microsoft Print to PDF\" is missing. Switch it on in Windows' optional features".into());
        }
        let r = pages(dc, job, th, Some(to));
        let _ = DeleteDC(dc);
        r
    }
}

/// Where each page begins: never inside a line or a picture. `parts` = top and bottom of everything on the paper.
pub fn breaks(parts: &[(i32, i32)], room: i32) -> Vec<i32> {
    let end = parts.iter().map(|p| p.1).max().unwrap_or(0);
    let mut out = vec![0];
    loop {
        let top = out[out.len() - 1];
        if end - top <= room {
            return out;
        }
        let cut = parts.iter().filter(|p| p.0 > top && p.0 < top + room && p.1 > top + room).map(|p| p.0).min().unwrap_or(top + room);
        // Something higher than a page is cut anyway.
        out.push(if cut <= top { top + room } else { cut });
    }
}

unsafe fn pages(dc: HDC, job: &Job, th: &Theme, file: Option<&Path>) -> Result<(), String> {
    let cap = |i: GET_DEVICE_CAPS_INDEX| GetDeviceCaps(Some(dc), i);
    let dpi = cap(LOGPIXELSX).max(72);
    let (pw, ph) = (cap(HORZRES), cap(VERTRES));
    let edge = dpi * 6 / 10;
    let foot = dpi * 3 / 10;
    let (w, room) = (pw - 2 * edge, ph - 2 * edge - foot);
    if w < dpi || room < dpi {
        return Err("The paper is too small".into());
    }
    let mut fonts = Fonts::new();
    let mut pics = Pics::default();
    let mut widths = Default::default();
    let mut cx = Ctx { cv: Canvas::new(dc), th, dpi: dpi as u32, fonts: &mut fonts, hits: Vec::new() };
    let st = Style {
        body: &job.face,
        code: &job.code,
        pt: job.pt.clamp(8, 14),
        code_pt: (job.pt - 1).clamp(7, 13),
        fg: 0x1A1C20,
        muted: 0x6A7078,
        heading: 0x101216,
        link: 0x1A5FB4,
        code_fg: 0x24272C,
        code_bg: 0xF3F4F6,
        quote: 0x6A7078,
        rule: 0xD5D8DD,
        accent: 0x1A5FB4,
        bg: 0xFFFFFF,
        chip: dpi / 24,
        dark: false,
        dir: job.dir,
    };
    let blocks = if job.markdown {
        aether_text::md::parse(&job.text)
    } else {
        // Plain text line by line, as it was typed.
        job.text.lines().map(|l| if l.trim().is_empty() { Block::Gap } else { Block::P(vec![Span { text: l.replace('\t', "    "), flags: 0 }]) }).collect()
    };
    let lay = preview::layout(&mut cx, &blocks, w, &st, &mut widths);
    let parts: Vec<(i32, i32)> = lay
        .ops
        .iter()
        .filter_map(|o| match o {
            Op::Text { y, font, .. } => Some((*y, *y + cx.cv.line_h(*font))),
            Op::Img { r, .. } => Some((r.t, r.b)),
            Op::Fill { .. } => None,
        })
        .collect();
    let tops = breaks(&parts, room);
    let title = wide(&job.title);
    let out = file.map(|f| wide(&f.to_string_lossy()));
    let info = DOCINFOW {
        cbSize: std::mem::size_of::<DOCINFOW>() as i32,
        lpszDocName: PCWSTR(title.as_ptr()),
        lpszOutput: out.as_ref().map_or(PCWSTR::null(), |o| PCWSTR(o.as_ptr())),
        lpszDatatype: PCWSTR::null(),
        fwType: 0,
    };
    if StartDocW(dc, &info) <= 0 {
        return Err("Printing could not start. Is the file open in another program?".into());
    }
    let _raw = crate::lang::raw();
    let small = cx.font(&job.face, 8, 400, false);
    let mut ok = true;
    for (n, &top) in tops.iter().enumerate() {
        let bottom = tops.get(n + 1).copied().unwrap_or(top + room);
        ok &= StartPage(dc) > 0;
        // Some printers forget the settings of the page before.
        cx.cv = Canvas::new(dc);
        let (ox, oy) = (edge, edge - top);
        cx.cv.clip(R::new(0, edge, pw, edge + (bottom - top).min(room)));
        for op in &lay.ops {
            match op {
                Op::Fill { r, color } if r.b > top && r.t < bottom => cx.cv.fill(R::new(r.l + ox, r.t + oy, r.r + ox, r.b + oy), *color),
                Op::Text { x, y, font, color, text } if *y >= top && *y < bottom => cx.cv.text(*font, ox + x, oy + y, text, *color),
                Op::Img { r, file } if r.b > top && r.t < bottom => pics.draw(dc, file, R::new(r.l + ox, r.t + oy, r.r + ox, r.b + oy), 0xFFFFFF),
                _ => {}
            }
        }
        cx.cv.unclip();
        pics.done();
        let y = ph - edge - cx.cv.line_h(small);
        cx.cv.text(small, edge, y, &job.title, st.muted);
        let no = format!("{} / {}", n + 1, tops.len());
        cx.cv.text(small, pw - edge - cx.cv.width(small, &no), y, &no, st.muted);
        ok &= EndPage(dc) > 0;
        if !ok {
            break;
        }
    }
    EndDoc(dc);
    if ok { Ok(()) } else { Err("The printer stopped".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_never_cut_a_line() {
        let lines: Vec<(i32, i32)> = (0..50).map(|i| (i * 20, i * 20 + 20)).collect();
        let b = breaks(&lines, 210);
        assert_eq!(&b[..3], [0, 200, 400]);
        assert_eq!(b.len(), 5);
        // A picture that doesn't fit goes to the next page, one higher than a page is cut.
        assert_eq!(breaks(&[(0, 20), (30, 180), (190, 300)], 200), [0, 190]);
        assert_eq!(breaks(&[(0, 500)], 200), [0, 200, 400]);
        assert_eq!(breaks(&[], 200), [0]);
    }
}
