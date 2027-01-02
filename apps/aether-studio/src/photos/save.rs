//! Saving turned and cropped pictures. Always works from the original file at its full size (the picture on
//! screen is a reduced copy), writes to a temporary file and swaps it in only when everything succeeded.

use std::path::{Path, PathBuf};

use windows::core::{w, Interface, GUID, HSTRING};
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACEFILE_IGNORE_MERGE_ERRORS};
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2, PROPVARIANT};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Variant::VARIANT;

use super::geom;

type Res<T> = windows::core::Result<T>;

fn factory() -> Res<IWICImagingFactory> {
    // SAFETY: plain COM creation on a thread that has COM initialized.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// `name_rotated.png`, `name_rotated (2).png`...: never a name that is already taken.
pub fn free_name(path: &Path, suffix: &str) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "picture".into());
    let mut p = path.with_file_name(format!("{stem}_{suffix}.png"));
    let mut n = 2;
    while p.exists() {
        p = path.with_file_name(format!("{stem}_{suffix} ({n}).png"));
        n += 1;
    }
    p
}

/// The EXIF orientation for "mirror first, then `turns` quarter turns clockwise".
pub fn orientation_of(turns: u32, flip: bool) -> u16 {
    (1..=8u32).find(|&o| geom::orient_turns(o, 0) == (turns % 4, flip)).unwrap_or(1) as u16
}

/// Encodes one picture into `out`. `fill` sets size, format and pixels on the new frame.
unsafe fn encode(f: &IWICImagingFactory, out: &Path, container: &GUID, fill: impl FnOnce(&IWICBitmapFrameEncode, Option<&IPropertyBag2>) -> Res<()>) -> Res<()> {
    unsafe {
        let st = f.CreateStream()?;
        st.InitializeFromFilename(&HSTRING::from(out.as_os_str()), GENERIC_WRITE.0)?;
        let enc = f.CreateEncoder(container, std::ptr::null())?;
        enc.Initialize(&st, WICBitmapEncoderNoCache)?;
        let (mut frame, mut bag) = (None, None);
        enc.CreateNewFrame(&mut frame, &mut bag)?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        fill(&frame, bag.as_ref())?;
        frame.Commit()?;
        enc.Commit()
    }
}

/// Hands `src` to the encoder in the format the encoder really takes; raw rows in another format become noise.
unsafe fn write_pixels(f: &IWICImagingFactory, frame: &IWICBitmapFrameEncode, src: &IWICBitmapSource, want: GUID) -> Res<()> {
    unsafe {
        let (mut w, mut h) = (0u32, 0u32);
        src.GetSize(&mut w, &mut h)?;
        frame.SetSize(w, h)?;
        let mut fmt = want;
        frame.SetPixelFormat(&mut fmt)?;
        if src.GetPixelFormat()? == fmt {
            return frame.WriteSource(src, std::ptr::null());
        }
        let cv = f.CreateFormatConverter()?;
        cv.Initialize(src, &fmt, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)?;
        frame.WriteSource(&cv, std::ptr::null())
    }
}

/// In the same folder, so putting it in place is one step for the disk.
fn temp_path(target: &Path) -> PathBuf {
    let name = target.file_name().map_or_else(|| "image".into(), |n| n.to_string_lossy().into_owned());
    target.with_file_name(format!(".{name}.{}.tmp", std::process::id()))
}

/// Runs `write` on a temporary file next to `target`, then puts it in place. The old file survives every failure.
fn swap_in(target: &Path, write: impl FnOnce(&Path) -> Res<()>) -> Result<(), String> {
    let tmp = temp_path(target);
    let done = write(&tmp).map_err(|e| e.message()).and_then(|_| {
        if !target.exists() {
            return std::fs::rename(&tmp, target).map_err(|e| e.to_string());
        }
        // SAFETY: NUL-terminated paths that live for the call. Keeps the creation date and permissions.
        unsafe { ReplaceFileW(&HSTRING::from(target.as_os_str()), &HSTRING::from(tmp.as_os_str()), None, REPLACEFILE_IGNORE_MERGE_ERRORS, None, None) }
            .map_err(|e| e.message())
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// Premultiplied BGRA pixels to a PNG file.
pub fn write_png(out: &str, px: &[u8], w: u32, h: u32) -> Result<(), String> {
    write_with_container(out, px, w, h, GUID_ContainerFormatPng)
}

/// Premultiplied BGRA pixels to PNG, JPEG, or BMP atomically.
pub fn write_with_container(out: &str, px: &[u8], w: u32, h: u32, container: GUID) -> Result<(), String> {
    write_with_container_quality(out, px, w, h, container, 95)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExportFormat {
    Png,
    Jpg,
    Bmp,
    Tiff,
    Pdf,
}

impl ExportFormat {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpg => "jpg",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
            Self::Pdf => "pdf",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpg => "JPG",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
            Self::Pdf => "PDF",
        }
    }

    pub fn filter(self) -> (&'static str, &'static str) {
        match self {
            Self::Png => ("PNG image (*.png)", "*.png"),
            Self::Jpg => ("JPEG image (*.jpg)", "*.jpg"),
            Self::Bmp => ("BMP image (*.bmp)", "*.bmp"),
            Self::Tiff => ("TIFF image (*.tiff)", "*.tiff"),
            Self::Pdf => ("PDF document (*.pdf)", "*.pdf"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SizeUnit {
    Px,
    Cm,
    In,
}

impl SizeUnit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Px => "px",
            Self::Cm => "cm",
            Self::In => "in",
        }
    }

    pub fn format_dims(self, w: u32, h: u32, dpi: u32) -> String {
        let d = dpi.max(1) as f32;
        match self {
            Self::Px => format!("{w} × {h} px"),
            Self::In => format!("{:.2} × {:.2} in @ {dpi} DPI", w as f32 / d, h as f32 / d),
            Self::Cm => format!("{:.1} × {:.1} cm @ {dpi} DPI", (w as f32 / d) * 2.54, (h as f32 / d) * 2.54),
        }
    }
}

/// Premultiplied BGRA pixels to PNG, JPEG (configurable quality 1..=100), BMP, or TIFF atomically.
pub fn write_with_container_quality(
    out: &str,
    px: &[u8],
    w: u32,
    h: u32,
    container: GUID,
    quality: u8,
) -> Result<(), String> {
    let q = (quality.clamp(10, 100) as f32) / 100.0;
    let opaque_buf: Option<Vec<u8>> = if container == GUID_ContainerFormatJpeg || container == GUID_ContainerFormatBmp {
        let mut copy = px.to_vec();
        for p in copy.chunks_exact_mut(4) {
            let rest = 255 - p[3];
            p[0] = p[0].saturating_add(rest);
            p[1] = p[1].saturating_add(rest);
            p[2] = p[2].saturating_add(rest);
            p[3] = 255;
        }
        Some(copy)
    } else {
        None
    };
    let use_px = opaque_buf.as_deref().unwrap_or(px);
    swap_in(Path::new(out), |tmp| {
        // SAFETY: COM-initialized thread; WIC factory and bitmap live through encode.
        unsafe {
            let f = factory()?;
            let bmp = f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, use_px)?;
            let want_fmt = if container == GUID_ContainerFormatJpeg {
                GUID_WICPixelFormat24bppBGR
            } else {
                GUID_WICPixelFormat32bppBGRA
            };
            encode(&f, tmp, &container, |frame, bag| {
                if container == GUID_ContainerFormatJpeg {
                    if let Some(bag) = bag {
                        let p = PROPBAG2 {
                            pstrName: windows::core::PWSTR(w!("ImageQuality").0 as *mut _),
                            ..Default::default()
                        };
                        let _ = bag.Write(1, &p, &VARIANT::from(q));
                    }
                }
                frame.Initialize(bag)?;
                write_pixels(&f, frame, &bmp.cast()?, want_fmt)
            })
        }
    })
}

/// Resize premultiplied BGRA pixels to `(dw, dh)` using bilinear interpolation (or box-averaging when downscaling).
pub fn resize_pbgra(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || src.len() < (sw as usize) * (sh as usize) * 4 {
        return Vec::new();
    }
    if sw == dw && sh == dh {
        return src[..(sw as usize) * (sh as usize) * 4].to_vec();
    }
    if dw <= sw && dh <= sh {
        return super::formats::downscale_pbgra(src, sw, sh, dw, dh);
    }
    let mut out = vec![0u8; (dw as usize) * (dh as usize) * 4];
    let sx_scale = sw as f32 / dw as f32;
    let sy_scale = sh as f32 / dh as f32;
    let max_x = sw - 1;
    let max_y = sh - 1;
    for y in 0..dh {
        let fy = (y as f32 + 0.5) * sy_scale - 0.5;
        let y0 = (fy.floor().max(0.0) as u32).min(max_y);
        let y1 = (y0 + 1).min(max_y);
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);
        for x in 0..dw {
            let fx = (x as f32 + 0.5) * sx_scale - 0.5;
            let x0 = (fx.floor().max(0.0) as u32).min(max_x);
            let x1 = (x0 + 1).min(max_x);
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);
            let i00 = ((y0 * sw + x0) * 4) as usize;
            let i10 = ((y0 * sw + x1) * 4) as usize;
            let i01 = ((y1 * sw + x0) * 4) as usize;
            let i11 = ((y1 * sw + x1) * 4) as usize;
            let w00 = (1.0 - wx) * (1.0 - wy);
            let w10 = wx * (1.0 - wy);
            let w01 = (1.0 - wx) * wy;
            let w11 = wx * wy;
            let di = ((y * dw + x) * 4) as usize;
            for c in 0..4 {
                let v = src[i00 + c] as f32 * w00
                    + src[i10 + c] as f32 * w10
                    + src[i01 + c] as f32 * w01
                    + src[i11 + c] as f32 * w11;
                out[di + c] = v.clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Write a single-page PDF containing a JPEG-encoded image (pure-Rust PDF 1.4 container).
pub fn write_single_image_pdf(out: &str, px: &[u8], w: u32, h: u32, quality: u8) -> Result<(), String> {
    let tmp_jpg = std::env::temp_dir().join(format!(
        "aether-photo-pdf-{}-{}.jpg",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let tmp_s = tmp_jpg.to_string_lossy().into_owned();
    write_with_container_quality(&tmp_s, px, w, h, GUID_ContainerFormatJpeg, quality)?;
    let jpg = std::fs::read(&tmp_jpg).map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&tmp_jpg);
    let jpg = jpg?;

    let pw = if w >= h { 842.0 } else { 595.0 };
    let ph = pw * f64::from(h.max(1)) / f64::from(w.max(1));
    let content = format!("q\n{pw:.2} 0 0 {ph:.2} 0 0 cm\n/Im0 Do\nQ\n");
    let mut pdf = Vec::with_capacity(jpg.len() + 1024);
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offs = vec![0usize; 6];
    offs[1] = pdf.len();
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offs[2] = pdf.len();
    pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offs[3] = pdf.len();
    pdf.extend_from_slice(
        format!(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>\nendobj\n"
        )
        .as_bytes(),
    );
    offs[4] = pdf.len();
    pdf.extend_from_slice(
        format!(
            "4 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            jpg.len()
        )
        .as_bytes(),
    );
    pdf.extend_from_slice(&jpg);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");
    offs[5] = pdf.len();
    pdf.extend_from_slice(
        format!("5 0 obj\n<< /Length {} >>\nstream\n{content}endstream\nendobj\n", content.len()).as_bytes(),
    );
    let xref = pdf.len();
    pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for &off in &offs[1..] {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
    aether_core::save::write(std::path::Path::new(out), &pdf).map_err(|e| e.to_string())
}

/// Resize & export premultiplied BGRA pixels to PNG, JPG, BMP, TIFF, or PDF.
pub fn export_pbgra(
    out: &str,
    px: &[u8],
    w: u32,
    h: u32,
    target_w: u32,
    target_h: u32,
    fmt: ExportFormat,
    quality: u8,
) -> Result<(), String> {
    let tw = target_w.clamp(1, MAX_SIDE);
    let th = target_h.clamp(1, MAX_SIDE);
    if !size_ok(tw, th) {
        return Err("Target export size exceeds safe limits".into());
    }
    let resized;
    let use_px = if tw != w || th != h {
        resized = resize_pbgra(px, w, h, tw, th);
        &resized
    } else {
        px
    };
    match fmt {
        ExportFormat::Png => write_png(out, use_px, tw, th),
        ExportFormat::Jpg => write_with_container_quality(out, use_px, tw, th, GUID_ContainerFormatJpeg, quality),
        ExportFormat::Bmp => write_with_container_quality(out, use_px, tw, th, GUID_ContainerFormatBmp, 100),
        ExportFormat::Tiff => write_with_container_quality(out, use_px, tw, th, GUID_ContainerFormatTiff, 100),
        ExportFormat::Pdf => write_single_image_pdf(out, use_px, tw, th, quality),
    }
}

/// Fast live estimated output file size in bytes for the Adjust Size / Format Export preview.
pub fn estimate_export_bytes(w: u32, h: u32, fmt: ExportFormat, quality: u8) -> u64 {
    let pixels = (w as u64).saturating_mul(h as u64).max(1);
    match fmt {
        ExportFormat::Bmp => pixels * 4 + 128,
        ExportFormat::Tiff => (pixels as f64 * 2.4) as u64 + 4096,
        ExportFormat::Png => (pixels as f64 * 1.35) as u64 + 1024,
        ExportFormat::Jpg | ExportFormat::Pdf => {
            let qf = (quality.clamp(40, 100) as f64 / 100.0).powf(2.2);
            ((pixels as f64) * (0.09 + 0.42 * qf)) as u64 + 2048
        }
    }
}

/// The first picture of the file, turned, at full size.
unsafe fn turned(f: &IWICImagingFactory, frame: &IWICBitmapFrameDecode, turns: u32, flip: bool) -> Res<IWICBitmapSource> {
    unsafe {
        // Pictures with 16 bits per colour keep them; everything else fits in 32-bit BGRA.
        let fmt = frame.GetPixelFormat()?;
        let deep = [GUID_WICPixelFormat48bppRGB, GUID_WICPixelFormat64bppRGBA, GUID_WICPixelFormat16bppGray].contains(&fmt);
        let src: IWICBitmapSource = if deep {
            frame.cast()?
        } else {
            let cv = f.CreateFormatConverter()?;
            cv.Initialize(frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)?;
            cv.cast()?
        };
        // Turning reads the picture out of order, which is very slow straight from a file.
        let mut cur: IWICBitmapSource = f.CreateBitmapFromSource(&src, WICBitmapCacheOnLoad)?.cast()?;
        let turn = [WICBitmapTransformRotate0, WICBitmapTransformRotate90, WICBitmapTransformRotate180, WICBitmapTransformRotate270][(turns % 4) as usize];
        for step in [if flip { WICBitmapTransformFlipHorizontal } else { WICBitmapTransformRotate0 }, turn] {
            if step != WICBitmapTransformRotate0 {
                let r = f.CreateBitmapFlipRotator()?;
                r.Initialize(&cur, step)?;
                cur = r.cast()?;
            }
        }
        Ok(cur)
    }
}

/// The colour profile goes along, or a wide-colour photo would look dull.
unsafe fn copy_profile(f: &IWICImagingFactory, from: &IWICBitmapFrameDecode, to: &IWICBitmapFrameEncode) {
    unsafe {
        let mut n = 0u32;
        if from.GetColorContexts(&mut [], &mut n).is_err() || n == 0 || n > 8 {
            return;
        }
        let mut ctx: Vec<Option<IWICColorContext>> = (0..n).map(|_| f.CreateColorContext().ok()).collect();
        if ctx.iter().all(Option::is_some) && from.GetColorContexts(&mut ctx, &mut n).is_ok() {
            let _ = to.SetColorContexts(&ctx);
        }
    }
}

/// A JPEG is written again at top quality (differences are rounding only) and keeps its date, place and camera details; only the "which way is up" note changes.
unsafe fn retag_jpeg(f: &IWICImagingFactory, frame: &IWICBitmapFrameDecode, out: &Path, orient: u16) -> Res<()> {
    unsafe {
        encode(f, out, &GUID_ContainerFormatJpeg, |to, bag| {
            if let Some(bag) = bag {
                for (name, v) in [(w!("ImageQuality"), VARIANT::from(1.0f32)), (w!("JpegYCrCbSubsampling"), VARIANT::from(3u8))] {
                    let p = PROPBAG2 { pstrName: windows::core::PWSTR(name.0 as *mut _), ..Default::default() };
                    let _ = bag.Write(1, &p, &v);
                }
            }
            to.Initialize(bag)?;
            let (mut w, mut h) = (0u32, 0u32);
            frame.GetSize(&mut w, &mut h)?;
            to.SetSize(w, h)?;
            if let (Ok(r), Ok(wr)) = (frame.cast::<IWICMetadataBlockReader>(), to.cast::<IWICMetadataBlockWriter>()) {
                let _ = wr.InitializeFromBlockReader(&r);
            }
            copy_profile(f, frame, to);
            to.GetMetadataQueryWriter()?.SetMetadataByName(w!("/app1/ifd/{ushort=274}"), &PROPVARIANT::from(orient))?;
            write_pixels(f, to, &frame.cast()?, frame.GetPixelFormat()?)
        })
    }
}

/// Saves the picture the way it is turned on screen. JPEG, PNG and BMP files are replaced; other formats get a
/// PNG next to the original. `turns`/`flip` count from the stored picture, `orient` is what the file says now.
pub fn save_rotated(path: &str, orient: u32, turns: u32, flip: bool) -> Result<String, String> {
    if geom::orient_turns(orient, 0) == (turns % 4, flip) {
        return Ok(path.to_string());
    }
    let src = Path::new(path);
    let mut target = src.to_path_buf();
    // The file is closed again before it is replaced: the decoder lives only inside this closure.
    let write = |f: &IWICImagingFactory, tmp: &Path, container: GUID| -> Res<()> {
        unsafe {
            let dec = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            let frame = dec.GetFrame(0)?;
            if container == GUID_ContainerFormatJpeg {
                return retag_jpeg(f, &frame, tmp, orientation_of(turns, flip));
            }
            let pic = turned(f, &frame, turns, flip)?;
            encode(f, tmp, &container, |to, bag| {
                to.Initialize(bag)?;
                copy_profile(f, &frame, to);
                write_pixels(f, to, &pic, pic.GetPixelFormat()?)
            })
        }
    };
    let f = factory().map_err(|e| e.message())?;
    // What the file really is counts, not its name: many ".png" files from the web are JPEGs.
    let kind = unsafe {
        f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .and_then(|d| d.GetContainerFormat())
            .map_err(|e| e.message())?
    };
    let container = if [GUID_ContainerFormatJpeg, GUID_ContainerFormatPng, GUID_ContainerFormatBmp].contains(&kind) {
        kind
    } else {
        target = free_name(src, "rotated");
        GUID_ContainerFormatPng
    };
    swap_in(&target, |tmp| write(&f, tmp, container))?;
    Ok(target.to_string_lossy().into_owned())
}

/// Saves a part of the picture as a PNG next to the original. `part` is left, top, right, bottom as fractions of
/// the picture as shown. Returns the file and its size.
pub fn save_cropped(path: &str, turns: u32, flip: bool, part: [f64; 4]) -> Result<(String, u32, u32), String> {
    let target = free_name(Path::new(path), "cropped");
    let mut size = (0, 0);
    swap_in(&target, |tmp| unsafe {
        let f = factory()?;
        let dec = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = dec.GetFrame(0)?;
        let pic = turned(&f, &frame, turns, flip)?;
        let (mut w, mut h) = (0u32, 0u32);
        pic.GetSize(&mut w, &mut h)?;
        let (x, y, cw, ch) = geom::crop_pixels(w, h, part);
        size = (cw, ch);
        let clip = f.CreateBitmapClipper()?;
        clip.Initialize(&pic, &WICRect { X: x as i32, Y: y as i32, Width: cw as i32, Height: ch as i32 })?;
        encode(&f, tmp, &GUID_ContainerFormatPng, |to, bag| {
            to.Initialize(bag)?;
            copy_profile(&f, &frame, to);
            write_pixels(&f, to, &clip.cast()?, pic.GetPixelFormat()?)
        })
    })?;
    Ok((target.to_string_lossy().into_owned(), size.0, size.1))
}

/// Largest side and total size of a picture that is worked with (100 million pixels are 400 MB in memory).
const MAX_SIDE: u32 = 32_000;
const MAX_PIXELS: u64 = 100_000_000;

fn size_ok(w: u32, h: u32) -> bool {
    (1..=MAX_SIDE).contains(&w) && (1..=MAX_SIDE).contains(&h) && w as u64 * h as u64 <= MAX_PIXELS
}

/// Width and height the way the camera was held.
pub fn picture_size(path: &Path) -> Option<(u32, u32)> {
    let f = factory().ok()?;
    let (mut w, mut h) = (0, 0);
    // SAFETY: only asks.
    let turns = unsafe {
        let frame = aether_shell_core::media::picfile::decoder(&f, path).and_then(|d| d.GetFrame(0)).ok()?;
        frame.GetSize(&mut w, &mut h).ok()?;
        geom::orient_turns(super::img::orientation(&frame), 0).0
    };
    Some(if turns % 2 == 1 { (h, w) } else { (w, h) })
}

/// Convert, resize and turn a picture into the new file `to` (its name decides the format). A missing side keeps the
/// shape. Returns the size.
pub fn export(from: &Path, to: &Path, w: Option<i32>, h: Option<i32>, turns: i32) -> Result<(i32, i32), String> {
    let bad = |_| format!("{} is not a picture Windows can read", from.display());
    let f = factory().map_err(bad)?;
    // SAFETY: plain WIC calls; the buffer has the size that is named.
    unsafe {
        let frame = aether_shell_core::media::picfile::decoder(&f, from).and_then(|d| d.GetFrame(0)).map_err(bad)?;
        let (mut pw, mut ph) = (0, 0);
        frame.GetSize(&mut pw, &mut ph).map_err(bad)?;
        if !size_ok(pw, ph) {
            return Err(format!("{} is too large", from.display()));
        }
        let (own, flip) = geom::orient_turns(super::img::orientation(&frame), 0);
        let pic = turned(&f, &frame, own + turns.rem_euclid(4) as u32, flip).map_err(bad)?;
        pic.GetSize(&mut pw, &mut ph).map_err(bad)?;
        let side = |a: u32, b: u32, n: i32| ((a as f64 * n as f64 / b as f64).round() as i32).max(1);
        let (nw, nh) = match (w, h) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, side(ph, pw, w)),
            (None, Some(h)) => (side(pw, ph, h), h),
            (None, None) => (pw as i32, ph as i32),
        };
        if nw < 1 || nh < 1 || !size_ok(nw as u32, nh as u32) {
            return Err("The size must be 1 to 32000 pixels a side and at most 100 million in all".to_string());
        }
        let container = match to.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
            Some("png") => GUID_ContainerFormatPng,
            Some("bmp") => GUID_ContainerFormatBmp,
            _ => GUID_ContainerFormatJpeg,
        };
        swap_in(to, |tmp| {
            // Shrinking works on colours multiplied by their alpha, or see-through edges would turn dark.
            let cv = f.CreateFormatConverter()?;
            cv.Initialize(&pic, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom)?;
            let mut src: IWICBitmapSource = cv.cast()?;
            if (nw as u32, nh as u32) != (pw, ph) {
                let s = f.CreateBitmapScaler()?;
                s.Initialize(&src, nw as u32, nh as u32, WICBitmapInterpolationModeFant)?;
                src = s.cast()?;
            }
            let mut px = vec![0u8; nw as usize * nh as usize * 4];
            src.CopyPixels(std::ptr::null(), nw as u32 * 4, &mut px)?;
            if container != GUID_ContainerFormatPng {
                // These formats have no transparency: it becomes white.
                for p in px.chunks_exact_mut(4) {
                    let rest = 255 - p[3];
                    p.iter_mut().for_each(|v| *v = v.saturating_add(rest));
                }
            }
            let bmp = f.CreateBitmapFromMemory(nw as u32, nh as u32, &GUID_WICPixelFormat32bppPBGRA, nw as u32 * 4, &px)?;
            encode(&f, tmp, &container, |to, bag| {
                if let Some(bag) = bag.filter(|_| container == GUID_ContainerFormatJpeg) {
                    let p = PROPBAG2 { pstrName: windows::core::PWSTR(w!("ImageQuality").0 as *mut _), ..Default::default() };
                    let _ = bag.Write(1, &p, &VARIANT::from(0.92f32));
                }
                to.Initialize(bag)?;
                write_pixels(&f, to, &bmp.cast()?, GUID_WICPixelFormat32bppBGRA)
            })
        })
        .map_err(|e| format!("{} could not be written: {e}", to.display()))?;
        Ok((nw, nh))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    const W: u32 = 3000;
    const H: u32 = 40;

    fn dir(name: &str) -> PathBuf {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let d = std::env::temp_dir().join(format!("aether-photos-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Wider than the on-screen copy ever is; the left half is red, the right half blue.
    fn sample(out: &Path, container: GUID) {
        let px: Vec<u8> = (0..W * H).flat_map(|i| if i % W < W / 2 { [0x20u8, 0x20, 0xE0, 255] } else { [0xE0, 0x20, 0x20, 255] }).collect();
        unsafe {
            let f = factory().unwrap();
            let bmp = f.CreateBitmapFromMemory(W, H, &GUID_WICPixelFormat32bppBGRA, W * 4, &px).unwrap();
            encode(&f, out, &container, |to, bag| {
                to.Initialize(bag)?;
                write_pixels(&f, to, &bmp.cast()?, GUID_WICPixelFormat32bppBGRA)
            })
            .unwrap();
        }
    }

    fn read(p: &Path) -> (u32, u32, u32, Vec<u8>) {
        unsafe {
            let f = factory().unwrap();
            let dec = f.CreateDecoderFromFilename(&HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).unwrap();
            let fr = dec.GetFrame(0).unwrap();
            let (mut w, mut h) = (0, 0);
            fr.GetSize(&mut w, &mut h).unwrap();
            let cv = f.CreateFormatConverter().unwrap();
            cv.Initialize(&fr, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom).unwrap();
            let mut px = vec![0u8; (w * h * 4) as usize];
            cv.CopyPixels(std::ptr::null(), w * 4, &mut px).unwrap();
            (w, h, super::super::img::orientation(&fr), px)
        }
    }

    fn near(px: &[u8], w: u32, x: u32, y: u32, want: [u8; 3]) {
        let i = ((y * w + x) * 4) as usize;
        for k in 0..3 {
            assert!((px[i + k] as i32 - want[k] as i32).abs() < 12, "pixel {x},{y}: {:?} instead of {want:?}", &px[i..i + 3]);
        }
    }

    const RED: [u8; 3] = [0x20, 0x20, 0xE0];
    const BLUE: [u8; 3] = [0xE0, 0x20, 0x20];

    #[test]
    fn a_turned_jpeg_keeps_its_picture_and_changes_only_the_orientation() {
        let d = dir("jpg");
        let p = d.join("a.jpg");
        sample(&p, GUID_ContainerFormatJpeg);
        let before = read(&p);
        let ps = p.to_string_lossy().into_owned();
        assert_eq!(save_rotated(&ps, 1, 1, false).unwrap(), ps);
        let after = read(&p);
        assert_eq!((after.0, after.1, after.2), (W, H, 6));
        let worst = before.3.iter().zip(&after.3).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 2, "the picture data changed by up to {worst}");
        near(&after.3, W, 10, 10, RED);
        near(&after.3, W, W - 10, 10, BLUE);
        // Turning it back is a real change too, not "nothing to do".
        save_rotated(&ps, 6, 0, false).unwrap();
        assert_eq!(read(&p).2, 1);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "a temporary file was left behind");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn png_and_bmp_turn_at_full_size() {
        let d = dir("png");
        for (name, c) in [("a.png", GUID_ContainerFormatPng), ("a.bmp", GUID_ContainerFormatBmp)] {
            let p = d.join(name);
            sample(&p, c);
            save_rotated(&p.to_string_lossy(), 1, 1, false).unwrap();
            let (w, h, _, px) = read(&p);
            assert_eq!((w, h), (H, W), "{name}");
            near(&px, w, 10, 10, RED);
            near(&px, w, 10, h - 10, BLUE);
            // Mirrored: blue comes first.
            save_rotated(&p.to_string_lossy(), 1, 3, true).unwrap();
            assert_eq!((read(&p).0, read(&p).1), (W, H));
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_crop_has_every_pixel_of_the_original_and_never_overwrites() {
        let d = dir("crop");
        let p = d.join("a.jpg");
        sample(&p, GUID_ContainerFormatJpeg);
        let ps = p.to_string_lossy().into_owned();
        let (a, w, h) = save_cropped(&ps, 0, false, [0.5, 0.0, 1.0, 1.0]).unwrap();
        assert_eq!((w, h), (W / 2, H));
        near(&read(Path::new(&a)).3, w, 20, 10, BLUE);
        let (b, ..) = save_cropped(&ps, 0, false, [0.0, 0.0, 0.5, 1.0]).unwrap();
        assert_ne!(a, b);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failed_save_leaves_the_original_alone() {
        let d = dir("fail");
        let p = d.join("a.jpg");
        std::fs::write(&p, b"not a picture").unwrap();
        assert!(save_rotated(&p.to_string_lossy(), 1, 1, false).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"not a picture");
        assert!(swap_in(&p, |t| { std::fs::write(t, b"half").unwrap(); Err(windows::core::Error::empty()) }).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"not a picture");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn every_orientation_has_its_number() {
        for o in 1..=8u32 {
            let (t, f) = geom::orient_turns(o, 0);
            assert_eq!(orientation_of(t, f) as u32, o);
        }
    }

    #[test]
    fn a_picture_is_converted_turned_and_resized() {
        let d = dir("export");
        let a = d.join("a.png");
        sample(&a, GUID_ContainerFormatPng);
        assert_eq!(picture_size(&a), Some((W, H)));
        for ext in ["png", "jpg", "bmp"] {
            let b = d.join(format!("b.{ext}"));
            assert_eq!(export(&a, &b, Some(300), None, 0).unwrap(), (300, 4), "{ext}");
            let (w, h, _, px) = read(&b);
            assert_eq!((w, h), (300, 4));
            near(&px, w, 50, 1, RED);
            near(&px, w, 250, 1, BLUE);
        }
        let c = d.join("c.bmp");
        assert_eq!(export(&a, &c, None, None, 1).unwrap(), (H as i32, W as i32));
        near(&read(&c).3, H, 5, 100, RED);
        assert!(export(&a, &d.join("x.png"), Some(40_000), None, 0).is_err() && export(&d.join("none.png"), &c, None, None, 0).is_err());
        // What is see-through turns white where the format has no transparency.
        write_png(&d.join("clear.png").to_string_lossy(), &[0; 16], 2, 2).unwrap();
        export(&d.join("clear.png"), &d.join("clear.jpg"), None, None, 0).unwrap();
        near(&read(&d.join("clear.jpg")).3, 2, 0, 0, [255, 255, 255]);
        let _ = std::fs::remove_dir_all(d);
    }
}
