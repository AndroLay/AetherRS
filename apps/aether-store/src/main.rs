//! AetherRS Store v2 (`aetherstore.exe`) — borderless indigo-Mica Community Hub on `crates/aether-ui`.

#![windows_subsystem = "windows"]
#![deny(unsafe_op_in_unsafe_fn)]

mod catalog;
mod ops;
mod preview;
mod views;

use std::sync::{Arc, Mutex};
use std::thread;

use aether_ui::widgets::{
    draw_button, draw_search_box, draw_sidebar_item,
};
use aether_ui::{
    run_window, AetherApp, ButtonKind, CursorKind, DrawCtx, Effect, FontSpec, GlassMenu, IconId,
    MenuEntry, MouseBtn, Rect, ScrollArea, ScrollMode, SearchBoxState, SidebarItem, UiEvent,
    WindowConfig, WindowCtx,
};

use crate::catalog::{
    builtin_packs, fetch_github_catalog, load_cached_revoked, FilterTag, RevokedList, StoreNav,
    StorePack, SyncStatus,
};
use crate::ops::{
    export_setup_backup, install_and_apply, install_local_aetherpack, is_installed,
    notify_shell_reload, open_aether_settings, open_github_url, open_store_folder,
    restore_setup_backup, revert_previous_look,
};
use crate::preview::PreviewSlide;
use crate::views::{draw_detail_page, draw_discover_page, HitRect, StoreHit};

const SIDEBAR_W: f32 = 232.0;
const CATALOG_REPO_SUBMIT: &str = "https://github.com/AndroLay/AetherRS/issues/new/choose";
const CATALOG_REPO_DISCUSS: &str = "https://github.com/AndroLay/AetherRS/discussions";
const CATALOG_REPO_ISSUES: &str = "https://github.com/AndroLay/AetherRS/issues";

struct StoreApp {
    packs: Vec<StorePack>,
    nav: StoreNav,
    filter: FilterTag,
    selected_pack: Option<usize>,
    slide: PreviewSlide,
    search: SearchBoxState,
    scroll: ScrollArea,
    menu: GlassMenu,
    bookmarks: Vec<String>,
    hover: (f32, f32),
    hits: Vec<HitRect>,
    status_toast: Option<String>,
    live_preview_active: bool,
    sync_status: Arc<Mutex<SyncStatus>>,
    revoked: Arc<Mutex<RevokedList>>,
    online_inbox: Arc<Mutex<Option<catalog::ParsedCatalog>>>,
    remote_sources: catalog::RemoteSourceMap,
}

impl StoreApp {
    fn new() -> Self {
        let sync_status = Arc::new(Mutex::new(SyncStatus::Checking));
        let revoked = Arc::new(Mutex::new(load_cached_revoked()));
        let online_inbox = Arc::new(Mutex::new(None));
        let sync_bg = Arc::clone(&sync_status);
        let rev_bg = Arc::clone(&revoked);
        let inbox_bg = Arc::clone(&online_inbox);
        let _ = thread::Builder::new()
            .name("store-catalog-sync".into())
            .spawn(move || {
                let res = fetch_github_catalog();
                if let Ok(mut guard) = sync_bg.lock() {
                    *guard = res.status;
                }
                if let Ok(mut rguard) = rev_bg.lock() {
                    *rguard = res.revoked;
                }
                if !res.online_packs.is_empty() {
                    if let Ok(mut ig) = inbox_bg.lock() {
                        *ig = Some((res.online_packs, res.remote_sources));
                    }
                }
            });

        let mut status_toast = None;
        if let Some(arg) = std::env::args().nth(1) {
            let p = std::path::PathBuf::from(arg);
            if p.is_file() {
                let rev_snap = revoked.lock().map(|g| g.clone()).unwrap_or_default();
                status_toast = Some(match install_local_aetherpack(&p, &rev_snap) {
                    Ok(m) | Err(m) => m,
                });
            }
        }

        Self {
            packs: builtin_packs(),
            // `--tab=dock` from Edit Desktop.
            nav: std::env::args().skip(1).find_map(|a| a.strip_prefix("--tab=").map(crate::catalog::parse_nav_str)).unwrap_or(StoreNav::Discover),
            filter: FilterTag::Trending,
            selected_pack: None,
            slide: PreviewSlide::Desktop,
            search: SearchBoxState::default(),
            scroll: ScrollArea::new(ScrollMode::OverlayAutoHide),
            menu: GlassMenu::default(),
            bookmarks: Vec::new(),
            hover: (-1.0, -1.0),
            hits: Vec::new(),
            status_toast,
            live_preview_active: false,
            sync_status,
            revoked,
            online_inbox,
            remote_sources: std::collections::HashMap::new(),
        }
    }

    fn merge_online_catalog(&mut self) {
        let incoming = self.online_inbox.lock().ok().and_then(|mut g| g.take());
        if let Some((online_packs, remotes)) = incoming {
            for p in online_packs {
                if !self.packs.iter().any(|existing| existing.id == p.id) {
                    self.packs.push(p);
                }
            }
            self.remote_sources.extend(remotes);
        }
    }

    fn revoked_snapshot(&self) -> RevokedList {
        self.revoked.lock().map(|g| g.clone()).unwrap_or_default()
    }

    fn filtered_indices(&self) -> Vec<usize> {
        let q = self.search.query.trim().to_ascii_lowercase();
        let mut out: Vec<usize> = self
            .packs
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                let nav_ok = match self.nav {
                    StoreNav::Discover => true,
                    StoreNav::Installed => is_installed(p),
                    other => p.nav == other,
                };
                if !nav_ok {
                    return false;
                }
                if !q.is_empty() {
                    let hay = format!(
                        "{} {} {} {}",
                        p.name,
                        p.creator,
                        p.summary,
                        p.tags.join(" ")
                    )
                    .to_ascii_lowercase();
                    if !hay.contains(&q) {
                        return false;
                    }
                }
                match self.filter {
                    FilterTag::StaffPicks => p.verified,
                    FilterTag::TopCreators => p.rating >= 4.85,
                    _ => true,
                }
            })
            .map(|(i, _)| i)
            .collect();
        if self.nav == StoreNav::Discover && self.filter == FilterTag::NewThisWeek {
            out.reverse();
        }
        out
    }

    fn content_area(ctx: &WindowCtx) -> Rect {
        Rect::new(
            SIDEBAR_W,
            38.0,
            (ctx.size.w - SIDEBAR_W).max(320.0),
            (ctx.size.h - 38.0).max(240.0),
        )
    }

    fn sidebar_items(&self) -> Vec<SidebarItem> {
        let installed_count = self.packs.iter().filter(|p| is_installed(p)).count();
        StoreNav::ALL
            .into_iter()
            .enumerate()
            .map(|(idx, nav)| SidebarItem {
                id: idx as u32,
                label: nav.label().into(),
                icon: match nav {
                    StoreNav::Discover => IconId::Discover,
                    StoreNav::GlobalThemes => IconId::Palette,
                    StoreNav::IconThemes => IconId::Sparkles,
                    StoreNav::CursorThemes => IconId::Cursor,
                    StoreNav::DesktopWidgets => IconId::Grid,
                    StoreNav::NotchStyles => IconId::Notch,
                    StoreNav::DockStyles => IconId::Grid,
                    StoreNav::CommunitySetups => IconId::Users,
                    StoreNav::Installed => IconId::Check,
                },
                badge: if nav == StoreNav::Installed {
                    Some(installed_count.to_string())
                } else {
                    None
                },
            })
            .collect()
    }

    fn handle_hit(&mut self, hit: StoreHit, x: f32, y: f32) {
        match hit {
            StoreHit::Back => {
                self.selected_pack = None;
                self.scroll.jump_y(0.0);
            }
            StoreHit::Filter(tag) => {
                self.filter = tag;
                self.scroll.jump_y(0.0);
            }
            StoreHit::OpenPack(idx) => {
                self.selected_pack = Some(idx);
                self.slide = PreviewSlide::Desktop;
                self.scroll.jump_y(0.0);
            }
            StoreHit::InstallApply(idx) => {
                self.merge_online_catalog();
                if let Some(p) = self.packs.get(idx).cloned() {
                    let rev = self.revoked_snapshot();
                    self.live_preview_active = false;
                    if let Some((url, sha)) = self.remote_sources.get(&p.id).cloned() {
                        match ops::download_and_install_remote_pack(&url, sha.as_deref(), &rev) {
                            Ok(dl_msg) => {
                                self.status_toast = Some(if !p.apply_ini.is_empty() {
                                    install_and_apply(&p, false, &rev)
                                } else {
                                    dl_msg
                                });
                            }
                            Err(e) => self.status_toast = Some(e),
                        }
                    } else {
                        self.status_toast = Some(install_and_apply(&p, false, &rev));
                    }
                }
            }
            StoreHit::LivePreview(idx) => {
                if let Some(p) = self.packs.get(idx) {
                    let rev = self.revoked_snapshot();
                    if rev.is_revoked(&p.id, None) {
                        self.live_preview_active = false;
                        self.status_toast = Some(install_and_apply(p, true, &rev));
                    } else {
                        self.live_preview_active = true;
                        self.status_toast = Some(install_and_apply(p, true, &rev));
                    }
                }
            }
            StoreHit::Bookmark(idx) => {
                if let Some(p) = self.packs.get(idx) {
                    if let Some(pos) = self.bookmarks.iter().position(|b| b == &p.id) {
                        self.bookmarks.remove(pos);
                    } else {
                        self.bookmarks.push(p.id.clone());
                    }
                }
            }
            StoreHit::Slide(sl) => self.slide = sl,
            StoreHit::EditDesktop => {
                notify_shell_reload(true);
                self.status_toast = Some("Opened Desktop Studio v2.".into());
            }
            StoreHit::OverflowMenu => {
                self.menu.show(
                    x - 190.0,
                    y + 8.0,
                    vec![
                        MenuEntry::Action {
                            id: 4,
                            label: "Scan Local .aetherpack Files".into(),
                            shortcut: None,
                            icon: Some(IconId::Download),
                            checked: false,
                            has_submenu: false,
                        },
                        MenuEntry::Action {
                            id: 1,
                            label: "Browse Local Store Folder".into(),
                            shortcut: None,
                            icon: Some(IconId::Folder),
                            checked: false,
                            has_submenu: false,
                        },
                        MenuEntry::Action {
                            id: 2,
                            label: "Revert to Previous Look".into(),
                            shortcut: None,
                            icon: Some(IconId::Undo),
                            checked: false,
                            has_submenu: false,
                        },
                        MenuEntry::Action {
                            id: 5,
                            label: "Backup Current Setup (.aetherbackup)".into(),
                            shortcut: None,
                            icon: Some(IconId::Download),
                            checked: false,
                            has_submenu: false,
                        },
                        MenuEntry::Action {
                            id: 6,
                            label: "Restore Saved Setup Backup".into(),
                            shortcut: None,
                            icon: Some(IconId::Undo),
                            checked: false,
                            has_submenu: false,
                        },
                        MenuEntry::Separator,
                        MenuEntry::Action {
                            id: 3,
                            label: "Report Issue on GitHub".into(),
                            shortcut: None,
                            icon: Some(IconId::Info),
                            checked: false,
                            has_submenu: false,
                        },
                    ],
                );
            }
            StoreHit::WriteReview(idx) | StoreHit::OpenGitHub(idx) => {
                let url = self
                    .packs
                    .get(idx)
                    .and_then(|p| p.discussion_id)
                    .map(|id| format!("{CATALOG_REPO_DISCUSS}/{id}"))
                    .unwrap_or_else(|| CATALOG_REPO_DISCUSS.to_string());
                let _ = open_github_url(&url);
            }
            StoreHit::KeepPreview => {
                if let Some(idx) = self.selected_pack {
                    if let Some(p) = self.packs.get(idx) {
                        let rev = self.revoked_snapshot();
                        self.status_toast = Some(install_and_apply(p, false, &rev));
                    }
                }
                self.live_preview_active = false;
            }
            StoreHit::RevertPreview => {
                self.live_preview_active = false;
                self.status_toast = Some(match revert_previous_look() {
                    Ok(m) | Err(m) => m,
                });
            }
        }
    }
}

impl AetherApp for StoreApp {
    fn on_event(&mut self, ctx: &WindowCtx, ev: UiEvent, effects: &mut Vec<Effect>) {
        match ev {
            UiEvent::PointerMove { x, y, .. } => {
                self.hover = (x, y);
                if self.menu.open {
                    self.menu.hovered_index = self.menu.hit_test(x, y, ctx.size.w, ctx.size.h).map(|(i, _)| i);
                    effects.push(Effect::Redraw);
                    return;
                }
                if self.scroll.on_pointer_move(x, y) {
                    effects.push(Effect::Animate(true));
                }
                let search_r = Rect::new(14.0, 68.0, SIDEBAR_W - 28.0, 32.0);
                let over_hit = self.hits.iter().any(|h| h.rect.contains(x, y));
                effects.push(Effect::SetCursor(if search_r.contains(x, y) {
                    CursorKind::Beam
                } else if over_hit {
                    CursorKind::Hand
                } else {
                    CursorKind::Arrow
                }));
                effects.push(Effect::Redraw);
            }
            UiEvent::PointerDown { x, y, btn: MouseBtn::Left, .. } => {
                if self.menu.open {
                    if let Some((_, id)) = self.menu.hit_test(x, y, ctx.size.w, ctx.size.h) {
                        match id {
                            4 => {
                                let dir = crate::catalog::store_root().join("inbox");
                                let _ = std::fs::create_dir_all(&dir);
                                let mut installed = 0usize;
                                let mut last_msg = format!(
                                    "Drop .aetherpack files into {} then click Scan.",
                                    dir.display()
                                );
                                if let Ok(rd) = std::fs::read_dir(&dir) {
                                    for entry in rd.flatten() {
                                        let p = entry.path();
                                        if p.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("aetherpack")) {
                                            let rev = self.revoked_snapshot();
                                            match install_local_aetherpack(&p, &rev) {
                                                Ok(m) => {
                                                    installed += 1;
                                                    last_msg = m;
                                                }
                                                Err(e) => last_msg = e,
                                            }
                                        }
                                    }
                                }
                                if installed > 1 {
                                    last_msg = format!("Installed {installed} validated .aetherpack bundles.");
                                }
                                self.status_toast = Some(last_msg);
                            }
                            1 => open_store_folder(),
                            2 => {
                                self.live_preview_active = false;
                                self.status_toast = Some(match revert_previous_look() {
                                    Ok(m) | Err(m) => m,
                                });
                            }
                            5 => {
                                self.status_toast = Some(match export_setup_backup() {
                                    Ok(m) | Err(m) => m,
                                });
                            }
                            6 => {
                                self.live_preview_active = false;
                                self.status_toast = Some(match restore_setup_backup() {
                                    Ok(m) | Err(m) => m,
                                });
                            }
                            3 => {
                                let _ = open_github_url(CATALOG_REPO_ISSUES);
                            }
                            _ => {}
                        }
                    }
                    self.menu.close();
                    effects.push(Effect::Redraw);
                    return;
                }

                let search_r = Rect::new(14.0, 68.0, SIDEBAR_W - 28.0, 32.0);
                self.search.focused = search_r.contains(x, y);

                if self.scroll.on_pointer_down(x, y) {
                    effects.push(Effect::Capture(true));
                    effects.push(Effect::Animate(true));
                    effects.push(Effect::Redraw);
                    return;
                }

                // Sidebar nav clicks
                for (i, nav) in StoreNav::ALL.into_iter().enumerate() {
                    let r = Rect::new(10.0, 112.0 + i as f32 * 36.0, SIDEBAR_W - 20.0, 32.0);
                    if r.contains(x, y) {
                        self.nav = nav;
                        self.selected_pack = None;
                        self.scroll.jump_y(0.0);
                        effects.push(Effect::Redraw);
                        return;
                    }
                }

                // Sidebar footer buttons
                let btn_submit = Rect::new(14.0, ctx.size.h - 108.0, SIDEBAR_W - 28.0, 32.0);
                if btn_submit.contains(x, y) {
                    let _ = open_github_url(CATALOG_REPO_SUBMIT);
                    return;
                }
                let btn_settings = Rect::new(14.0, ctx.size.h - 44.0, SIDEBAR_W - 28.0, 32.0);
                if btn_settings.contains(x, y) {
                    open_aether_settings();
                    return;
                }

                // Content hits (iterate in reverse so floating banners win over cards underneath)
                if let Some(found) = self.hits.iter().rev().find(|h| h.rect.contains(x, y)).map(|h| h.hit) {
                    self.handle_hit(found, x, y);
                    effects.push(Effect::Redraw);
                }
            }
            UiEvent::PointerUp { btn: MouseBtn::Left, .. } => {
                if self.scroll.on_pointer_up() {
                    effects.push(Effect::Capture(false));
                    effects.push(Effect::Animate(true));
                    effects.push(Effect::Redraw);
                }
            }
            UiEvent::Wheel { delta, .. } => {
                if self.scroll.wheel_y(-delta * 96.0) {
                    effects.push(Effect::Animate(true));
                    effects.push(Effect::Redraw);
                }
            }
            UiEvent::Char(c) => {
                if self.search.on_char(c) {
                    self.selected_pack = None;
                    self.scroll.jump_y(0.0);
                    effects.push(Effect::Redraw);
                }
            }
            UiEvent::KeyDown { vk: 0x1B, .. } => {
                if self.menu.open {
                    self.menu.close();
                } else if self.selected_pack.is_some() {
                    self.selected_pack = None;
                }
                effects.push(Effect::Redraw);
            }
            UiEvent::Tick(dt) => {
                let going = self.scroll.step(dt);
                effects.push(Effect::Animate(going));
                effects.push(Effect::Redraw);
            }
            UiEvent::Resize(_) | UiEvent::ThemeChanged => effects.push(Effect::Redraw),
            _ => {}
        }
    }

    fn on_paint(&mut self, dc: &DrawCtx, ctx: &WindowCtx) {
        self.merge_online_catalog();
        let th = &ctx.theme;
        dc.draw_indigo_mica_bg(Rect::new(0.0, 0.0, ctx.size.w, ctx.size.h), th);

        // Left Sidebar (100% parity with aethersettings.exe)
        let sb = Rect::new(0.0, 0.0, SIDEBAR_W, ctx.size.h);
        dc.fill_rect(sb, th.sidebar_bg);
        dc.draw_line(sb.right(), 0.0, sb.right(), ctx.size.h, th.sidebar_border, 1.0);
        dc.draw_icon(IconId::Sparkles, Rect::new(16.0, 18.0, 22.0, 22.0), th.accent);
        dc.draw_text("AetherRS Store", Rect::new(44.0, 14.0, 174.0, 22.0), FontSpec::body_semi(), th.text_primary);
        dc.draw_text(
            concat!("Beta · v", env!("CARGO_PKG_VERSION")),
            Rect::new(44.0, 34.0, 160.0, 16.0),
            FontSpec::small(),
            th.text_muted,
        );

        draw_search_box(
            dc,
            th,
            Rect::new(14.0, 68.0, SIDEBAR_W - 28.0, 32.0),
            &self.search,
            "Search themes, widgets...",
        );

        let items = self.sidebar_items();
        for (i, item) in items.iter().enumerate() {
            let r = Rect::new(10.0, 112.0 + i as f32 * 36.0, SIDEBAR_W - 20.0, 32.0);
            let active = StoreNav::ALL[i] == self.nav;
            draw_sidebar_item(dc, th, r, item, active, r.contains(self.hover.0, self.hover.1));
        }

        // Bottom Utility Footer
        let btn_submit = Rect::new(14.0, ctx.size.h - 108.0, SIDEBAR_W - 28.0, 32.0);
        draw_button(
            dc,
            th,
            btn_submit,
            "Submit Pack",
            Some(IconId::Plus),
            ButtonKind::Secondary,
            btn_submit.contains(self.hover.0, self.hover.1),
            false,
            false,
        );
        let sync_state = self.sync_status.lock().map(|g| *g).unwrap_or(SyncStatus::OfflineLocal);
        let (sync_lbl, sync_col) = match sync_state {
            SyncStatus::Synced => ("GitHub Catalog · Synced ✓", th.success),
            SyncStatus::Checking => ("GitHub Catalog · Syncing...", th.text_muted),
            SyncStatus::OfflineLocal => ("Offline · Local Mode", th.text_muted),
        };
        dc.draw_text(sync_lbl, Rect::new(18.0, ctx.size.h - 70.0, SIDEBAR_W - 36.0, 20.0), FontSpec::caption(), sync_col);
        let btn_settings = Rect::new(14.0, ctx.size.h - 44.0, SIDEBAR_W - 28.0, 32.0);
        draw_button(
            dc,
            th,
            btn_settings,
            "AetherRS Settings",
            Some(IconId::Settings),
            ButtonKind::Ghost,
            btn_settings.contains(self.hover.0, self.hover.1),
            false,
            false,
        );

        // Main Scrollable Content Stage
        let area = Self::content_area(ctx);
        let filtered = self.filtered_indices();
        let mut new_hits = Vec::new();
        let mut content_h = area.h;
        dc.clipped(area, || {
            let (ch, h) = if let Some(idx) = self.selected_pack {
                let rev = self.revoked_snapshot();
                let is_rev = rev.is_revoked(&self.packs[idx].id, None);
                draw_detail_page(dc, th, area, self.scroll.offset_y, idx, &self.packs[idx], is_rev, self.slide, self.hover)
            } else {
                draw_discover_page(
                    dc,
                    th,
                    area,
                    self.scroll.offset_y,
                    self.nav,
                    self.filter,
                    &self.packs,
                    &filtered,
                    &self.bookmarks,
                    self.hover,
                )
            };
            content_h = ch;
            new_hits = h;
        });
        self.scroll.set_bounds(area, content_h);
        self.scroll.draw(dc, th, None);

        // Non-blocking Live Preview / Status Toast Bar
        if let Some(msg) = &self.status_toast {
            let bar = Rect::new(area.x + 24.0, ctx.size.h - 54.0, (area.w - 48.0).max(280.0), 40.0);
            dc.fill_rounded(bar, 10.0, th.glass_bg);
            dc.stroke_rounded(bar, 10.0, th.accent.with_alpha(0.5), 1.0);
            dc.draw_text(msg, Rect::new(bar.x + 14.0, bar.y, bar.w - 210.0, bar.h), FontSpec::small(), th.text_primary);
            if self.live_preview_active {
                let keep = Rect::new(bar.right() - 168.0, bar.y + 6.0, 72.0, 28.0);
                let rev = Rect::new(bar.right() - 88.0, bar.y + 6.0, 76.0, 28.0);
                draw_button(dc, th, keep, "Keep", None, ButtonKind::Primary, keep.contains(self.hover.0, self.hover.1), false, false);
                draw_button(dc, th, rev, "Revert", None, ButtonKind::Secondary, rev.contains(self.hover.0, self.hover.1), false, false);
                new_hits.push(HitRect { rect: keep, hit: StoreHit::KeepPreview });
                new_hits.push(HitRect { rect: rev, hit: StoreHit::RevertPreview });
            }
        }

        self.hits = new_hits;
        self.menu.draw(dc, th, ctx.size.w, ctx.size.h);
    }
}

fn main() {
    aether_core::crash::install_crash_hook("aetherstore");
    let mut cfg = WindowConfig::new("AetherRSStoreV2Class", "AetherRS Store");
    cfg.persist_key = Some("StoreWindow".into());
    cfg.width = 1160;
    cfg.height = 760;
    cfg.min_width = 760;
    cfg.min_height = 560;
    let _ = run_window(cfg, StoreApp::new());
}
