//! File Explorer side of the agent interface (crate::agent): lists windows and selections, opens folders,
//! selects files. Requests come from programs of the same signed-in user.

use aether_shell_core::links::agent_json::Json;
use aether_shell_core::links::agent_link as link;
use crate::files::nav::browse::fm_navigate_to;
use crate::files::win::{fm_active, fm_current_view, fm_focus, fm_tab_path, fm_with_win};
use crate::files::nav::tabs::{fm_activate_tab, fm_close_tab, fm_new_tab_at};
use crate::files::state::{FmWin, WINS};
use crate::wide::{pcw, to_wide_z};
use std::path::Path;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{ILFindLastID, ILFree, SHParseDisplayName, SVSI_DESELECTOTHERS, SVSI_ENSUREVISIBLE, SVSI_FOCUSED, SVSI_SELECT};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetTopWindow, GetWindow, IsIconic, PostMessageW, GW_HWNDNEXT, WM_APP, WM_CLOSE};

/// Posted to the message window: a request waits (`agent_link`).
pub(crate) const MSG_ASK: u32 = WM_APP + 0x61;

pub(crate) fn take(h: HWND, wp: WPARAM, lp: LPARAM) -> bool {
    link::take(h, wp, lp, MSG_ASK)
}

pub(crate) fn run(h: HWND, lp: LPARAM) {
    link::run(h, lp, handle)
}

const BUSY: &str = "File Explorer is busy (a menu or dialog may be open). Try again";

fn handle(q: &Json) -> Result<Json, String> {
    match q.get("cmd").str().unwrap_or("") {
        "windows" => {
            let front = front_window();
            let list = window_handles().into_iter().filter_map(|h| fm_with_win(h, |w| describe(w, Some(h) == front))).collect();
            Ok(Json::Arr(list))
        }
        "open" => open(q),
        "select" => {
            let h = target(q)?;
            let paths: Vec<&str> = q.get("paths").arr().iter().filter_map(Json::str).collect();
            fm_with_win(h, |w| select(w, &paths)).ok_or(BUSY)?
        }
        "activate" => {
            let h = target(q)?;
            focus(h, q.get("tab").int())
        }
        "close" => {
            let h = target(q)?;
            match q.get("tab").int() {
                Some(t) => fm_with_win(h, |w| {
                    if t < 0 || t >= w.tabs.n as i64 {
                        return Err(format!("There is no tab {t}"));
                    }
                    fm_close_tab(w, t as i32);
                    Ok(())
                })
                .ok_or(BUSY)??,
                // SAFETY: h is one of our windows.
                None => unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) }.map_err(|e| e.message())?,
            }
            Ok(Json::obj([("closed", (h.0 as i64).into())]))
        }
        other => Err(format!("Unknown request '{other}'")),
    }
}

fn window_handles() -> Vec<HWND> {
    WINS.borrow().iter().map(|(h, _)| *h).filter(|h| !h.0.is_null()).collect()
}

/// The File Explorer window the user used last: the topmost one.
fn front_window() -> Option<HWND> {
    let ours = window_handles();
    // SAFETY: walks the window order; every call accepts stale handles.
    unsafe {
        let fg = GetForegroundWindow();
        if ours.contains(&fg) {
            return Some(fg);
        }
        let mut h = GetTopWindow(None).unwrap_or_default();
        for _ in 0..5000 {
            if h.0.is_null() {
                break;
            }
            if ours.contains(&h) && !IsIconic(h).as_bool() {
                return Some(h);
            }
            h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
        }
    }
    ours.first().copied()
}

/// The window named by `window`, or the one used last.
fn target(q: &Json) -> Result<HWND, String> {
    let ours = window_handles();
    if let Some(id) = q.get("window").int() {
        return ours.into_iter().find(|h| h.0 as i64 == id).ok_or_else(|| format!("There is no File Explorer window {id}"));
    }
    front_window().ok_or_else(|| "No File Explorer window is open".to_string())
}

fn describe(w: &mut FmWin, front: bool) -> Json {
    let active = w.tabs.active;
    let tabs = (0..w.tabs.n)
        .map(|i| {
            Json::obj([
                ("tab", (i as i64).into()),
                ("path", fm_tab_path(w, i).map(Json::from).unwrap_or(Json::Null)),
                ("active", (i == active).into()),
            ])
        })
        .collect();
    // SAFETY: plain window query.
    let min = unsafe { IsIconic(w.h) }.as_bool();
    Json::obj([
        ("window", (w.h.0 as i64).into()),
        ("current", front.into()),
        ("minimized", min.into()),
        ("path", fm_tab_path(w, active).map(Json::from).unwrap_or(Json::Null)),
        ("items", (w.n_items as i64).into()),
        ("selection", Json::strings(&crate::files::win::selected_paths(w))),
        ("tabs", Json::Arr(tabs)),
    ])
}

fn same_path(a: &str, b: &str) -> bool {
    let n = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    n(a) == n(b)
}

fn focus(h: HWND, tab: Option<i64>) -> Result<Json, String> {
    fm_with_win(h, |w| {
        if let Some(t) = tab {
            if t < 0 || t >= w.tabs.n as i64 {
                return Err(format!("There is no tab {t}"));
            }
            if w.tabs.active != t as i32 {
                w.tabs.active = t as i32;
                fm_activate_tab(w);
            }
        }
        fm_focus(w);
        Ok(describe(w, true))
    })
    .ok_or(BUSY)?
}

/// `path` with `where`: "auto" shows a tab that already has the folder or opens a window, "window", or "tab".
/// `select`: open the parent folder and select `path`.
fn open(q: &Json) -> Result<Json, String> {
    let path = q.get("path").str().unwrap_or("").trim();
    if path.is_empty() {
        return Err("A path is needed".to_string());
    }
    let sel = q.get("select").bool().unwrap_or(false);
    let place = q.get("where").str().unwrap_or("auto");
    let folder = if sel { Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default() } else { path.to_string() };
    if place == "auto" && !q.get("window").int().is_some() {
        for h in window_handles() {
            let hit = fm_with_win(h, |w| (0..w.tabs.n).find(|&i| fm_tab_path(w, i).is_some_and(|p| same_path(&p, &folder)))).flatten();
            if let Some(i) = hit {
                focus(h, Some(i as i64))?;
                if sel {
                    return fm_with_win(h, |w| select(w, &[path])).ok_or(BUSY)?;
                }
                return Ok(Json::obj([("window", (h.0 as i64).into()), ("path", folder.into()), ("reused", true.into())]));
            }
        }
    }
    let h = if place == "tab" || q.get("window").int().is_some() {
        let h = target(q)?;
        fm_with_win(h, |w| {
            if place == "tab" {
                fm_new_tab_at(w, &folder);
            }
            let ok = (place == "tab" && !sel) || fm_navigate_to(w, path, sel);
            fm_focus(w);
            ok.then_some(()).ok_or_else(|| format!("File Explorer could not open {path}"))
        })
        .ok_or(BUSY)??;
        h
    } else {
        crate::files::frames::open::fm_open(Some(path), sel).ok_or_else(|| format!("File Explorer could not open {path}"))?
    };
    Ok(Json::obj([("window", (h.0 as i64).into()), ("path", folder.into()), ("reused", false.into())]))
}

/// Select `paths` in the active tab; they must be in the folder it shows.
fn select(w: &mut FmWin, paths: &[&str]) -> Result<Json, String> {
    let dir = crate::files::win::cur_path(w);
    let sv = fm_active(w).and_then(|t| fm_current_view(t)).ok_or("This window shows no folder")?;
    if paths.is_empty() {
        return Err("No files were given".to_string());
    }
    for (i, p) in paths.iter().enumerate() {
        let parent = Path::new(p).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        if !same_path(&parent, &dir) {
            return Err(format!("{p} is not in the folder this window shows ({dir})"));
        }
        let wide = to_wide_z(&p.replace('/', "\\"));
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        // SAFETY: wide is NUL-terminated; pidl is freed below; its last item is a child of the shown folder.
        unsafe {
            SHParseDisplayName(pcw(&wide), None, &mut pidl, 0, None).map_err(|_| format!("{p} was not found"))?;
            let mut f = SVSI_SELECT.0;
            if i == 0 {
                f |= SVSI_DESELECTOTHERS.0 | SVSI_ENSUREVISIBLE.0 | SVSI_FOCUSED.0;
            }
            let r = sv.SelectItem(ILFindLastID(pidl), f as u32);
            ILFree(Some(pidl));
            r.map_err(|e| format!("{p}: {}", e.message()))?;
        }
    }
    crate::files::nav::refresh::fm_refresh_selection(w);
    Ok(Json::obj([
        ("window", (w.h.0 as i64).into()),
        ("path", dir.into()),
        ("selection", Json::strings(&crate::files::win::selected_paths(w))),
    ]))
}
