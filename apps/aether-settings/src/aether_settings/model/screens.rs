//! The screens there are now, as choices: for the taskbar and for the background.

use aether_core::screens::{all, find, forget, note, Screen};
use std::sync::Mutex;

type Opts = &'static [(&'static str, &'static str)];

/// The first line, then each screen. `now` is what is chosen: an older setting names a screen by its place, and stays as
/// it is until something else is chosen. Only the first line when there is nothing to choose.
pub(crate) fn opts(first: (&'static str, &'static str), now: i32) -> Opts {
    static LAST: Mutex<Vec<(&'static str, Vec<(i32, String)>, Opts)>> = Mutex::new(Vec::new());
    forget();
    let screens = all();
    let chosen = find(&screens, now);
    let mut names: Vec<(i32, String)> = screens.iter().enumerate().map(|(n, s)| {
        let (w, h) = (s.monitor.right - s.monitor.left, s.monitor.bottom - s.monitor.top);
        let value = if chosen == Some(*s) { now } else { note(&screens, n) };
        (value, crate::lang::tr(&format!("Screen {} · {w} × {h}", n + 1)).into_owned())
    }).collect();
    match now {
        // Not offered: the taskbar only moves there when something else changes too.
        -1 => names.push((now, crate::lang::tr("Screen with the pointer").into_owned())),
        1.. if chosen.is_none() => names.push((now, crate::lang::tr("A screen that isn't connected").into_owned())),
        0 if screens.len() == 1 => names.clear(),
        _ => {}
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = last.iter().find(|l| l.0 == first.1 && l.1 == names) {
        return known.2;
    }
    // Kept for good, and only when something about the screens has changed.
    let mut list = vec![first];
    list.extend(names.iter().map(|(v, name)| (&*v.to_string().leak(), &*name.clone().leak())));
    let list: Opts = list.leak();
    last.push((first.1, names, list));
    list
}

pub(crate) fn number(section: &str, key: &str) -> i32 {
    aether_core::ini::IniStore::new().get(section, key).and_then(|v| v.trim().parse().ok()).unwrap_or(0)
}

/// The one screen a background is chosen for, and all of them; `None` = it is for every screen.
pub(crate) fn for_background() -> Option<(Vec<Screen>, usize)> {
    let screens = all();
    let one = find(&screens, number("background", "screen"))?;
    let place = screens.iter().position(|s| *s == one)?;
    (screens.len() > 1).then_some((screens, place))
}

/// Tells Explorer, when it is the one that shows the desktop.
pub(crate) fn tell_explorer(screen: &Screen, picture: &str) {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_LOCAL_SERVER};
    use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
    if !super::processes::is_explorer_shell() {
        return;
    }
    let Some(device) = aether_core::screens::device_of(screen) else { return };
    // SAFETY: COM is there on the window's thread; both texts live for the call.
    let done = unsafe {
        CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_LOCAL_SERVER)
            .and_then(|w| w.SetWallpaper(&HSTRING::from(device), &HSTRING::from(picture)))
    };
    if let Err(e) = done {
        crate::log::log(&format!("background of one screen: Explorer said 0x{:08X}", e.code().0 as u32));
    }
}
