//! Task Manager model: turns raw snapshots (`sys.rs`) into per-second rates, graph history, and grouped
//! process rows (Apps / Background processes / Windows processes) like Windows 11 Task Manager.

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

use super::sys::{self, RawProc};

pub const HIST: usize = 60;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Kind {
    App,
    Background,
    Windows,
}

/// Fixed per-process data (read once): path, friendly name, user.
#[derive(Clone, Default)]
pub struct Meta {
    pub path: Option<String>,
    pub desc: String,
    pub user: Option<String>,
    /// Lower-case exe name, and whether it lies in the Windows folder: needed every second for every process.
    pub lname: String,
    pub in_windir: bool,
}

#[derive(Clone)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub create: i64,
    pub session: u32,
    pub cpu: f64,
    pub mem: u64,
    pub commit: u64,
    pub disk: f64,
    pub gpu: f64,
    pub gpu_engine: String,
    pub handles: u32,
    pub threads: u32,
    pub base_prio: i32,
    pub kind: Kind,
    /// Main window title (for app processes).
    pub title: Option<String>,
    pub meta: Rc<Meta>,
    /// Services running in this process (svchost).
    pub services: Vec<String>,
}

/// One row on the Processes page: a group (several processes of one exe) or a single process.
#[derive(Clone)]
pub struct Group {
    pub key: String,
    pub kind: Kind,
    pub name: String,
    pub pids: Vec<u32>,
    pub cpu: f64,
    pub mem: u64,
    pub disk: f64,
    pub gpu: f64,
    pub path: Option<String>,
}

pub struct Ring(pub VecDeque<f32>);

impl Ring {
    fn new() -> Ring {
        Ring(std::iter::repeat_n(0.0, HIST).collect())
    }
    fn push(&mut self, v: f32) {
        if self.0.len() >= HIST {
            self.0.pop_front();
        }
        self.0.push_back(v);
    }
    pub fn last(&self) -> f32 {
        self.0.back().copied().unwrap_or(0.0)
    }
}

pub struct Disk {
    pub name: String,
    pub active: f64,
    pub read: f64,
    pub write: f64,
    pub resp_ms: f64,
    pub hist: Ring,
    pub hist_rw: Ring,
    pub spec: sys::DiskSpec,
}

pub struct Net {
    pub alias: String,
    pub desc: String,
    pub wifi: bool,
    pub speed: u64,
    pub rx: f64,
    pub tx: f64,
    prev: (u64, u64),
    pub hist_rx: Ring,
    pub hist_tx: Ring,
    pub extra: sys::NetExtra,
}

pub struct Gpu {
    pub name: String,
    pub luid: String,
    pub util: f64,
    pub dedicated_total: u64,
    pub dedicated_used: f64,
    pub shared_total: u64,
    pub shared_used: f64,
    pub driver_ver: String,
    pub driver_date: String,
    pub engines: Vec<(String, f64)>,
    pub engine_hist: HashMap<String, Ring>,
    pub hist: Ring,
    pub ded_hist: Ring,
    pub shared_hist: Ring,
}

#[derive(Clone, Default)]
pub struct AppHistEntry {
    pub name: String,
    pub path: Option<String>,
    pub cpu_secs: f64,
    pub io_bytes: u64,
    pub is_app: bool,
}

pub struct Model {
    buf: Vec<u8>,
    pub tick_count: u64,
    pub ncpu: usize,
    pub cores: usize,
    pub sockets: usize,
    pub cpu_name: String,
    pub cpu_spec: sys::CpuSpec,
    pub cpu_max_mhz: u32,
    pub cpu_mhz: u32,
    pub cpu: f64,
    pub cpu_kernel: f64,
    pub cpu_hist: Ring,
    pub cpu_kernel_hist: Ring,
    pub core_hist: Vec<Ring>,
    prev_sys: (u64, u64, u64),
    prev_cores: Vec<(u64, u64)>,
    prev: HashMap<(u32, i64), (i64, u64)>,
    last: Instant,
    pub procs: Vec<Proc>,
    metas: HashMap<(u32, i64), Rc<Meta>>,
    descs: HashMap<String, String>,
    /// Apps of the Store by their file, in small letters.
    pub store_apps: HashMap<String, String>,
    pub mem: sys::MemInfo,
    pub mem_spec: sys::MemSpec,
    pub mem_hist: Ring,
    pub disks: Vec<Disk>,
    pub nets: Vec<Net>,
    pub gpus: Vec<Gpu>,
    pub app_hist: HashMap<String, AppHistEntry>,
    pdh: Option<sys::Pdh>,
    heavy_ready: bool,
    /// pid -> service names (filled from the Services page).
    pub svc_by_pid: HashMap<u32, Vec<String>>,
    windir: String,
}

/// One StringFileInfo value (FileDescription, CompanyName, ...) from a file's version resource.
pub fn version_field(path: &str, field: &str) -> Option<String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    let p = HSTRING::from(path);
    // SAFETY: local version buffer; the pointer returned by VerQueryValue points into it.
    unsafe {
        let n = GetFileVersionInfoSizeW(&p, None);
        if n == 0 {
            return None;
        }
        let mut data = vec![0u8; n as usize];
        GetFileVersionInfoW(&p, None, n, data.as_mut_ptr() as _).ok()?;
        let mut tr: *mut u16 = std::ptr::null_mut();
        let mut len = 0u32;
        let lang = if VerQueryValueW(data.as_ptr() as _, &HSTRING::from(r"\VarFileInfo\Translation"), &mut tr as *mut _ as _, &mut len).as_bool() && len >= 4 {
            format!("{:04x}{:04x}", *tr, *tr.add(1))
        } else {
            "040904b0".to_string()
        };
        for l in [lang.as_str(), "040904b0", "040904e4"] {
            let q = HSTRING::from(format!(r"\StringFileInfo\{l}\{field}"));
            let mut s: *mut u16 = std::ptr::null_mut();
            if VerQueryValueW(data.as_ptr() as _, PCWSTR(q.as_ptr()), &mut s as *mut _ as _, &mut len).as_bool() && len > 1 {
                let v = String::from_utf16_lossy(std::slice::from_raw_parts(s, len as usize - 1)).trim().to_string();
                if !v.is_empty() {
                    return Some(v);
                }
            }
        }
        None
    }
}

/// Name without ".exe" when there is no file description.
fn plain_name(name: &str) -> String {
    name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name).to_string()
}

const CRITICAL: &[&str] = &[
    "system", "registry", "smss.exe", "csrss.exe", "wininit.exe", "services.exe", "lsass.exe", "winlogon.exe",
    "svchost.exe", "fontdrvhost.exe", "dwm.exe", "memory compression", "lsaiso.exe", "spoolsv.exe", "wudfhost.exe",
    "secure system", "system interrupts",
];

/// Processes that own an app window (like Task Manager's "Apps" section), pid -> title.
fn app_windows() -> HashMap<u32, String> {
    unsafe extern "system" fn child(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        // SAFETY: lp points to the caller's Option<u32> during enumeration.
        let out = &mut *(lp.0 as *mut Option<u32>);
        let mut cls = [0u16; 64];
        let n = GetClassNameW(h, &mut cls);
        if String::from_utf16_lossy(&cls[..n as usize]) == "Windows.UI.Core.CoreWindow" {
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            *out = Some(pid);
            return false.into();
        }
        true.into()
    }
    unsafe extern "system" fn top(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        // SAFETY: lp points to the caller's HashMap during enumeration.
        let map = &mut *(lp.0 as *mut HashMap<u32, String>);
        if !IsWindowVisible(h).as_bool() {
            return true.into();
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        let has_app = ex & WS_EX_APPWINDOW.0 != 0;
        let has_tool = ex & WS_EX_TOOLWINDOW.0 != 0;
        if has_tool && !has_app {
            return true.into();
        }
        if !has_app && GetWindow(h, GW_OWNER).is_ok_and(|o| !o.0.is_null()) {
            return true.into();
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as _, 4);
        let len = GetWindowTextLengthW(h);
        if len <= 0 {
            return true.into();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(h, &mut buf);
        let title = String::from_utf16_lossy(&buf[..n as usize]);
        if matches!(title.as_str(), "Program Manager" | "Default IME" | "MSCTFIME UI") {
            return true.into();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let mut cls = [0u16; 64];
        let cn = GetClassNameW(h, &mut cls);
        if String::from_utf16_lossy(&cls[..cn as usize]) == "ApplicationFrameWindow" {
            // UWP apps: the real process owns the CoreWindow inside the frame.
            let mut real: Option<u32> = None;
            let _ = EnumChildWindows(Some(h), Some(child), LPARAM(&mut real as *mut _ as isize));
            match real {
                Some(p) => pid = p,
                None => return true.into(),
            }
        } else if cloaked != 0 && cloaked != 2 {
            // Keep DWM_CLOAKED_SHELL (2 = window on another virtual desktop) as an App, like Windows 11 Task Manager.
            return true.into();
        }
        map.entry(pid).or_insert(title);
        true.into()
    }
    let mut map: HashMap<u32, String> = HashMap::new();
    // SAFETY: the callback only uses map while EnumWindows runs.
    unsafe {
        let _ = EnumWindows(Some(top), LPARAM(&mut map as *mut _ as isize));
    }
    map
}

impl Model {
    /// Fast, non-blocking initial construction so the window appears in < 100 ms.
    /// Call `init_heavy()` right after the first paint to load DXGI/PDH/WMI specs.
    pub fn new() -> Model {
        let ncpu = sys::logical_cpus();
        let (cores, sockets) = sys::cores_sockets();
        let (cur, max) = sys::cpu_mhz(ncpu);
        let mem = sys::memory();
        let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_ascii_lowercase();
        Model {
            buf: Vec::new(),
            tick_count: 0,
            ncpu,
            cores,
            sockets,
            cpu_name: sys::cpu_name(),
            cpu_spec: sys::CpuSpec::default(),
            cpu_max_mhz: max,
            cpu_mhz: cur,
            cpu: 0.0,
            cpu_kernel: 0.0,
            cpu_hist: Ring::new(),
            cpu_kernel_hist: Ring::new(),
            core_hist: (0..ncpu).map(|_| Ring::new()).collect(),
            prev_sys: sys::system_times_full(),
            prev_cores: sys::core_times(ncpu),
            prev: HashMap::new(),
            last: Instant::now(),
            procs: Vec::new(),
            metas: HashMap::new(),
            descs: HashMap::new(),
            store_apps: HashMap::new(),
            mem,
            mem_spec: sys::MemSpec::default(),
            mem_hist: Ring::new(),
            disks: Vec::new(),
            nets: Vec::new(),
            gpus: Vec::new(),
            app_hist: HashMap::new(),
            pdh: None,
            heavy_ready: false,
            svc_by_pid: HashMap::new(),
            windir,
        }
    }

    /// Deferred heavy hardware/PDH initialization (DXGI GPUs, PDH counters, CPU/RAM specs).
    pub fn init_heavy(&mut self) {
        if self.heavy_ready {
            return;
        }
        self.heavy_ready = true;
        self.cpu_spec = sys::cpu_spec();
        self.mem_spec = sys::mem_spec(self.mem.total);
        self.gpus = sys::gpu_adapters()
            .into_iter()
            .map(|g| Gpu {
                name: g.name,
                luid: g.luid,
                util: 0.0,
                dedicated_total: g.dedicated_total,
                dedicated_used: 0.0,
                shared_total: g.shared_total,
                shared_used: 0.0,
                driver_ver: g.driver_ver,
                driver_date: g.driver_date,
                engines: Vec::new(),
                engine_hist: HashMap::new(),
                hist: Ring::new(),
                ded_hist: Ring::new(),
                shared_hist: Ring::new(),
            })
            .collect();
        self.pdh = sys::Pdh::new();
    }

    pub fn clear_app_history(&mut self) {
        self.app_hist.clear();
    }

    /// Does this file lie in the Windows folder?
    pub fn is_windows(&self, path: &str) -> bool {
        path.to_ascii_lowercase().starts_with(&self.windir)
    }

    fn meta(&mut self, p: &RawProc) -> Rc<Meta> {
        let key = (p.pid, p.create);
        if let Some(m) = self.metas.get(&key) {
            return m.clone();
        }
        let path = sys::image_path(p.pid);
        if let Some(l) = path.as_ref().map(|p| p.to_ascii_lowercase()).filter(|l| l.contains(r"\windowsapps\") || l.contains(r"\systemapps\")) {
            if !self.store_apps.contains_key(&l) {
                if let Some(a) = super::icons::app_of(p.pid) {
                    self.store_apps.insert(l, a);
                }
            }
        }
        let desc = match &path {
            Some(pa) => match self.descs.get(pa) {
                Some(d) => d.clone(),
                None => {
                    let d = version_field(pa, "FileDescription").unwrap_or_else(|| plain_name(&p.name));
                    self.descs.insert(pa.clone(), d.clone());
                    d
                }
            },
            None => plain_name(&p.name),
        };
        let in_windir = path.as_deref().is_some_and(|x| x.to_ascii_lowercase().starts_with(&self.windir));
        let m = Rc::new(Meta { path, desc, user: None, lname: p.name.to_ascii_lowercase(), in_windir });
        self.metas.insert(key, m.clone());
        m
    }

    /// Take a new sample (called every update interval).
    pub fn sample(&mut self) {
        self.sample_for(true);
    }

    /// Page-scoped sample: skips expensive PDH disk/GPU wildcard reads when `need_pdh` is false.
    pub fn sample_for(&mut self, need_pdh: bool) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f64().max(0.05);
        self.last = now;
        let elapsed_100ns = dt * 1e7;
        self.tick_count = self.tick_count.wrapping_add(1);

        // Total, kernel, and per-core CPU.
        let s = sys::system_times_full();
        let (di, dk, dtot) = (
            s.0.saturating_sub(self.prev_sys.0),
            s.1.saturating_sub(self.prev_sys.1),
            s.2.saturating_sub(self.prev_sys.2),
        );
        self.prev_sys = s;
        self.cpu = if dtot > 0 { (100.0 * (1.0 - di as f64 / dtot as f64)).clamp(0.0, 100.0) } else { 0.0 };
        self.cpu_kernel = if dtot > 0 { (100.0 * dk as f64 / dtot as f64).clamp(0.0, self.cpu) } else { 0.0 };
        self.cpu_hist.push(self.cpu as f32);
        self.cpu_kernel_hist.push(self.cpu_kernel as f32);
        let cores = sys::core_times(self.ncpu);
        for (i, c) in cores.iter().enumerate() {
            let p = self.prev_cores.get(i).copied().unwrap_or(*c);
            let (di, dt) = (c.0.saturating_sub(p.0), c.1.saturating_sub(p.1));
            let v = if dt > 0 { (100.0 * (1.0 - di as f64 / dt as f64)).clamp(0.0, 100.0) } else { 0.0 };
            if let Some(r) = self.core_hist.get_mut(i) {
                r.push(v as f32);
            }
        }
        self.prev_cores = cores;
        self.cpu_mhz = sys::cpu_mhz(self.ncpu).0;

        // Memory.
        self.mem = sys::memory();
        let used = self.mem.total.saturating_sub(self.mem.avail) as f64;
        self.mem_hist.push((100.0 * used / self.mem.total.max(1) as f64) as f32);

        // PDH: disk and GPU (skipped on non-resource pages to keep background CPU minimal).
        let mut gpu_pid: HashMap<u32, (f64, String)> = HashMap::new();
        if need_pdh {
            if let Some(pdh) = &self.pdh {
                pdh.collect();
                let ds = pdh.disks();
                for (name, active, r, w, resp_ms) in ds.iter() {
                    let i = match self.disks.iter().position(|d| &d.name == name) {
                        Some(i) => i,
                        None => {
                            let (num_s, letters) = name.split_once(' ').unwrap_or((name.as_str(), ""));
                            let spec = num_s.parse::<u32>().map(|n| sys::disk_spec(n, letters)).unwrap_or_default();
                            self.disks.push(Disk {
                                name: name.clone(),
                                active: 0.0,
                                read: 0.0,
                                write: 0.0,
                                resp_ms: 0.0,
                                hist: Ring::new(),
                                hist_rw: Ring::new(),
                                spec,
                            });
                            self.disks.len() - 1
                        }
                    };
                    let d = &mut self.disks[i];
                    d.active = *active;
                    d.read = *r;
                    d.write = *w;
                    d.resp_ms = *resp_ms;
                    d.hist.push(*active as f32);
                    d.hist_rw.push((*r + *w) as f32);
                }
                self.disks.retain(|d| ds.iter().any(|x| x.0 == d.name));
                let eng = pdh.gpu_engines();
                let mem = pdh.gpu_dedicated();
                let shmem = pdh.gpu_shared();
                for g in self.gpus.iter_mut() {
                    let mut by_type: HashMap<String, f64> = HashMap::new();
                    for (_, luid, ty, v) in eng.iter().filter(|e| e.1.eq_ignore_ascii_case(&g.luid)) {
                        let _ = luid;
                        *by_type.entry(ty.clone()).or_default() += *v;
                    }
                    // Ensure core engines always appear cleanly in the 2x2 grid.
                    for (k, v) in by_type.iter() {
                        g.engine_hist.entry(k.clone()).or_insert_with(Ring::new).push((*v).min(100.0) as f32);
                    }
                    for (k, r) in g.engine_hist.iter_mut() {
                        if !by_type.contains_key(k) {
                            r.push(0.0);
                        }
                    }
                    let mut engines: Vec<(String, f64)> = by_type.into_iter().map(|(k, v)| (k, v.min(100.0))).collect();
                    engines.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
                    g.util = engines.first().map_or(0.0, |e| e.1);
                    g.engines = engines;
                    g.dedicated_used = mem.iter().filter(|m| m.0.eq_ignore_ascii_case(&g.luid)).map(|m| m.1).sum();
                    g.shared_used = shmem.iter().filter(|m| m.0.eq_ignore_ascii_case(&g.luid)).map(|m| m.1).sum();
                    g.hist.push(g.util as f32);
                    let ded_pct = if g.dedicated_total > 0 { 100.0 * g.dedicated_used / g.dedicated_total as f64 } else { 0.0 };
                    let sh_pct = if g.shared_total > 0 { 100.0 * g.shared_used / g.shared_total as f64 } else { 0.0 };
                    g.ded_hist.push(ded_pct.clamp(0.0, 100.0) as f32);
                    g.shared_hist.push(sh_pct.clamp(0.0, 100.0) as f32);
                }
                // Per process: busiest engine (like Task Manager's GPU column).
                let mut per: HashMap<(u32, String), f64> = HashMap::new();
                for (pid, _, ty, v) in eng {
                    *per.entry((pid, ty)).or_default() += v;
                }
                for ((pid, ty), v) in per {
                    let e = gpu_pid.entry(pid).or_insert((0.0, String::new()));
                    if v > e.0 {
                        *e = (v.min(100.0), ty);
                    }
                }
            }
        }

        // Network.
        let ifs = sys::net_ifs();
        for f in ifs.iter() {
            let i = match self.nets.iter().position(|n| n.alias == f.alias) {
                Some(i) => i,
                None => {
                    let extra = sys::net_extra(&f.alias, f.wifi);
                    self.nets.push(Net {
                        alias: f.alias.clone(),
                        desc: f.desc.clone(),
                        wifi: f.wifi,
                        speed: f.speed,
                        rx: 0.0,
                        tx: 0.0,
                        prev: (f.rx, f.tx),
                        hist_rx: Ring::new(),
                        hist_tx: Ring::new(),
                        extra,
                    });
                    self.nets.len() - 1
                }
            };
            let n = &mut self.nets[i];
            n.rx = f.rx.saturating_sub(n.prev.0) as f64 * 8.0 / dt;
            n.tx = f.tx.saturating_sub(n.prev.1) as f64 * 8.0 / dt;
            n.prev = (f.rx, f.tx);
            n.speed = f.speed;
            n.hist_rx.push(n.rx as f32);
            n.hist_tx.push(n.tx as f32);
            if self.tick_count % 15 == 0 {
                n.extra = sys::net_extra(&n.alias, n.wifi);
            }
        }
        self.nets.retain(|n| ifs.iter().any(|f| f.alias == n.alias));

        // Processes.
        let mut buf = std::mem::take(&mut self.buf);
        let raw = sys::processes(&mut buf);
        self.buf = buf;
        let wins = app_windows();
        let ncpu = self.ncpu as f64;
        let mut next_prev = HashMap::with_capacity(raw.len());
        let mut procs = Vec::with_capacity(raw.len());
        for p in raw.iter() {
            let key = (p.pid, p.create);
            let (dcpu_s, dio, cpu, disk) = match self.prev.get(&key) {
                Some(&(c, io)) => {
                    let dc = (p.cpu - c).max(0) as f64;
                    let di = p.io.saturating_sub(io);
                    (
                        dc / 1e7,
                        di,
                        (100.0 * dc / (elapsed_100ns * ncpu)).clamp(0.0, 100.0),
                        di as f64 / dt,
                    )
                }
                None => (0.0, 0, 0.0, 0.0),
            };
            next_prev.insert(key, (p.cpu, p.io));
            let meta = if p.pid == 0 { Rc::new(Meta { desc: "System Idle Process".into(), ..Default::default() }) } else { self.meta(p) };
            let lname = meta.lname.as_str();
            let title = wins.get(&p.pid).cloned();
            let in_windir = meta.in_windir;
            let kind = if title.is_some() && lname != "explorer.exe" || (lname == "explorer.exe" && title.is_some() && p.session != 0) {
                Kind::App
            } else if p.pid <= 4 || CRITICAL.contains(&lname) || (p.session == 0 && in_windir) {
                Kind::Windows
            } else {
                Kind::Background
            };
            // Accumulate lightweight per-app history counters.
            if p.pid > 4 && (dcpu_s > 0.0 || dio > 0 || kind == Kind::App) {
                if !self.app_hist.contains_key(lname) {
                    let e = AppHistEntry { name: meta.desc.clone(), path: meta.path.clone(), cpu_secs: 0.0, io_bytes: 0, is_app: kind == Kind::App };
                    self.app_hist.insert(lname.to_string(), e);
                }
                let Some(e) = self.app_hist.get_mut(lname) else { continue };
                e.cpu_secs += dcpu_s;
                e.io_bytes = e.io_bytes.saturating_add(dio);
                if kind == Kind::App {
                    e.is_app = true;
                }
            }
            let (gpu, gpu_engine) = gpu_pid.get(&p.pid).cloned().unwrap_or((0.0, String::new()));
            procs.push(Proc {
                pid: p.pid,
                ppid: p.ppid,
                name: p.name.clone(),
                create: p.create,
                session: p.session,
                cpu,
                mem: p.ws_private,
                commit: p.commit,
                disk,
                gpu,
                gpu_engine,
                handles: p.handles,
                threads: p.threads,
                base_prio: p.base_prio,
                kind,
                title,
                meta,
                services: self.svc_by_pid.get(&p.pid).cloned().unwrap_or_default(),
            });
        }
        self.metas.retain(|k, _| next_prev.contains_key(k));
        self.prev = next_prev;
        self.procs = procs;
    }

    /// Processes page rows: processes of one exe are merged; background processes of the same exe as an app join
    /// that app's group. svchost is shown per process with its service names.
    pub fn groups(&self, filter: &str) -> Vec<Group> {
        let f = filter.trim().to_lowercase();
        let app_exes: Vec<String> = self.procs.iter().filter(|p| p.kind == Kind::App).map(|p| p.name.to_ascii_lowercase()).collect();
        let mut map: HashMap<String, Group> = HashMap::new();
        for p in self.procs.iter().filter(|p| p.pid != 0) {
            let lname = p.name.to_ascii_lowercase();
            let kind = if app_exes.contains(&lname) { Kind::App } else { p.kind };
            let (key, name) = if lname == "svchost.exe" {
                let n = if p.services.is_empty() { "Service Host".to_string() } else { format!("Service Host: {}", p.services.join(", ")) };
                (format!("svc:{}", p.pid), n)
            } else {
                (format!("{:?}:{lname}", kind), p.meta.desc.clone())
            };
            if !f.is_empty() {
                let hay = format!("{} {} {} {}", name, p.name, p.pid, p.title.as_deref().unwrap_or("")).to_lowercase();
                if !hay.contains(&f) {
                    continue;
                }
            }
            let g = map.entry(key.clone()).or_insert_with(|| Group {
                key,
                kind,
                name,
                pids: Vec::new(),
                cpu: 0.0,
                mem: 0,
                disk: 0.0,
                gpu: 0.0,
                path: p.meta.path.clone(),
            });
            g.pids.push(p.pid);
            g.cpu += p.cpu;
            g.mem += p.mem;
            g.disk += p.disk;
            g.gpu = g.gpu.max(p.gpu);
        }
        map.into_values().collect()
    }

    pub fn proc(&self, pid: u32) -> Option<&Proc> {
        self.procs.iter().find(|p| p.pid == pid)
    }

    /// User name owning the process (read once, then cached).
    pub fn user_of(&mut self, pid: u32) -> String {
        let Some(i) = self.procs.iter().position(|p| p.pid == pid) else { return String::new() };
        let key = (pid, self.procs[i].create);
        if let Some(u) = self.metas.get(&key).and_then(|m| m.user.clone()) {
            return u;
        }
        let u = super::users::process_user(pid).unwrap_or_else(|| if self.procs[i].session == 0 { "SYSTEM".into() } else { String::new() });
        if let Some(m) = self.metas.get_mut(&key) {
            Rc::make_mut(m).user = Some(u.clone());
        }
        Rc::make_mut(&mut self.procs[i].meta).user = Some(u.clone());
        u
    }
}
