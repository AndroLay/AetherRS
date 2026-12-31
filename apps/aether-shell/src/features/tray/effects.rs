//! Carries out what `update.rs` asked for, and the work around it that needs Windows. The state is never in use while
//! Windows is called.

use windows::Win32::System::SystemInformation::GetTickCount64;
use aether_shell_rt::bar::FLY;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{DIR, WM_TASKBARCREATED};
use aether_shell_rt::win::{s, w12_invalidate};
use crate::features::bar_place::{opening_edge, reserved};
use crate::shell::hooks::{apply_pills, invalidate_pills, tb};
use crate::shell::monitors::target_monitor;
use super::{flyout, kept, view, with};
use super::state::{From, TrayIcon};
use super::update::{Effect, Screen, Sizes};

/// Milliseconds that programs get to register their icons again after a start.
const TIME_TO_ANSWER: u64 = 8_000;

pub(super) fn window_of(icon: u32) -> HWND {
    HWND(icon as usize as *mut _)
}

/// Does the program's window still exist?
pub(super) fn alive(t: &TrayIcon) -> bool {
    // SAFETY: only asks about a handle; no message is sent.
    unsafe { IsWindow(Some(window_of(t.hwnd))) }.as_bool()
}

pub(super) fn run(todo: Vec<Effect>) {
    for e in todo {
        match e {
            Effect::Added(line) => log(&line),
            Effect::Picture { id, hicon } => view::keep_picture(id, hicon),
            Effect::ForgetPicture(id) => view::forget_picture(id),
            Effect::Arrange => {
                arrange();
                let _ = w12_invalidate(FLY.get(), None, false);
            }
            Effect::AskAgain => {
                // SAFETY: a broadcast without pointers; it doesn't wait for the answers.
                let _ = unsafe { SendNotifyMessageW(HWND_BROADCAST, WM_TASKBARCREATED.get(), WPARAM(0), LPARAM(0)) };
            }
            Effect::ShowFlyout => show(),
            Effect::HideFlyout => {
                // SAFETY: our own window.
                let _ = unsafe { ShowWindow(FLY.get(), SW_HIDE) };
                (tb().tip_hide)();
                invalidate_pills(true, false);
            }
            Effect::StopWatchingMenu => flyout::stop_watching_menu(),
        }
    }
}

/// Put the icons into cells and the window at its place.
fn arrange() {
    let sizes = Sizes { cell: s(40.0), pad: s(8.0), edge: s(6.0), empty: s(160.0) };
    let screen = Screen {
        // SAFETY: a plain question.
        width: unsafe { GetSystemMetrics(SM_CXSCREEN) },
        monitor: target_monitor().monitor,
        top_bar: reserved().0,
    };
    let (r, slide) = with(|t| (t.arrange(|i| view::has_picture(i.id) && alive(i), &sizes, &screen), t.flyout.slide));
    put(r, slide, SET_WINDOW_POS_FLAGS(0));
}

/// Move the flyout to `r`, `slide` pixels lower. It stays below a menu that is open.
fn put(r: RECT, slide: f32, flags: SET_WINDOW_POS_FLAGS) {
    let (after, keep) = if menu_active() { (None, SWP_NOZORDER) } else { (Some(HWND_TOPMOST), SET_WINDOW_POS_FLAGS(0)) };
    // SAFETY: our own window.
    let _ = unsafe {
        SetWindowPos(FLY.get(), after, r.left, r.top + slide as i32, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | keep | flags)
    };
}

/// Slides the flyout in; called for every frame while something moves. False when it stands still.
pub fn slide_step(dt: f32) -> bool {
    let part = aether_core::anim::part_in(0.4, dt);
    let Some((r, slide)) = with(|t| t.slide(part).map(|left| (t.flyout.rect, left))) else { return false };
    put(r, slide, SWP_NOSIZE);
    slide > 0.0
}

/// Opens or closes the flyout of the button at `ax`, on a bar that begins at `bar_top`.
pub fn toggle(ax: i32, bar_top: i32) {
    if FLY.get().0.is_null() {
        return;
    }
    // Only an opening flyout uses up where the click came from.
    let edge = if super::flyout_open() { 0 } else { opening_edge() };
    let from = From { x: ax, bottom: bar_top - s(8.0), edge };
    let todo = with(|t| t.toggle(from, s(10.0) as f32));
    run(todo);
}

pub fn close_flyout() {
    let todo = with(|t| t.close());
    run(todo);
}

fn show() {
    let fly = FLY.get();
    aether_core::walk::rest(fly);
    arrange();
    // It needs the focus: without it a click outside doesn't close it (WM_ACTIVATE). When SetForegroundWindow fails,
    // SwitchToThisWindow is used.
    // SAFETY: our own window.
    unsafe {
        let _ = ShowWindow(fly, SW_SHOW);
        if !SetForegroundWindow(fly).as_bool() || GetForegroundWindow() != fly {
            SwitchToThisWindow(fly, true);
        }
    }
    let _ = w12_invalidate(fly, None, false);
    invalidate_pills(true, false);
    apply_pills(false);
    (tb().start_anim)();
}

/// True while the menu of a tray icon or any classic menu (`#32768`) is open. Until then nothing of ours is raised
/// above it.
pub fn menu_active() -> bool {
    with(|t| t.flyout.hold != 0) || flyout::classic_menu_open()
}

/// Now and then: our tray window stays above Explorer's, and icons of ended programs go.
pub fn check() {
    let ours = crate::features::explorer_bar::our_host();
    if !ours.0.is_null() && !menu_active() {
        // SAFETY: looks for a window, then moves our own to the top.
        let first = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok();
        if first != Some(ours) {
            let _ = unsafe { SetWindowPos(ours, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
            with(|t| t.lost = true);
        }
    }
    let todo = with(|t| t.sweep(alive));
    run(todo);
    // SAFETY: a plain question.
    let now = unsafe { GetTickCount64() };
    let (asked, kept, new) = with(|t| (t.asked, t.kept, t.mark()));
    if kept.is_none() && asked != 0 && now - asked > TIME_TO_ANSWER {
        put_back();
    } else if kept.is_some_and(|k| k != new) {
        keep_icons();
    }
}

fn file() -> String {
    format!("{}\\tray-icons.dat", DIR.borrow().as_str())
}

/// Write the icons down for the next start. Not before those of the last start are back: they are still in the file.
pub(super) fn keep_icons() {
    let icons = with(|t| {
        t.kept.is_some().then(|| {
            t.kept = Some(t.mark());
            t.icons.clone()
        })
    });
    if let Some(icons) = icons {
        let all: Vec<_> = icons.into_iter().map(|t| (t.id, t)).map(|(id, t)| (t, view::pixels(id))).collect();
        aether_core::save::keep(file(), kept::encode(&all));
    }
}

/// Icons of programs that still run, but did not register again after the shell started.
fn put_back() {
    let mut old = kept::decode(&std::fs::read(file()).unwrap_or_default());
    old.retain(|(t, _)| alive(t) && process_of(t.hwnd) == t.pid);
    let pictures = with(|t| t.put_back(old));
    if !pictures.is_empty() {
        log(&format!("tray: {} icon(s) put back", pictures.len()));
    }
    pictures.iter().for_each(|(id, p)| view::put_pixels(*id, p));
    let todo = with(|t| {
        t.kept = Some((0, 0));
        t.changed(Vec::new())
    });
    run(todo);
}

/// The process that owns a window, 0 when it is gone.
pub(super) fn process_of(hwnd: u32) -> u32 {
    let mut pid = 0;
    // SAFETY: only asks about a handle; pid is an output parameter.
    unsafe { GetWindowThreadProcessId(window_of(hwnd), Some(&mut pid)) };
    pid
}
