//! Crisp anti-aliased vector icons for Fast File Search drawn directly on `Canvas`.
//! Covers file/folder categories (Folder, Document, Code, Image/Media, App/Exe, Archive, Generic File)
//! and UI action controls (Search, Clear, Refresh, Filter, Chevron, PreviewPane, Open, RevealFolder, Copy).

use aether_index::search::has_ext;

use crate::canvas::{Canvas, Color, Rect};

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

/// Visual file/folder category for vector icon rendering.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileKind {
    Folder,
    Code,
    Document,
    Image,
    Media,
    App,
    Archive,
    Config,
    Generic,
}

impl FileKind {
    pub fn classify(name: &str, is_dir: bool) -> FileKind {
        if is_dir {
            return FileKind::Folder;
        }
        if has_ext(name, &["exe", "msi", "bat", "cmd", "ps1", "lnk", "appx", "msix"]) {
            FileKind::App
        } else if has_ext(name, &["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg", "ico", "heic", "avif"]) {
            FileKind::Image
        } else if has_ext(name, &["mp4", "mkv", "webm", "mov", "avi", "mp3", "wav", "flac", "ogg", "m4a"]) {
            FileKind::Media
        } else if has_ext(name, &["zip", "7z", "rar", "tar", "gz", "xz", "bz2", "zst", "iso"]) {
            FileKind::Archive
        } else if has_ext(name, &["toml", "yaml", "yml", "ini", "cfg", "conf", "env", "lock"]) {
            FileKind::Config
        } else if has_ext(
            name,
            &[
                "rs", "c", "h", "cpp", "hpp", "cc", "cs", "go", "py", "js", "ts", "jsx", "tsx", "java",
                "kt", "swift", "rb", "php", "html", "css", "scss", "sql", "sh", "json", "xml", "lua",
            ],
        ) {
            FileKind::Code
        } else if has_ext(name, &["md", "txt", "pdf", "doc", "docx", "rtf", "odt", "xls", "xlsx", "csv", "ppt", "pptx"]) {
            FileKind::Document
        } else {
            FileKind::Generic
        }
    }

    pub fn type_label(name: &str, is_dir: bool) -> String {
        if is_dir {
            return "File Folder".to_string();
        }
        let ext = name.rsplit('.').next().filter(|e| *e != name && !e.is_empty()).unwrap_or("");
        let lower = ext.to_ascii_lowercase();
        let desc = match lower.as_str() {
            "rs" => "Rust Source File",
            "ts" | "tsx" => "TypeScript Source",
            "js" | "jsx" => "JavaScript Source",
            "py" => "Python Script",
            "c" | "cpp" | "h" | "hpp" => "C/C++ Source",
            "json" => "JSON Data File",
            "toml" | "yaml" | "yml" | "ini" => "Configuration File",
            "md" => "Markdown Document",
            "txt" | "log" => "Text Document",
            "pdf" => "PDF Document",
            "docx" | "doc" => "Word Document",
            "xlsx" | "csv" => "Spreadsheet",
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" => "Image File",
            "mp4" | "mkv" | "mov" | "webm" => "Video File",
            "mp3" | "wav" | "flac" | "ogg" => "Audio File",
            "exe" | "msi" => "Application",
            "lnk" => "Shortcut",
            "zip" | "7z" | "rar" | "tar" | "gz" => "Compressed Archive",
            _ => "File",
        };
        if ext.is_empty() {
            desc.to_string()
        } else {
            format!("{desc} (.{lower})")
        }
    }
}

/// Draw a crisp category vector icon centered in `r`.
pub fn draw_file_icon(c: &Canvas, kind: FileKind, r: Rect, dark: bool) {
    let s = (r.right - r.left).min(r.bottom - r.top);
    let ox = r.left + ((r.right - r.left) - s) * 0.5;
    let oy = r.top + ((r.bottom - r.top) - s) * 0.5;
    let x = |u: f32| ox + u * s;
    let y = |v: f32| oy + v * s;
    let t = (s * 0.085).clamp(1.1, 2.0);

    match kind {
        FileKind::Folder => {
            let tab_col = rgba(235, 186, 68, 1.0);
            let body_col = rgba(246, 204, 88, 1.0);
            let hi = rgba(255, 232, 150, 0.55);
            // Back tab
            c.fill(Rect { left: x(0.08), top: y(0.16), right: x(0.46), bottom: y(0.36) }, s * 0.12, tab_col);
            // Main folder body
            c.fill(Rect { left: x(0.08), top: y(0.26), right: x(0.92), bottom: y(0.84) }, s * 0.13, body_col);
            // Subtle top highlight strip
            c.fill(Rect { left: x(0.14), top: y(0.32), right: x(0.86), bottom: y(0.38) }, s * 0.04, hi);
        }
        FileKind::Code => {
            let bg = rgba(238, 128, 56, 0.95);
            let fg = rgba(255, 250, 244, 1.0);
            let page = Rect { left: x(0.15), top: y(0.08), right: x(0.85), bottom: y(0.92) };
            c.fill(page, s * 0.14, bg);
            // `< >` chevrons inside
            c.line(x(0.42), y(0.38), x(0.28), y(0.52), fg, t);
            c.line(x(0.28), y(0.52), x(0.42), y(0.66), fg, t);
            c.line(x(0.58), y(0.38), x(0.72), y(0.52), fg, t);
            c.line(x(0.72), y(0.52), x(0.58), y(0.66), fg, t);
        }
        FileKind::Document => {
            let bg = rgba(76, 152, 248, 0.95);
            let fold = rgba(164, 206, 255, 0.95);
            let fg = rgba(246, 250, 255, 0.95);
            let page = Rect { left: x(0.16), top: y(0.08), right: x(0.84), bottom: y(0.92) };
            c.fill(page, s * 0.13, bg);
            c.fill(Rect { left: x(0.60), top: y(0.08), right: x(0.84), bottom: y(0.30) }, s * 0.06, fold);
            c.line(x(0.30), y(0.44), x(0.70), y(0.44), fg, t * 0.95);
            c.line(x(0.30), y(0.60), x(0.70), y(0.60), fg, t * 0.95);
            c.line(x(0.30), y(0.76), x(0.56), y(0.76), fg, t * 0.95);
        }
        FileKind::Image => {
            let bg = rgba(138, 114, 248, 0.95);
            let mtn = rgba(238, 232, 255, 0.92);
            let sun = rgba(255, 224, 130, 1.0);
            c.fill(Rect { left: x(0.10), top: y(0.16), right: x(0.90), bottom: y(0.84) }, s * 0.14, bg);
            c.circle(x(0.32), y(0.36), s * 0.085, sun);
            // Mountain ridge
            c.line(x(0.20), y(0.72), x(0.46), y(0.48), mtn, t * 1.15);
            c.line(x(0.46), y(0.48), x(0.62), y(0.62), mtn, t * 1.15);
            c.line(x(0.62), y(0.62), x(0.74), y(0.52), mtn, t * 1.15);
            c.line(x(0.74), y(0.52), x(0.84), y(0.72), mtn, t * 1.15);
        }
        FileKind::Media => {
            let bg = rgba(232, 92, 152, 0.95);
            let fg = rgba(255, 245, 250, 1.0);
            c.fill(Rect { left: x(0.10), top: y(0.14), right: x(0.90), bottom: y(0.86) }, s * 0.15, bg);
            // Play triangle
            c.line(x(0.40), y(0.33), x(0.68), y(0.50), fg, t * 1.1);
            c.line(x(0.68), y(0.50), x(0.40), y(0.67), fg, t * 1.1);
            c.line(x(0.40), y(0.33), x(0.40), y(0.67), fg, t * 1.1);
        }
        FileKind::App => {
            let frame = rgba(86, 168, 255, 0.96);
            let body = if dark { rgba(226, 238, 255, 0.94) } else { rgba(255, 255, 255, 0.96) };
            let bar = rgba(46, 108, 212, 1.0);
            c.fill(Rect { left: x(0.10), top: y(0.14), right: x(0.90), bottom: y(0.86) }, s * 0.14, frame);
            c.fill(Rect { left: x(0.10), top: y(0.14), right: x(0.90), bottom: y(0.34) }, s * 0.10, bar);
            c.fill(Rect { left: x(0.18), top: y(0.38), right: x(0.82), bottom: y(0.78) }, s * 0.08, body);
        }
        FileKind::Archive => {
            let bg = rgba(212, 152, 72, 0.95);
            let zip = rgba(255, 245, 224, 0.95);
            c.fill(Rect { left: x(0.14), top: y(0.12), right: x(0.86), bottom: y(0.88) }, s * 0.14, bg);
            // Zipper teeth
            for k in 0..4 {
                let yy = y(0.24 + k as f32 * 0.14);
                let xx = if k % 2 == 0 { x(0.42) } else { x(0.50) };
                c.fill(Rect { left: xx, top: yy, right: xx + s * 0.10, bottom: yy + s * 0.07 }, s * 0.02, zip);
            }
        }
        FileKind::Config => {
            let col = if dark { rgba(176, 186, 206, 0.95) } else { rgba(88, 96, 114, 0.95) };
            let cx = x(0.50);
            let cy = y(0.50);
            c.ring(cx, cy, s * 0.24, t * 1.15, 1.0, rgba(0, 0, 0, 0.0), col);
            for k in 0..6 {
                let a = (k as f32) * std::f32::consts::TAU / 6.0;
                let (sn, cs) = a.sin_cos();
                c.line(cx + cs * s * 0.24, cy + sn * s * 0.24, cx + cs * s * 0.39, cy + sn * s * 0.39, col, t * 1.15);
            }
        }
        FileKind::Generic => {
            let col = if dark { rgba(164, 170, 186, 0.92) } else { rgba(102, 108, 124, 0.92) };
            let page = Rect { left: x(0.18), top: y(0.10), right: x(0.82), bottom: y(0.90) };
            c.stroke(page, s * 0.11, col, t);
            c.line(x(0.32), y(0.40), x(0.68), y(0.40), col, t * 0.9);
            c.line(x(0.32), y(0.58), x(0.68), y(0.58), col, t * 0.9);
            c.line(x(0.32), y(0.74), x(0.54), y(0.74), col, t * 0.9);
        }
    }
}

/// UI icon kinds used in search bar, toolbar, row quick actions, and preview pane.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UiIcon {
    Search,
    Clear,
    Refresh,
    Filter,
    ChevronDown,
    PreviewPane,
    OpenExternal,
    RevealFolder,
    Copy,
}

/// Draw a crisp UI vector icon centered in `r`.
pub fn draw_ui_icon(c: &Canvas, icon: UiIcon, r: Rect, col: Color) {
    let s = (r.right - r.left).min(r.bottom - r.top);
    let ox = r.left + ((r.right - r.left) - s) * 0.5;
    let oy = r.top + ((r.bottom - r.top) - s) * 0.5;
    let x = |u: f32| ox + u * s;
    let y = |v: f32| oy + v * s;
    let t = (s * 0.10).clamp(1.15, 1.85);
    let none = rgba(0, 0, 0, 0.0);

    match icon {
        UiIcon::Search => {
            c.ring(x(0.43), y(0.43), s * 0.27, t, 1.0, none, col);
            c.line(x(0.64), y(0.64), x(0.86), y(0.86), col, t * 1.15);
        }
        UiIcon::Clear => {
            c.line(x(0.24), y(0.24), x(0.76), y(0.76), col, t);
            c.line(x(0.76), y(0.24), x(0.24), y(0.76), col, t);
        }
        UiIcon::Refresh => {
            c.ring(x(0.50), y(0.50), s * 0.30, t, 0.78, none, col);
            // Arrow head near top-right
            c.line(x(0.56), y(0.14), x(0.77), y(0.22), col, t);
            c.line(x(0.77), y(0.22), x(0.67), y(0.40), col, t);
        }
        UiIcon::Filter => {
            // Classic funnel
            c.line(x(0.14), y(0.22), x(0.86), y(0.22), col, t);
            c.line(x(0.14), y(0.22), x(0.43), y(0.54), col, t);
            c.line(x(0.86), y(0.22), x(0.57), y(0.54), col, t);
            c.line(x(0.43), y(0.54), x(0.43), y(0.82), col, t);
            c.line(x(0.57), y(0.54), x(0.57), y(0.74), col, t);
            c.line(x(0.43), y(0.82), x(0.57), y(0.74), col, t);
        }
        UiIcon::ChevronDown => {
            c.line(x(0.22), y(0.36), x(0.50), y(0.66), col, t);
            c.line(x(0.50), y(0.66), x(0.78), y(0.36), col, t);
        }
        UiIcon::PreviewPane => {
            let box_r = Rect { left: x(0.10), top: y(0.18), right: x(0.90), bottom: y(0.82) };
            c.stroke(box_r, s * 0.12, col, t);
            c.line(x(0.60), y(0.18), x(0.60), y(0.82), col, t);
        }
        UiIcon::OpenExternal => {
            // Box with arrow emerging top-right
            c.line(x(0.52), y(0.20), x(0.20), y(0.20), col, t);
            c.line(x(0.20), y(0.20), x(0.20), y(0.80), col, t);
            c.line(x(0.20), y(0.80), x(0.80), y(0.80), col, t);
            c.line(x(0.80), y(0.80), x(0.80), y(0.48), col, t);
            c.line(x(0.48), y(0.52), x(0.82), y(0.18), col, t);
            c.line(x(0.60), y(0.18), x(0.82), y(0.18), col, t);
            c.line(x(0.82), y(0.18), x(0.82), y(0.40), col, t);
        }
        UiIcon::RevealFolder => {
            c.line(x(0.12), y(0.24), x(0.42), y(0.24), col, t);
            c.line(x(0.42), y(0.24), x(0.50), y(0.34), col, t);
            c.line(x(0.50), y(0.34), x(0.88), y(0.34), col, t);
            c.line(x(0.88), y(0.34), x(0.88), y(0.78), col, t);
            c.line(x(0.88), y(0.78), x(0.12), y(0.78), col, t);
            c.line(x(0.12), y(0.78), x(0.12), y(0.24), col, t);
        }
        UiIcon::Copy => {
            let back = Rect { left: x(0.18), top: y(0.14), right: x(0.66), bottom: y(0.68) };
            let front = Rect { left: x(0.34), top: y(0.30), right: x(0.82), bottom: y(0.86) };
            c.stroke(back, s * 0.10, Color { a: col.a * 0.65, ..col }, t);
            c.stroke(front, s * 0.10, col, t);
        }
    }
}
