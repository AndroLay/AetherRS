//! AetherRS Store (`aetherstore.exe`) — lightweight KDE Plasma Discover-inspired ecosystem browser
//! for Global Themes, Icon Themes, Cursor Themes, Desktop Widgets, and Notch Styles.
//!
//! Zero background overhead when closed. Clearly marks the online catalog as **Preview · In Development**
//! while providing real local package installation, live Shell/Edit Desktop integration, and File Explorer browsing.

use std::cell::RefCell;
use std::path::PathBuf;

use aether_core::app_frame;
use aether_core::canvas::{Canvas, Color, Font, Rect as CR};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowExW, FindWindowW, GetClientRect,
    GetMessageW, GetSystemMetrics, LoadCursorW, LoadImageW, PostMessageW, PostQuitMessage,
    RegisterClassExW, RegisterWindowMessageW, SetCursor, SetWindowPos, ShowWindow, TranslateMessage,
    IDC_ARROW, IDC_HAND, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, MINMAXINFO, MSG, SM_CXSCREEN,
    SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOW, WM_CHAR, WM_CLOSE, WM_DESTROY,
    WM_DPICHANGED, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_PAINT, WM_SETCURSOR, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_EX_APPWINDOW,
    WS_OVERLAPPEDWINDOW,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cat {
    Discover,
    Themes,
    Icons,
    Cursors,
    Widgets,
    Notch,
    Installed,
}

impl Cat {
    const ALL: [Cat; 7] = [
        Cat::Discover,
        Cat::Themes,
        Cat::Icons,
        Cat::Cursors,
        Cat::Widgets,
        Cat::Notch,
        Cat::Installed,
    ];
    fn label(self) -> &'static str {
        match self {
            Cat::Discover => "Discover",
            Cat::Themes => "Global Themes",
            Cat::Icons => "Icon Themes",
            Cat::Cursors => "Cursor Themes",
            Cat::Widgets => "Desktop Widgets",
            Cat::Notch => "Notch Styles",
            Cat::Installed => "Installed",
        }
    }
    fn glyph(self) -> &'static str {
        match self {
            Cat::Discover => "\u{E719}",
            Cat::Themes => "\u{E771}",
            Cat::Icons => "\u{E8B9}",
            Cat::Cursors => "\u{E8B0}",
            Cat::Widgets => "\u{F246}",
            Cat::Notch => "\u{E737}",
            Cat::Installed => "\u{E896}",
        }
    }
    fn folder(self) -> &'static str {
        match self {
            Cat::Themes => "themes",
            Cat::Icons => "icons",
            Cat::Cursors => "cursors",
            Cat::Widgets => "widgets",
            Cat::Notch => "notch",
            _ => "packages",
        }
    }
}

#[derive(Clone, Copy)]
struct StoreItem {
    id: &'static str,
    name: &'static str,
    cat: Cat,
    author: &'static str,
    version: &'static str,
    size: &'static str,
    summary: &'static str,
    accent: (u8, u8, u8),
    dark_preview: bool,
    /// Optional INI key-values applied when user clicks Apply.
    apply_ini: &'static [(&'static str, &'static str, &'static str)],
    /// Optional widget ID to highlight/launch in Edit Desktop.
    widget_id: Option<&'static str>,
    in_dev_online: bool,
}

const CATALOG: &[StoreItem] = &[
    StoreItem {
        id: "theme-aether-glass",
        name: "Aether Glass",
        cat: Cat::Themes,
        author: "AetherRS Team",
        version: "1.0.0",
        size: "12 KB",
        summary: "Signature balanced glass theme with floating dock, macOS magnification, and adaptive notch.",
        accent: (99, 102, 241),
        dark_preview: false,
        apply_ini: &[("shell", "theme", "system"), ("shell", "mode", "1"), ("shell", "barzoom", "2"), ("shell", "notchshape", "0")],
        widget_id: None,
        in_dev_online: false,
    },
    StoreItem {
        id: "theme-macos-frost",
        name: "macOS Frost",
        cat: Cat::Themes,
        author: "AetherRS Team",
        version: "1.0.0",
        size: "14 KB",
        summary: "Luminous top bar with centered floating dock, wave magnification, and soft frosted surfaces.",
        accent: (37, 99, 235),
        dark_preview: false,
        apply_ini: &[("shell", "theme", "light"), ("shell", "mode", "3"), ("shell", "barzoom", "2"), ("shell", "notchshape", "1"), ("shell", "accent", "2563EB")],
        widget_id: None,
        in_dev_online: false,
    },
    StoreItem {
        id: "theme-midnight-obsidian",
        name: "Midnight Obsidian",
        cat: Cat::Themes,
        author: "AetherRS Team",
        version: "1.0.0",
        size: "12 KB",
        summary: "Deep high-contrast obsidian dark mode with indigo glow and calm floating dock.",
        accent: (129, 140, 248),
        dark_preview: true,
        apply_ini: &[("shell", "theme", "dark"), ("shell", "mode", "1"), ("shell", "accent", "818CF8"), ("shell", "tbcolormode", "2"), ("shell", "tbcolor", "111424")],
        widget_id: None,
        in_dev_online: false,
    },
    StoreItem {
        id: "theme-familiar-win",
        name: "Familiar Windows",
        cat: Cat::Themes,
        author: "AetherRS Team",
        version: "1.0.0",
        size: "10 KB",
        summary: "Classic full-width bottom taskbar without notch — crisp, fast, and familiar.",
        accent: (0, 120, 212),
        dark_preview: false,
        apply_ini: &[("shell", "theme", "system"), ("shell", "mode", "2"), ("shell", "notch", "0"), ("shell", "barzoom", "0")],
        widget_id: None,
        in_dev_online: false,
    },
    StoreItem {
        id: "theme-nordic-calm",
        name: "Nordic Calm",
        cat: Cat::Themes,
        author: "AetherRS Community",
        version: "0.9.0",
        size: "15 KB",
        summary: "Arctic slate palette with muted sky-blue accents designed for long focus sessions.",
        accent: (96, 165, 250),
        dark_preview: true,
        apply_ini: &[("shell", "theme", "dark"), ("shell", "mode", "2"), ("shell", "accent", "60A5FA"), ("shell", "tbcolormode", "2"), ("shell", "tbcolor", "1E293B")],
        widget_id: None,
        in_dev_online: true,
    },
    StoreItem {
        id: "icons-aether-fluent",
        name: "Aether Fluent Icons",
        cat: Cat::Icons,
        author: "AetherRS Design",
        version: "0.7.1",
        size: "Preview",
        summary: "Cohesive vector icon language for AetherRS apps, folders, and popular third-party tools.",
        accent: (56, 189, 248),
        dark_preview: false,
        apply_ini: &[("shell", "iconframe", "1")],
        widget_id: None,
        in_dev_online: true,
    },
    StoreItem {
        id: "icons-minimal-mono",
        name: "Monochrome Crisp",
        cat: Cat::Icons,
        author: "Community Preview",
        version: "0.4.0",
        size: "Preview",
        summary: "Clean high-contrast monochrome glyph aesthetic for distraction-free desktops.",
        accent: (148, 163, 184),
        dark_preview: true,
        apply_ini: &[("shell", "iconframe", "2")],
        widget_id: None,
        in_dev_online: true,
    },
    StoreItem {
        id: "cursor-bibata-modern",
        name: "Modern Rounded Cursor",
        cat: Cat::Cursors,
        author: "Community Preview",
        version: "0.5.0",
        size: "Preview",
        summary: "Smooth high-DPI pointer set inspired by KDE Plasma / Bibata style. Online download in development.",
        accent: (249, 115, 22),
        dark_preview: true,
        apply_ini: &[],
        widget_id: None,
        in_dev_online: true,
    },
    StoreItem {
        id: "cursor-high-contrast",
        name: "Crisp High-Contrast Pointer",
        cat: Cat::Cursors,
        author: "AetherRS Accessibility",
        version: "1.0.0",
        size: "Local",
        summary: "High-visibility enlarged pointer profile synced with Windows Accessibility cursor settings.",
        accent: (16, 185, 129),
        dark_preview: false,
        apply_ini: &[],
        widget_id: None,
        in_dev_online: false,
    },
    StoreItem {
        id: "widget-flip-clock",
        name: "Frameless Flip Clock",
        cat: Cat::Widgets,
        author: "AetherRS Studio",
        version: "1.0.0",
        size: "Built-in",
        summary: "Mechanical split-flap desktop clock with frameless dark tiles and subtle elevation shadow.",
        accent: (245, 158, 11),
        dark_preview: true,
        apply_ini: &[],
        widget_id: Some("flipclock"),
        in_dev_online: false,
    },
    StoreItem {
        id: "widget-system-rings",
        name: "System Monitor Rings",
        cat: Cat::Widgets,
        author: "AetherRS Studio",
        version: "1.0.0",
        size: "Built-in",
        summary: "Live CPU, Memory, and GPU radial gauges with instant surface style switching.",
        accent: (59, 130, 246),
        dark_preview: false,
        apply_ini: &[],
        widget_id: Some("system"),
        in_dev_online: false,
    },
    StoreItem {
        id: "widget-audio-spectrum",
        name: "Audio Spectrum & Volume",
        cat: Cat::Widgets,
        author: "AetherRS Studio",
        version: "1.0.0",
        size: "Built-in",
        summary: "Warm gold equalizer bars paired with instant desktop volume control.",
        accent: (245, 184, 61),
        dark_preview: true,
        apply_ini: &[],
        widget_id: Some("sound"),
        in_dev_online: false,
    },
    StoreItem {
        id: "widget-sticky-note",
        name: "Sticky Note",
        cat: Cat::Widgets,
        author: "AetherRS Studio",
        version: "1.0.0",
        size: "Built-in",
        summary: "Quick warm-yellow desktop note card that syncs cleanly with your workspace.",
        accent: (234, 179, 8),
        dark_preview: false,
        apply_ini: &[],
        widget_id: Some("sticky"),
        in_dev_online: false,
    },
    StoreItem {
        id: "notch-dynamic-island",
        name: "Dynamic Island",
        cat: Cat::Notch,
        author: "AetherRS Shell",
        version: "1.0.0",
        size: "Built-in",
        summary: "Floating capsule island with live media visualizer, downloads, and native monthly calendar.",
        accent: (99, 102, 241),
        dark_preview: true,
        apply_ini: &[("shell", "notch", "1"), ("shell", "notchshape", "0"), ("shell", "notchstyle", "0")],
        widget_id: None,
        in_dev_online: false,
    },
    StoreItem {
        id: "notch-classic-hang",
        name: "Edge-Attached Notch",
        cat: Cat::Notch,
        author: "AetherRS Shell",
        version: "1.0.0",
        size: "Built-in",
        summary: "Seamless top-edge hanging notch with unified single-surface glass and clean ear curves.",
        accent: (59, 130, 246),
        dark_preview: true,
        apply_ini: &[("shell", "notch", "1"), ("shell", "notchshape", "1"), ("shell", "notchstyle", "0")],
        widget_id: None,
        in_dev_online: false,
    },
    StoreItem {
        id: "notch-rect-bar",
        name: "Minimal Rectangle Bar",
        cat: Cat::Notch,
        author: "AetherRS Shell",
        version: "1.0.0",
        size: "Built-in",
        summary: "Crisp top-attached rectangular header surface without outer pill wrapping.",
        accent: (16, 185, 129),
        dark_preview: false,
        apply_ini: &[("shell", "notch", "1"), ("shell", "notchshape", "2"), ("shell", "notchstyle", "0")],
        widget_id: None,
        in_dev_online: false,
    },
];

fn store_root() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| crate::log::exe_dir());
    base.join("AetherRS").join("store")
}

fn item_dir(it: &StoreItem) -> PathBuf {
    store_root().join(it.cat.folder()).join(it.id)
}

fn is_installed(it: &StoreItem) -> bool {
    item_dir(it).join("manifest.json").exists()
}

fn install_local_pack(it: &StoreItem) -> Result<PathBuf, String> {
    let dir = item_dir(it);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let manifest = format!(
        "{{\n  \"id\": \"{}\",\n  \"name\": \"{}\",\n  \"category\": \"{}\",\n  \"author\": \"{}\",\n  \"version\": \"{}\",\n  \"status\": \"local_preview\"\n}}\n",
        it.id,
        it.name,
        it.cat.folder(),
        it.author,
        it.version
    );
    std::fs::write(dir.join("manifest.json"), manifest).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn uninstall_local_pack(it: &StoreItem) -> Result<(), String> {
    let dir = item_dir(it);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn open_in_explorer(path: &PathBuf) {
    let _ = std::fs::create_dir_all(path);
    let fm = crate::log::exe_dir().join("aetherfiles.exe");
    if fm.exists() {
        let _ = std::process::Command::new(fm).arg(path).spawn();
    } else {
        let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
    }
}

fn notify_shell_reload(edit_desktop: bool) {
    unsafe {
        let msg = RegisterWindowMessageW(w!("AetherRS.SettingsChanged"));
        if msg == 0 {
            return;
        }
        let mut h = FindWindowW(w!("AetherRSShellMsg"), PCWSTR::null()).unwrap_or_default();
        if h.0.is_null() {
            h = FindWindowExW(Some(HWND(-3isize as _)), None, w!("AetherRSShellMsg"), PCWSTR::null())
                .unwrap_or_default();
        }
        if !h.0.is_null() {
            let wp = if edit_desktop { WPARAM(0x5747) } else { WPARAM(0) };
            let _ = PostMessageW(Some(h), msg, wp, LPARAM(0));
        }
    }
}

fn apply_store_item(it: &StoreItem) -> String {
    if !is_installed(it) {
        let _ = install_local_pack(it);
    }
    let store = crate::aether_settings::model::Store::new();
    for &(sec, key, val) in it.apply_ini {
        let _ = store.set(sec, key, Some(val));
    }
    if it.id == "cursor-high-contrast" {
        let _ = crate::aether_settings::model::windows::write("cursorsize", 64);
    }
    if !it.apply_ini.is_empty() {
        notify_shell_reload(false);
        return format!("Applied '{}' to AetherRS Shell.", it.name);
    }
    if it.widget_id.is_some() {
        notify_shell_reload(true);
        return format!("Opened Desktop Studio — drag '{}' onto your desktop.", it.name);
    }
    format!("Installed '{}' locally (online asset pack preview — in development).", it.name)
}

#[derive(Clone, PartialEq)]
enum Hit {
    Cat(Cat),
    Card(usize),
    Back,
    Slide(u8),
    Install(usize),
    Apply(usize),
    EditDesktop(usize),
    Browse(usize),
    Remove(usize),
    ToggleReport,
    ReportKind(u8),
    SubmitReport(usize),
    OpenReportsDir,
    BrowseRoot,
    CheckOnline,
    OpenSettings,
}

const REPORT_KINDS: [&str; 5] = ["Visual Glitch", "Crash / Freeze", "Missing Asset", "Compatibility", "Other"];

struct StoreUi {
    cat: Cat,
    query: String,
    scroll: f32,
    scroll_to: f32,
    max_scroll: f32,
    boosted: bool,
    selected: Option<usize>,
    preview_slide: u8,
    report_open: bool,
    report_kind: u8,
    report_text: String,
    hover: Option<Hit>,
    hits: Vec<(CR, Hit)>,
    toast: String,
}

impl StoreUi {
    fn new(initial_cat: Cat) -> Self {
        Self {
            cat: initial_cat,
            query: String::new(),
            scroll: 0.0,
            scroll_to: 0.0,
            max_scroll: 0.0,
            boosted: false,
            selected: None,
            preview_slide: 0,
            report_open: false,
            report_kind: 0,
            report_text: String::new(),
            hover: None,
            hits: Vec::new(),
            toast: String::new(),
        }
    }

    fn visible_indices(&self) -> Vec<usize> {
        let q = self.query.trim().to_ascii_lowercase();
        CATALOG
            .iter()
            .enumerate()
            .filter(|(_, it)| {
                let cat_ok = match self.cat {
                    Cat::Discover => true,
                    Cat::Installed => is_installed(it),
                    c => it.cat == c,
                };
                if !cat_ok {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                it.name.to_ascii_lowercase().contains(&q)
                    || it.summary.to_ascii_lowercase().contains(&q)
                    || it.cat.label().to_ascii_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect()
    }
}

thread_local! {
    static UI: RefCell<StoreUi> = RefCell::new(StoreUi::new(Cat::Discover));
    static CLOCK: aether_core::anim::FrameClock = aether_core::anim::FrameClock::new();
}

fn kick_scroll_anim(h: HWND) {
    let need = UI.with(|u| {
        let mut s = u.borrow_mut();
        if !s.boosted {
            s.boosted = true;
            aether_core::anim::boost_begin();
        }
        true
    });
    if need {
        CLOCK.with(|c| c.start());
        aether_core::anim::beat(h, 1);
    }
}

fn stop_scroll_anim(h: HWND) {
    aether_core::anim::beat_end(h, 1);
    UI.with(|u| {
        let mut s = u.borrow_mut();
        if s.boosted {
            s.boosted = false;
            aether_core::anim::boost_end();
        }
    });
}

fn in_rect(r: CR, x: f32, y: f32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

fn draw_item_preview(c: &Canvas, it: &StoreItem, r: CR, dark: bool, f_title: &Font, f_sm: &Font, f_glyph: &Font) {
    let acc = Color {
        r: it.accent.0 as f32 / 255.0,
        g: it.accent.1 as f32 / 255.0,
        b: it.accent.2 as f32 / 255.0,
        a: 1.0,
    };
    let fg = if it.dark_preview || dark {
        Color { r: 0.96, g: 0.97, b: 1.0, a: 0.96 }
    } else {
        Color { r: 0.08, g: 0.10, b: 0.16, a: 0.92 }
    };
    let mx = (r.left + r.right) * 0.5;
    let my = (r.top + r.bottom) * 0.5;
    let w = r.right - r.left;
    let h = r.bottom - r.top;

    // Rich HD theme-specific backdrop (layered sky + ambient glow + horizon)
    let (bg_top, bg_bot) = match it.id {
        "theme-aether-glass" => (Color { r: 0.14, g: 0.21, b: 0.42, a: 1.0 }, Color { r: 0.28, g: 0.22, b: 0.52, a: 1.0 }),
        "theme-macos-frost" => (Color { r: 0.64, g: 0.80, b: 0.98, a: 1.0 }, Color { r: 0.85, g: 0.91, b: 0.99, a: 1.0 }),
        "theme-midnight-obsidian" => (Color { r: 0.05, g: 0.06, b: 0.11, a: 1.0 }, Color { r: 0.11, g: 0.12, b: 0.22, a: 1.0 }),
        "theme-familiar-win" => (Color { r: 0.12, g: 0.46, b: 0.82, a: 1.0 }, Color { r: 0.34, g: 0.72, b: 0.96, a: 1.0 }),
        "theme-nordic-calm" => (Color { r: 0.11, g: 0.17, b: 0.25, a: 1.0 }, Color { r: 0.19, g: 0.28, b: 0.38, a: 1.0 }),
        _ if it.dark_preview => (Color { r: 0.08, g: 0.09, b: 0.14, a: 1.0 }, Color { r: 0.12, g: 0.14, b: 0.20, a: 1.0 }),
        _ if dark => (Color { r: 0.14, g: 0.16, b: 0.22, a: 1.0 }, Color { r: 0.18, g: 0.20, b: 0.27, a: 1.0 }),
        _ => (Color { r: 0.89, g: 0.92, b: 0.98, a: 1.0 }, Color { r: 0.95, g: 0.96, b: 0.99, a: 1.0 }),
    };
    c.fill(r, 10.0, bg_top);
    c.set_clip(Some(r));
    // Soft ambient horizon + luminous bloom orb
    c.fill(CR { left: r.left, top: my - h * 0.05, right: r.right, bottom: r.bottom }, 0.0, bg_bot);
    c.circle(r.left + w * 0.24, r.top + h * 0.30, h * 0.56, Color { a: 0.26, ..acc });
    c.circle(r.right - w * 0.18, r.bottom - h * 0.20, h * 0.48, Color { a: 0.18, ..acc });

    match it.cat {
        Cat::Themes => {
            let win_bg = if it.dark_preview {
                Color { r: 0.11, g: 0.12, b: 0.16, a: 0.94 }
            } else {
                Color { r: 0.98, g: 0.99, b: 1.0, a: 0.95 }
            };
            let win_fg = if it.dark_preview {
                Color { r: 0.95, g: 0.97, b: 1.0, a: 0.85 }
            } else {
                Color { r: 0.12, g: 0.15, b: 0.22, a: 0.82 }
            };
            // Optional top notch or menu bar
            if it.id == "theme-macos-frost" {
                c.fill(CR { left: r.left, top: r.top, right: r.right, bottom: r.top + 10.0 }, 0.0, Color { r: 1.0, g: 1.0, b: 1.0, a: 0.65 });
                c.fill(CR { left: mx - 20.0, top: r.top, right: mx + 20.0, bottom: r.top + 11.0 }, 5.0, Color { r: 0.08, g: 0.09, b: 0.12, a: 0.92 });
            } else if it.id != "theme-familiar-win" {
                c.fill(CR { left: mx - 22.0, top: r.top + 5.0, right: mx + 22.0, bottom: r.top + 14.0 }, 4.5, Color { r: 0.05, g: 0.06, b: 0.09, a: 0.90 });
                c.circle(mx - 12.0, r.top + 9.5, 2.2, acc);
            }
            // Miniature Settings/App window on desktop
            let wr = CR { left: r.left + w * 0.10, top: r.top + h * 0.19, right: r.left + w * 0.63, bottom: r.bottom - h * 0.24 };
            c.fill(wr, 7.0, win_bg);
            c.stroke(wr, 7.0, Color { r: 1.0, g: 1.0, b: 1.0, a: if it.dark_preview { 0.14 } else { 0.55 } }, 1.0);
            // Window sidebar + content lines + accent pill
            let sw_w = (wr.right - wr.left) * 0.30;
            c.fill(CR { left: wr.left + 4.0, top: wr.top + 5.0, right: wr.left + sw_w, bottom: wr.bottom - 5.0 }, 4.0, Color { a: 0.12, ..acc });
            c.fill(CR { left: wr.left + sw_w + 6.0, top: wr.top + 9.0, right: wr.right - 14.0, bottom: wr.top + 14.0 }, 2.5, Color { a: 0.35, ..win_fg });
            c.fill(CR { left: wr.left + sw_w + 6.0, top: wr.top + 19.0, right: wr.right - 22.0, bottom: wr.top + 23.0 }, 2.0, Color { a: 0.18, ..win_fg });
            c.fill(CR { left: wr.left + sw_w + 6.0, top: wr.bottom - 16.0, right: wr.left + sw_w + 34.0, bottom: wr.bottom - 7.0 }, 4.0, acc);

            // Mini desktop widget on right side
            let wg = CR { left: r.left + w * 0.68, top: r.top + h * 0.21, right: r.right - w * 0.08, bottom: r.top + h * 0.56 };
            c.fill(wg, 7.0, Color { a: 0.86, ..win_bg });
            c.stroke(wg, 7.0, Color { r: 1.0, g: 1.0, b: 1.0, a: 0.22 }, 1.0);
            c.circle((wg.left + wg.right) * 0.5, (wg.top + wg.bottom) * 0.5, ((wg.bottom - wg.top) * 0.30).min(11.0), Color { a: 0.22, ..acc });
            c.stroke(
                CR {
                    left: (wg.left + wg.right) * 0.5 - 8.0,
                    top: (wg.top + wg.bottom) * 0.5 - 8.0,
                    right: (wg.left + wg.right) * 0.5 + 8.0,
                    bottom: (wg.top + wg.bottom) * 0.5 + 8.0,
                },
                8.0,
                acc,
                2.0,
            );

            // Mini Taskbar / Floating Dock with 5 colored app icons
            let full_tb = it.id == "theme-familiar-win";
            let dock_r = if full_tb {
                CR { left: r.left, top: r.bottom - 16.0, right: r.right, bottom: r.bottom }
            } else {
                let dw = (w * 0.68).min(156.0);
                CR { left: mx - dw * 0.5, top: r.bottom - 19.0, right: mx + dw * 0.5, bottom: r.bottom - 5.0 }
            };
            c.fill(dock_r, if full_tb { 0.0 } else { 7.0 }, Color { a: 0.88, ..win_bg });
            c.stroke(dock_r, if full_tb { 0.0 } else { 7.0 }, Color { r: 1.0, g: 1.0, b: 1.0, a: 0.30 }, 1.0);
            let icon_cols = [
                acc,
                Color { r: 0.23, g: 0.51, b: 0.96, a: 1.0 },
                Color { r: 0.96, g: 0.66, b: 0.16, a: 1.0 },
                Color { r: 0.10, g: 0.74, b: 0.52, a: 1.0 },
                Color { r: 0.68, g: 0.35, b: 0.96, a: 1.0 },
            ];
            let dcy = (dock_r.top + dock_r.bottom) * 0.5;
            for (ii, ic) in icon_cols.iter().enumerate() {
                let ix = mx + (ii as f32 - 2.0) * 15.0;
                c.fill(CR { left: ix - 4.5, top: dcy - 4.5, right: ix + 4.5, bottom: dcy + 4.5 }, 2.5, *ic);
            }
        }
        Cat::Icons => {
            let tiles = [
                (acc, "\u{E8B7}"),
                (Color { r: 0.08, g: 0.72, b: 0.50, a: 1.0 }, "\u{E91B}"),
                (Color { r: 0.95, g: 0.56, b: 0.14, a: 1.0 }, "\u{E8D6}"),
                (Color { r: 0.64, g: 0.34, b: 0.96, a: 1.0 }, "\u{E713}"),
            ];
            let sq = (h * 0.44).clamp(28.0, 42.0);
            let gap = 10.0;
            let total = tiles.len() as f32 * sq + (tiles.len() - 1) as f32 * gap;
            let sx = mx - total * 0.5;
            for (i, (col, g)) in tiles.iter().enumerate() {
                let bx = sx + i as f32 * (sq + gap);
                let tr = CR { left: bx, top: my - sq * 0.5, right: bx + sq, bottom: my + sq * 0.5 };
                c.fill(CR { left: tr.left, top: tr.top + 2.0, right: tr.right, bottom: tr.bottom + 2.0 }, 9.0, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.18 });
                let fill_c = if it.id == "icons-minimal-mono" {
                    Color { r: 0.22, g: 0.25, b: 0.30, a: 1.0 }
                } else {
                    *col
                };
                c.fill(tr, 9.0, fill_c);
                c.stroke(tr, 9.0, Color { r: 1.0, g: 1.0, b: 1.0, a: 0.28 }, 1.0);
                c.text(g, f_glyph, tr, Color { r: 1.0, g: 1.0, b: 1.0, a: 0.96 });
            }
        }
        Cat::Cursors => {
            // Showcase 3 cursor silhouettes on clean contrast tiles (Arrow, Hand, I-Beam)
            let cards = [("\u{E8B0}", "Pointer"), ("\u{E7C9}", "Select"), ("\u{E8D3}", "Text")];
            let cw = 54.0;
            let gap = 10.0;
            let sx = mx - (3.0 * cw + 2.0 * gap) * 0.5;
            for (i, (g, lbl)) in cards.iter().enumerate() {
                let cr = CR { left: sx + i as f32 * (cw + gap), top: my - 26.0, right: sx + i as f32 * (cw + gap) + cw, bottom: my + 26.0 };
                c.fill(cr, 8.0, Color { a: if i == 0 { 0.22 } else { 0.10 }, ..acc });
                c.stroke(cr, 8.0, Color { a: if i == 0 { 0.72 } else { 0.22 }, ..acc }, 1.2);
                c.text(g, f_glyph, CR { left: cr.left, top: cr.top + 4.0, right: cr.right, bottom: cr.top + 32.0 }, if i == 0 { acc } else { fg });
                c.text(lbl, f_sm, CR { left: cr.left + 4.0, top: cr.top + 31.0, right: cr.right - 4.0, bottom: cr.bottom - 3.0 }, Color { a: 0.75, ..fg });
            }
        }
        Cat::Widgets => match it.widget_id {
            Some("flipclock") => {
                let b1 = CR { left: mx - 44.0, top: my - 24.0, right: mx - 5.0, bottom: my + 24.0 };
                let b2 = CR { left: mx + 5.0, top: my - 24.0, right: mx + 44.0, bottom: my + 24.0 };
                c.fill(b1, 7.0, Color { r: 0.13, g: 0.15, b: 0.20, a: 1.0 });
                c.fill(b2, 7.0, Color { r: 0.13, g: 0.15, b: 0.20, a: 1.0 });
                c.stroke(b1, 7.0, Color { r: 1.0, g: 1.0, b: 1.0, a: 0.14 }, 1.0);
                c.stroke(b2, 7.0, Color { r: 1.0, g: 1.0, b: 1.0, a: 0.14 }, 1.0);
                c.text("04", f_title, b1, Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 });
                c.text("11", f_title, b2, Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 });
                c.line(b1.left, my, b1.right, my, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.55 }, 1.2);
                c.line(b2.left, my, b2.right, my, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.55 }, 1.2);
            }
            Some("system") => {
                let card = CR { left: mx - 76.0, top: my - 26.0, right: mx + 76.0, bottom: my + 26.0 };
                c.fill(card, 10.0, Color { r: 0.12, g: 0.14, b: 0.20, a: 0.90 });
                c.stroke(card, 10.0, Color { r: 1.0, g: 1.0, b: 1.0, a: 0.15 }, 1.0);
                for (ri, (col, pct)) in [
                    (Color { r: 0.23, g: 0.51, b: 0.96, a: 1.0 }, "34%"),
                    (Color { r: 0.06, g: 0.72, b: 0.50, a: 1.0 }, "62%"),
                    (Color { r: 0.66, g: 0.33, b: 0.97, a: 1.0 }, "18%"),
                ]
                .iter()
                .enumerate()
                {
                    let rx = mx + (ri as f32 - 1.0) * 44.0;
                    c.stroke(CR { left: rx - 15.0, top: my - 15.0, right: rx + 15.0, bottom: my + 15.0 }, 15.0, *col, 2.8);
                    c.text(pct, f_sm, CR { left: rx - 16.0, top: my - 8.0, right: rx + 16.0, bottom: my + 8.0 }, Color { r: 1.0, g: 1.0, b: 1.0, a: 0.92 });
                }
            }
            Some("sound") => {
                for (bi, bh) in [14.0f32, 30.0, 44.0, 24.0, 38.0, 48.0, 22.0, 34.0, 16.0].iter().enumerate() {
                    let bx = mx - 48.0 + bi as f32 * 11.0;
                    c.fill(CR { left: bx, top: r.bottom - 14.0 - bh, right: bx + 6.5, bottom: r.bottom - 14.0 }, 3.0, acc);
                    c.circle(bx + 3.25, r.bottom - 18.0 - bh, 2.2, Color { r: 1.0, g: 1.0, b: 1.0, a: 0.85 });
                }
            }
            _ => {
                let nr = CR { left: mx - 54.0, top: r.top + 12.0, right: mx + 54.0, bottom: r.bottom - 12.0 };
                c.fill(nr, 8.0, Color { r: 0.99, g: 0.91, b: 0.58, a: 1.0 });
                c.fill(CR { left: nr.left, top: nr.top, right: nr.right, bottom: nr.top + 14.0 }, 8.0, acc);
                c.text("Quick Notes", f_sm, CR { left: nr.left + 8.0, top: nr.top + 18.0, right: nr.right - 8.0, bottom: nr.top + 36.0 }, Color { r: 0.16, g: 0.12, b: 0.04, a: 0.94 });
                c.fill(CR { left: nr.left + 8.0, top: nr.top + 40.0, right: nr.right - 16.0, bottom: nr.top + 44.0 }, 2.0, Color { r: 0.25, g: 0.20, b: 0.08, a: 0.45 });
                c.fill(CR { left: nr.left + 8.0, top: nr.top + 50.0, right: nr.right - 28.0, bottom: nr.top + 54.0 }, 2.0, Color { r: 0.25, g: 0.20, b: 0.08, a: 0.35 });
            }
        },
        Cat::Notch => {
            // Top desktop edge with live Notch / Dynamic Island / Rectangle bar
            let is_island = it.id == "notch-dynamic-island";
            let is_rect = it.id == "notch-rect-bar";
            let top = if is_island { r.top + 14.0 } else { r.top };
            let nw = if is_rect { w * 0.72 } else { (w * 0.58).min(144.0) };
            let rad = if is_rect { 4.0 } else if is_island { 15.0 } else { 11.0 };
            let nr = CR { left: mx - nw * 0.5, top, right: mx + nw * 0.5, bottom: top + 30.0 };
            c.fill(nr, rad, Color { r: 0.05, g: 0.06, b: 0.09, a: 0.96 });
            c.stroke(nr, rad, Color { r: 1.0, g: 1.0, b: 1.0, a: 0.16 }, 1.0);
            c.circle(nr.left + 16.0, top + 15.0, 6.0, acc);
            c.fill(CR { left: nr.left + 28.0, top: top + 10.0, right: nr.right - 34.0, bottom: top + 15.0 }, 2.5, Color { r: 0.96, g: 0.98, b: 1.0, a: 0.85 });
            c.fill(CR { left: nr.left + 28.0, top: top + 18.0, right: nr.right - 52.0, bottom: top + 22.0 }, 2.0, Color { r: 0.96, g: 0.98, b: 1.0, a: 0.45 });
            // Mini audio visualizer bars inside notch
            for bi in 0..3 {
                let bx = nr.right - 22.0 + bi as f32 * 5.0;
                let bh = [7.0, 12.0, 8.0][bi];
                c.fill(CR { left: bx, top: top + 15.0 - bh * 0.5, right: bx + 3.0, bottom: top + 15.0 + bh * 0.5 }, 1.5, acc);
            }
        }
        _ => {}
    }
    c.set_clip(None);
    c.stroke(r, 10.0, Color { r: 1.0, g: 1.0, b: 1.0, a: if dark || it.dark_preview { 0.12 } else { 0.42 } }, 1.0);
}

fn reports_dir() -> PathBuf {
    store_root().join("reports")
}

fn save_bug_report(it: &StoreItem, kind_idx: u8, details: &str) -> Result<PathBuf, String> {
    let dir = reports_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let path = dir.join(format!("{}-{ts}.md", it.id));
    let kind = REPORT_KINDS.get(kind_idx as usize).copied().unwrap_or("Other");
    let body = format!(
        "# AetherRS Store Issue Report\n\n- **Package:** {} (`{}`)\n- **Category:** {}\n- **Version:** {}\n- **Author:** {}\n- **Installed locally:** {}\n- **Issue type:** {}\n- **AetherRS Version:** 0.7.1\n\n## Description\n{}\n",
        it.name,
        it.id,
        it.cat.label(),
        it.version,
        it.author,
        is_installed(it),
        kind,
        if details.trim().is_empty() { "(No extra description provided)" } else { details.trim() }
    );
    std::fs::write(&path, body).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Draw a specific preview slide (0 = Overview, 1 = Explorer / Surface, 2 = Dark / Notch) for a Store item.
fn draw_item_preview_slide(c: &Canvas, it: &StoreItem, r: CR, dark: bool, f_title: &Font, f_sm: &Font, f_glyph: &Font, slide: u8) {
    if slide == 0 {
        draw_item_preview(c, it, r, dark, f_title, f_sm, f_glyph);
        return;
    }
    let acc = Color {
        r: it.accent.0 as f32 / 255.0,
        g: it.accent.1 as f32 / 255.0,
        b: it.accent.2 as f32 / 255.0,
        a: 1.0,
    };
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    let mx = (r.left + r.right) * 0.5;
    if slide == 1 {
        // Slide 1: File Explorer & Application Surface preview
        let bg = if it.dark_preview { Color { r: 0.11, g: 0.12, b: 0.16, a: 1.0 } } else { Color { r: 0.94, g: 0.95, b: 0.98, a: 1.0 } };
        let fg = if it.dark_preview { Color { r: 0.95, g: 0.97, b: 1.0, a: 0.86 } } else { Color { r: 0.10, g: 0.12, b: 0.18, a: 0.82 } };
        c.fill(r, 10.0, bg);
        // Sidebar strip + 4 file cards
        c.fill(CR { left: r.left + 8.0, top: r.top + 8.0, right: r.left + w * 0.28, bottom: r.bottom - 8.0 }, 6.0, Color { a: 0.14, ..acc });
        for row in 0..2 {
            for col in 0..2 {
                let x0 = r.left + w * 0.32 + col as f32 * (w * 0.31);
                let y0 = r.top + 14.0 + row as f32 * (h * 0.42);
                c.fill(CR { left: x0, top: y0, right: x0 + w * 0.27, bottom: y0 + h * 0.34 }, 6.0, Color { a: if row == 0 && col == 0 { 0.35 } else { 0.14 }, ..if row == 0 && col == 0 { acc } else { fg } });
            }
        }
    } else {
        // Slide 2: Notch + Dark Contrast Showcase
        c.fill(r, 10.0, Color { r: 0.06, g: 0.07, b: 0.11, a: 1.0 });
        c.fill(CR { left: mx - w * 0.28, top: r.top + 10.0, right: mx + w * 0.28, bottom: r.top + 30.0 }, 10.0, Color { r: 0.14, g: 0.16, b: 0.22, a: 1.0 });
        c.circle(mx - w * 0.18, r.top + 20.0, 4.5, acc);
        c.fill(CR { left: r.left + 16.0, top: r.top + 42.0, right: r.right - 16.0, bottom: r.bottom - 14.0 }, 8.0, Color { a: 0.22, ..acc });
        c.text(it.name, f_sm, CR { left: r.left + 24.0, top: r.top + 50.0, right: r.right - 24.0, bottom: r.bottom - 18.0 }, Color { r: 0.98, g: 0.99, b: 1.0, a: 0.94 });
    }
}

/// Build a sharp custom RGBA shopping-bag + AetherRS diamond icon (`size` = 16 or 32) for Titlebar & Taskbar.
fn make_store_icon(size: i32) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    use windows::Win32::Graphics::Gdi::{
        CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, ICONINFO};

    let w = size.max(16) as usize;
    let h = w;
    let mut bi = BITMAPINFO::default();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w as i32;
    bi.bmiHeader.biHeight = -(h as i32); // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB.0;

    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let hbm_color = unsafe { CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    if bits.is_null() {
        let _ = unsafe { DeleteObject(hbm_color.into()) };
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts_mut(bits as *mut u8, w * h * 4) };
    let wf = w as f32;
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / wf;
            let v = (y as f32 + 0.5) / wf;
            let mut r = 0.0f32;
            let mut g = 0.0f32;
            let mut b = 0.0f32;
            let mut a = 0.0f32;

            // Rounded bag body (u in 0.14..0.86, v in 0.30..0.92)
            let bx = (u - 0.50).abs() - 0.30;
            let by = (v - 0.61).abs() - 0.24;
            let sd_bag = (bx.max(0.0).hypot(by.max(0.0)) + bx.max(by).min(0.0)) - 0.08;
            if sd_bag < 0.03 {
                let cov = ((0.03 - sd_bag) / 0.06).clamp(0.0, 1.0);
                // Indigo -> vibrant royal blue -> violet gradient
                r = (0.24 + 0.36 * u) * 255.0;
                g = (0.44 + 0.22 * (1.0 - v)) * 255.0;
                b = (0.94 + 0.05 * v) * 255.0;
                a = cov;
            }
            // Top bag handle arc (centered at 0.50, 0.33, radius 0.16)
            let d_arc = ((u - 0.50).hypot(v - 0.32) - 0.16).abs();
            if v <= 0.34 && d_arc < 0.045 {
                let cov = ((0.045 - d_arc) / 0.035).clamp(0.0, 1.0);
                if cov > a {
                    r = 120.0;
                    g = 175.0;
                    b = 255.0;
                    a = cov;
                }
            }
            // Crisp glowing AetherRS diamond star in the center of the bag (0.50, 0.62)
            let dx = (u - 0.50).abs();
            let dy = (v - 0.62).abs();
            let d_star = (dx + dy) - 0.14;
            if d_star < 0.025 {
                let cov = ((0.025 - d_star) / 0.04).clamp(0.0, 1.0);
                r = r * (1.0 - cov) + 255.0 * cov;
                g = g * (1.0 - cov) + 255.0 * cov;
                b = b * (1.0 - cov) + 255.0 * cov;
                a = a.max(cov);
            }
            let idx = (y * w + x) * 4;
            slice[idx] = b.clamp(0.0, 255.0) as u8;
            slice[idx + 1] = g.clamp(0.0, 255.0) as u8;
            slice[idx + 2] = r.clamp(0.0, 255.0) as u8;
            slice[idx + 3] = (a.clamp(0.0, 1.0) * 255.0) as u8;
        }
    }
    let hbm_mask = unsafe { CreateBitmap(w as i32, h as i32, 1, 1, None) };
    let ii = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let ico = unsafe { CreateIconIndirect(&ii) }.ok();
    let _ = unsafe { DeleteObject(hbm_color.into()) };
    let _ = unsafe { DeleteObject(hbm_mask.into()) };
    ico
}

fn dpi_scale(hwnd: HWND) -> f32 {
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
    if dpi == 0 { 1.0 } else { (dpi as f32 / 96.0).max(0.5) }
}

fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut rc) };
    let k = dpi_scale(hwnd);
    let w = rc.right as f32 / k;
    let h = rc.bottom as f32 / k;
    let dark = app_frame::want_dark();
    let acc = aether_core::canvas::accent(dark);
    let on_acc = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    let bg = if dark { Color { r: 0.095, g: 0.102, b: 0.125, a: 1.0 } } else { Color { r: 0.955, g: 0.962, b: 0.980, a: 1.0 } };
    let side_bg = if dark { Color { r: 0.115, g: 0.122, b: 0.150, a: 1.0 } } else { Color { r: 0.985, g: 0.988, b: 0.996, a: 1.0 } };
    let card_bg = if dark { Color { r: 0.140, g: 0.150, b: 0.182, a: 1.0 } } else { Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 } };
    let chip_bg = if dark { Color { r: 0.185, g: 0.198, b: 0.240, a: 1.0 } } else { Color { r: 0.920, g: 0.930, b: 0.955, a: 1.0 } };
    let chip_hov = if dark { Color { r: 0.235, g: 0.250, b: 0.300, a: 1.0 } } else { Color { r: 0.870, g: 0.885, b: 0.925, a: 1.0 } };
    let ink = |a: f32| if dark { Color { r: 0.98, g: 0.99, b: 1.0, a } } else { Color { r: 0.08, g: 0.10, b: 0.15, a } };
    let border = ink(if dark { 0.12 } else { 0.10 });
    let amber = Color { r: 0.92, g: 0.58, b: 0.08, a: 1.0 };
    let green = Color { r: 0.08, g: 0.72, b: 0.48, a: 1.0 };

    let _ = Canvas::with_cached(rc.right, rc.bottom, k, |c| {
        c.fill(CR { left: 0.0, top: 0.0, right: w, bottom: h }, 0.0, bg);

        let f_h1 = Font::new("Segoe UI Variable Display", 20.0, 700, false, k);
        let f_h2 = Font::new("Segoe UI Variable Display", 15.0, 600, false, k);
        let f_btn = Font::new("Segoe UI Variable Text", 12.5, 600, false, k);
        let f_btn_c = Font::new("Segoe UI Variable Text", 12.0, 600, true, k);
        let f_body = Font::new("Segoe UI Variable Text", 12.0, 400, false, k);
        let f_sm = Font::new("Segoe UI Variable Text", 10.5, 400, false, k);
        let f_sm_c = Font::new("Segoe UI Variable Text", 10.5, 600, true, k);
        let f_glyph = Font::new("Segoe Fluent Icons", 14.0, 400, true, k);

        let mut hits: Vec<(CR, Hit)> = Vec::with_capacity(64);
        let (cur_cat, query, scroll, selected, slide, report_open, report_kind, report_text, hov, toast) = UI.with(|u| {
            let s = u.borrow();
            (s.cat, s.query.clone(), s.scroll, s.selected, s.preview_slide, s.report_open, s.report_kind, s.report_text.clone(), s.hover.clone(), s.toast.clone())
        });
        let is_hov = |hh: &Hit| hov.as_ref() == Some(hh);

        // --- LEFT SIDEBAR (KDE Plasma Discover style) ---
        let side_w = 224.0;
        c.fill(CR { left: 0.0, top: 0.0, right: side_w, bottom: h }, 0.0, side_bg);
        c.line(side_w, 0.0, side_w, h, border, 1.0);

        c.text("AetherRS Store", &f_h2, CR { left: 18.0, top: 18.0, right: side_w - 14.0, bottom: 42.0 }, ink(0.95));
        // Honest Preview · In Development pill
        let dev_pill = CR { left: 18.0, top: 44.0, right: 182.0, bottom: 64.0 };
        c.fill(dev_pill, 10.0, Color { a: 0.16, ..amber });
        c.text("Preview \u{00B7} In Development", &f_sm_c, dev_pill, amber);

        let inst_count = CATALOG.iter().filter(|it| is_installed(it)).count();
        let mut sy = 80.0;
        for cat in Cat::ALL {
            let rr = CR { left: 12.0, top: sy, right: side_w - 12.0, bottom: sy + 36.0 };
            let on = cur_cat == cat && selected.is_none();
            let hot = is_hov(&Hit::Cat(cat));
            if on {
                c.fill(rr, 9.0, acc);
            } else if hot {
                c.fill(rr, 9.0, chip_hov);
            }
            let fg = if on { on_acc } else { ink(0.90) };
            c.text(cat.glyph(), &f_glyph, CR { left: rr.left + 12.0, top: rr.top, right: rr.left + 32.0, bottom: rr.bottom }, fg);
            let lbl = if cat == Cat::Installed {
                format!("Installed ({inst_count})")
            } else {
                cat.label().to_string()
            };
            c.text(&lbl, &f_btn, CR { left: rr.left + 38.0, top: rr.top, right: rr.right - 8.0, bottom: rr.bottom }, fg);
            hits.push((rr, Hit::Cat(cat)));
            sy += 40.0;
        }

        // Bottom sidebar actions: Browse Folder + Open Settings (crisp Segoe Fluent Icons glyphs)
        let br_r = CR { left: 12.0, top: h - 92.0, right: side_w - 12.0, bottom: h - 56.0 };
        c.fill(br_r, 9.0, if is_hov(&Hit::BrowseRoot) { chip_hov } else { chip_bg });
        c.text("\u{E8B7}", &f_glyph, CR { left: br_r.left + 10.0, top: br_r.top, right: br_r.left + 32.0, bottom: br_r.bottom }, ink(0.90));
        c.text("Browse Store Folder", &f_sm, CR { left: br_r.left + 36.0, top: br_r.top, right: br_r.right - 8.0, bottom: br_r.bottom }, ink(0.90));
        hits.push((br_r, Hit::BrowseRoot));

        let st_r = CR { left: 12.0, top: h - 48.0, right: side_w - 12.0, bottom: h - 12.0 };
        c.fill(st_r, 9.0, if is_hov(&Hit::OpenSettings) { chip_hov } else { chip_bg });
        c.text("\u{E713}", &f_glyph, CR { left: st_r.left + 10.0, top: st_r.top, right: st_r.left + 32.0, bottom: st_r.bottom }, ink(0.90));
        c.text("AetherRS Settings", &f_sm, CR { left: st_r.left + 36.0, top: st_r.top, right: st_r.right - 8.0, bottom: st_r.bottom }, ink(0.90));
        hits.push((st_r, Hit::OpenSettings));

        // --- MAIN CONTENT AREA ---
        let cx0 = side_w + 24.0;
        let cx1 = (w - 24.0).max(cx0 + 260.0);

        // Top search + online catalog status button
        let sr = CR { left: cx0, top: 18.0, right: (cx1 - 178.0).max(cx0 + 180.0), bottom: 52.0 };
        c.fill(sr, 10.0, card_bg);
        c.stroke(sr, 10.0, border, 1.0);
        let q_txt = if query.is_empty() { "Type to search themes, icons, cursors, widgets\u{2026}" } else { &query };
        c.text(q_txt, &f_body, CR { left: sr.left + 14.0, top: sr.top, right: sr.right - 10.0, bottom: sr.bottom }, ink(if query.is_empty() { 0.48 } else { 0.94 }));

        let on_r = CR { left: sr.right + 10.0, top: 18.0, right: cx1, bottom: 52.0 };
        c.fill(on_r, 10.0, if is_hov(&Hit::CheckOnline) { chip_hov } else { chip_bg });
        c.stroke(on_r, 10.0, border, 1.0);
        c.text("Check online catalog", &f_sm_c, on_r, ink(0.88));
        hits.push((on_r, Hit::CheckOnline));

        // Honest In-Development info banner
        let ban = CR { left: cx0, top: 64.0, right: cx1, bottom: 102.0 };
        c.fill(ban, 10.0, Color { a: if dark { 0.14 } else { 0.10 }, ..amber });
        c.stroke(ban, 10.0, Color { a: 0.35, ..amber }, 1.0);
        c.text(
            "Online catalog is currently in development. Local packages, built-in themes, widgets, and File Explorer browsing work right now.",
            &f_sm,
            CR { left: ban.left + 14.0, top: ban.top, right: ban.right - 12.0, bottom: ban.bottom },
            ink(0.86),
        );

        let body_top = 116.0;
        let body_bot = if toast.is_empty() { h - 16.0 } else { h - 54.0 };

        if let Some(idx) = selected.filter(|&i| i < CATALOG.len()) {
            // --- ITEM DETAIL VIEW (Multi-Preview Gallery + Install/Apply/Browse + Report Bug) ---
            let it = &CATALOG[idx];
            let back_r = CR { left: cx0, top: body_top, right: cx0 + 96.0, bottom: body_top + 32.0 };
            c.fill(back_r, 8.0, if is_hov(&Hit::Back) { chip_hov } else { chip_bg });
            c.text("\u{2190}  Back", &f_btn_c, back_r, ink(0.92));
            hits.push((back_r, Hit::Back));

            let det_bot = if report_open { (body_top + 486.0).min(body_bot) } else { (body_top + 392.0).min(body_bot) };
            let det = CR { left: cx0, top: body_top + 42.0, right: cx1, bottom: det_bot };
            c.fill(det, 14.0, card_bg);
            c.stroke(det, 14.0, border, 1.0);

            // Main large preview + 3 clickable gallery preview thumbnails underneath
            let pv = CR { left: det.left + 20.0, top: det.top + 18.0, right: det.left + 280.0, bottom: det.top + 168.0 };
            draw_item_preview_slide(c, it, pv, dark, &f_h1, &f_sm, &f_glyph, slide);
            let thumb_y = pv.bottom + 8.0;
            let tw = 82.0;
            for (si, sl_lbl) in [(0u8, "Desktop"), (1, "Explorer"), (2, "Notch")] {
                let tr = CR { left: pv.left + si as f32 * (tw + 7.0), top: thumb_y, right: pv.left + si as f32 * (tw + 7.0) + tw, bottom: thumb_y + 46.0 };
                draw_item_preview_slide(c, it, tr, dark, &f_sm, &f_sm, &f_glyph, si);
                c.stroke(tr, 7.0, if slide == si { acc } else { border }, if slide == si { 1.8 } else { 1.0 });
                let lbl_r = CR { left: tr.left + 4.0, top: tr.bottom - 15.0, right: tr.right - 4.0, bottom: tr.bottom - 2.0 };
                c.fill(lbl_r, 4.0, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.52 });
                c.text(sl_lbl, &f_sm_c, lbl_r, Color { r: 1.0, g: 1.0, b: 1.0, a: 0.94 });
                hits.push((tr, Hit::Slide(si)));
            }

            let tx = pv.right + 22.0;
            let tr = det.right - 20.0;
            c.text(it.name, &f_h1, CR { left: tx, top: det.top + 16.0, right: tr, bottom: det.top + 46.0 }, ink(0.96));
            let meta = format!("{}  \u{00B7}  by {}  \u{00B7}  v{}  \u{00B7}  {}", it.cat.label(), it.author, it.version, it.size);
            c.text(&meta, &f_sm, CR { left: tx, top: det.top + 48.0, right: tr, bottom: det.top + 68.0 }, ink(0.62));
            c.text(it.summary, &f_body, CR { left: tx, top: det.top + 74.0, right: tr, bottom: det.top + 122.0 }, ink(0.86));

            let inst = is_installed(it);
            let badge_txt = if inst {
                "Installed locally · Ready to apply or browse"
            } else if it.in_dev_online {
                "Online pack · In Development (Local Preview Ready)"
            } else {
                "Built-in AetherRS Pack"
            };
            let badge_col = if inst { green } else if it.in_dev_online { amber } else { acc };
            c.text(badge_txt, &f_sm, CR { left: tx, top: det.top + 128.0, right: tr, bottom: det.top + 148.0 }, badge_col);

            // Action row (Install / Apply / Edit Desktop / Browse / Report Bug / Uninstall)
            let ay = thumb_y + 58.0;
            let mut ax = det.left + 20.0;
            let mut add_btn = |lbl: &str, hit: Hit, primary: bool, danger: bool| {
                let bw = (c.text_w(lbl, &f_btn_c) + 24.0).max(94.0);
                if ax + bw > det.right - 16.0 {
                    return;
                }
                let br = CR { left: ax, top: ay, right: ax + bw, bottom: ay + 34.0 };
                let bg_b = if primary {
                    acc
                } else if danger {
                    Color { r: 0.86, g: 0.24, b: 0.28, a: if is_hov(&hit) { 0.95 } else { 0.86 } }
                } else if is_hov(&hit) {
                    chip_hov
                } else {
                    chip_bg
                };
                let fg_b = if primary || danger { on_acc } else { ink(0.92) };
                c.fill(br, 8.0, bg_b);
                c.text(lbl, &f_btn_c, br, fg_b);
                hits.push((br, hit));
                ax += bw + 8.0;
            };

            if !inst {
                add_btn("Install Local Pack", Hit::Install(idx), true, false);
            } else {
                add_btn("Apply Now", Hit::Apply(idx), true, false);
            }
            if !inst && (!it.apply_ini.is_empty() || it.widget_id.is_some()) {
                add_btn("Install & Apply", Hit::Apply(idx), false, false);
            }
            if it.widget_id.is_some() || it.cat == Cat::Themes {
                add_btn("Edit Desktop", Hit::EditDesktop(idx), false, false);
            }
            add_btn("Browse Folder", Hit::Browse(idx), false, false);
            add_btn(if report_open { "Close Report" } else { "Report Bug" }, Hit::ToggleReport, false, false);
            if inst {
                add_btn("Uninstall", Hit::Remove(idx), false, true);
            }

            let path_s = format!("Local package directory: {}", item_dir(it).display());
            c.text(&path_s, &f_sm, CR { left: det.left + 20.0, top: ay + 44.0, right: det.right - 20.0, bottom: ay + 64.0 }, ink(0.56));

            // Inline Bug / Issue Reporter panel per Store item
            if report_open {
                let ry = ay + 70.0;
                let rbox = CR { left: det.left + 20.0, top: ry, right: det.right - 20.0, bottom: det.bottom - 14.0 };
                c.fill(rbox, 10.0, chip_bg);
                c.stroke(rbox, 10.0, border, 1.0);
                c.text("Report a bug or visual issue for this package", &f_btn, CR { left: rbox.left + 12.0, top: rbox.top + 8.0, right: rbox.right - 12.0, bottom: rbox.top + 28.0 }, ink(0.94));
                let mut kx = rbox.left + 12.0;
                for (ki, klbl) in REPORT_KINDS.iter().enumerate() {
                    let kw = (c.text_w(klbl, &f_sm_c) + 18.0).max(66.0);
                    let kr = CR { left: kx, top: rbox.top + 32.0, right: kx + kw, bottom: rbox.top + 56.0 };
                    let kon = report_kind == ki as u8;
                    c.fill(kr, 7.0, if kon { acc } else { card_bg });
                    c.text(klbl, &f_sm_c, kr, if kon { on_acc } else { ink(0.86) });
                    hits.push((kr, Hit::ReportKind(ki as u8)));
                    kx += kw + 6.0;
                }
                let inp = CR { left: rbox.left + 12.0, top: rbox.top + 64.0, right: rbox.right - 240.0, bottom: rbox.top + 96.0 };
                c.fill(inp, 8.0, card_bg);
                c.stroke(inp, 8.0, acc, 1.2);
                let hint = if report_text.is_empty() { "Type issue details here (saved locally, no personal data)\u{2026}" } else { &report_text };
                c.text(hint, &f_sm, CR { left: inp.left + 10.0, top: inp.top, right: inp.right - 8.0, bottom: inp.bottom }, ink(if report_text.is_empty() { 0.48 } else { 0.94 }));
                let sub_r = CR { left: inp.right + 8.0, top: inp.top, right: inp.right + 118.0, bottom: inp.bottom };
                c.fill(sub_r, 8.0, acc);
                c.text("Save Report", &f_sm_c, sub_r, on_acc);
                hits.push((sub_r, Hit::SubmitReport(idx)));
                let dir_r = CR { left: sub_r.right + 6.0, top: inp.top, right: rbox.right - 12.0, bottom: inp.bottom };
                c.fill(dir_r, 8.0, card_bg);
                c.text("Reports Folder", &f_sm_c, dir_r, ink(0.88));
                hits.push((dir_r, Hit::OpenReportsDir));
            }
        } else {
            // --- CATEGORY GRID VIEW ---
            c.text(cur_cat.label(), &f_h1, CR { left: cx0, top: body_top, right: cx1, bottom: body_top + 30.0 }, ink(0.96));
            let list_top = body_top + 38.0;
            let vis = UI.with(|u| u.borrow().visible_indices());

            let avail_w = (cx1 - cx0).max(240.0);
            let cols = if avail_w >= 760.0 { 3 } else if avail_w >= 460.0 { 2 } else { 1 };
            let gap = 14.0;
            let card_w = (avail_w - gap * (cols - 1) as f32) / cols as f32;
            let card_h = 204.0;
            let rows = vis.len().div_ceil(cols);
            let total_h = rows as f32 * (card_h + gap);
            let view_h = (body_bot - list_top).max(60.0);
            let max_sc = (total_h - view_h).max(0.0);
            let sc = UI.with(|u| {
                let mut s = u.borrow_mut();
                s.max_scroll = max_sc;
                s.scroll_to = s.scroll_to.clamp(0.0, max_sc);
                s.scroll = s.scroll.clamp(0.0, max_sc);
                s.scroll
            });

            c.set_clip(Some(CR { left: cx0 - 2.0, top: list_top, right: cx1 + 2.0, bottom: body_bot }));
            if vis.is_empty() {
                let empty_msg = if cur_cat == Cat::Installed {
                    "No local store packages installed yet. Open Discover to install themes, icons, cursors, or widgets."
                } else {
                    "No packages match your search."
                };
                c.text(empty_msg, &f_body, CR { left: cx0 + 4.0, top: list_top + 18.0, right: cx1, bottom: list_top + 48.0 }, ink(0.60));
            }
            for (pos, &idx) in vis.iter().enumerate() {
                let it = &CATALOG[idx];
                let row = pos / cols;
                let col = pos % cols;
                let x = cx0 + col as f32 * (card_w + gap);
                let y = list_top + row as f32 * (card_h + gap) - sc;
                if y + card_h < list_top - 4.0 || y > body_bot + 4.0 {
                    continue;
                }
                let cr = CR { left: x, top: y, right: x + card_w, bottom: y + card_h };
                let hot = is_hov(&Hit::Card(idx));
                c.fill(cr, 12.0, if hot { chip_hov } else { card_bg });
                c.stroke(cr, 12.0, if hot { acc } else { border }, if hot { 1.5 } else { 1.0 });

                let pv = CR { left: cr.left + 10.0, top: cr.top + 10.0, right: cr.right - 10.0, bottom: cr.top + 114.0 };
                draw_item_preview(c, it, pv, dark, &f_h2, &f_sm, &f_glyph);

                c.text(it.name, &f_btn, CR { left: cr.left + 12.0, top: cr.top + 122.0, right: cr.right - 12.0, bottom: cr.top + 142.0 }, ink(0.95));
                c.text(it.summary, &f_sm, CR { left: cr.left + 12.0, top: cr.top + 143.0, right: cr.right - 12.0, bottom: cr.top + 163.0 }, ink(0.64));

                let inst = is_installed(it);
                let (st_lbl, st_col) = if inst {
                    ("Installed", green)
                } else if it.in_dev_online {
                    ("In Development", amber)
                } else {
                    ("Built-in", acc)
                };
                c.text(st_lbl, &f_sm, CR { left: cr.left + 12.0, top: cr.bottom - 28.0, right: cr.left + 130.0, bottom: cr.bottom - 8.0 }, st_col);
                c.text(it.cat.label(), &f_sm, CR { left: cr.right - 110.0, top: cr.bottom - 28.0, right: cr.right - 10.0, bottom: cr.bottom - 8.0 }, ink(0.50));
                if cr.bottom > list_top && cr.top < body_bot {
                    hits.push((cr, Hit::Card(idx)));
                }
            }
            c.set_clip(None);
        }

        // Bottom toast feedback bar
        if !toast.is_empty() {
            let tr = CR { left: cx0, top: h - 46.0, right: cx1, bottom: h - 12.0 };
            c.fill(tr, 9.0, Color { a: 0.16, ..acc });
            c.stroke(tr, 9.0, Color { a: 0.45, ..acc }, 1.0);
            c.text(&toast, &f_sm, CR { left: tr.left + 14.0, top: tr.top, right: tr.right - 12.0, bottom: tr.bottom }, ink(0.92));
        }

        UI.with(|u| u.borrow_mut().hits = hits);
        c.blit(hdc);
    });
    let _ = unsafe { EndPaint(hwnd, &ps) };
}

fn repaint(h: HWND) {
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

fn hit_at(h: HWND, x_px: i32, y_px: i32) -> Option<Hit> {
    let k = dpi_scale(h);
    let (x, y) = (x_px as f32 / k, y_px as f32 / k);
    UI.with(|u| {
        u.borrow()
            .hits
            .iter()
            .rev()
            .find(|(r, _)| in_rect(*r, x, y))
            .map(|(_, h)| h.clone())
    })
}

fn handle_click(h: HWND, hit: Hit) {
    match hit {
        Hit::Cat(cat) => UI.with(|u| {
            let mut s = u.borrow_mut();
            s.cat = cat;
            s.selected = None;
            s.report_open = false;
            s.scroll = 0.0;
            s.scroll_to = 0.0;
        }),
        Hit::Card(idx) => UI.with(|u| {
            let mut s = u.borrow_mut();
            s.selected = Some(idx);
            s.preview_slide = 0;
            s.report_open = false;
        }),
        Hit::Back => UI.with(|u| {
            let mut s = u.borrow_mut();
            s.selected = None;
            s.report_open = false;
        }),
        Hit::Slide(si) => UI.with(|u| u.borrow_mut().preview_slide = si),
        Hit::ToggleReport => UI.with(|u| {
            let mut s = u.borrow_mut();
            s.report_open = !s.report_open;
        }),
        Hit::ReportKind(k) => UI.with(|u| u.borrow_mut().report_kind = k),
        Hit::SubmitReport(idx) => {
            if let Some(it) = CATALOG.get(idx) {
                let (k, txt) = UI.with(|u| {
                    let s = u.borrow();
                    (s.report_kind, s.report_text.clone())
                });
                let msg = match save_bug_report(it, k, &txt) {
                    Ok(p) => format!("Issue report saved to {}", p.display()),
                    Err(e) => format!("Could not save report: {e}"),
                };
                UI.with(|u| {
                    let mut s = u.borrow_mut();
                    s.report_text.clear();
                    s.report_open = false;
                    s.toast = msg;
                });
            }
        }
        Hit::OpenReportsDir => {
            let dir = reports_dir();
            open_in_explorer(&dir);
            UI.with(|u| u.borrow_mut().toast = format!("Opened {}", dir.display()));
        }
        Hit::Install(idx) => {
            if let Some(it) = CATALOG.get(idx) {
                let msg = match install_local_pack(it) {
                    Ok(dir) => format!("Installed '{}' to {}", it.name, dir.display()),
                    Err(e) => format!("Install failed: {e}"),
                };
                UI.with(|u| u.borrow_mut().toast = msg);
            }
        }
        Hit::Apply(idx) => {
            if let Some(it) = CATALOG.get(idx) {
                let msg = apply_store_item(it);
                UI.with(|u| u.borrow_mut().toast = msg);
            }
        }
        Hit::EditDesktop(idx) => {
            if let Some(it) = CATALOG.get(idx) {
                let _ = install_local_pack(it);
                notify_shell_reload(true);
                UI.with(|u| u.borrow_mut().toast = "Opened AetherRS Desktop Studio.".into());
            }
        }
        Hit::Browse(idx) => {
            if let Some(it) = CATALOG.get(idx) {
                let dir = item_dir(it);
                open_in_explorer(&dir);
                UI.with(|u| u.borrow_mut().toast = format!("Opened {} in File Explorer.", dir.display()));
            }
        }
        Hit::Remove(idx) => {
            if let Some(it) = CATALOG.get(idx) {
                let msg = match uninstall_local_pack(it) {
                    Ok(()) => format!("Uninstalled '{}' from local store.", it.name),
                    Err(e) => format!("Uninstall failed: {e}"),
                };
                UI.with(|u| u.borrow_mut().toast = msg);
            }
        }
        Hit::BrowseRoot => {
            let dir = store_root();
            open_in_explorer(&dir);
            UI.with(|u| u.borrow_mut().toast = format!("Opened {} in File Explorer.", dir.display()));
        }
        Hit::CheckOnline => {
            UI.with(|u| {
                u.borrow_mut().toast = "Online catalog sync is currently in development. Local preview packs and manual folder browsing are available now.".into();
            });
        }
        Hit::OpenSettings => {
            let exe = crate::log::exe_dir().join("aethersettings.exe");
            let _ = std::process::Command::new(exe).arg("--page=addons").spawn();
        }
    }
    repaint(h);
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(h);
            LRESULT(0)
        }
        WM_SIZE => {
            repaint(h);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            repaint(h);
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let mi = &mut *(lp.0 as *mut MINMAXINFO);
            let k = dpi_scale(h);
            mi.ptMinTrackSize = POINT { x: (780.0 * k) as i32, y: (520.0 * k) as i32 };
            LRESULT(0)
        }
        WM_TIMER => {
            let dt = CLOCK.with(|c| c.step());
            let still = UI.with(|u| {
                let mut s = u.borrow_mut();
                let target = s.scroll_to.clamp(0.0, s.max_scroll);
                let part = aether_core::anim::part_in(0.16, dt);
                let next = s.scroll + (target - s.scroll) * part;
                if (target - next).abs() < 0.4 {
                    s.scroll = target;
                    false
                } else {
                    s.scroll = next;
                    true
                }
            });
            repaint(h);
            if !still {
                stop_scroll_anim(h);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let hit = hit_at(h, x, y);
            let changed = UI.with(|u| {
                let mut s = u.borrow_mut();
                if s.hover != hit {
                    s.hover = hit;
                    true
                } else {
                    false
                }
            });
            if changed {
                repaint(h);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            if let Some(hit) = hit_at(h, x, y) {
                handle_click(h, hit);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = -((wp.0 >> 16) as u16 as i16 as f32) / 120.0 * 96.0;
            UI.with(|u| {
                let mut s = u.borrow_mut();
                s.scroll_to = (s.scroll_to + delta).clamp(0.0, s.max_scroll);
                if !aether_core::anim::is_enabled() {
                    s.scroll = s.scroll_to;
                }
            });
            if aether_core::anim::is_enabled() {
                kick_scroll_anim(h);
            } else {
                repaint(h);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wp.0 as u32) {
                if !ch.is_control() {
                    UI.with(|u| {
                        let mut s = u.borrow_mut();
                        if s.report_open {
                            if s.report_text.chars().count() < 160 {
                                s.report_text.push(ch);
                            }
                        } else if s.query.chars().count() < 48 {
                            s.query.push(ch);
                            s.selected = None;
                            s.scroll = 0.0;
                        }
                    });
                    repaint(h);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            match wp.0 as u16 {
                0x08 => {
                    UI.with(|u| {
                        let mut s = u.borrow_mut();
                        if s.report_open {
                            s.report_text.pop();
                        } else {
                            s.query.pop();
                            s.scroll = 0.0;
                        }
                    });
                    repaint(h);
                }
                0x1B => {
                    let cleared = UI.with(|u| {
                        let mut s = u.borrow_mut();
                        if s.selected.is_some() {
                            s.selected = None;
                            true
                        } else if !s.query.is_empty() {
                            s.query.clear();
                            true
                        } else {
                            false
                        }
                    });
                    if cleared {
                        repaint(h);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let mut pt = POINT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut pt);
            let cur = if hit_at(h, pt.x, pt.y).is_some() { IDC_HAND } else { IDC_ARROW };
            if let Ok(c) = LoadCursorW(None, cur) {
                SetCursor(Some(c));
            }
            LRESULT(1)
        }
        WM_CLOSE => {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(h);
            LRESULT(0)
        }
        WM_DESTROY => {
            stop_scroll_anim(h);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

pub fn run() -> i32 {
    let mut initial_cat = Cat::Discover;
    for arg in std::env::args().skip(1) {
        if let Some(t) = arg.strip_prefix("--tab=") {
            initial_cat = match t {
                "themes" => Cat::Themes,
                "icons" => Cat::Icons,
                "cursors" => Cat::Cursors,
                "widgets" => Cat::Widgets,
                "notch" => Cat::Notch,
                "installed" => Cat::Installed,
                _ => Cat::Discover,
            };
        }
    }
    UI.with(|u| *u.borrow_mut() = StoreUi::new(initial_cat));

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hi = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hi.into(),
            lpszClassName: w!("AetherRSStoreWnd"),
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let sw = GetSystemMetrics(SM_CXSCREEN).max(960);
        let sh = GetSystemMetrics(SM_CYSCREEN).max(640);
        let ww = 1100.min(sw - 64);
        let wh = 720.min(sh - 80);
        let wx = ((sw - ww) / 2).max(20);
        let wy = ((sh - wh) / 2).max(20);

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("AetherRSStoreWnd"),
            w!("AetherRS Store (Preview)"),
            WS_OVERLAPPEDWINDOW,
            wx,
            wy,
            ww,
            wh,
            None,
            None,
            Some(hi.into()),
            None,
        ) else {
            return 1;
        };
        let dark = app_frame::want_dark();
        app_frame::apply_frame(hwnd, dark, false);
        // Load embedded HD multi-size aetherstore.ico (with procedural RGBA fallback)
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, HICON, ICON_BIG, ICON_SMALL, WM_SETICON};
        let big = LoadImageW(Some(hi.into()), PCWSTR(1 as *const u16), IMAGE_ICON, 32, 32, LR_SHARED)
            .ok()
            .map(|h| HICON(h.0))
            .or_else(|| make_store_icon(32));
        let sm = LoadImageW(Some(hi.into()), PCWSTR(1 as *const u16), IMAGE_ICON, 16, 16, LR_SHARED)
            .ok()
            .map(|h| HICON(h.0))
            .or_else(|| make_store_icon(16));
        if let Some(ico) = big {
            let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(ico.0 as isize)));
        }
        if let Some(ico) = sm {
            let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(ico.0 as isize)));
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = InvalidateRect(Some(hwnd), None, false);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    0
}
