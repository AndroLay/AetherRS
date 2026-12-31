//! Media Player v2 helpers: `.m3u/.m3u8` playlists, `.srt/.vtt` subtitles, and local library scan.

use aether_core::few::SortFew;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, OnceLock};

use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

use super::meta::{is_media, AUDIO, VIDEO};

pub const WM_MEDIA_THUMB: u32 = WM_APP + 19;

/// Pictures on their way to the window that asked.
pub static MEDIA_THUMBS: aether_core::sync::Mailbox<MediaThumb> = aether_core::sync::Mailbox::new();

pub struct MediaThumb {
    pub path: String,
    pub px: Vec<u8>,
    pub w: u32,
    pub h: u32,
}

struct ThumbReq {
    hwnd: isize,
    path: String,
}

struct ThumbQueue {
    list: Mutex<VecDeque<ThumbReq>>,
    cv: Condvar,
}

static THUMB_QUEUE: OnceLock<ThumbQueue> = OnceLock::new();

fn thumb_queue() -> &'static ThumbQueue {
    let mut fresh = false;
    let q = THUMB_QUEUE.get_or_init(|| {
        fresh = true;
        ThumbQueue { list: Mutex::new(VecDeque::new()), cv: Condvar::new() }
    });
    if fresh {
        for _ in 0..2 {
            std::thread::spawn(thumb_worker);
        }
    }
    q
}

/// Queue video/audio thumbnail requests without dropping pending work.
pub fn enqueue_thumbs(hwnd: HWND, paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    let q = thumb_queue();
    if let Ok(mut l) = q.list.lock() {
        for path in paths.into_iter().rev() {
            if !l.iter().any(|r| r.path.eq_ignore_ascii_case(&path)) {
                l.push_front(ThumbReq { hwnd: hwnd.0 as isize, path });
            }
        }
        while l.len() > 64 {
            l.pop_back();
        }
        q.cv.notify_all();
    }
}

fn shell_media_thumb(path: &str) -> Option<(Vec<u8>, u32, u32)> {
    let sz = SIZE { cx: 320, cy: 200 };
    let hpath = HSTRING::from(path);
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&hpath, None).ok()?;
        // Use THUMBNAILONLY so real video frames and embedded album art load fast without falling back
        // to generic Windows white-sheet file icons (AetherRS renders its own crisp vector tile instead).
        let hbmp: HBITMAP = factory.GetImage(sz, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let mut bm = BITMAP::default();
        if GetObjectW(hbmp.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 {
            let _ = DeleteObject(hbmp.into());
            return None;
        }
        let w = bm.bmWidth.max(0) as u32;
        let h = bm.bmHeight.unsigned_abs();
        if w == 0 || h == 0 || w > 2048 || h > 2048 {
            let _ = DeleteObject(hbmp.into());
            return None;
        }
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        let hdc = CreateCompatibleDC(None);
        let lines = if !hdc.is_invalid() {
            let n = GetDIBits(hdc, hbmp, 0, h, Some(buf.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
            let _ = DeleteDC(hdc);
            n
        } else {
            0
        };
        let _ = DeleteObject(hbmp.into());
        if lines == 0 {
            return None;
        }
        let any_alpha = buf.chunks_exact(4).any(|px| px[3] != 0);
        if !any_alpha {
            for px in buf.chunks_exact_mut(4) {
                px[3] = 255;
            }
        } else {
            for px in buf.chunks_exact_mut(4) {
                let a = px[3] as u32;
                if a < 255 {
                    px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
                    px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
                    px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
                }
            }
        }
        Some((buf, w, h))
    }
}

fn thumb_worker() {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let q = thumb_queue();
    loop {
        let req = {
            let Ok(mut l) = q.list.lock() else { return };
            while l.is_empty() {
                l = match q.cv.wait(l) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            match l.pop_front() {
                Some(r) => r,
                None => continue,
            }
        };
        let thumb = match shell_media_thumb(&req.path) {
            Some((px, w, h)) => MediaThumb { path: req.path, px, w, h },
            None => MediaThumb { path: req.path, px: Vec::new(), w: 0, h: 0 },
        };
        let _ = MEDIA_THUMBS.post_raw(req.hwnd, WM_MEDIA_THUMB, 0, thumb);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubCue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

fn parse_ts(s: &str) -> Option<f64> {
    let s = s.trim().split_whitespace().next()?;
    let norm = s.replace(',', ".");
    let parts: Vec<&str> = norm.split(':').collect();
    match parts.len() {
        3 => {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let sec: f64 = parts[2].parse().ok()?;
            Some(h * 3600.0 + m * 60.0 + sec)
        }
        2 => {
            let m: f64 = parts[0].parse().ok()?;
            let sec: f64 = parts[1].parse().ok()?;
            Some(m * 60.0 + sec)
        }
        _ => None,
    }
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Parse SRT or WebVTT subtitle text into sorted cues.
pub fn parse_subtitles(raw: &str) -> Vec<SubCue> {
    let text = raw.trim_start_matches('\u{FEFF}').replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !cur.is_empty() {
                blocks.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(trimmed);
        }
    }
    if !cur.is_empty() {
        blocks.push(cur);
    }
    for lines in blocks {
        if lines.is_empty() || lines[0].starts_with("WEBVTT") || lines[0].starts_with("NOTE") {
            continue;
        }
        let Some(ts_idx) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };
        let mut lr = lines[ts_idx].split("-->");
        let (Some(a), Some(b)) = (lr.next().and_then(parse_ts), lr.next().and_then(parse_ts)) else {
            continue;
        };
        if b <= a {
            continue;
        }
        let body = lines[ts_idx + 1..]
            .iter()
            .map(|l| strip_tags(l))
            .collect::<Vec<_>>()
            .join("\n");
        let body = body.trim().to_string();
        if !body.is_empty() {
            cues.push(SubCue { start: a, end: b, text: body });
        }
    }
    cues.sort_few_by(|x, y| x.start.total_cmp(&y.start));
    cues
}

/// Active subtitle line at playback timestamp `t` seconds.
pub fn active_subtitle(cues: &[SubCue], t: f64) -> Option<&str> {
    cues.iter()
        .find(|c| t >= c.start && t <= c.end)
        .map(|c| c.text.as_str())
}

/// Active subtitle text at playback timestamp `t` seconds (joins overlapping cues cleanly).
pub fn active_subtitles_joined(cues: &[SubCue], t: f64) -> Option<String> {
    let mut out = String::new();
    for c in cues {
        if t >= c.start && t <= c.end {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&c.text);
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

/// Auto-load `<video_stem>.srt` or `<video_stem>.vtt` beside `media_path`.
pub fn find_sidecar_subtitles(media_path: &str) -> Vec<SubCue> {
    let p = Path::new(media_path);
    for ext in ["srt", "vtt"] {
        let cand = p.with_extension(ext);
        if let Ok(raw) = std::fs::read_to_string(&cand) {
            let cues = parse_subtitles(&raw);
            if !cues.is_empty() {
                return cues;
            }
        }
    }
    Vec::new()
}

/// Parse `.m3u` / `.m3u8` playlist text, resolving relative entries against `base_dir`.
pub fn parse_m3u_str(raw: &str, base_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for line in raw.trim_start_matches('\u{FEFF}').lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        if s.contains("://") {
            out.push(s.to_string());
        } else {
            let p = PathBuf::from(s);
            let full = if p.is_absolute() { p } else { base_dir.join(p) };
            out.push(full.to_string_lossy().into_owned());
        }
    }
    out
}

pub fn parse_m3u(path: &Path) -> Vec<String> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    parse_m3u_str(&raw, base)
        .into_iter()
        .filter(|s| s.contains("://") || Path::new(s).is_file())
        .collect()
}

pub fn save_m3u(path: &Path, items: &[String]) -> std::io::Result<()> {
    let mut buf = String::from("#EXTM3U\n");
    for item in items {
        buf.push_str(item);
        buf.push('\n');
    }
    std::fs::write(path, buf)
}

/// Scan the user's Music, Videos, Downloads (and OneDrive equivalents) plus any extra user folders.
pub fn scan_library() -> Vec<String> {
    scan_library_with_folders(&[]).0
}

/// Returns `(items, folders)` where each folder entry is `(display_name, full_path, item_count)`.
pub fn scan_library_with_folders(extra: &[String]) -> (Vec<String>, Vec<(String, String, usize)>) {
    let mut out = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();
    let mut roots: Vec<PathBuf> = Vec::new();
    {
        use aether_core::folders as f;
        roots.extend([f::videos(), f::music(), f::downloads()].into_iter().flatten());
    }
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        roots.push(home.join("Videos"));
        roots.push(home.join("Music"));
        roots.push(home.join("Downloads"));
        for od in ["OneDrive", "OneDrive - Personal"] {
            let base = home.join(od);
            if base.is_dir() {
                roots.push(base.join("Videos"));
                roots.push(base.join("Music"));
            }
        }
    }
    for e in extra {
        roots.push(PathBuf::from(e));
    }

    let mut stack: Vec<(PathBuf, u8)> = Vec::new();
    let mut seen_dirs = std::collections::HashSet::new();
    for r in roots {
        if r.is_dir() {
            let key = r.to_string_lossy().to_ascii_lowercase();
            if seen_dirs.insert(key) {
                stack.push((r, 0));
            }
        }
    }

    let exts: Vec<&str> = AUDIO.iter().chain(VIDEO.iter()).copied().collect();
    while let Some((dir, depth)) = stack.pop() {
        if out.len() >= 600 {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            if out.len() >= 600 {
                break;
            }
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let p = ent.path();
            if ft.is_dir() && depth < 4 {
                let key = p.to_string_lossy().to_ascii_lowercase();
                if seen_dirs.insert(key) {
                    stack.push((p, depth + 1));
                }
            } else if ft.is_file() {
                let s = p.to_string_lossy().into_owned();
                let ext = p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
                if (is_media(&s) || exts.contains(&ext.as_str())) && seen_paths.insert(s.to_ascii_lowercase()) {
                    out.push(s);
                }
            }
        }
    }
    out.sort_few_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));

    let mut counts: BTreeMap<String, (String, String, usize)> = BTreeMap::new();
    for item in &out {
        if let Some(parent) = Path::new(item).parent() {
            let fp = parent.to_string_lossy().into_owned();
            let fname = parent
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| fp.clone());
            let k = fp.to_ascii_lowercase();
            let entry = counts.entry(k).or_insert_with(|| (fname, fp, 0));
            entry.2 += 1;
        }
    }
    let mut folders: Vec<(String, String, usize)> = counts.into_values().collect();
    let mut leaf_counts: HashMap<String, usize> = HashMap::new();
    for (name, _, _) in &folders {
        *leaf_counts.entry(name.to_ascii_lowercase()).or_insert(0) += 1;
    }
    for (name, fp, _) in &mut folders {
        if leaf_counts.get(&name.to_ascii_lowercase()).copied().unwrap_or(0) > 1 {
            if let Some(par) = Path::new(fp.as_str())
                .parent()
                .and_then(|p| p.file_name())
                .map(|s| s.to_string_lossy().into_owned())
            {
                if !par.is_empty() {
                    *name = format!("{par}\\{name}");
                }
            }
        }
    }
    folders.sort_few_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase())));
    (out, folders)
}
