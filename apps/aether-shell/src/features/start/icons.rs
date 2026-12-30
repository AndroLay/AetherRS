//! Icons of programs and results: asked for on a thread, kept, and freed when memory is low.

use windows::Win32::Graphics::Imaging::IWICBitmapSource;
use aether_shell_rt::bar::{PAN, PANEL_OPEN, PN_START};
use aether_shell_rt::drawing::{TF_GLYPH, TF_GLYPH_MD, fill_rr, glyph};
use aether_shell_rt::icons::{Icon, draw_icon_at, icon_free, icon_from_parsing_name};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::{s, w12_invalidate};
use super::all_apps::StAllAppRef;
use super::file_search::fs_icon;
use super::folders::resolve_folder_item;
use super::index::{st_exe_icon, st_idx_target};
use super::results::{
    ST_HIT_APP_INDEX, ST_HIT_APP_LIST, ST_HIT_CALC, ST_HIT_CMD, ST_HIT_FILE, ST_HIT_SETTING, StHit, st_fs_result,
    st_wide_to_string,
};
use super::scroll::all_apps_anim_active;
use super::settings_pages::ST_SETTINGS;
use super::state::{START, ST_ALL_APPS_MODE};

static ST_NO_ICON: SyncCell<RefCell<Icon>> = SyncCell::new(RefCell::new(Icon::new()));
static ST_SETTING_ICONS: SyncCell<RefCell<Vec<(bool, Icon)>>> = SyncCell::new(RefCell::new(Vec::new()));

fn start_clear_cached_icons() {
    ICON_ROUND.set(ICON_ROUND.get().wrapping_add(1));
    let mut list = START.index.borrow_mut();
    for e in list.iter_mut() {
        icon_free(&mut e.icon);
        e.icon_tried = false;
        e.icon_asked = false;
    }
    let mut settings = ST_SETTING_ICONS.borrow_mut();
    for (tried, ic) in settings.iter_mut() {
        icon_free(ic);
        *tried = false;
    }
}

/// Frees the icons of `START.index` when Start closes (saves memory; the text index stays).
pub fn start_trim_icons() {
    if PANEL_OPEN.get() == PN_START {
        return;
    }
    start_icons_slim();
}

/// Start was closed: the pictures for the graphics card go, and so do the icons far down the list. The first ones stay
/// (about 1 MB), so Start opens complete the next time.
pub(super) fn start_icons_slim() {
    const KEEP: usize = 64;
    let mut kept = 0;
    for e in START.index.borrow_mut().iter_mut().filter(|e| e.icon_tried) {
        kept += 1;
        if kept > KEEP {
            icon_free(&mut e.icon);
            e.icon_tried = false;
        } else {
            e.icon.bmp = None;
            e.icon.tile = None;
            e.icon.tile_gen = 0;
        }
    }
}

/// Goes up when all icons have to be read again; an answer from an earlier round is too late.
static ICON_ROUND: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));

/// Have the icon of entry `idx` read in the background, once.
pub(super) fn start_icon_want(idx: i32, px: i32) {
    use crate::shell::icon_worker::{ask, Place, Whose};
    let mut list = START.index.borrow_mut();
    let Some(e) = usize::try_from(idx).ok().and_then(|i| list.get_mut(i)) else { return };
    if e.icon_tried || std::mem::replace(&mut e.icon_asked, true) {
        return;
    }
    let target = st_idx_target(&e.id);
    let from = vec![Place::Ours(target.clone(), e.exe.clone(), e.name.clone()), Place::Exe(e.exe.clone()), Place::Name(target)];
    ask(Whose::Start(e.id.clone(), ICON_ROUND.get()), from, px);
}

/// The icon is here (`None` = this entry has none).
pub fn start_icon_arrived(id: &str, round: u32, src: Option<IWICBitmapSource>) {
    if round != ICON_ROUND.get() {
        return;
    }
    if let Some(e) = START.index.borrow_mut().iter_mut().find(|e| e.id == id) {
        icon_free(&mut e.icon);
        e.icon.src = src;
        (e.icon_tried, e.icon_asked) = (true, false);
    }
    if PANEL_OPEN.get() == PN_START && !PAN.get().0.is_null() {
        // While smooth scroll/entrance animation is already driving frames at monitor Hz, skip redundant
        // invalidations so incoming async icons coalesce cleanly into the next animation frame.
        if !(ST_ALL_APPS_MODE.get() && all_apps_anim_active()) {
            let _ = w12_invalidate(PAN.get(), None, false);
        }
    }
}

/// Invalidates cached Start Search icons and search results immediately (e.g. when app replace vs side-by-side mode changes).
pub fn start_icons_invalidate() {
    start_clear_cached_icons();
    START.lists.ready.set(false);
    START.found.round.set(-1);
}

/// Runs `f` with the icon of result `h` at size `px`. File icons are made for the moment (not kept), because
/// `fs_icon` gives a WIC source. For programs, `APPS`/`START.index` are in use while `f` runs; `f` must not touch them.
fn st_hit_icon_with<R>(h: &StHit, px: i32, f: impl FnOnce(&mut Icon) -> R) -> R {
    match h.kind {
        // The icon is taken out of the table while f runs and put back afterwards: f can pump messages, so no RefCell
        // may be borrowed.
        ST_HIT_APP_LIST => {
            if h.reference >= 0 {
                let idx = h.reference as usize;
                let taken = APPS.borrow_mut().get_mut(idx).map(|app| std::mem::take(&mut app.icon));
                if let Some(mut ic) = taken {
                    let r = f(&mut ic);
                    if let Some(app) = APPS.borrow_mut().get_mut(idx) {
                        app.icon = ic;
                    }
                    return r;
                }
            }
        }
        ST_HIT_FILE => {
            // File results are read briefly and let go; the &'static of st_fs_result isn't held during f.
            let src = match st_fs_result() {
                Some(fs) if h.reference >= 0 && h.reference < fs.n => {
                    let i = h.reference as usize;
                    let path = st_wide_to_string(&fs.path[i]);
                    fs_icon(&path, fs.flags[i], px)
                }
                _ => None,
            };
            if let Some(src) = src {
                let mut tmp = Icon::new();
                tmp.src = Some(src);
                return f(&mut tmp);
            }
        }
        ST_HIT_SETTING => {
            if h.reference >= 0 {
                let idx = h.reference as usize;
                if let Some(st) = ST_SETTINGS.get(idx) {
                    let mut cache = ST_SETTING_ICONS.borrow_mut();
                    if cache.len() < ST_SETTINGS.len() {
                        cache.resize_with(ST_SETTINGS.len(), || (false, Icon::new()));
                    }
                    if let Some((tried, ic)) = cache.get_mut(idx) {
                        if !*tried {
                            *tried = true;
                            ic.src = crate::apps::icon_exe_for_entry(st.uri.split(" --").next().unwrap_or(st.uri), "", Some(st.name))
                                .and_then(|p| st_exe_icon(&p.to_string_lossy(), px));
                            if ic.src.is_none() && !st.uri.starts_with("ms-settings:") && !st.uri.ends_with(':') {
                                let sys_dir = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
                                let sys_path = if st.uri.eq_ignore_ascii_case("regedit.exe") {
                                    format!("{sys_dir}\\regedit.exe")
                                } else {
                                    format!("{sys_dir}\\System32\\{}", st.uri)
                                };
                                ic.src = st_exe_icon(&sys_path, px)
                                    .or_else(|| icon_from_parsing_name(&sys_path, px));
                            }
                        }
                        // Let go of the cache before f (which can pump messages), then put the icon back.
                        let mut taken = std::mem::take(ic);
                        drop(cache);
                        let r = f(&mut taken);
                        if let Some((_, slot)) = ST_SETTING_ICONS.borrow_mut().get_mut(idx) {
                            *slot = taken;
                        }
                        return r;
                    }
                }
            }
        }
        ST_HIT_APP_INDEX => {
            if h.reference >= 0 {
                let idx = h.reference as usize;
                let taken = {
                    let mut list = START.index.borrow_mut();
                    list.get_mut(idx).map(|e| std::mem::take(&mut e.icon))
                };
                if let Some(mut ic) = taken {
                    let r = f(&mut ic);
                    if let Some(e) = START.index.borrow_mut().get_mut(idx) {
                        e.icon = ic;
                    }
                    return r;
                }
            }
        }
        _ => {}
    }
    let mut none = ST_NO_ICON.borrow_mut();
    f(&mut *none)
}

pub(super) fn draw_resolved_icon(name: &str, x: f32, y: f32, sz: f32, a: f32) {
    let p = PALETTE.borrow();
    match resolve_folder_item(name) {
        Some(Ok(ai)) => {
            let mut apps = APPS.borrow_mut();
            if let Some(app) = apps.get_mut(ai as usize) {
                if app.icon.src.is_some() {
                    draw_icon_at(&mut app.icon, x, y, sz, a);
                    return;
                }
            }
        }
        Some(Err(ix)) => {
            let hit = StHit {
                kind: ST_HIT_APP_INDEX,
                reference: ix,
                score: 0,
                match_pos: -1,
                match_len: 0,
                order: 0,
            };
            st_hit_icon_draw_sized(&hit, x, y, sz, a, s(sz.max(24.0)));
            return;
        }
        None => {}
    }
    glyph(0xE71D, TF_GLYPH.borrow().as_ref(), x + sz * 0.5, y + sz * 0.5, sz * 0.5, p.sub, a);
}

pub(super) fn st_hit_icon_draw(hh: &StHit, x: f32, y: f32, sz: f32) {
    st_hit_icon_draw_sized(hh, x, y, sz, 1.0, s(56.0));
}

fn st_hit_icon_draw_sized(hh: &StHit, x: f32, y: f32, sz: f32, a: f32, decode_px: i32) {
    let p = PALETTE.borrow();
    if hh.kind == ST_HIT_CALC || hh.kind == ST_HIT_CMD {
        let g: u16 = if hh.kind == ST_HIT_CALC { 0xE8EF } else { 0xE756 };
        glyph(g, TF_GLYPH_MD.borrow().as_ref(), x + sz * 0.5, y + sz * 0.5, sz * 0.56, p.glyph, a);
        return;
    }
    let not_loaded = START.index
        .borrow()
        .get(hh.reference as usize)
        .is_some_and(|ix| !ix.icon_tried);
    if hh.kind == ST_HIT_APP_INDEX && not_loaded {
        start_icon_want(hh.reference, decode_px);
        fill_rr(x, y, x + sz, y + sz, sz * 0.25, p.chip, a);
        return;
    }
    let drawn = st_hit_icon_with(hh, decode_px, |ic| {
        if ic.src.is_some() {
            draw_icon_at(ic, x, y, sz, a);
            true
        } else {
            false
        }
    });
    if !drawn {
        let g = if hh.kind == ST_HIT_SETTING { 0xE713 } else { 0xE71D };
        let col = if hh.kind == ST_HIT_SETTING { p.glyph } else { p.sub };
        let scale = if hh.kind == ST_HIT_SETTING { 0.56 } else { 0.5 };
        glyph(g, TF_GLYPH_MD.borrow().as_ref(), x + sz * 0.5, y + sz * 0.5, sz * scale, col, a);
    }
}

pub(super) fn draw_all_app_icon(rf: StAllAppRef, x: f32, y: f32, sz: f32, decode_px: i32) {
    let p = PALETTE.borrow();
    if rf.kind == 0 {
        let hit = StHit {
            kind: ST_HIT_APP_INDEX,
            reference: rf.reference,
            score: 0,
            match_pos: -1,
            match_len: 0,
            order: 0,
        };
        st_hit_icon_draw_sized(&hit, x, y, sz, 1.0, decode_px);
    } else {
        let drawn = {
            let mut apps = APPS.borrow_mut();
            match apps.get_mut(rf.reference as usize) {
                Some(app) if app.icon.src.is_some() => {
                    draw_icon_at(&mut app.icon, x, y, sz, 1.0);
                    true
                }
                _ => false,
            }
        };
        if !drawn {
            glyph(0xE71D, TF_GLYPH_MD.borrow().as_ref(), x + sz * 0.5, y + sz * 0.5, sz * 0.5, p.sub, 1.0);
        }
    }
}
