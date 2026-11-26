//! Table contents for each page, sorting, input (click, keyboard, scroll), buttons, and the context menu.

use std::cmp::Ordering;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::actions;
use super::model::{Group, Kind};
use super::ui::{page_index, redraw, with_app, App, Btn, Hit, Page, PAGES, ROW_H};

pub(super) struct Col {
    pub title: &'static str,
    /// Large summary value above the title (Processes: "12%").
    pub total: Option<String>,
    /// Width in DIP; 0 = fill the remaining space.
    pub w: f32,
    pub right: bool,
}

pub(super) struct Row {
    pub id: String,
    pub cells: Vec<String>,
    /// 0..1 per column for the heat color; negative = no color.
    pub heat: Vec<f32>,
    /// Some(path) = draw the file icon (None inside = default exe icon).
    pub icon: Option<Option<String>>,
    pub indent: u8,
    pub expand: Option<bool>,
    pub section: bool,
}

fn col(title: &'static str, w: f32, right: bool) -> Col {
    Col { title, total: None, w, right }
}

pub(super) fn pct(v: f64) -> String {
    format!("{:.1}%", v)
}

pub(super) fn mb(b: u64) -> String {
    format!("{:.1} MB", b as f64 / 1_048_576.0)
}

pub(super) fn gb(b: f64) -> String {
    format!("{:.1} GB", b / 1_073_741_824.0)
}

pub(super) fn rate(bps: f64) -> String {
    format!("{:.1} MB/s", bps / 1_048_576.0)
}

/// Bits per second as "12.3 Mbps" / "450 Kbps".
pub(super) fn bits(v: f64) -> String {
    if v >= 1e9 {
        format!("{:.1} Gbps", v / 1e9)
    } else if v >= 1e6 {
        format!("{:.1} Mbps", v / 1e6)
    } else {
        format!("{:.0} Kbps", v / 1e3)
    }
}

fn cmp_f(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

fn kind_title(k: Kind) -> &'static str {
    match k {
        Kind::App => "Apps",
        Kind::Background => "Background processes",
        Kind::Windows => "Windows processes",
    }
}

impl App {
    /// Columns and rows of the active page (Performance and Settings do not use a table).
    pub fn table(&self) -> (Vec<Col>, Vec<Row>) {
        match self.page {
            Page::Procs => self.procs_table(),
            Page::Details => self.details_table(),
            Page::Services => self.services_table(),
            Page::Startup => self.startup_table(),
            Page::Users => self.users_table(),
            _ => (Vec::new(), Vec::new()),
        }
    }

    fn sort_of(&self) -> (usize, bool) {
        self.sort[page_index(self.page)]
    }

    fn procs_table(&self) -> (Vec<Col>, Vec<Row>) {
        let m = &self.m;
        let used = m.mem.total.saturating_sub(m.mem.avail) as f64;
        let disk_max = m.disks.iter().map(|d| d.active).fold(0.0, f64::max);
        let gpu_max = m.gpus.iter().map(|g| g.util).fold(0.0, f64::max);
        let cols = vec![
            col("Name", 0.0, false),
            col("Status", 120.0, false),
            Col { title: "CPU", total: Some(format!("{:.0}%", m.cpu)), w: 76.0, right: true },
            Col { title: "Memory", total: Some(format!("{:.0}%", 100.0 * used / m.mem.total.max(1) as f64)), w: 96.0, right: true },
            Col { title: "Disk", total: Some(format!("{:.0}%", disk_max)), w: 96.0, right: true },
            Col { title: "GPU", total: Some(format!("{:.0}%", gpu_max)), w: 72.0, right: true },
        ];
        let mut groups = m.groups(&self.filter);
        let (sc, desc) = self.sort_of();
        groups.sort_by(|a, b| {
            let o = match sc {
                2 => cmp_f(a.cpu, b.cpu),
                3 => a.mem.cmp(&b.mem),
                4 => cmp_f(a.disk, b.disk),
                5 => cmp_f(a.gpu, b.gpu),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            };
            if desc { o.reverse() } else { o }
        });
        let mut rows = Vec::new();
        for k in [Kind::App, Kind::Background, Kind::Windows] {
            let g: Vec<&Group> = groups.iter().filter(|g| g.kind == k).collect();
            if g.is_empty() {
                continue;
            }
            rows.push(Row {
                id: format!("sec:{k:?}"),
                cells: vec![format!("{} ({})", kind_title(k), g.len())],
                heat: Vec::new(),
                icon: None,
                indent: 0,
                expand: None,
                section: true,
            });
            for gr in g {
                let id = format!("g:{}", gr.key);
                let multi = gr.pids.len() > 1 || (k == Kind::App && self.m.procs.iter().any(|p| gr.pids.contains(&p.pid) && p.title.is_some()));
                let open = self.expanded.contains(&id);
                let eff = gr.pids.iter().all(|p| self.eff.contains(p));
                let name = if gr.pids.len() > 1 { format!("{} ({})", gr.name, gr.pids.len()) } else { gr.name.clone() };
                rows.push(Row {
                    id: id.clone(),
                    cells: vec![
                        name,
                        if eff { "Efficiency mode".into() } else { String::new() },
                        pct(gr.cpu),
                        mb(gr.mem),
                        rate(gr.disk),
                        pct(gr.gpu),
                    ],
                    heat: vec![-1.0, -1.0, (gr.cpu / 100.0) as f32, (gr.mem as f64 / 2e9) as f32, (gr.disk / 20e6) as f32, (gr.gpu / 100.0) as f32],
                    icon: Some(gr.path.clone()),
                    indent: 0,
                    expand: multi.then_some(open),
                    section: false,
                });
                if open && multi {
                    for pid in gr.pids.iter() {
                        let Some(p) = m.proc(*pid) else { continue };
                        let nm = p.title.clone().unwrap_or_else(|| format!("{} ({})", p.meta.desc, p.pid));
                        rows.push(Row {
                            id: format!("p:{}", p.pid),
                            cells: vec![
                                nm,
                                if self.eff.contains(&p.pid) { "Efficiency mode".into() } else { String::new() },
                                pct(p.cpu),
                                mb(p.mem),
                                rate(p.disk),
                                pct(p.gpu),
                            ],
                            heat: vec![-1.0, -1.0, (p.cpu / 100.0) as f32, (p.mem as f64 / 2e9) as f32, (p.disk / 20e6) as f32, (p.gpu / 100.0) as f32],
                            icon: Some(p.meta.path.clone()),
                            indent: 1,
                            expand: None,
                            section: false,
                        });
                    }
                }
            }
        }
        (cols, rows)
    }

    fn details_table(&self) -> (Vec<Col>, Vec<Row>) {
        let cols = vec![
            col("Name", 190.0, false),
            col("PID", 64.0, true),
            col("Status", 104.0, false),
            col("User name", 120.0, false),
            col("CPU", 56.0, true),
            col("Memory (active private working set)", 140.0, true),
            col("Handle", 70.0, true),
            col("Threads", 56.0, true),
            col("Description", 0.0, false),
        ];
        let f = self.filter.trim().to_lowercase();
        let mut ps: Vec<_> = self
            .m
            .procs
            .iter()
            .filter(|p| f.is_empty() || format!("{} {} {}", p.name, p.pid, p.meta.desc).to_lowercase().contains(&f))
            .collect();
        let (sc, desc) = self.sort_of();
        ps.sort_by(|a, b| {
            let o = match sc {
                1 => a.pid.cmp(&b.pid),
                3 => a.meta.user.cmp(&b.meta.user),
                4 => cmp_f(a.cpu, b.cpu),
                5 => a.mem.cmp(&b.mem),
                6 => a.handles.cmp(&b.handles),
                7 => a.threads.cmp(&b.threads),
                8 => a.meta.desc.to_lowercase().cmp(&b.meta.desc.to_lowercase()),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            };
            if desc { o.reverse() } else { o }
        });
        let rows = ps
            .into_iter()
            .map(|p| Row {
                id: format!("p:{}", p.pid),
                cells: vec![
                    p.name.clone(),
                    p.pid.to_string(),
                    if self.eff.contains(&p.pid) { "Efficiency mode".into() } else { "Running".into() },
                    p.meta.user.clone().unwrap_or_default(),
                    format!("{:02.0}", p.cpu.min(99.0)),
                    format!("{} K", (p.mem / 1024).to_string().as_bytes().rchunks(3).rev().map(|c| std::str::from_utf8(c).unwrap_or("")).collect::<Vec<_>>().join(".")),
                    p.handles.to_string(),
                    p.threads.to_string(),
                    p.meta.desc.clone(),
                ],
                heat: Vec::new(),
                icon: Some(p.meta.path.clone()),
                indent: 0,
                expand: None,
                section: false,
            })
            .collect();
        (cols, rows)
    }

    fn services_table(&self) -> (Vec<Col>, Vec<Row>) {
        let cols = vec![col("Name", 200.0, false), col("PID", 64.0, true), col("Description", 0.0, false), col("Status", 110.0, false)];
        let f = self.filter.trim().to_lowercase();
        let mut sv: Vec<_> = self
            .services
            .iter()
            .filter(|s| f.is_empty() || format!("{} {} {}", s.name, s.display, s.pid).to_lowercase().contains(&f))
            .collect();
        let (sc, desc) = self.sort_of();
        sv.sort_by(|a, b| {
            let o = match sc {
                1 => a.pid.cmp(&b.pid),
                2 => a.display.to_lowercase().cmp(&b.display.to_lowercase()),
                3 => a.state.cmp(&b.state),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            };
            if desc { o.reverse() } else { o }
        });
        let rows = sv
            .into_iter()
            .map(|s| Row {
                id: format!("s:{}", s.name),
                cells: vec![s.name.clone(), if s.pid != 0 { s.pid.to_string() } else { String::new() }, s.display.clone(), s.state_text().into()],
                heat: Vec::new(),
                icon: None,
                indent: 0,
                expand: None,
                section: false,
            })
            .collect();
        (cols, rows)
    }

    fn startup_table(&self) -> (Vec<Col>, Vec<Row>) {
        let cols = vec![col("Name", 0.0, false), col("Publisher", 200.0, false), col("Status", 100.0, false), col("Location", 210.0, false)];
        let f = self.filter.trim().to_lowercase();
        let mut es: Vec<_> = self
            .startup
            .iter()
            .filter(|e| f.is_empty() || format!("{} {} {}", e.name, e.publisher, e.command).to_lowercase().contains(&f))
            .collect();
        let (sc, desc) = self.sort_of();
        es.sort_by(|a, b| {
            let o = match sc {
                1 => a.publisher.to_lowercase().cmp(&b.publisher.to_lowercase()),
                2 => b.enabled.cmp(&a.enabled),
                3 => a.source.cmp(b.source),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            };
            if desc { o.reverse() } else { o }
        });
        let rows = es
            .into_iter()
            .map(|e| Row {
                id: format!("st:{}|{}", e.source, e.key),
                cells: vec![e.name.clone(), e.publisher.clone(), if e.enabled { "Enabled".into() } else { "Disabled".into() }, e.source.into()],
                heat: Vec::new(),
                icon: Some(Some(e.path.clone())),
                indent: 0,
                expand: None,
                section: false,
            })
            .collect();
        (cols, rows)
    }

    fn users_table(&self) -> (Vec<Col>, Vec<Row>) {
        let cols = vec![col("User", 0.0, false), col("Status", 120.0, false), col("CPU", 80.0, true), col("Memory", 110.0, true), col("Disk", 100.0, true)];
        let mut rows = Vec::new();
        for (sid, name, active) in self.sessions.iter() {
            let ps: Vec<_> = self.m.procs.iter().filter(|p| p.session == *sid && p.pid != 0).collect();
            let cpu: f64 = ps.iter().map(|p| p.cpu).sum();
            let mem: u64 = ps.iter().map(|p| p.mem).sum();
            let disk: f64 = ps.iter().map(|p| p.disk).sum();
            let id = format!("u:{sid}");
            let open = self.expanded.contains(&id);
            rows.push(Row {
                id: id.clone(),
                cells: vec![format!("{name} ({})", ps.len()), if *active { "Active".into() } else { "Disconnected".into() }, pct(cpu), mb(mem), rate(disk)],
                heat: vec![-1.0, -1.0, (cpu / 100.0) as f32, (mem as f64 / 8e9) as f32, (disk / 20e6) as f32],
                icon: None,
                indent: 0,
                expand: Some(open),
                section: false,
            });
            if open {
                let mut ps = ps;
                ps.sort_by(|a, b| cmp_f(b.cpu, a.cpu).then(b.mem.cmp(&a.mem)));
                for p in ps {
                    rows.push(Row {
                        id: format!("p:{}", p.pid),
                        cells: vec![p.meta.desc.clone(), String::new(), pct(p.cpu), mb(p.mem), rate(p.disk)],
                        heat: vec![-1.0, -1.0, (p.cpu / 100.0) as f32, (p.mem as f64 / 2e9) as f32, (p.disk / 20e6) as f32],
                        icon: Some(p.meta.path.clone()),
                        indent: 1,
                        expand: None,
                        section: false,
                    });
                }
            }
        }
        (cols, rows)
    }

    // ------------------------------------------------------------------ selection and actions

    pub fn selected(&self) -> String {
        self.sel[page_index(self.page)].clone()
    }

    /// PIDs of the selection: group -> all members, process -> one.
    pub fn selected_pids(&self) -> Vec<u32> {
        let s = self.selected();
        if let Some(p) = s.strip_prefix("p:") {
            return p.parse().ok().into_iter().collect();
        }
        if let Some(key) = s.strip_prefix("g:") {
            return self.m.groups("").into_iter().find(|g| g.key == key).map(|g| g.pids).unwrap_or_default();
        }
        if let Some(name) = s.strip_prefix("s:") {
            return self.services.iter().find(|x| x.name == name && x.pid != 0).map(|x| vec![x.pid]).unwrap_or_default();
        }
        Vec::new()
    }

    fn selected_kind(&self) -> Option<Kind> {
        self.selected_pids().first().and_then(|p| self.m.proc(*p)).map(|p| p.kind)
    }

    pub fn selected_startup(&self) -> Option<super::startup::Entry> {
        let s = self.selected();
        let rest = s.strip_prefix("st:")?;
        let (src, key) = rest.split_once('|')?;
        self.startup.iter().find(|e| e.source == src && e.key == key).cloned()
    }

    pub fn selected_service(&self) -> Option<String> {
        self.selected().strip_prefix("s:").map(str::to_string)
    }

    pub fn selected_path(&self) -> Option<String> {
        if let Some(e) = self.selected_startup() {
            return Some(e.path);
        }
        self.selected_pids().first().and_then(|p| self.m.proc(*p)).and_then(|p| p.meta.path.clone())
    }

    pub fn end_task(&mut self, tree: bool) {
        let pids = self.selected_pids();
        if pids.is_empty() {
            self.set_status("Select a process first", false);
            return;
        }
        if self.selected_kind() == Some(Kind::Windows) {
            let msg = crate::wide::to_wide_z("Ending a Windows process can make Windows unstable or shut it down, and unsaved data may be lost.\n\nEnd this process anyway?");
            let cap = crate::wide::to_wide_z("Task Manager");
            // SAFETY: local string lives for the duration of the dialog.
            let r = unsafe { MessageBoxW(Some(self.h), crate::wide::pcw(&msg), crate::wide::pcw(&cap), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) };
            if r != IDYES {
                return;
            }
        }
        let all: Vec<(u32, u32, i64)> = self.m.procs.iter().map(|p| (p.pid, p.ppid, p.create)).collect();
        let mut res = Ok(());
        for pid in pids.iter() {
            let r = if tree { actions::terminate_tree(*pid, &all) } else { actions::terminate(*pid) };
            if res.is_ok() {
                res = r;
            }
        }
        let n = pids.len();
        self.report(res, &format!("{n} process(es) ended"));
        self.m.sample();
    }

    pub fn toggle_efficiency(&mut self) {
        let pids = self.selected_pids();
        if pids.is_empty() {
            return;
        }
        if self.selected_kind() == Some(Kind::Windows) {
            self.set_status("Efficiency mode is not available for Windows processes", false);
            return;
        }
        let on = !pids.iter().all(|p| self.eff.contains(p));
        let mut res = Ok(());
        for p in pids.iter() {
            let r = actions::efficiency(*p, on);
            if r.is_ok() {
                if on {
                    self.eff.insert(*p);
                } else {
                    self.eff.remove(p);
                }
            } else if res.is_ok() {
                res = r;
            }
        }
        self.report(res, if on { "Efficiency mode on: low priority and power saving" } else { "Efficiency mode off" });
    }

    pub fn startup_set(&mut self, on: bool) {
        let Some(e) = self.selected_startup() else {
            self.set_status("Select a startup app first", false);
            return;
        };
        let r = super::startup::set_enabled(&e, on);
        self.report(r, if on { "Enabled at startup" } else { "Disabled at startup" });
        self.startup = super::startup::list();
    }

    pub fn service_op(&mut self, op: u8) {
        let Some(name) = self.selected_service() else {
            self.set_status("Select a service first", false);
            return;
        };
        let r = super::svc::control(&name, op);
        self.report(r, ["Service started", "Service stopped", "Service restarted"][op as usize % 3]);
        self.refresh_lists(true);
    }

    pub fn button(&mut self, b: Btn) {
        match b {
            Btn::RunTask => self.open_run(true),
            Btn::EndTask => self.end_task(false),
            Btn::Efficiency => self.toggle_efficiency(),
            Btn::Enable => self.startup_set(true),
            Btn::Disable => self.startup_set(false),
            Btn::SvcStart => self.service_op(0),
            Btn::SvcStop => self.service_op(1),
            Btn::SvcRestart => self.service_op(2),
            Btn::Admin => {
                if actions::relaunch_admin(PAGES[page_index(self.page)].3) {
                    // SAFETY: close this window after the admin instance has started.
                    unsafe {
                        let _ = PostMessageW(Some(self.h), WM_CLOSE, Default::default(), Default::default());
                    }
                } else {
                    self.set_status("Canceled", false);
                }
            }
        }
    }

    // ------------------------------------------------------------------ input

    pub fn scroll_by(&mut self, d: f32) {
        let (view, content) = self.table_h.get();
        let i = page_index(self.page);
        self.scroll[i] = (self.scroll[i] + d).clamp(0.0, (content - view).max(0.0));
    }

    pub fn click(&mut self, x: f32, y: f32, dbl: bool) {
        let Some(hit) = self.hit(x, y) else { return };
        let i = page_index(self.page);
        match hit {
            Hit::Nav(n) => self.set_page(PAGES[n].0),
            Hit::NavToggle => self.nav_wide = !self.nav_wide,
            Hit::Search => {
                // SAFETY: the search box belongs to this window.
                unsafe {
                    let _ = SetFocus(Some(self.search));
                }
            }
            Hit::Btn(b) => self.button(b),
            Hit::Head(c) => {
                let (sc, desc) = self.sort[i];
                // Numeric columns sort descending first, like Task Manager.
                let numeric = matches!(self.page, Page::Procs) && c >= 2 || matches!(self.page, Page::Details) && (c == 4 || c == 5 || c == 6 || c == 7) || matches!(self.page, Page::Users) && c >= 2;
                self.sort[i] = if sc == c { (c, !desc) } else { (c, numeric) };
            }
            Hit::Expand(id) => {
                if !self.expanded.remove(&id) {
                    self.expanded.insert(id.clone());
                }
                self.sel[i] = id;
            }
            Hit::Row(id) => {
                if id.starts_with("sec:") {
                    return;
                }
                self.sel[i] = id.clone();
                if dbl {
                    if (id.starts_with("g:") || id.starts_with("u:")) && !self.expanded.remove(&id) {
                        self.expanded.insert(id);
                    } else if let Some(p) = self.selected_path() {
                        let r = actions::properties(&p);
                        if r.is_err() {
                            self.report(r, "");
                        }
                    }
                }
            }
            Hit::PerfItem(n) => self.perf_sel = n,
            Hit::PerCore => self.per_core = !self.per_core,
            Hit::Opt(g, v) => self.settings_opt(g, v),
            Hit::RunOk => self.run_submit(),
            Hit::RunCancel => self.open_run(false),
            Hit::RunAdmin => self.run_admin = !self.run_admin,
            // Window buttons are handled on mouse button release (wnd_proc).
            Hit::Min | Hit::Max | Hit::Close => {}
        }
    }

    pub fn settings_opt(&mut self, g: usize, v: usize) {
        match g {
            0 => self.set_speed([500, 1000, 4000, 0][v.min(3)]),
            1 => {
                let p = PAGES[v.min(5)].3;
                let _ = crate::reg::set_string(crate::reg::OUR_KEY, "TaskMgrPage", p);
                self.set_status("Default start page saved", true);
            }
            2 => self.set_top(v == 1),
            3 => self.button(Btn::Admin),
            _ => {}
        }
    }

    pub fn key(&mut self, vk: u16) -> bool {
        // SAFETY: reads this thread's key state.
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let i = page_index(self.page);
        if self.run_open {
            if vk == VK_ESCAPE.0 {
                self.open_run(false);
                return true;
            }
            return false;
        }
        if ctrl && vk == VK_TAB.0 {
            let n = PAGES.len();
            let next = if shift { (i + n - 1) % n } else { (i + 1) % n };
            self.set_page(PAGES[next].0);
            return true;
        }
        if ctrl && (b'1'..=b'7').contains(&(vk as u8)) {
            self.set_page(PAGES[(vk as u8 - b'1') as usize].0);
            return true;
        }
        if (ctrl && vk == b'F' as u16) || (ctrl && vk == b'E' as u16) {
            // SAFETY: the search box belongs to this window.
            unsafe {
                let _ = SetFocus(Some(self.search));
            }
            return true;
        }
        if ctrl && vk == b'N' as u16 {
            self.open_run(true);
            return true;
        }
        if vk == VK_F5.0 {
            self.refresh_lists(true);
            self.m.sample();
            return true;
        }
        if self.page == Page::Perf {
            let n = 2 + self.m.disks.len() + self.m.nets.len() + self.m.gpus.len();
            if vk == VK_DOWN.0 {
                self.perf_sel = (self.perf_sel + 1) % n;
                return true;
            }
            if vk == VK_UP.0 {
                self.perf_sel = (self.perf_sel + n - 1) % n;
                return true;
            }
            return false;
        }
        let order = self.order.borrow().clone();
        let cur = order.iter().position(|x| *x == self.sel[i]);
        match vk {
            k if k == VK_DOWN.0 || k == VK_UP.0 || k == VK_NEXT.0 || k == VK_PRIOR.0 || k == VK_HOME.0 || k == VK_END.0 => {
                if order.is_empty() {
                    return true;
                }
                let page = ((self.table_h.get().0 / ROW_H) as usize).max(1);
                let last = order.len() - 1;
                let n = match (k, cur) {
                    (_, None) => 0,
                    (k, Some(c)) if k == VK_DOWN.0 => (c + 1).min(last),
                    (k, Some(c)) if k == VK_UP.0 => c.saturating_sub(1),
                    (k, Some(c)) if k == VK_NEXT.0 => (c + page).min(last),
                    (k, Some(c)) if k == VK_PRIOR.0 => c.saturating_sub(page),
                    (k, _) if k == VK_HOME.0 => 0,
                    _ => last,
                };
                self.sel[i] = order[n].clone();
                // Keep the selection visible.
                let y = n as f32 * ROW_H;
                let (view, _) = self.table_h.get();
                if y < self.scroll[i] {
                    self.scroll[i] = y;
                } else if y + ROW_H > self.scroll[i] + view {
                    self.scroll[i] = y + ROW_H - view;
                }
                true
            }
            k if k == VK_RIGHT.0 || k == VK_LEFT.0 => {
                let id = self.sel[i].clone();
                if id.starts_with("g:") || id.starts_with("u:") {
                    if k == VK_RIGHT.0 {
                        self.expanded.insert(id);
                    } else {
                        self.expanded.remove(&id);
                    }
                }
                true
            }
            k if k == VK_DELETE.0 => {
                match self.page {
                    Page::Procs | Page::Details | Page::Users => self.end_task(shift),
                    _ => return false,
                }
                true
            }
            k if k == VK_RETURN.0 => {
                self.click_row_dbl();
                true
            }
            k if k == VK_ESCAPE.0 => {
                self.sel[i].clear();
                true
            }
            _ => false,
        }
    }

    fn click_row_dbl(&mut self) {
        let id = self.selected();
        if (id.starts_with("g:") || id.starts_with("u:")) && !self.expanded.remove(&id) {
            self.expanded.insert(id);
        } else if let Some(p) = self.selected_path() {
            let r = actions::properties(&p);
            if r.is_err() {
                self.report(r, "");
            }
        }
    }
}

fn set_clipboard(h: HWND, text: &str) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    let w = crate::wide::to_wide_z(text);
    // SAFETY: global memory is handed to the clipboard after SetClipboardData succeeds.
    unsafe {
        if OpenClipboard(Some(h)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2) {
            let p = GlobalLock(g) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                let _ = GlobalUnlock(g);
                let _ = SetClipboardData(13 /* CF_UNICODETEXT */, Some(HANDLE(g.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

/// Context menu for the selected row. App is not borrowed while the menu is open (the menu pumps messages).
pub(super) fn context_menu(h: HWND, pt: POINT) {
    let Some((page, sel, pids, eff, startup, prio, svc_running)) = with_app(|a| {
        let pids = a.selected_pids();
        let eff = !pids.is_empty() && pids.iter().all(|p| a.eff.contains(p));
        let prio = pids.first().map(|p| actions::priority(*p)).unwrap_or(0);
        let svc_running = a.selected_service().and_then(|n| a.services.iter().find(|s| s.name == n).map(|s| s.state == 4));
        (a.page, a.selected(), pids, eff, a.selected_startup(), prio, svc_running)
    }) else {
        return;
    };
    if sel.is_empty() || sel.starts_with("sec:") {
        return;
    }
    let add = |m: HMENU, id: usize, label: &str, flags: MENU_ITEM_FLAGS| {
        let t = crate::wide::to_wide_z(label);
        // SAFETY: the menu belongs to this function; local strings.
        unsafe {
            let _ = AppendMenuW(m, MF_STRING | flags, id, crate::wide::pcw(&t));
        }
    };
    let sep = |m: HMENU| {
        // SAFETY: the menu belongs to this function.
        unsafe {
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
        }
    };
    // SAFETY: temporary menu destroyed after use.
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    let has_p = !pids.is_empty();
    match page {
        Page::Startup => {
            let en = startup.as_ref().is_some_and(|e| e.enabled);
            add(menu, 30, if en { "Disable" } else { "Enable" }, MENU_ITEM_FLAGS(0));
            sep(menu);
            add(menu, 4, "Open file location", MENU_ITEM_FLAGS(0));
            add(menu, 5, "Properties", MENU_ITEM_FLAGS(0));
            add(menu, 31, "Copy command", MENU_ITEM_FLAGS(0));
        }
        Page::Services => {
            let run = svc_running.unwrap_or(false);
            add(menu, 20, "Start", if run { MF_GRAYED } else { MENU_ITEM_FLAGS(0) });
            add(menu, 21, "Stop", if run { MENU_ITEM_FLAGS(0) } else { MF_GRAYED });
            add(menu, 22, "Restart", if run { MENU_ITEM_FLAGS(0) } else { MF_GRAYED });
            sep(menu);
            add(menu, 6, "Go to details", if has_p { MENU_ITEM_FLAGS(0) } else { MF_GRAYED });
            add(menu, 8, "Copy name", MENU_ITEM_FLAGS(0));
        }
        _ => {
            add(menu, 1, "End task\tDel", if has_p { MENU_ITEM_FLAGS(0) } else { MF_GRAYED });
            add(menu, 2, "End process tree\tShift+Del", if has_p { MENU_ITEM_FLAGS(0) } else { MF_GRAYED });
            add(menu, 3, "Efficiency mode", if eff { MF_CHECKED } else { MENU_ITEM_FLAGS(0) });
            // SAFETY: the submenu is owned by the parent menu once added.
            if let Ok(sub) = unsafe { CreatePopupMenu() } {
                for (id, label, class) in [
                    (10, "Realtime", 0x100u32),
                    (11, "High", 0x80),
                    (12, "Above normal", 0x8000),
                    (13, "Normal", 0x20),
                    (14, "Below normal", 0x4000),
                    (15, "Low", 0x40),
                ] {
                    add(sub, id, label, if prio == class { MF_CHECKED } else { MENU_ITEM_FLAGS(0) });
                }
                let t = crate::wide::to_wide_z("Set priority");
                // SAFETY: local submenu and string.
                unsafe {
                    let _ = AppendMenuW(menu, MF_POPUP | if has_p { MENU_ITEM_FLAGS(0) } else { MF_GRAYED }, sub.0 as usize, crate::wide::pcw(&t));
                }
            }
            sep(menu);
            add(menu, 4, "Open file location", MENU_ITEM_FLAGS(0));
            add(menu, 5, "Properties", MENU_ITEM_FLAGS(0));
            if page == Page::Procs {
                add(menu, 6, "Go to details", if has_p { MENU_ITEM_FLAGS(0) } else { MF_GRAYED });
            }
            add(menu, 7, "Go to service(s)", MENU_ITEM_FLAGS(0));
            sep(menu);
            add(menu, 8, "Copy name", MENU_ITEM_FLAGS(0));
            add(menu, 9, "Copy PID", if has_p { MENU_ITEM_FLAGS(0) } else { MF_GRAYED });
            add(menu, 16, "Copy file path", MENU_ITEM_FLAGS(0));
        }
    }
    // SAFETY: the menu belongs to this function; the owner window belongs to this thread.
    let id = unsafe {
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, h, None).0 as usize;
        let _ = DestroyMenu(menu);
        id
    };
    if id == 0 {
        return;
    }
    with_app(|a| {
        match id {
            1 => a.end_task(false),
            2 => a.end_task(true),
            3 => a.toggle_efficiency(),
            10..=15 => {
                let class = [0x100u32, 0x80, 0x8000, 0x20, 0x4000, 0x40][id - 10];
                let mut res = Ok(());
                for p in a.selected_pids() {
                    let r = actions::set_priority(p, class);
                    if res.is_ok() {
                        res = r;
                    }
                }
                a.report(res, "Priority changed");
            }
            4 => match a.selected_path() {
                Some(p) => {
                    let r = actions::open_location(&p);
                    a.report(r, "");
                }
                None => a.set_status("Cannot read the file location for this process", false),
            },
            5 => match a.selected_path() {
                Some(p) => {
                    let r = actions::properties(&p);
                    a.report(r, "");
                }
                None => a.set_status("Cannot read the file location for this process", false),
            },
            6 => {
                if let Some(p) = pids.first() {
                    a.set_page(Page::Details);
                    a.sel[page_index(Page::Details)] = format!("p:{p}");
                }
            }
            7 => {
                let svc: Vec<String> = a.services.iter().filter(|s| s.pid != 0 && pids.contains(&s.pid)).map(|s| format!("s:{}", s.name)).collect();
                a.set_page(Page::Services);
                match svc.first() {
                    Some(s) => a.sel[page_index(Page::Services)] = s.clone(),
                    None => a.set_status("This process does not host any services", false),
                }
            }
            8 => {
                let (cols, rows) = a.table();
                let _ = cols;
                if let Some(r) = rows.iter().find(|r| r.id == sel) {
                    set_clipboard(h, r.cells.first().map(String::as_str).unwrap_or(""));
                }
            }
            9 => set_clipboard(h, &pids.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(" ")),
            16 => {
                if let Some(p) = a.selected_path() {
                    set_clipboard(h, &p);
                }
            }
            20..=22 => a.service_op((id - 20) as u8),
            30 => {
                let en = startup.as_ref().is_some_and(|e| e.enabled);
                a.startup_set(!en);
            }
            31 => {
                if let Some(e) = &startup {
                    set_clipboard(h, &e.command);
                }
            }
            _ => {}
        }
    });
    redraw(h);
}
