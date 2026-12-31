//! Workspaces: saved looks of the desktop. AetherRS Settings switches them.

use aether_core::few::SortFew;

/// Workspace names stored as `workspaces/*.aethertheme` (mirrors `spaces::names()` without pulling `aether_settings::model`).
pub(crate) fn workspace_names() -> Vec<String> {
    let dir = crate::log::exe_dir().join("workspaces");
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("aethertheme")))
        .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
        .take(12)
        .collect();
    v.sort_few_by_key(|n| n.to_lowercase());
    v
}

/// Switch workspace asynchronously via `aethersettings.exe` (`None` = next workspace).
pub(crate) fn switch_workspace_async(name: Option<&str>) {
    use std::os::windows::process::CommandExt;
    let exe = crate::log::exe_dir().join("aethersettings.exe");
    if !exe.is_file() {
        return;
    }
    let mut cmd = std::process::Command::new(exe);
    match name {
        Some(n) => {
            cmd.args(["--bg-space", n]);
        }
        None => {
            cmd.arg("--bg-space-next");
        }
    }
    aether_core::save::noted("the change of the workspace", cmd.creation_flags(0x0800_0000).spawn());
}
