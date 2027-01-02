//! Formatting helpers (relative Modified dates, thousand-separated counts) and the
//! Quick Details / Preview Pane (~300 DIP right sidebar) with text/code snippet preview,
//! WIC image thumbnail preview, full metadata, and primary action buttons.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

use aether_core::fmt::fmt_bytes;

use crate::canvas::{Canvas, Color, Font, Rect};
use crate::wide::{pcw, to_wide_z};
use super::icons::{self, FileKind};
use super::Hit;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

/// Format an integer with comma thousand separators (e.g. `1,658,589`).
pub fn fmt_num(n: usize) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Current local calendar date `(year, month, day)` and day ordinal for relative date formatting.
#[derive(Clone, Copy)]
pub struct Today {
    pub ordinal: i32,
}

impl Today {
    pub fn now() -> Today {
        let st = unsafe { GetLocalTime() };
        Today { ordinal: civil_days(st.wYear as i32, st.wMonth as u32, st.wDay as u32) }
    }
}

/// Howard Hinnant's civil-from-days / days-from-civil algorithm (exact Gregorian day ordinal).
fn civil_days(y: i32, m: u32, d: u32) -> i32 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i32 - 719468
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn ft_to_local(ft_100ns: u64) -> Option<SYSTEMTIME> {
    if ft_100ns == 0 {
        return None;
    }
    let ft = FILETIME {
        dwLowDateTime: (ft_100ns & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (ft_100ns >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    unsafe {
        FileTimeToSystemTime(&ft, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    Some(local)
}

fn fmt_local(st: SYSTEMTIME, today: Today) -> String {
    let ord = civil_days(st.wYear as i32, st.wMonth as u32, st.wDay as u32);
    let diff = today.ordinal - ord;
    if diff == 0 {
        format!("Today {:02}:{:02}", st.wHour, st.wMinute)
    } else if diff == 1 {
        "Yesterday".to_string()
    } else if (2..=6).contains(&diff) {
        format!("{diff} days ago")
    } else {
        let mon = MONTHS.get((st.wMonth as usize).saturating_sub(1)).copied().unwrap_or("Jan");
        format!("{mon} {}, {}", st.wDay, st.wYear)
    }
}

/// Format an index timestamp (minutes since 1601 UTC) into a crisp relative label (`Today 13:42`, `Yesterday`, `2 days ago`, `Dec 28, 2026`).
pub fn fmt_modified_mins(mins: u32, today: Today) -> String {
    if mins == 0 {
        return "\u{2014}".to_string();
    }
    let ft = (mins as u64).saturating_mul(600_000_000);
    ft_to_local(ft).map(|st| fmt_local(st, today)).unwrap_or_else(|| "\u{2014}".to_string())
}

fn fmt_systime(t: SystemTime, today: Today) -> String {
    const EPOCH_DIFF_SECS: u64 = 11_644_473_600;
    let Ok(dur) = t.duration_since(UNIX_EPOCH) else { return "\u{2014}".to_string() };
    let ft = (dur.as_secs() + EPOCH_DIFF_SECS).saturating_mul(10_000_000);
    ft_to_local(ft).map(|st| fmt_local(st, today)).unwrap_or_else(|| "\u{2014}".to_string())
}

/// Cached Quick Details / Preview content for the currently selected item.
pub enum PreviewMedia {
    None,
    Text(Vec<String>),
    Image { px: Vec<u32>, w: i32, h: i32 },
}

pub struct PreviewCache {
    pub path: PathBuf,
    pub name: String,
    pub kind: FileKind,
    pub type_label: String,
    pub size_bytes: Option<u64>,
    pub modified: String,
    pub created: String,
    pub media: PreviewMedia,
}

impl PreviewCache {
    pub fn load(path: &Path, is_dir: bool, indexed_size: u64, indexed_mins: u32, today: Today) -> PreviewCache {
        let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned());
        let kind = FileKind::classify(&name, is_dir);
        let type_label = FileKind::type_label(&name, is_dir);
        let meta = fs::metadata(path).ok();
        let size_bytes = if is_dir {
            None
        } else {
            Some(meta.as_ref().map(|m| m.len()).unwrap_or(indexed_size))
        };
        let modified = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .map(|t| fmt_systime(t, today))
            .unwrap_or_else(|| fmt_modified_mins(indexed_mins, today));
        let created = meta
            .as_ref()
            .and_then(|m| m.created().ok())
            .map(|t| fmt_systime(t, today))
            .unwrap_or_else(|| "\u{2014}".to_string());

        let media = if is_dir {
            PreviewMedia::None
        } else if matches!(kind, FileKind::Code | FileKind::Config | FileKind::Document) && !name.to_ascii_lowercase().ends_with(".pdf") && !name.to_ascii_lowercase().ends_with(".docx") && !name.to_ascii_lowercase().ends_with(".xlsx") {
            read_text_snippet(path).map(PreviewMedia::Text).unwrap_or(PreviewMedia::None)
        } else if kind == FileKind::Image {
            load_image_thumb(path, 272, 168)
                .map(|(px, w, h)| PreviewMedia::Image { px, w, h })
                .unwrap_or(PreviewMedia::None)
        } else {
            PreviewMedia::None
        };

        PreviewCache {
            path: path.to_path_buf(),
            name,
            kind,
            type_label,
            size_bytes,
            modified,
            created,
            media,
        }
    }
}

fn read_text_snippet(path: &Path) -> Option<Vec<String>> {
    let mut f = File::open(path).ok()?;
    let mut buf = vec![0u8; 4096];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    if buf.is_empty() || buf.iter().take(512).any(|&b| b == 0) {
        return None;
    }
    let text = String::from_utf8_lossy(&buf);
    let lines: Vec<String> = text
        .lines()
        .take(12)
        .map(|l| l.replace('\t', "    ").chars().take(64).collect())
        .collect();
    if lines.is_empty() { None } else { Some(lines) }
}

fn load_image_thumb(path: &Path, max_w: u32, max_h: u32) -> Option<(Vec<u32>, i32, i32)> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let pw = to_wide_z(&path.to_string_lossy());
        let dec = factory
            .CreateDecoderFromFilename(pcw(&pw), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut sw, mut sh) = (0u32, 0u32);
        frame.GetSize(&mut sw, &mut sh).ok()?;
        if sw == 0 || sh == 0 {
            return None;
        }
        let scale = (max_w as f32 / sw as f32).min(max_h as f32 / sh as f32).min(1.0);
        let dw = ((sw as f32 * scale).round() as u32).max(1);
        let dh = ((sh as f32 * scale).round() as u32).max(1);
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler.Initialize(&frame, dw, dh, WICBitmapInterpolationModeFant).ok()?;
        let conv = factory.CreateFormatConverter().ok()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)
            .ok()?;
        let mut pixels = vec![0u32; (dw * dh) as usize];
        let stride = dw * 4;
        let bytes = std::slice::from_raw_parts_mut(pixels.as_mut_ptr() as *mut u8, pixels.len() * 4);
        conv.CopyPixels(std::ptr::null(), stride, bytes).ok()?;
        Some((pixels, dw as i32, dh as i32))
    }
}

/// Paint the right-hand Quick Details / Preview Pane (~300 DIP) matching the Obsidian Standard layout.
pub fn paint_pane(
    c: &Canvas,
    pane: Rect,
    scale: f32,
    dark: bool,
    accent: Color,
    hover: Option<usize>,
    pv: Option<&PreviewCache>,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let text = if dark { rgba(244, 245, 250, 1.0) } else { rgba(22, 24, 30, 1.0) };
    let sub = if dark { rgba(154, 160, 174, 1.0) } else { rgba(96, 102, 116, 1.0) };
    let surface = if dark { rgba(255, 255, 255, 0.045) } else { rgba(255, 255, 255, 0.88) };
    let code_bg = if dark { rgba(12, 13, 18, 0.72) } else { rgba(240, 242, 248, 0.96) };
    let border = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.09) };
    let btn_bg = if dark { rgba(255, 255, 255, 0.075) } else { rgba(245, 246, 250, 0.96) };
    let btn_hov = if dark { rgba(255, 255, 255, 0.14) } else { rgba(232, 234, 242, 1.0) };

    crate::chrome::draw_card(c, pane, 12.0, dark, surface, border);

    let f_title = Font::new("Segoe UI Variable Text", 13.5, 600, false, scale);
    let f_sub = Font::new("Segoe UI Variable Text", 11.0, 400, false, scale);
    let f_val = Font::new("Segoe UI Variable Text", 11.0, 500, false, scale);
    let f_btn = Font::new("Segoe UI Variable Text", 11.5, 600, true, scale);
    let f_code = Font::new("Cascadia Mono", 10.0, 400, false, scale);

    let Some(info) = pv else {
        let f_empty = Font::new("Segoe UI Variable Text", 12.0, 400, true, scale);
        c.text("Select an item to preview", &f_empty, pane, sub);
        return;
    };

    let inner_l = pane.left + 14.0;
    let inner_r = pane.right - 14.0;
    let mut y = pane.top + 14.0;

    // Preview box (code/text snippet, image thumbnail, or crisp centered large vector icon)
    let pv_h = ((pane.bottom - pane.top) * 0.34).clamp(112.0, 178.0);
    let pv_box = Rect { left: inner_l, top: y, right: inner_r, bottom: y + pv_h };
    c.fill(pv_box, 8.0, code_bg);
    c.stroke(pv_box, 8.0, border, 1.0);
    c.set_clip(Some(pv_box));
    match &info.media {
        PreviewMedia::Text(lines) => {
            let mut ly = pv_box.top + 8.0;
            let num_col = if dark { rgba(114, 120, 138, 0.85) } else { rgba(128, 134, 150, 0.9) };
            let kw_col = if dark { rgba(140, 184, 255, 0.96) } else { rgba(34, 86, 184, 0.96) };
            for (idx, line) in lines.iter().enumerate() {
                if ly + 13.0 > pv_box.bottom - 4.0 {
                    break;
                }
                let ln = format!("{:>2}", idx + 1);
                c.text(crate::lang::keep(&ln), &f_code, Rect { left: pv_box.left + 8.0, top: ly, right: pv_box.left + 26.0, bottom: ly + 14.0 }, num_col);
                let col = if line.trim_start().starts_with("pub ") || line.trim_start().starts_with("fn ") || line.trim_start().starts_with("struct ") || line.trim_start().starts_with('#') {
                    kw_col
                } else {
                    text
                };
                c.text(crate::lang::keep(line), &f_code, Rect { left: pv_box.left + 32.0, top: ly, right: pv_box.right - 8.0, bottom: ly + 14.0 }, col);
                ly += 14.0;
            }
        }
        PreviewMedia::Image { px, w, h } => {
            let img_r = Rect { left: pv_box.left + 6.0, top: pv_box.top + 6.0, right: pv_box.right - 6.0, bottom: pv_box.bottom - 6.0 };
            c.image_fill(px, *w, *h, img_r, false, true, false, 6.0, 1.0);
        }
        PreviewMedia::None => {
            let ic_s = 48.0;
            let cx = (pv_box.left + pv_box.right) * 0.5;
            let cy = (pv_box.top + pv_box.bottom) * 0.5;
            icons::draw_file_icon(
                c,
                info.kind,
                Rect { left: cx - ic_s * 0.5, top: cy - ic_s * 0.5, right: cx + ic_s * 0.5, bottom: cy + ic_s * 0.5 },
                dark,
            );
        }
    }
    c.set_clip(None);
    y = pv_box.bottom + 14.0;

    // File icon + filename header
    let ic_r = Rect { left: inner_l, top: y + 1.0, right: inner_l + 20.0, bottom: y + 21.0 };
    icons::draw_file_icon(c, info.kind, ic_r, dark);
    c.text(crate::lang::keep(&info.name), &f_title, Rect { left: inner_l + 26.0, top: y, right: inner_r, bottom: y + 22.0 }, text);
    y += 30.0;

    // Key-value metadata table
    let size_str = match info.size_bytes {
        Some(sz) => format!("{} ({} bytes)", fmt_bytes(sz), fmt_num(sz as usize)),
        None => "\u{2014}".to_string(),
    };
    let path_str = info.path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| info.path.to_string_lossy().into_owned());
    let rows: [(&str, &str); 5] = [
        ("Type", &info.type_label),
        ("Size", &size_str),
        ("Modified", &info.modified),
        ("Created", &info.created),
        ("Path", &path_str),
    ];
    let btn_area_h = 84.0;
    let max_meta_y = pane.bottom - btn_area_h - 8.0;
    for (label, val) in rows {
        if y + 20.0 > max_meta_y {
            break;
        }
        c.text(label, &f_sub, Rect { left: inner_l, top: y, right: inner_l + 68.0, bottom: y + 18.0 }, sub);
        if label == "Path" {
            // Wrap long path cleanly across up to 2 lines
            let w_avail = inner_r - (inner_l + 70.0);
            if c.text_w(crate::lang::keep(val), &f_val) <= w_avail || y + 36.0 > max_meta_y {
                c.text(crate::lang::keep(val), &f_val, Rect { left: inner_l + 70.0, top: y, right: inner_r, bottom: y + 18.0 }, text);
                y += 22.0;
            } else {
                let mid = val.len() / 2;
                let split = val[..mid].rfind('\\').map(|i| i + 1).unwrap_or_else(|| {
                    let mut m = mid;
                    while m > 0 && !val.is_char_boundary(m) { m -= 1; }
                    m
                });
                c.text(crate::lang::keep(&val[..split]), &f_val, Rect { left: inner_l + 70.0, top: y, right: inner_r, bottom: y + 18.0 }, text);
                c.text(crate::lang::keep(&val[split..]), &f_val, Rect { left: inner_l + 70.0, top: y + 16.0, right: inner_r, bottom: y + 34.0 }, text);
                y += 38.0;
            }
        } else {
            c.text(crate::lang::keep(val), &f_val, Rect { left: inner_l + 70.0, top: y, right: inner_r, bottom: y + 18.0 }, text);
            y += 22.0;
        }
    }

    // Bottom primary action buttons: full-width primary "Open" + two secondary buttons "Show in Folder" & "Copy Path"
    let b2_b = pane.bottom - 14.0;
    let b2_t = b2_b - 32.0;
    let b1_b = b2_t - 8.0;
    let b1_t = b1_b - 34.0;

    let open_r = Rect { left: inner_l, top: b1_t, right: inner_r, bottom: b1_b };
    let oi = hits.len();
    let open_bg = if hover == Some(oi) {
        Color {
            r: (accent.r + 0.08).min(1.0),
            g: (accent.g + 0.08).min(1.0),
            b: (accent.b + 0.08).min(1.0),
            a: 1.0,
        }
    } else {
        accent
    };
    c.fill(open_r, 8.0, open_bg);
    c.text("Open", &f_btn, open_r, rgba(255, 255, 255, 1.0));
    hits.push((open_r, Hit::PreviewOpen));

    let half_w = ((inner_r - inner_l) - 8.0) * 0.5;
    let rev_r = Rect { left: inner_l, top: b2_t, right: inner_l + half_w, bottom: b2_b };
    let ri = hits.len();
    c.fill(rev_r, 8.0, if hover == Some(ri) { btn_hov } else { btn_bg });
    c.stroke(rev_r, 8.0, border, 1.0);
    c.text("Show in Folder", &f_btn, rev_r, text);
    hits.push((rev_r, Hit::PreviewReveal));

    let cp_r = Rect { left: rev_r.right + 8.0, top: b2_t, right: inner_r, bottom: b2_b };
    let ci = hits.len();
    c.fill(cp_r, 8.0, if hover == Some(ci) { btn_hov } else { btn_bg });
    c.stroke(cp_r, 8.0, border, 1.0);
    c.text("Copy Path", &f_btn, cp_r, text);
    hits.push((cp_r, Hit::PreviewCopy));
}
