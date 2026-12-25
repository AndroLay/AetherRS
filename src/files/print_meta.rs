//! Streaming, header-only print-production metadata & embedded preview extractor for File Explorer.
//!
//! Reads only headers/IFD/bounding boxes/central directory (typically a few KB, never the whole file),
//! so hundreds-of-MB to multi-GB banner/poster files (TIFF, PSD/PSB, PDF, EPS, AI, CDR) never freeze
//! AetherRS File Explorer while still reporting physical print size (cm / m), DPI, and color mode (CMYK / RGB).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use windows::core::PWSTR;
use windows::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_NONE, ASSOCSTR_EXECUTABLE};

use crate::wide::{pcw, to_wide_z};

const MAX_EMBEDDED_THUMB_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default, Debug)]
pub struct PrintMeta {
    pub width_px: Option<u32>,
    pub height_px: Option<u32>,
    pub dpi_x: Option<f32>,
    pub dpi_y: Option<f32>,
    pub width_cm: Option<f64>,
    pub height_cm: Option<f64>,
    pub color_mode: Option<&'static str>,
    pub pages: Option<u32>,
    pub embedded_thumb: Option<Vec<u8>>,
    pub has_embedded_preview: bool,
}

/// Print-shop raster and vector formats that can grow to hundreds of MB or multiple GB.
pub fn is_print_ext(ext: &str) -> bool {
    matches!(ext, "tif" | "tiff" | "psd" | "psb" | "pdf" | "eps" | "ai" | "cdr")
}

/// Vector/layout formats whose preview should only be attempted when an embedded preview exists
/// or a registered Windows app/handler is installed.
pub fn is_vector_print_ext(ext: &str) -> bool {
    matches!(ext, "eps" | "ai" | "cdr")
}

/// Format physical print dimensions cleanly in centimeters (or meters once >= 100 cm).
pub fn format_physical_size(w_cm: f64, h_cm: f64) -> String {
    if w_cm.max(h_cm) >= 100.0 {
        format!("{:.2} \u{00D7} {:.2} m", w_cm / 100.0, h_cm / 100.0)
    } else {
        format!("{:.1} \u{00D7} {:.1} cm", w_cm, h_cm)
    }
}

/// True when Windows has a real desktop executable registered for `.ext` (e.g. CorelDRAW, Illustrator, Inkscape).
pub fn has_registered_app(ext: &str) -> bool {
    let dot = to_wide_z(&format!(".{ext}"));
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_EXECUTABLE,
            pcw(&dot),
            windows::core::PCWSTR::null(),
            Some(PWSTR(buf.as_mut_ptr())),
            &mut len,
        )
    }
    .is_ok();
    if !ok || len <= 1 {
        return false;
    }
    let path = String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]);
    let low = path.to_ascii_lowercase();
    !low.contains("openwith.exe") && Path::new(path.trim()).is_file()
}

/// Extract header-only print metadata (and optional embedded thumbnail) without reading multi-GB pixel data.
pub fn parse(path: &Path, ext: &str) -> Option<PrintMeta> {
    let mut f = File::open(path).ok()?;
    let meta = match ext {
        "tif" | "tiff" => parse_tiff(&mut f),
        "psd" | "psb" => parse_psd(&mut f),
        "pdf" => parse_pdf(&mut f),
        "eps" => parse_eps(&mut f),
        "ai" => parse_ai(&mut f),
        "cdr" => parse_cdr(&mut f),
        _ => return None,
    };
    meta
}

// ---- TIFF & BigTIFF (IFD0 tag seek only) ----

fn rd_u16(b: &[u8], le: bool) -> u16 {
    if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) }
}

fn rd_u32(b: &[u8], le: bool) -> u32 {
    if le {
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    } else {
        u32::from_be_bytes([b[0], b[1], b[2], b[3]])
    }
}

fn rd_u64(b: &[u8], le: bool) -> u64 {
    let arr: [u8; 8] = b[..8].try_into().unwrap_or([0; 8]);
    if le { u64::from_le_bytes(arr) } else { u64::from_be_bytes(arr) }
}

fn read_tiff_rational(f: &mut File, offset: u64, le: bool) -> Option<f64> {
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut buf = [0u8; 8];
    f.read_exact(&mut buf).ok()?;
    let num = rd_u32(&buf[0..4], le) as f64;
    let den = rd_u32(&buf[4..8], le) as f64;
    (den > 0.0).then_some(num / den)
}

fn parse_tiff(f: &mut File) -> Option<PrintMeta> {
    let mut hdr = [0u8; 16];
    let n = f.read(&mut hdr).ok()?;
    if n < 8 {
        return None;
    }
    let le = match &hdr[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let magic = rd_u16(&hdr[2..4], le);
    let big = match magic {
        42 => false,
        43 => true,
        _ => return None,
    };
    let ifd_off = if big {
        if n < 16 {
            return None;
        }
        rd_u64(&hdr[8..16], le)
    } else {
        rd_u32(&hdr[4..8], le) as u64
    };
    f.seek(SeekFrom::Start(ifd_off)).ok()?;

    let count: usize = if big {
        let mut c = [0u8; 8];
        f.read_exact(&mut c).ok()?;
        (rd_u64(&c, le) as usize).min(256)
    } else {
        let mut c = [0u8; 2];
        f.read_exact(&mut c).ok()?;
        (rd_u16(&c, le) as usize).min(256)
    };
    let entry_sz = if big { 20 } else { 12 };
    let mut entries = vec![0u8; count * entry_sz];
    f.read_exact(&mut entries).ok()?;

    let mut width_px: Option<u32> = None;
    let mut height_px: Option<u32> = None;
    let mut photometric: Option<u32> = None;
    let mut x_res_off: Option<u64> = None;
    let mut y_res_off: Option<u64> = None;
    let mut x_res_inline: Option<f64> = None;
    let mut y_res_inline: Option<f64> = None;
    let mut res_unit: u32 = 2; // TIFF default: inches

    for chunk in entries.chunks_exact(entry_sz) {
        let tag = rd_u16(&chunk[0..2], le);
        let ty = rd_u16(&chunk[2..4], le);
        let scalar = || -> u32 {
            let val_slice = if big { &chunk[12..20] } else { &chunk[8..12] };
            match ty {
                3 => rd_u16(&val_slice[0..2], le) as u32, // SHORT
                4 => rd_u32(&val_slice[0..4], le),        // LONG
                16 if big => rd_u64(val_slice, le) as u32,
                _ => rd_u32(&val_slice[0..4], le),
            }
        };
        match tag {
            256 => width_px = Some(scalar()),
            257 => height_px = Some(scalar()),
            262 => photometric = Some(scalar()),
            282 => {
                if big && ty == 5 {
                    let num = rd_u32(&chunk[12..16], le) as f64;
                    let den = rd_u32(&chunk[16..20], le) as f64;
                    if den > 0.0 {
                        x_res_inline = Some(num / den);
                    }
                } else {
                    x_res_off = Some(if big { rd_u64(&chunk[12..20], le) } else { rd_u32(&chunk[8..12], le) as u64 });
                }
            }
            283 => {
                if big && ty == 5 {
                    let num = rd_u32(&chunk[12..16], le) as f64;
                    let den = rd_u32(&chunk[16..20], le) as f64;
                    if den > 0.0 {
                        y_res_inline = Some(num / den);
                    }
                } else {
                    y_res_off = Some(if big { rd_u64(&chunk[12..20], le) } else { rd_u32(&chunk[8..12], le) as u64 });
                }
            }
            296 => res_unit = scalar(),
            _ => {}
        }
    }

    let x_raw = x_res_inline.or_else(|| x_res_off.and_then(|o| read_tiff_rational(f, o, le)));
    let y_raw = y_res_inline.or_else(|| y_res_off.and_then(|o| read_tiff_rational(f, o, le)));
    let to_dpi = |v: f64| -> Option<f32> {
        if v <= 0.1 || v > 100_000.0 {
            return None;
        }
        match res_unit {
            2 => Some(v as f32),
            3 => Some((v * 2.54) as f32), // pixels per cm -> DPI
            _ => None,
        }
    };
    let dpi_x = x_raw.and_then(to_dpi);
    let dpi_y = y_raw.and_then(to_dpi).or(dpi_x);
    let (width_cm, height_cm) = match (width_px, height_px, dpi_x, dpi_y) {
        (Some(w), Some(h), Some(dx), Some(dy)) if dx > 0.5 && dy > 0.5 => {
            (Some(w as f64 / dx as f64 * 2.54), Some(h as f64 / dy as f64 * 2.54))
        }
        _ => (None, None),
    };
    let color_mode = match photometric {
        Some(5) => Some("CMYK"),
        Some(2) => Some("RGB"),
        Some(0 | 1) => Some("Grayscale"),
        Some(3) => Some("Indexed"),
        Some(6) => Some("YCbCr"),
        Some(8 | 9 | 10) => Some("Lab"),
        _ => None,
    };

    Some(PrintMeta {
        width_px,
        height_px,
        dpi_x,
        dpi_y,
        width_cm,
        height_cm,
        color_mode,
        pages: None,
        embedded_thumb: None,
        has_embedded_preview: false,
    })
}

// ---- Adobe PSD / PSB (26-byte header + Image Resources 0x03ED DPI & 0x040C JPEG thumbnail) ----

fn parse_psd(f: &mut File) -> Option<PrintMeta> {
    let mut hdr = [0u8; 26];
    f.read_exact(&mut hdr).ok()?;
    if &hdr[0..4] != b"8BPS" {
        return None;
    }
    let ver = u16::from_be_bytes([hdr[4], hdr[5]]);
    if ver != 1 && ver != 2 {
        return None;
    }
    let height = u32::from_be_bytes([hdr[14], hdr[15], hdr[16], hdr[17]]);
    let width = u32::from_be_bytes([hdr[18], hdr[19], hdr[20], hdr[21]]);
    let mode_id = u16::from_be_bytes([hdr[24], hdr[25]]);
    let color_mode = match mode_id {
        0 => Some("Bitmap"),
        1 => Some("Grayscale"),
        2 => Some("Indexed"),
        3 => Some("RGB"),
        4 => Some("CMYK"),
        7 => Some("Multichannel"),
        8 => Some("Duotone"),
        9 => Some("Lab"),
        _ => None,
    };

    // Skip Color Mode Data section.
    let mut len4 = [0u8; 4];
    let mut dpi_x: Option<f32> = None;
    let mut dpi_y: Option<f32> = None;
    let mut thumb: Option<Vec<u8>> = None;

    if f.read_exact(&mut len4).is_ok() {
        let cm_len = u32::from_be_bytes(len4) as u64;
        if f.seek(SeekFrom::Current(cm_len as i64)).is_ok() && f.read_exact(&mut len4).is_ok() {
            let res_len = (u32::from_be_bytes(len4) as usize).min(8 * 1024 * 1024);
            let start = f.stream_position().unwrap_or(0);
            let end = start.saturating_add(res_len as u64);
            while f.stream_position().unwrap_or(end) + 12 <= end {
                let mut sig = [0u8; 4];
                if f.read_exact(&mut sig).is_err() || &sig != b"8BIM" {
                    break;
                }
                let mut id_b = [0u8; 2];
                if f.read_exact(&mut id_b).is_err() {
                    break;
                }
                let res_id = u16::from_be_bytes(id_b);
                let mut name_len = [0u8; 1];
                if f.read_exact(&mut name_len).is_err() {
                    break;
                }
                // Pascal string padded to even total length (1 + name_len).
                let pad_name = name_len[0] as usize + usize::from((name_len[0] as usize + 1) % 2 != 0);
                if f.seek(SeekFrom::Current(pad_name as i64)).is_err() {
                    break;
                }
                if f.read_exact(&mut len4).is_err() {
                    break;
                }
                let sz = u32::from_be_bytes(len4) as usize;
                let data_pos = f.stream_position().unwrap_or(end);
                let next_pos = data_pos.saturating_add(sz as u64 + u64::from(sz % 2 != 0));
                if next_pos > end {
                    break;
                }
                if res_id == 0x03ED && sz >= 16 {
                    // ResolutionInfo: hRes (fixed 16.16), hResUnit (1=px/in, 2=px/cm), widthUnit, vRes, vResUnit
                    let mut rb = [0u8; 16];
                    if f.read_exact(&mut rb).is_ok() {
                        let hx = u32::from_be_bytes([rb[0], rb[1], rb[2], rb[3]]) as f32 / 65536.0;
                        let hu = u16::from_be_bytes([rb[4], rb[5]]);
                        let vy = u32::from_be_bytes([rb[8], rb[9], rb[10], rb[11]]) as f32 / 65536.0;
                        let vu = u16::from_be_bytes([rb[12], rb[13]]);
                        if hx > 1.0 && hx < 50_000.0 {
                            dpi_x = Some(if hu == 2 { hx * 2.54 } else { hx });
                        }
                        if vy > 1.0 && vy < 50_000.0 {
                            dpi_y = Some(if vu == 2 { vy * 2.54 } else { vy });
                        }
                    }
                } else if (res_id == 0x040C || res_id == 0x0409) && sz > 28 && sz <= MAX_EMBEDDED_THUMB_BYTES && thumb.is_none() {
                    let mut th_hdr = [0u8; 28];
                    if f.read_exact(&mut th_hdr).is_ok() {
                        let fmt = u32::from_be_bytes([th_hdr[0], th_hdr[1], th_hdr[2], th_hdr[3]]);
                        if fmt == 1 {
                            // Format 1 = JPEG thumbnail data immediately following the 28-byte header.
                            let mut jpg = vec![0u8; sz - 28];
                            if f.read_exact(&mut jpg).is_ok() && jpg.starts_with(&[0xFF, 0xD8]) {
                                thumb = Some(jpg);
                            }
                        }
                    }
                }
                if f.seek(SeekFrom::Start(next_pos)).is_err() {
                    break;
                }
            }
        }
    }

    let dpi_y = dpi_y.or(dpi_x);
    let (width_cm, height_cm) = match (dpi_x, dpi_y) {
        (Some(dx), Some(dy)) if dx > 0.5 && dy > 0.5 && width > 0 && height > 0 => {
            (Some(width as f64 / dx as f64 * 2.54), Some(height as f64 / dy as f64 * 2.54))
        }
        _ => (None, None),
    };
    let has_embedded_preview = thumb.is_some();
    Some(PrintMeta {
        width_px: (width > 0).then_some(width),
        height_px: (height > 0).then_some(height),
        dpi_x,
        dpi_y,
        width_cm,
        height_cm,
        color_mode,
        pages: None,
        embedded_thumb: thumb,
        has_embedded_preview,
    })
}

// ---- PDF & PDF-compatible AI (head + tail 64 KB bounded scan) ----

fn parse_pdf_box(text: &str, key: &str) -> Option<(f64, f64)> {
    let idx = text.find(key)?;
    let rest = &text[idx + key.len()..];
    let lb = rest.find('[')?;
    let rb = rest[lb + 1..].find(']')?;
    let nums: Vec<f64> = rest[lb + 1..lb + 1 + rb]
        .split_whitespace()
        .filter_map(|t| t.parse::<f64>().ok())
        .collect();
    if nums.len() >= 4 {
        let w_pt = (nums[2] - nums[0]).abs();
        let h_pt = (nums[3] - nums[1]).abs();
        if w_pt > 1.0 && h_pt > 1.0 {
            // 1 PostScript point = 1/72 inch = 2.54 / 72 cm
            return Some((w_pt * 2.54 / 72.0, h_pt * 2.54 / 72.0));
        }
    }
    None
}

fn parse_pdf_count(text: &str) -> Option<u32> {
    let mut best: Option<u32> = None;
    let mut rest = text;
    while let Some(i) = rest.find("/Count ") {
        rest = &rest[i + 7..];
        let num_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = num_str.parse::<u32>() {
            if n > 0 && n < 500_000 {
                best = Some(best.map_or(n, |b| b.max(n)));
            }
        }
    }
    best
}

fn parse_pdf(f: &mut File) -> Option<PrintMeta> {
    let len = f.metadata().ok()?.len();
    let head_len = (len as usize).min(65536);
    let mut head = vec![0u8; head_len];
    let n = f.read(&mut head).ok()?;
    head.truncate(n);
    if !head.starts_with(b"%PDF-") {
        return None;
    }
    let mut sample = String::from_utf8_lossy(&head).into_owned();
    if len > 65536 {
        let tail_start = len.saturating_sub(65536);
        if f.seek(SeekFrom::Start(tail_start)).is_ok() {
            let mut tail = vec![0u8; 65536];
            if let Ok(tn) = f.read(&mut tail) {
                sample.push('\n');
                sample.push_str(&String::from_utf8_lossy(&tail[..tn]));
            }
        }
    }
    let dims_cm = parse_pdf_box(&sample, "/CropBox").or_else(|| parse_pdf_box(&sample, "/MediaBox"));
    let color_mode = if sample.contains("/DeviceCMYK") || sample.contains("/CMYK") || sample.contains("ISO Coated") || sample.contains("FOGRA") {
        Some("CMYK")
    } else if sample.contains("/DeviceRGB") || sample.contains("sRGB") {
        Some("RGB")
    } else if sample.contains("/DeviceGray") {
        Some("Grayscale")
    } else {
        None
    };
    let pages = parse_pdf_count(&sample);
    Some(PrintMeta {
        width_px: None,
        height_px: None,
        dpi_x: None,
        dpi_y: None,
        width_cm: dims_cm.map(|d| d.0),
        height_cm: dims_cm.map(|d| d.1),
        color_mode,
        pages,
        embedded_thumb: None,
        has_embedded_preview: false,
    })
}

// ---- EPS & PostScript AI ----

fn parse_ps_bbox(text: &str) -> Option<(f64, f64)> {
    for marker in ["%%HiResBoundingBox:", "%%BoundingBox:"] {
        if let Some(pos) = text.find(marker) {
            let line = text[pos + marker.len()..].lines().next().unwrap_or("");
            let nums: Vec<f64> = line.split_whitespace().filter_map(|s| s.parse::<f64>().ok()).collect();
            if nums.len() >= 4 {
                let w_pt = (nums[2] - nums[0]).abs();
                let h_pt = (nums[3] - nums[1]).abs();
                if w_pt > 1.0 && h_pt > 1.0 {
                    return Some((w_pt * 2.54 / 72.0, h_pt * 2.54 / 72.0));
                }
            }
        }
    }
    None
}

fn parse_eps(f: &mut File) -> Option<PrintMeta> {
    let mut head = [0u8; 32];
    let n = f.read(&mut head).ok()?;
    if n < 16 {
        return None;
    }
    let (ps_off, tiff_off, tiff_len) = if head[0..4] == [0xC5, 0xD0, 0xD3, 0xC6] && n >= 28 {
        // DOS Binary EPS header
        let ps_o = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as u64;
        let tf_o = u32::from_le_bytes([head[20], head[21], head[22], head[23]]) as u64;
        let tf_l = u32::from_le_bytes([head[24], head[25], head[26], head[27]]) as usize;
        (ps_o, tf_o, tf_l)
    } else {
        (0u64, 0u64, 0usize)
    };

    f.seek(SeekFrom::Start(ps_off)).ok()?;
    let mut ps_buf = vec![0u8; 32768];
    let pn = f.read(&mut ps_buf).ok()?;
    let text = String::from_utf8_lossy(&ps_buf[..pn]);
    let dims_cm = parse_ps_bbox(&text);
    let color_mode = if text.contains("%%DocumentProcessColors: Cyan")
        || text.contains("Cyan Magenta Yellow")
        || text.contains("CMYK")
    {
        Some("CMYK")
    } else if text.contains("RGB") {
        Some("RGB")
    } else {
        None
    };

    let mut embedded_thumb = None;
    if tiff_off > 0 && tiff_len > 16 && tiff_len <= MAX_EMBEDDED_THUMB_BYTES {
        if f.seek(SeekFrom::Start(tiff_off)).is_ok() {
            let mut tb = vec![0u8; tiff_len];
            if f.read_exact(&mut tb).is_ok() {
                embedded_thumb = Some(tb);
            }
        }
    }
    let has_embedded_preview = embedded_thumb.is_some();
    Some(PrintMeta {
        width_px: None,
        height_px: None,
        dpi_x: None,
        dpi_y: None,
        width_cm: dims_cm.map(|d| d.0),
        height_cm: dims_cm.map(|d| d.1),
        color_mode,
        pages: None,
        embedded_thumb,
        has_embedded_preview,
    })
}

fn parse_ai(f: &mut File) -> Option<PrintMeta> {
    let mut sig = [0u8; 8];
    let n = f.read(&mut sig).ok()?;
    f.seek(SeekFrom::Start(0)).ok()?;
    if n >= 5 && &sig[..5] == b"%PDF-" {
        parse_pdf(f)
    } else {
        parse_eps(f)
    }
}

// ---- CorelDRAW CDR (ZIP X4+ embedded thumbnail check via Central Directory at EOF, or legacy RIFF) ----

fn parse_cdr(f: &mut File) -> Option<PrintMeta> {
    let len = f.metadata().ok()?.len();
    let mut sig = [0u8; 12];
    let n = f.read(&mut sig).ok()?;
    if n < 4 {
        return None;
    }
    // CorelDRAW X4+ uses a standard ZIP container with `metadata/thumbnails/thumbnail.png` or `previews/thumbnail.png`.
    if &sig[0..4] == b"PK\x03\x04" {
        let tail_sz = (len as usize).min(65558);
        let tail_off = len.saturating_sub(tail_sz as u64);
        f.seek(SeekFrom::Start(tail_off)).ok()?;
        let mut tail = vec![0u8; tail_sz];
        f.read_exact(&mut tail).ok()?;
        // Find End of Central Directory signature PK\x05\x06 from the back.
        let eocd_pos = (0..tail.len().saturating_sub(21))
            .rev()
            .find(|&i| tail[i..i + 4] == [0x50, 0x4B, 0x05, 0x06])?;
        let cd_size = u32::from_le_bytes([tail[eocd_pos + 12], tail[eocd_pos + 13], tail[eocd_pos + 14], tail[eocd_pos + 15]]) as usize;
        let cd_off = u32::from_le_bytes([tail[eocd_pos + 16], tail[eocd_pos + 17], tail[eocd_pos + 18], tail[eocd_pos + 19]]) as u64;
        if cd_size == 0 || cd_size > 2 * 1024 * 1024 {
            return Some(PrintMeta::default());
        }
        f.seek(SeekFrom::Start(cd_off)).ok()?;
        let mut cd = vec![0u8; cd_size];
        f.read_exact(&mut cd).ok()?;

        let mut pos = 0usize;
        let mut has_embedded_preview = false;
        let mut embedded_thumb = None;
        while pos + 46 <= cd.len() {
            if cd[pos..pos + 4] != [0x50, 0x4B, 0x01, 0x02] {
                break;
            }
            let method = u16::from_le_bytes([cd[pos + 10], cd[pos + 11]]);
            let comp_sz = u32::from_le_bytes([cd[pos + 20], cd[pos + 21], cd[pos + 22], cd[pos + 23]]) as usize;
            let name_len = u16::from_le_bytes([cd[pos + 28], cd[pos + 29]]) as usize;
            let extra_len = u16::from_le_bytes([cd[pos + 30], cd[pos + 31]]) as usize;
            let comm_len = u16::from_le_bytes([cd[pos + 32], cd[pos + 33]]) as usize;
            let local_off = u32::from_le_bytes([cd[pos + 42], cd[pos + 43], cd[pos + 44], cd[pos + 45]]) as u64;
            let name_end = (pos + 46 + name_len).min(cd.len());
            let entry_name = String::from_utf8_lossy(&cd[pos + 46..name_end]).to_ascii_lowercase();
            pos = pos + 46 + name_len + extra_len + comm_len;

            if (entry_name.contains("thumbnail") || entry_name.contains("preview"))
                && (entry_name.ends_with(".png") || entry_name.ends_with(".bmp") || entry_name.ends_with(".jpg"))
            {
                has_embedded_preview = true;
                // Extract uncompressed (STORED, method 0) thumbnails directly without needing zlib.
                if method == 0 && comp_sz > 16 && comp_sz <= MAX_EMBEDDED_THUMB_BYTES && embedded_thumb.is_none() {
                    if f.seek(SeekFrom::Start(local_off)).is_ok() {
                        let mut lh = [0u8; 30];
                        if f.read_exact(&mut lh).is_ok() && lh[0..4] == [0x50, 0x4B, 0x03, 0x04] {
                            let ln = u16::from_le_bytes([lh[26], lh[27]]) as u64;
                            let le = u16::from_le_bytes([lh[28], lh[29]]) as u64;
                            if f.seek(SeekFrom::Start(local_off + 30 + ln + le)).is_ok() {
                                let mut img = vec![0u8; comp_sz];
                                if f.read_exact(&mut img).is_ok() {
                                    embedded_thumb = Some(img);
                                }
                            }
                        }
                    }
                }
            }
        }
        return Some(PrintMeta {
            has_embedded_preview,
            embedded_thumb,
            ..Default::default()
        });
    }
    if n >= 12 && &sig[0..4] == b"RIFF" && &sig[8..11] == b"CDR" {
        return Some(PrintMeta::default());
    }
    None
}
