//! Windows 11 Photos-inspired built-in Image Editor pixel pipeline and atomic full-resolution saver.

use std::path::Path;

use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

use super::geom;
use super::save;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditTab {
    Crop,
    Adjust,
    Filter,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AdjustKey {
    Brightness,
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Saturation,
    Warmth,
    Tint,
    Vignette,
    FilterIntensity,
}

pub const ADJUST_ROWS: &[(AdjustKey, &str, i32, i32)] = &[
    (AdjustKey::Brightness, "Brightness", -100, 100),
    (AdjustKey::Exposure, "Exposure", -100, 100),
    (AdjustKey::Contrast, "Contrast", -100, 100),
    (AdjustKey::Highlights, "Highlights", -100, 100),
    (AdjustKey::Shadows, "Shadows", -100, 100),
    (AdjustKey::Saturation, "Saturation", -100, 100),
    (AdjustKey::Warmth, "Warmth", -100, 100),
    (AdjustKey::Tint, "Tint", -100, 100),
    (AdjustKey::Vignette, "Vignette", 0, 100),
];

pub const FILTER_NAMES: &[&str] = &[
    "Original",
    "Auto Enhance",
    "Vivid",
    "Warm",
    "Cool",
    "Matte",
    "Vintage",
    "B&W",
    "Noir",
    "Dramatic",
];

pub const CROP_PRESETS: &[(&str, Option<(f32, f32)>)] = &[
    ("Free", None),
    ("Original", None),
    ("1:1 Square", Some((1.0, 1.0))),
    ("16:9 Wide", Some((16.0, 9.0))),
    ("4:3 Classic", Some((4.0, 3.0))),
    ("3:2 Photo", Some((3.0, 2.0))),
];

#[derive(Clone, Debug, PartialEq)]
pub struct EditParams {
    pub brightness: i32,
    pub exposure: i32,
    pub contrast: i32,
    pub highlights: i32,
    pub shadows: i32,
    pub saturation: i32,
    pub warmth: i32,
    pub tint: i32,
    pub vignette: i32,
    pub filter: usize,
    pub filter_intensity: i32,
    pub rot: u32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub crop_preset: usize,
    /// Normalized crop box `[left, top, right, bottom]` in `0.0..=1.0` of the displayed (rotated/flipped) image.
    pub crop_norm: [f32; 4],
}

impl Default for EditParams {
    fn default() -> Self {
        Self {
            brightness: 0,
            exposure: 0,
            contrast: 0,
            highlights: 0,
            shadows: 0,
            saturation: 0,
            warmth: 0,
            tint: 0,
            vignette: 0,
            filter: 0,
            filter_intensity: 100,
            rot: 0,
            flip_h: false,
            flip_v: false,
            crop_preset: 0,
            crop_norm: [0.0, 0.0, 1.0, 1.0],
        }
    }
}

impl EditParams {
    pub fn has_pixel_edits(&self) -> bool {
        self.brightness != 0
            || self.exposure != 0
            || self.contrast != 0
            || self.highlights != 0
            || self.shadows != 0
            || self.saturation != 0
            || self.warmth != 0
            || self.tint != 0
            || self.vignette != 0
            || (self.filter != 0 && self.filter_intensity > 0)
    }

    pub fn has_crop(&self) -> bool {
        self.crop_norm[0] > 0.002
            || self.crop_norm[1] > 0.002
            || self.crop_norm[2] < 0.998
            || self.crop_norm[3] < 0.998
    }

    pub fn is_dirty(&self) -> bool {
        self.has_pixel_edits() || self.has_crop() || (self.rot % 4) != 0 || self.flip_h || self.flip_v
    }

    pub fn get(&self, k: AdjustKey) -> i32 {
        match k {
            AdjustKey::Brightness => self.brightness,
            AdjustKey::Exposure => self.exposure,
            AdjustKey::Contrast => self.contrast,
            AdjustKey::Highlights => self.highlights,
            AdjustKey::Shadows => self.shadows,
            AdjustKey::Saturation => self.saturation,
            AdjustKey::Warmth => self.warmth,
            AdjustKey::Tint => self.tint,
            AdjustKey::Vignette => self.vignette,
            AdjustKey::FilterIntensity => self.filter_intensity,
        }
    }

    pub fn set(&mut self, k: AdjustKey, val: i32) {
        match k {
            AdjustKey::Brightness => self.brightness = val.clamp(-100, 100),
            AdjustKey::Exposure => self.exposure = val.clamp(-100, 100),
            AdjustKey::Contrast => self.contrast = val.clamp(-100, 100),
            AdjustKey::Highlights => self.highlights = val.clamp(-100, 100),
            AdjustKey::Shadows => self.shadows = val.clamp(-100, 100),
            AdjustKey::Saturation => self.saturation = val.clamp(-100, 100),
            AdjustKey::Warmth => self.warmth = val.clamp(-100, 100),
            AdjustKey::Tint => self.tint = val.clamp(-100, 100),
            AdjustKey::Vignette => self.vignette = val.clamp(0, 100),
            AdjustKey::FilterIntensity => self.filter_intensity = val.clamp(0, 100),
        }
    }

    /// Snap normalized crop box to a centered aspect ratio (`aspect_w / aspect_h`) on an image of size `img_w x img_h`.
    pub fn apply_crop_preset(&mut self, preset: usize, img_w: f32, img_h: f32) {
        self.crop_preset = preset.min(CROP_PRESETS.len() - 1);
        if preset == 0 || preset == 1 {
            self.crop_norm = [0.0, 0.0, 1.0, 1.0];
            return;
        }
        let Some((aw, ah)) = CROP_PRESETS[self.crop_preset].1 else {
            self.crop_norm = [0.0, 0.0, 1.0, 1.0];
            return;
        };
        let cur_aspect = (img_w.max(1.0)) / (img_h.max(1.0));
        let target = aw / ah;
        if cur_aspect > target {
            let nw = (target / cur_aspect).clamp(0.1, 1.0);
            let m = (1.0 - nw) * 0.5;
            self.crop_norm = [m, 0.0, 1.0 - m, 1.0];
        } else {
            let nh = (cur_aspect / target).clamp(0.1, 1.0);
            let m = (1.0 - nh) * 0.5;
            self.crop_norm = [0.0, m, 1.0, 1.0 - m];
        }
    }
}

/// Apply all color/light/filter/vignette edits to premultiplied BGRA pixels (`w * h * 4`).
pub fn apply_edits_pbgra(src: &[u8], w: u32, h: u32, p: &EditParams) -> Vec<u8> {
    if !p.has_pixel_edits() || w == 0 || h == 0 {
        return src.to_vec();
    }
    let len = (w as usize) * (h as usize) * 4;
    if src.len() < len {
        return src.to_vec();
    }

    let bright = p.brightness as f32 / 100.0 * 0.35;
    let exp_mul = 2.0f32.powf(p.exposure as f32 / 100.0 * 1.4);
    let contrast = 1.0 + (p.contrast as f32 / 100.0) * 0.85;
    let hi = p.highlights as f32 / 100.0 * 0.45;
    let sh = p.shadows as f32 / 100.0 * 0.45;
    let sat = 1.0 + p.saturation as f32 / 100.0;
    let warmth = p.warmth as f32 / 100.0 * 0.16;
    let tint = p.tint as f32 / 100.0 * 0.14;
    let vig = p.vignette as f32 / 100.0 * 0.72;
    let f_amt = if p.filter == 0 { 0.0 } else { (p.filter_intensity as f32 / 100.0).clamp(0.0, 1.0) };

    // Optional Auto-Enhance luma stretch (sampled quickly on a stride).
    let (auto_lo, auto_scale) = if p.filter == 1 && f_amt > 0.0 {
        let mut lo = 1.0f32;
        let mut hi_v = 0.0f32;
        let step = ((w * h / 4096).max(1) as usize) * 4;
        let mut i = 0usize;
        while i + 3 < len {
            let a = src[i + 3];
            if a > 16 {
                let inv_a = 1.0 / (a as f32);
                let l = (0.114 * src[i] as f32 + 0.587 * src[i + 1] as f32 + 0.299 * src[i + 2] as f32) * inv_a;
                if l < lo {
                    lo = l;
                }
                if l > hi_v {
                    hi_v = l;
                }
            }
            i += step;
        }
        let span = (hi_v - lo).max(0.25);
        (lo * 0.5, (1.0 / span).clamp(1.0, 1.35))
    } else {
        (0.0, 1.0)
    };

    let mut out = vec![0u8; len];
    let inv_w = 2.0 / (w.max(1) as f32);
    let inv_h = 2.0 / (h.max(1) as f32);

    for y in 0..h {
        let dy = y as f32 * inv_h - 1.0;
        let dy2 = dy * dy;
        let row = (y as usize) * (w as usize) * 4;
        for x in 0..w {
            let idx = row + (x as usize) * 4;
            let a_u8 = src[idx + 3];
            if a_u8 == 0 {
                continue;
            }
            let a = a_u8 as f32 / 255.0;
            let inv_a = 1.0 / (a_u8 as f32);
            let mut b = src[idx] as f32 * inv_a;
            let mut g = src[idx + 1] as f32 * inv_a;
            let mut r = src[idx + 2] as f32 * inv_a;

            // Exposure & Brightness
            r = r * exp_mul + bright;
            g = g * exp_mul + bright;
            b = b * exp_mul + bright;

            // Highlights & Shadows (smooth luma-weighted lift/pull)
            if hi != 0.0 || sh != 0.0 {
                let l = (0.299 * r + 0.587 * g + 0.114 * b).clamp(0.0, 1.0);
                let hi_w = l * l;
                let sh_w = (1.0 - l) * (1.0 - l);
                let delta = hi * hi_w + sh * sh_w;
                r += delta;
                g += delta;
                b += delta;
            }

            // Contrast around mid-grey
            if (contrast - 1.0).abs() > 0.0001 {
                r = (r - 0.5) * contrast + 0.5;
                g = (g - 0.5) * contrast + 0.5;
                b = (b - 0.5) * contrast + 0.5;
            }

            // Warmth & Tint
            if warmth != 0.0 || tint != 0.0 {
                r += warmth + tint * 0.35;
                g -= tint * 0.7;
                b -= warmth - tint * 0.35;
            }

            // Saturation
            if (sat - 1.0).abs() > 0.0001 {
                let l = 0.299 * r + 0.587 * g + 0.114 * b;
                r = l + (r - l) * sat;
                g = l + (g - l) * sat;
                b = l + (b - l) * sat;
            }

            // Filter Presets (blended by filter_intensity)
            if f_amt > 0.0 {
                let (mut fr, mut fg, mut fb) = (r, g, b);
                match p.filter {
                    1 => {
                        // Auto Enhance: gentle dynamic range + pop
                        fr = (fr - auto_lo) * auto_scale;
                        fg = (fg - auto_lo) * auto_scale;
                        fb = (fb - auto_lo) * auto_scale;
                        let l = 0.299 * fr + 0.587 * fg + 0.114 * fb;
                        fr = l + (fr - l) * 1.14;
                        fg = l + (fg - l) * 1.14;
                        fb = l + (fb - l) * 1.14;
                    }
                    2 => {
                        // Vivid
                        fr = (fr - 0.5) * 1.16 + 0.5;
                        fg = (fg - 0.5) * 1.16 + 0.5;
                        fb = (fb - 0.5) * 1.16 + 0.5;
                        let l = 0.299 * fr + 0.587 * fg + 0.114 * fb;
                        fr = l + (fr - l) * 1.38;
                        fg = l + (fg - l) * 1.38;
                        fb = l + (fb - l) * 1.38;
                    }
                    3 => {
                        // Warm (Golden)
                        fr = fr * 1.10 + 0.03;
                        fg = fg * 1.03 + 0.01;
                        fb = fb * 0.86;
                    }
                    4 => {
                        // Cool (Arctic)
                        fr = fr * 0.88;
                        fg = fg * 1.01 + 0.01;
                        fb = fb * 1.14 + 0.03;
                    }
                    5 => {
                        // Matte (Lifted blacks, soft contrast)
                        fr = fr * 0.84 + 0.09;
                        fg = fg * 0.84 + 0.09;
                        fb = fb * 0.86 + 0.10;
                        let l = 0.299 * fr + 0.587 * fg + 0.114 * fb;
                        fr = l + (fr - l) * 0.85;
                        fg = l + (fg - l) * 0.85;
                        fb = l + (fb - l) * 0.85;
                    }
                    6 => {
                        // Vintage (Sepia film)
                        let tr = (0.393 * fr + 0.769 * fg + 0.189 * fb) * 0.96 + 0.04;
                        let tg = (0.349 * fr + 0.686 * fg + 0.168 * fb) * 0.94 + 0.03;
                        let tb = (0.272 * fr + 0.534 * fg + 0.131 * fb) * 0.88 + 0.02;
                        fr = tr;
                        fg = tg;
                        fb = tb;
                    }
                    7 => {
                        // B&W
                        let l = 0.299 * fr + 0.587 * fg + 0.114 * fb;
                        fr = l;
                        fg = l;
                        fb = l;
                    }
                    8 => {
                        // Noir (High-contrast monochrome)
                        let l = (0.299 * fr + 0.587 * fg + 0.114 * fb - 0.5) * 1.48 + 0.48;
                        fr = l;
                        fg = l;
                        fb = l;
                    }
                    9 => {
                        // Dramatic (Deep shadows, crisp punch)
                        fr = (fr - 0.5) * 1.32 + 0.47;
                        fg = (fg - 0.5) * 1.32 + 0.47;
                        fb = (fb - 0.5) * 1.32 + 0.49;
                        let l = 0.299 * fr + 0.587 * fg + 0.114 * fb;
                        fr = l + (fr - l) * 0.78;
                        fg = l + (fg - l) * 0.78;
                        fb = l + (fb - l) * 0.78;
                    }
                    _ => {}
                }
                r += (fr - r) * f_amt;
                g += (fg - g) * f_amt;
                b += (fb - b) * f_amt;
            }

            // Vignette
            if vig > 0.0 {
                let dx = x as f32 * inv_w - 1.0;
                let dist2 = (dx * dx + dy2) * 0.5;
                let atten = (1.0 - vig * dist2.clamp(0.0, 1.5)).clamp(0.15, 1.0);
                r *= atten;
                g *= atten;
                b *= atten;
            }

            let scale_a = a * 255.0;
            out[idx] = (b.clamp(0.0, 1.0) * scale_a + 0.5) as u8;
            out[idx + 1] = (g.clamp(0.0, 1.0) * scale_a + 0.5) as u8;
            out[idx + 2] = (r.clamp(0.0, 1.0) * scale_a + 0.5) as u8;
            out[idx + 3] = a_u8;
        }
    }
    out
}

/// Apply rotation, flip H/V, crop, and pixel edits to the full-resolution source file and save cleanly.
pub fn save_edited_file(path: &str, orient: u32, params: &EditParams, save_copy: bool) -> Result<String, String> {
    let src_path = Path::new(path);
    let target = if save_copy {
        save::free_name(src_path, "edited")
    } else {
        // Keep original format when JPEG/PNG/BMP, otherwise save PNG copy to prevent data loss.
        let ext = src_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp") {
            src_path.to_path_buf()
        } else {
            save::free_name(src_path, "edited")
        }
    };

    // Decode full-res via WIC and apply orientation + edit transforms + crop + pixel adjustments.
    let (px, out_w, out_h) = unsafe {
        let f: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(|e| e.message())?;
        let dec = f
            .CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .map_err(|e| e.message())?;
        let frame = dec.GetFrame(0).map_err(|e| e.message())?;
        let cv = f.CreateFormatConverter().map_err(|e| e.message())?;
        cv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .map_err(|e| e.message())?;

        // Cache into memory before flip/rotate.
        let mut cur: IWICBitmapSource = f
            .CreateBitmapFromSource(&cv, WICBitmapCacheOnLoad)
            .map_err(|e| e.message())?
            .cast()
            .map_err(|e| e.message())?;

        let (base_turns, base_flip) = geom::orient_turns(orient, params.rot);
        let turn_opt = [
            WICBitmapTransformRotate0,
            WICBitmapTransformRotate90,
            WICBitmapTransformRotate180,
            WICBitmapTransformRotate270,
        ][(base_turns % 4) as usize];

        let mut steps = Vec::new();
        if base_flip {
            steps.push(WICBitmapTransformFlipHorizontal);
        }
        if turn_opt != WICBitmapTransformRotate0 {
            steps.push(turn_opt);
        }
        if params.flip_h {
            steps.push(WICBitmapTransformFlipHorizontal);
        }
        if params.flip_v {
            steps.push(WICBitmapTransformFlipVertical);
        }
        for step in steps {
            let r = f.CreateBitmapFlipRotator().map_err(|e| e.message())?;
            r.Initialize(&cur, step).map_err(|e| e.message())?;
            cur = r.cast().map_err(|e| e.message())?;
        }

        let (mut w, mut h) = (0u32, 0u32);
        cur.GetSize(&mut w, &mut h).map_err(|e| e.message())?;
        if w == 0 || h == 0 {
            return Err("Image has zero size".into());
        }

        // Apply normalized crop.
        let cl = ((params.crop_norm[0].clamp(0.0, 0.99) * w as f32).round() as i32).clamp(0, w as i32 - 1);
        let ct = ((params.crop_norm[1].clamp(0.0, 0.99) * h as f32).round() as i32).clamp(0, h as i32 - 1);
        let cr = ((params.crop_norm[2].clamp(0.01, 1.0) * w as f32).round() as i32).clamp(cl + 1, w as i32);
        let cb = ((params.crop_norm[3].clamp(0.01, 1.0) * h as f32).round() as i32).clamp(ct + 1, h as i32);
        let cw = (cr - cl) as u32;
        let ch = (cb - ct) as u32;

        let clip_rect = WICRect { X: cl, Y: ct, Width: cw as i32, Height: ch as i32 };
        let mut buf = vec![0u8; (cw as usize) * (ch as usize) * 4];
        cur.CopyPixels(&clip_rect, cw * 4, &mut buf).map_err(|e| e.message())?;
        let edited = apply_edits_pbgra(&buf, cw, ch, params);
        (edited, cw, ch)
    };

    let target_str = target.to_string_lossy().into_owned();
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    let container: GUID = match ext.as_str() {
        "jpg" | "jpeg" => GUID_ContainerFormatJpeg,
        "bmp" => GUID_ContainerFormatBmp,
        _ => GUID_ContainerFormatPng,
    };
    if container == GUID_ContainerFormatPng {
        save::write_png(&target_str, &px, out_w, out_h)?;
    } else {
        save::write_with_container(&target_str, &px, out_w, out_h, container)?;
    }
    Ok(target_str)
}
