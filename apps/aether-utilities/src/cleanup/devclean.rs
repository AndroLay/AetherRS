//! Context-validated Developer Cleanup for AetherRS Disk Cleanup.
//!
//! Never assumes a folder named `build`, `dist`, `bin`, or `obj` is safe to delete on its own:
//! every candidate is validated against its parent project marker (`Cargo.toml`, `package.json`,
//! `*.csproj`, `build.gradle`, `pyproject.toml`, etc.) and checked for recent activity so active
//! projects are clearly flagged and never auto-checked.

use aether_core::few::SortFew;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::scan::CleanReport;
use super::walk;

#[derive(Clone, Debug)]
pub struct DevTarget {
    pub path: PathBuf,
    pub project: String,
    pub ecosystem: &'static str,
    pub kind_label: &'static str,
    pub bytes: u64,
    pub files: u64,
    pub age_days: u64,
    /// True when the parent project was touched within the last 7 days or holds a live lock file.
    pub active_project: bool,
    pub checked: bool,
}

const MAX_DEPTH: usize = 5;
const ACTIVE_DAYS: u64 = 7;

/// Common roots where developers keep repositories when no custom folder is picked.
pub fn default_dev_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut add = |p: PathBuf| {
        if p.is_dir() && !out.iter().any(|x: &PathBuf| x.eq_ignore_ascii_case(&p)) {
            out.push(p);
        }
    };
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        for sub in [
            "Projects",
            "Developer",
            "Dev",
            "Code",
            "src",
            "repos",
            r"source\repos",
            "workspace",
            "Documents",
            "Desktop",
        ] {
            add(home.join(sub));
        }
    }
    for drv in aether_index::live::fixed_drive_letters() {
        for sub in ["Developer", "Projects", "Dev", "Code", "Repos", "Work", "src"] {
            add(PathBuf::from(format!("{drv}:\\{sub}")));
        }
    }
    out
}

trait PathEqIgnoreCase {
    fn eq_ignore_ascii_case(&self, other: &Path) -> bool;
}
impl PathEqIgnoreCase for PathBuf {
    fn eq_ignore_ascii_case(&self, other: &Path) -> bool {
        self.to_string_lossy().eq_ignore_ascii_case(&other.to_string_lossy())
    }
}

fn has_sibling_ext(parent: &Path, exts: &[&str]) -> bool {
    let Ok(rd) = std::fs::read_dir(parent) else { return false };
    for e in rd.flatten().take(128) {
        if let Some(ext) = e.path().extension().and_then(|s| s.to_str()) {
            if exts.iter().any(|want| ext.eq_ignore_ascii_case(want)) {
                return true;
            }
        }
    }
    false
}

/// Validate whether `dir` (inside `parent`) is a known rebuildable developer build/cache directory.
fn classify_candidate(parent: &Path, name: &str, dir: &Path) -> Option<(&'static str, &'static str)> {
    let low = name.to_ascii_lowercase();
    match low.as_str() {
        "target" => {
            if parent.join("Cargo.toml").is_file() {
                Some(("Rust", "Cargo build artifacts"))
            } else if parent.join("pom.xml").is_file() {
                Some(("Java / Maven", "Maven build output"))
            } else {
                None
            }
        }
        "node_modules" => {
            if parent.join("package.json").is_file() {
                Some(("Node.js", "Installed npm dependencies"))
            } else {
                None
            }
        }
        ".next" | ".nuxt" | ".svelte-kit" | ".vite" | ".parcel-cache" | ".turbo" => {
            if parent.join("package.json").is_file() {
                Some(("Web / JS", "Framework build cache"))
            } else {
                None
            }
        }
        "dist" | "out" => {
            if parent.join("package.json").is_file() && (parent.join("src").is_dir() || parent.join("tsconfig.json").is_file()) {
                Some(("Web / JS", "Bundled build output"))
            } else {
                None
            }
        }
        "bin" | "obj" => {
            if has_sibling_ext(parent, &["csproj", "fsproj", "vbproj"]) {
                Some((".NET", "MSBuild intermediate/output"))
            } else {
                None
            }
        }
        ".gradle" => {
            if parent.join("build.gradle").is_file() || parent.join("build.gradle.kts").is_file() || parent.join("settings.gradle").is_file() || parent.join("settings.gradle.kts").is_file() {
                Some(("Gradle", "Gradle project cache"))
            } else {
                None
            }
        }
        "build" => {
            if parent.join("build.gradle").is_file() || parent.join("build.gradle.kts").is_file() {
                Some(("Gradle", "Gradle build output"))
            } else if parent.join("CMakeLists.txt").is_file() && dir.join("CMakeCache.txt").is_file() {
                Some(("CMake", "CMake build output"))
            } else if parent.join("pubspec.yaml").is_file() {
                Some(("Flutter / Dart", "Flutter build output"))
            } else {
                None
            }
        }
        "__pycache__" | ".pytest_cache" | ".mypy_cache" | ".ruff_cache" => {
            if parent.join("pyproject.toml").is_file()
                || parent.join("requirements.txt").is_file()
                || has_sibling_ext(parent, &["py"])
            {
                Some(("Python", "Python bytecode / lint cache"))
            } else {
                None
            }
        }
        ".venv" | "venv" => {
            if dir.join("pyvenv.cfg").is_file()
                && (parent.join("pyproject.toml").is_file() || parent.join("requirements.txt").is_file())
            {
                Some(("Python", "Virtual environment"))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Check the newest modification timestamp of key project files and lock markers to determine
/// whether the project is currently active.
fn project_activity(parent: &Path, target: &Path) -> (u64, bool) {
    let now = SystemTime::now();
    let mut newest: Option<SystemTime> = std::fs::metadata(target).and_then(|m| m.modified()).ok();
    let mut bump = |p: &Path| {
        if let Ok(t) = std::fs::metadata(p).and_then(|m| m.modified()) {
            if newest.is_none_or(|n| t > n) {
                newest = Some(t);
            }
        }
    };
    for marker in [
        "Cargo.toml",
        "Cargo.lock",
        "package.json",
        "package-lock.json",
        "pnpm-lock.yaml",
        "yarn.lock",
        "pyproject.toml",
        "build.gradle",
        "build.gradle.kts",
        ".git/index",
        ".git/HEAD",
    ] {
        bump(&parent.join(marker));
    }
    // Check for active Cargo lock file inside `target/.cargo-lock` (very recent write = build active).
    let active_lock = target.join(".cargo-lock").is_file()
        && std::fs::metadata(target.join(".cargo-lock"))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|d| d < Duration::from_secs(3600));

    let age_days = newest
        .and_then(|t| now.duration_since(t).ok())
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(999);
    (age_days, active_lock || age_days < ACTIVE_DAYS)
}

fn should_skip_walk(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    matches!(
        low.as_str(),
        ".git"
            | ".hg"
            | ".svn"
            | "$recycle.bin"
            | "system volume information"
            | "windows"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "appdata"
    )
}

/// Scan `roots` (or `default_dev_roots()` when empty) for context-validated rebuildable developer targets.
pub fn scan_dev_targets(custom_root: Option<&Path>) -> Vec<DevTarget> {
    let roots = match custom_root {
        Some(r) if r.is_dir() => vec![r.to_path_buf()],
        _ => default_dev_roots(),
    };
    let mut candidates: Vec<(PathBuf, PathBuf, &'static str, &'static str)> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = roots.into_iter().map(|r| (r, 0)).collect();
    let mut visited_count = 0usize;

    while let Some((dir, depth)) = stack.pop() {
        if depth > MAX_DEPTH || visited_count > 12_000 {
            continue;
        }
        visited_count += 1;
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            let Ok(ft) = ent.file_type() else { continue };
            if !ft.is_dir() || ft.is_symlink() {
                continue;
            }
            let name = ent.file_name().to_string_lossy().into_owned();
            if should_skip_walk(&name) {
                continue;
            }
            let child = ent.path();
            if let Some((eco, kind_label)) = classify_candidate(&dir, &name, &child) {
                if !candidates.iter().any(|c| c.0.eq_ignore_ascii_case(&child)) {
                    candidates.push((child, dir.clone(), eco, kind_label));
                }
                // Do not recurse into matched artifact directories (e.g. nested node_modules inside node_modules).
                continue;
            }
            if depth + 1 <= MAX_DEPTH {
                stack.push((child, depth + 1));
            }
        }
    }

    if candidates.is_empty() {
        return Vec::new();
    }

    let paths: Vec<PathBuf> = candidates.iter().map(|c| c.0.clone()).collect();
    let sums = walk::sizes(&paths, &|_, _| true);
    let mut out = Vec::new();
    for ((path, parent, ecosystem, kind_label), (bytes, files)) in candidates.into_iter().zip(sums) {
        if bytes < 128 * 1024 {
            continue;
        }
        let project = parent
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| parent.to_string_lossy().into_owned());
        let (age_days, active_project) = project_activity(&parent, &path);
        out.push(DevTarget {
            path,
            project,
            ecosystem,
            kind_label,
            bytes,
            files,
            age_days,
            active_project,
            // Never auto-check developer targets; user selects explicitly or clicks "Select stale (>14d)".
            checked: false,
        });
    }
    out.sort_few_by(|a, b| b.bytes.cmp(&a.bytes));
    out
}

/// Remove checked developer artifact folders (never touches parent project source files).
pub fn clean_dev_targets(targets: &[DevTarget], dry_run: bool) -> CleanReport {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    let mut rep = CleanReport { dry_run, ..Default::default() };
    for t in targets.iter().filter(|x| x.checked) {
        if std::fs::symlink_metadata(&t.path)
            .is_ok_and(|m| m.file_type().is_symlink() || (m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0)
        {
            rep.skipped_files += 1;
            continue;
        }
        if dry_run {
            rep.freed_bytes += t.bytes;
            rep.deleted_files += t.files;
            continue;
        }
        // Double-check parent still validates before deleting.
        let still_valid = t
            .path
            .parent()
            .zip(t.path.file_name().and_then(|n| n.to_str()))
            .is_some_and(|(p, n)| classify_candidate(p, n, &t.path).is_some());
        if !still_valid {
            rep.skipped_files += 1;
            continue;
        }
        let (before_b, before_f) = walk::sizes(std::slice::from_ref(&t.path), &|_, _| true)
            .into_iter()
            .next()
            .unwrap_or((t.bytes, t.files));
        if std::fs::remove_dir_all(&t.path).is_ok() {
            rep.freed_bytes += before_b;
            rep.deleted_files += before_f.max(1);
        } else {
            // Partial cleanup: recount what remains so freed space is strictly accurate.
            let (after_b, after_f) = walk::sizes(std::slice::from_ref(&t.path), &|_, _| true)
                .into_iter()
                .next()
                .unwrap_or((0, 0));
            rep.freed_bytes += before_b.saturating_sub(after_b);
            rep.deleted_files += before_f.saturating_sub(after_f);
            rep.skipped_files += after_f.max(1);
        }
    }
    rep
}
