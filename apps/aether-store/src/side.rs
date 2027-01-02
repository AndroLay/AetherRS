//! What stands around the pages: the list on the left, the line at the bottom that says what happened, and the menu.

use aether_core::lang::tr;
use aether_core::uia::Role;
use aether_ui::widgets::draw_sidebar_item;
use aether_ui::{ButtonKind, Field, FontSpec, IconId, MenuEntry, Rect, SidebarItem, Size, ThemeTokens};

use crate::catalog::{StoreNav, SyncStatus};
use crate::page::{Button, Page, StoreHit};

pub const WIDTH: f32 = 232.0;
/// The text field of the search.
pub const SEARCH: u16 = 1;
const SEARCH_AT: Rect = Rect { x: 14.0, y: 68.0, w: WIDTH - 28.0, h: 32.0 };

pub mod menu {
    pub const FOLDER: u32 = 1;
    pub const GO_BACK: u32 = 2;
    pub const REPORT: u32 = 3;
    pub const SCAN: u32 = 4;
    pub const BACK_UP: u32 = 5;
    pub const RESTORE: u32 = 6;
}

pub fn menu_entries() -> Vec<MenuEntry> {
    let one = |id, label: &str, icon| MenuEntry::Action {
        id,
        label: tr(label).into_owned(),
        shortcut: None,
        icon: Some(icon),
        checked: false,
        has_submenu: false,
    };
    vec![
        one(menu::SCAN, "Install .aetherpack files", IconId::Download),
        one(menu::FOLDER, "Open the Store folder", IconId::Folder),
        one(menu::GO_BACK, "Back to the look before", IconId::Undo),
        one(menu::BACK_UP, "Back up my setup", IconId::Download),
        one(menu::RESTORE, "Restore my setup from the backup", IconId::Undo),
        MenuEntry::Separator,
        one(menu::REPORT, "Report a problem on GitHub", IconId::ExternalLink),
    ]
}

/// The search is a text field of Windows on top of the picture.
pub fn search_field(th: &ThemeTokens, text: &str) -> Field {
    Field {
        id: SEARCH,
        at: Rect::new(SEARCH_AT.x + 32.0, SEARCH_AT.y + 2.0, SEARCH_AT.w - 42.0, SEARCH_AT.h - 4.0),
        text: text.into(),
        hint: tr("Search packs").into_owned(),
        lines: false,
        size: 13.0,
        ink: th.text_primary,
        ground: th.input_bg.over(th.sidebar_bg.over(th.bg_top)),
    }
}

fn icon(nav: StoreNav) -> IconId {
    match nav {
        StoreNav::Discover => IconId::Discover,
        StoreNav::GlobalThemes => IconId::Palette,
        StoreNav::IconThemes => IconId::Sparkles,
        StoreNav::CursorThemes => IconId::Cursor,
        StoreNav::DesktopWidgets | StoreNav::DockStyles => IconId::Grid,
        StoreNav::NotchStyles => IconId::Notch,
        StoreNav::CommunitySetups => IconId::Users,
        StoreNav::Saved => IconId::Heart,
        StoreNav::Installed => IconId::Check,
    }
}

/// `pages`: every page with something on it, and how much for those that are about this PC.
pub fn draw_sidebar(p: &mut Page, size: Size, nav: StoreNav, typing: bool, pages: &[(StoreNav, usize)], sync: SyncStatus) {
    let (dc, th) = (p.dc, p.th);
    dc.fill_rect(Rect::new(0.0, 0.0, WIDTH, size.h), th.sidebar_bg);
    dc.draw_line(WIDTH, 0.0, WIDTH, size.h, th.sidebar_border, 1.0);
    dc.draw_icon(IconId::Sparkles, Rect::new(16.0, 18.0, 22.0, 22.0), th.accent);
    dc.draw_text("AetherRS Store", Rect::new(44.0, 14.0, 174.0, 22.0), FontSpec::body_semi(), th.text_primary);
    dc.draw_text(concat!("Beta · v", env!("CARGO_PKG_VERSION")), Rect::new(44.0, 34.0, 160.0, 16.0), FontSpec::small(), th.text_muted);

    let (line, thick) = if typing { (th.accent, 1.5) } else { (th.input_border, 1.0) };
    dc.fill_rounded(SEARCH_AT, th.radius_control, th.input_bg);
    dc.stroke_rounded(SEARCH_AT, th.radius_control, line, thick);
    dc.draw_icon(IconId::Search, Rect::new(SEARCH_AT.x + 10.0, SEARCH_AT.center_y() - 7.0, 14.0, 14.0), th.text_muted);
    p.place(SEARCH_AT, StoreHit::Search, Role::Edit, "Search packs");

    let mut nav_y = 112.0;
    let mut drew_lib_sep = false;
    let footer_top = size.h - 122.0;
    for (i, &(n, count)) in pages.iter().enumerate() {
        let is_lib = matches!(n, StoreNav::Saved | StoreNav::Installed);
        if is_lib && !drew_lib_sep && i > 0 && nav_y + 52.0 < footer_top {
            drew_lib_sep = true;
            dc.fill_rect(Rect::new(16.0, nav_y + 4.0, WIDTH - 32.0, 1.0), th.sidebar_border);
            p.say("Library", Rect::new(18.0, nav_y + 10.0, WIDTH - 36.0, 14.0), FontSpec::caption(), th.text_muted);
            nav_y += 28.0;
        }
        let r = Rect::new(10.0, nav_y, WIDTH - 20.0, 32.0);
        if r.bottom() > footer_top {
            break;
        }
        let badge = is_lib.then(|| count.to_string());
        let item = SidebarItem { id: i as u32, label: tr(n.label()).into_owned(), icon: icon(n), badge };
        draw_sidebar_item(dc, th, r, &item, n == nav, p.over(r));
        p.place(r, StoreHit::Nav(n), Role::Tab(n == nav), "");
        nav_y += 35.0;
    }

    dc.fill_rect(Rect::new(14.0, size.h - 118.0, WIDTH - 28.0, 1.0), th.sidebar_border);
    let row = |from: f32| Rect::new(14.0, size.h - from, WIDTH - 28.0, 30.0);
    p.button(row(108.0), &Button::new("Submit a pack", ButtonKind::Secondary, StoreHit::Submit).with(IconId::Plus));
    let (text, dot_col, text_col) = match sync {
        SyncStatus::Synced => ("Online packs are up to date", th.success, th.text_secondary),
        SyncStatus::Checking => ("Looking for online packs...", th.accent, th.text_muted),
        SyncStatus::OfflineLocal => ("Only packs on this PC", th.text_muted, th.text_muted),
    };
    let status_y = size.h - 70.0;
    dc.fill_circle(21.0, status_y + 10.0, 3.0, dot_col);
    p.say(text, Rect::new(30.0, status_y, WIDTH - 44.0, 20.0), FontSpec::caption(), text_col);
    p.button(row(44.0), &Button::new("AetherRS Settings", ButtonKind::Secondary, StoreHit::Settings).with(IconId::Settings));
}

/// The line at the bottom. `asks`: a look is only tried, and can be kept or taken back.
pub fn draw_message(p: &mut Page, area: Rect, text: &str, asks: bool) {
    let (dc, th) = (p.dc, p.th);
    let bar = Rect::new(area.x + 24.0, area.bottom() - 54.0, (area.w - 48.0).max(280.0), 40.0);
    dc.fill_rounded(bar, 10.0, th.glass_bg.over(th.bg_bottom));
    dc.stroke_rounded(bar, 10.0, th.accent.with_alpha(0.5), 1.0);
    p.place(bar, StoreHit::Cover, Role::Text, "");
    let mut right = bar.right() - 14.0;
    if asks {
        let buttons = [
            Button::new("Go back", ButtonKind::Secondary, StoreHit::RevertPreview),
            Button::new("Keep", ButtonKind::Primary, StoreHit::KeepPreview),
        ];
        for b in &buttons {
            let w = p.width(b).max(72.0);
            right -= w;
            p.button(Rect::new(right + 8.0, bar.y + 6.0, w, 28.0), b);
            right -= 8.0;
        }
    }
    dc.draw_text(text, Rect::new(bar.x + 14.0, bar.y, (right - bar.x - 14.0).max(80.0), bar.h), FontSpec::small(), th.text_primary);
}
