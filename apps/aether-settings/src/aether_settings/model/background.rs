//! What `aethersettings.exe` does for the shell without a window, so that none of it has to be in the shell.

use crate::aether_settings::model::store::{notify_shell, Store};

/// Headless background helper commands run by `aethersettings.exe` on behalf of `aethershell.exe`,
/// keeping the Settings schema, theme engine, workspace manager, and update client out of `aethershell.exe`.
pub fn run_bg_command() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first()?.as_str();
    if let Some(new) = first.strip_prefix(crate::updates::news::ARG) {
        crate::updates::news::show(new);
        return Some(0);
    }
    match first {
        "--bg-auto-update" => {
            // On unless it was switched off.
            let on = Store::new().get("shell", "autoupdate").and_then(|v| v.trim().parse::<i32>().ok()).is_none_or(|n| n != 0);
            if on {
                crate::updates::aetherrs::update_in_background();
            }
            Some(0)
        }
        "--bg-setup-if-new" => {
            crate::aether_settings::model::setup::open_if_new();
            Some(0)
        }
        "--bg-app-updates" => {
            if let Some((title, body)) = crate::updates::reminder::check_reminder_once() {
                let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
                crate::reg::set_string(
                    crate::reg::OUR_KEY,
                    "PendingAppUpdateNotice",
                    &format!("{}\t{}", clean(&title), clean(&body)),
                );
            }
            Some(0)
        }
        "--bg-theme" => {
            let name = args.get(1).map(String::as_str).unwrap_or("");
            let ok = !name.is_empty() && crate::aether_settings::model::themes::use_named(&Store::new(), name);
            Some(if ok { 0 } else { 1 })
        }
        "--bg-look" => {
            let name = args.get(1).map(String::as_str).unwrap_or("");
            Some(match crate::aether_settings::model::themes::try_included(&Store::new(), name) {
                Some(Ok(())) => 0,
                Some(Err(_)) => 1,
                None => 2,
            })
        }
        "--bg-theme-back" => {
            let ok = crate::aether_settings::model::themes::go_back(&Store::new());
            Some(if ok { 0 } else { 1 })
        }
        "--bg-space" | "--bg-space-next" => {
            let store = Store::new();
            let r = if first == "--bg-space" {
                let name = args.get(1).map(String::as_str).unwrap_or("");
                crate::aether_settings::model::spaces::go(&store, name)
            } else {
                crate::aether_settings::model::spaces::next(&store).unwrap_or_else(|| Err("Add workspaces in Settings first".into()))
            };
            let msg = r.unwrap_or_else(|e| e);
            if !msg.is_empty() {
                crate::reg::set_string(crate::reg::OUR_KEY, "SpaceSaid", &msg);
            }
            notify_shell();
            Some(0)
        }
        _ => None,
    }
}
