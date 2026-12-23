//! Synced lyrics from LRCLIB (https://lrclib.net) for the Aether Island media pill.
//!
//! - Uses native WinHttp directly on a background thread (zero `curl.exe` process spawn, zero extra crates).
//!   Only track title, artist, and duration are sent; no credentials or telemetry.
//! - Result is cached in `CUR` (one track at a time) and the UI is notified via `WM_W12_LYRIC`.
//! - Only synced LRC lyrics (`syncedLyrics`) are used; tracks without an artist (e.g. videos) are skipped.

use std::ffi::c_void;
use std::sync::Mutex;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::flyout::{
    winhttp_close, winhttp_connect, winhttp_open, winhttp_open_request, winhttp_read_data,
    winhttp_receive_response, winhttp_send_request, winhttp_set_timeouts,
};
use super::state::{MSG, WM_W12_LYRIC};
use crate::wide::{pcw, to_wide_z};

const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
const MAX_LYRICS_BYTES: usize = 256 * 1024;

struct Lyr {
    key: String,
    /// (waktu dalam ms, teks), terurut menurut waktu.
    lines: Vec<(i64, String)>,
    done: bool,
}

static CUR: Mutex<Option<Lyr>> = Mutex::new(None);

/// Kunci lagu: artis dan judul dipisah \u{1} agar tidak bertabrakan.
pub fn key(artist: &str, title: &str) -> String {
    format!("{}\u{1}{}", artist, title)
}

/// Clean YouTube / Spotify / browser track metadata before querying LRCLIB.
/// - Splits `"Artist - Title"` when `artist` is empty (very common in browser video sessions).
/// - Strips noise tags like `(Official Video)`, `[MV]`, `(Lyrics)`, `(Audio)`, `(Remastered...)`, `- Topic`, `VEVO`.
fn clean_track_meta(raw_artist: &str, raw_title: &str) -> (String, String) {
    let mut artist = raw_artist.trim().to_string();
    let mut title = raw_title.trim().to_string();

    // Strip common browser suffix like " - YouTube" or " | Spotify"
    for suffix in [" - YouTube", " — YouTube", " | YouTube", " - YouTube Music", " · Spotify"] {
        if let Some(s) = title.strip_suffix(suffix) {
            title = s.trim().to_string();
        }
    }

    // If artist is empty (e.g. YouTube video tab), split "Artist - Song Title"
    if artist.is_empty() {
        for sep in [" - ", " — ", " – "] {
            if let Some((a, t)) = title.split_once(sep) {
                let a = a.trim();
                let t = t.trim();
                if !a.is_empty() && !t.is_empty() && a.len() <= 60 {
                    artist = a.to_string();
                    title = t.to_string();
                    break;
                }
            }
        }
    }

    // Clean channel noise from artist name
    for suffix in [" - Topic", " – Topic", "VEVO", " Official", "Official"] {
        if let Some(s) = artist.strip_suffix(suffix) {
            if !s.trim().is_empty() {
                artist = s.trim().to_string();
            }
        }
    }
    if let Some((first, _)) = artist.split_once(',') {
        if !first.trim().is_empty() {
            artist = first.trim().to_string();
        }
    }

    // Strip trailing "| ..." pipe suffix on video titles
    if let Some((left, _)) = title.split_once(" | ") {
        if !left.trim().is_empty() {
            title = left.trim().to_string();
        }
    }

    // Strip noise parenthetical / bracketed tags without deleting genuine title subtitles
    let strip_noise_brackets = |input: &str| -> String {
        let mut out = String::with_capacity(input.len());
        let chars: Vec<char> = input.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '(' || chars[i] == '[' {
                let close = if chars[i] == '(' { ')' } else { ']' };
                if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == close) {
                    let inner: String = chars[i + 1..i + 1 + rel_end].iter().collect();
                    let low = inner.to_ascii_lowercase();
                    let is_noise = [
                        "official", "video", "audio", "lyric", "mv", "m/v", "hd", "4k", "hq",
                        "remaster", "feat.", "ft.", "feat ", "ft ", "visualizer", "live",
                        "version", "explicit", "clean", "radio edit", "prod.", "with lyrics",
                    ]
                    .iter()
                    .any(|kw| low.contains(kw));
                    if is_noise {
                        i += rel_end + 2;
                        continue;
                    }
                }
            }
            out.push(chars[i]);
            i += 1;
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    };

    let cleaned = strip_noise_brackets(&title);
    if !cleaned.is_empty() {
        title = cleaned;
    }
    (artist, title)
}

/// Minta lirik untuk lagu ini bila belum ada. Non-blokir: pencarian berjalan di thread latar.
/// Dipanggil saat judul berubah atau ketika pengguna mengaktifkan lirik.
pub fn want(artist: &str, title: &str, dur_s: i32) {
    let k = key(artist, title);
    if let Ok(mut c) = CUR.lock() {
        if c.as_ref().map(|l| l.key == k).unwrap_or(false) {
            return;
        }
        if title.trim().is_empty() {
            *c = Some(Lyr { key: k, lines: Vec::new(), done: true });
            return;
        }
        *c = Some(Lyr { key: k.clone(), lines: Vec::new(), done: false });
    } else {
        return;
    }
    let hwnd = MSG.get().0 as usize;
    let (artist, title) = (artist.to_string(), title.to_string());
    let _ = std::thread::Builder::new().name("w12-lyrics".into()).spawn(move || {
        let lines = fetch(&artist, &title, dur_s);
        if let Ok(mut c) = CUR.lock() {
            if let Some(l) = c.as_mut() {
                if l.key == k {
                    l.lines = lines;
                    l.done = true;
                }
            }
        }
        // SAFETY: jendela pesan utama; PostMessageW aman dari thread lain dan gagal tanpa efek bila jendela hilang.
        let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut c_void)), WM_W12_LYRIC, WPARAM(0), LPARAM(0)) };
    });
}

/// Baris lirik untuk lagu `k` pada posisi `pos_ms`. None bila lirik belum ada atau bukan untuk lagu ini.
/// Mengembalikan Some("") bila posisi sebelum baris pertama atau baris saat ini kosong (jeda instrumental).
pub fn line(k: &str, pos_ms: i64) -> Option<String> {
    let c = CUR.lock().ok()?;
    let l = c.as_ref()?;
    if l.key != k || !l.done || l.lines.is_empty() {
        return None;
    }
    // Slight +250 ms lookahead keeps the displayed lyric aligned with vocal onset.
    let eff = pos_ms + 250;
    let idx = l.lines.partition_point(|x| x.0 <= eff);
    if idx == 0 {
        return Some(String::new());
    }
    Some(l.lines[idx - 1].1.clone())
}

// ---------------------------------------------------------------- native WinHttp fetch (background thread)

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{:02X}", b);
        }
    }
    out
}

fn winhttp_get_lrclib(path_and_query: &str) -> Option<String> {
    https_get("lrclib.net", path_and_query)
}

/// One HTTPS GET, at most `MAX_LYRICS_BYTES`. Blocks: call it from a worker thread.
pub(super) fn https_get(host: &str, path_and_query: &str) -> Option<String> {
    let host_w = to_wide_z(host);
    unsafe {
        let h_sess = winhttp_open(
            w!("AetherRS/1.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_sess.is_null() {
            return None;
        }
        let _ = winhttp_set_timeouts(h_sess, 4000, 4000, 6000, 10000);
        let h_conn = winhttp_connect(h_sess, pcw(&host_w), 443, 0);
        if h_conn.is_null() {
            winhttp_close(h_sess);
            return None;
        }
        let pq_w = to_wide_z(path_and_query);
        let h_req = winhttp_open_request(
            h_conn,
            w!("GET"),
            pcw(&pq_w),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if h_req.is_null() {
            winhttp_close(h_conn);
            winhttp_close(h_sess);
            return None;
        }
        let mut body = Vec::new();
        let ok = winhttp_send_request(h_req, PCWSTR::null(), 0, std::ptr::null(), 0, 0, 0) != 0
            && winhttp_receive_response(h_req, std::ptr::null_mut()) != 0;
        if ok {
            let mut buf = [0u8; 4096];
            loop {
                let mut got = 0u32;
                if winhttp_read_data(h_req, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut got) == 0 || got == 0 {
                    break;
                }
                if body.len().saturating_add(got as usize) > MAX_LYRICS_BYTES {
                    break;
                }
                body.extend_from_slice(&buf[..got as usize]);
            }
        }
        winhttp_close(h_req);
        winhttp_close(h_conn);
        winhttp_close(h_sess);
        if !ok || body.is_empty() {
            return None;
        }
        String::from_utf8(body).ok()
    }
}

/// Extract a numeric field like `"duration":214.0` from a JSON object slice.
fn json_num(obj: &str, key: &str) -> Option<f64> {
    let pat = format!("\"{}\"", key);
    let idx = obj.find(&pat)?;
    let bytes = obj.as_bytes();
    let mut p = idx + pat.len();
    while p < bytes.len() && matches!(bytes[p], b' ' | b'\t' | b'\r' | b'\n' | b':') {
        p += 1;
    }
    let start = p;
    while p < bytes.len() && (bytes[p].is_ascii_digit() || bytes[p] == b'.' || bytes[p] == b'-') {
        p += 1;
    }
    obj[start..p].parse::<f64>().ok()
}

/// Pick the best `syncedLyrics` candidate from an LRCLIB `/api/search` JSON array,
/// preferring entries whose duration is closest to `dur_s`.
fn pick_best_synced_from_array(body: &str, dur_s: i32) -> Option<String> {
    let mut best: Option<(i32, String)> = None;
    let bytes = body.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            let start = i;
            let mut depth = 0i32;
            let mut in_str = false;
            let mut esc = false;
            while i < bytes.len() {
                let b = bytes[i];
                if in_str {
                    if esc {
                        esc = false;
                    } else if b == b'\\' {
                        esc = true;
                    } else if b == b'"' {
                        in_str = false;
                    }
                } else if b == b'"' {
                    in_str = true;
                } else if b == b'{' {
                    depth += 1;
                } else if b == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        let obj = &body[start..=i];
                        if let Some(lyr) = json_str(obj, "syncedLyrics") {
                            if !lyr.trim().is_empty() {
                                let diff = if dur_s > 0 {
                                    json_num(obj, "duration")
                                        .map(|d| (d.round() as i32 - dur_s).abs())
                                        .unwrap_or(999)
                                } else {
                                    0
                                };
                                let better = best.as_ref().map_or(true, |(bd, _)| diff < *bd);
                                if better {
                                    best = Some((diff, lyr));
                                }
                            }
                        }
                        break;
                    }
                }
                i += 1;
            }
        }
        i += 1;
    }
    best.map(|(_, s)| s)
}

fn fetch(raw_artist: &str, raw_title: &str, dur_s: i32) -> Vec<(i64, String)> {
    let (artist, title) = clean_track_meta(raw_artist, raw_title);
    if title.is_empty() {
        return Vec::new();
    }

    let mut synced: Option<String> = None;

    // 1. Exact lookup with cleaned metadata + duration (fastest & most accurate)
    if !artist.is_empty() {
        let q_base = format!("track_name={}&artist_name={}", url_encode(&title), url_encode(&artist));
        let get_path = if dur_s > 0 {
            format!("/api/get?{q_base}&duration={dur_s}")
        } else {
            format!("/api/get?{q_base}")
        };
        synced = winhttp_get_lrclib(&get_path)
            .and_then(|b| json_str(&b, "syncedLyrics"))
            .filter(|s| !s.trim().is_empty());

        // 2. Structured search selecting the duration-closest synced match
        if synced.is_none() {
            let search_path = format!("/api/search?{q_base}");
            synced = winhttp_get_lrclib(&search_path)
                .and_then(|b| pick_best_synced_from_array(&b, dur_s));
        }
    }

    // 3. Broad fuzzy query (handles YouTube music videos, remixes, and missing artist tags)
    if synced.is_none() {
        let q_full = if artist.is_empty() {
            title.clone()
        } else {
            format!("{artist} {title}")
        };
        let fuzzy_path = format!("/api/search?q={}", url_encode(&q_full));
        synced = winhttp_get_lrclib(&fuzzy_path)
            .and_then(|b| pick_best_synced_from_array(&b, dur_s));
    }

    synced.map(|s| parse_lrc(&s)).unwrap_or_default()
}

// ---------------------------------------------------------------- parser

/// Nilai string pertama untuk `"key":"..."` (null dilewati). Mengembalikan teks yang sudah di-unescape.
fn json_str(body: &str, key: &str) -> Option<String> {
    let pat = format!("\"{}\"", key);
    let bytes = body.as_bytes();
    let mut from = 0usize;
    while let Some(i) = body[from..].find(&pat) {
        let mut p = from + i + pat.len();
        while p < bytes.len() && matches!(bytes[p], b' ' | b'\t' | b'\r' | b'\n' | b':') {
            p += 1;
        }
        if p < bytes.len() && bytes[p] == b'"' {
            return Some(json_unescape(&body[p + 1..]));
        }
        from = p.max(from + i + pat.len());
    }
    None
}

/// Mengurai string JSON sampai tanda kutip penutup. Surrogate pair ditangani lewat UTF-16.
fn json_unescape(s: &str) -> String {
    let mut units: Vec<u16> = Vec::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => break,
            '\\' => match it.next() {
                Some('n') => units.push(10),
                Some('r') => units.push(13),
                Some('t') => units.push(9),
                Some('b') => units.push(8),
                Some('f') => units.push(12),
                Some('u') => {
                    let hex: String = it.by_ref().take(4).collect();
                    if let Ok(v) = u16::from_str_radix(&hex, 16) {
                        units.push(v);
                    }
                }
                Some(o) => {
                    let mut buf = [0u16; 2];
                    units.extend(o.encode_utf16(&mut buf).iter());
                }
                None => break,
            },
            _ => {
                let mut buf = [0u16; 2];
                units.extend(c.encode_utf16(&mut buf).iter());
            }
        }
    }
    String::from_utf16_lossy(&units)
}

/// Mengurai LRC: `[mm:ss.xx] teks`, baris bisa punya beberapa cap waktu. Tag metadata (`[ar:...]`) dilewati.
fn parse_lrc(s: &str) -> Vec<(i64, String)> {
    let mut out: Vec<(i64, String)> = Vec::new();
    for line in s.lines() {
        let mut rest = line.trim_start();
        let mut times: Vec<i64> = Vec::new();
        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else { break };
            if let Some(ms) = lrc_time(&rest[1..end]) {
                times.push(ms);
            }
            rest = &rest[end + 1..];
        }
        if times.is_empty() {
            continue;
        }
        let text = rest.trim().to_string();
        for t in times {
            out.push((t, text.clone()));
        }
    }
    out.sort_by_key(|x| x.0);
    out
}

/// "mm:ss.xx" atau "mm:ss" menjadi milidetik.
fn lrc_time(s: &str) -> Option<i64> {
    let (m, rest) = s.split_once(':')?;
    let (sec, frac) = rest.split_once('.').unwrap_or((rest, "0"));
    let m: i64 = m.parse().ok()?;
    let sec: i64 = sec.parse().ok()?;
    let f: String = frac.chars().take(3).collect();
    if f.is_empty() || !f.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let fr: i64 = format!("{:0<3}", f).parse().ok()?;
    Some(m * 60_000 + sec * 1000 + fr)
}
