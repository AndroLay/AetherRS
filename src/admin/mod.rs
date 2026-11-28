//! AetherRS System Tools (`aetheradmin.exe`).
//! Unified Win11 Mica replacement for Windows MMC admin tools:
//! Services, Event Viewer, Registry Editor, Device Manager, and Disk Management.

pub mod data;

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_F5};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::cleanup::scan::fmt_bytes;
use crate::wide::{pcw, to_wide_z};
use data::{DeviceRow, EventRow, RegRoot, RegValRow, ServiceRow, VolumeRow};

const CLASS: &str = "AetherRSAdmin";

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let packed = crate::reg::get_dword(r"Software\Microsoft\Windows\DWM", "AccentColor")
        .or_else(|| crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent", "AccentColorMenu"))
        .unwrap_or(0xFFD4_7800);
    rgba((packed & 0xFF) as u8, ((packed >> 8) & 0xFF) as u8, ((packed >> 16) & 0xFF) as u8, 1.0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Services,
    Events,
    Registry,
    Devices,
    Disks,
}

impl Page {
    fn all() -> [Page; 5] {
        [Page::Services, Page::Events, Page::Registry, Page::Devices, Page::Disks]
    }
    fn label(self) -> &'static str {
        match self {
            Page::Services => "Services",
            Page::Events => "Event Viewer",
            Page::Registry => "Registry Editor",
            Page::Devices => "Device Manager",
            Page::Disks => "Disk Management",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Page::Services => "\u{E912}",
            Page::Events => "\u{E7BA}",
            Page::Registry => "\u{E74C}",
            Page::Devices => "\u{E964}",
            Page::Disks => "\u{EDA2}",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Nav(Page),
    Refresh,
    SvcSelect(usize),
    SvcStart,
    SvcStop,
    SvcMode(data::StartType),
    EvChannel(u8), // 0=Application, 1=System
    EvFilter(u8),  // 0=All, 1=Errors, 2=Warnings
    RegRootBtn(RegRoot),
    RegUp,
    RegSub(usize),
    RegValSelect(usize),
    RegEditVal,
}

struct AppState {
    hwnd: HWND,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    page: Page,
    services: Vec<ServiceRow>,
    sel_svc: Option<usize>,
    ev_channel: u8,
    ev_filter: u8,
    events: Vec<EventRow>,
    reg_root: RegRoot,
    reg_path: String,
    reg_subs: Vec<String>,
    reg_vals: Vec<RegValRow>,
    sel_reg_val: Option<usize>,
    devices: Vec<DeviceRow>,
    volumes: Vec<VolumeRow>,
    status: String,
    scroll: f32,
    hover: Option<usize>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
    msg_settings: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

impl AppState {
    fn load_page(&mut self, p: Page) {
        self.page = p;
        self.scroll = 0.0;
        self.status.clear();
        match p {
            Page::Services => {
                self.services = data::list_services();
                let running = self.services.iter().filter(|s| s.running).count();
                self.status = format!("{} services ({running} running)", self.services.len());
            }
            Page::Events => {
                let ch = if self.ev_channel == 0 { "Application" } else { "System" };
                self.events = data::list_events(ch, 150);
                self.status = format!("Showing latest {} entries from {ch} log", self.events.len());
            }
            Page::Registry => {
                let (subs, vals) = data::list_registry(self.reg_root, &self.reg_path);
                self.reg_subs = subs;
                self.reg_vals = vals;
                self.status = format!("{} subkeys, {} values", self.reg_subs.len(), self.reg_vals.len());
            }
            Page::Devices => {
                self.devices = data::list_devices();
                self.status = format!("{} present hardware devices", self.devices.len());
            }
            Page::Disks => {
                self.volumes = data::list_volumes();
                self.status = format!("{} mounted volumes", self.volumes.len());
            }
        }
    }

    fn max_scroll(&self) -> f32 {
        let vh = (self.h - 150.0).max(100.0);
        let ch = match self.page {
            Page::Services => self.services.len() as f32 * 30.0,
            Page::Events => self.events.len() as f32 * 44.0,
            Page::Registry => (self.reg_subs.len() + self.reg_vals.len() + 2) as f32 * 28.0,
            Page::Devices => self.devices.len() as f32 * 30.0,
            Page::Disks => self.volumes.len() as f32 * 78.0,
        };
        (ch - vh).max(0.0)
    }

    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        let Some(c) = Canvas::new(pw, ph, self.scale) else { return };
        c.set_mica(true);
        c.clear_transparent();
        let mut hits: Vec<(Rect, Hit)> = Vec::new();

        let dark = self.dark;
        let text = if dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
        let sub = if dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let card = if dark { rgba(40, 40, 46, 0.76) } else { rgba(255, 255, 255, 0.86) };
        let border = if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.08) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.90) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.15) } else { rgba(238, 238, 244, 0.98) };
        let sel_bg = if dark { rgba(255, 255, 255, 0.11) } else { rgba(0, 0, 0, 0.07) };

        let f_h1 = Font::new("Segoe UI Variable Display", 20.0, 600, false, self.scale);
        let f_sec = Font::new("Segoe UI Variable Text", 12.5, 600, false, self.scale);
        let f_body = Font::new("Segoe UI Variable Text", 12.0, 400, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.0, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.0, 600, true, self.scale);
        let f_ico = Font::new("Segoe Fluent Icons", 14.0, 400, true, self.scale);

        let nav_w = 190.0f32;
        for (i, p) in Page::all().into_iter().enumerate() {
            let r = Rect { left: 10.0, top: 16.0 + i as f32 * 40.0, right: nav_w - 10.0, bottom: 50.0 + i as f32 * 40.0 };
            let idx = hits.len();
            let active = self.page == p;
            if active || self.hover == Some(idx) {
                c.fill(r, 6.0, if active { btn_hov } else { btn_bg });
            }
            if active {
                c.fill(Rect { left: r.left + 2.0, top: r.top + 8.0, right: r.left + 5.0, bottom: r.bottom - 8.0 }, 1.5, self.accent);
            }
            c.text(p.icon(), &f_ico, Rect { left: r.left + 10.0, top: r.top + 8.0, right: r.left + 32.0, bottom: r.bottom - 6.0 }, if active { self.accent } else { sub });
            c.text(p.label(), &f_sec, Rect { left: r.left + 38.0, top: r.top + 9.0, right: r.right - 8.0, bottom: r.bottom - 6.0 }, if active { text } else { sub });
            hits.push((r, Hit::Nav(p)));
        }

        let hover = self.hover;
        let accent = self.accent;
        let draw_btn = |hits: &mut Vec<(Rect, Hit)>, r: Rect, lbl: &str, active: bool, hit: Hit| {
            let idx = hits.len();
            let bg = if active { accent } else if hover == Some(idx) { btn_hov } else { btn_bg };
            c.fill(r, 5.0, bg);
            if !active {
                c.stroke(r, 5.0, border, 1.0);
            }
            c.text(lbl, &f_btn, r, if active { rgba(255, 255, 255, 1.0) } else { text });
            hits.push((r, hit));
        };

        let cx = nav_w + 14.0;
        let cw = (self.w - cx - 18.0).max(240.0);
        c.text(self.page.label(), &f_h1, Rect { left: cx, top: 14.0, right: cx + 320.0, bottom: 44.0 }, text);
        draw_btn(&mut hits, Rect { left: cx + cw - 82.0, top: 16.0, right: cx + cw, bottom: 42.0 }, "Refresh", false, Hit::Refresh);

        // Page-specific toolbar row (y: 50..80)
        match self.page {
            Page::Services => {
                draw_btn(&mut hits, Rect { left: cx, top: 50.0, right: cx + 68.0, bottom: 78.0 }, "Start", false, Hit::SvcStart);
                draw_btn(&mut hits, Rect { left: cx + 74.0, top: 50.0, right: cx + 140.0, bottom: 78.0 }, "Stop", false, Hit::SvcStop);
                draw_btn(&mut hits, Rect { left: cx + 150.0, top: 50.0, right: cx + 206.0, bottom: 78.0 }, "Auto", false, Hit::SvcMode(data::StartType::Auto));
                draw_btn(&mut hits, Rect { left: cx + 212.0, top: 50.0, right: cx + 278.0, bottom: 78.0 }, "Manual", false, Hit::SvcMode(data::StartType::Manual));
                draw_btn(&mut hits, Rect { left: cx + 284.0, top: 50.0, right: cx + 356.0, bottom: 78.0 }, "Disabled", false, Hit::SvcMode(data::StartType::Disabled));
                c.text(&self.status, &f_sub, Rect { left: cx + 368.0, top: 56.0, right: cx + cw, bottom: 76.0 }, sub);
            }
            Page::Events => {
                draw_btn(&mut hits, Rect { left: cx, top: 50.0, right: cx + 98.0, bottom: 78.0 }, "Application", self.ev_channel == 0, Hit::EvChannel(0));
                draw_btn(&mut hits, Rect { left: cx + 104.0, top: 50.0, right: cx + 180.0, bottom: 78.0 }, "System", self.ev_channel == 1, Hit::EvChannel(1));
                draw_btn(&mut hits, Rect { left: cx + 192.0, top: 50.0, right: cx + 236.0, bottom: 78.0 }, "All", self.ev_filter == 0, Hit::EvFilter(0));
                draw_btn(&mut hits, Rect { left: cx + 242.0, top: 50.0, right: cx + 306.0, bottom: 78.0 }, "Errors", self.ev_filter == 1, Hit::EvFilter(1));
                draw_btn(&mut hits, Rect { left: cx + 312.0, top: 50.0, right: cx + 390.0, bottom: 78.0 }, "Warnings", self.ev_filter == 2, Hit::EvFilter(2));
                c.text(&self.status, &f_sub, Rect { left: cx + 402.0, top: 56.0, right: cx + cw, bottom: 76.0 }, sub);
            }
            Page::Registry => {
                let mut rx = cx;
                for root in [RegRoot::Hkcu, RegRoot::Hklm, RegRoot::Hkcr, RegRoot::Hku] {
                    draw_btn(&mut hits, Rect { left: rx, top: 50.0, right: rx + 54.0, bottom: 78.0 }, root.label(), self.reg_root == root, Hit::RegRootBtn(root));
                    rx += 60.0;
                }
                draw_btn(&mut hits, Rect { left: rx + 4.0, top: 50.0, right: rx + 48.0, bottom: 78.0 }, "Up", false, Hit::RegUp);
                draw_btn(&mut hits, Rect { left: rx + 54.0, top: 50.0, right: rx + 132.0, bottom: 78.0 }, "Edit Value", false, Hit::RegEditVal);
                let full_p = if self.reg_path.is_empty() {
                    self.reg_root.label().to_string()
                } else {
                    format!("{}\\{}", self.reg_root.label(), self.reg_path)
                };
                c.text(&full_p, &f_sub, Rect { left: rx + 142.0, top: 56.0, right: cx + cw, bottom: 76.0 }, text);
            }
            _ => {
                c.text(&self.status, &f_sub, Rect { left: cx, top: 56.0, right: cx + cw, bottom: 76.0 }, sub);
            }
        }

        // Scrollable list card
        let list_r = Rect { left: cx, top: 88.0, right: cx + cw, bottom: self.h - 16.0 };
        c.fill(list_r, 8.0, card);
        c.stroke(list_r, 8.0, border, 1.0);
        c.set_clip(Some(list_r));

        let mut y = list_r.top + 8.0 - self.scroll;
        match self.page {
            Page::Services => {
                for (i, s) in self.services.iter().enumerate() {
                    let rr = Rect { left: list_r.left + 6.0, top: y, right: list_r.right - 6.0, bottom: y + 28.0 };
                    if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                        let idx = hits.len();
                        if self.sel_svc == Some(i) {
                            c.fill(rr, 4.0, sel_bg);
                        } else if hover == Some(idx) {
                            c.fill(rr, 4.0, btn_bg);
                        }
                        c.text(&s.display, &f_body, Rect { left: rr.left + 10.0, top: rr.top + 5.0, right: rr.right - 260.0, bottom: rr.bottom - 3.0 }, text);
                        c.text(&s.name, &f_sub, Rect { left: rr.right - 250.0, top: rr.top + 6.0, right: rr.right - 110.0, bottom: rr.bottom - 3.0 }, sub);
                        let st_col = if s.running { rgba(68, 200, 120, 1.0) } else { sub };
                        c.text(s.state, &f_sub, Rect { left: rr.right - 100.0, top: rr.top + 6.0, right: rr.right - 46.0, bottom: rr.bottom - 3.0 }, st_col);
                        if s.pid > 0 {
                            c.text(&s.pid.to_string(), &f_sub, Rect { left: rr.right - 44.0, top: rr.top + 6.0, right: rr.right - 6.0, bottom: rr.bottom - 3.0 }, sub);
                        }
                        hits.push((rr, Hit::SvcSelect(i)));
                    }
                    y += 30.0;
                }
            }
            Page::Events => {
                for ev in &self.events {
                    if self.ev_filter == 1 && ev.level != "Error" && ev.level != "Audit Fail" {
                        continue;
                    }
                    if self.ev_filter == 2 && ev.level != "Warning" {
                        continue;
                    }
                    let rr = Rect { left: list_r.left + 6.0, top: y, right: list_r.right - 6.0, bottom: y + 40.0 };
                    if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                        let col = match ev.level {
                            "Error" | "Audit Fail" => rgba(232, 76, 76, 1.0),
                            "Warning" => rgba(240, 188, 52, 1.0),
                            _ => rgba(76, 168, 240, 1.0),
                        };
                        c.fill(Rect { left: rr.left + 6.0, top: rr.top + 6.0, right: rr.left + 10.0, bottom: rr.bottom - 6.0 }, 2.0, col);
                        c.text(&format!("{}  (ID {})  —  {}", ev.level, ev.event_id, ev.source), &f_sec, Rect { left: rr.left + 18.0, top: rr.top + 4.0, right: rr.right - 110.0, bottom: rr.top + 20.0 }, text);
                        c.text(&ev.time_str, &f_sub, Rect { left: rr.right - 104.0, top: rr.top + 5.0, right: rr.right - 8.0, bottom: rr.top + 20.0 }, sub);
                        c.text(&ev.summary, &f_sub, Rect { left: rr.left + 18.0, top: rr.top + 21.0, right: rr.right - 8.0, bottom: rr.bottom - 2.0 }, sub);
                    }
                    y += 44.0;
                }
            }
            Page::Registry => {
                for (i, subk) in self.reg_subs.iter().enumerate() {
                    let rr = Rect { left: list_r.left + 6.0, top: y, right: list_r.right - 6.0, bottom: y + 26.0 };
                    if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                        let idx = hits.len();
                        if hover == Some(idx) {
                            c.fill(rr, 4.0, btn_bg);
                        }
                        c.text(&format!("\u{1F4C1} {subk}"), &f_body, Rect { left: rr.left + 10.0, top: rr.top + 4.0, right: rr.right - 10.0, bottom: rr.bottom - 2.0 }, text);
                        hits.push((rr, Hit::RegSub(i)));
                    }
                    y += 28.0;
                }
                for (vi, v) in self.reg_vals.iter().enumerate() {
                    let rr = Rect { left: list_r.left + 6.0, top: y, right: list_r.right - 6.0, bottom: y + 26.0 };
                    if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                        let idx = hits.len();
                        if self.sel_reg_val == Some(vi) {
                            c.fill(rr, 4.0, sel_bg);
                        } else if hover == Some(idx) {
                            c.fill(rr, 4.0, btn_bg);
                        }
                        c.text(&v.name, &f_body, Rect { left: rr.left + 10.0, top: rr.top + 4.0, right: rr.left + 210.0, bottom: rr.bottom - 2.0 }, text);
                        c.text(v.kind, &f_sub, Rect { left: rr.left + 216.0, top: rr.top + 5.0, right: rr.left + 318.0, bottom: rr.bottom - 2.0 }, sub);
                        c.text(&v.data, &f_sub, Rect { left: rr.left + 324.0, top: rr.top + 5.0, right: rr.right - 8.0, bottom: rr.bottom - 2.0 }, sub);
                        hits.push((rr, Hit::RegValSelect(vi)));
                    }
                    y += 28.0;
                }
            }
            Page::Devices => {
                for d in &self.devices {
                    let rr = Rect { left: list_r.left + 6.0, top: y, right: list_r.right - 6.0, bottom: y + 28.0 };
                    if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                        c.text(&d.class, &f_sub, Rect { left: rr.left + 10.0, top: rr.top + 6.0, right: rr.left + 170.0, bottom: rr.bottom - 2.0 }, accent);
                        c.text(&d.name, &f_body, Rect { left: rr.left + 178.0, top: rr.top + 5.0, right: rr.right - 170.0, bottom: rr.bottom - 2.0 }, text);
                        c.text(&d.mfg, &f_sub, Rect { left: rr.right - 164.0, top: rr.top + 6.0, right: rr.right - 8.0, bottom: rr.bottom - 2.0 }, sub);
                    }
                    y += 30.0;
                }
            }
            Page::Disks => {
                for v in &self.volumes {
                    let rr = Rect { left: list_r.left + 10.0, top: y, right: list_r.right - 10.0, bottom: y + 68.0 };
                    if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                        c.fill(rr, 6.0, btn_bg);
                        c.stroke(rr, 6.0, border, 1.0);
                        let used = v.total.saturating_sub(v.free);
                        c.text(&format!("{} ({})  —  {}  [{}]", v.label, v.root.trim_end_matches('\\'), v.kind, v.fs), &f_sec, Rect { left: rr.left + 12.0, top: rr.top + 8.0, right: rr.right - 220.0, bottom: rr.top + 28.0 }, text);
                        let sz = format!("{} free of {}", fmt_bytes(v.free), fmt_bytes(v.total));
                        let sw = c.text_w(&sz, &f_sub) + 6.0;
                        c.text(&sz, &f_sub, Rect { left: rr.right - 12.0 - sw, top: rr.top + 10.0, right: rr.right - 12.0, bottom: rr.top + 28.0 }, sub);
                        let bar = Rect { left: rr.left + 12.0, top: rr.top + 38.0, right: rr.right - 12.0, bottom: rr.top + 50.0 };
                        c.fill(bar, 5.0, if dark { rgba(255, 255, 255, 0.10) } else { rgba(0, 0, 0, 0.10) });
                        let frac = (used as f64 / v.total.max(1) as f64).clamp(0.0, 1.0) as f32;
                        let fw = (bar.right - bar.left) * frac;
                        if fw > 2.0 {
                            c.fill(Rect { left: bar.left, top: bar.top, right: bar.left + fw, bottom: bar.bottom }, 5.0, accent);
                        }
                    }
                    y += 78.0;
                }
            }
        }
        c.set_clip(None);

        self.hits = hits;
        c.blit(hdc);
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<usize> {
        for (i, &(r, _)) in self.hits.iter().enumerate().rev() {
            if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                return Some(i);
            }
        }
        None
    }
}

/// Lightweight centered input prompt for editing a registry value.
fn prompt_reg_value(owner: HWND, name: &str, kind: &str, initial: &str) -> Option<String> {
    let script = format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic;\
         $v=[Microsoft.VisualBasic.Interaction]::InputBox('Edit {kind} value for {name}:','Edit Registry Value','{}');\
         if($v -ne $null){{Write-Output $v}}",
        initial.replace('\'', "''")
    );
    let _ = owner;
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let txt = String::from_utf8_lossy(&out.stdout).trim_end_matches(['\r', '\n']).to_string();
    (!txt.is_empty() || initial.is_empty()).then_some(txt)
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let settings_m = STATE.with(|c| c.borrow().as_ref().map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        STATE.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                st.dark = want_dark();
                st.accent = accent_color();
                apply_frame(h, st.dark, true);
                let _ = InvalidateRect(Some(h), None, false);
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let rc = *(lp.0 as *const RECT);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.scale = (dpi.max(96) as f32) / 96.0;
                }
            });
            let _ = SetWindowPos(h, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if !st.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        st.tracking = true;
                    }
                    let hit = st.hit_at(px / st.scale, py / st.scale);
                    if hit != st.hover {
                        st.hover = hit;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.tracking = false;
                    st.hover = None;
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as i16) as f32 / 120.0;
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.scroll = (st.scroll - delta * 64.0).clamp(0.0, st.max_scroll());
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut edit_req: Option<(RegRoot, String, String, String, String)> = None;
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if let Some(idx) = st.hit_at(px / st.scale, py / st.scale) {
                        match st.hits[idx].1 {
                            Hit::Nav(p) => st.load_page(p),
                            Hit::Refresh => {
                                let p = st.page;
                                st.load_page(p);
                            }
                            Hit::SvcSelect(i) => st.sel_svc = Some(i),
                            Hit::SvcStart | Hit::SvcStop => {
                                let start = st.hits[idx].1 == Hit::SvcStart;
                                if let Some(i) = st.sel_svc {
                                    if let Some(s) = st.services.get(i) {
                                        let nm = s.name.clone();
                                        match data::control_service(&nm, start) {
                                            Ok(()) => st.load_page(Page::Services),
                                            Err(e) => st.status = e,
                                        }
                                    }
                                }
                            }
                            Hit::SvcMode(mode) => {
                                if let Some(i) = st.sel_svc {
                                    if let Some(s) = st.services.get(i) {
                                        let nm = s.name.clone();
                                        match data::set_service_start_type(&nm, mode) {
                                            Ok(()) => {
                                                st.status = format!("Updated startup type for {nm}");
                                            }
                                            Err(e) => st.status = e,
                                        }
                                    }
                                }
                            }
                            Hit::EvChannel(ch) => {
                                st.ev_channel = ch;
                                st.load_page(Page::Events);
                            }
                            Hit::EvFilter(f) => {
                                st.ev_filter = f;
                                st.scroll = 0.0;
                            }
                            Hit::RegRootBtn(r) => {
                                st.reg_root = r;
                                st.reg_path.clear();
                                st.sel_reg_val = None;
                                st.load_page(Page::Registry);
                            }
                            Hit::RegUp => {
                                if let Some(pos) = st.reg_path.rfind('\\') {
                                    st.reg_path.truncate(pos);
                                } else {
                                    st.reg_path.clear();
                                }
                                st.sel_reg_val = None;
                                st.load_page(Page::Registry);
                            }
                            Hit::RegSub(i) => {
                                if let Some(name) = st.reg_subs.get(i).cloned() {
                                    if st.reg_path.is_empty() {
                                        st.reg_path = name;
                                    } else {
                                        st.reg_path.push('\\');
                                        st.reg_path.push_str(&name);
                                    }
                                    st.sel_reg_val = None;
                                    st.load_page(Page::Registry);
                                }
                            }
                            Hit::RegValSelect(i) => st.sel_reg_val = Some(i),
                            Hit::RegEditVal => {
                                if let Some(vi) = st.sel_reg_val {
                                    if let Some(v) = st.reg_vals.get(vi) {
                                        let init = if v.kind == "REG_DWORD" {
                                            v.data.split_whitespace().next().unwrap_or(&v.data).to_string()
                                        } else {
                                            v.data.clone()
                                        };
                                        edit_req = Some((
                                            st.reg_root,
                                            st.reg_path.clone(),
                                            v.name.clone(),
                                            v.kind.to_string(),
                                            init,
                                        ));
                                    }
                                } else {
                                    st.status = "Select a registry value row first".into();
                                }
                            }
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            if let Some((root, path, name, kind, init)) = edit_req {
                if let Some(new_val) = prompt_reg_value(h, &name, &kind, &init) {
                    let res = data::set_registry_value(root, &path, &name, &kind, &new_val);
                    STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            match res {
                                Ok(()) => {
                                    st.load_page(Page::Registry);
                                    st.status = format!("Updated {name}");
                                }
                                Err(e) => st.status = e,
                            }
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    });
                }
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if wp.0 as u16 == VK_F5.0 {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        let p = st.page;
                        st.load_page(p);
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            save_window(h, "AdminWindow", None);
            let _ = DestroyWindow(h);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);
    let (mut big, mut small) = (HICON::default(), HICON::default());
    let sys = format!("{}\\System32\\mmc.exe", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()));
    let sysw = to_wide_z(&sys);
    unsafe { ExtractIconExW(pcw(&sysw), 0, Some(&mut big), Some(&mut small), 1); }

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hIcon: big,
        hIconSm: small,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
    let scale = dpi as f32 / 96.0;
    let title_w = to_wide_z("System Tools");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (1020.0 * scale).round() as i32,
            (660.0 * scale).round() as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return 1;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe { let _ = DwmExtendFrameIntoClientArea(hwnd, &margins); }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;

    let mut start_page = Page::Services;
    for a in std::env::args().skip(1) {
        if a.eq_ignore_ascii_case("--page=events") { start_page = Page::Events; }
        else if a.eq_ignore_ascii_case("--page=regedit") { start_page = Page::Registry; }
        else if a.eq_ignore_ascii_case("--page=devmgmt") { start_page = Page::Devices; }
        else if a.eq_ignore_ascii_case("--page=diskmgmt") { start_page = Page::Disks; }
    }

    let mut st = Box::new(AppState {
        hwnd,
        dark,
        accent: accent_color(),
        scale: wdpi,
        w: (cr.right as f32 / wdpi).max(1.0),
        h: (cr.bottom as f32 / wdpi).max(1.0),
        page: start_page,
        services: Vec::new(),
        sel_svc: None,
        ev_channel: 0,
        ev_filter: 0,
        events: Vec::new(),
        reg_root: RegRoot::Hkcu,
        reg_path: "Software\\Win12Shell".into(),
        reg_subs: Vec::new(),
        reg_vals: Vec::new(),
        sel_reg_val: None,
        devices: Vec::new(),
        volumes: Vec::new(),
        status: String::new(),
        scroll: 0.0,
        hover: None,
        hits: Vec::new(),
        tracking: false,
        msg_settings: settings_msg(),
    });
    st.load_page(start_page);
    STATE.with(|c| *c.borrow_mut() = Some(st));

    if !restore_window(hwnd, "AdminWindow") {
        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    }
    let _ = unsafe { SetForegroundWindow(hwnd) };

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    STATE.with(|c| *c.borrow_mut() = None);
    0
}
