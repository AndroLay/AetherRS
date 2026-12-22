//! Dolphin-style file rating and tags (2026-11-26), using the Windows properties `System.Rating` and
//! `System.Keywords` (same as Explorer's details pane), so they are stored inside the file and readable by other apps.
//! Only file types with a writable property handler (JPEG, DOCX, MP3, MP4, ...) can be rated/tagged;
//! the rest are reported as "not supported". Folders are skipped.
//!
//! - Alt+0..5: rating 0 (clear) to 5 stars.
//! - Ctrl+Shift+K: tags via the address box (separated by `;`), Enter applies, Esc cancels.

use std::path::{Path, PathBuf};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::{
    InitPropVariantFromStringVector, PropVariantClear, PropVariantToStringAlloc, PropVariantToUInt32WithDefault, PROPVARIANT,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, PSGetPropertyKeyFromName, SHGetPropertyStoreFromParsingName, GPS_READWRITE, GPS_DEFAULT};

use crate::files::app::fm_status;
use crate::files::state::FmWin;

pub(crate) fn key(name: &str) -> Option<PROPERTYKEY> {
    let mut k = PROPERTYKEY::default();
    // SAFETY: local NUL-terminated property name.
    unsafe { PSGetPropertyKeyFromName(&HSTRING::from(name), &mut k) }.ok().map(|_| k)
}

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
fn stars_of(v: u32) -> u32 {
    match v {
        0 => 0,
        1..=12 => 1,
        13..=37 => 2,
        38..=62 => 3,
        63..=87 => 4,
        _ => 5,
    }
}

fn rating_value(stars: u32) -> u32 {
    [0, 1, 25, 50, 75, 99][stars.min(5) as usize]
}

/// Write one property to each file; returns (succeeded, unsupported).
fn write_all(paths: &[PathBuf], k: &PROPERTYKEY, pv: &PROPVARIANT) -> (usize, usize) {
    let (mut ok, mut bad) = (0, 0);
    for p in paths.iter().filter(|p| !p.is_dir()) {
        // SAFETY: store owned by this loop; pv lives for the duration of the call.
        let done = store(p, true).is_some_and(|s| unsafe { s.SetValue(k, pv).is_ok() && s.Commit().is_ok() });
        if done {
            ok += 1;
        } else {
            bad += 1;
        }
    }
    (ok, bad)
}

fn report(w: &mut FmWin, what: &str, ok: usize, bad: usize) {
    let msg = match (ok, bad) {
        (0, 0) => "Select files (not folders) first".to_string(),
        (0, b) => format!("This file type does not support {what} ({b} file(s))"),
        (o, 0) => format!("{what} applied to {o} file(s)"),
        (o, b) => format!("{what} applied to {o} file(s) · {b} not supported"),
    };
    fm_status(w, &msg, ok == 0);
    crate::files::ops::meta_invalidate(w);
}

/// Alt+0..5.
pub(crate) fn set_rating(w: &mut FmWin, stars: u32) {
    let paths = crate::files::ops::selected(w);
    let Some(k) = key("System.Rating") else { return };
    let mut pv = PROPVARIANT::default();
    if stars > 0 {
        // SAFETY: fills the PROPVARIANT union as VT_UI4.
        unsafe {
            let inner = &mut *pv.Anonymous.Anonymous;
            inner.vt = windows::Win32::System::Variant::VT_UI4;
            inner.Anonymous.ulVal = rating_value(stars);
        }
    }
    let (ok, bad) = write_all(&paths, &k, &pv);
    let what = if stars == 0 { "Clear rating".to_string() } else { format!("Rating {}", "★".repeat(stars as usize)) };
    report(w, &what, ok, bad);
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

/// Ctrl+Shift+K: open the tag input in the address box, prefilled with the first file's tags.
pub(crate) fn tags_begin(w: &mut FmWin) {
    let paths: Vec<PathBuf> = crate::files::ops::selected(w).into_iter().filter(|p| !p.is_dir()).collect();
    if paths.is_empty() {
        fm_status(w, "Select files (not folders) to tag", true);
        return;
    }
    let current = read_meta(&paths[0]).1;
    let n = paths.len();
    crate::files::ops::prompt_begin(w, crate::files::ops::Prompt::Tags(paths), &current);
    fm_status(w, &format!("Tags for {n} file(s) · separate with ; · empty = clear · Enter to apply · Esc to cancel"), false);
}

/// Enter in the tag input.
pub(crate) fn tags_apply(w: &mut FmWin, paths: Vec<PathBuf>, text: &str) {
    let Some(k) = key("System.Keywords") else { return };
    let tags: Vec<HSTRING> =
        text.split([';', ',']).map(str::trim).filter(|s| !s.is_empty()).map(HSTRING::from).collect();
    let ptrs: Vec<PCWSTR> = tags.iter().map(|h| PCWSTR(h.as_ptr())).collect();
    // SAFETY: ptrs point to HSTRINGs that live until PropVariantClear.
    let mut pv = if ptrs.is_empty() {
        PROPVARIANT::default()
    } else {
        match unsafe { InitPropVariantFromStringVector(Some(&ptrs)) } {
            Ok(v) => v,
            Err(_) => return,
        }
    };
    let (ok, bad) = write_all(&paths, &k, &pv);
    // SAFETY: pv is created here.
    unsafe {
        let _ = PropVariantClear(&mut pv);
    }
    let what = if tags.is_empty() { "Clear tags".to_string() } else { format!("Tags \"{}\"", text.trim()) };
    report(w, &what, ok, bad);
}

/// Rating/tag text for the status bar (one selected file).
pub(crate) fn meta_label(p: &Path) -> Option<String> {
    if p.is_dir() {
        return None;
    }
    let (stars, tags) = read_meta(p);
    let mut parts = Vec::new();
    if stars > 0 {
        parts.push(format!("{}{}", "★".repeat(stars as usize), "☆".repeat(5 - stars as usize)));
    }
    if !tags.is_empty() {
        parts.push(format!("tag: {tags}"));
    }
    (!parts.is_empty()).then(|| parts.join("  ·  "))
}
