//! Table contents for each page, sorting, input (click, keyboard, scroll), buttons, and the context menu.

use aether_core::few::SortFew;
use std::cmp::Ordering;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::actions;
use super::model::{Group, Kind};
use super::ui::{
    page_index, redraw, with_app, App, Btn, Hit, Page, WM_END_CONFIRM, COL_CPU, COL_DISK, COL_GPU, COL_GPU_ENG, COL_MEM, COL_NET,
    COL_PID, COL_POWER, COL_STATUS, PAGES, REG_ALL_HIST, REG_EFF_CONFIRM, REG_FULL_ACCT, REG_HIDE_MIN,
    REG_MIN_USE, REG_PROC_COLS, ROW_H,
};

pub(super) struct Col {
    pub title: &'static str,
    /// Large summary value above the title (Processes: "12%").
    pub total: Option<String>,
    /// Optional 0..=1 utilization fraction rendered as a micro progress bar in summary column headers.
    pub pct: Option<f32>,
    /// Width in DIP; 0 = fill the remaining space.
    pub w: f32,
    pub right: bool,
    /// Semantic column id (used for sorting even when optional columns are toggled).
    pub key: u8,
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
    Col { title, total: None, pct: None, w, right, key: 0 }
}

fn col_k(title: &'static str, w: f32, right: bool, key: u8) -> Col {
    Col { title, total: None, pct: None, w, right, key }
}

/// Format a non-negative integer with ASCII comma thousand separators (e.g. `142,890`).
pub(super) fn fmt_int(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(bytes.len() + bytes.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Format a non-negative float with 1 decimal place and thousand separators (e.g. `1,428.5`).
fn fmt_f1(v: f64) -> String {
    let tenths = (v.max(0.0) * 10.0).round() as u64;
    format!("{}.{}", fmt_int(tenths / 10), tenths % 10)
}

fn power_score(cpu: f64, disk: f64, gpu: f64) -> f64 {
    cpu * 1.4 + gpu * 0.9 + (disk / 5_000_000.0).min(10.0)
}

fn power_label(score: f64) -> &'static str {
    if score < 1.5 {
        "Very low"
    } else if score < 6.0 {
        "Low"
    } else if score < 18.0 {
        "Moderate"
    } else if score < 40.0 {
        "High"
    } else {
        "Very high"
    }
}

pub(super) fn pct(v: f64) -> String {
    format!("{:.1}%", v)
}

pub(super) fn mb(b: u64) -> String {
    format!("{} MB", fmt_f1(b as f64 / 1_048_576.0))
}

pub(super) fn gb(b: f64) -> String {
    format!("{:.1} GB", b / 1_073_741_824.0)
}

pub(super) fn rate(bps: f64) -> String {
    format!("{} MB/s", fmt_f1(bps / 1_048_576.0))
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
            Page::AppHistory => self.history_table(),
            Page::Details => self.details_table(),
            Page::Services => self.services_table(),
            Page::Startup => self.startup_table(),
            Page::Users => self.users_table(),
            _ => (Vec::new(), Vec::new()),
        }
    }

    fn history_table(&self) -> (Vec<Col>, Vec<Row>) {
        let cols = vec![
            col("Name", 0.0, false),
            col("CPU time", 120.0, true),
            col("Network", 110.0, true),
            col("Disk I/O", 118.0, true),
        ];
        let f = self.filter.trim().to_lowercase();
        let mut items: Vec<_> = self
            .m
            .app_hist
            .iter()
            .filter(|(k, e)| (self.show_all_hist || e.is_app || e.cpu_secs >= 0.05) && (f.is_empty() || e.name.to_lowercase().contains(&f) || k.contains(&f)))
            .collect();
        let (sc, desc) = self.sort_of();
        items.sort_few_by(|a, b| {
            let o = match sc {
                1 => cmp_f(a.1.cpu_secs, b.1.cpu_secs),
                3 => a.1.io_bytes.cmp(&b.1.io_bytes),
                _ => a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()),
            };
            if desc { o.reverse() } else { o }
        });
        let rows = items
            .into_iter()
            .map(|(k, e)| {
                let s = e.cpu_secs as u64;
                let cpu_t = format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60);
                Row {
                    id: format!("h:{k}"),
                    cells: vec![e.name.clone(), cpu_t, "0 MB".into(), mb(e.io_bytes)],
                    heat: vec![-1.0, (e.cpu_secs / 120.0) as f32, 0.0, (e.io_bytes as f64 / 200e6) as f32],
                    icon: Some(e.path.clone()),
                    indent: 0,
                    expand: None,
                    section: false,
                }
            })
            .collect();
        (cols, rows)
    }

    fn sort_of(&self) -> (usize, bool) {
        self.sort[page_index(self.page)]
    }

    fn procs_table(&self) -> (Vec<Col>, Vec<Row>) {
        let m = &self.m;
        let used = m.mem.total.saturating_sub(m.mem.avail) as f64;
        let disk_max = m.disks.iter().map(|d| d.active).fold(0.0, f64::max);
        let net_max = m
            .nets
            .iter()
            .map(|n| if n.speed > 0 { 100.0 * (n.rx + n.tx) / n.speed as f64 } else { 0.0 })
            .fold(0.0, f64::max)
            .min(100.0);
        let gpu_max = m.gpus.iter().map(|g| g.util).fold(0.0, f64::max);
        let mask = self.proc_cols;
        let mut cols = vec![col_k("Name", 0.0, false, 0)];
        if mask & COL_PID != 0 {
            cols.push(col_k("PID", 66.0, true, 1));
        }
        if mask & COL_STATUS != 0 {
            cols.push(col_k("Status", 132.0, false, 2));
        }
        if mask & COL_CPU != 0 {
            cols.push(Col {
                title: "CPU",
                total: Some(format!("{:.0}%", m.cpu)),
                pct: Some((m.cpu / 100.0).clamp(0.0, 1.0) as f32),
                w: 88.0,
                right: true,
                key: 3,
            });
        }
        if mask & COL_MEM != 0 {
            let mem_p = 100.0 * used / m.mem.total.max(1) as f64;
            cols.push(Col {
                title: "Memory",
                total: Some(format!("{:.0}%", mem_p)),
                pct: Some((mem_p / 100.0).clamp(0.0, 1.0) as f32),
                w: 112.0,
                right: true,
                key: 4,
            });
        }
        if mask & COL_DISK != 0 {
            cols.push(Col {
                title: "Disk",
                total: Some(format!("{:.0}%", disk_max)),
                pct: Some((disk_max / 100.0).clamp(0.0, 1.0) as f32),
                w: 104.0,
                right: true,
                key: 5,
            });
        }
        if mask & COL_NET != 0 {
            cols.push(Col {
                title: "Network",
                total: Some(format!("{:.0}%", net_max)),
                pct: Some((net_max / 100.0).clamp(0.0, 1.0) as f32),
                w: 96.0,
                right: true,
                key: 6,
            });
        }
        if mask & COL_GPU != 0 {
            cols.push(Col {
                title: "GPU",
                total: Some(format!("{:.0}%", gpu_max)),
                pct: Some((gpu_max / 100.0).clamp(0.0, 1.0) as f32),
                w: 86.0,
                right: true,
                key: 7,
            });
        }
        if mask & COL_GPU_ENG != 0 {
            cols.push(col_k("GPU engine", 118.0, false, 8));
        }
        if mask & COL_POWER != 0 {
            cols.push(col_k("Power usage", 106.0, false, 9));
        }

        let mut groups = m.groups(&self.filter);
        let (sc, desc) = self.sort_of();
        let sort_key = cols.get(sc).map_or(0, |c| c.key);
        groups.sort_few_by(|a, b| {
            let o = match sort_key {
                1 => a.pids.first().copied().unwrap_or(0).cmp(&b.pids.first().copied().unwrap_or(0)),
                3 => cmp_f(a.cpu, b.cpu),
                4 => a.mem.cmp(&b.mem),
                5 => cmp_f(a.disk, b.disk),
                7 => cmp_f(a.gpu, b.gpu),
                9 => cmp_f(power_score(a.cpu, a.disk, a.gpu), power_score(b.cpu, b.disk, b.gpu)),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            };
            if desc { o.reverse() } else { o }
        });
        let build_cells = |name: String, pid: u32, eff: bool, cpu: f64, mem: u64, disk: f64, gpu: f64, eng: &str| -> (Vec<String>, Vec<f32>) {
            let mut cells = vec![name];
            let mut heat = vec![-1.0f32];
            if mask & COL_PID != 0 {
                cells.push(if pid != 0 { pid.to_string() } else { String::new() });
                heat.push(-1.0);
            }
            if mask & COL_STATUS != 0 {
                cells.push(if eff { "Efficiency mode".into() } else { String::new() });
                heat.push(-1.0);
            }
            if mask & COL_CPU != 0 {
                cells.push(pct(cpu));
                heat.push((cpu / 100.0) as f32);
            }
            if mask & COL_MEM != 0 {
                cells.push(mb(mem));
                heat.push((mem as f64 / 2e9) as f32);
            }
            if mask & COL_DISK != 0 {
                cells.push(rate(disk));
                heat.push((disk / 20e6) as f32);
            }
            if mask & COL_NET != 0 {
                cells.push("0 Mbps".into());
                heat.push(0.0);
            }
            if mask & COL_GPU != 0 {
                cells.push(pct(gpu));
                heat.push((gpu / 100.0) as f32);
            }
            if mask & COL_GPU_ENG != 0 {
                cells.push(if gpu >= 0.1 && !eng.is_empty() { format!("GPU 0 - {eng}") } else { String::new() });
                heat.push(-1.0);
            }
            if mask & COL_POWER != 0 {
                let ps = power_score(cpu, disk, gpu);
                cells.push(power_label(ps).into());
                heat.push((ps / 60.0) as f32);
            }
            (cells, heat)
        };
        let mut rows = Vec::new();
        for k in [Kind::App, Kind::Background, Kind::Windows] {
            let g: Vec<&Group> = groups.iter().filter(|g| g.kind == k).collect();
            if g.is_empty() {
                continue;
            }
            let sec_id = format!("sec:{k:?}");
            let sec_open = !self.collapsed_sections.contains(&sec_id);
            rows.push(Row {
                id: sec_id,
                cells: vec![format!("{} ({})", kind_title(k), fmt_int(g.len() as u64))],
                heat: Vec::new(),
                icon: None,
                indent: 0,
                expand: Some(sec_open),
                section: true,
            });
            if !sec_open {
                continue;
            }
            for gr in g {
                let id = format!("g:{}", gr.key);
                let multi = gr.pids.len() > 1 || (k == Kind::App && self.m.procs.iter().any(|p| gr.pids.contains(&p.pid) && p.title.is_some()));
                let open = self.expanded.contains(&id);
                let eff = gr.pids.iter().all(|p| self.eff.contains(p));
                let name = if gr.pids.len() > 1 { format!("{} ({})", gr.name, gr.pids.len()) } else { gr.name.clone() };
                let main_pid = gr.pids.first().copied().unwrap_or(0);
                let grp_eng = gr.pids.iter().filter_map(|pid| m.proc(*pid)).max_by(|a, b| cmp_f(a.gpu, b.gpu)).map(|p| p.gpu_engine.as_str()).unwrap_or("");
                let (cells, heat) = build_cells(name, if gr.pids.len() == 1 { main_pid } else { 0 }, eff, gr.cpu, gr.mem, gr.disk, gr.gpu, grp_eng);
                rows.push(Row {
                    id: id.clone(),
                    cells,
                    heat,
                    icon: Some(gr.path.clone()),
                    indent: 0,
                    expand: multi.then_some(open),
                    section: false,
                });
                if open && multi {
                    for pid in gr.pids.iter() {
                        let Some(p) = m.proc(*pid) else { continue };
                        let nm = p.title.clone().unwrap_or_else(|| format!("{} ({})", p.meta.desc, p.pid));
                        let (cells, heat) = build_cells(nm, p.pid, self.eff.contains(&p.pid), p.cpu, p.mem, p.disk, p.gpu, &p.gpu_engine);
                        rows.push(Row {
                            id: format!("p:{}", p.pid),
                            cells,
                            heat,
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
        ps.sort_few_by(|a, b| {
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
                    p.meta
                        .user
                        .as_deref()
                        .map(|u| if self.full_acct { u.to_string() } else { u.rsplit('\\').next().unwrap_or(u).to_string() })
                        .unwrap_or_default(),
                    format!("{:02.0}", p.cpu.min(99.0)),
                    format!("{} K", fmt_int(p.mem / 1024)),
                    fmt_int(p.handles as u64),
                    fmt_int(p.threads as u64),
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
        sv.sort_few_by(|a, b| {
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
        es.sort_few_by(|a, b| {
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
        let cols = vec![col("User", 0.0, false), col("Status", 126.0, false), col("CPU", 94.0, true), col("Memory", 116.0, true), col("Disk", 108.0, true)];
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
                cells: vec![format!("{name} ({})", fmt_int(ps.len() as u64)), if *active { "Active".into() } else { "Disconnected".into() }, pct(cpu), mb(mem), rate(disk)],
                heat: vec![-1.0, -1.0, (cpu / 100.0) as f32, (mem as f64 / 8e9) as f32, (disk / 20e6) as f32],
                icon: None,
                indent: 0,
                expand: Some(open),
                section: false,
            });
            if open {
                let mut ps = ps;
                ps.sort_few_by(|a, b| cmp_f(b.cpu, a.cpu).then(b.mem.cmp(&a.mem)));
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

    /// True if any selected process is a Windows one (not just the first), so the warning applies.
    fn selected_has_windows(&self) -> bool {
        self.selected_pids().iter().any(|p| self.m.proc(*p).is_some_and(|x| x.kind == Kind::Windows))
    }

    pub fn end_task(&mut self, tree: bool) {
        if self.selected_pids().is_empty() {
            self.set_status("Select a process first", false);
            return;
        }
        if self.selected_has_windows() {
            // The dialog pumps messages, so it must not run inside the app borrow; ui.rs shows it and then calls end_task_confirmed.
            // SAFETY: the window belongs to this thread.
            unsafe {
                let _ = PostMessageW(Some(self.h), WM_END_CONFIRM, WPARAM(tree as usize), LPARAM(0));
            }
            return;
        }
        self.end_task_confirmed(tree);
    }

    /// Ends the selected processes after any confirmation has been given.
    pub fn end_task_confirmed(&mut self, tree: bool) {
        let pids = self.selected_pids();
        if pids.is_empty() {
            return;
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
        if on && self.eff_confirm {
            let msg = crate::wide::to_wide_z("Efficiency mode will lower process priority and improve power efficiency, but may cause instability for certain processes.\n\nDo you want to turn on Efficiency mode?");
            let cap = crate::wide::to_wide_z("Task Manager");
            // SAFETY: local strings live for the duration of the dialog.
            let r = unsafe { crate::lang::MessageBoxW(Some(self.h), crate::wide::pcw(&msg), crate::wide::pcw(&cap), MB_YESNO | MB_ICONQUESTION) };
            if r != IDYES {
                return;
            }
        }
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
            Btn::CopyPerf => {
                let txt = self.perf_summary_text();
                aether_core::clipboard::set_text(self.h, &txt);
                self.set_status("Copied performance summary to clipboard", true);
            }
            Btn::ResMon => {
                let r = actions::open_resource_monitor();
                self.report(r, "Opened Resource Monitor");
            }
            Btn::ToggleCore => self.per_core = !self.per_core,
            Btn::ClearHist => {
                self.m.clear_app_history();
                self.set_status("App usage history deleted", true);
            }
            Btn::Enable => self.startup_set(true),
            Btn::Disable => self.startup_set(false),
            Btn::SvcStart => self.service_op(0),
            Btn::SvcStop => self.service_op(1),
            Btn::SvcRestart => self.service_op(2),
            Btn::More => {}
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

    pub fn scroll_by(&mut self, d: f32) -> bool {
        let (view, content) = self.table_h.get();
        let i = page_index(self.page);
        let max_s = (content - view).max(0.0);
        self.scroll_to[i] = (self.scroll_to[i] + d).clamp(0.0, max_s);
        if aether_core::anim::is_enabled() {
            self.scroll_t = Some(std::time::Instant::now());
            true
        } else {
            self.scroll[i] = self.scroll_to[i];
            false
        }
    }

    pub fn scroll_step(&mut self) -> bool {
        let i = page_index(self.page);
        let now = std::time::Instant::now();
        let dt = self.scroll_t.map(|t| now.saturating_duration_since(t).as_secs_f32()).unwrap_or(0.016).min(0.05);
        self.scroll_t = Some(now);
        self.scroll[i] = aether_core::anim::exp_smooth(self.scroll[i], self.scroll_to[i], 18.0, dt);
        if (self.scroll[i] - self.scroll_to[i]).abs() < 0.5 {
            self.scroll[i] = self.scroll_to[i];
            self.scroll_t = None;
            false
        } else {
            true
        }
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
            Hit::SearchClear => {
                let e = crate::wide::to_wide_z("");
                // SAFETY: the search box belongs to this window.
                unsafe {
                    let _ = SetWindowTextW(self.search, crate::wide::pcw(&e));
                    let _ = SetFocus(Some(self.search));
                }
                self.filter.clear();
                self.scroll[i] = 0.0;
            }
            Hit::Btn(b) => self.button(b),
            Hit::Head(c) => {
                let (sc, desc) = self.sort[i];
                // Numeric columns sort descending first, like Task Manager.
                let numeric = if self.page == Page::Procs {
                    let (cols, _) = self.table();
                    cols.get(c).is_some_and(|col| matches!(col.key, 3 | 4 | 5 | 6 | 7 | 9))
                } else {
                    matches!(self.page, Page::Details) && (c == 4 || c == 5 || c == 6 || c == 7) || matches!(self.page, Page::Users) && c >= 2
                };
                self.sort[i] = if sc == c { (c, !desc) } else { (c, numeric) };
            }
            Hit::ColSplit(_) | Hit::ScrollThumb | Hit::ScrollTrack | Hit::SettingDrop(_) => {}
            Hit::SettingToggle(idx) => self.toggle_setting(idx),
            Hit::SettingRadio(mode) => self.set_theme_mode(mode),
            Hit::SettingAdmin => self.button(Btn::Admin),
            Hit::SettingReset => self.reset_settings(),
            Hit::Section(id) => {
                if !self.collapsed_sections.remove(&id) {
                    self.collapsed_sections.insert(id);
                }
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
            Hit::PerfGraph => {}
            Hit::RunOk => self.run_submit(),
            Hit::RunCancel => self.open_run(false),
            Hit::RunAdmin => self.run_admin = !self.run_admin,
            // Window buttons are handled on mouse button release (wnd_proc).
            Hit::Min | Hit::Max | Hit::Close => {}
        }
    }

    pub fn toggle_setting(&mut self, idx: usize) {
        match idx {
            0 => self.set_top(!self.top),
            1 => {
                self.min_on_use = !self.min_on_use;
                let _ = crate::reg::set_our_dword(REG_MIN_USE, self.min_on_use as u32);
            }
            2 => {
                self.hide_when_min = !self.hide_when_min;
                let _ = crate::reg::set_our_dword(REG_HIDE_MIN, self.hide_when_min as u32);
            }
            3 => {
                self.full_acct = !self.full_acct;
                let _ = crate::reg::set_our_dword(REG_FULL_ACCT, self.full_acct as u32);
            }
            4 => {
                self.show_all_hist = !self.show_all_hist;
                let _ = crate::reg::set_our_dword(REG_ALL_HIST, self.show_all_hist as u32);
            }
            5 => {
                self.eff_confirm = !self.eff_confirm;
                let _ = crate::reg::set_our_dword(REG_EFF_CONFIRM, self.eff_confirm as u32);
            }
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
        if ctrl && (b'1'..=b'8').contains(&(vk as u8)) {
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

    pub fn perf_summary_text(&self) -> String {
        let m = &self.m;
        match self.perf_sel {
            0 => format!(
                "CPU: {}\nUtilization: {:.1}%\nSpeed: {:.2} GHz\nBase speed: {:.2} GHz\nSockets: {}\nCores: {}\nLogical processors: {}\nVirtualization: {}",
                m.cpu_name,
                m.cpu,
                m.cpu_mhz as f64 / 1000.0,
                m.cpu_max_mhz as f64 / 1000.0,
                m.sockets,
                m.cores,
                m.ncpu,
                if m.cpu_spec.virt { "Enabled" } else { "Disabled" }
            ),
            1 => format!(
                "Memory: {}\nIn use: {}\nAvailable: {}\nCommitted: {}/{}\nCached: {}\nSpeed: {} MT/s\nSlots used: {} of {}",
                gb(m.mem.total as f64),
                gb(m.mem.total.saturating_sub(m.mem.avail) as f64),
                gb(m.mem.avail as f64),
                gb(m.mem.commit_used as f64),
                gb(m.mem.commit_limit as f64),
                gb(m.mem.cached as f64),
                m.mem_spec.speed_mts,
                m.mem_spec.slots_used,
                m.mem_spec.slots_total
            ),
            s if s >= 2 && s < 2 + m.disks.len() => {
                let d = &m.disks[s - 2];
                format!("Disk: {} ({})\nActive time: {:.0}%\nAvg response: {:.1} ms\nRead: {}\nWrite: {}", d.name, d.spec.model, d.active, d.resp_ms, rate(d.read), rate(d.write))
            }
            s if s >= 2 + m.disks.len() && s < 2 + m.disks.len() + m.nets.len() => {
                let n = &m.nets[s - 2 - m.disks.len()];
                format!("Network: {} ({})\nSend: {}\nReceive: {}\nIPv4: {}\nSSID: {}", n.alias, n.desc, bits(n.tx), bits(n.rx), n.extra.ipv4, n.extra.ssid)
            }
            s => m
                .gpus
                .get(s.saturating_sub(2 + m.disks.len() + m.nets.len()))
                .map(|g| format!("GPU: {}\nUtilization: {:.0}%\nDedicated: {}/{}\nShared: {}/{}\nDriver: {}", g.name, g.util, gb(g.dedicated_used), gb(g.dedicated_total as f64), gb(g.shared_used), gb(g.shared_total as f64), g.driver_ver))
                .unwrap_or_default(),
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

/// Asked outside any borrow, because the question pumps messages.
fn sure_to_sign_out(h: HWND) -> bool {
    let msg = crate::wide::to_wide_z("Sign this user out? The user's programs end, and what isn't saved is lost.");
    let cap = crate::wide::to_wide_z("Task Manager");
    // SAFETY: local strings live for the duration of the dialog.
    let r = unsafe { crate::lang::MessageBoxW(Some(h), crate::wide::pcw(&msg), crate::wide::pcw(&cap), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) };
    r == IDYES
}

/// Context menu for the selected row. App is not borrowed while the menu is open (the menu pumps messages).
pub(super) fn context_menu(h: HWND, pt: POINT) {
    let Some((page, sel, pids, eff, startup, prio, aff, svc_running)) = with_app(|a| {
        let pids = a.selected_pids();
        let eff = !pids.is_empty() && pids.iter().all(|p| a.eff.contains(p));
        let prio = pids.first().map(|p| actions::priority(*p)).unwrap_or(0);
        let aff = pids.first().and_then(|p| actions::affinity(*p));
        let svc_running = a.selected_service().and_then(|n| a.services.iter().find(|s| s.name == n).map(|s| s.state == 4));
        (a.page, a.selected(), pids, eff, a.selected_startup(), prio, aff, svc_running)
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
            let _ = crate::lang::AppendMenuW(m, MF_STRING | flags, id, crate::wide::pcw(&t));
        }
    };
    let sep = |m: HMENU| {
        // SAFETY: the menu belongs to this function.
        unsafe {
            let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
        }
    };
    // SAFETY: temporary menu destroyed after use.
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    let has_p = !pids.is_empty();
    let session = sel.strip_prefix("u:").and_then(|s| s.parse::<u32>().ok());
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
        _ if session.is_some() => {
            add(menu, 40, "Disconnect", MENU_ITEM_FLAGS(0));
            add(menu, 41, "Sign out", MENU_ITEM_FLAGS(0));
            sep(menu);
            add(menu, 8, "Copy name", MENU_ITEM_FLAGS(0));
        }
        _ => {
            add(menu, 1, "End task\tDel", if has_p { MENU_ITEM_FLAGS(0) } else { MF_GRAYED });
            add(menu, 17, "Restart app", if has_p { MENU_ITEM_FLAGS(0) } else { MF_GRAYED });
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
                    let _ = crate::lang::AppendMenuW(menu, MF_POPUP | if has_p { MENU_ITEM_FLAGS(0) } else { MF_GRAYED }, sub.0 as usize, crate::wide::pcw(&t));
                }
            }
            if let Ok(asub) = unsafe { CreatePopupMenu() } {
                let (pm, sm) = aff.unwrap_or((0, 0));
                add(asub, 100, "All processors", if sm != 0 && pm == sm { MF_CHECKED } else { MENU_ITEM_FLAGS(0) });
                let total_cpus = sm.count_ones() as usize;
                if total_cpus >= 2 {
                    add(asub, 101, "First half of CPUs", MENU_ITEM_FLAGS(0));
                    add(asub, 102, "Second half of CPUs", MENU_ITEM_FLAGS(0));
                }
                if sm != 0 {
                    sep(asub);
                    for cpu in 0..(usize::BITS as usize).min(32) {
                        if sm & (1usize << cpu) != 0 {
                            add(
                                asub,
                                200 + cpu,
                                &format!("CPU {cpu}"),
                                if pm & (1usize << cpu) != 0 { MF_CHECKED } else { MENU_ITEM_FLAGS(0) },
                            );
                        }
                    }
                }
                let t = crate::wide::to_wide_z("Set affinity");
                unsafe {
                    let _ = crate::lang::AppendMenuW(menu, MF_POPUP | if has_p && sm != 0 { MENU_ITEM_FLAGS(0) } else { MF_GRAYED }, asub.0 as usize, crate::wide::pcw(&t));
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
            add(menu, 18, "Copy command line", if has_p { MENU_ITEM_FLAGS(0) } else { MF_GRAYED });
            sep(menu);
            add(menu, 19, "Save its memory in a file", if pids.len() == 1 { MENU_ITEM_FLAGS(0) } else { MF_GRAYED });
        }
    }
    // SAFETY: the menu belongs to this function; the owner window belongs to this thread.
    let id = unsafe {
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, h, None).0 as usize;
        let _ = DestroyMenu(menu);
        id
    };
    if id == 0 || id == 41 && !sure_to_sign_out(h) {
        return;
    }
    with_app(|a| {
        match id {
            1 => a.end_task(false),
            18 => {
                let lines: Vec<String> = pids.iter().filter_map(|p| aether_core::proc::process_cmdline(*p)).collect();
                if lines.is_empty() {
                    a.set_status("Cannot read the command line of this process", false);
                } else {
                    aether_core::clipboard::set_text(h, &lines.join("\r\n"));
                }
            }
            19 => {
                if let Some(p) = pids.first().and_then(|p| a.m.proc(*p)) {
                    super::dump::start(h, p.pid, &p.name);
                    a.set_status("Saving the memory of the process. This can take a while.", true);
                }
            }
            40 | 41 => {
                if let Some(s) = session {
                    let r = if id == 40 { super::users::disconnect(s) } else { super::users::sign_out(s) };
                    a.report(r, "");
                }
            }
            17 => {
                if let Some(&pid) = a.selected_pids().first() {
                    let res = actions::restart_process(pid);
                    a.report(res, "App restarted");
                }
            }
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
            100..=102 => {
                if let Some((_, sm)) = aff {
                    let mask = match id {
                        100 => sm,
                        101 => actions::half_affinity_mask(sm, false),
                        _ => actions::half_affinity_mask(sm, true),
                    };
                    let mut res = Ok(());
                    for p in a.selected_pids() {
                        let r = actions::set_affinity(p, mask);
                        if res.is_ok() {
                            res = r;
                        }
                    }
                    a.report(res, "CPU affinity updated");
                }
            }
            200..=263 => {
                let cpu = id - 200;
                if let Some((pm, sm)) = aff {
                    if let Some(mask) = actions::toggle_affinity_bit(pm, sm, cpu) {
                        let mut res = Ok(());
                        for p in a.selected_pids() {
                            let r = actions::set_affinity(p, mask);
                            if res.is_ok() {
                                res = r;
                            }
                        }
                        a.report(res, &format!("Toggled CPU {cpu} affinity"));
                    } else {
                        a.set_status("At least one processor must remain enabled", false);
                    }
                }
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
                    aether_core::clipboard::set_text(h, r.cells.first().map(String::as_str).unwrap_or(""));
                }
            }
            9 => {
                aether_core::clipboard::set_text(h, &pids.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(" "));
            }
            16 => {
                if let Some(p) = a.selected_path() {
                    aether_core::clipboard::set_text(h, &p);
                }
            }
            20..=22 => a.service_op((id - 20) as u8),
            30 => {
                let en = startup.as_ref().is_some_and(|e| e.enabled);
                a.startup_set(!en);
            }
            31 => {
                if let Some(e) = &startup {
                    aether_core::clipboard::set_text(h, &e.command);
                }
            }
            _ => {}
        }
    });
    redraw(h);
}

/// Dark/light themed column picker menu shown when right-clicking the Processes table header.
pub(super) fn column_menu(h: HWND, pt: POINT) {
    let Some(mask) = with_app(|a| a.proc_cols) else { return };
    // SAFETY: temporary popup menu destroyed right after TrackPopupMenu.
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    let items: [(usize, u32, &str); 9] = [
        (1, COL_PID, "PID"),
        (2, COL_STATUS, "Status"),
        (3, COL_CPU, "CPU"),
        (4, COL_MEM, "Memory"),
        (5, COL_DISK, "Disk"),
        (6, COL_NET, "Network"),
        (7, COL_GPU, "GPU"),
        (8, COL_GPU_ENG, "GPU engine"),
        (9, COL_POWER, "Power usage"),
    ];
    for (id, bit, label) in items {
        let t = crate::wide::to_wide_z(label);
        let fl = if mask & bit != 0 { MF_CHECKED } else { MENU_ITEM_FLAGS(0) };
        unsafe {
            let _ = crate::lang::AppendMenuW(menu, MF_STRING | fl, id, crate::wide::pcw(&t));
        }
    }
    unsafe {
        let _ = crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
        let rst = crate::wide::to_wide_z("Reset column widths");
        let _ = crate::lang::AppendMenuW(menu, MF_STRING, 50, crate::wide::pcw(&rst));
    }
    let id = unsafe {
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, h, None).0 as usize;
        let _ = DestroyMenu(menu);
        id
    };
    if id == 0 {
        return;
    }
    with_app(|a| {
        if id == 50 {
            a.col_widths[page_index(Page::Procs)].clear();
        } else if let Some(&(_, bit, _)) = items.iter().find(|x| x.0 == id) {
            a.proc_cols ^= bit;
            if a.proc_cols == 0 {
                a.proc_cols = COL_CPU | COL_MEM;
            }
            a.col_widths[page_index(Page::Procs)].clear();
            let _ = crate::reg::set_our_dword(REG_PROC_COLS, a.proc_cols);
        }
    });
    redraw(h);
}

/// Dark/light themed native Fluent dropdown menu for Settings page ComboBoxes.
pub(super) fn settings_dropdown(h: HWND, idx: usize, pt: POINT) {
    let Some((cur_page, cur_speed, cur_theme)) = with_app(|a| {
        let p = crate::reg::get_string(crate::reg::OUR_KEY, "TaskMgrPage").unwrap_or_default();
        let pi = PAGES[..7].iter().position(|x| x.3 == p).unwrap_or(0);
        let si = match a.speed {
            0 => 3,
            s if s <= 500 => 0,
            s if s <= 1000 => 1,
            _ => 2,
        };
        (pi, si, a.theme_mode as usize)
    }) else {
        return;
    };
    let (opts, active): (Vec<&str>, usize) = match idx {
        0 => (PAGES[..7].iter().map(|x| x.1).collect(), cur_page),
        1 => (vec!["High", "Normal", "Low", "Paused"], cur_speed),
        2 => (vec!["Use system setting", "Light", "Dark"], cur_theme),
        _ => return,
    };
    // SAFETY: temporary popup menu destroyed right after TrackPopupMenu.
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    for (i, lbl) in opts.iter().enumerate() {
        let t = crate::wide::to_wide_z(lbl);
        let fl = if i == active { MF_CHECKED } else { MENU_ITEM_FLAGS(0) };
        unsafe {
            let _ = crate::lang::AppendMenuW(menu, MF_STRING | fl, i + 1, crate::wide::pcw(&t));
        }
    }
    let picked = unsafe {
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTBUTTON, pt.x, pt.y, None, h, None).0 as usize;
        let _ = DestroyMenu(menu);
        id
    };
    if picked == 0 {
        return;
    }
    let choice = picked - 1;
    with_app(|a| match idx {
        0 => {
            let p = PAGES[choice.min(6)].3;
            let _ = crate::reg::set_string(crate::reg::OUR_KEY, "TaskMgrPage", p);
            a.set_status("Default start page updated", true);
        }
        1 => a.set_speed([500, 1000, 4000, 0][choice.min(3)]),
        2 => a.set_theme_mode(choice as u8),
        _ => {}
    });
    redraw(h);
}

/// Dark/light themed context menu when right-clicking a Performance graph (matches Windows 11 Task Manager).
pub(super) fn perf_menu(h: HWND, pt: POINT) {
    let Some((sel, per_core, show_kernel)) = with_app(|a| (a.perf_sel, a.per_core, a.show_kernel)) else { return };
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    let add = |m: HMENU, id: usize, label: &str, fl: MENU_ITEM_FLAGS| {
        let t = crate::wide::to_wide_z(label);
        unsafe {
            let _ = crate::lang::AppendMenuW(m, MF_STRING | fl, id, crate::wide::pcw(&t));
        }
    };
    if sel == 0 {
        add(menu, 1, "Overall utilization", if !per_core { MF_CHECKED } else { MENU_ITEM_FLAGS(0) });
        add(menu, 2, "Logical processors", if per_core { MF_CHECKED } else { MENU_ITEM_FLAGS(0) });
        unsafe {
            let _ = crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
        }
        add(menu, 3, "Show kernel times", if show_kernel { MF_CHECKED } else { MENU_ITEM_FLAGS(0) });
        unsafe {
            let _ = crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
        }
    }
    add(menu, 10, "Copy", MENU_ITEM_FLAGS(0));
    let id = unsafe {
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, h, None).0 as usize;
        let _ = DestroyMenu(menu);
        id
    };
    match id {
        1 => {
            with_app(|a| a.per_core = false);
        }
        2 => {
            with_app(|a| a.per_core = true);
        }
        3 => {
            with_app(|a| a.show_kernel = !a.show_kernel);
        }
        10 => {
            if let Some(summary) = with_app(|a| a.perf_summary_text()) {
                aether_core::clipboard::set_text(h, &summary);
                with_app(|a| a.set_status("Copied performance summary to clipboard", true));
            }
        }
        _ => {}
    }
    redraw(h);
}

/// "See more" overflow menu at the end of the command bar (Windows 11 Task Manager): refresh, update speed,
/// and expand or collapse every group on the Processes page.
pub(super) fn more_menu(h: HWND, pt: POINT) {
    let Some((page, speed)) = with_app(|a| (a.page, a.speed)) else { return };
    let cur = match speed {
        0 => 3,
        s if s <= 500 => 0,
        s if s <= 1000 => 1,
        _ => 2,
    };
    // SAFETY: temporary menus destroyed right after TrackPopupMenu (the submenu is owned by the parent).
    let id = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let Ok(sub) = CreatePopupMenu() else {
            let _ = DestroyMenu(menu);
            return;
        };
        let add = |m: HMENU, id: usize, label: &str, fl: MENU_ITEM_FLAGS| {
            let t = crate::wide::to_wide_z(label);
            let _ = crate::lang::AppendMenuW(m, MF_STRING | fl, id, crate::wide::pcw(&t));
        };
        for (i, l) in ["High", "Normal", "Low", "Paused"].iter().enumerate() {
            add(sub, 20 + i, l, if i == cur { MF_CHECKED } else { MENU_ITEM_FLAGS(0) });
        }
        add(menu, 1, "Refresh now", MENU_ITEM_FLAGS(0));
        add(menu, sub.0 as usize, "Update speed", MF_POPUP);
        if page == Page::Procs {
            let _ = crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
            add(menu, 2, "Expand all", MENU_ITEM_FLAGS(0));
            add(menu, 3, "Collapse all", MENU_ITEM_FLAGS(0));
        }
        if aether_shell_core::takeover::to_windows::possible() {
            let _ = crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
            add(menu, 4, "Switch to Windows", MENU_ITEM_FLAGS(0));
        }
        add(menu, 5, "Help\tF1", MENU_ITEM_FLAGS(0));
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTBUTTON | TPM_RIGHTALIGN, pt.x, pt.y, None, h, None).0 as usize;
        let _ = DestroyMenu(menu);
        id
    };
    if id == 4 {
        return aether_shell_core::takeover::to_windows::ask();
    }
    if id == 5 {
        return aether_shell_core::guide::show(h, "taskmgr");
    }
    with_app(|a| match id {
        1 => {
            a.refresh_lists(true);
            a.tick();
        }
        2 => {
            a.collapsed_sections.clear();
            let (_, rows) = a.table();
            for r in rows {
                if r.id.starts_with("g:") {
                    a.expanded.insert(r.id);
                }
            }
        }
        3 => a.expanded.clear(),
        20..=23 => a.set_speed([500, 1000, 4000, 0][id - 20]),
        _ => {}
    });
    redraw(h);
}
