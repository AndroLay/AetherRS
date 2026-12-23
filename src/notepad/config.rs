//! Pengaturan Notepad dari `notepad.ini` di folder data (%LOCALAPPDATA%\Notepad).
//! Format: baris `[section]` lalu `key = value`. Baris diawali `#` atau `;` adalah komentar.
//! Nilai yang hilang atau tidak valid memakai default. Tanpa dependensi tambahan.
use std::fs;
use std::path::PathBuf;

use crate::notepad::store;

const TEMPLATE: &str = r##"# AetherRS Notepad: look and behavior.
# Colors are #RRGGBB, font sizes are in points. Lines starting with # or ; are comments.
# Save this file and go back to Notepad to use the changes.

[ui]
# theme: auto (follows AetherRS) | dark_mica | light_mica | custom (uses the colors of [editor] and [preview])
theme = auto
accent = #4CA3FF
font = Segoe UI
size = 9
show_status = true
# compact_chrome: true = menu, format buttons and tabs share one row. false = tabs on top, menu below.
compact_chrome = false

[editor]
font = Cascadia Code
size = 11
padding = 16
background = #202020
foreground = #EDEDED
line_numbers = false
# wrap: true = long lines continue on the next row. false = scroll sideways, up to scroll_limit columns.
wrap = true
scroll_limit = 200

[preview]
on_start = false
split = 50
background = #282828
foreground = #EDEDED

[autosave]
delay_ms = 1500
# files: false = files change only when you save; unsaved changes are kept and come back at the next start.
# true = files are saved while you type.
files = false
"##;

/// Mode tema: Dark Mica, Light Mica, atau Custom (warna editor dari file).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeKind {
    /// Light or dark with the accent color, as set for AetherRS.
    Auto,
    Dark,
    Light,
    Custom,
}

/// Opsi yang bisa diatur pengguna. Ukuran font dalam pt; padding dan split dalam px/persen.
#[derive(Clone, PartialEq, Debug)]
pub struct Config {
    pub theme: ThemeKind,
    pub accent: u32,
    pub ui_font: String,
    pub ui_size: i32,
    pub show_status: bool,
    pub compact_chrome: bool,
    pub font: String,
    pub font_size: i32,
    pub pad: i32,
    /// Tampilkan nomor baris di gutter kiri editor.
    pub line_numbers: bool,
    /// true = patahkan baris panjang (soft wrap). false = geser horizontal sampai `scroll_limit`.
    pub wrap: bool,
    /// Batas lebar baris (kolom) untuk mode geser.
    pub scroll_limit: i32,
    pub ed_bg: u32,
    pub ed_fg: u32,
    pub preview_on: bool,
    pub split: i32,
    pub pv_bg: u32,
    pub pv_fg: u32,
    pub autosave_ms: u32,
    pub autosave_files: bool,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            theme: ThemeKind::Auto,
            accent: 0x4CA3FF,
            ui_font: "Segoe UI".to_string(),
            ui_size: 9,
            show_status: true,
            compact_chrome: false,
            font: "Cascadia Code".to_string(),
            font_size: 11,
            pad: 16,
            line_numbers: false,
            wrap: true,
            scroll_limit: 200,
            ed_bg: 0x202020,
            ed_fg: 0xEDEDED,
            preview_on: false,
            split: 50,
            pv_bg: 0x282828,
            pv_fg: 0xEDEDED,
            autosave_ms: 1500,
            autosave_files: false,
        }
    }
}

impl Config {
    /// Batasi nilai numerik ke rentang yang aman.
    fn fix(mut self) -> Config {
        self.ui_size = self.ui_size.clamp(7, 24);
        self.scroll_limit = self.scroll_limit.clamp(40, 2000);
        self.font_size = self.font_size.clamp(6, 72);
        self.pad = self.pad.clamp(0, 48);
        self.split = self.split.clamp(20, 80);
        self.autosave_ms = self.autosave_ms.clamp(200, 60000);
        self
    }
}

/// Lokasi `notepad.ini`.
pub fn path() -> PathBuf {
    store::data_dir().join("notepad.ini")
}

/// Nilai `theme` di file untuk setiap mode.
pub fn theme_key(t: ThemeKind) -> &'static str {
    match t {
        ThemeKind::Auto => "auto",
        ThemeKind::Dark => "dark_mica",
        ThemeKind::Light => "light_mica",
        ThemeKind::Custom => "custom",
    }
}

/// Format warna `#RRGGBB`.
pub fn hex(c: u32) -> String {
    format!("#{:06X}", c & 0xFF_FFFF)
}

/// Muat pengaturan. Bila file belum ada, template ditulis dulu.
pub fn load() -> Config {
    let p = path();
    let text = match fs::read(&p) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(_) => {
            // Someone who used Quillpad, which this Notepad grew out of, keeps their colors and fonts.
            let quill = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Quillpad").join("quillpad.ini"));
            let old = quill.and_then(|q| fs::read_to_string(q).ok()).map(|t| {
                let own = |l: &&str| !l.trim_start().starts_with('#');
                t.lines().filter(own).collect::<Vec<_>>().join("\n").trim_start().to_string()
            });
            let text = old.unwrap_or_else(|| TEMPLATE.to_string());
            let _ = fs::write(&p, &text);
            text
        }
    };
    parse(&text)
}

/// Uraikan teks ini menjadi `Config`.
pub fn parse(text: &str) -> Config {
    let mut c = Config::default();
    let mut sec = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            sec = name.trim().to_ascii_lowercase();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        apply(&mut c, &sec, &k.trim().to_ascii_lowercase(), v.trim());
    }
    c.fix()
}

/// Warna `#RRGGBB` (tanda `#` opsional).
pub fn color(s: &str) -> Option<u32> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(h, 16).ok()
}

fn theme_of(v: &str) -> ThemeKind {
    match v.to_ascii_lowercase().as_str() {
        "light_mica" | "light" => ThemeKind::Light,
        "custom" => ThemeKind::Custom,
        "dark_mica" | "dark" => ThemeKind::Dark,
        _ => ThemeKind::Auto,
    }
}

fn flag(v: &str) -> Option<bool> {
    match v.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

fn apply(c: &mut Config, sec: &str, key: &str, v: &str) {
    let n = v.parse::<i32>().ok();
    let b = flag(v);
    let col = color(v);
    match (sec, key) {
        ("ui", "theme") => c.theme = theme_of(v),
        ("autosave", "files") => {
            if let Some(x) = b {
                c.autosave_files = x;
            }
        }
        ("ui", "accent") => {
            if let Some(x) = col {
                c.accent = x;
            }
        }
        ("ui", "font") => {
            if !v.is_empty() {
                c.ui_font = v.to_string();
            }
        }
        ("ui", "size") => {
            if let Some(x) = n {
                c.ui_size = x;
            }
        }
        ("ui", "show_status") => {
            if let Some(x) = b {
                c.show_status = x;
            }
        }
        ("ui", "compact_chrome") => {
            if let Some(x) = b {
                c.compact_chrome = x;
            }
        }
        ("editor", "font") => {
            if !v.is_empty() {
                c.font = v.to_string();
            }
        }
        ("editor", "size") => {
            if let Some(x) = n {
                c.font_size = x;
            }
        }
        ("editor", "padding") => {
            if let Some(x) = n {
                c.pad = x;
            }
        }
        ("editor", "line_numbers") => {
            if let Some(x) = b {
                c.line_numbers = x;
            }
        }
        ("editor", "wrap") => {
            if let Some(x) = b {
                c.wrap = x;
            }
        }
        ("editor", "scroll_limit") => {
            if let Some(x) = n {
                c.scroll_limit = x;
            }
        }
        ("editor", "background") => {
            if let Some(x) = col {
                c.ed_bg = x;
            }
        }
        ("editor", "foreground") => {
            if let Some(x) = col {
                c.ed_fg = x;
            }
        }
        ("preview", "on_start") => {
            if let Some(x) = b {
                c.preview_on = x;
            }
        }
        ("preview", "split") => {
            if let Some(x) = n {
                c.split = x;
            }
        }
        ("preview", "background") => {
            if let Some(x) = col {
                c.pv_bg = x;
            }
        }
        ("preview", "foreground") => {
            if let Some(x) = col {
                c.pv_fg = x;
            }
        }
        ("autosave", "delay_ms") => {
            if let Some(x) = v.parse::<u32>().ok() {
                c.autosave_ms = x;
            }
        }
        _ => {}
    }
}

/// Ubah satu kunci di file. Memakai baris yang ada; menambah kunci atau section bila belum ada.
pub fn set(section: &str, key: &str, value: &str) {
    let p = path();
    let text = match fs::read(&p) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(_) => TEMPLATE.to_string(),
    };
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let head = format!("[{section}]");
    let entry = format!("{key} = {value}");
    match lines.iter().position(|l| l.trim().eq_ignore_ascii_case(&head)) {
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(head);
            lines.push(entry);
        }
        Some(s) => {
            let end = (s + 1..lines.len())
                .find(|&i| lines[i].trim().starts_with('['))
                .unwrap_or(lines.len());
            let found = (s + 1..end).find(|&i| {
                lines[i]
                    .split_once('=')
                    .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key))
            });
            match found {
                Some(i) => lines[i] = entry,
                None => {
                    let at = (s + 1..end)
                        .filter(|&i| !lines[i].trim().is_empty())
                        .last()
                        .map_or(s + 1, |i| i + 1);
                    lines.insert(at, entry);
                }
            }
        }
    }
    let mut out = lines.join(nl);
    out.push_str(nl);
    let _ = fs::write(&p, out);
}
