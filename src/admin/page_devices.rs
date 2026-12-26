//! Devices & installed drivers page for AetherRS System Tools (`aetheradmin.exe --page=devices`).
//!
//! Reads real Windows device states (`CM_Get_DevNode_Status`), pins problem / missing-driver devices to the top,
//! filters by category and manufacturer, and guides users safely through official driver steps without ever
//! downloading third-party drivers or installing silently.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

use super::data::{self, DeviceRow, DeviceState};
use super::ui::{Ask, News, Tool, Ui};
use super::{rgba, Rect};

const ROWS: u32 = 1000;
const FLT_ALL: u32 = 1;
const FLT_PROBLEMS: u32 = 2;
const FLT_PRINTERS: u32 = 3;
const FLT_CAMERAS: u32 = 4;
const FLT_DISPLAY: u32 = 5;
const FLT_NETWORK: u32 = 6;
const FLT_AUDIO: u32 = 7;
const FLT_DISCONNECTED: u32 = 8;

const ACT_WINUPDATE: u32 = 20;
const ACT_WEBSITE: u32 = 21;
const ACT_INSTALL_INF: u32 = 22;
const ACT_CONFIRM_INF: u32 = 23;
const ACT_PROPERTIES: u32 = 24;
const ACT_BACKUP: u32 = 25;
const ACT_COPY_ID: u32 = 26;
const ACT_TOGGLE_DEV: u32 = 27;
const ACT_CONFIRM_TOGGLE: u32 = 28;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Filter {
    #[default]
    All,
    Problems,
    Printers,
    CamerasUsb,
    Display,
    Network,
    Audio,
}

#[derive(Default)]
pub struct Page {
    devices: Vec<DeviceRow>,
    loading: bool,
    show_disconnected: bool,
    filter: Filter,
    chosen: Option<usize>,
    find: String,
    said: String,
    rx: Option<Receiver<Vec<DeviceRow>>>,
    pending_inf: Option<PathBuf>,
    news_h: Option<News>,
}

impl Page {
    fn reload(&mut self) {
        self.loading = true;
        let include_disc = self.show_disconnected;
        let news = self.news_h;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let _ = std::thread::Builder::new().name("admin-devices".into()).spawn(move || {
            let list = data::list_devices_filtered(include_disc);
            let _ = tx.send(list);
            if let Some(n) = news {
                n.tell();
            }
        });
    }

    fn matches_filter(&self, d: &DeviceRow) -> bool {
        let cls = d.class.to_ascii_lowercase();
        let name = d.name.to_ascii_lowercase();
        let ok_cat = match self.filter {
            Filter::All => true,
            Filter::Problems => matches!(d.state, DeviceState::NoDriver | DeviceState::Problem),
            Filter::Printers => {
                cls.contains("print") || name.contains("printer") || name.contains("ch340") || name.contains("cp210") || name.contains("ftdi")
            }
            Filter::CamerasUsb => {
                cls.contains("camera") || cls.contains("image") || cls.contains("wpd") || cls.contains("usb") || cls.contains("ports")
            }
            Filter::Display => cls.contains("display") || cls.contains("monitor"),
            Filter::Network => cls.contains("net") || cls.contains("bluetooth"),
            Filter::Audio => cls.contains("media") || cls.contains("audio"),
        };
        if !ok_cat {
            return false;
        }
        if self.find.is_empty() {
            return true;
        }
        let q = self.find.to_ascii_lowercase();
        d.name.to_ascii_lowercase().contains(&q)
            || d.mfg.to_ascii_lowercase().contains(&q)
            || d.provider.to_ascii_lowercase().contains(&q)
            || d.class.to_ascii_lowercase().contains(&q)
            || d.inf_name.to_ascii_lowercase().contains(&q)
    }

    fn shown(&self) -> Vec<usize> {
        (0..self.devices.len()).filter(|&i| self.matches_filter(&self.devices[i])).collect()
    }

    fn selected(&self) -> Option<&DeviceRow> {
        self.chosen.and_then(|i| self.devices.get(i))
    }
}

impl Tool for Page {
    fn open(&mut self, news: News) {
        self.news_h = Some(news);
        self.reload();
    }

    fn news(&mut self) {
        if let Some(rx) = &self.rx {
            if let Ok(list) = rx.try_recv() {
                self.devices = list;
                self.loading = false;
                self.rx = None;
                let shown = self.shown();
                if self.chosen.is_none_or(|c| !shown.contains(&c)) {
                    self.chosen = shown.first().copied();
                }
            }
        }
    }

    fn typed(&mut self, text: &str) -> bool {
        self.find = text.to_string();
        let shown = self.shown();
        if self.chosen.is_none_or(|c| !shown.contains(&c)) {
            self.chosen = shown.first().copied();
        }
        true
    }

    fn list(&self) -> String {
        format!("{}-{}-{}", self.filter as u8, self.show_disconnected, self.find)
    }

    fn step(&mut self, by: i32) {
        let shown = self.shown();
        if shown.is_empty() {
            return;
        }
        let pos = self.chosen.and_then(|c| shown.iter().position(|&x| x == c)).unwrap_or(0) as i32;
        let next = (pos + by).clamp(0, shown.len() as i32 - 1) as usize;
        self.chosen = Some(shown[next]);
    }

    fn status(&self) -> String {
        if !self.said.is_empty() {
            return self.said.clone();
        }
        if self.loading {
            return "Reading devices and drivers…".into();
        }
        let probs = self.devices.iter().filter(|d| matches!(d.state, DeviceState::NoDriver | DeviceState::Problem)).count();
        if probs > 0 {
            format!("{} devices · {} need attention", self.devices.len(), probs)
        } else {
            format!("{} devices · Windows reports no driver problems", self.devices.len())
        }
    }

    fn menu(&self) -> Vec<(&'static str, u32, bool)> {
        let Some(d) = self.selected() else { return Vec::new() };
        vec![
            ("Check Windows Update", ACT_WINUPDATE, true),
            ("Official website", ACT_WEBSITE, d.official_url.is_some()),
            ("Install from .inf", ACT_INSTALL_INF, true),
            ("Roll back / properties", ACT_PROPERTIES, !d.instance_id.is_empty()),
            ("Back up driver", ACT_BACKUP, !d.inf_name.is_empty()),
            ("Copy hardware ID", ACT_COPY_ID, !d.hardware_id.is_empty()),
        ]
    }

    fn paint(&mut self, ui: &mut Ui, r: Rect) {
        let bar_y = r.top;
        let top_end = ui.buttons(
            r.left,
            r.right,
            bar_y,
            &[
                ("All", FLT_ALL, self.filter == Filter::All),
                ("Problems", FLT_PROBLEMS, self.filter == Filter::Problems),
                ("Printers", FLT_PRINTERS, self.filter == Filter::Printers),
                ("Cameras & USB", FLT_CAMERAS, self.filter == Filter::CamerasUsb),
                ("Display", FLT_DISPLAY, self.filter == Filter::Display),
                ("Network", FLT_NETWORK, self.filter == Filter::Network),
                ("Audio", FLT_AUDIO, self.filter == Filter::Audio),
                ("", 0, false),
                ("Show disconnected", FLT_DISCONNECTED, self.show_disconnected),
            ],
        );
        let find_y = top_end + 2.0;
        ui.find(r.left, r.right, find_y, "Type to search by device, maker (Epson, Canon, Nikon, Intel…), or .inf");

        let body_top = find_y + 36.0;
        let split = (r.left + (r.right - r.left) * 0.48).max(r.left + 260.0);
        let list_r = Rect { left: r.left, top: body_top, right: split - 10.0, bottom: r.bottom };
        let detail_r = Rect { left: split + 6.0, top: body_top, right: r.right, bottom: r.bottom };

        let shown = self.shown();
        if self.loading && self.devices.is_empty() {
            ui.note(list_r, "Reading devices and drivers…");
        } else if shown.is_empty() {
            ui.note(list_r, "No devices match this filter");
        } else {
            ui.c.set_clip(Some(list_r));
            let chosen_pos = self.chosen.and_then(|c| shown.iter().position(|&x| x == c));
            for (pos, q) in ui.rows(list_r, shown.len(), chosen_pos, ROWS) {
                let d = &self.devices[shown[pos]];
                let dot = match d.state {
                    DeviceState::NoDriver => rgba(235, 95, 75, 1.0),
                    DeviceState::Problem => rgba(240, 165, 45, 1.0),
                    DeviceState::Working => rgba(64, 196, 118, 1.0),
                    DeviceState::Disconnected => rgba(130, 134, 144, 0.7),
                };
                let sub = if !d.mfg.is_empty() { format!("{} · {}", d.class, d.mfg) } else { d.class.clone() };
                ui.two(q, dot, &d.name, &sub, d.state.label(), true);
            }
            ui.c.set_clip(None);
        }

        let mut p = ui.page(detail_r);
        if let Some(d) = self.selected().cloned() {
            ui.title(&mut p, &d.name);
            let st_text = if d.problem_code != 0 && d.state != DeviceState::Disconnected {
                format!("{} (code {})", d.state.label(), d.problem_code)
            } else {
                d.state.label().to_string()
            };
            ui.fact(&mut p, "Status", &st_text, false);
            ui.fact(&mut p, "Details", d.problem_reason, false);
            if !d.problem_fix.is_empty() {
                ui.fact(&mut p, "Suggested step", d.problem_fix, false);
            }
            ui.fact(&mut p, "Category", &d.class, true);
            ui.fact(&mut p, "Manufacturer", &d.mfg, true);
            ui.fact(&mut p, "Driver provider", &d.provider, true);
            ui.fact(&mut p, "Driver version", &d.driver_version, true);
            ui.fact(&mut p, "Driver date", &d.driver_date, true);
            ui.fact(&mut p, "Signature", &d.signature, false);
            ui.fact(&mut p, "Driver package", &d.inf_name, true);
            ui.fact(&mut p, "Hardware ID", &d.hardware_id, true);

            p.y += 4.0;
            let mut btns: Vec<(&str, u32, bool)> = vec![("Check Windows Update", ACT_WINUPDATE, false)];
            if d.official_url.is_some() {
                btns.push(("Official website", ACT_WEBSITE, false));
            }
            btns.push(("Install from .inf", ACT_INSTALL_INF, false));
            if !d.instance_id.is_empty() {
                let is_disabled = d.problem_code == 22;
                btns.push((if is_disabled { "Enable device" } else { "Disable device" }, ACT_TOGGLE_DEV, false));
                btns.push(("Roll back / properties", ACT_PROPERTIES, false));
            }
            if !d.inf_name.is_empty() {
                btns.push(("Back up driver", ACT_BACKUP, false));
            }
            if !d.hardware_id.is_empty() {
                btns.push(("Copy hardware ID", ACT_COPY_ID, false));
            }
            p.y = ui.buttons(p.r.left, p.r.right, p.y, &btns);
            p.y += 4.0;
            ui.long(
                &mut p,
                "Driver order: 1) Built-in Windows driver (IPP/MTP), 2) Windows Update, 3) Official maker website, 4) Your own .inf file. Drivers are never installed silently.",
                false,
            );
        } else {
            ui.note(detail_r, "Choose a device to inspect its driver and status.");
        }
        ui.page_end(p);
    }

    fn click(&mut self, id: u32) -> Ask {
        self.said.clear();
        match id {
            FLT_ALL => self.filter = Filter::All,
            FLT_PROBLEMS => self.filter = Filter::Problems,
            FLT_PRINTERS => self.filter = Filter::Printers,
            FLT_CAMERAS => self.filter = Filter::CamerasUsb,
            FLT_DISPLAY => self.filter = Filter::Display,
            FLT_NETWORK => self.filter = Filter::Network,
            FLT_AUDIO => self.filter = Filter::Audio,
            FLT_DISCONNECTED => {
                self.show_disconnected = !self.show_disconnected;
                self.reload();
            }
            ACT_WINUPDATE => {
                let target = "ms-settings:windowsupdate-optionalupdates";
                if !crate::shell_ipc::ask_shell_open(target) {
                    let _ = std::process::Command::new("explorer.exe").arg(target).spawn();
                }
                self.said = "Opened Windows Update optional drivers".into();
            }
            ACT_WEBSITE => {
                if let Some(url) = self.selected().and_then(|d| d.official_url) {
                    if !crate::shell_ipc::ask_shell_open(url) {
                        let w = crate::wide::to_wide_z(url);
                        let _ = unsafe {
                            windows::Win32::UI::Shell::ShellExecuteW(
                                None,
                                windows::core::PCWSTR::null(),
                                crate::wide::pcw(&w),
                                windows::core::PCWSTR::null(),
                                windows::core::PCWSTR::null(),
                                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                            )
                        };
                    }
                    self.said = format!("Opened official support site ({url})");
                }
            }
            ACT_INSTALL_INF => return Ask::OpenInf(ACT_INSTALL_INF),
            ACT_PROPERTIES => {
                if let Some(d) = self.selected() {
                    if let Err(e) = data::open_device_properties(&d.instance_id) {
                        self.said = e;
                    }
                }
            }
            ACT_BACKUP => return Ask::PickFolder(ACT_BACKUP),
            ACT_COPY_ID => {
                if let Some(hw) = self.selected().map(|d| d.hardware_id.clone()) {
                    self.said = "Hardware ID copied".into();
                    return Ask::Copy(hw);
                }
            }
            ACT_TOGGLE_DEV => {
                if let Some(d) = self.selected() {
                    let enable = d.problem_code == 22;
                    let title = if enable { "Enable device" } else { "Disable device" };
                    let msg = if enable {
                        format!("Enable \"{}\" using administrator permission?", d.name)
                    } else {
                        format!(
                            "Disable \"{}\" ({})?\n\nDisabling essential hardware such as display, storage, keyboard, or mouse can interrupt your PC. Windows will ask for administrator permission.",
                            d.name, d.class
                        )
                    };
                    return Ask::Sure(title.into(), msg, ACT_CONFIRM_TOGGLE);
                }
            }
            r if r >= ROWS => {
                let shown = self.shown();
                if let Some(&idx) = shown.get((r - ROWS) as usize) {
                    self.chosen = Some(idx);
                }
            }
            _ => {}
        }
        Ask::Nothing
    }

    fn answer(&mut self, id: u32, text: &str) -> Ask {
        match id {
            ACT_INSTALL_INF => {
                let path = PathBuf::from(text);
                match data::inspect_inf_file(&path) {
                    Ok(info) => {
                        self.pending_inf = Some(path);
                        let sig = if info.has_catalog {
                            format!("Signed catalog ({})", info.catalog)
                        } else {
                            "No .cat signature catalog next to this .inf (Windows will check signature)".into()
                        };
                        let dev = self.selected().map(|d| d.name.as_str()).unwrap_or("Selected device");
                        let msg = format!(
                            "Device: {dev}\nDriver file: {}\nProvider: {}\nVersion: {}\nSignature: {}\n\nWindows will ask for administrator permission to install this driver.",
                            info.path.file_name().and_then(|n| n.to_str()).unwrap_or("driver.inf"),
                            if info.provider.is_empty() { "Unknown" } else { &info.provider },
                            if info.version.is_empty() { "Unknown" } else { &info.version },
                            sig,
                        );
                        return Ask::Sure("Install driver".into(), msg, ACT_CONFIRM_INF);
                    }
                    Err(e) => self.said = e,
                }
            }
            ACT_CONFIRM_INF => {
                if let Some(p) = self.pending_inf.take() {
                    match data::install_inf_driver_uac(&p) {
                        Ok(()) => {
                            self.said = "Driver installer started — refresh once Windows finishes".into();
                            self.reload();
                        }
                        Err(e) => self.said = e,
                    }
                }
            }
            ACT_BACKUP => {
                if let Some(d) = self.selected() {
                    let dest = PathBuf::from(text);
                    match data::export_driver_package(&d.inf_name, &dest) {
                        Ok(m) => self.said = m,
                        Err(e) => self.said = e,
                    }
                }
            }
            ACT_CONFIRM_TOGGLE => {
                if let Some(d) = self.selected().cloned() {
                    let enable = d.problem_code == 22;
                    match data::set_device_enabled_uac(&d.instance_id, enable) {
                        Ok(()) => {
                            self.said = if enable {
                                "Device enabled — refreshing list".into()
                            } else {
                                "Device disabled — refreshing list".into()
                            };
                            self.reload();
                        }
                        Err(e) => self.said = e,
                    }
                }
            }
            _ => {}
        }
        Ask::Nothing
    }
}
