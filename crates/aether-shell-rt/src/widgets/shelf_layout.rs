//! What can be added to the desktop: the kinds and their cards.

use aether_schema::widget_catalog::{BUILTIN_WIDGETS, Cat};
use crate::win::sf;
use super::designs::design_size;
use super::face_calendar::cal_rows;
use super::history::wg_kind;
use super::state::WG;
use super::studio_shots::widget_first_style;

/// How near a widget has to be before it lines up with another one.
pub(super) const PULL: f32 = 7.0;

pub(super) const GAL_SECTIONS: [(&str, u16, Option<Cat>); 9] = [
    ("All widgets", 0xF246, None),
    ("On your desktop", 0xE73E, None),
    ("Taskbar", 0xE7C4, None),
    ("Clocks", 0xE823, Some(Cat::Clock)),
    ("Calendar", 0xE787, Some(Cat::Calendar)),
    ("System", 0xE9D9, Some(Cat::System)),
    ("Work", 0xE73A, Some(Cat::Work)),
    ("Media & controls", 0xE8D6, Some(Cat::Media)),
    ("Weather & more", 0xE753, Some(Cat::World)),
];


pub(super) struct GalCard {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) on: bool,
    /// Base size of the widget (px).
    pub(super) size: (f32, f32),
    pub(super) cat: Option<Cat>,
}

pub(super) fn gallery_cards() -> Vec<GalCard> {
    let board = WG.board.borrow();
    let mut out: Vec<GalCard> = BUILTIN_WIDGETS
        .iter()
        .map(|d| {
            let (w, h) = if let Some((w, h)) = design_size(d.id, widget_first_style(d.id).design) { (sf(w), sf(h)) } else if d.id == "calendar" { (sf(300.0), sf(78.0) + cal_rows() as f32 * sf(26.0)) } else {
                let (w, h) = d.size.base_dips();
                (sf(w as f32), sf(h as f32))
            };
            GalCard {
                id: d.id.into(),
                title: d.label.into(),
                on: board.get(d.id).map_or(d.default_enabled, |p| p.enabled) || board.items.iter().any(|p| p.enabled && wg_kind(&p.id) == d.id),
                size: (w, h),
                cat: Some(d.cat),
            }
        })
        .collect();
    for sp in WG.external.borrow().iter() {
        let (w, h) = sp.size.base_dips();
        out.push(GalCard {
            id: sp.id.clone(),
            title: sp.title.clone(),
            on: board.get(&sp.id).is_none_or(|p| p.enabled),
            size: (sf(w as f32), sf(h as f32)),
            cat: None,
        });
    }
    out
}

/// The widgets of a section that match the search.
pub(super) fn gallery_section(all: Vec<GalCard>, sec: usize, find: &str) -> Vec<GalCard> {
    let find = find.trim().to_lowercase();
    all.into_iter()
        .filter(|c| match sec {
            0 => true,
            1 => c.on,
            _ => c.cat == GAL_SECTIONS[sec].2,
        })
        .filter(|c| {
            // In the chosen language and in English.
            find.is_empty() || [c.title.to_lowercase(), crate::lang::tr(&c.title).to_lowercase()].iter().any(|t| t.contains(&find))
        })
        .collect()
}
