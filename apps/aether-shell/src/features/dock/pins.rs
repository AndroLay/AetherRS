//! Pinning programs to the taskbar and to Start.

use aether_shell_rt::bar::MAXAPPS;
use aether_shell_rt::icons::icon_free;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::{APPS, App, resolve_entry, save_apps};

/// The app in `APPS` with the same identity as `s`. With an AUMID that has to match (case ignored); without one, exe
/// and launch have to match on an app that has no AUMID either.
pub(crate) fn app_index_by_identity(s: &App) -> Option<usize> {
    let apps = APPS.borrow();
    apps.iter().position(|a| {
        if !s.aumid.is_empty() {
            a.aumid.eq_ignore_ascii_case(&s.aumid)
        } else {
            a.aumid.is_empty() && a.exe == s.exe && a.launch == s.launch
        }
    })
}

/// Pins an app to the bar or unpins it. An unpinned app without windows and without a place in Start is removed from
/// the list. Pinning moves it to the end with `pin = 1`.
pub fn toggle_pin(s: &App) {
    let Some(i) = app_index_by_identity(s) else {
        return;
    };
    {
        let mut apps = APPS.borrow_mut();
        if apps[i].pin >= 0 {
            apps[i].pin = -1;
            if apps[i].wins.is_empty() && apps[i].spin == 0 {
                let mut gone = apps.remove(i);
                icon_free(&mut gone.icon);
            }
        } else {
            if apps[i].launch.is_empty() {
                return;
            }
            let a = apps.remove(i);
            apps.push(a);
            let last = apps.len() - 1;
            apps[last].pin = 1;
        }
    }
    save_apps();
    crate::shell::hooks::start_lists_changed(false);
    super::place::relayout();
}

/// The identity in apps.txt for a parsing name from Start (`shell:AppsFolder\<AUMID>` -> AUMID; a path stays a path).
pub fn ident_from_parsing(parsing: &str) -> String {
    let p = parsing.trim();
    let low = p.to_ascii_lowercase();
    if low.starts_with("shell:appsfolder\\") {
        p["shell:AppsFolder\\".len()..].to_string()
    } else {
        p.to_string()
    }
}

/// The `APPS` index for an identity in apps.txt (AUMID, or launch/exe path), case ignored.
pub fn app_index_by_ident(ident: &str) -> Option<usize> {
    if ident.is_empty() {
        return None;
    }
    let is_path = ident.contains('\\') || ident.contains('/');
    APPS.borrow().iter().position(|a| {
        if is_path {
            a.aumid.is_empty() && (a.launch.eq_ignore_ascii_case(ident) || a.exe.eq_ignore_ascii_case(ident))
        } else {
            a.aumid.eq_ignore_ascii_case(ident)
        }
    })
}

/// (pinned to Start, pinned to the taskbar) for an identity in apps.txt.
pub fn ident_pin_state(ident: &str) -> (bool, bool) {
    match app_index_by_ident(ident) {
        Some(i) => APPS.borrow().get(i).map_or((false, false), |a| (a.spin > 0, a.pin >= 0)),
        None => (false, false),
    }
}

/// Pins to Start or unpins. An app that isn't in `APPS` yet is made with `resolve_entry`. An unpinned app without
/// windows and without a taskbar pin is removed, as in `toggle_pin`.
pub fn start_pin_toggle_ident(ident: &str) {
    let idx = app_index_by_ident(ident);
    {
        let mut apps = APPS.borrow_mut();
        let top = apps.iter().map(|a| a.spin).fold(0, i32::max);
        match idx {
            Some(i) if apps[i].spin > 0 => {
                let k = apps[i].spin;
                apps[i].spin = 0;
                for a in apps.iter_mut() {
                    if a.spin > k {
                        a.spin -= 1;
                    }
                }
                if apps[i].pin < 0 && apps[i].wins.is_empty() {
                    let mut gone = apps.remove(i);
                    icon_free(&mut gone.icon);
                }
            }
            Some(i) => apps[i].spin = top + 1,
            None => {
                if apps.len() >= MAXAPPS as usize {
                    drop(apps);
                    return no_room();
                }
                drop(apps);
                let Some(mut a) = resolve_entry(ident) else {
                    log(&format!("start: pinning failed, unknown identity: {ident}"));
                    return;
                };
                a.spin = top + 1;
                a.pin = -1;
                APPS.borrow_mut().push(a);
            }
        }
    }
    save_apps();
    crate::shell::hooks::start_lists_changed(true);
    super::place::relayout();
}

fn no_room() {
    crate::shell::toast::hk_toast("There is no room for more pinned apps. Unpin one first", 0xE7BA);
}

/// Pins to the taskbar or unpins, by identity (Start's menu).
pub fn taskbar_pin_toggle_ident(ident: &str) {
    if let Some(i) = app_index_by_ident(ident) {
        let snap = {
            let apps = APPS.borrow();
            let a = &apps[i];
            App { aumid: a.aumid.clone(), exe: a.exe.clone(), launch: a.launch.clone(), ..Default::default() }
        };
        toggle_pin(&snap);
        return;
    }
    if APPS.borrow().len() >= MAXAPPS as usize {
        return no_room();
    }
    let Some(mut a) = resolve_entry(ident) else {
        log(&format!("taskbar: pinning failed, unknown identity: {ident}"));
        return;
    };
    if a.launch.is_empty() {
        return;
    }
    a.pin = 1;
    APPS.borrow_mut().push(a);
    save_apps();
    crate::shell::hooks::start_lists_changed(true);
    super::place::relayout();
}
