//! Updates of programs: looking, installing one after the other, pausing. `apps` and `fetch` do the work.


use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SendMessageW, WM_COPYDATA};

use crate::updates::kinds::{AppUpdate, Phase, Step, Work};
use crate::updates::{apps, fetch, kinds};
use crate::updates::state::{tell, with, worker};
use crate::updates::windows_update::SEP;
use crate::updates::fetch::Stop;
use crate::updates::elevated::COPY_APP_PROGRESS;

/// Elevated helper entry point: `aethersettings.exe --install-app-updates <hwnd> <id> <winget|msstore> [scope]`.
pub fn run_install_app(args: &[String]) -> i32 {
    let window: isize = args.first().and_then(|s| s.parse().ok()).unwrap_or(0);
    let Some(id) = args.get(1).map(String::as_str).filter(|id| fetch::plain(id)) else {
        return 87; // ERROR_INVALID_PARAMETER
    };
    let store = args.get(2).is_some_and(|s| s == "msstore");
    let scope = args.get(3).map(String::as_str).unwrap_or("any");
    let send = |kind: &str, text: &str| {
        if window == 0 {
            return;
        }
        let h = HWND(window as *mut _);
        let payload = format!("{id}{SEP}{kind}{SEP}{text}");
        let u: Vec<u16> = payload.encode_utf16().collect();
        let cds = COPYDATASTRUCT {
            dwData: COPY_APP_PROGRESS,
            cbData: (u.len() * 2) as u32,
            lpData: u.as_ptr() as _,
        };
        // SAFETY: `u` and `cds` live for `SendMessageW`; closed parent is ignored safely.
        unsafe {
            if IsWindow(Some(h)).as_bool() {
                SendMessageW(h, WM_COPYDATA, None, Some(LPARAM(&cds as *const _ as isize)));
            }
        }
    };
    send("w", "Installing with administrator rights\u{2026}");
    let outcome = apps::upgrade_elevated_direct(id, store, scope, &|msg| send("w", msg));
    match outcome {
        Ok(kinds::End::Done { restart }) => {
            send("d", if restart { "1" } else { "0" });
            crate::log::log(&format!("app update (elevated): {id} succeeded (restart={restart})"));
            if restart { 3010 } else { 0 }
        }
        Ok(kinds::End::Stopped(_)) => {
            send("c", "Cancelled");
            crate::log::log(&format!("app update (elevated): {id} cancelled"));
            1223
        }
        Err(e) => {
            send("f", &e);
            crate::log::log(&format!("app update (elevated): {id} failed: {e}"));
            1
        }
    }
}

/// Look for app updates. Does nothing while a check or an update runs.
pub fn check_apps() {
    let go = with(|s| {
        let go = s.apps != Phase::Checking && !s.busy();
        if go {
            s.apps = Phase::Checking;
            s.app_list.clear();
            s.steps.clear();
        }
        go
    });
    if go {
        tell();
        worker("app-updates", || {
            let r = apps::check();
            with(|s| match r {
                Ok(v) => {
                    // What was paused before, also when Settings was closed since then, can go on.
                    s.steps = v.iter().filter_map(|a| Some((a.id.clone(), Step::Paused(Some(fetch::held(&a.id, &a.to)?))))).collect();
                    s.app_list = v;
                    s.apps = Phase::Known;
                }
                Err(e) => s.apps = Phase::Failed(e),
            });
        });
    }
}

/// Update these apps, one after the other. Apps already in work are left out.
pub fn update_apps(ids: Vec<String>) {
    let list = with(|s| {
        let open = s.open_ids();
        let list: Vec<AppUpdate> = s.app_list.iter().filter(|a| ids.contains(&a.id) && open.contains(&a.id)).cloned().collect();
        for a in &list {
            let part = match s.step(&a.id) {
                Some(Step::Paused(p)) => *p,
                _ => None,
            };
            s.set_step(&a.id, Step::Working(Work { can_pause: true, part, ..Work::from("Waiting…") }));
        }
        list
    });
    if list.is_empty() {
        return;
    }
    tell();
    worker("app-update", move || {
        let say = |id: &str, w: Work| {
            if with(|s| s.progress(id, w)) {
                tell();
            }
        };
        let end = |id: &str, out: kinds::Outcome| {
            let mut running = false;
            if let Err(e) = &out {
                crate::log::log(&format!("app update: {id}: {e}"));
                if let Some(app) = list.iter().find(|a| a.id == id) {
                    running = !apps::find_running_pids(app).is_empty();
                }
            }
            with(|s| {
                s.finish(id, &out);
                if running && !s.closable.iter().any(|c| c == id) {
                    s.closable.push(id.to_string());
                }
            });
            tell();
        };
        let waits = |id: &str| {
            let go = with(|s| s.waits(id));
            tell();
            go
        };
        apps::upgrade(&list, &apps::Hooks { begin: &|id| with(|s| s.begin(id)), wish: &|id| with(|s| s.wish(id)), waits: &waits, say, end: &end });
    });
}

/// Ask a failed app to close gracefully (WM_CLOSE, never force-killing unsaved work) and retry its update.
pub fn close_and_retry(id: String) {
    let app = with(|s| {
        let a = s.app_list.iter().find(|a| a.id == id).cloned()?;
        s.closable.retain(|c| c != &id);
        s.set_step(&id, Step::Working(Work::from("Closing the app\u{2026}")));
        Some(a)
    });
    let Some(app) = app else { return };
    tell();
    worker("app-close-retry", move || {
        if apps::close_gracefully(&app) {
            with(|s| s.steps.retain(|(i, _)| i != &app.id));
            update_apps(vec![app.id]);
        } else {
            with(|s| {
                s.set_step(
                    &app.id,
                    Step::Failed("Close the app yourself (save your work first), then try again.".into()),
                );
                if !s.closable.iter().any(|c| c == &app.id) {
                    s.closable.push(app.id.clone());
                }
            });
        }
    });
}

/// Pause these apps. `update_apps` lets them go on.
pub fn pause_apps(ids: &[String]) {
    with(|s| ids.iter().for_each(|i| s.stop(i, Stop::Pause)));
    tell();
}

/// Cancel these apps: nothing of their download stays.
pub fn cancel_apps(ids: &[String]) {
    let gone: Vec<AppUpdate> = with(|s| {
        ids.iter().for_each(|i| s.stop(i, Stop::Cancel));
        // Those in work clean up themselves when they have stopped.
        s.app_list.iter().filter(|a| ids.contains(&a.id) && s.step(&a.id).is_none()).cloned().collect()
    });
    tell();
    for a in gone {
        fetch::forget(&a.id, &a.to);
    }
}
