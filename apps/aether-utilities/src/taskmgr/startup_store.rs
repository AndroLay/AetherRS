//! Startup tasks of apps from the Store (and other packaged apps). Windows keeps their switch in the registry, one key per
//! task below the app's family name, and the rest (program, name, publisher) in the package's `AppxManifest.xml`.

use super::startup::Entry;
use aether_core::reg;

const DATA: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
const PACKAGES: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
/// Shown under "Location".
pub const SOURCE: &str = "Store app";

/// What the manifest says about one startup task.
#[derive(Debug, PartialEq, Default)]
struct Task {
    /// Program, relative to the package's folder.
    exe: String,
    /// `Id` of the application the task belongs to.
    app: String,
    /// Name of the task, or a reference to a text (`ms-resource:`).
    name: String,
}

/// `name_version_arch_resource_hash` -> `name_hash`.
fn family_of(full: &str) -> Option<String> {
    let name = full.split('_').next()?;
    let hash = full.rsplit('_').next()?;
    (full.split('_').count() == 5).then(|| format!("{name}_{hash}"))
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        if !tag[..at].ends_with(|c: char| c.is_whitespace()) {
            continue;
        }
        let Some(rest) = tag[from..].trim_start().strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        return rest[1..].split(quote).next().map(plain);
    }
    None
}

/// The five characters XML writes as names.
fn plain(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The start tag that begins at `at`.
fn tag_at(text: &str, at: usize) -> &str {
    &text[at..text[at..].find('>').map_or(text.len(), |e| at + e)]
}

/// The task `id` in a manifest. Tasks of a version before stay in the registry; they are not in here any more.
fn task_in(text: &str, id: &str) -> Option<Task> {
    let mut from = 0;
    while let Some(i) = text[from..].find("StartupTask") {
        let at = from + i;
        from = at + "StartupTask".len();
        let tag = tag_at(text, at);
        if !attr(tag, "TaskId").is_some_and(|t| t.eq_ignore_ascii_case(id)) {
            continue;
        }
        let app = text[..at].rfind("<Application ").or_else(|| text[..at].rfind("<Application\r")).or_else(|| text[..at].rfind("<Application\n"));
        let app = app.map_or("", |p| tag_at(text, p));
        let ext = text[..at].rfind("Extension").map_or("", |p| tag_at(text, p));
        return Some(Task {
            exe: attr(ext, "Executable").or_else(|| attr(app, "Executable")).unwrap_or_default(),
            app: attr(app, "Id").unwrap_or_default(),
            name: attr(tag, "DisplayName").unwrap_or_default(),
        });
    }
    None
}

/// A text of the manifest; `ms-resource:` is looked up in the package `full`.
fn said(text: &str, full: &str) -> Option<String> {
    let Some(key) = text.strip_prefix("ms-resource:") else {
        return Some(text.trim().to_string()).filter(|t| !t.is_empty());
    };
    let package = full.split('_').next()?;
    let place = if key.starts_with("//") {
        text.to_string()
    } else if key.starts_with('/') {
        format!("ms-resource://{package}{key}")
    } else if key.contains('/') {
        format!("ms-resource://{package}/{key}")
    } else {
        format!("ms-resource://{package}/Resources/{key}")
    };
    let from = aether_core::wide::to_wide_z(&format!("@{{{full}?{place}}}"));
    let mut out = [0u16; 512];
    // SAFETY: the text ends in a zero, the buffer is a local one whose length Windows gets.
    unsafe { windows::Win32::UI::Shell::SHLoadIndirectString(aether_core::wide::pcw(&from), &mut out, None) }.ok()?;
    let n = out.iter().position(|&c| c == 0).unwrap_or(out.len());
    Some(String::from_utf16_lossy(&out[..n])).filter(|t| !t.is_empty())
}

/// Text between `<name>` and `</name>`.
fn element(text: &str, name: &str) -> Option<String> {
    let rest = text.split_once(&format!("<{name}>"))?.1;
    Some(plain(rest.split_once("</")?.0))
}

pub fn list() -> Vec<Entry> {
    let mut found: Vec<(String, Vec<(String, u32)>)> = Vec::new();
    for family in reg::subkeys(DATA) {
        let base = format!("{DATA}\\{family}");
        let tasks: Vec<_> = reg::subkeys(&base).into_iter().filter_map(|t| reg::get_dword(&format!("{base}\\{t}"), "State").map(|s| (t, s))).collect();
        if !tasks.is_empty() {
            found.push((family, tasks));
        }
    }
    if found.is_empty() {
        return Vec::new();
    }
    let packages = reg::subkeys(PACKAGES);
    let mut out = Vec::new();
    for (family, mut tasks) in found {
        // A family has more than one package: old versions, and parts that only bring a language or pictures.
        for full in packages.iter().filter(|p| family_of(p).is_some_and(|f| f.eq_ignore_ascii_case(&family))) {
            let Some(dir) = reg::get_string(&format!("{PACKAGES}\\{full}"), "PackageRootFolder") else { continue };
            let Ok(text) = std::fs::read_to_string(format!("{dir}\\AppxManifest.xml")) else { continue };
            tasks.retain(|(id, state)| {
                let Some(t) = task_in(&text, id) else { return true };
                let path = format!("{dir}\\{}", t.exe);
                let title = || element(&text, "DisplayName").and_then(|n| said(&n, full));
                let name = said(&t.name, full).or_else(title).unwrap_or_else(|| family.split('_').next().unwrap_or_default().to_string());
                let publisher = element(&text, "PublisherDisplayName").and_then(|n| said(&n, full));
                out.push(Entry {
                    key: format!("{family}\\{id}"),
                    name,
                    publisher: publisher.or_else(|| super::model::version_field(&path, "CompanyName")).unwrap_or_default(),
                    command: path.clone(),
                    path,
                    enabled: matches!(state, 2 | 4),
                    hklm: false,
                    approved: "",
                    source: SOURCE,
                    app: Some(format!("{family}!{}", t.app)),
                });
                false
            });
        }
    }
    out
}

/// The same switch as in Windows: 2 = on, 1 = switched off by the user (the app can't switch itself on again).
pub fn set_enabled(e: &Entry, on: bool) -> Result<(), String> {
    let key = format!("{DATA}\\{}", e.key);
    match reg::get_dword(&key, "State") {
        Some(3 | 4) => Err("A policy of this PC decides about this app".into()),
        Some(_) if reg::set_dword(&key, "State", if on { 2 } else { 1 }) => {
            if on {
                reg::set_dword(&key, "UserEnabledStartupOnce", 1);
            }
            Ok(())
        }
        _ => Err("Could not change this app's startup setting".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"<Applications>
      <Application Id="App" Executable="app\Main.exe" EntryPoint="Windows.FullTrustApplication">
        <uap5:Extension Category="windows.startupTask">
          <uap5:StartupTask TaskId="First" Enabled="false" DisplayName="ms-resource:name" /></uap5:Extension>
        <desktop:Extension
            Category="windows.startupTask"
            Executable="Helper.exe">
          <desktop:StartupTask TaskId="Second" DisplayName="Tom &amp; Co" /></desktop:Extension>
      </Application></Applications>"#;

    #[test]
    fn startup_tasks_of_a_manifest() {
        let task = |exe: &str, name: &str| Some(Task { exe: exe.into(), app: "App".into(), name: name.into() });
        assert_eq!(task_in(MANIFEST, "First"), task("app\\Main.exe", "ms-resource:name"));
        assert_eq!(task_in(MANIFEST, "second"), task("Helper.exe", "Tom & Co"));
        assert_eq!(task_in(MANIFEST, "OfAnOldVersion"), None);
    }

    #[test]
    fn family_from_the_full_name() {
        assert_eq!(family_of("Maker.App_1.2.3.0_x64__abc123").as_deref(), Some("Maker.App_abc123"));
        assert_eq!(family_of("Maker.App"), None);
    }
}
