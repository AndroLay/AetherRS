//! System summary & standalone tool launcher page for AetherRS System Tools (`aetheradmin.exe --page=system`).
//! Reuses live hardware/OS collection from `about_info` (zero fabricated values) and provides direct
//! one-click launchers for independent Windows & AetherRS tools (Audit §10.1 & B11).

use std::sync::mpsc::{channel, Receiver};

use crate::aether_settings::model::about_info::{self, AboutSnapshot};

use super::control;
use super::ui::{Ask, News, Tool, Ui};
use super::Rect;

const TOOL_BASE: u32 = 100;

struct LaunchTool {
    label: &'static str,
    note: &'static str,
    kind: ToolTarget,
}

enum ToolTarget {
    Aether(&'static str, &'static [&'static str]),
    Console(&'static str),
    Sys32(&'static str),
    Registry,
    Environment,
    ControlStandalone,
    WakeDiag,
}

const TOOLS: &[LaunchTool] = &[
    LaunchTool { label: "Control Panel", note: "Standalone AetherRS Control Panel window", kind: ToolTarget::ControlStandalone },
    LaunchTool { label: "Registry Editor", note: "Native Windows Registry Editor (regedit.exe)", kind: ToolTarget::Registry },
    LaunchTool { label: "Environment Variables", note: "Native Windows User & System Variables (sysdm.cpl)", kind: ToolTarget::Environment },
    LaunchTool { label: "Disk Cleanup & Map", note: "Largest files, storage map, and safe temporary cleanup", kind: ToolTarget::Aether("aethercleanup.exe", &[]) },
    LaunchTool { label: "Task Manager", note: "Processes, CPU, RAM, GPU, and startup impact", kind: ToolTarget::Aether("aethertaskmgr.exe", &[]) },
    LaunchTool { label: "Sleep & wake diagnostics", note: "Inspect what is keeping this PC awake (powercfg /requests & /lastwake)", kind: ToolTarget::WakeDiag },
    LaunchTool { label: "Services", note: "Native Windows Services console (services.msc)", kind: ToolTarget::Console("services.msc") },
    LaunchTool { label: "Event Viewer", note: "Native Windows Event Viewer console (eventvwr.msc)", kind: ToolTarget::Console("eventvwr.msc") },
    LaunchTool { label: "Device Manager", note: "Windows Device Manager (devmgmt.msc)", kind: ToolTarget::Console("devmgmt.msc") },
    LaunchTool { label: "Disk Management", note: "Partitions, volumes, and drive letters (diskmgmt.msc)", kind: ToolTarget::Console("diskmgmt.msc") },
    LaunchTool { label: "Task Scheduler", note: "Scheduled tasks and triggers (taskschd.msc)", kind: ToolTarget::Console("taskschd.msc") },
    LaunchTool { label: "Performance Monitor", note: "Real-time counters and data collectors (perfmon.msc)", kind: ToolTarget::Console("perfmon.msc") },
    LaunchTool { label: "Resource Monitor", note: "Live CPU, disk, network, and memory breakdown (resmon.exe)", kind: ToolTarget::Sys32("resmon.exe") },
    LaunchTool { label: "System Information", note: "Full Windows hardware & software report (msinfo32.exe)", kind: ToolTarget::Sys32("msinfo32.exe") },
];

#[derive(Default)]
pub struct Page {
    snap: Option<AboutSnapshot>,
    rx: Option<Receiver<AboutSnapshot>>,
    said: String,
    loading: bool,
}

impl Tool for Page {
    fn open(&mut self, news: News) {
        self.loading = true;
        self.said.clear();
        if let Some(cached) = about_info::snapshot() {
            self.snap = Some(cached);
        }
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let _ = std::thread::Builder::new().name("admin-sysinfo".into()).spawn(move || {
            about_info::refresh_async(false);
            let s = loop {
                if let Some(sn) = about_info::snapshot() {
                    break sn;
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            };
            let _ = tx.send(s);
            news.tell();
        });
    }

    fn news(&mut self) {
        if let Some(rx) = &self.rx {
            if let Ok(s) = rx.try_recv() {
                self.snap = Some(s);
                self.loading = false;
                self.rx = None;
            }
        }
    }

    fn status(&self) -> String {
        if !self.said.is_empty() {
            return self.said.clone();
        }
        if self.loading && self.snap.is_none() {
            "Reading system information…".into()
        } else {
            "Hardware & Windows summary, plus standalone launchers for independent tools".into()
        }
    }

    fn paint(&mut self, ui: &mut Ui, r: Rect) {
        let split = (r.left + (r.right - r.left) * 0.50).max(r.left + 260.0);
        let left_r = Rect { left: r.left, top: r.top, right: split - 10.0, bottom: r.bottom };
        let right_r = Rect { left: split + 6.0, top: r.top, right: r.right, bottom: r.bottom };

        // Left: System Summary (live Windows/hardware facts)
        let mut p = ui.page(left_r);
        ui.title(&mut p, "System summary");
        if let Some(s) = self.snap.clone() {
            ui.fact(&mut p, "Device name", &s.device_name, true);
            ui.fact(&mut p, "Windows edition", &s.win_edition, true);
            ui.fact(&mut p, "Version", &format!("{} (Build {})", s.win_version, s.win_os_build), true);
            ui.fact(&mut p, "Processor", &s.card_cpu, true);
            ui.fact(&mut p, "Installed RAM", &s.card_ram, true);
            ui.fact(&mut p, "Graphics card", &s.card_gpu, true);
            ui.fact(&mut p, "Storage", &s.card_storage, true);
            ui.fact(&mut p, "System type", &s.system_type, false);
            ui.fact(&mut p, "Manufacturer", &s.manufacturer, true);
            ui.fact(&mut p, "System model", &s.system_model, true);
            ui.fact(&mut p, "Motherboard", &s.motherboard, true);
            ui.fact(&mut p, "BIOS / UEFI", &s.bios_uefi, true);
            ui.fact(&mut p, "TPM", &s.tpm_status, false);
            ui.fact(&mut p, "Secure Boot", &s.secure_boot, false);
        } else {
            ui.long(&mut p, "Reading hardware and Windows specifications…", false);
        }
        ui.page_end(p);

        // Right: Independent tool launchers (Audit §10.1)
        let mut pr = ui.page(right_r);
        ui.title(&mut pr, "Standalone tools");
        let btns: Vec<(&str, u32, bool)> = TOOLS
            .iter()
            .enumerate()
            .map(|(i, t)| (t.label, TOOL_BASE + i as u32, false))
            .collect();
        pr.y = ui.buttons(pr.r.left, pr.r.right, pr.y, &btns);
        pr.y += 8.0;
        for t in TOOLS {
            ui.fact(&mut pr, t.label, t.note, false);
        }
        ui.page_end(pr);
    }

    fn click(&mut self, id: u32) -> Ask {
        if id >= TOOL_BASE {
            let idx = (id - TOOL_BASE) as usize;
            if let Some(t) = TOOLS.get(idx) {
                let res = match t.kind {
                    ToolTarget::ControlStandalone => {
                        let exe = crate::aether_settings::model::install_dir().join("aetheradmin.exe");
                        std::process::Command::new(exe)
                            .args(["--page=control", "--standalone"])
                            .spawn()
                            .map(|_| ())
                            .map_err(|_| "Windows could not open this tool.")
                    }
                    ToolTarget::Aether(exe_name, args) => {
                        let exe = crate::aether_settings::model::install_dir().join(exe_name);
                        std::process::Command::new(exe)
                            .args(args)
                            .spawn()
                            .map(|_| ())
                            .map_err(|_| "Windows could not open this tool.")
                    }
                    ToolTarget::Console(msc) => control::open_console(msc),
                    ToolTarget::Sys32(exe) => control::open_sys32(exe),
                    ToolTarget::Registry => control::open_registry(),
                    ToolTarget::Environment => control::open_environment(),
                    ToolTarget::WakeDiag => {
                        let aether = crate::aether_settings::model::install_dir().join("aether.exe");
                        std::thread::spawn(move || {
                            use std::os::windows::process::CommandExt;
                            let out = std::process::Command::new(&aether)
                                .arg("wake")
                                .creation_flags(0x0800_0000)
                                .output()
                                .map(|o| {
                                    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
                                    if s.is_empty() {
                                        String::from_utf8_lossy(&o.stderr).trim().to_string()
                                    } else {
                                        s
                                    }
                                })
                                .unwrap_or_else(|e| format!("Could not run wake diagnostics: {e}"));
                            let title = crate::wide::to_wide_z("Sleep & Wake Diagnostics");
                            let body = crate::wide::to_wide_z(&out);
                            // SAFETY: NUL-terminated UTF-16 strings on worker thread.
                            unsafe {
                                let _ = windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                                    None,
                                    crate::wide::pcw(&body),
                                    crate::wide::pcw(&title),
                                    windows::Win32::UI::WindowsAndMessaging::MB_OK
                                        | windows::Win32::UI::WindowsAndMessaging::MB_ICONINFORMATION,
                                );
                            }
                        });
                        Ok(())
                    }
                };
                self.said = match res {
                    Ok(()) => format!("Opened {}", crate::lang::tr(t.label)),
                    Err(e) => e.into(),
                };
            }
        }
        Ask::Nothing
    }

    fn answer(&mut self, _id: u32, _text: &str) -> Ask {
        Ask::Nothing
    }
}
