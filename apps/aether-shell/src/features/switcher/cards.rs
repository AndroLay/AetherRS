//! The cards of Alt+Tab and Task View: which windows get one, in which order, and what is written on them.

use aether_core::few::SortFew;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::window_identity::is_task_window;
use super::draw::ov_title;
use super::icons_blur::sw_icon_key;
use super::state::lists;

/// Most window cards. 64, so that every task window is shown (Alt+Tab and Task View).
pub(super) const OV_ITEM_MAX: usize = 64;

/// One window card. `th` = its DWM thumbnail (0 when there is none yet).
#[derive(Clone, Copy)]
pub(super) struct OvItem {
    pub(super) h: HWND,
    pub(super) app: i32,
    pub(super) card: RECT,
    pub(super) thumb: RECT,
    pub(super) th: isize,
    pub(super) asp: f32,
    pub(super) title: [u16; 128],
    /// Snap group (Alt+Tab): number of members (0 = a single window). Member 0 = `h`.
    pub(super) gn: u8,
    pub(super) gh: [HWND; 4],
    /// The part of the thumbnail area each member takes (left, top, right, bottom).
    pub(super) gf: [[f32; 4]; 4],
    /// DWM thumbnails of members 1..3 (member 0 uses `th`).
    pub(super) gth: [isize; 4],
    /// Alt+Tab reel styles: 1 = the selected card, less for its neighbours.
    pub(super) dim: f32,
    /// The live preview was last set to be visible (checked by the self-test).
    pub(super) live: bool,
}

fn ov_item_new(w: HWND) -> OvItem {
    let mut title = [0u16; 128];
    unsafe { GetWindowTextW(w, &mut title) };
    OvItem {
        h: w,
        app: ov_app_of(w),
        card: RECT::default(),
        thumb: RECT::default(),
        th: 0,
        asp: ov_aspect(w),
        title,
        gn: 0,
        gh: [HWND(std::ptr::null_mut()); 4],
        gf: [[0.0; 4]; 4],
        gth: [0; 4],
        dim: 1.0,
        live: false,
    }
}

/// Alt+Tab: joins the windows of a snap group into one card (at the place of the member used last).
pub(super) fn sw_group_items() {
    // The cards are in window order; the borrow ends before snap_groups calls Win32.
    let zorder: Vec<HWND> = lists().items.borrow().iter().filter(|it| it.gn == 0).map(|it| it.h).collect();
    let groups = crate::features::snap::groups::snap_groups(&zorder);
    if groups.is_empty() {
        return;
    }
    let mut items = lists().items.borrow_mut();
    let mut group_cards: Vec<(usize, OvItem)> = Vec::new();
    let mut mem_snapshot: Vec<OvItem> = Vec::new();
    for g in groups {
        let pos: Vec<usize> = g.iter().filter_map(|(h, _)| items.iter().position(|it| it.h == *h && it.gn == 0)).collect();
        if pos.len() < 2 {
            continue;
        }
        let first = *pos.iter().min().unwrap_or(&0);
        let mut it = items[first];
        it.gn = 0;
        // Members: the card's frontmost window first, then the others.
        let mut members: Vec<(HWND, [f32; 4])> = g.iter().filter(|(h, _)| items.iter().any(|x| x.h == *h)).cloned().collect();
        if let Some(k) = members.iter().position(|(h, _)| *h == it.h) {
            let m = members.remove(k);
            members.insert(0, m);
        }
        for (k, (h, f)) in members.iter().take(4).enumerate() {
            it.gh[k] = *h;
            it.gf[k] = *f;
            it.gn += 1;
            if let Some(mi_item) = items.iter().find(|x| x.h == *h && x.gn == 0) {
                mem_snapshot.push(*mi_item);
            }
        }
        // The card has the proportions of the screen's work area.
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if unsafe { GetMonitorInfoW(MonitorFromWindow(it.h, MONITOR_DEFAULTTONEAREST), &mut mi) }.as_bool() {
            let w = (mi.rcWork.right - mi.rcWork.left) as f32;
            let h = (mi.rcWork.bottom - mi.rcWork.top) as f32;
            if w > 0.0 && h > 0.0 {
                it.asp = (w / h).clamp(0.6, 2.4);
            }
        }
        group_cards.push((first, it));
    }
    // Keep EVERY window's own card AND show the snap group's card next to them (like Windows 11), so that the user
    // can pick one program OR the whole group.
    group_cards.sort_few_by(|a, b| b.0.cmp(&a.0));
    for (pos, gcard) in group_cards {
        // The group of the window in front stands behind the two windows used last: a short Alt+Tab goes to the other
        // window, not to the one that is in front already.
        let insert_at = if pos == 0 { 2 } else { pos }.min(items.len());
        items.insert(insert_at, gcard);
    }
    lists().members.borrow_mut().extend(mem_snapshot);
}

/// Member `k` of group card `it` (member 0 = the card itself).
pub(super) fn sw_member(it: &OvItem, k: usize) -> OvItem {
    if k == 0 {
        return *it;
    }
    lists().members.borrow().iter().find(|m| m.h == it.gh[k]).copied().unwrap_or_else(|| ov_item_new(it.gh[k]))
}

/// Name of a card: the title of its window, or the apps of a group ("Zen + Notepad").
pub(super) fn sw_label(it: &OvItem) -> String {
    if it.gn == 0 {
        return sw_name(it);
    }
    let mut names: Vec<String> = Vec::new();
    for k in 0..it.gn as usize {
        let m = sw_member(it, k);
        let app = APPS.borrow().get(m.app.max(0) as usize).filter(|_| m.app >= 0).map(|a| a.name.clone()).filter(|n| !n.is_empty());
        names.push(app.unwrap_or_else(|| sw_name(&m)));
    }
    names.join(" + ")
}

/// the app that owns window `h`, or -1.
pub(super) fn ov_app_of(h: HWND) -> i32 {
    let apps = APPS.borrow();
    for (a, app) in apps.iter().enumerate() {
        if app.wins.contains(&h) {
            return a as i32;
        }
    }
    -1
}

/// width/height, limited to 0.6..2.4. Minimized windows use rcNormalPosition.
fn ov_aspect(h: HWND) -> f32 {
    let mut r = RECT::default();
    let mut got = false;
    if unsafe { IsIconic(h) }.as_bool() {
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if unsafe { GetWindowPlacement(h, &mut wp) }.is_ok() {
            r = wp.rcNormalPosition;
            got = true;
        }
    }
    if !got {
        let _ = unsafe { GetWindowRect(h, &mut r) };
    }
    let w = (r.right - r.left) as f32;
    let ht = (r.bottom - r.top) as f32;
    if w < 1.0 || ht < 1.0 {
        return 1.6;
    }
    let a = w / ht;
    if a < 0.6 {
        0.6
    } else if a > 2.4 {
        2.4
    } else {
        a
    }
}

/// fills the cards from the task windows (in window order). The active window goes to index 0.
pub(super) fn ov_collect() {
    let fg = unsafe { GetForegroundWindow() };
    let mut v: Vec<OvItem> = Vec::new();
    let mut w = unsafe { GetTopWindow(None) }.unwrap_or_default();
    while !w.0.is_null() && v.len() < OV_ITEM_MAX {
        if is_task_window(w) {
            v.push(ov_item_new(w));
        }
        w = unsafe { GetWindow(w, GW_HWNDNEXT) }.unwrap_or_default();
    }
    // The active window is always first (another topmost window can be above it).
    if let Some(i) = v.iter().skip(1).position(|it| it.h == fg).map(|p| p + 1) {
        let t = v.remove(i);
        v.insert(0, t);
    }
    *lists().items.borrow_mut() = v;
}

/// Icon style: one card per app, its most recent window.
pub(super) fn sw_one_per_app() {
    let mut seen: Vec<String> = Vec::new();
    let mut items = lists().items.borrow_mut();
    items.retain(|it| {
        if it.gn > 0 {
            return true; // a group is no app
        }
        let key = if it.app >= 0 { format!("a{}", it.app) } else { sw_icon_key(it).0 };
        let new = !seen.contains(&key);
        if new {
            seen.push(key);
        }
        new
    });
}

/// The title of an Alt+Tab card: the window's title (like Windows). An empty one uses the program's name from `APPS`,
/// or the name of its exe when the window isn't in `APPS` (`app` = -1), so that no card is without a name.
pub(super) fn sw_name(it: &OvItem) -> String {
    let t = ov_title(&it.title);
    if !t.is_empty() {
        return t;
    }
    if let Some(n) = APPS.borrow().get(it.app as usize).map(|a| a.name.clone()) {
        if !n.is_empty() {
            return n;
        }
    }
    ov_exe_stem(it.h)
}

/// The exe name (without extension) of the process that owns window `h`; empty on failure.
fn ov_exe_stem(h: HWND) -> String {
    let mut pid: u32 = 0;
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(h, Some(&mut pid as *mut u32));
    }
    if pid == 0 {
        return String::new();
    }
    let Ok(hproc) = (unsafe {
        windows::Win32::System::Threading::OpenProcess(
            windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    }) else {
        return String::new();
    };
    let mut buf = [0u16; 520];
    let mut n: u32 = buf.len() as u32;
    let ok = unsafe {
        windows::Win32::System::Threading::QueryFullProcessImageNameW(
            hproc,
            windows::Win32::System::Threading::PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut n,
        )
    };
    let _ = unsafe { CloseHandle(hproc) };
    if ok.is_err() {
        return String::new();
    }
    std::path::Path::new(&from_wide(&buf))
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}
