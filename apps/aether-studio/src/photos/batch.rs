//! Batch image conversion, resizing, and rotation for Photos (`_export` subfolder).

use std::path::{Path, PathBuf};

use super::edit::{render_edited_full, EditParams};
use super::save::{export_pbgra, ExportFormat};

/// Batch convert, optionally resize (clamping longest side to `max_side`), and optionally rotate `paths`
/// into a sibling `_export` subfolder. Returns `(converted_count, output_dir)`.
pub fn batch_export(
    paths: &[String],
    fmt: ExportFormat,
    max_side: Option<u32>,
    rotate_cw: u32,
    quality: u8,
) -> Result<(usize, PathBuf), String> {
    if paths.is_empty() {
        return Err("No pictures selected for batch export".into());
    }
    let first = Path::new(&paths[0]);
    let base_dir = first
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir);
    let out_dir = base_dir.join("_export");
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("Could not create export folder: {e}"))?;

    let mut ok_count = 0usize;
    let params = EditParams { rot: rotate_cw % 4, ..EditParams::default() };
    for path in paths {
        let Ok((px, w, h)) = render_edited_full(path, 1, &params) else {
            continue;
        };
        let (tw, th) = if let Some(limit) = max_side {
            let longest = w.max(h);
            if longest > limit && limit >= 64 {
                let k = limit as f32 / longest as f32;
                (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1))
            } else {
                (w, h)
            }
        } else {
            (w, h)
        };
        let stem = Path::new(path)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "image".into());
        let mut target = out_dir.join(format!("{stem}.{}", fmt.ext()));
        let mut n = 2u32;
        while target.exists() {
            target = out_dir.join(format!("{stem} ({n}).{}", fmt.ext()));
            n += 1;
        }
        let target_s = target.to_string_lossy().into_owned();
        if export_pbgra(&target_s, &px, w, h, tw, th, fmt, quality).is_ok() {
            ok_count += 1;
        }
    }
    if ok_count == 0 {
        return Err("None of the selected images could be exported".into());
    }
    Ok((ok_count, out_dir))
}
