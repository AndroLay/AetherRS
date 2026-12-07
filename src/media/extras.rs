//! Media Player v2 helpers: `.m3u/.m3u8` playlists, `.srt/.vtt` subtitles, and local library scan.

use std::path::{Path, PathBuf};

use super::meta::{is_media, AUDIO, VIDEO};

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
    cues.sort_by(|x, y| x.start.total_cmp(&y.start));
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

/// Scan the user's Music and Videos folders for media files (capped at 400 items).
pub fn scan_library() -> Vec<String> {
    let mut out = Vec::new();
    let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) else {
        return out;
    };
    let mut stack = vec![home.join("Videos"), home.join("Music")];
    let exts: Vec<&str> = AUDIO.iter().chain(VIDEO.iter()).copied().collect();
    while let Some(dir) = stack.pop() {
        if out.len() >= 400 {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            if out.len() >= 400 {
                break;
            }
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let p = ent.path();
            if ft.is_dir() {
                stack.push(p);
            } else if ft.is_file() {
                let s = p.to_string_lossy().into_owned();
                let ext = p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
                if is_media(&s) || exts.contains(&ext.as_str()) {
                    out.push(s);
                }
            }
        }
    }
    out.sort();
    out
}
