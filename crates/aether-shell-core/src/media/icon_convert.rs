//! Convert a Linux icon theme directory (SVG and/or PNG, e.g. Freedesktop `index.theme`) into
//! a safe, data-only AetherRS `.aetherpack` archive on the user's PC with creator & license metadata.
//!
//! Uses Windows 10/11 built-in Direct2D 1.3 (`ID2D1DeviceContext5::CreateSvgDocument`) over a WIC
//! bitmap target — zero external SVG crates and works without a hardware GPU.

use aether_core::few::SortFew;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Summary returned after converting a Linux icon theme folder.
#[derive(Clone, Debug)]
pub struct ConvertReport {
    pub name: String,
    pub creator: String,
    pub license: String,
    pub icons_converted: usize,
    pub svg_rendered: usize,
    pub png_copied: usize,
    pub pack_path: PathBuf,
}

/// Parsed fields from a Linux `index.theme` file (`[Icon Theme]`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexMeta {
    pub name: String,
    pub comment: String,
    pub author: String,
}

pub fn parse_index_theme(text: &str) -> IndexMeta {
    let mut meta = IndexMeta::default();
    let mut in_head = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_head = line.eq_ignore_ascii_case("[Icon Theme]");
            continue;
        }
        if !in_head {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let (k, v) = (k.trim(), v.trim());
            if k.eq_ignore_ascii_case("Name") && meta.name.is_empty() {
                meta.name = v.to_string();
            } else if k.eq_ignore_ascii_case("Comment") && meta.comment.is_empty() {
                meta.comment = v.to_string();
            } else if (k.eq_ignore_ascii_case("Author") || k.eq_ignore_ascii_case("Creator")) && meta.author.is_empty() {
                meta.author = v.to_string();
            }
        }
    }
    meta
}

/// Detect license label from `LICENSE` / `COPYING` files inside a theme folder.
pub fn detect_license(dir: &Path) -> String {
    for name in ["LICENSE", "LICENSE.txt", "LICENSE.md", "COPYING", "COPYING.txt"] {
        let p = dir.join(name);
        if let Ok(txt) = std::fs::read_to_string(&p) {
            let head: String = txt.chars().take(1200).collect();
            let low = head.to_ascii_lowercase();
            if low.contains("gnu general public license") && low.contains("version 3") {
                return "GPL-3.0".into();
            }
            if low.contains("gnu general public license") && low.contains("version 2") {
                return "GPL-2.0".into();
            }
            if low.contains("apache license") && low.contains("2.0") {
                return "Apache-2.0".into();
            }
            if low.contains("mit license") || low.contains("permission is hereby granted, free of charge") {
                return "MIT".into();
            }
            if low.contains("creative commons") && low.contains("by-sa") {
                return "CC-BY-SA-4.0".into();
            }
            return format!("See {name}");
        }
    }
    "Unspecified (check original author)".into()
}

/// Rasterize an SVG document to a `px x px` PNG byte buffer via Windows Direct2D `ID2D1DeviceContext5`.
pub fn render_svg_to_png(svg_bytes: &[u8], px: u32) -> Option<Vec<u8>> {
    use windows::core::Interface;
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_SIZE_F,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, ID2D1DeviceContext5, ID2D1Factory1, D2D1_FACTORY_TYPE_SINGLE_THREADED,
        D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
        WICBitmapCacheOnLoad,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::SHCreateMemStream;

    if svg_bytes.is_empty() || svg_bytes.len() > 2 * 1024 * 1024 {
        return None;
    }
    let side = px.clamp(16, 256);
    // SAFETY: COM/WIC/D2D objects live strictly inside this scope and are released via RAII.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let bmp = wic
            .CreateBitmap(side, side, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)
            .ok()?;
        let d2d: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let rt = d2d.CreateWicBitmapRenderTarget(&bmp, &props).ok()?;
        let dc5: ID2D1DeviceContext5 = rt.cast().ok()?;
        let stream = SHCreateMemStream(Some(svg_bytes))?;
        let vp = D2D_SIZE_F { width: side as f32, height: side as f32 };
        let doc = dc5.CreateSvgDocument(&stream, vp).ok()?;
        dc5.BeginDraw();
        dc5.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        dc5.DrawSvgDocument(&doc);
        if dc5.EndDraw(None, None).is_err() {
            return None;
        }
        // Read back premultiplied BGRA pixels and encode to PNG bytes.
        let mut raw = vec![0u8; (side * side * 4) as usize];
        let rc = windows::Win32::Graphics::Imaging::WICRect {
            X: 0,
            Y: 0,
            Width: side as i32,
            Height: side as i32,
        };
        bmp.CopyPixels(&rc, side * 4, &mut raw).ok()?;
        let mut px_u32 = Vec::with_capacity((side * side) as usize);
        for chunk in raw.chunks_exact(4) {
            px_u32.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }
        let img = crate::media::img::BgraImage { px: px_u32, w: side, h: side };
        let tmp = std::env::temp_dir().join(format!("aether-svg-{}-{}.png", std::process::id(), side));
        let ok = crate::media::img::encode_png_file(&tmp, &img).is_ok();
        let bytes = if ok { std::fs::read(&tmp).ok() } else { None };
        let _ = std::fs::remove_file(&tmp);
        bytes.filter(|b| crate::themepack::is_icon(b))
    }
}

fn sanitize_stem(stem: &str) -> Option<String> {
    let clean: String = stem
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    if clean.is_empty() || clean.starts_with('.') || clean.len() > 80 {
        None
    } else {
        Some(clean)
    }
}

/// Convert a Linux icon theme folder into an `.aetherpack` archive (max 450 icons, 128x128 PNG).
pub fn convert_linux_icon_theme(
    src_dir: &Path,
    out_pack: &Path,
    creator_override: Option<&str>,
    license_override: Option<&str>,
) -> Result<ConvertReport, String> {
    if !src_dir.is_dir() {
        return Err("Selected path is not a folder".into());
    }
    let meta = std::fs::read_to_string(src_dir.join("index.theme"))
        .map(|s| parse_index_theme(&s))
        .unwrap_or_default();
    let theme_name = if !meta.name.is_empty() {
        meta.name.clone()
    } else {
        src_dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Converted Icons".into())
    };
    let creator = creator_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| (!meta.author.is_empty()).then(|| meta.author.clone()))
        .unwrap_or_else(|| "Original theme author".into());
    let license = license_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| detect_license(src_dir));

    // Candidate app icon directories in priority order (prefer scalable SVG or large PNGs).
    let search_dirs: Vec<PathBuf> = [
        "scalable/apps",
        "apps/scalable",
        "128x128/apps",
        "apps/128",
        "64x64/apps",
        "apps/64",
        "48x48/apps",
        "apps/48",
        "icons",
        "",
    ]
    .iter()
    .map(|rel| if rel.is_empty() { src_dir.to_path_buf() } else { src_dir.join(rel) })
    .filter(|p| p.is_dir())
    .collect();

    let mut chosen: BTreeMap<String, PathBuf> = BTreeMap::new();
    const MAX_ICONS: usize = 450;
    for dir in search_dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        entries.sort_few();
        for p in entries {
            if chosen.len() >= MAX_ICONS {
                break;
            }
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext != "svg" && ext != "png" {
                continue;
            }
            let Some(stem) = p.file_stem().and_then(|s| s.to_str()).and_then(sanitize_stem) else {
                continue;
            };
            chosen.entry(stem).or_insert(p);
        }
    }
    if chosen.is_empty() {
        return Err("No SVG or PNG app icons found in the selected folder".into());
    }

    let mut zip_files: Vec<(String, Vec<u8>)> = Vec::with_capacity(chosen.len() + 2);
    let look_txt = format!(
        "AetherRS theme 1\r\nname={theme_name}\r\nabout=Converted icon pack ({creator} - {license})\r\n"
    );
    zip_files.push((crate::themepack::LOOK_FILE.to_string(), look_txt.into_bytes()));
    let notes = format!(
        "Theme: {theme_name}\r\nCreator: {creator}\r\nLicense: {license}\r\nConverted locally from Linux icon theme folder by AetherRS.\r\n"
    );
    zip_files.push(("NOTES.txt".to_string(), notes.into_bytes()));

    let (mut svg_rendered, mut png_copied) = (0usize, 0usize);
    for (stem, path) in chosen {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if ext == "png" {
            if crate::themepack::is_icon(&bytes) {
                zip_files.push((format!("icons/{stem}.png"), bytes));
                png_copied += 1;
            }
        } else if ext == "svg" {
            if let Some(png) = render_svg_to_png(&bytes, 128) {
                zip_files.push((format!("icons/{stem}.png"), png));
                svg_rendered += 1;
            }
        }
    }
    let icons_converted = svg_rendered + png_copied;
    if icons_converted == 0 {
        return Err("None of the SVG/PNG icons could be converted".into());
    }

    let archive = crate::themepack::zip_entries(&zip_files).map_err(|e| e.to_string())?;
    if let Some(parent) = out_pack.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(out_pack, &archive).map_err(|e| format!("Could not write pack: {e}"))?;

    Ok(ConvertReport {
        name: theme_name,
        creator,
        license,
        icons_converted,
        svg_rendered,
        png_copied,
        pack_path: out_pack.to_path_buf(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_linux_index_theme_metadata() {
        let sample = "# comment\n[Icon Theme]\nName=Papirus-Dark\nComment=Vector icon theme\nAuthor=Papirus Development Team\n[scalable/apps]\nSize=64\n";
        let m = parse_index_theme(sample);
        assert_eq!(m.name, "Papirus-Dark");
        assert_eq!(m.author, "Papirus Development Team");
    }

    #[test]
    fn sanitize_stem_rejects_traversal_and_empty() {
        assert_eq!(sanitize_stem("Firefox"), Some("firefox".into()));
        assert_eq!(sanitize_stem("org.kde.dolphin"), Some("org.kde.dolphin".into()));
        assert_eq!(sanitize_stem("..hidden"), None);
    }
}
