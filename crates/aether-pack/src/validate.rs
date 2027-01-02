//! Strict security validator and exporter for `.aetherpack` archives.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use aether_core::hash::{hash_file, HashAlg};
use aether_zip::{create, extract, list_entries, Progress};

use crate::manifest::PackManifest;

/// Security & resource ceilings enforced on every `.aetherpack`.
#[derive(Clone, Copy, Debug)]
pub struct ValidationLimits {
    /// Maximum total uncompressed size in bytes (default: 15 MiB).
    pub max_uncompressed_bytes: u64,
    /// Maximum number of entries in the archive (default: 256).
    pub max_entries: usize,
    /// Maximum compression ratio for entries >= 64 KiB (anti zip-bomb, default: 100).
    pub max_compression_ratio: u64,
    /// Maximum image width or height in pixels (default: 4096).
    pub max_image_dim: u32,
}

impl Default for ValidationLimits {
    fn default() -> Self {
        Self {
            max_uncompressed_bytes: 15 * 1024 * 1024,
            max_entries: 256,
            max_compression_ratio: 100,
            max_image_dim: 4096,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum PackError {
    Io(String),
    Zip(String),
    ChecksumMismatch { expected: String, actual: String },
    UnsafePath(String),
    ForbiddenExecutable(String),
    TooManyEntries { count: usize, limit: usize },
    SizeLimitExceeded { bytes: u64, limit: u64 },
    ZipBombSuspected { entry: String, ratio: u64 },
    MissingManifest,
    InvalidManifest(String),
    ImageTooLarge { entry: String, width: u32, height: u32, limit: u32 },
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(s) => write!(f, "I/O error: {s}"),
            Self::Zip(s) => write!(f, "ZIP error: {s}"),
            Self::ChecksumMismatch { expected, actual } => {
                write!(f, "SHA-256 mismatch (expected {expected}, got {actual})")
            }
            Self::UnsafePath(p) => write!(f, "unsafe archive path rejected: {p}"),
            Self::ForbiddenExecutable(p) => {
                write!(f, "executable/script file rejected in declarative pack: {p}")
            }
            Self::TooManyEntries { count, limit } => {
                write!(f, "too many entries ({count} > {limit})")
            }
            Self::SizeLimitExceeded { bytes, limit } => {
                write!(f, "uncompressed size {bytes} exceeds limit {limit} bytes")
            }
            Self::ZipBombSuspected { entry, ratio } => {
                write!(f, "compression ratio {ratio}:1 on '{entry}' exceeds safety cap")
            }
            Self::MissingManifest => f.write_str("pack is missing manifest.toml"),
            Self::InvalidManifest(e) => write!(f, "invalid manifest.toml: {e}"),
            Self::ImageTooLarge { entry, width, height, limit } => {
                write!(f, "image '{entry}' ({width}x{height}) exceeds max {limit}px")
            }
        }
    }
}

impl std::error::Error for PackError {}

/// Metadata returned after a pack passes all security & schema checks.
#[derive(Clone, Debug)]
pub struct ValidatedPack {
    pub manifest: PackManifest,
    pub sha256: String,
    pub total_uncompressed_bytes: u64,
    pub entry_count: usize,
}

/// Result of exporting a directory as a validated `.aetherpack`.
#[derive(Clone, Debug)]
pub struct ExportedPack {
    pub path: PathBuf,
    pub validated: ValidatedPack,
}

const FORBIDDEN_EXTS: &[&str] = &[
    "exe", "dll", "bat", "cmd", "ps1", "ps2", "psm1", "psd1", "vbs", "vbe", "js", "jse", "mjs",
    "cjs", "msi", "msp", "mst", "scr", "lnk", "com", "pif", "hta", "reg", "inf", "sys", "ocx",
    "cpl", "wsf", "wsh", "jar", "appx", "msix",
];

const RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Returns `true` if the path ends with a forbidden executable or script extension.
pub fn is_forbidden_extension(path: &str) -> bool {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path).trim_end_matches(|c: char| c == '.' || c.is_ascii_whitespace());
    let Some((_, ext)) = file.rsplit_once('.') else {
        return false;
    };
    let low = ext.to_ascii_lowercase();
    FORBIDDEN_EXTS.contains(&low.as_str())
}

/// Rejects `..`, absolute paths, drive letters, NUL bytes, trailing dots/spaces, and Windows reserved device names.
pub fn validate_entry_path(name: &str) -> Result<(), PackError> {
    if name.is_empty() || name.contains('\0') {
        return Err(PackError::UnsafePath(name.into()));
    }
    if name.starts_with('/') || name.starts_with('\\') || name.contains(':') {
        return Err(PackError::UnsafePath(name.into()));
    }
    for seg in name.split(['/', '\\']) {
        if seg == ".." || seg == "." {
            return Err(PackError::UnsafePath(name.into()));
        }
        if seg.is_empty() {
            continue;
        }
        if seg.ends_with('.') || seg.ends_with(' ') || seg.chars().any(|c| c.is_control()) {
            return Err(PackError::UnsafePath(name.into()));
        }
        let stem = seg.split('.').next().unwrap_or(seg).to_ascii_uppercase();
        if RESERVED_NAMES.contains(&stem.as_str()) {
            return Err(PackError::UnsafePath(name.into()));
        }
    }
    Ok(())
}

/// Probe `(width, height)` from PNG, JPEG, BMP, WebP, or ICO/CUR headers without full decode.
pub fn probe_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    // PNG: 8-byte signature + IHDR chunk (width at 16..20, height at 20..24, big-endian)
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some((w, h));
    }
    // BMP: 'BM' + BITMAPINFOHEADER (width at 18..22, height at 22..26, little-endian signed)
    if bytes.len() >= 26 && &bytes[0..2] == b"BM" {
        let w = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]).unsigned_abs();
        let h = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs();
        return Some((w, h));
    }
    // WebP: RIFF....WEBP
    if bytes.len() >= 30 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        match &bytes[12..16] {
            b"VP8X" => {
                let w = 1 + u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]);
                let h = 1 + u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]);
                return Some((w, h));
            }
            b"VP8L" if bytes.len() >= 25 => {
                let b = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
                return Some(((b & 0x3FFF) + 1, ((b >> 14) & 0x3FFF) + 1));
            }
            b"VP8 " if bytes.len() >= 30 => {
                let w = u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF;
                let h = u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF;
                return Some((u32::from(w), u32::from(h)));
            }
            _ => {}
        }
    }
    // JPEG: scan SOF0..SOF3 / SOF5..SOF7 / SOF9..SOF11 / SOF13..SOF15 markers
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut i = 2usize;
        while i + 4 <= bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            while i < bytes.len() && bytes[i] == 0xFF {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            if (0xD0..=0xD8).contains(&marker) || marker == 0x01 {
                continue;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            if seg_len < 2 || i + seg_len > bytes.len() {
                break;
            }
            let is_sof = matches!(
                marker,
                0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
            );
            if is_sof && seg_len >= 7 {
                let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]);
                let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]);
                return Some((u32::from(w), u32::from(h)));
            }
            i += seg_len;
        }
    }
    None
}

/// Validate a `.aetherpack` archive completely (without persisting extracted files).
pub fn validate_pack(
    zip_path: &Path,
    expected_sha256: Option<&str>,
    limits: ValidationLimits,
) -> Result<ValidatedPack, PackError> {
    let staging = unique_temp_dir("aetherpack-val");
    let res = extract_validated_pack(zip_path, &staging, expected_sha256, limits);
    let _ = fs::remove_dir_all(&staging);
    res
}

/// Validate a `.aetherpack` archive and atomically extract it into `dest_dir` only if all checks pass.
pub fn extract_validated_pack(
    zip_path: &Path,
    dest_dir: &Path,
    expected_sha256: Option<&str>,
    limits: ValidationLimits,
) -> Result<ValidatedPack, PackError> {
    let actual_sha = hash_file(HashAlg::Sha256, zip_path).map_err(PackError::Io)?;
    if let Some(exp) = expected_sha256 {
        let exp_norm = exp.trim().to_ascii_lowercase();
        if actual_sha != exp_norm {
            return Err(PackError::ChecksumMismatch {
                expected: exp_norm,
                actual: actual_sha,
            });
        }
    }

    let entries = list_entries(zip_path).map_err(|e| PackError::Zip(e.to_string()))?;
    if entries.len() > limits.max_entries {
        return Err(PackError::TooManyEntries {
            count: entries.len(),
            limit: limits.max_entries,
        });
    }

    let mut total_uncompressed = 0u64;
    let mut has_manifest = false;
    for entry in &entries {
        validate_entry_path(&entry.name)?;
        if !entry.dir && is_forbidden_extension(&entry.name) {
            return Err(PackError::ForbiddenExecutable(entry.name.clone()));
        }
        total_uncompressed = total_uncompressed.saturating_add(entry.size);
        if total_uncompressed > limits.max_uncompressed_bytes {
            return Err(PackError::SizeLimitExceeded {
                bytes: total_uncompressed,
                limit: limits.max_uncompressed_bytes,
            });
        }
        if entry.size >= 64 * 1024 {
            let comp = entry.compressed.max(1);
            let ratio = entry.size / comp;
            if ratio > limits.max_compression_ratio {
                return Err(PackError::ZipBombSuspected {
                    entry: entry.name.clone(),
                    ratio,
                });
            }
        }
        if entry.name.eq_ignore_ascii_case("manifest.toml") {
            has_manifest = true;
        }
    }
    if !has_manifest {
        return Err(PackError::MissingManifest);
    }

    let staging = match dest_dir.parent() {
        Some(parent) => {
            fs::create_dir_all(parent).map_err(|e| PackError::Io(e.to_string()))?;
            parent.join(format!(
                ".aetherpack-stage-{}-{}",
                std::process::id(),
                TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ))
        }
        None => unique_temp_dir("aetherpack-stage"),
    };
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| PackError::Io(e.to_string()))?;
    let check_res = (|| -> Result<ValidatedPack, PackError> {
        extract(zip_path, &staging, &Progress::default())
            .map_err(|e| PackError::Zip(e.to_string()))?;
        let manifest_raw = fs::read_to_string(staging.join("manifest.toml"))
            .map_err(|_| PackError::MissingManifest)?;
        let manifest = PackManifest::parse(&manifest_raw).map_err(PackError::InvalidManifest)?;

        verify_extracted_images(&staging, &staging, limits.max_image_dim)?;

        if let Some(parent) = dest_dir.parent() {
            let backup = parent.join(format!(
                ".aetherpack-bak-{}-{}",
                std::process::id(),
                TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            let had_existing = dest_dir.exists();
            if had_existing {
                let _ = fs::remove_dir_all(&backup);
                fs::rename(dest_dir, &backup).map_err(|e| PackError::Io(e.to_string()))?;
            }
            if let Err(e) = fs::rename(&staging, dest_dir) {
                if had_existing {
                    let _ = fs::rename(&backup, dest_dir);
                }
                return Err(PackError::Io(e.to_string()));
            }
            if had_existing {
                let _ = fs::remove_dir_all(&backup);
            }
        } else {
            fs::create_dir_all(dest_dir).map_err(|e| PackError::Io(e.to_string()))?;
            copy_tree(&staging, dest_dir).map_err(|e| PackError::Io(e.to_string()))?;
        }

        Ok(ValidatedPack {
            manifest,
            sha256: actual_sha,
            total_uncompressed_bytes: total_uncompressed,
            entry_count: entries.len(),
        })
    })();
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    check_res
}

/// Package a directory containing `manifest.toml` + declarative assets into a validated `.aetherpack`.
pub fn export_pack(
    source_dir: &Path,
    out_pack_path: &Path,
    limits: ValidationLimits,
) -> Result<ExportedPack, PackError> {
    if !source_dir.join("manifest.toml").is_file() {
        return Err(PackError::MissingManifest);
    }
    let mut top_items = Vec::new();
    for entry in fs::read_dir(source_dir).map_err(|e| PackError::Io(e.to_string()))? {
        let entry = entry.map_err(|e| PackError::Io(e.to_string()))?;
        top_items.push(entry.path());
    }
    if let Some(parent) = out_pack_path.parent() {
        fs::create_dir_all(parent).map_err(|e| PackError::Io(e.to_string()))?;
    }
    create(out_pack_path, source_dir, &top_items, 6, 480, &Progress::default())
        .map_err(|e| PackError::Zip(e.to_string()))?;
    let validated = validate_pack(out_pack_path, None, limits)?;
    Ok(ExportedPack {
        path: out_pack_path.to_path_buf(),
        validated,
    })
}

fn verify_extracted_images(root: &Path, dir: &Path, max_dim: u32) -> Result<(), PackError> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            verify_extracted_images(root, &p, max_dim)?;
            continue;
        }
        let ext = p
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp") {
            let head = read_head(&p, 64 * 1024).map_err(|e| PackError::Io(e.to_string()))?;
            if let Some((w, h)) = probe_image_dimensions(&head) {
                if w > max_dim || h > max_dim {
                    let rel = p
                        .strip_prefix(root)
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .to_string();
                    return Err(PackError::ImageTooLarge {
                        entry: rel,
                        width: w,
                        height: h,
                        limit: max_dim,
                    });
                }
            }
        }
    }
    Ok(())
}

fn read_head(path: &Path, max_bytes: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut f = fs::File::open(path)?;
    let mut buf = vec![0u8; max_bytes];
    let n = f.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let to = dst.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn unique_temp_dir(prefix: &str) -> PathBuf {
    let n = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}-{}-{n}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::*;

    fn sample_manifest() -> PackManifest {
        PackManifest {
            pack: PackMeta {
                id: "aether-glass".into(),
                name: "Aether Glass".into(),
                version: "1.2.0".into(),
                category: PackCategory::GlobalTheme,
                license: "Apache-2.0".into(),
                min_aetherrs: "0.8.0".into(),
                description: "Balanced indigo-Mica theme".into(),
                tags: vec!["glass".into(), "dark".into()],
            },
            author: PackAuthor {
                name: "Andro Lay".into(),
                github: "AndroLay".into(),
                verified: true,
            },
            components: PackComponents {
                theme: Some("theme.ini".into()),
                layout: Some("layout.ini".into()),
                palette: vec!["#403055".into(), "#8B5CF6".into()],
                summary: vec!["Dock: Floating Dock".into()],
            },
            previews: PackPreviews {
                desktop: Some("previews/desktop.png".into()),
                explorer: None,
                notch: None,
            },
            community: PackCommunity { discussion_id: Some(42) },
        }
    }

    fn fake_png_header(w: u32, h: u32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        b.extend_from_slice(&13u32.to_be_bytes());
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&h.to_be_bytes());
        b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        b
    }

    #[test]
    fn path_and_executable_guards() {
        assert!(is_forbidden_extension("payload.exe"));
        assert!(is_forbidden_extension("scripts/install.PS1"));
        assert!(is_forbidden_extension("foo.lnk"));
        assert!(!is_forbidden_extension("previews/desktop.png"));
        assert!(!is_forbidden_extension("theme.ini"));

        assert!(validate_entry_path("../escape.txt").is_err());
        assert!(validate_entry_path("/abs/path.ini").is_err());
        assert!(validate_entry_path("C:\\win.ini").is_err());
        assert!(validate_entry_path("CON.txt").is_err());
        assert!(validate_entry_path("previews/desktop.png").is_ok());
    }

    #[test]
    fn export_and_validate_round_trip() {
        let dir = unique_temp_dir("pack-rt");
        let src = dir.join("src");
        fs::create_dir_all(src.join("previews")).unwrap();
        let m = sample_manifest();
        fs::write(src.join("manifest.toml"), m.to_toml()).unwrap();
        fs::write(src.join("theme.ini"), "[theme]\naccent=#8B5CF6\n").unwrap();
        fs::write(src.join("previews/desktop.png"), fake_png_header(1280, 800)).unwrap();

        let pack_file = dir.join("aurora.aetherpack");
        let exp = export_pack(&src, &pack_file, ValidationLimits::default()).unwrap();
        assert_eq!(exp.validated.manifest.pack.id, "aether-glass");

        // Reject checksum mismatch
        let bad = validate_pack(&pack_file, Some("0000"), ValidationLimits::default());
        assert!(matches!(bad, Err(PackError::ChecksumMismatch { .. })));

        // Accept matching checksum
        let ok = validate_pack(
            &pack_file,
            Some(&exp.validated.sha256),
            ValidationLimits::default(),
        )
        .unwrap();
        assert_eq!(ok.manifest, m);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_executable_and_oversized_image() {
        let dir = unique_temp_dir("pack-bad");
        let src_exe = dir.join("src_exe");
        fs::create_dir_all(&src_exe).unwrap();
        fs::write(src_exe.join("manifest.toml"), sample_manifest().to_toml()).unwrap();
        fs::write(src_exe.join("evil.ps1"), b"echo hi").unwrap();
        let res = export_pack(
            &src_exe,
            &dir.join("evil.aetherpack"),
            ValidationLimits::default(),
        );
        assert!(matches!(res, Err(PackError::ForbiddenExecutable(_))));

        let src_big = dir.join("src_big");
        fs::create_dir_all(src_big.join("previews")).unwrap();
        fs::write(src_big.join("manifest.toml"), sample_manifest().to_toml()).unwrap();
        fs::write(src_big.join("previews/desktop.png"), fake_png_header(8192, 4320)).unwrap();
        let res = export_pack(
            &src_big,
            &dir.join("big.aetherpack"),
            ValidationLimits::default(),
        );
        assert!(matches!(res, Err(PackError::ImageTooLarge { .. })));
        let _ = fs::remove_dir_all(&dir);
    }
}
