//! Dolphin-style file rating and tags, using the Windows properties `System.Rating` and
//! `System.Keywords` (same as Explorer's details pane), so they are stored inside the file and readable by other apps.
//! Only file types with a writable property handler (JPEG, DOCX, MP3, MP4, ...) can be rated/tagged;
//! the rest are reported as "not supported". Folders are skipped.
//!
//! - Alt+0..5: rating 0 (clear) to 5 stars.
//! - Ctrl+Shift+K: tags via the address box (separated by `;`), Enter applies, Esc cancels.

pub(crate) use aether_shell_core::media::media_meta::key;
use std::path::Path;

use windows::core::HSTRING;
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreFromParsingName, GPS_READWRITE, GPS_DEFAULT};

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::{PropVariantToStringAlloc, PropVariantToUInt32WithDefault};

pub(crate) fn store(p: &Path, write: bool) -> Option<IPropertyStore> {
    // SAFETY: absolute path; no bind context.
    unsafe {
        SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(
            &HSTRING::from(p.as_os_str()),
            None,
            if write { GPS_READWRITE } else { GPS_DEFAULT },
        )
    }
    .ok()
}

/// Stars (1–5) from a System.Rating value (1, 25, 50, 75, 99), like Explorer.
pub(crate) fn stars_of(v: u32) -> u32 {
    match v {
        0 => 0,
        1..=12 => 1,
        13..=37 => 2,
        38..=62 => 3,
        63..=87 => 4,
        _ => 5,
    }
}

/// Read (star rating, tag text "a; b") of one file.
pub(crate) fn read_meta(p: &Path) -> (u32, String) {
    let Some(s) = store(p, false) else { return (0, String::new()) };
    let mut stars = 0;
    let mut tags = String::new();
    // SAFETY: the PROPVARIANT is cleared after reading; the string is freed with CoTaskMemFree.
    unsafe {
        if let Some(k) = key("System.Rating") {
            if let Ok(mut v) = s.GetValue(&k) {
                stars = stars_of(PropVariantToUInt32WithDefault(&v, 0));
                let _ = PropVariantClear(&mut v);
            }
        }
        if let Some(k) = key("System.Keywords") {
            if let Ok(mut v) = s.GetValue(&k) {
                if let Ok(p) = PropVariantToStringAlloc(&v) {
                    tags = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const _));
                }
                let _ = PropVariantClear(&mut v);
            }
        }
    }
    (stars, tags)
}
