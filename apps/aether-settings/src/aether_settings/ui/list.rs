//! Which rows are shown: the page, the search, and what comes new while it is open.

use super::*;

impl App {
    pub(super) fn item(&self, p: usize, i: usize) -> &Item {
        &self.pages[p].items[i]
    }

    pub(super) fn searching(&self) -> bool {
        !self.search.trim().is_empty()
    }

    /// True when the active search results include at least one row from page `id`.
    pub(super) fn search_has_page(&self, id: &str) -> bool {
        self.searching()
            && self
                .entries
                .iter()
                .any(|e| matches!(e, Entry::Row(p, _) if self.pages.get(*p).is_some_and(|pg| pg.id == id)))
    }

    /// Lazily initialize page-backed state (gallery, themes, installed apps) when their rows
    /// become visible through Search, matching normal page navigation.
    pub(super) fn sync_search_pages(&mut self) {
        if !self.searching() {
            return;
        }
        if self.search_has_page("background") && self.gallery.is_empty() && self.videos.is_empty() {
            self.background_opened();
        }
        if self.search_has_page("themes") {
            if let Some(p) = self.pages.iter().position(|p| p.id == "themes") {
                if self.pages[p].items.is_empty() {
                    self.themes_opened();
                    self.entries = self.arranged();
                }
            }
        }
        if (self.search_has_page("installed") || self.search_has_page("updates"))
            && crate::updates::installed::list().is_none()
        {
            crate::updates::installed::look();
        }
    }

    /// Rebuild the row list for the active page or the search results.
    pub(super) fn rebuild(&mut self) {
        if self.searching() || self.pages[self.page].id == model::winlist::PAGE {
            model::winlist::start(self.h);
        }
        self.entries = self.arranged();
        self.sync_search_pages();
        self.near_measure();
        self.measure();
        self.drop = None;
        self.recording = None;
        self.arm = None;
        self.eased.borrow_mut().retain(|k, _| matches!(k.0, NAV | TOAST));
        self.focus = None;
        self.reset_armed = false;
        self.scroll = 0.0;
        self.scroll_to = 0.0;
    }

    /// The rows of the page, or what the search found.
    pub(super) fn arranged(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        let mut last = String::new();
        if self.searching() {
            for (p, pg) in self.pages.iter().enumerate().filter(|(_, pg)| !model::HUBS.iter().any(|h| h.id == pg.id)) {
                for (i, it) in pg.items.iter().enumerate() {
                    if model::matches(pg, it, &self.search) {
                        if last != pg.title {
                            last = pg.title.to_string();
                            out.push(Entry::Head(last.clone()));
                        }
                        out.push(Entry::Row(p, i));
                    }
                }
            }
        } else {
            let pg = &self.pages[self.page];
            if self.setting_up() {
                let only = self.apps_only();
                if self.step.staged(only) {
                    out.push(Entry::Stage);
                }
                for (p, i) in self.step.entries(only, &self.pages) {
                    let g = self.pages[p].items[i].group;
                    if self.step == Step::Apps && g != last {
                        last = g.to_string();
                        out.push(Entry::Head(last.clone()));
                    }
                    out.push(Entry::Row(p, i));
                }
                out.push(Entry::Steps);
                return out;
            }
            if pg.id == "home" {
                out.push(Entry::Hero);
            } else if pg.id == "installed" {
                out.push(Entry::AppMgrBar);
            } else if STAGED.contains(&pg.id) {
                out.push(Entry::Stage);
            }
            let mut last = String::new();
            let mut added_table_head = false;
            for (i, it) in pg.items.iter().enumerate() {
                if pg.id == "installed" && it.group == "Aether App Manager" {
                    continue;
                }
                if !it.group.is_empty() && it.group != last {
                    last = it.group.to_string();
                    out.push(Entry::Head(last.clone()));
                    if pg.id == "installed" && last == "Installed applications" && !added_table_head {
                        out.push(Entry::AppTableHead);
                        added_table_head = true;
                    }
                }
                out.push(Entry::Row(self.page, i));
            }
        }
        out
    }

    /// Where every row stands, and how high it is.
    pub(super) fn measure(&mut self) {
        // A page whose first rows have no heading needs some room under the small desktop.
        let pg_starts_plain = matches!(self.entries.get(1), Some(Entry::Row(..)));
        let mut y = 0.0;
        let mut tops = Vec::with_capacity(self.entries.len());
        let mut heights = Vec::with_capacity(self.entries.len());
        for (n, e) in self.entries.iter().enumerate() {
            let (h, after) = match e {
                Entry::Hero => (HERO_H - 14.0, 0.0),
                Entry::Stage => (STAGE_H, if pg_starts_plain { 14.0 } else { 0.0 }),
                Entry::AppMgrBar => (76.0, 0.0),
                Entry::AppTableHead => (32.0, 0.0),
                // The first heading sits right under the page title; on Installed apps keep it tight right below AppMgrBar.
                Entry::Head(t) => {
                    let tight = n == 0 || (t == "Installed applications" && matches!(self.entries.get(n.saturating_sub(1)), Some(Entry::AppMgrBar)));
                    (if tight { HEAD_H - 14.0 } else { HEAD_H }, 0.0)
                }
                Entry::Row(p, i) => {
                    let it = &self.pages[*p].items[*i];
                    match (&it.kind, it.look) {
                        (Kind::SmartPreset, _) => (MODES_H, 0.0),
                        (Kind::HotspotCard, _) => (258.0, 0.0),
                        (Kind::AccountHero, _) => (116.0, 0.0),
                        (_, Look::SwitchTiles) => (ROW_H + TILE_H + 42.0, 0.0),
                        (Kind::Action(model::Act::ApplyTheme(_)), _) => (LOOK_H, 0.0),
                        (Kind::Action(model::Act::Uninstall(_)), _) if self.pages[*p].id == "installed" && !self.searching() => (54.0, 0.0),
                        (k @ (Kind::Gallery | Kind::Videos), _) => (ROW_H + self.shelf(k).len().div_ceil(model::gallery::ACROSS) as f32 * (PIC_H + PIC_GAP) + 8.0, 0.0),
                        (k, _) if nearby::in_list(k) && self.near_page() => (self.near.height(k), 0.0),
                        _ => (ROW_H, 0.0),
                    }
                }
                Entry::Reset => (RESET_H, 0.0),
                Entry::Steps => (0.0, 0.0),
            };
            tops.push(y);
            heights.push(h);
            y += h + after;
        }
        self.tops = tops;
        self.heights = heights;
        self.total_h = y;
    }

    /// Something changed in Settings > Updates: new rows, same place on the page.
    /// The list of all settings of Windows is there (model::winlist).
    pub(super) fn windows_list_changed(&mut self) {
        let Some(p) = self.pages.iter().position(|p| p.id == model::winlist::PAGE) else { return };
        self.pages[p].items = model::winlist::items();
        if self.page != p && !self.searching() {
            return;
        }
        let (scroll, focus) = (self.scroll, self.focus);
        self.rebuild();
        self.scroll = scroll.min(self.max_scroll());
        self.scroll_to = self.scroll;
        self.focus = focus.filter(|&f| f < self.entries.len());
    }

    pub(super) fn updates_changed(&mut self) {
        let mut need_rebuild = false;
        if let Some(p) = self.pages.iter().position(|p| p.id == "updates") {
            let items = model::update_items();
            let old = &self.pages[p].items;
            let act = |i: &Item| if let Kind::Action(a) = i.kind { Some(a) } else { None };
            let same = old.len() == items.len() && old.iter().zip(&items).all(|(a, b)| a.title == b.title && act(a) == act(b));
            self.pages[p].items = items;
            if !same && (self.page == p || self.searching()) {
                need_rebuild = true;
            }
        }
        if let Some(p) = self.pages.iter().position(|p| p.id == "update_history") {
            let items = model::update_history_items();
            let old = &self.pages[p].items;
            let same = old.len() == items.len() && old.iter().zip(&items).all(|(a, b)| a.title == b.title && a.desc == b.desc);
            self.pages[p].items = items;
            if !same && (self.page == p || self.searching()) {
                need_rebuild = true;
            }
        }
        if !need_rebuild {
            return;
        }
        let (scroll, focus) = (self.scroll, self.focus);
        self.rebuild();
        self.scroll = scroll.min(self.max_scroll());
        self.scroll_to = self.scroll;
        self.focus = focus.filter(|&f| f < self.entries.len());
    }

    /// The rows of the Themes page come from files.
    pub(super) fn themes_opened(&mut self) {
        if let Some(p) = self.pages.iter().position(|p| p.id == "themes") {
            self.pages[p].items = model::theme_items();
        }
    }

    /// The list of apps came, or is sorted in another way.
    pub(super) fn installed_changed(&mut self) {
        let Some(p) = self.pages.iter().position(|p| p.id == "installed") else { return };
        let items = model::installed_items();
        let same = items.len() == self.pages[p].items.len() && items.iter().zip(&self.pages[p].items).all(|(a, b)| a.title == b.title && a.desc == b.desc);
        self.pages[p].items = items;
        if !same && (self.page == p || self.searching()) {
            let at = self.scroll;
            self.rebuild();
            self.scroll = at.min(self.max_scroll());
            self.scroll_to = self.scroll;
        }
    }

    /// The Updates page was opened: look once, without a click.
    pub(super) fn updates_opened(&mut self) {
        if matches!(self.pages[self.page].id, "installed" | "updates") && crate::updates::installed::list().is_none() {
            crate::updates::installed::look();
        }
        if self.pages[self.page].id == "update_history" {
            crate::updates::system::load_history();
            if let Some(p) = self.pages.iter().position(|p| p.id == "update_history") {
                self.pages[p].items = model::update_history_items();
            }
        }
        if self.pages[self.page].id == "updates" {
            use crate::updates::programs::check_apps;
            use crate::updates::kinds::Phase;
            use crate::updates::state::with;
            use crate::updates::system::check_windows;
            let (apps, win) = with(|s| (s.apps == Phase::Idle, s.win == Phase::Idle && s.win_result.is_none()));
            if apps {
                check_apps();
            }
            if win {
                check_windows();
            }
        }
    }

    pub(super) fn set_page(&mut self, i: usize) {
        if i >= self.pages.len() {
            return;
        }
        let changed = i != self.page || self.searching();
        if i != self.page && self.pages[self.page].id == "notch_edit" {
            model::notch_editor::apply_edit(); // what was changed there stays; the next visit starts a new Undo
        }
        self.page = i;
        self.shown = None;
        match self.pages[i].id {
            "themes" => self.themes_opened(),
            "background" => self.background_opened(),
            "performance" => {
                aether_shell_core::programs::gamebar::refresh_async();
                model::perf_stats::refresh_async();
            }
            "notch_edit" => model::notch_editor::begin_edit(&self.store),
            "storage" => {
                model::storage::ensure_drives();
                if !model::storage::snapshot().scanned {
                    model::storage::scan_async();
                }
            }
            "network" | "net_wifi" | "net_wifi_known" | "net_ethernet" | "net_bluetooth" | "net_vpn" | "net_hotspot" | "net_proxy" => {
                model::net_info::refresh_async(true);
                aether_shell_core::quick::hotspot::hotspot_refresh();
                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "net_wifi") {
                    self.pages[pg].items = model::wifi_page_items();
                }
                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "net_wifi_known") {
                    self.pages[pg].items = model::wifi_known_items();
                }
            }
            model::crashes::PAGE => self.crashes_opened(),
            model::cost::PAGE => self.cost_changed(),
            model::history::PAGE => self.history_opened(),
            "about" => {
                crate::about_info::refresh_async(false);
                model::net_info::refresh_async(false);
            }
            model::setup::PAGE => self.setup_opened(),
            _ => self.thumbs.forget(),
        }
        self.search.clear();
        self.caret_on = false;
        self.crumb_open = false;
        if changed {
            self.rebuild();
            self.hot = None;
            self.page_t0 = Some(std::time::Instant::now());
            self.kick_anim();
            self.sky_clock();
            self.updates_opened();
            self.near_opened();
        }
    }

    /// A program was installed, or could not be: say so, and give it its switch.
    pub(super) fn parts_changed(&mut self) {
        let Some((said, ok)) = model::parts::take_result() else { return };
        if let Some(p) = self.pages.iter().position(|p| p.id == "apps") {
            self.pages[p].items = model::pages::programs::page_apps().items;
            self.rebuild_keep_scroll();
        }
        self.set_status(said, ok);
    }

    /// Rebuild the active page while keeping the current scroll offset and focus when possible.
    pub(super) fn rebuild_keep_scroll(&mut self) {
        let (scroll, focus) = (self.scroll, self.focus);
        self.rebuild();
        self.scroll = scroll.min(self.max_scroll());
        self.scroll_to = self.scroll;
        self.focus = focus.filter(|&f| f < self.entries.len());
    }

    /// Refresh gallery items, thumbnail cache, and desktop preview immediately after any background change.
    pub(super) fn refresh_background(&mut self, forget_thumbs: bool) {
        self.store.clear_cache();
        self.wallpaper.invalidate();
        let next_gallery = model::gallery();
        let next_in_use = next_gallery.iter().position(|p| model::in_use(p));
        let next_videos = model::videos();
        let changed = next_gallery != self.gallery || next_in_use != self.in_use || next_videos != self.videos;
        self.videos = next_videos;
        self.look_for_videos();
        if forget_thumbs || changed {
            if forget_thumbs {
                self.thumbs.forget();
            }
            self.gallery = next_gallery;
            self.in_use = next_in_use;
            self.measure();
            self.scroll = self.scroll.min(self.max_scroll());
            self.scroll_to = self.scroll;
        }
    }

    /// Why a row is locked, e.g. "Only applies when Notch is on".
    pub(super) fn req_reason(&self, it: &Item) -> String {
        let Some(r) = it.req else { return String::new() };
        let dep = self.pages.iter().flat_map(|p| p.items.iter()).find(|d| d.sec == r.sec && d.key == r.key);
        match dep {
            Some(d) => match &d.kind {
                Kind::Choice { opts, .. } => {
                    if let Some(not) = r.want.strip_prefix('!') {
                        let label = opts.iter().find(|(v, _)| *v == not).map_or(not, |(_, l)| *l);
                        return format!("Not used while {} is {}", d.title, label);
                    }
                    let label = opts.iter().find(|(v, _)| *v == r.want).map_or(r.want, |(_, l)| *l);
                    format!("Set {} to {} to use this", d.title, label)
                }
                _ => format!("Turn {} {} to use this", if r.want == "1" { "on" } else { "off" }, d.title),
            },
            None => "Not available".into(),
        }
    }

    /// `WM_WIFI`: other networks, or an attempt to join has ended.
    pub(super) fn wifi_changed(&mut self) {
        use aether_shell_core::devices::wifi::Outcome::*;
        match aether_shell_core::devices::wifi::take_outcome() {
            Some(Connected(n)) => self.set_status(format!("Connected: {n}"), true),
            Some(WrongPassword(n)) => self.set_status(format!("Wrong password: {n}"), false),
            Some(Failed(n)) => self.set_status(format!("Could not connect: {n}"), false),
            None => {}
        }
        self.near_changed();
    }

    /// The pages in the sidebar, and the one of them that is open or holds the open page.
    /// In `Apps only` mode, desktop-shell-only hubs/pages stay hidden while Personalization, Apps, and Files stay accessible.
    pub(super) fn nav(&self) -> (Vec<usize>, usize) {
        let apps_only = model::smart_preset_state(&self.store) == 2;
        let hide_in_apps_only = |id: &str| matches!(id, "dock" | "notch" | "notch_edit" | "widgets");
        let all: Vec<usize> = (0..self.pages.len())
            .filter(|i| model::hub_of(self.pages[*i].id).is_none() && !(apps_only && hide_in_apps_only(self.pages[*i].id)))
            .collect();
        let here = model::sidebar_root(self.pages[self.page].id);
        let at = all.iter().position(|i| self.pages[*i].id == here).unwrap_or(0);
        (all, at)
    }

    /// Full ancestor page-index chain from top-level sidebar category down to current page (Part H1).
    pub(super) fn breadcrumb_chain(&self) -> Vec<usize> {
        if self.searching() {
            return Vec::new();
        }
        let mut chain = vec![self.page];
        let mut cur = self.pages[self.page].id;
        for _ in 0..6 {
            let Some(parent) = model::hub_of(cur) else { break };
            if let Some(pi) = self.pages.iter().position(|p| p.id == parent) {
                chain.push(pi);
                cur = parent;
            } else {
                break;
            }
        }
        chain.reverse();
        chain
    }

    /// The page this one was opened from.
    pub(super) fn up(&self) -> Option<usize> {
        let hub = model::hub_of(self.pages[self.page].id).filter(|_| !self.searching())?;
        self.pages.iter().position(|p| p.id == hub)
    }

    /// Which videos are gone. Not asked while drawing: a drive in the network can take its time.
    pub(super) fn look_for_videos(&mut self) {
        self.videos_gone = self.videos.iter().filter(|p| !p.is_file()).cloned().collect();
    }

    /// The Background page was opened, or another picture is on the desktop.
    pub(super) fn background_opened(&mut self) {
        self.videos = model::videos();
        self.look_for_videos();
        self.live_note = model::gallery::live_text();
        self.gallery = model::gallery();
        self.in_use = self.gallery.iter().position(|p| model::in_use(p));
    }
}
