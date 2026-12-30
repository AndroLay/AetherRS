//! The song on the taskbar: its picture and time, and an empty place when nothing plays.

use aether_shell_rt::icons::icon_free;
use aether_shell_rt::media::MEDIA;
use aether_shell_rt::notch::notch_media;
use crate::shell::media_worker;

/// When the shell ends: the GSMTC worker stops and the state is emptied.
pub fn media_clear() {
    media_worker::stop();
    let had = MEDIA.borrow().has;
    if had {
        {
            let mut m = MEDIA.borrow_mut();
            m.has = false;
            m.title[0] = 0;
            m.artist[0] = 0;
            m.src[0] = 0;
            m.status = 0;
            m.art_seq = 0;
            icon_free(&mut m.art);
        }
        media_changed();
    }
}

/// Makes sure that the GSMTC worker (media_worker.rs) runs and takes over the snapshot that is there. T_MEDIA stops
/// once the worker runs; when its thread couldn't start, T_MEDIA (3 s) tries again.
pub fn media_tick() {
    aether_shell_rt::media::media_tick_shared();
}

/// Takes over the GSMTC worker's snapshot into `MEDIA` (from WM_W12_MEDIAEV through `media_event`).
pub fn media_apply() {
    aether_shell_rt::media::media_apply_shared();
}

/// The media changed: a new layout, and the notch.
fn media_changed() {
    super::place::relayout();
    notch_media();
}
