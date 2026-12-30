//! Saving all settings in one file, and reading them back.

use std::path::{Path, PathBuf};


use crate::aether_settings::model::store::{install_dir, notify_shell};

pub(crate) fn backup_file_path() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|u| PathBuf::from(u).join("Desktop").join("AetherRS-Backup.aether"))
        .unwrap_or_else(|| install_dir().join("AetherRS-Backup.aether"))
}

const BACKUP_FILES: &[&str] = &[
    "settings.ini",
    "widgets.ini",
    "file-tags.ini",
    "start-links.ini",
    "files-session.txt",
];

/// The apps of this PC as `updates::bundle` writes them. Never a file of AetherRS.
const APP_LIST: &str = "apps.txt";
/// Before the name of a theme, and of a theme with icons; the second is written in base64.
const THEME: &str = "themes/";
const PACK: &str = "packs/";
/// How a workspace looks. The programs it opens stay out: a file must not bring something that is started later.
const SPACE: &str = "workspaces/";
/// Themes with pictures can be large; what does not fit is left out, and said.
const MOST_THEMES: usize = 60 << 20;

/// First without the list of apps, so that there is a file even when the window is closed; then again with it.
pub(crate) fn export_aether_backup(dir: PathBuf) -> String {
    let (bundle, count, left_out) = bundle_of(&dir);
    if count == 0 {
        return "No configuration files found to export.".into();
    }
    let out = backup_file_path();
    if let Err(e) = std::fs::write(&out, &bundle) {
        return format!("Failed to write backup: {e}");
    }
    crate::updates::bundle::beside(move || {
        let Some(apps) = crate::updates::bundle::written() else {
            return ("Your settings and themes are saved. The list of your apps could not be read".into(), false);
        };
        let mut all = bundle;
        add_part(&mut all, APP_LIST, &apps);
        let new = out.with_extension("aether.new");
        if std::fs::write(&new, all).and_then(|()| std::fs::rename(&new, &out)).is_err() {
            return ("Your settings and themes are saved. The list of your apps could not be written".into(), false);
        }
        match left_out {
            0 => ("Saved on the desktop: your settings, themes, and the list of your apps".into(), true),
            n => (format!("Saved on the desktop. Themes too large for the file: {n}"), true),
        }
    });
    "Saving. Your apps are listed too, that takes a moment".into()
}

fn add_part(bundle: &mut String, name: &str, text: &str) {
    bundle.push_str(&format!("===FILE:{name}:{}===\n", text.len()));
    bundle.push_str(text);
    if !text.ends_with('\n') {
        bundle.push('\n');
    }
}

/// The backup without the apps, how many parts it has, and how many themes were left out.
fn bundle_of(dir: &Path) -> (String, usize, usize) {
    let mut bundle = String::from("AETHER_BACKUP_V1\n");
    let (mut count, mut left_out, mut room) = (0, 0, MOST_THEMES);
    for name in BACKUP_FILES {
        if let Ok(text) = std::fs::read_to_string(dir.join(name)) {
            add_part(&mut bundle, name, &text);
            count += 1;
        }
    }
    let start_pic_path = dir.join(crate::aether_settings::model::start_pic::FILE);
    if let Ok(meta) = std::fs::metadata(&start_pic_path) {
        if meta.len() > 0 && meta.len() <= 2 * 1024 * 1024 {
            if let Ok(bytes) = std::fs::read(&start_pic_path) {
                let b64 = crate::aether_settings::model::win_bg::base64_encode(&bytes);
                add_part(&mut bundle, "start-button.png.b64", &b64);
                count += 1;
            }
        }
    }
    let themes = crate::aether_settings::model::themes::folder();
    for (sub, before, ends) in [(themes.clone(), THEME, crate::aether_settings::model::themes::EXTENSION), (crate::aether_settings::model::spaces::folder(), SPACE, crate::aether_settings::model::themes::EXTENSION), (themes.join(".packs"), PACK, crate::themepack::EXTENSION)] {
        for e in std::fs::read_dir(sub).into_iter().flatten().flatten() {
            let (p, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            let own = p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ends)) && part_ok(&format!("{before}{name}"));
            if !own {
                continue;
            }
            let size = e.metadata().map_or(0, |m| m.len() as usize);
            if size > room {
                left_out += 1;
                continue;
            }
            let text = if before == PACK { std::fs::read(&p).ok().map(|b| crate::aether_settings::model::win_bg::base64_encode(&b)) } else { std::fs::read_to_string(&p).ok() };
            if let Some(t) = text {
                room -= size;
                add_part(&mut bundle, &format!("{before}{name}"), &t);
                count += 1;
            }
        }
    }
    (bundle, count, left_out)
}

/// A part a backup may have. A theme is only a name, never a way to another folder.
fn part_ok(name: &str) -> bool {
    let theme = |n: &str, ends: &str| {
        let stem = n.len().checked_sub(ends.len() + 1).filter(|&at| n.is_char_boundary(at) && n[at..].eq_ignore_ascii_case(&format!(".{ends}"))).map(|at| &n[..at]);
        stem.is_some_and(|s| !s.is_empty() && crate::aether_settings::model::themes::file_name(s) == s)
    };
    BACKUP_FILES.contains(&name)
        || name == APP_LIST
        || name == "start-button.png.b64"
        || name.strip_prefix(THEME).is_some_and(|n| theme(n, crate::aether_settings::model::themes::EXTENSION))
        || name.strip_prefix(SPACE).is_some_and(|n| theme(n, crate::aether_settings::model::themes::EXTENSION))
        || name.strip_prefix(PACK).is_some_and(|n| theme(n, crate::themepack::EXTENSION))
}

/// The list of apps in the backup at `p`.
pub fn apps_in_backup(p: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(p).ok()?;
    read_backup(&raw)?.into_iter().find(|f| f.0 == APP_LIST).map(|f| f.1.to_string())
}

/// The backup on the desktop, or the one the user points at.
pub fn choose_backup(owner: windows::Win32::Foundation::HWND) -> Option<PathBuf> {
    let usual = backup_file_path();
    if usual.is_file() { Some(usual) } else { aether_shell_core::media::img::open_file_dialog(owner, "AetherRS backup", "*.aether") }
}

/// The files in a backup. Nothing is given back when any part of it is not as it should be.
fn read_backup(raw: &str) -> Option<Vec<(&str, &str)>> {
    let mut rest = raw.strip_prefix("AETHER_BACKUP_V1\n")?;
    let mut out = Vec::new();
    while !rest.trim().is_empty() {
        let (head, body) = rest.split_once("===\n")?;
        let (name, len) = head.strip_prefix("===FILE:")?.rsplit_once(':')?;
        let text = body.get(..len.parse().ok()?)?;
        if !part_ok(name) || text.contains('\0') || out.iter().any(|(n, _)| *n == name) {
            return None;
        }
        out.push((name, text));
        rest = &body[text.len()..];
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    (!out.is_empty()).then_some(out)
}

/// Themes of a backup come beside those that are here; one with the same name stays as it is.
fn bring_themes(all: &[(&str, &str)]) {
    let to = crate::aether_settings::model::themes::folder();
    for (name, text) in all {
        let place = name.strip_prefix(THEME).map(|n| (&to, n));
        let spaces = crate::aether_settings::model::spaces::folder();
        if let Some((dir, n)) = place.or_else(|| name.strip_prefix(SPACE).map(|n| (&spaces, n))) {
            let p = dir.join(n);
            if !p.exists() && crate::aether_settings::model::themes::read(text).is_some() {
                let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&p, text));
            }
        } else if let Some(n) = name.strip_prefix(PACK) {
            let own = to.join(Path::new(n).file_stem().unwrap_or_default());
            let kept = to.join(".packs").join(n);
            let bytes = aether_core::base64::decode(text).ok().filter(|_| !own.exists());
            // Read and checked like a pack somebody gives away.
            if let Some((b, pack)) = bytes.and_then(|b| crate::themepack::read(&b).ok().map(|p| (b, p))) {
                let _ = std::fs::create_dir_all(to.join(".packs")).and_then(|()| std::fs::write(&kept, &b));
                let _ = crate::themepack::install(&pack, &own);
            }
        }
    }
}

pub(crate) fn import_aether_backup(dir: &Path) -> String {
    let Some(src) = choose_backup(windows::Win32::Foundation::HWND::default()) else { return String::new() };
    let Ok(raw) = std::fs::read_to_string(&src) else {
        return format!("Backup file not found at {}", src.display());
    };
    let Some(all) = read_backup(&raw) else { return "This backup is damaged. Nothing was changed.".into() };
    let files: Vec<_> = all.iter().copied().filter(|f| BACKUP_FILES.contains(&f.0)).collect();
    // What is there now is kept, and comes back when something can't be written.
    let kept = dir.join("backup").join("settings-before-restore");
    let _ = std::fs::remove_dir_all(&kept);
    if std::fs::create_dir_all(&kept).is_err() {
        return "The settings of today could not be saved first. Nothing was changed.".into();
    }
    for (name, _) in &files {
        let now = dir.join(name);
        if now.exists() && std::fs::copy(&now, kept.join(name)).is_err() {
            return "The settings of today could not be saved first. Nothing was changed.".into();
        }
    }
    let put = |name: &str, text: &str| {
        let new = dir.join(format!("{name}.new"));
        std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, dir.join(name)))
    };
    for (i, (name, text)) in files.iter().enumerate() {
        if put(name, text).is_err() {
            for (n, _) in &files[..i] {
                if std::fs::copy(kept.join(n), dir.join(n)).is_err() {
                    let _ = std::fs::remove_file(dir.join(n));
                }
            }
            return "The settings could not be written. Everything is as it was.".into();
        }
    }
    bring_themes(&all);
    if let Some((_, b64)) = all.iter().find(|f| f.0 == "start-button.png.b64") {
        if let Some(bytes) = aether_core::base64::decode(b64).ok() {
            const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
            if bytes.len() <= 2 * 1024 * 1024 && bytes.starts_with(PNG_MAGIC) {
                let dst = dir.join(crate::aether_settings::model::start_pic::FILE);
                let tmp = dst.with_extension("new");
                if std::fs::write(&tmp, &bytes).and_then(|()| std::fs::rename(&tmp, &dst)).is_err() {
                    let _ = std::fs::remove_file(&tmp);
                }
            }
        }
    }
    let more = all.iter().find(|f| f.0 == APP_LIST).is_some_and(|f| !crate::updates::bundle::take_over(f.1).is_empty());
    notify_shell();
    if more {
        return "Restored. The apps of your old PC are under Set up AetherRS".into();
    }
    format!("Restored {} config files from {} (reloaded)", files.len(), src.display())
}

#[cfg(test)]
mod backup_tests {
    #[test]
    fn a_damaged_backup_changes_nothing() {
        let good = "AETHER_BACKUP_V1\n===FILE:settings.ini:9===\ntheme=\u{e9}\n\n===FILE:widgets.ini:2===\nab\n";
        assert_eq!(crate::aether_settings::model::backup::read_backup(good).unwrap(), [("settings.ini", "theme=\u{e9}\n"), ("widgets.ini", "ab")]);
        for bad in ["", "AETHER_BACKUP_V1\n", "AETHER_BACKUP_V1\n===FILE:settings.ini:900===\nab\n", "AETHER_BACKUP_V1\n===FILE:..\\x.exe:2===\nab\n", "AETHER_BACKUP_V1\n===FILE:settings.ini:7===\ntheme=\u{e9}\n"] {
            assert!(crate::aether_settings::model::backup::read_backup(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_theme_in_a_backup_stays_in_its_folder() {
        for ok in ["apps.txt", "themes/Paper.aethertheme", "packs/My look.aetherpack"] {
            assert!(crate::aether_settings::model::backup::part_ok(ok), "{ok}");
        }
        for bad in ["themes/../x.aethertheme", "themes/a\\b.aethertheme", "themes/.aethertheme", "packs/x.exe", "x.aethertheme", "themes/a.aethertheme/b"] {
            assert!(!crate::aether_settings::model::backup::part_ok(bad), "{bad}");
        }
        for b in [&b""[..], b"a", b"ab", b"abc", b"abcd"] {
            assert_eq!(aether_core::base64::decode(&crate::aether_settings::model::win_bg::base64_encode(b)).unwrap(), b);
        }
    }
}
