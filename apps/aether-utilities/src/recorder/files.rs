//! Files of the Sound Recorder: where recordings are, their names, and the texts shown for them.

use aether_core::few::SortFew;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const TYPES: &[&str] = &["m4a", "wav", "mp3", "aac", "wma", "flac"];

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub when: SystemTime,
    /// Not known yet = None.
    pub seconds: Option<f64>,
}

/// `Documents\Sound Recordings`, the folder of the Windows app, so its recordings show too.
pub fn folder() -> PathBuf {
    aether_core::folders::documents()
        .unwrap_or_else(|| PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join("Documents"))
        .join("Sound Recordings")
}

/// Used when Windows doesn't let us write to Documents: "Controlled folder access" protects it, also inside OneDrive.
pub fn spare_folder() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("AetherRS").join("Sound Recordings"))
}

/// Can a file be made in `dir`? The folder is created when it is missing.
fn usable(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!("~aether-{}.tmp", std::process::id()));
    let ok = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).is_ok();
    if ok {
        let _ = std::fs::remove_file(&probe);
    }
    ok
}

/// Where the next recording goes: `dir`, or `spare` when `dir` can't be written. None = neither works.
pub fn place(dir: &Path, spare: Option<&Path>) -> Option<PathBuf> {
    if usable(dir) {
        return Some(dir.to_path_buf());
    }
    spare.filter(|s| usable(s)).map(Path::to_path_buf)
}

/// Recordings in both folders, newest first.
pub fn list_all(dir: &Path, spare: Option<&Path>) -> Vec<Item> {
    let mut v = list(dir);
    v.extend(spare.map(list).unwrap_or_default());
    v.sort_few_by(|a, b| b.when.cmp(&a.when).then_with(|| a.name.cmp(&b.name)));
    v
}

/// Recordings in `dir`, newest first.
pub fn list(dir: &Path) -> Vec<Item> {
    let mut v: Vec<Item> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
            let meta = e.metadata().ok()?;
            if !meta.is_file() || !TYPES.contains(&ext.as_str()) {
                return None;
            }
            Some(Item { name: path.file_stem()?.to_string_lossy().into_owned(), when: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), path, seconds: None })
        })
        .collect();
    v.sort_few_by(|a, b| b.when.cmp(&a.when).then_with(|| a.name.cmp(&b.name)));
    v
}

/// First free name: `Recording.m4a`, `Recording (2).m4a`, ...
pub fn free_name(dir: &Path) -> PathBuf {
    (1..).map(|n| dir.join(if n == 1 { "Recording.m4a".to_string() } else { format!("Recording ({n}).m4a") })).find(|p| !p.exists()).unwrap_or_default()
}

/// Why a name can't be used, None = fine.
pub fn name_problem(name: &str) -> Option<&'static str> {
    let n = name.trim();
    let base = n.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let device = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4 && (base.starts_with("COM") || base.starts_with("LPT")) && base.as_bytes()[3].is_ascii_digit() && base.as_bytes()[3] != b'0');
    if n.is_empty() {
        Some("Enter a name")
    } else if n.chars().any(|c| c < ' ' || "\\/:*?\"<>|".contains(c)) {
        Some("A name can't contain \\ / : * ? \" < > |")
    } else if n.ends_with('.') || device || n.chars().count() > 200 {
        Some("Windows doesn't allow this name")
    } else {
        None
    }
}

/// Rename and keep the file type. Never replaces another file.
pub fn rename(path: &Path, name: &str) -> Result<PathBuf, &'static str> {
    if let Some(p) = name_problem(name) {
        return Err(p);
    }
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let to = path.with_file_name(format!("{}{ext}", name.trim()));
    if to == path {
        return Ok(to);
    }
    // Only upper and lower case changed: the "other" file is this one.
    let same = to.to_string_lossy().to_lowercase() == path.to_string_lossy().to_lowercase();
    if to.exists() && !same {
        return Err("There is already a recording with this name");
    }
    std::fs::rename(path, &to).map(|()| to).map_err(|_| "The recording could not be renamed")
}

/// `0:07`, `12:30`, `1:02:03`.
pub fn time_text(seconds: f64) -> String {
    let s = if seconds.is_finite() { seconds.max(0.0) as u64 } else { 0 };
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// Fit a picture of any length into `n` bars; each shows its loudest moment.
pub fn fit(bars: &[f32], n: usize) -> Vec<f32> {
    if bars.is_empty() || n == 0 {
        return vec![0.0; n];
    }
    (0..n)
        .map(|i| {
            let a = i * bars.len() / n;
            let b = ((i + 1) * bars.len() / n).max(a + 1).min(bars.len());
            bars[a.min(bars.len() - 1)..b].iter().copied().fold(0.0, f32::max)
        })
        .collect()
}

fn markers_path(audio: &Path) -> PathBuf {
    let mut os = audio.as_os_str().to_os_string();
    os.push(".markers");
    PathBuf::from(os)
}

/// Load persisted timestamp markers (in seconds, sorted ascending) for a recording.
pub fn load_markers(audio: &Path) -> Vec<f64> {
    let Ok(txt) = std::fs::read_to_string(markers_path(audio)) else {
        return Vec::new();
    };
    let mut out: Vec<f64> = txt
        .lines()
        .filter_map(|l| l.trim().parse::<f64>().ok())
        .filter(|t| t.is_finite() && *t >= 0.0)
        .collect();
    out.sort_by(|a, b| a.total_cmp(b));
    out
}

/// Persist timestamp markers for a recording (removes sidecar when empty).
pub fn save_markers(audio: &Path, markers: &[f64]) {
    let p = markers_path(audio);
    if markers.is_empty() {
        let _ = std::fs::remove_file(p);
        return;
    }
    let mut sorted = markers.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let body: String = sorted.iter().map(|t| format!("{t:.3}\n")).collect();
    aether_core::save::keep(&p, body);
}

/// Create a free sibling file path like `Recording (Trimmed).m4a` or `Recording.wav`.
pub fn derived_name(src: &Path, suffix: &str, ext: &str) -> PathBuf {
    let dir = src.parent().unwrap_or_else(|| Path::new("."));
    let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Recording".into());
    for n in 1u32.. {
        let cand = if n == 1 {
            if suffix.is_empty() {
                dir.join(format!("{stem}.{ext}"))
            } else {
                dir.join(format!("{stem} ({suffix}).{ext}"))
            }
        } else if suffix.is_empty() {
            dir.join(format!("{stem} ({n}).{ext}"))
        } else {
            dir.join(format!("{stem} ({suffix} {n}).{ext}"))
        };
        if !cand.exists() {
            return cand;
        }
    }
    dir.join(format!("{stem}.{ext}"))
}
