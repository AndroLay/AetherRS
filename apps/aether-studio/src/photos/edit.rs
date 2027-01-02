//! Windows 11 Photos-inspired built-in Image Editor pixel pipeline and atomic full-resolution saver.

use aether_core::few::SortFew;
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
    Export,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CropShape {
    Rect,
    Ellipse,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MarkupTool {
    None,
    Arrow,
    Box,
    Text,
}

/// Vector markup annotation stored in normalized `[0.0, 1.0]` coordinates of the displayed image.
#[derive(Clone, Debug, PartialEq)]
pub enum PhotoMarkup {
    Arrow { x0: f32, y0: f32, x1: f32, y1: f32, color: (u8, u8, u8) },
    Box { x0: f32, y0: f32, x1: f32, y1: f32, color: (u8, u8, u8) },
    Text { x: f32, y: f32, text: String, color: (u8, u8, u8) },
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
    Sepia,
    Sharpness,
    Vignette,
    FilterIntensity,
    Straighten,
    AlphaTolerance,
    ExportQuality,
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
    (AdjustKey::Sepia, "Sepia", 0, 100),
    (AdjustKey::Sharpness, "Sharpness", 0, 100),
    (AdjustKey::Vignette, "Vignette", 0, 100),
];

/// The name of a slider, its smallest and its largest value.
pub fn slider_of(key: AdjustKey) -> (&'static str, i32, i32) {
    match key {
        AdjustKey::Straighten => ("Straighten (\u{00B0})", -45, 45),
        AdjustKey::AlphaTolerance => ("Tolerance", 5, 80),
        AdjustKey::ExportQuality => ("Quality (%)", 40, 100),
        _ => ADJUST_ROWS.iter().find(|r| r.0 == key).map_or(("Strength", 0, 100), |r| (r.1, r.2, r.3)),
    }
}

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
    pub sepia: i32,
    pub sharpness: i32,
    pub vignette: i32,
    pub filter: usize,
    pub filter_intensity: i32,
    pub rot: u32,
    pub flip_h: bool,
    pub flip_v: bool,
    /// Free straighten angle in degrees (`-45..=45`).
    pub straighten: i32,
    /// Strip EXIF / GPS metadata on save (WIC re-encode writes clean pixels without GPS tags).
    pub strip_exif: bool,
    pub crop_preset: usize,
    pub crop_shape: CropShape,
    /// Normalized crop box `[left, top, right, bottom]` in `0.0..=1.0` of the displayed (rotated/flipped) image.
    pub crop_norm: [f32; 4],
    /// 1-click subject cutout (removes border-connected backdrop to transparent PNG).
    pub remove_bg: bool,
    /// Instant Alpha flood-fill seed `(nx, ny)` in `[0.0, 1.0]` normalized image coords.
    pub instant_alpha_seed: Option<(f32, f32)>,
    pub alpha_tolerance: i32,
    pub export_quality: i32,
    /// Vector markups (arrows, highlight boxes, text notes) burned onto the image cleanly.
    pub markups: Vec<PhotoMarkup>,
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
            sepia: 0,
            sharpness: 0,
            vignette: 0,
            filter: 0,
            filter_intensity: 100,
            rot: 0,
            flip_h: false,
            flip_v: false,
            straighten: 0,
            strip_exif: true,
            crop_preset: 0,
            crop_shape: CropShape::Rect,
            crop_norm: [0.0, 0.0, 1.0, 1.0],
            remove_bg: false,
            instant_alpha_seed: None,
            alpha_tolerance: 28,
            export_quality: 90,
            markups: Vec::new(),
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
            || self.sepia != 0
            || self.sharpness != 0
            || self.vignette != 0
            || self.straighten != 0
            || self.remove_bg
            || self.instant_alpha_seed.is_some()
            || !self.markups.is_empty()
            || (self.filter != 0 && self.filter_intensity > 0)
    }

    pub fn needs_alpha_png(&self) -> bool {
        self.crop_shape == CropShape::Ellipse || self.remove_bg || self.instant_alpha_seed.is_some()
    }

    pub fn has_crop(&self) -> bool {
        self.crop_shape == CropShape::Ellipse
            || self.crop_norm[0] > 0.002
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
            AdjustKey::Sepia => self.sepia,
            AdjustKey::Sharpness => self.sharpness,
            AdjustKey::Vignette => self.vignette,
            AdjustKey::FilterIntensity => self.filter_intensity,
            AdjustKey::Straighten => self.straighten,
            AdjustKey::AlphaTolerance => self.alpha_tolerance,
            AdjustKey::ExportQuality => self.export_quality,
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
            AdjustKey::Sepia => self.sepia = val.clamp(0, 100),
            AdjustKey::Sharpness => self.sharpness = val.clamp(0, 100),
            AdjustKey::Vignette => self.vignette = val.clamp(0, 100),
            AdjustKey::FilterIntensity => self.filter_intensity = val.clamp(0, 100),
            AdjustKey::Straighten => self.straighten = val.clamp(-45, 45),
            AdjustKey::AlphaTolerance => self.alpha_tolerance = val.clamp(5, 80),
            AdjustKey::ExportQuality => self.export_quality = val.clamp(40, 100),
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

/// Passive aspect-ratio readout for `Free` crop mode (strictly informational — zero magnetic snapping).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PassiveRatio {
    pub label: &'static str,
    pub exact: bool,
}

const PASSIVE_RATIOS: &[(&str, f32)] = &[
    ("1:1", 1.0),
    ("4:3", 4.0 / 3.0),
    ("3:4", 3.0 / 4.0),
    ("3:2", 3.0 / 2.0),
    ("2:3", 2.0 / 3.0),
    ("4:5", 4.0 / 5.0),
    ("5:4", 5.0 / 4.0),
    ("16:9", 16.0 / 9.0),
    ("9:16", 9.0 / 16.0),
    ("16:10", 16.0 / 10.0),
    ("10:16", 10.0 / 16.0),
    ("21:9", 21.0 / 9.0),
];

/// Zero-allocation passive aspect ratio detector (`<= 1.5%` shows `≈`, `<= 0.2%` or `±2 px` shows exact).
pub fn detect_passive_ratio(crop_w: f32, crop_h: f32, orig_w: f32, orig_h: f32) -> Option<PassiveRatio> {
    if crop_w < 8.0 || crop_h < 8.0 {
        return None;
    }
    let ratio = crop_w / crop_h;
    let mut best: Option<(f32, &'static str, bool)> = None;
    for &(label, target) in PASSIVE_RATIOS {
        let rel_err = (ratio - target).abs() / target;
        let px_err = (crop_w - crop_h * target).abs();
        if rel_err <= 0.015 || px_err <= 2.0 {
            let exact = rel_err <= 0.002 || px_err <= 2.0;
            if best.is_none_or(|b| rel_err < b.0) {
                best = Some((rel_err, label, exact));
            }
        }
    }
    if orig_w >= 8.0 && orig_h >= 8.0 {
        let orig_r = orig_w / orig_h;
        let rel_err = (ratio - orig_r).abs() / orig_r;
        let px_err = (crop_w - crop_h * orig_r).abs();
        if (rel_err <= 0.015 || px_err <= 2.0) && best.is_none_or(|b| rel_err < b.0) {
            let exact = rel_err <= 0.002 || px_err <= 2.0;
            best = Some((rel_err, "Original", exact));
        }
    }
    best.map(|(_, label, exact)| PassiveRatio { label, exact })
}

/// Downscale `src_pbgra` once to `~120 px` wide (`< 60 KB`) and render all 10 live real-photo filter thumbnails.
pub fn generate_filter_previews(src_pbgra: &[u8], w: u32, h: u32) -> Vec<(Vec<u8>, u32, u32)> {
    if w == 0 || h == 0 || src_pbgra.len() < (w as usize) * (h as usize) * 4 {
        return Vec::new();
    }
    let tw = w.min(120).max(16);
    let th = ((h as f32 * (tw as f32 / w as f32)).round() as u32).clamp(16, 120);
    let mut mini = vec![0u8; (tw as usize) * (th as usize) * 4];
    for y in 0..th {
        let sy = ((y as u64 * h as u64) / th as u64).min(h as u64 - 1) as usize;
        for x in 0..tw {
            let sx = ((x as u64 * w as u64) / tw as u64).min(w as u64 - 1) as usize;
            let si = (sy * w as usize + sx) * 4;
            let di = (y as usize * tw as usize + x as usize) * 4;
            mini[di..di + 4].copy_from_slice(&src_pbgra[si..si + 4]);
        }
    }
    (0..FILTER_NAMES.len())
        .map(|fi| {
            if fi == 0 {
                (mini.clone(), tw, th)
            } else {
                let p = EditParams { filter: fi, filter_intensity: 100, ..EditParams::default() };
                (apply_edits_pbgra(&mini, tw, th, &p), tw, th)
            }
        })
        .collect()
}

/// Extract up to `max_colors` distinct dominant RGB swatches from a premultiplied BGRA image
/// for the Photos v2 Info Drawer palette.
pub fn extract_dominant_palette(src_pbgra: &[u8], max_colors: usize) -> Vec<(u8, u8, u8)> {
    let mut bins: [(u64, u64, u64, u64); 12] = [(0, 0, 0, 0); 12];
    let total = src_pbgra.len() / 4;
    let step = (total / 2048).max(1);
    for i in (0..total).step_by(step) {
        let px = &src_pbgra[i * 4..i * 4 + 4];
        if px[3] < 32 {
            continue;
        }
        let (b, g, r) = (px[0], px[1], px[2]);
        let (h, s, _) = aether_theme::rgb_to_hsl(r, g, b);
        if s < 0.14 {
            continue;
        }
        let bin = ((h * 12.0).floor() as usize).min(11);
        bins[bin].0 += 1;
        bins[bin].1 += u64::from(r);
        bins[bin].2 += u64::from(g);
        bins[bin].3 += u64::from(b);
    }
    let mut ranked: Vec<(u64, (u8, u8, u8))> = bins
        .iter()
        .filter(|b| b.0 > 0)
        .map(|b| (b.0, ((b.1 / b.0) as u8, (b.2 / b.0) as u8, (b.3 / b.0) as u8)))
        .collect();
    ranked.sort_few_by(|a, b| b.0.cmp(&a.0));
    ranked.into_iter().take(max_colors.clamp(1, 8)).map(|(_, rgb)| rgb).collect()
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
    let sepia = (p.sepia as f32 / 100.0).clamp(0.0, 1.0);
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

            // Sepia tone slider
            if sepia > 0.0 {
                let sr = (0.393 * r + 0.769 * g + 0.189 * b).min(1.0);
                let sg = (0.349 * r + 0.686 * g + 0.168 * b).min(1.0);
                let sb = (0.272 * r + 0.534 * g + 0.131 * b).min(1.0);
                r += (sr - r) * sepia;
                g += (sg - g) * sepia;
                b += (sb - b) * sepia;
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
    if p.sharpness > 0 {
        out = apply_sharpness_pbgra(&out, w, h, p.sharpness);
    }
    if p.straighten != 0 {
        out = rotate_straighten_pbgra(&out, w, h, p.straighten);
    }
    if p.remove_bg {
        out = remove_background_pbgra(&out, w, h, p.alpha_tolerance.clamp(12, 75) as u8);
    }
    if let Some((nx, ny)) = p.instant_alpha_seed {
        out = instant_alpha_pbgra(&out, w, h, nx, ny, p.alpha_tolerance.clamp(5, 80) as u8);
    }
    if !p.markups.is_empty() {
        burn_markups_pbgra(&mut out, w, h, &p.markups);
    }
    out
}

/// Burn vector markups (`Arrow`, `Box`, `Text` badge) directly onto premultiplied BGRA pixels.
pub fn burn_markups_pbgra(px: &mut [u8], w: u32, h: u32, markups: &[PhotoMarkup]) {
    if w == 0 || h == 0 || px.len() < (w as usize) * (h as usize) * 4 {
        return;
    }
    let wi = w as i32;
    let hi = h as i32;
    let rad = ((w.min(h) / 260) as i32).clamp(2, 6);
    let draw_disc = |buf: &mut [u8], cx: i32, cy: i32, r: i32, col: (u8, u8, u8)| {
        let r2 = r * r;
        for dy in -r..=r {
            let py = cy + dy;
            if py < 0 || py >= hi { continue; }
            for dx in -r..=r {
                if dx * dx + dy * dy <= r2 {
                    let px_x = cx + dx;
                    if px_x < 0 || px_x >= wi { continue; }
                    let i = ((py * wi + px_x) * 4) as usize;
                    buf[i] = col.2;
                    buf[i + 1] = col.1;
                    buf[i + 2] = col.0;
                    buf[i + 3] = 255;
                }
            }
        }
    };
    let draw_line = |buf: &mut [u8], x0: i32, y0: i32, x1: i32, y1: i32, r: i32, col: (u8, u8, u8)| {
        let dx = (x1 - x0) as f32;
        let dy = (y1 - y0) as f32;
        let steps = dx.abs().max(dy.abs()).max(1.0) as i32;
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            draw_disc(buf, (x0 as f32 + dx * t).round() as i32, (y0 as f32 + dy * t).round() as i32, r, col);
        }
    };
    for m in markups {
        match m {
            PhotoMarkup::Arrow { x0, y0, x1, y1, color } => {
                let (ax, ay) = ((*x0 * w as f32) as i32, (*y0 * h as f32) as i32);
                let (bx, by) = ((*x1 * w as f32) as i32, (*y1 * h as f32) as i32);
                draw_line(px, ax, ay, bx, by, rad, *color);
                let ang = ((by - ay) as f32).atan2((bx - ax) as f32);
                let head = (rad as f32 * 5.0).max(16.0);
                for d in [2.62f32, -2.62f32] {
                    let hx = (bx as f32 + head * (ang + d).cos()).round() as i32;
                    let hy = (by as f32 + head * (ang + d).sin()).round() as i32;
                    draw_line(px, bx, by, hx, hy, rad, *color);
                }
            }
            PhotoMarkup::Box { x0, y0, x1, y1, color } => {
                let lx = ((*x0).min(*x1) * w as f32) as i32;
                let rx = ((*x0).max(*x1) * w as f32) as i32;
                let ty = ((*y0).min(*y1) * h as f32) as i32;
                let by = ((*y0).max(*y1) * h as f32) as i32;
                draw_line(px, lx, ty, rx, ty, rad, *color);
                draw_line(px, lx, by, rx, by, rad, *color);
                draw_line(px, lx, ty, lx, by, rad, *color);
                draw_line(px, rx, ty, rx, by, rad, *color);
            }
            PhotoMarkup::Text { x, y, text, color } => {
                let bx = ((*x * w as f32) as i32).clamp(0, wi.saturating_sub(24));
                let by = ((*y * h as f32) as i32).clamp(0, hi.saturating_sub(24));
                let bw = ((text.chars().count() as i32 * 11 + 20).clamp(40, wi - bx)).max(24);
                let bh = (rad * 8).clamp(24, 48).min(hi - by);
                for yy in by..(by + bh).min(hi) {
                    for xx in bx..(bx + bw).min(wi) {
                        let i = ((yy * wi + xx) * 4) as usize;
                        let edge = xx == bx || yy == by || xx == bx + bw - 1 || yy == by + bh - 1;
                        if edge {
                            px[i] = color.2;
                            px[i + 1] = color.1;
                            px[i + 2] = color.0;
                            px[i + 3] = 255;
                        } else {
                            px[i] = (px[i] / 5).saturating_add(28);
                            px[i + 1] = (px[i + 1] / 5).saturating_add(16);
                            px[i + 2] = (px[i + 2] / 5).saturating_add(18);
                            px[i + 3] = 255;
                        }
                    }
                }
            }
        }
    }
}

/// Compute 64-bin `(R, G, B, Luma)` histogram of a premultiplied BGRA image for live Adjust Color visualization.
pub fn compute_histogram(src: &[u8]) -> ([u32; 64], [u32; 64], [u32; 64], [u32; 64]) {
    let (mut hr, mut hg, mut hb, mut hl) = ([0u32; 64], [0u32; 64], [0u32; 64], [0u32; 64]);
    let total = src.len() / 4;
    if total == 0 {
        return (hr, hg, hb, hl);
    }
    let step = (total / 16_384).max(1);
    for i in (0..total).step_by(step) {
        let p = &src[i * 4..i * 4 + 4];
        let a = p[3] as u32;
        if a < 16 {
            continue;
        }
        let (b, g, r) = if a == 255 {
            (p[0], p[1], p[2])
        } else {
            (
                ((p[0] as u32 * 255) / a).min(255) as u8,
                ((p[1] as u32 * 255) / a).min(255) as u8,
                ((p[2] as u32 * 255) / a).min(255) as u8,
            )
        };
        let l = ((77 * r as u32 + 150 * g as u32 + 29 * b as u32) >> 8).min(255) as usize;
        hr[(r as usize) >> 2] += 1;
        hg[(g as usize) >> 2] += 1;
        hb[(b as usize) >> 2] += 1;
        hl[l >> 2] += 1;
    }
    (hr, hg, hb, hl)
}

/// 1-click Auto Levels: analyze 2nd/98th luminance percentiles and set balanced Exposure, Contrast, Shadows & Highlights.
pub fn auto_levels(params: &mut EditParams, src: &[u8]) {
    let (_, _, _, hl) = compute_histogram(src);
    let total: u32 = hl.iter().sum();
    if total < 32 {
        return;
    }
    let lo_t = (total as f32 * 0.02) as u32;
    let hi_t = (total as f32 * 0.98) as u32;
    let mut acc = 0u32;
    let mut p02 = 0usize;
    let mut p98 = 63usize;
    for (i, &c) in hl.iter().enumerate() {
        acc += c;
        if acc >= lo_t {
            p02 = i;
            break;
        }
    }
    acc = 0;
    for (i, &c) in hl.iter().enumerate() {
        acc += c;
        if acc >= hi_t {
            p98 = i;
            break;
        }
    }
    let lo = p02 as f32 / 63.0;
    let hi = p98 as f32 / 63.0;
    let span = (hi - lo).max(0.18);
    let mid = (lo + hi) * 0.5;
    params.exposure = (((0.50 - mid) * 70.0).round() as i32).clamp(-35, 35);
    params.contrast = (((0.88 - span) * 65.0).round() as i32).clamp(-20, 48);
    params.shadows = if lo < 0.06 { 18 } else { 0 };
    params.highlights = if hi > 0.95 { -16 } else { 0 };
    params.saturation = params.saturation.max(8);
}

/// 3x3 unsharp-mask sharpening (`amount` in `0..=100`).
pub fn apply_sharpness_pbgra(src: &[u8], w: u32, h: u32, amount: i32) -> Vec<u8> {
    let amt = (amount.clamp(0, 100) as f32 / 100.0) * 1.45;
    if amt <= 0.001 || w < 3 || h < 3 {
        return src.to_vec();
    }
    let mut out = src.to_vec();
    let ws = w as usize;
    let hs = h as usize;
    for y in 1..hs - 1 {
        for x in 1..ws - 1 {
            let i = (y * ws + x) * 4;
            let a = src[i + 3];
            if a == 0 {
                continue;
            }
            let up = ((y - 1) * ws + x) * 4;
            let dn = ((y + 1) * ws + x) * 4;
            let lf = (y * ws + (x - 1)) * 4;
            let rt = (y * ws + (x + 1)) * 4;
            for c in 0..3 {
                let center = src[i + c] as f32;
                let blur = (src[up + c] as f32 + src[dn + c] as f32 + src[lf + c] as f32 + src[rt + c] as f32) * 0.25;
                let sharp = center + (center - blur) * amt;
                out[i + c] = sharp.clamp(0.0, a as f32) as u8;
            }
        }
    }
    out
}

/// Apply smooth anti-aliased ellipse alpha mask across the cropped image bounds.
pub fn apply_ellipse_mask_pbgra(px: &mut [u8], w: u32, h: u32) {
    if w < 2 || h < 2 || px.len() < (w as usize) * (h as usize) * 4 {
        return;
    }
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let rx = (w as f32 * 0.5).max(1.0);
    let ry = (h as f32 * 0.5).max(1.0);
    let aa = 1.5 / rx.min(ry);
    for y in 0..h {
        let dy = (y as f32 + 0.5 - cy) / ry;
        let dy2 = dy * dy;
        let row = (y as usize) * (w as usize) * 4;
        for x in 0..w {
            let dx = (x as f32 + 0.5 - cx) / rx;
            let dist = (dx * dx + dy2).sqrt();
            if dist >= 1.0 + aa {
                let i = row + (x as usize) * 4;
                px[i..i + 4].fill(0);
            } else if dist > 1.0 - aa {
                let k = ((1.0 + aa - dist) / (2.0 * aa)).clamp(0.0, 1.0);
                let i = row + (x as usize) * 4;
                for c in 0..4 {
                    px[i + c] = ((px[i + c] as f32) * k + 0.5) as u8;
                }
            }
        }
    }
}

/// 1-click Remove Background: border-seeded BFS color-similarity cutout with soft alpha feathering.
pub fn remove_background_pbgra(src: &[u8], w: u32, h: u32, tolerance: u8) -> Vec<u8> {
    if w < 4 || h < 4 || src.len() < (w as usize) * (h as usize) * 4 {
        return src.to_vec();
    }
    let ws = w as usize;
    let hs = h as usize;
    let n = ws * hs;
    // Sample 4 corners & border midpoints to estimate dominant backdrop color.
    let samples = [
        (0, 0),
        (ws - 1, 0),
        (0, hs - 1),
        (ws - 1, hs - 1),
        (ws / 2, 0),
        (ws / 2, hs - 1),
        (0, hs / 2),
        (ws - 1, hs / 2),
    ];
    let mut seeds = Vec::with_capacity(samples.len());
    for (sx, sy) in samples {
        let i = (sy * ws + sx) * 4;
        if src[i + 3] > 20 {
            seeds.push((sx, sy, src[i] as i32, src[i + 1] as i32, src[i + 2] as i32));
        }
    }
    if seeds.is_empty() {
        return src.to_vec();
    }
    // Median backdrop RGB from border samples.
    let mut bs: Vec<i32> = seeds.iter().map(|s| s.2).collect();
    let mut gs: Vec<i32> = seeds.iter().map(|s| s.3).collect();
    let mut rs: Vec<i32> = seeds.iter().map(|s| s.4).collect();
    bs.sort_unstable();
    gs.sort_unstable();
    rs.sort_unstable();
    let (bg_b, bg_g, bg_r) = (bs[bs.len() / 2], gs[gs.len() / 2], rs[rs.len() / 2]);
    let tol = (tolerance as i32) * 3;
    let mut bg = vec![false; n];
    let mut q = std::collections::VecDeque::new();
    let try_seed = |x: usize, y: usize, bg: &mut [bool], q: &mut std::collections::VecDeque<(usize, usize)>| {
        let idx = y * ws + x;
        if bg[idx] {
            return;
        }
        let i = idx * 4;
        let d = (src[i] as i32 - bg_b).abs() + (src[i + 1] as i32 - bg_g).abs() + (src[i + 2] as i32 - bg_r).abs();
        if src[i + 3] < 24 || d <= tol + 24 {
            bg[idx] = true;
            q.push_back((x, y));
        }
    };
    for x in 0..ws {
        try_seed(x, 0, &mut bg, &mut q);
        try_seed(x, hs - 1, &mut bg, &mut q);
    }
    for y in 1..hs - 1 {
        try_seed(0, y, &mut bg, &mut q);
        try_seed(ws - 1, y, &mut bg, &mut q);
    }
    flood_clear_bg(src, ws, hs, bg_b, bg_g, bg_r, tol, &mut bg, &mut q)
}

/// Instant Alpha: flood-fill erase contiguous region matching the clicked pixel color `(nx, ny)` within `tolerance`.
pub fn instant_alpha_pbgra(src: &[u8], w: u32, h: u32, nx: f32, ny: f32, tolerance: u8) -> Vec<u8> {
    if w < 2 || h < 2 || src.len() < (w as usize) * (h as usize) * 4 {
        return src.to_vec();
    }
    let ws = w as usize;
    let hs = h as usize;
    let sx = ((nx.clamp(0.0, 1.0) * (ws - 1) as f32).round() as usize).min(ws - 1);
    let sy = ((ny.clamp(0.0, 1.0) * (hs - 1) as f32).round() as usize).min(hs - 1);
    let si = (sy * ws + sx) * 4;
    let (bg_b, bg_g, bg_r) = (src[si] as i32, src[si + 1] as i32, src[si + 2] as i32);
    let tol = (tolerance as i32) * 3;
    let mut bg = vec![false; ws * hs];
    let mut q = std::collections::VecDeque::new();
    bg[sy * ws + sx] = true;
    q.push_back((sx, sy));
    flood_clear_bg(src, ws, hs, bg_b, bg_g, bg_r, tol, &mut bg, &mut q)
}

#[allow(clippy::too_many_arguments)]
fn flood_clear_bg(
    src: &[u8],
    ws: usize,
    hs: usize,
    bg_b: i32,
    bg_g: i32,
    bg_r: i32,
    tol: i32,
    bg: &mut [bool],
    q: &mut std::collections::VecDeque<(usize, usize)>,
) -> Vec<u8> {
    let step_tol = (tol / 2).max(24);
    while let Some((x, y)) = q.pop_front() {
        let ci = (y * ws + x) * 4;
        let (cb, cg, cr) = (src[ci] as i32, src[ci + 1] as i32, src[ci + 2] as i32);
        let nbrs = [
            (x.wrapping_sub(1), y, x > 0),
            (x + 1, y, x + 1 < ws),
            (x, y.wrapping_sub(1), y > 0),
            (x, y + 1, y + 1 < hs),
        ];
        for (nx, ny, ok) in nbrs {
            if !ok {
                continue;
            }
            let nidx = ny * ws + nx;
            if bg[nidx] {
                continue;
            }
            let ni = nidx * 4;
            let d_seed = (src[ni] as i32 - bg_b).abs() + (src[ni + 1] as i32 - bg_g).abs() + (src[ni + 2] as i32 - bg_r).abs();
            let d_nbr = (src[ni] as i32 - cb).abs() + (src[ni + 1] as i32 - cg).abs() + (src[ni + 2] as i32 - cr).abs();
            if src[ni + 3] < 20 || (d_seed <= tol && d_nbr <= step_tol) {
                bg[nidx] = true;
                q.push_back((nx, ny));
            }
        }
    }
    let mut out = src.to_vec();
    for y in 0..hs {
        for x in 0..ws {
            let idx = y * ws + x;
            let i = idx * 4;
            if bg[idx] {
                out[i..i + 4].fill(0);
            } else {
                // 1px soft edge feather against erased background neighbors.
                let mut bg_n = 0u32;
                if x > 0 && bg[idx - 1] { bg_n += 1; }
                if x + 1 < ws && bg[idx + 1] { bg_n += 1; }
                if y > 0 && bg[idx - ws] { bg_n += 1; }
                if y + 1 < hs && bg[idx + ws] { bg_n += 1; }
                if bg_n > 0 {
                    let keep = 1.0 - (bg_n as f32 * 0.14).min(0.45);
                    for c in 0..4 {
                        out[i + c] = ((out[i + c] as f32) * keep + 0.5) as u8;
                    }
                }
            }
        }
    }
    out
}

/// Bilinear straighten rotation (`-45..=45` deg) with auto-inscribed scale so corners stay filled.
pub fn rotate_straighten_pbgra(src: &[u8], w: u32, h: u32, degrees: i32) -> Vec<u8> {
    let deg = degrees.clamp(-45, 45);
    if deg == 0 || w == 0 || h == 0 || src.len() < (w as usize) * (h as usize) * 4 {
        return src.to_vec();
    }
    let rad = (deg as f32).to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let abs_sin = sin_a.abs();
    let abs_cos = cos_a.abs();
    let wf = w as f32;
    let hf = h as f32;
    // Inscribed zoom so no empty corner wedges appear while straightening.
    let zoom = (abs_cos + abs_sin * (wf / hf).max(hf / wf)).max(1.0);
    let inv_zoom = 1.0 / zoom;
    let cx = wf * 0.5;
    let cy = hf * 0.5;
    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    let max_x = (w - 1) as i32;
    let max_y = (h - 1) as i32;

    for y in 0..h {
        let dy = (y as f32 + 0.5 - cy) * inv_zoom;
        for x in 0..w {
            let dx = (x as f32 + 0.5 - cx) * inv_zoom;
            let sx = dx * cos_a + dy * sin_a + cx - 0.5;
            let sy = -dx * sin_a + dy * cos_a + cy - 0.5;
            let x0 = (sx.floor() as i32).clamp(0, max_x);
            let y0 = (sy.floor() as i32).clamp(0, max_y);
            let x1 = (x0 + 1).clamp(0, max_x);
            let y1 = (y0 + 1).clamp(0, max_y);
            let fx = (sx - sx.floor()).clamp(0.0, 1.0);
            let fy = (sy - sy.floor()).clamp(0.0, 1.0);
            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;
            let i00 = ((y0 as u32 * w + x0 as u32) * 4) as usize;
            let i10 = ((y0 as u32 * w + x1 as u32) * 4) as usize;
            let i01 = ((y1 as u32 * w + x0 as u32) * 4) as usize;
            let i11 = ((y1 as u32 * w + x1 as u32) * 4) as usize;
            let di = ((y * w + x) * 4) as usize;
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

/// Decode full-resolution image (both WIC and native PSD/TGA/HDR/ICNS), apply transforms, crop, and pixel edits.
pub fn render_edited_full(path: &str, orient: u32, params: &EditParams) -> Result<(Vec<u8>, u32, u32), String> {
    let ext = super::img::ext_of(path);
    let (mut buf, cw, ch) = if super::formats::is_native_ext(&ext) {
        // SAFETY: local WIC factory for native ICNS PNG chunks.
        let f: IWICImagingFactory = unsafe {
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(|e| e.message())?
        };
        let nat = super::formats::decode_native(&f, path)?;
        let (turns, flip) = geom::orient_turns(orient, params.rot);
        let (mut px, mut w, mut h) = super::actions::transform_bgra(&nat.px, nat.w, nat.h, turns, flip);
        if params.flip_h {
            (px, w, h) = super::actions::transform_bgra(&px, w, h, 0, true);
        }
        if params.flip_v {
            (px, w, h) = super::actions::transform_bgra(&px, w, h, 2, true);
        }
        let cl = ((params.crop_norm[0].clamp(0.0, 0.99) * w as f32).round() as u32).min(w.saturating_sub(1));
        let ct = ((params.crop_norm[1].clamp(0.0, 0.99) * h as f32).round() as u32).min(h.saturating_sub(1));
        let cr = ((params.crop_norm[2].clamp(0.01, 1.0) * w as f32).round() as u32).clamp(cl + 1, w);
        let cb = ((params.crop_norm[3].clamp(0.01, 1.0) * h as f32).round() as u32).clamp(ct + 1, h);
        super::actions::crop_bgra(&px, w, h, cl, ct, cr - cl, cb - ct)
            .ok_or_else(|| "Invalid crop region".to_string())?
    } else {
        // SAFETY: WIC decoding and transform objects scoped to this call on the COM-initialized thread.
        unsafe {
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

            let cl = ((params.crop_norm[0].clamp(0.0, 0.99) * w as f32).round() as i32).clamp(0, w as i32 - 1);
            let ct = ((params.crop_norm[1].clamp(0.0, 0.99) * h as f32).round() as i32).clamp(0, h as i32 - 1);
            let cr = ((params.crop_norm[2].clamp(0.01, 1.0) * w as f32).round() as i32).clamp(cl + 1, w as i32);
            let cb = ((params.crop_norm[3].clamp(0.01, 1.0) * h as f32).round() as i32).clamp(ct + 1, h as i32);
            let cw = (cr - cl) as u32;
            let ch = (cb - ct) as u32;

            let clip_rect = WICRect { X: cl, Y: ct, Width: cw as i32, Height: ch as i32 };
            let mut buf = vec![0u8; (cw as usize) * (ch as usize) * 4];
            cur.CopyPixels(&clip_rect, cw * 4, &mut buf).map_err(|e| e.message())?;
            (buf, cw, ch)
        }
    };
    buf = apply_edits_pbgra(&buf, cw, ch, params);
    if params.crop_shape == CropShape::Ellipse {
        apply_ellipse_mask_pbgra(&mut buf, cw, ch);
    }
    Ok((buf, cw, ch))
}

/// Apply rotation, flip H/V, crop, and pixel edits to the full-resolution source file and save cleanly.
pub fn save_edited_file(path: &str, orient: u32, params: &EditParams, save_copy: bool) -> Result<String, String> {
    let src_path = Path::new(path);
    let need_png = params.needs_alpha_png();
    let target = if save_copy || need_png {
        save::free_name(src_path, if need_png { "cutout" } else { "edited" })
    } else {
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

    let (px, out_w, out_h) = render_edited_full(path, orient, params)?;

    let target_str = target.to_string_lossy().into_owned();
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    let container: GUID = match ext.as_str() {
        "jpg" | "jpeg" if !need_png => GUID_ContainerFormatJpeg,
        "bmp" if !need_png => GUID_ContainerFormatBmp,
        _ => GUID_ContainerFormatPng,
    };
    if container == GUID_ContainerFormatPng {
        save::write_png(&target_str, &px, out_w, out_h)?;
    } else {
        save::write_with_container(&target_str, &px, out_w, out_h, container)?;
    }
    Ok(target_str)
}
