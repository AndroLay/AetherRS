//! Pure-Rust extended image format decoders (PSD, TGA, Radiance HDR, Apple ICNS)
//! returning top-down premultiplied BGRA pixels plus optional multi-resolution layer metadata.

use windows::core::Interface;
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory, IWICPalette,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::IStream;

const MAX_DIM: u32 = 16_384;
const MAX_PIXELS: u64 = 64_000_000;

/// Decoded image returned by a native pure-Rust decoder.
pub struct NativeDecoded {
    pub w: u32,
    pub h: u32,
    /// Premultiplied BGRA, stride `w * 4`.
    pub px: Vec<u8>,
    /// Optional resolution/frame layers `(label, w, h, pbgra)`.
    pub layers: Vec<(String, u32, u32, Vec<u8>)>,
}

/// Returns true if `ext` (lowercase without dot) is handled by our native decoders.
pub fn is_native_ext(ext: &str) -> bool {
    matches!(ext, "psd" | "tga" | "hdr" | "icns" | "svg")
}

/// Returns true if `ext` is a camera RAW format that may contain an embedded full-size JPEG preview.
pub fn is_raw_ext(ext: &str) -> bool {
    matches!(ext, "cr2" | "cr3" | "nef" | "arw" | "dng" | "raf" | "orf" | "rw2")
}

/// Decode a PSD, TGA, Radiance HDR, Apple ICNS, or SVG file into premultiplied BGRA.
pub fn decode_native(f: &IWICImagingFactory, path: &str) -> Result<NativeDecoded, String> {
    let ext = super::img::ext_of(path);
    let max_bytes: u64 = if ext == "svg" { 16 * 1024 * 1024 } else { 160 * 1024 * 1024 };
    let meta = std::fs::metadata(path).map_err(|e| format!("Could not read file: {e}"))?;
    if meta.len() > max_bytes {
        return Err(format!("File is too large for native .{ext} decoding ({} MB limit).", max_bytes / (1024 * 1024)));
    }
    let data = std::fs::read(path).map_err(|e| format!("Could not read file: {e}"))?;
    match ext.as_str() {
        "psd" => decode_psd(&data),
        "tga" => decode_tga(&data),
        "hdr" => decode_hdr(&data),
        "icns" => decode_icns(f, &data),
        "svg" => decode_svg(f, &data),
        _ => Err(format!("Unsupported native format: .{ext}")),
    }
}

/// Extract and decode the largest embedded JPEG preview inside a Camera RAW file (`CR2/CR3/NEF/ARW/DNG/RAF/ORF/RW2`).
pub fn decode_raw_preview(f: &IWICImagingFactory, path: &str) -> Result<NativeDecoded, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Could not read RAW file: {e}"))?;
    if meta.len() > 160 * 1024 * 1024 {
        return Err("RAW file is too large for embedded preview extraction.".into());
    }
    let data = std::fs::read(path).map_err(|e| format!("Could not read RAW file: {e}"))?;
    // Scan for embedded JPEG SOI (`FF D8 FF E0/E1/DB/C0`) .. EOI (`FF D9`) segments and pick the largest valid one.
    let mut best: Option<(Vec<u8>, u32, u32)> = None;
    let mut pos = 0usize;
    let mut tries = 0usize;
    let mut scanned = 0usize;
    while pos + 16 < data.len() && tries < 24 && scanned < 64 {
        let Some(rel) = data[pos..].windows(3).position(|w| w == [0xFF, 0xD8, 0xFF]) else {
            break;
        };
        scanned += 1;
        let start = pos + rel;
        let next_m = data.get(start + 3).copied().unwrap_or(0);
        if matches!(next_m, 0xE0 | 0xE1 | 0xE2 | 0xDB | 0xC0 | 0xC2 | 0xFE) {
            // Find matching EOI (`FF D9`) within a reasonable window (up to 12 MB).
            let max_end = (start + 12 * 1024 * 1024).min(data.len());
            // Search backward from a plausible end or forward past the header for EOI.
            let mut scan = start + 4;
            let mut eoi = None;
            while scan + 2 <= max_end {
                if data[scan] == 0xFF && data[scan + 1] == 0xD9 {
                    eoi = Some(scan + 2);
                    // Only accept substantial previews (> 8 KB) to skip tiny 160x120 EXIF thumbnails when larger exists.
                    if scan + 2 - start >= 8 * 1024 {
                        break;
                    }
                }
                scan += 1;
            }
            if let Some(end) = eoi {
                tries += 1;
                if let Some((px, w, h)) = decode_blob_wic(f, &data[start..end]) {
                    let area = (w as u64) * (h as u64);
                    if best.as_ref().is_none_or(|(_, bw, bh)| area > (*bw as u64) * (*bh as u64)) {
                        best = Some((px, w, h));
                    }
                }
                pos = end;
                continue;
            }
        }
        pos = start + 3;
    }
    let Some((px, w, h)) = best else {
        return Err("No embedded preview found in RAW file. Install Microsoft Raw Image Extension for full RAW decode.".into());
    };
    Ok(NativeDecoded { w, h, px, layers: Vec::new() })
}

/// Native SVG renderer via Windows Direct2D `ID2D1DeviceContext5::CreateSvgDocument` (zero external SVG crates).
pub fn decode_svg(f: &IWICImagingFactory, data: &[u8]) -> Result<NativeDecoded, String> {
    use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_SIZE_F};
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device5, ID2D1DeviceContext5, ID2D1Factory6,
        D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET,
        D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
        D2D1_MAP_OPTIONS_READ,
    };
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0};
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;

    if data.is_empty() || data.len() > 24 * 1024 * 1024 {
        return Err("Invalid or overly large SVG file.".into());
    }
    let (vw, vh) = parse_svg_dimensions(data);
    let max_side = 1400.0f32;
    let scale = (max_side / vw.max(vh).max(1.0)).min(4.0).max(0.1);
    let tw = ((vw * scale).round() as u32).clamp(64, 1600);
    let th = ((vh * scale).round() as u32).clamp(64, 1600);

    // SAFETY: local D3D11 WARP + D2D1DeviceContext5 offscreen SVG rasterizer scoped strictly to this call.
    let res: windows::core::Result<Vec<u8>> = (|| unsafe {
        let st = f.CreateStream()?;
        st.InitializeFromMemory(data)?;
        let istream: IStream = st.cast()?;

        let mut d3d_dev = None;
        let fl = [D3D_FEATURE_LEVEL_11_0];
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            windows::Win32::Foundation::HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&fl),
            D3D11_SDK_VERSION,
            Some(&mut d3d_dev),
            None,
            None,
        )?;
        let d3d_dev = d3d_dev.ok_or_else(windows::core::Error::empty)?;
        let dxgi: IDXGIDevice = d3d_dev.cast()?;
        let d2d_fac: ID2D1Factory6 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let d2d_dev: ID2D1Device5 = d2d_fac.CreateDevice(&dxgi)?;
        let dc: ID2D1DeviceContext5 = d2d_dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;

        let vp = D2D_SIZE_F { width: tw as f32, height: th as f32 };
        let svg_doc = dc.CreateSvgDocument(&istream, vp)?;

        let fmt = D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        };
        let target_props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: fmt,
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
            ..Default::default()
        };
        let target: ID2D1Bitmap1 = dc.CreateBitmap(
            windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width: tw, height: th },
            None,
            0,
            &target_props,
        )?;
        dc.SetTarget(&target);
        dc.BeginDraw();
        dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        dc.DrawSvgDocument(&svg_doc);
        dc.EndDraw(None, None)?;

        let cpu_props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: fmt,
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_NONE,
            ..Default::default()
        };
        let cpu_bmp: ID2D1Bitmap1 = dc.CreateBitmap(
            windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width: tw, height: th },
            None,
            0,
            &cpu_props,
        )?;
        cpu_bmp.CopyFromBitmap(None, &target, None)?;
        let mapped = cpu_bmp.Map(D2D1_MAP_OPTIONS_READ)?;
        let mut out = vec![0u8; (tw as usize) * (th as usize) * 4];
        let row_bytes = (tw as usize) * 4;
        for y in 0..th as usize {
            let src_row = std::slice::from_raw_parts(mapped.bits.add(y * mapped.pitch as usize), row_bytes);
            out[y * row_bytes..(y + 1) * row_bytes].copy_from_slice(src_row);
        }
        cpu_bmp.Unmap()?;
        Ok(out)
    })();
    let px = res.map_err(|_| "Could not render SVG document via Direct2D.".to_string())?;
    Ok(NativeDecoded { w: tw, h: th, px, layers: Vec::new() })
}

fn parse_svg_dimensions(data: &[u8]) -> (f32, f32) {
    let head = String::from_utf8_lossy(&data[..data.len().min(4096)]);
    if let Some(pos) = head.find("viewBox=") {
        let rest = &head[pos + 8..];
        let q = rest.as_bytes().first().copied().unwrap_or(b'"') as char;
        if let Some(inner) = rest.strip_prefix(q).and_then(|r| r.split(q).next()) {
            let nums: Vec<f32> = inner
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|s| !s.is_empty())
                .filter_map(|s| s.parse::<f32>().ok())
                .collect();
            if nums.len() >= 4 && nums[2] > 0.0 && nums[3] > 0.0 {
                return (nums[2], nums[3]);
            }
        }
    }
    let grab_attr = |name: &str| -> Option<f32> {
        let needle = format!("{name}=");
        let pos = head.find(&needle)?;
        let rest = &head[pos + needle.len()..];
        let q = rest.as_bytes().first().copied()? as char;
        let inner = rest.strip_prefix(q)?.split(q).next()?;
        let num_s: String = inner.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        num_s.parse::<f32>().ok().filter(|&v| v > 0.0)
    };
    match (grab_attr("width"), grab_attr("height")) {
        (Some(w), Some(h)) => (w, h),
        _ => (1024.0, 1024.0),
    }
}

fn check_dims(w: u32, h: u32) -> Result<usize, String> {
    if w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM || (w as u64) * (h as u64) > MAX_PIXELS {
        return Err(format!("Invalid or unsupported image dimensions ({w}x{h})."));
    }
    Ok((w as usize) * (h as usize))
}

#[inline]
fn premul(v: u8, a: u8) -> u8 {
    if a == 255 {
        v
    } else if a == 0 {
        0
    } else {
        ((v as u32 * a as u32 + 127) / 255) as u8
    }
}

/// Downscale a premultiplied BGRA buffer using crisp bilinear box sampling.
pub fn downscale_pbgra(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || src.len() < (sw as usize) * (sh as usize) * 4 {
        return Vec::new();
    }
    if sw == dw && sh == dh {
        return src[..(sw as usize) * (sh as usize) * 4].to_vec();
    }
    let mut out = vec![0u8; (dw as usize) * (dh as usize) * 4];
    let rx = sw as f32 / dw as f32;
    let ry = sh as f32 / dh as f32;
    for y in 0..dh {
        let fy0 = y as f32 * ry;
        let fy1 = ((y + 1) as f32 * ry).min(sh as f32);
        let y0 = (fy0.floor() as u32).min(sh - 1);
        let y1 = (fy1.ceil() as u32).clamp(y0 + 1, sh);
        for x in 0..dw {
            let fx0 = x as f32 * rx;
            let fx1 = ((x + 1) as f32 * rx).min(sw as f32);
            let x0 = (fx0.floor() as u32).min(sw - 1);
            let x1 = (fx1.ceil() as u32).clamp(x0 + 1, sw);
            let (mut sb, mut sg, mut sr, mut sa, mut cnt) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for sy in y0..y1 {
                let row = (sy as usize) * (sw as usize) * 4;
                for sx in x0..x1 {
                    let i = row + (sx as usize) * 4;
                    sb += src[i] as u64;
                    sg += src[i + 1] as u64;
                    sr += src[i + 2] as u64;
                    sa += src[i + 3] as u64;
                    cnt += 1;
                }
            }
            let di = ((y as usize) * (dw as usize) + (x as usize)) * 4;
            if cnt > 0 {
                let half = cnt / 2;
                out[di] = ((sb + half) / cnt) as u8;
                out[di + 1] = ((sg + half) / cnt) as u8;
                out[di + 2] = ((sr + half) / cnt) as u8;
                out[di + 3] = ((sa + half) / cnt) as u8;
            }
        }
    }
    out
}

/// Build an aspect-preserving thumbnail fitting within `target_side` from premultiplied BGRA.
pub fn make_thumb_pbgra(src: &[u8], w: u32, h: u32, target_side: u32) -> (Vec<u8>, u32, u32) {
    if w == 0 || h == 0 || src.len() < (w as usize) * (h as usize) * 4 {
        return (Vec::new(), 0, 0);
    }
    let k = (target_side.max(32) as f64 / w.max(h) as f64).min(1.0);
    let tw = ((w as f64 * k).round() as u32).max(1);
    let th = ((h as f64 * k).round() as u32).max(1);
    (downscale_pbgra(src, w, h, tw, th), tw, th)
}

fn read_u16_be(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at + 2)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn read_u32_be(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u16_le(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

/// Decode Adobe Photoshop PSD (`.psd`) merged composite image data.
/// Supports Raw (0) and PackBits RLE (1) compression; 8-bit Grayscale, RGB, and RGBA.
pub fn decode_psd(data: &[u8]) -> Result<NativeDecoded, String> {
    if data.len() < 26 || &data[0..4] != b"8BPS" {
        return Err("Not a valid PSD file (missing 8BPS header).".into());
    }
    let version = read_u16_be(data, 4).ok_or("Truncated PSD header.")?;
    if version != 1 {
        return Err(format!("Unsupported PSD version ({version}); only standard PSD v1 is supported."));
    }
    let channels = read_u16_be(data, 12).ok_or("Truncated PSD header.")? as usize;
    let h = read_u32_be(data, 14).ok_or("Truncated PSD header.")?;
    let w = read_u32_be(data, 18).ok_or("Truncated PSD header.")?;
    let depth = read_u16_be(data, 22).ok_or("Truncated PSD header.")?;
    let color_mode = read_u16_be(data, 24).ok_or("Truncated PSD header.")?;

    if depth != 8 {
        return Err(format!("Unsupported PSD bit depth ({depth}-bit); 8-bit channels required."));
    }
    if color_mode != 1 && color_mode != 3 {
        return Err(format!("Unsupported PSD color mode ({color_mode}); Grayscale and RGB are supported."));
    }
    let min_ch = if color_mode == 1 { 1 } else { 3 };
    if channels < min_ch || channels > 56 {
        return Err(format!("Invalid PSD channel count ({channels})."));
    }
    let pixels = check_dims(w, h)?;

    // Skip Color Mode Data, Image Resources, and Layer & Mask sections.
    let mut pos = 26usize;
    for _ in 0..3 {
        let sec_len = read_u32_be(data, pos).ok_or("Truncated PSD section.")? as usize;
        pos = pos
            .checked_add(4)
            .and_then(|p| p.checked_add(sec_len))
            .ok_or("PSD section length overflow.")?;
        if pos > data.len() {
            return Err("Truncated PSD file in section data.".into());
        }
    }

    let compression = read_u16_be(data, pos).ok_or("Missing PSD image data section.")?;
    pos += 2;
    let want_ch = if color_mode == 1 {
        if channels >= 2 { 2 } else { 1 }
    } else if channels >= 4 {
        4
    } else {
        3
    };
    let mut planes = vec![vec![0u8; pixels]; want_ch];

    match compression {
        0 => {
            // Raw planar data.
            for plane in &mut planes {
                let end = pos.checked_add(pixels).ok_or("PSD raw data overflow.")?;
                let slice = data.get(pos..end).ok_or("Truncated PSD raw image data.")?;
                plane.copy_from_slice(slice);
                pos = end;
            }
        }
        1 => {
            // PackBits RLE: scanline byte-count table (channels * h * u16 BE) followed by RLE rows.
            let total_rows = channels
                .checked_mul(h as usize)
                .ok_or("PSD row count overflow.")?;
            let table_bytes = total_rows.checked_mul(2).ok_or("PSD table overflow.")?;
            let mut row_lens = Vec::with_capacity(total_rows);
            let table_end = pos.checked_add(table_bytes).ok_or("PSD table overflow.")?;
            if table_end > data.len() {
                return Err("Truncated PSD RLE row-length table.".into());
            }
            for r in 0..total_rows {
                let rl = read_u16_be(data, pos + r * 2).unwrap_or(0) as usize;
                row_lens.push(rl);
            }
            pos = table_end;
            let wu = w as usize;
            let hu = h as usize;
            for ch in 0..channels {
                for row in 0..hu {
                    let rl = row_lens[ch * hu + row];
                    let end = pos.checked_add(rl).ok_or("PSD RLE row overflow.")?;
                    let src = data.get(pos..end).ok_or("Truncated PSD RLE scanline.")?;
                    pos = end;
                    if ch < want_ch {
                        let dst = &mut planes[ch][row * wu..(row + 1) * wu];
                        decode_packbits_row(src, dst);
                    }
                }
            }
        }
        _ => {
            return Err(format!("Unsupported PSD compression mode ({compression})."));
        }
    }

    let mut px = vec![0u8; pixels * 4];
    if color_mode == 1 {
        let gray = &planes[0];
        let alpha = planes.get(1);
        for i in 0..pixels {
            let y = gray[i];
            let a = alpha.map_or(255, |al| al[i]);
            let py = premul(y, a);
            let di = i * 4;
            px[di] = py;
            px[di + 1] = py;
            px[di + 2] = py;
            px[di + 3] = a;
        }
    } else {
        let rp = &planes[0];
        let gp = &planes[1];
        let bp = &planes[2];
        let ap = planes.get(3);
        for i in 0..pixels {
            let a = ap.map_or(255, |al| al[i]);
            let di = i * 4;
            px[di] = premul(bp[i], a);
            px[di + 1] = premul(gp[i], a);
            px[di + 2] = premul(rp[i], a);
            px[di + 3] = a;
        }
    }

    Ok(NativeDecoded { w, h, px, layers: Vec::new() })
}

fn decode_packbits_row(src: &[u8], dst: &mut [u8]) {
    let mut si = 0usize;
    let mut di = 0usize;
    while si < src.len() && di < dst.len() {
        let n = src[si] as i8;
        si += 1;
        if n >= 0 {
            let count = (n as usize) + 1;
            let take = count.min(src.len() - si).min(dst.len() - di);
            dst[di..di + take].copy_from_slice(&src[si..si + take]);
            si += take;
            di += take;
        } else if n != -128 {
            let count = (1i32 - n as i32) as usize;
            if si >= src.len() {
                break;
            }
            let val = src[si];
            si += 1;
            let take = count.min(dst.len() - di);
            dst[di..di + take].fill(val);
            di += take;
        }
    }
}

/// Decode Truevision TGA (`.tga`) Truecolor & Grayscale (uncompressed types 2/3 & RLE types 10/11).
pub fn decode_tga(data: &[u8]) -> Result<NativeDecoded, String> {
    if data.len() < 18 {
        return Err("Truncated TGA header.".into());
    }
    let id_len = data[0] as usize;
    let cmap_type = data[1];
    let img_type = data[2];
    let cmap_len = read_u16_le(data, 5).unwrap_or(0) as usize;
    let cmap_bits = data[7] as usize;
    let w = read_u16_le(data, 12).unwrap_or(0) as u32;
    let h = read_u16_le(data, 14).unwrap_or(0) as u32;
    let bpp = data[16];
    let desc = data[17];

    if !matches!(img_type, 2 | 3 | 10 | 11) {
        return Err(format!("Unsupported TGA image type ({img_type})."));
    }
    let is_gray = matches!(img_type, 3 | 11);
    let is_rle = matches!(img_type, 10 | 11);
    let bytes_pp = match (is_gray, bpp) {
        (true, 8) => 1usize,
        (true, 16) => 2usize,
        (false, 24) => 3usize,
        (false, 32) => 4usize,
        _ => return Err(format!("Unsupported TGA pixel depth ({bpp} bpp for type {img_type}).")),
    };
    let pixels = check_dims(w, h)?;

    let cmap_bytes = if cmap_type != 0 {
        cmap_len.saturating_mul(cmap_bits.div_ceil(8))
    } else {
        0
    };
    let mut pos = 18usize.saturating_add(id_len).saturating_add(cmap_bytes);
    if pos >= data.len() {
        return Err("Truncated TGA pixel stream.".into());
    }

    let mut raw = vec![0u8; pixels * 4];
    let mut out_px = 0usize;

    let write_pixel = |dst: &mut [u8], pix: &[u8]| {
        if is_gray {
            let v = pix[0];
            let a = if bytes_pp == 2 { pix[1] } else { 255 };
            let pv = premul(v, a);
            dst[0] = pv;
            dst[1] = pv;
            dst[2] = pv;
            dst[3] = a;
        } else if bytes_pp == 3 {
            dst[0] = pix[0];
            dst[1] = pix[1];
            dst[2] = pix[2];
            dst[3] = 255;
        } else {
            let a = pix[3];
            dst[0] = premul(pix[0], a);
            dst[1] = premul(pix[1], a);
            dst[2] = premul(pix[2], a);
            dst[3] = a;
        }
    };

    if !is_rle {
        let need = pixels.checked_mul(bytes_pp).ok_or("TGA buffer overflow.")?;
        if pos + need > data.len() {
            return Err("Truncated uncompressed TGA pixel data.".into());
        }
        for i in 0..pixels {
            let s = &data[pos + i * bytes_pp..pos + (i + 1) * bytes_pp];
            write_pixel(&mut raw[i * 4..i * 4 + 4], s);
        }
    } else {
        while out_px < pixels && pos < data.len() {
            let hdr = data[pos];
            pos += 1;
            let count = ((hdr & 0x7F) as usize) + 1;
            if (hdr & 0x80) != 0 {
                if pos + bytes_pp > data.len() {
                    break;
                }
                let sample = &data[pos..pos + bytes_pp];
                pos += bytes_pp;
                let mut bgra = [0u8; 4];
                write_pixel(&mut bgra, sample);
                for _ in 0..count {
                    if out_px >= pixels {
                        break;
                    }
                    raw[out_px * 4..out_px * 4 + 4].copy_from_slice(&bgra);
                    out_px += 1;
                }
            } else {
                for _ in 0..count {
                    if out_px >= pixels || pos + bytes_pp > data.len() {
                        break;
                    }
                    write_pixel(&mut raw[out_px * 4..out_px * 4 + 4], &data[pos..pos + bytes_pp]);
                    pos += bytes_pp;
                    out_px += 1;
                }
            }
        }
    }

    // Apply origin orientation (bit 5: top-down, bit 4: right-to-left).
    let top_down = (desc & 0x20) != 0;
    let right_to_left = (desc & 0x10) != 0;
    let px = if top_down && !right_to_left {
        raw
    } else {
        let mut flipped = vec![0u8; pixels * 4];
        let wu = w as usize;
        let hu = h as usize;
        for sy in 0..hu {
            let dy = if top_down { sy } else { hu - 1 - sy };
            for sx in 0..wu {
                let dx = if right_to_left { wu - 1 - sx } else { sx };
                let si = (sy * wu + sx) * 4;
                let di = (dy * wu + dx) * 4;
                flipped[di..di + 4].copy_from_slice(&raw[si..si + 4]);
            }
        }
        flipped
    };

    Ok(NativeDecoded { w, h, px, layers: Vec::new() })
}

#[inline]
fn linear_to_srgb_u8(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Decode Radiance HDR (`.hdr`) RGBE image (old & adaptive RLE) with Reinhard tone mapping + sRGB gamma.
pub fn decode_hdr(data: &[u8]) -> Result<NativeDecoded, String> {
    if data.len() < 16 || (!data.starts_with(b"#?RADIANCE") && !data.starts_with(b"#?RGBE") && !data.starts_with(b"#?")) {
        return Err("Not a valid Radiance HDR file.".into());
    }
    // Parse header lines until an empty line.
    let mut pos = 0usize;
    let mut found_blank = false;
    while pos < data.len() {
        let line_start = pos;
        while pos < data.len() && data[pos] != b'\n' {
            pos += 1;
        }
        let line_end = if pos > line_start && data[pos - 1] == b'\r' { pos - 1 } else { pos };
        if pos < data.len() {
            pos += 1; // consume '\n'
        }
        if line_end == line_start {
            found_blank = true;
            break;
        }
    }
    if !found_blank || pos >= data.len() {
        return Err("Missing Radiance HDR resolution line.".into());
    }

    // Parse resolution string, e.g. `-Y 512 +X 1024`.
    let res_start = pos;
    while pos < data.len() && data[pos] != b'\n' {
        pos += 1;
    }
    let res_end = if pos > res_start && data[pos - 1] == b'\r' { pos - 1 } else { pos };
    if pos < data.len() {
        pos += 1;
    }
    let res_str = std::str::from_utf8(&data[res_start..res_end]).map_err(|_| "Invalid HDR resolution string.")?;
    let parts: Vec<&str> = res_str.split_whitespace().collect();
    if parts.len() < 4 {
        return Err("Malformed Radiance HDR resolution header.".into());
    }
    let (h, w, flip_y, flip_x) = match (parts[0], parts[2]) {
        ("-Y", "+X") => (parts[1].parse::<u32>(), parts[3].parse::<u32>(), false, false),
        ("+Y", "+X") => (parts[1].parse::<u32>(), parts[3].parse::<u32>(), true, false),
        ("-Y", "-X") => (parts[1].parse::<u32>(), parts[3].parse::<u32>(), false, true),
        ("+Y", "-X") => (parts[1].parse::<u32>(), parts[3].parse::<u32>(), true, true),
        _ => return Err(format!("Unsupported HDR axis orientation: {res_str}")),
    };
    let h = h.map_err(|_| "Invalid HDR height.")?;
    let w = w.map_err(|_| "Invalid HDR width.")?;
    let pixels = check_dims(w, h)?;

    let wu = w as usize;
    let hu = h as usize;
    let mut rgbe = vec![[0u8; 4]; pixels];
    let mut scanline = vec![[0u8; 4]; wu];

    for y in 0..hu {
        if pos + 4 > data.len() {
            return Err("Truncated HDR scanline data.".into());
        }
        let is_adaptive = wu >= 8
            && wu <= 0x7FFF
            && data[pos] == 2
            && data[pos + 1] == 2
            && ((data[pos + 2] as usize) << 8 | data[pos + 3] as usize) == wu;

        if is_adaptive {
            pos += 4;
            for ch in 0..4 {
                let mut x = 0usize;
                while x < wu {
                    if pos >= data.len() {
                        return Err("Truncated HDR adaptive RLE scanline.".into());
                    }
                    let code = data[pos];
                    pos += 1;
                    if code > 128 {
                        let count = (code - 128) as usize;
                        if pos >= data.len() {
                            return Err("Truncated HDR RLE run value.".into());
                        }
                        let val = data[pos];
                        pos += 1;
                        let take = count.min(wu - x);
                        for slot in &mut scanline[x..x + take] {
                            slot[ch] = val;
                        }
                        x += take;
                    } else {
                        let count = code as usize;
                        if count == 0 || pos + count > data.len() {
                            return Err("Invalid HDR RLE literal count.".into());
                        }
                        let take = count.min(wu - x);
                        for k in 0..take {
                            scanline[x + k][ch] = data[pos + k];
                        }
                        pos += count;
                        x += take;
                    }
                }
            }
        } else {
            // Uncompressed or legacy RGBE RLE.
            let mut x = 0usize;
            let mut rshift = 0u32;
            while x < wu {
                if pos + 4 > data.len() {
                    return Err("Truncated HDR legacy scanline.".into());
                }
                let p = [data[pos], data[pos + 1], data[pos + 2], data[pos + 3]];
                pos += 4;
                if p[0] == 1 && p[1] == 1 && p[2] == 1 && x > 0 {
                    let count = ((p[3] as usize) << rshift.min(16)).min(wu - x);
                    let prev = scanline[x - 1];
                    for slot in &mut scanline[x..x + count] {
                        *slot = prev;
                    }
                    x += count;
                    rshift = rshift.saturating_add(8);
                } else {
                    scanline[x] = p;
                    x += 1;
                    rshift = 0;
                }
            }
        }

        let dy = if flip_y { hu - 1 - y } else { y };
        for x in 0..wu {
            let dx = if flip_x { wu - 1 - x } else { x };
            rgbe[dy * wu + dx] = scanline[x];
        }
    }

    // Estimate median/log-average luminance for adaptive exposure before Reinhard tone mapping.
    let mut log_sum = 0.0f64;
    let mut sample_cnt = 0u64;
    let step = (pixels / 4096).max(1);
    for i in (0..pixels).step_by(step) {
        let [r, g, b, e] = rgbe[i];
        if e > 0 {
            let f = 2.0f32.powi(e as i32 - 136);
            let lum = 0.2126 * (r as f32 * f) + 0.7152 * (g as f32 * f) + 0.0722 * (b as f32 * f);
            log_sum += ((lum as f64).max(1e-4)).ln();
            sample_cnt += 1;
        }
    }
    let avg_lum = if sample_cnt > 0 {
        (log_sum / sample_cnt as f64).exp() as f32
    } else {
        0.5
    };
    let exposure = (0.18 / avg_lum.max(0.01)).clamp(0.15, 8.0);

    let mut px = vec![0u8; pixels * 4];
    for (i, &[r, g, b, e]) in rgbe.iter().enumerate() {
        let di = i * 4;
        if e == 0 {
            px[di + 3] = 255;
            continue;
        }
        let scale = 2.0f32.powi(e as i32 - 136) * exposure;
        let lr = (r as f32 * scale).max(0.0);
        let lg = (g as f32 * scale).max(0.0);
        let lb = (b as f32 * scale).max(0.0);
        // Reinhard global tone mapping + sRGB gamma.
        let tr = lr / (1.0 + lr);
        let tg = lg / (1.0 + lg);
        let tb = lb / (1.0 + lb);
        px[di] = linear_to_srgb_u8(tb);
        px[di + 1] = linear_to_srgb_u8(tg);
        px[di + 2] = linear_to_srgb_u8(tr);
        px[di + 3] = 255;
    }

    Ok(NativeDecoded { w, h, px, layers: Vec::new() })
}

/// Decode an in-memory PNG/image blob via WIC into premultiplied BGRA.
fn decode_blob_wic(f: &IWICImagingFactory, blob: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    // SAFETY: WIC stream wraps `blob`, which stays alive for the full duration of decoding inside this block.
    unsafe {
        let st = f.CreateStream().ok()?;
        st.InitializeFromMemory(blob).ok()?;
        let istream: IStream = st.cast().ok()?;
        let dec = f
            .CreateDecoderFromStream(&istream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).ok()?;
        if check_dims(w, h).is_err() {
            return None;
        }
        let src: IWICBitmapSource = frame.cast().ok()?;
        let cv = f.CreateFormatConverter().ok()?;
        cv.Initialize(
            &src,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;
        let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
        cv.CopyPixels(std::ptr::null(), w * 4, &mut out).ok()?;
        Some((out, w, h))
    }
}

/// Decode Apple ICNS (`.icns`) container chunks (`ic10`, `ic09`, `ic08`, `ic07`, `icp6`, `icp5`, `icp4`,
/// `ic14`, `ic13`, `ic12`, `ic11`), returning the highest-res layer as primary and all layers in metadata.
pub fn decode_icns(f: &IWICImagingFactory, data: &[u8]) -> Result<NativeDecoded, String> {
    if data.len() < 8 || &data[0..4] != b"icns" {
        return Err("Not a valid Apple ICNS file.".into());
    }
    let total_len = (read_u32_be(data, 4).unwrap_or(0) as usize).min(data.len());
    let mut pos = 8usize;
    let mut layers: Vec<(String, u32, u32, Vec<u8>)> = Vec::new();

    const PNG_SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
    while pos + 8 <= total_len {
        let tag = &data[pos..pos + 4];
        let chunk_len = read_u32_be(data, pos + 4).unwrap_or(0) as usize;
        if chunk_len < 8 || pos + chunk_len > total_len {
            break;
        }
        let payload = &data[pos + 8..pos + chunk_len];
        pos += chunk_len;

        let recognized = matches!(
            tag,
            b"ic10" | b"ic09" | b"ic08" | b"ic07" | b"icp6" | b"icp5" | b"icp4" | b"ic14" | b"ic13" | b"ic12" | b"ic11"
        );
        if recognized && payload.starts_with(PNG_SIG) {
            if let Some((px, w, h)) = decode_blob_wic(f, payload) {
                let tag_str = std::str::from_utf8(tag).unwrap_or("icon");
                let label = format!("{tag_str} ({w}\u{00D7}{h})");
                layers.push((label, w, h, px));
            }
        }
    }

    if layers.is_empty() {
        return Err("No PNG icon chunks found in this ICNS container.".into());
    }
    // Sort descending by area so index 0 is the highest-resolution icon.
    layers.sort_by(|a, b| (b.1 as u64 * b.2 as u64).cmp(&(a.1 as u64 * a.2 as u64)));
    let (_, w, h, px) = layers[0].clone();
    Ok(NativeDecoded { w, h, px, layers })
}
