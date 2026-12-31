//! Does what a click asked for. The state is free here: everything may draw, open a program or send a message.

use super::update::{Effect, Focus};
use super::with;
use crate::features::panel_area;
use crate::shell::{calendar_sync, notch, notifications};

/// `false`: it could not be done, and the panel has to be drawn again.
pub(super) fn run(e: Effect) -> bool {
    match e {
        Effect::Sync => calendar_sync::sync_async(),
        Effect::Dnd => aether_shell_core::quick::switches::dnd_set(!aether_shell_core::quick::switches::dnd_is_on()),
        Effect::Focus(f) => focus(f),
        Effect::ClearAll => notifications::clear_notifications(),
        Effect::Dismiss(id) => notifications::dismiss_notification(id),
        Effect::DismissGroup(key) => notifications::dismiss_notification_group(&key),
        Effect::Copy(id) => {
            if notifications::copy_notification_text(id) {
                let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
                with(|s| s.copied(id, now));
            }
        }
        Effect::Source(id) => return open_source(id),
        Effect::Feeds => crate::shell::open::shell_open(&calendar_sync::ensure_calendars_file().to_string_lossy()),
        Effect::Join(url) => crate::shell::open::shell_open(&url),
        Effect::Edit((y, m, d), row) => {
            let day = (y, m as u8, d as u8);
            let event = row.and_then(|i| calendar_sync::events_for_day(day.0, day.1, day.2).into_iter().nth(i));
            panel_area::close_then(move || calendar_sync::edit_event(day, event));
        }
    }
    true
}

/// Opens the program behind a notification, after the panel has closed. `false`: the notification is gone.
fn open_source(id: u64) -> bool {
    let Some(n) = notifications::find_notification(id) else { return false };
    panel_area::close_then(move || {
        if !notifications::open_notification_source(&n.app, &n.aumid, &n.source) {
            notch::notch_missing_app(&n.app);
        }
    });
    true
}

fn focus(f: Focus) {
    let now = aether_shell_core::focus::now_ms();
    aether_shell_core::focus::change(|t| match f {
        Focus::Change(minutes) => {
            let work = aether_shell_core::focus::Phase::Work;
            let next = ((t.length(work) / 60) as i32 + minutes).clamp(5, 180) as u32;
            t.set_length(work, next * 60);
        }
        Focus::Toggle => t.toggle(now),
        Focus::Stop => t.stop(),
    });
}
