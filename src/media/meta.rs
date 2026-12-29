//! Media files: supported types, folder scanning, tags (title, artist, album, duration), and album art.

use std::collections::HashMap;
use std::path::Path;

use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToUInt64};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::PropertiesSystem::{
    IPropertyStore, PSFormatForDisplayAlloc, PSGetPropertyKeyFromName, SHGetPropertyStoreFromParsingName, GPS_BESTEFFORT, PDFF_DEFAULT,
};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, StrCmpLogicalW, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Album art decoded on a worker; `LPARAM` = `Box<Art>`.
pub const WM_ART: u32 = WM_APP + 3;

pub const AUDIO: &[&str] = &[
    "mp3", "m4a", "aac", "adts", "wma", "wav", "flac", "alac", "ogg", "oga", "opus", "ac3", "ec3", "amr", "3ga", "aif", "aiff",
    "aifc", "mka", "m4b",
];
pub const VIDEO: &[&str] = &[
    "mp4", "m4v", "mp4v", "mov", "wmv", "asf", "avi", "mkv", "mk3d", "webm", "3gp", "3gpp", "3g2", "3gp2", "ts", "m2ts", "mts",
    "tts", "m2t", "mpg", "mpeg", "mpe", "m2v", "wtv", "dvr-ms", "ogv",
];

pub fn ext_of(path: &str) -> String {
    Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Returns `true` if a directory name is a dev/VCS/cache/hidden/GUID folder that must never be
/// scanned by the Media Library indexer (prevents `node_modules` / `.ts` TypeScript pollution).
pub fn is_excluded_media_dir(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    if low.is_empty() || low.starts_with('.') || low.starts_with('$') {
        return true;
    }
    if low.starts_with('{') && low.ends_with('}') && low.len() >= 16 {
        return true;
    }
    matches!(
        low.as_str(),
        "node_modules"
            | "target"
            | "dist"
            | "build"
            | "out"
            | "vendor"
            | "__pycache__"
            | "venv"
            | "appdata"
            | "windows"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "system volume information"
    )
}

/// Strictly distinguish real MPEG-TS transport streams from TypeScript `.ts` source files
/// by verifying the `0x47` sync byte at packet offsets `0`, `188`, and `376`.
pub fn is_valid_mpeg_ts(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 564];
    let Ok(n) = f.read(&mut buf) else {
        return false;
    };
    n >= 377 && buf[0] == 0x47 && buf[188] == 0x47 && buf[376] == 0x47
}

pub fn is_media(path: &str) -> bool {
    let e = ext_of(path);
    if e == "ts" {
        return is_valid_mpeg_ts(Path::new(path));
    }
    AUDIO.contains(&e.as_str()) || VIDEO.contains(&e.as_str())
}

pub fn is_video_type(path: &str) -> bool {
    let e = ext_of(path);
    if e == "ts" {
        return is_valid_mpeg_ts(Path::new(path));
    }
    VIDEO.contains(&e.as_str())
}

pub fn name_of(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// File name without extension: the title shown when a file has no tags.
pub fn stem_of(path: &str) -> String {
    Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| name_of(path).to_string())
}

/// Explorer's natural order ("Track 2" before "Track 10").
pub fn logical_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (wa, wb) = (HSTRING::from(a), HSTRING::from(b));
    // SAFETY: both strings are NUL-terminated and live for the call.
    let r = unsafe { StrCmpLogicalW(PCWSTR(wa.as_ptr()), PCWSTR(wb.as_ptr())) };
    r.cmp(&0)
}

fn hidden(path: &str) -> bool {
    // SAFETY: NUL-terminated local path.
    let a = unsafe { GetFileAttributesW(&HSTRING::from(path)) };
    a != INVALID_FILE_ATTRIBUTES && (a & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0)) != 0
}

/// Media files in `dir` and its subfolders (folders first by name, then files by name), at most `MAX` files.
pub fn folder_media(dir: &str) -> Vec<String> {
    const MAX: usize = 5000;
    fn walk(dir: &Path, depth: u32, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let (mut files, mut dirs) = (Vec::new(), Vec::new());
        for e in rd.flatten() {
            let fname = e.file_name().to_string_lossy().into_owned();
            let s = e.path().to_string_lossy().into_owned();
            if hidden(&s) {
                continue;
            }
            match e.file_type() {
                Ok(t) if t.is_dir() => {
                    if !is_excluded_media_dir(&fname) {
                        dirs.push(s);
                    }
                }
                Ok(t) if t.is_file() && is_media(&s) => files.push(s),
                _ => {}
            }
        }
        files.sort_by(|a, b| logical_cmp(name_of(a), name_of(b)));
        dirs.sort_by(|a, b| logical_cmp(name_of(a), name_of(b)));
        for f in files {
            if out.len() >= MAX {
                return;
            }
            out.push(f);
        }
        if depth < 4 {
            for d in dirs {
                walk(Path::new(&d), depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(Path::new(dir), 0, &mut out);
    out
}

/// Expand command-line or dropped paths: folders become their media files, playlists are not read.
pub fn expand(paths: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for p in paths {
        let path = Path::new(p);
        if path.is_dir() {
            out.extend(folder_media(p));
        } else if path.is_file() || p.contains("://") {
            out.push(p.clone());
        }
    }
    out
}

#[derive(Clone, Default)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Seconds; 0 when unknown.
    pub duration: f64,
}

impl Tags {
    pub fn line2(&self) -> String {
        match (self.artist.is_empty(), self.album.is_empty()) {
            (false, false) => format!("{} - {}", self.artist, self.album),
            (false, true) => self.artist.clone(),
            (true, false) => self.album.clone(),
            (true, true) => String::new(),
        }
    }
}

fn pwstr_take(p: PWSTR) -> String {
    // SAFETY: a CoTaskMem string returned by the property system; freed here.
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn key(name: &str) -> Option<PROPERTYKEY> {
    let mut k = PROPERTYKEY::default();
    // SAFETY: local NUL-terminated property name.
    unsafe { PSGetPropertyKeyFromName(&HSTRING::from(name), &mut k) }.ok().map(|_| k)
}

fn shown(st: &IPropertyStore, name: &str) -> String {
    let Some(k) = key(name) else { return String::new() };
    // SAFETY: the value is cleared after formatting; the text is freed by `pwstr_take`.
    unsafe {
        let Ok(mut v) = st.GetValue(&k) else { return String::new() };
        let s = PSFormatForDisplayAlloc(&k, &v, PDFF_DEFAULT).ok().map(pwstr_take).unwrap_or_default();
        let _ = PropVariantClear(&mut v);
        s.trim_matches(|c: char| c.is_whitespace() || ('\u{200e}'..='\u{200f}').contains(&c) || c == '\u{202a}' || c == '\u{202c}').to_string()
    }
}

/// Tags read from the Windows property system (the same values File Explorer shows).
pub fn read_tags(path: &str) -> Tags {
    let mut t = Tags { title: stem_of(path), ..Default::default() };
    if path.contains("://") {
        return t;
    }
    // SAFETY: read-only property store for a local path.
    let Ok(st) = (unsafe { SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(&HSTRING::from(path), None, GPS_BESTEFFORT) }) else {
        return t;
    };
    let title = shown(&st, "System.Title");
    if !title.is_empty() {
        t.title = title;
    }
    t.artist = shown(&st, "System.Music.Artist");
    if t.artist.is_empty() {
        t.artist = shown(&st, "System.Music.AlbumArtist");
    }
    t.album = shown(&st, "System.Music.AlbumTitle");
    if let Some(k) = key("System.Media.Duration") {
        // SAFETY: the value is cleared after reading.
        unsafe {
            if let Ok(mut v) = st.GetValue(&k) {
                if let Ok(d) = PropVariantToUInt64(&v) {
                    t.duration = d as f64 / 10_000_000.0;
                }
                let _ = PropVariantClear(&mut v);
            }
        }
    }
    t
}

/// Tag cache keyed by path (queue rows read tags only when they become visible).
#[derive(Default)]
pub struct TagCache(HashMap<String, Tags>);

impl TagCache {
    pub fn get(&mut self, path: &str) -> &Tags {
        if !self.0.contains_key(path) {
            let t = read_tags(path);
            self.0.insert(path.to_string(), t);
        }
        &self.0[path]
    }

    pub fn set_duration(&mut self, path: &str, d: f64) {
        if let Some(t) = self.0.get_mut(path) {
            if d > 0.0 {
                t.duration = d;
            }
        }
    }
}

/// "3:07" or "1:02:03".
pub fn clock(t: f64) -> String {
    let s = if t.is_finite() && t > 0.0 { t as u64 } else { 0 };
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub struct Art {
    pub path: String,
    pub w: u32,
    pub h: u32,
    /// Premultiplied BGRA, top-down.
    pub px: Vec<u8>,
}

fn hbitmap_pixels(hb: windows::Win32::Graphics::Gdi::HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    let mut bm = BITMAP::default();
    // SAFETY: local structs; the bitmap belongs to the caller.
    unsafe {
        if GetObjectW(HGDIOBJ(hb.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut BITMAP as *mut _)) == 0 || bm.bmWidth <= 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, hb, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if lines == 0 {
            return None;
        }
        let any_alpha = px.chunks_exact(4).any(|p| p[3] != 0);
        let straight = any_alpha && px.chunks_exact(4).any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]);
        for p in px.chunks_exact_mut(4) {
            if !any_alpha {
                p[3] = 255;
            } else if straight {
                let a = p[3] as u32;
                p[0] = (p[0] as u32 * a / 255) as u8;
                p[1] = (p[1] as u32 * a / 255) as u8;
                p[2] = (p[2] as u32 * a / 255) as u8;
            }
        }
        Some((w as u32, h as u32, px))
    }
}

/// Embedded album art (or a video frame) through the shell thumbnail cache; None when the file has none.
pub fn art(path: &str, size: i32) -> Option<Art> {
    // SAFETY: shell item for a local path; the HBITMAP is deleted after copying.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let hb = item.GetImage(SIZE { cx: size, cy: size }, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        if hb.0.is_null() {
            return None;
        }
        let out = hbitmap_pixels(hb);
        let _ = DeleteObject(HGDIOBJ(hb.0));
        let (w, h, px) = out?;
        Some(Art { path: path.to_string(), w, h, px })
    }
}

/// Read album art on a worker thread and post it to `hwnd` as `WM_ART` (`LPARAM` 0 when there is none).
pub fn request_art(hwnd: HWND, path: String, size: i32) {
    let h = hwnd.0 as isize;
    std::thread::spawn(move || {
        // SAFETY: COM for this worker only; the boxed result is owned by the receiver.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let a = if path.contains("://") { None } else { art(&path, size) };
            let a = a.unwrap_or(Art { path, w: 0, h: 0, px: Vec::new() });
            let p = Box::into_raw(Box::new(a));
            if PostMessageW(Some(HWND(h as *mut _)), WM_ART, WPARAM(0), LPARAM(p as isize)).is_err() {
                drop(Box::from_raw(p));
            }
            CoUninitialize();
        }
    });
}

