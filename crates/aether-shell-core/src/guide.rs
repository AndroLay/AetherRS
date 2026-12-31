//! The guide of every app: what it is for, how it is done, its shortcuts, and what to do when something is wrong. This
//! is the only place with these texts: F1 shows them in the app, Settings > Guide lists them, and `docs/GUIDE.md` is
//! written from them with `aether guide`. Nothing is loaded before somebody asks.

use aether_core::uia::{Item, Role};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};

use crate::lang::tr;
use crate::wide::{pcw, to_wide_z};

pub struct Guide {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: char,
    pub what: &'static str,
    /// At most four steps: that is also the introduction for somebody new.
    pub how: &'static [&'static str],
    pub keys: &'static [(&'static str, &'static str)],
    pub trouble: &'static str,
}

pub const ALL: &[Guide] = &[
    Guide {
        id: "settings",
        name: "Settings",
        icon: '\u{E713}',
        what: "Everything about AetherRS, and the settings of Windows people need most.",
        how: &[
            "Type a word in the search box. It finds every setting, also those of Windows.",
            "A page shows what is needed most. The rest is under More settings.",
            "Changes are used at once. Reset this page brings the usual values back.",
        ],
        keys: &[("Ctrl+F", "Search"), ("Ctrl+Tab", "Next page"), ("Esc", "Back")],
        trouble: "Back up settings on Home before you try a lot. Restore from backup brings everything back.",
    },
    Guide {
        id: "files",
        name: "File Explorer",
        icon: '\u{E8B7}',
        what: "Find, open, copy, and tidy up files and folders, with several folders open in tabs.",
        how: &[
            "Open a folder with a double click. The arrows at the top go back.",
            "Drag a file to another folder, or copy it with Ctrl+C and paste it with Ctrl+V.",
            "Right-click a file for everything you can do with it, also giving it a colored tag.",
            "Files you delete go to the Recycle Bin. From there they can come back.",
        ],
        keys: &[("Ctrl+T", "New tab"), ("Ctrl+F", "Search"), ("Ctrl+L", "Type an address"), ("Ctrl+Shift+N", "New folder"), ("F2", "Rename"), ("Ctrl+Z", "Undo")],
        trouble: "A file that can't be deleted or moved is open in another app. Close that app and try again.",
    },
    Guide {
        id: "taskmgr",
        name: "Task Manager",
        icon: '\u{E9D9}',
        what: "Shows what is running and what makes the PC slow, and ends apps that no longer react.",
        how: &[
            "The heads of the columns sort the list. Click Memory or CPU to see the largest first.",
            "To end an app that hangs, click it and choose End task. What was not saved in it is lost.",
            "Startup apps shows what starts with Windows. Turn off what you don't need right away.",
        ],
        keys: &[("Ctrl+Shift+Esc", "Open Task Manager"), ("Del", "End task"), ("Esc", "Clear the search")],
        trouble: "Some programs belong to Windows and can't be ended. That is on purpose.",
    },
    Guide {
        id: "notepad",
        name: "Notepad",
        icon: '\u{E70F}',
        what: "Write notes and texts in tabs. Nothing is lost when you close it, even without saving.",
        how: &[
            "Just start to type. Your notes are there again the next time.",
            "To keep a text as a file, choose Save in the menu File.",
            "Signs such as # or ** make headings and bold text in Markdown files.",
        ],
        keys: &[("Ctrl+N", "New tab"), ("Ctrl+S", "Save"), ("Ctrl+F", "Find"), ("Ctrl+H", "Replace"), ("Ctrl+K", "Find a command")],
        trouble: "Deleted something by mistake? Ctrl+Z takes it back, step by step.",
    },
    Guide {
        id: "photos",
        name: "Photos",
        icon: '\u{EB9F}',
        what: "Look at pictures, turn and crop them, and print them.",
        how: &[
            "Open a picture from File Explorer. The arrow keys show the others in its folder.",
            "The mouse wheel makes the picture larger or smaller.",
            "Crop with Ctrl+K. Edit opens the picture in the app you use for drawing and colors.",
        ],
        keys: &[("F11", "Full screen"), ("F5", "Slideshow"), ("Ctrl+R", "Rotate"), ("Ctrl+K", "Crop"), ("Ctrl+P", "Print"), ("Del", "To the Recycle Bin")],
        trouble: "A picture that doesn't open may be damaged, or of a kind Windows needs an extra part for.",
    },
    Guide {
        id: "media",
        name: "Media Player",
        icon: '\u{E768}',
        what: "Plays music and videos, one after the other.",
        how: &[
            "Drag files or a folder onto the window, or open them with Ctrl+O.",
            "Right-click the video for subtitles, speed, and sound.",
            "The small player stays above other windows while you work.",
        ],
        keys: &[("Space", "Play or pause"), ("F", "Full screen"), ("M", "Mute"), ("Ctrl+M", "Small player"), ("Ctrl+O", "Open")],
        trouble: "No sound? Look at the volume here, on the taskbar, and in the Volume Mixer.",
    },
    Guide {
        id: "calc",
        name: "Calculator",
        icon: '\u{E8EF}',
        what: "Calculates, draws graphs, and converts money, lengths, weights, and more.",
        how: &[
            "Use the buttons or type on the keyboard.",
            "The menu at the top left has the other kinds: scientific, graphs, dates, and converters.",
            "The history keeps what you calculated. Click a line to use it again.",
        ],
        keys: &[("Enter", "Result"), ("Esc", "Clear everything"), ("Ctrl+H", "History"), ("Ctrl+C", "Copy")],
        trouble: "Exchange rates come from the internet. Without it the last known ones are used.",
    },
    Guide {
        id: "clock",
        name: "Clock",
        icon: '\u{E916}',
        what: "Alarms, timers, a stopwatch, the time in other cities, and focus sessions.",
        how: &[
            "Choose on the left what you need.",
            "Click a time to change it, then turn it on.",
            "Alarms also ring while the window is closed, but not while the PC is off.",
        ],
        keys: &[("Space", "Start or stop"), ("L", "Lap of the stopwatch"), ("Esc", "Stop the ringing")],
        trouble: "An alarm that stayed silent: look whether the PC was asleep and whether the sound is on.",
    },
    Guide {
        id: "snip",
        name: "Snipping Tool",
        icon: '\u{E8C6}',
        what: "Takes a picture of the screen, or a part of it, and copies text out of pictures.",
        how: &[
            "Press Win+Shift+S anywhere and drag over what you want to have.",
            "Draw on the picture, then copy or save it.",
            "Text in the picture can be selected and copied.",
        ],
        keys: &[("Win+Shift+S", "New picture"), ("Ctrl+C", "Copy"), ("Ctrl+Z", "Undo"), ("Ctrl+T", "Text in the picture")],
        trouble: "Some videos and banking apps stay black in pictures. Their makers want that.",
    },
    Guide {
        id: "recorder",
        name: "Sound Recorder",
        icon: '\u{E720}',
        what: "Records your voice, or what the PC plays.",
        how: &[
            "The red button starts and stops a recording. It is saved by itself.",
            "Your recordings are on the left. Right-click one to rename or delete it.",
        ],
        keys: &[("Ctrl+R", "Record or stop"), ("Space", "Play or pause"), ("F2", "Rename"), ("Del", "To the Recycle Bin")],
        trouble: "Nothing to hear? Allow the microphone in Settings, on the page Privacy.",
    },
    Guide {
        id: "camera",
        name: "Camera",
        icon: '\u{E722}',
        what: "Takes photos and videos with the camera of the PC.",
        how: &[
            "The round button takes the picture. Above it you choose photo or video.",
            "Your pictures are in the folder Pictures, under Camera Roll.",
        ],
        keys: &[("Enter", "Take a photo, or start and stop a video"), ("Up", "Photo or video")],
        trouble: "A black picture: another app may use the camera, its cover may be closed, or it is turned off in Privacy.",
    },
    Guide {
        id: "volmixer",
        name: "Volume Mixer",
        icon: '\u{E767}',
        what: "Makes one app louder or quieter than the others.",
        how: &["Drag the bar beside an app. The icon turns its sound off and on.", "An app only appears after it has played something."],
        keys: &[],
        trouble: "No sound at all? Look whether the right speaker or headphones are chosen in Settings, on the page Display & sound.",
    },
    Guide {
        id: "cleanup",
        name: "Disk Cleanup",
        icon: '\u{E74D}',
        what: "Shows what fills the disk and removes what is no longer needed.",
        how: &[
            "It looks first. Nothing is deleted before you agree.",
            "Take the check mark off anything you want to keep, then choose Clean up.",
            "The other tabs show what fills the disk and how large each app is.",
        ],
        keys: &[("F5", "Look again"), ("Esc", "Cancel")],
        trouble: "Cleaned files are gone and not in the Recycle Bin. When you are not sure, leave the check mark off.",
    },
    Guide {
        id: "search",
        name: "Fast File Search",
        icon: '\u{E721}',
        what: "Finds a file on the whole PC by a part of its name, while you type.",
        how: &["Type a part of the name.", "Use the filters for the kind, the size, or the date.", "Enter opens the file. Right-click it to see its folder."],
        keys: &[("Win+Shift+F", "Open Fast File Search"), ("Enter", "Open"), ("Ctrl+Shift+C", "Copy where it is")],
        trouble: "A new file is missing? Choose Re-index and wait a moment.",
    },
    Guide {
        id: "tools",
        name: "Daily Tools",
        icon: '\u{E90F}',
        what: "Read and join PDF files, scan paper, keep copies of your files, and make or read QR codes.",
        how: &[
            "Choose on the left what you want to do.",
            "Backup copies the folders you choose to another drive. Your files stay as they are.",
            "Read text takes the words out of a scanned page.",
        ],
        keys: &[("Left", "Page before"), ("Right", "Next page"), ("Ctrl+Plus", "Larger")],
        trouble: "A scanner that isn't found: turn it on, connect it, and choose Look again.",
    },
    Guide {
        id: "admin",
        name: "System Tools",
        icon: '\u{E912}',
        what: "Services, events, drivers, and the registry, for those who know what they are looking for.",
        how: &[
            "Devices & drivers shows what doesn't work yet and looks for a driver.",
            "Windows asks for your permission before something important is changed.",
        ],
        keys: &[],
        trouble: "Change nothing here you are not sure about. A restore point made before brings the PC back.",
    },
    Guide {
        id: "registry",
        name: "Registry Editor",
        icon: '\u{E74C}',
        what: "Changes the settings deep inside Windows. Only for those who know what a value does.",
        how: &["Choose a key on the left and a value on the right.", "Export a key before you change it. Opening that file brings it back."],
        keys: &[("Ctrl+F", "Find"), ("F3", "Find the next one"), ("F2", "Rename"), ("Ctrl+Z", "Undo")],
        trouble: "Undo takes your last changes back as long as the window is open.",
    },
];

pub fn find(id: &str) -> Option<&'static Guide> {
    ALL.iter().find(|g| g.id == id)
}

/// One step in the interactive multi-slide spotlight guided tour.
#[derive(Clone)]
struct TourSlide {
    badge: String,
    title: String,
    body: String,
    keys: Vec<(String, String)>,
    /// Normalized highlight region `(l, t, r, b)` inside the owner window (`0.0..1.0`).
    spot: (f32, f32, f32, f32),
}

fn build_slides(g: &Guide, custom_title: Option<&str>, custom_about: Option<&str>) -> Vec<TourSlide> {
    let mut slides = Vec::new();
    let app_name = custom_title.map(|s| tr(s).into_owned()).unwrap_or_else(|| tr(g.name).into_owned());
    let intro = custom_about.map(|s| tr(s).into_owned()).unwrap_or_else(|| tr(g.what).into_owned());
    // Slide 1: Overview highlighting the top navigation / header area.
    slides.push(TourSlide {
        badge: format!("{} · {}", app_name, tr("Overview")),
        title: format!("{} {}", tr("Welcome to"), app_name),
        body: intro,
        keys: Vec::new(),
        spot: (0.02, 0.02, 0.98, 0.14),
    });
    // Step slides: highlight distinct interactive zones (Sidebar/Search -> Main Controls -> Actions).
    let zones: [(f32, f32, f32, f32); 4] = [
        (0.02, 0.14, 0.28, 0.94),
        (0.28, 0.14, 0.97, 0.56),
        (0.28, 0.52, 0.97, 0.94),
        (0.04, 0.16, 0.96, 0.92),
    ];
    for (idx, step) in g.how.iter().enumerate() {
        slides.push(TourSlide {
            badge: format!("{} {}", tr("Tip"), idx + 1),
            title: format!("{} — {}", app_name, tr("How it works")),
            body: tr(step).into_owned(),
            keys: Vec::new(),
            spot: zones[idx % zones.len()],
        });
    }
    // Shortcuts & troubleshooting slide highlighting bottom/workspace area.
    let mut keys: Vec<(String, String)> = g.keys.iter().map(|(k, w)| ((*k).to_string(), tr(w).into_owned())).collect();
    if keys.len() > 6 {
        keys.truncate(6);
    }
    slides.push(TourSlide {
        badge: tr("Shortcuts & help").into_owned(),
        title: tr("If something goes wrong").into_owned(),
        body: tr(g.trouble).into_owned(),
        keys,
        spot: (0.08, 0.20, 0.92, 0.86),
    });
    slides
}

struct TourState {
    slides: Vec<TourSlide>,
    idx: usize,
    more: bool,
    hover: i32, // -1 none, 1 prev, 2 next, 3 close, 4 more, 100.. dot
    hits: Vec<(aether_core::canvas::Rect, i32)>,
}

thread_local! {
    static TOUR: std::cell::RefCell<Option<TourState>> = const { std::cell::RefCell::new(None) };
    static TOUR_HWND: std::cell::Cell<HWND> = const { std::cell::Cell::new(HWND(std::ptr::null_mut())) };
}

/// Shows the interactive theme-aware multi-slide spotlight guide over `owner`.
pub fn show(owner: HWND, id: &str) {
    if let Some(g) = find(id) {
        let slides = build_slides(g, None, None);
        open_tour(owner, slides, id != "settings");
    }
}

/// Interactive guide for a specific Settings page with spotlight highlights.
pub fn show_page(owner: HWND, title: &str, about: &str) {
    let Some(g) = find("settings") else { return };
    let slides = build_slides(g, Some(title), Some(about));
    open_tour(owner, slides, false);
}

fn open_tour(owner: HWND, slides: Vec<TourSlide>, more: bool) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetWindowRect, LoadCursorW, RegisterClassExW, SetForegroundWindow, SetLayeredWindowAttributes,
        SetWindowPos, IDC_ARROW, LWA_ALPHA, SWP_SHOWWINDOW, WINDOW_EX_STYLE, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_POPUP,
    };
    let old = TOUR_HWND.with(|c| c.replace(HWND(std::ptr::null_mut())));
    if !old.0.is_null() {
        let _ = unsafe { DestroyWindow(old) };
    }
    if slides.is_empty() {
        return;
    }
    let mut rc = RECT { left: 140, top: 100, right: 1020, bottom: 700 };
    if !owner.0.is_null() {
        let _ = unsafe { GetWindowRect(owner, &mut rc) };
    }
    let w = (rc.right - rc.left).max(460);
    let h = (rc.bottom - rc.top).max(340);

    static ONCE: std::sync::Once = std::sync::Once::new();
    let cls = w!("AetherRSInteractiveGuide");
    ONCE.call_once(|| unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(tour_proc),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: cls,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);
    });

    TOUR.with(|t| {
        *t.borrow_mut() = Some(TourState { slides, idx: 0, more, hover: -1, hits: Vec::new() });
    });

    let ex = WINDOW_EX_STYLE(WS_EX_LAYERED.0 | WS_EX_TOOLWINDOW.0);
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(ex, cls, w!("AetherRS Guide"), WS_POPUP, rc.left, rc.top, w, h, if owner.0.is_null() { None } else { Some(owner) }, None, None, None)
    }) else {
        return;
    };
    TOUR_HWND.with(|c| c.set(hwnd));
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, windows::Win32::Foundation::COLORREF(0), 244, LWA_ALPHA);
        let _ = SetWindowPos(hwnd, None, rc.left, rc.top, w, h, SWP_SHOWWINDOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn tour_is_dark() -> bool {
    if let Some(dark) = aether_core::contrast::dark() {
        return dark;
    }
    let st = crate::ini::IniStore::new();
    match st.get("shell", "theme").as_deref() {
        Some("light") => false,
        Some("dark") => true,
        _ => crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme").unwrap_or(0) == 0,
    }
}

fn tour_paint(h: HWND) {
    use aether_core::canvas::{accent, Canvas, Color, Font, Rect as CR};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(h, &mut ps) };
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let dpi = unsafe { GetDpiForWindow(h) }.max(96) as f32;
    let k = (dpi / 96.0).max(0.75);
    let (w, ht) = (rc.right as f32 / k, rc.bottom as f32 / k);

    let snap = TOUR.with(|t| {
        let b = t.borrow();
        let st = b.as_ref()?;
        Some((st.slides.get(st.idx)?.clone(), st.idx, st.slides.len(), st.more, st.hover))
    });

    if let Some((slide, idx, total, more, hover)) = snap {
        let dark = tour_is_dark();
        let acc = accent(dark);
        let on_acc = if 0.299 * acc.r + 0.587 * acc.g + 0.114 * acc.b > 0.62 {
            Color { r: 0.06, g: 0.07, b: 0.10, a: 1.0 }
        } else {
            Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }
        };
        let mut hits: Vec<(CR, i32)> = Vec::new();
        let _ = Canvas::with_cached(rc.right, rc.bottom, k, |c| {
            // Subtle themed backdrop veil with clear spotlight highlight region.
            let scrim = if dark {
                Color { r: 0.06, g: 0.07, b: 0.10, a: 1.0 }
            } else {
                Color { r: 0.90, g: 0.92, b: 0.96, a: 1.0 }
            };
            c.clear(scrim);

            // Highlighted spotlight zone (Part H2: keep completely clear of Settings header/breadcrumb 0..76 DIP).
            let safe_top = 78.0f32.min((ht - 120.0).max(16.0));
            let sp = CR {
                left: (w * slide.spot.0).clamp(14.0, (w - 96.0).max(14.0)),
                top: (ht * slide.spot.1).clamp(safe_top, (ht - 96.0).max(safe_top)),
                right: (w * slide.spot.2).clamp(110.0, (w - 14.0).max(110.0)),
                bottom: (ht * slide.spot.3).clamp(safe_top + 72.0, (ht - 16.0).max(safe_top + 72.0)),
            };
            let spot_fill = if dark {
                Color { r: 0.14, g: 0.16, b: 0.22, a: 0.85 }
            } else {
                Color { r: 1.0, g: 1.0, b: 1.0, a: 0.92 }
            };
            c.fill(sp, 14.0, spot_fill);
            c.stroke(CR { left: sp.left - 3.0, top: sp.top - 3.0, right: sp.right + 3.0, bottom: sp.bottom + 3.0 }, 17.0, Color { a: 0.28, ..acc }, 4.0);
            c.stroke(sp, 14.0, acc, 2.2);

            // Smart non-overlapping card placement: prefer free space outside spotlight AND strictly below header/breadcrumb.
            let cw = 400.0f32.min((w - 36.0).max(280.0));
            let ch = (232.0f32 + if slide.keys.is_empty() { 0.0f32 } else { 54.0f32 }).min((ht - safe_top - 16.0).max(196.0));
            let cx = if w - sp.right >= cw + 20.0 {
                sp.right + 16.0
            } else if sp.left >= cw + 20.0 {
                sp.left - cw - 16.0
            } else {
                ((w - cw) * 0.5).max(16.0)
            };
            let cy = if ht - sp.bottom >= ch + 20.0 {
                (sp.bottom + 14.0).max(safe_top)
            } else if sp.top - safe_top >= ch + 18.0 {
                (sp.top - ch - 14.0).max(safe_top)
            } else {
                ((ht - ch) * 0.5).clamp(safe_top, (ht - ch - 14.0).max(safe_top))
            };
            let card = CR { left: cx, top: cy, right: cx + cw, bottom: cy + ch };

            let card_bg = if dark {
                Color { r: 0.115, g: 0.125, b: 0.155, a: 1.0 }
            } else {
                Color { r: 0.995, g: 0.997, b: 1.0, a: 1.0 }
            };
            let ink = |a: f32| if dark { Color { r: 1.0, g: 1.0, b: 1.0, a } } else { Color { r: 0.08, g: 0.10, b: 0.15, a } };
            let chip = if dark { Color { r: 0.19, g: 0.21, b: 0.26, a: 1.0 } } else { Color { r: 0.92, g: 0.93, b: 0.96, a: 1.0 } };
            let chip_h = if dark { Color { r: 0.26, g: 0.29, b: 0.35, a: 1.0 } } else { Color { r: 0.85, g: 0.87, b: 0.92, a: 1.0 } };

            c.fill(card, 16.0, card_bg);
            c.stroke(card, 16.0, Color { a: 0.65, ..acc }, 1.4);

            let f_badge = Font::new("Segoe UI Variable Text", 11.0, 600, true, k);
            let f_title = Font::new("Segoe UI Variable Display", 17.0, 600, true, k);
            let f_body = Font::new("Segoe UI Variable Text", 12.5, 400, false, k);
            let f_btn = Font::new("Segoe UI Variable Text", 12.0, 600, true, k);
            let f_sm = Font::new("Segoe UI Variable Text", 11.0, 600, true, k);

            // Header badge + step counter + Close X
            let b_w = c.text_w(&slide.badge, &f_badge) + 18.0;
            let br = CR { left: card.left + 18.0, top: card.top + 16.0, right: (card.left + 18.0 + b_w).min(card.right - 90.0), bottom: card.top + 38.0 };
            c.fill(br, 10.0, Color { a: 0.18, ..acc });
            c.text(&slide.badge, &f_badge, CR { left: br.left + 9.0, top: br.top, right: br.right - 4.0, bottom: br.bottom }, acc);

            let step_s = format!("{}/{}", idx + 1, total);
            c.text(&step_s, &f_sm, CR { left: card.right - 76.0, top: card.top + 16.0, right: card.right - 44.0, bottom: card.top + 38.0 }, ink(0.55));

            let x_r = CR { left: card.right - 40.0, top: card.top + 14.0, right: card.right - 14.0, bottom: card.top + 40.0 };
            c.fill(x_r, 8.0, if hover == 3 { chip_h } else { chip });
            c.text("\u{00D7}", &f_title, CR { left: x_r.left + 8.0, top: x_r.top - 1.0, right: x_r.right, bottom: x_r.bottom }, ink(0.85));
            hits.push((x_r, 3));

            // Title & wrapped body text
            c.text(&slide.title, &f_title, CR { left: card.left + 18.0, top: card.top + 48.0, right: card.right - 18.0, bottom: card.top + 74.0 }, ink(0.96));
            let mut body_y = card.top + 80.0;
            let max_chars = ((cw - 36.0) / 6.8).max(28.0) as usize;
            let mut line = String::new();
            let mut lines = Vec::new();
            for word in slide.body.split_whitespace() {
                if !line.is_empty() && line.len() + 1 + word.len() > max_chars {
                    lines.push(std::mem::take(&mut line));
                }
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(word);
            }
            if !line.is_empty() {
                lines.push(line);
            }
            for ln in lines.iter().take(4) {
                c.text(ln, &f_body, CR { left: card.left + 18.0, top: body_y, right: card.right - 18.0, bottom: body_y + 20.0 }, ink(0.80));
                body_y += 20.0;
            }

            // Keyboard shortcut badges (on the shortcuts slide)
            if !slide.keys.is_empty() {
                let mut kx = card.left + 18.0;
                let ky = body_y + 8.0;
                for (key, desc) in slide.keys.iter().take(3) {
                    let lbl = format!("{key} · {desc}");
                    let kw = (c.text_w(&lbl, &f_sm) + 16.0).min(cw - 36.0);
                    if kx + kw > card.right - 16.0 {
                        break;
                    }
                    let kr = CR { left: kx, top: ky, right: kx + kw, bottom: ky + 24.0 };
                    c.fill(kr, 7.0, chip);
                    c.text(&lbl, &f_sm, CR { left: kr.left + 8.0, top: kr.top, right: kr.right - 4.0, bottom: kr.bottom }, ink(0.88));
                    kx = kr.right + 6.0;
                }
            }

            // Bottom slide pagination dots + Back / Next buttons
            let foot_y = card.bottom - 48.0;
            let mut dx = card.left + 18.0;
            for i in 0..total {
                let active = i == idx;
                let dw = if active { 20.0 } else { 8.0 };
                let dr = CR { left: dx, top: foot_y + 12.0, right: dx + dw, bottom: foot_y + 20.0 };
                c.fill(dr, 4.0, if active { acc } else { ink(0.28) });
                hits.push((CR { left: dr.left - 3.0, top: dr.top - 6.0, right: dr.right + 3.0, bottom: dr.bottom + 6.0 }, 100 + i as i32));
                dx += dw + 6.0;
            }

            let next_lbl = if idx + 1 < total { tr("Next \u{2192}") } else { tr("Got it") };
            let nw = c.text_w(&next_lbl, &f_btn) + 28.0;
            let next_r = CR { left: card.right - 18.0 - nw, top: foot_y + 2.0, right: card.right - 18.0, bottom: foot_y + 34.0 };
            c.fill(next_r, 8.0, Color { a: if hover == 2 { 0.88 } else { 1.0 }, ..acc });
            c.text(&next_lbl, &f_btn, CR { left: next_r.left + 14.0, top: next_r.top, right: next_r.right, bottom: next_r.bottom }, on_acc);
            hits.push((next_r, 2));

            if idx > 0 {
                let prev_lbl = tr("\u{2190} Back");
                let pw = c.text_w(&prev_lbl, &f_btn) + 24.0;
                let prev_r = CR { left: next_r.left - 8.0 - pw, top: foot_y + 2.0, right: next_r.left - 8.0, bottom: foot_y + 34.0 };
                c.fill(prev_r, 8.0, if hover == 1 { chip_h } else { chip });
                c.text(&prev_lbl, &f_btn, CR { left: prev_r.left + 12.0, top: prev_r.top, right: prev_r.right, bottom: prev_r.bottom }, ink(0.90));
                hits.push((prev_r, 1));
            } else if more {
                let more_lbl = tr("Full guide");
                let mw = c.text_w(&more_lbl, &f_sm) + 20.0;
                let more_r = CR { left: next_r.left - 8.0 - mw, top: foot_y + 2.0, right: next_r.left - 8.0, bottom: foot_y + 34.0 };
                c.fill(more_r, 8.0, if hover == 4 { chip_h } else { chip });
                c.text(&more_lbl, &f_sm, CR { left: more_r.left + 10.0, top: more_r.top, right: more_r.right, bottom: more_r.bottom }, ink(0.84));
                hits.push((more_r, 4));
            }
            c.blit_items(hdc, 0.0, || {
                let one = |(r, id): &(CR, i32)| {
                    let at = [r.left, r.top, r.right, r.bottom];
                    match *id {
                        1 => Item::new(1, Role::Button, at).called("Back"),
                        2 => Item::new(2, Role::Button, at).called(if idx + 1 < total { "Next" } else { "Got it" }),
                        3 => Item::new(3, Role::Button, at).called("Close"),
                        d if d >= 100 => Item { name: format!("{}/{total}", d - 99), ..Item::new(d, Role::Choice(d as usize == 100 + idx), at) },
                        id => Item::new(id, Role::Button, at),
                    }
                };
                hits.iter().map(one).collect()
            });
        });
        TOUR.with(|t| {
            if let Some(st) = t.borrow_mut().as_mut() {
                st.hits = hits;
            }
        });
    }
    let _ = unsafe { EndPaint(h, &ps) };
}

unsafe extern "system" fn tour_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use windows::Win32::Graphics::Gdi::InvalidateRect;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, DestroyWindow, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_PAINT,
    };
    let hit_at = |x_px: i32, y_px: i32| -> i32 {
        let k = (GetDpiForWindow(h).max(96) as f32 / 96.0).max(0.75);
        let (x, y) = (x_px as f32 / k, y_px as f32 / k);
        TOUR.with(|t| {
            t.borrow()
                .as_ref()
                .and_then(|st| st.hits.iter().rev().find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|(_, id)| *id))
                .unwrap_or(-1)
        })
    };
    let step = |delta: isize| {
        let close = TOUR.with(|t| {
            let mut b = t.borrow_mut();
            let Some(st) = b.as_mut() else { return true };
            if delta > 0 && st.idx + 1 >= st.slides.len() {
                return true;
            }
            let next = (st.idx as isize + delta).clamp(0, st.slides.len().saturating_sub(1) as isize) as usize;
            st.idx = next;
            false
        });
        if close {
            let _ = DestroyWindow(h);
        } else {
            let _ = InvalidateRect(Some(h), None, false);
        }
    };
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            tour_paint(h);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let hit = hit_at(x, y);
            let changed = TOUR.with(|t| {
                let mut b = t.borrow_mut();
                if let Some(st) = b.as_mut() {
                    if st.hover != hit {
                        st.hover = hit;
                        return true;
                    }
                }
                false
            });
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            match hit_at(x, y) {
                1 => step(-1),
                2 => step(1),
                3 => {
                    let _ = DestroyWindow(h);
                }
                4 => {
                    let _ = DestroyWindow(h);
                    let exe = aether_core::ini::install_dir().join("aethersettings.exe");
                    aether_core::proc::run(Some(HWND::default()), &exe, &["--page=guide"]);
                }
                d if d >= 100 => {
                    TOUR.with(|t| {
                        if let Some(st) = t.borrow_mut().as_mut() {
                            st.idx = ((d - 100) as usize).min(st.slides.len().saturating_sub(1));
                        }
                    });
                    let _ = InvalidateRect(Some(h), None, false);
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => match wp.0 as u16 {
            0x1B => {
                let _ = DestroyWindow(h);
                return LRESULT(0);
            }
            0x27 | 0x20 | 0x0D => {
                step(1);
                return LRESULT(0);
            }
            0x25 => {
                step(-1);
                return LRESULT(0);
            }
            _ => {}
        },
        WM_NCDESTROY => {
            TOUR.with(|t| *t.borrow_mut() = None);
            TOUR_HWND.with(|c| {
                if c.get() == h {
                    c.set(HWND(std::ptr::null_mut()));
                }
            });
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

// ---------------------------------------------------------------- F1 in every app

/// In the menu of the title bar. The low four bits belong to Windows.
const SC_GUIDE: usize = 0xA910;
const SUBCLASS: usize = 0xA9;

/// F1 opens the interactive spotlight guide `id` in this window, and so does "Help" in the title-bar menu.
/// Never injects intrusive floating Win32 `?` child buttons or white balloon tooltips over app UI.
pub fn on(h: HWND, id: &'static str) {
    use windows::Win32::UI::Shell::SetWindowSubclass;
    use windows::Win32::UI::WindowsAndMessaging::{AppendMenuW, GetSystemMenu, MF_SEPARATOR, MF_STRING};
    let Some(at) = ALL.iter().position(|g| g.id == id) else { return };
    let label = to_wide_z(&format!("{}\tF1", tr("Help")));
    // SAFETY: our own window, on its own thread; the procedure lives as long as the program.
    unsafe {
        if !SetWindowSubclass(h, Some(proc), SUBCLASS, at).as_bool() {
            return;
        }
        let m = GetSystemMenu(h, false);
        if !m.is_invalid() {
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(m, MF_STRING, SC_GUIDE, pcw(&label));
        }
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _: usize, at: usize) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_F1, VK_MENU, VK_SHIFT};
    use windows::Win32::UI::Shell::DefSubclassProc;
    use windows::Win32::UI::WindowsAndMessaging::{WM_COMMAND, WM_HELP, WM_KEYDOWN, WM_SYSCOMMAND};
    let id = ALL.get(at).map_or("", |g| g.id);
    match m {
        WM_KEYDOWN if wp.0 == VK_F1.0 as usize && lp.0 & (1 << 30) == 0 => {
            if unsafe { [VK_CONTROL, VK_MENU, VK_SHIFT].iter().all(|k| GetKeyState(k.0 as i32) >= 0) } {
                show(h, id);
                return LRESULT(0);
            }
        }
        WM_HELP => {
            show(h, id);
            return LRESULT(1);
        }
        WM_SYSCOMMAND if wp.0 & 0xFFF0 == SC_GUIDE => {
            show(h, id);
            return LRESULT(0);
        }
        WM_COMMAND if (wp.0 & 0xFFFF) == SC_GUIDE => {
            show(h, id);
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefSubclassProc(h, m, wp, lp) }
}

/// `docs/GUIDE.md`.
pub fn markdown() -> String {
    let mut o = String::from("# Guide\n\nWhat each app of AetherRS is for and how it is used. In the apps themselves **F1** shows the same.\n\n<!-- Written by `aether guide`. Change crates/aether-shell-core/src/guide.rs, not this file. -->\n");
    o.push_str("\n## Three ways to use AetherRS\n\n| | What it does |\n|---|---|\n| **AetherRS only** | Replaces the Windows desktop. Uses the least memory. |\n| **Side by side** | AetherRS and the Windows desktop run together. |\n| **Apps only** | The Windows desktop and taskbar stay; you use the apps of AetherRS. |\n\nChoose one in Settings > Home. *Switch to Windows*, on the same page, brings the Windows desktop back, for now or from now on.\n");
    for g in ALL {
        o.push_str(&format!("\n## {}\n\n{}\n\n", g.name, g.what));
        for (n, h) in g.how.iter().enumerate() {
            o.push_str(&format!("{}. {h}\n", n + 1));
        }
        if !g.keys.is_empty() {
            o.push_str("\n| Keys | |\n|---|---|\n");
            for (k, w) in g.keys {
                o.push_str(&format!("| `{k}` | {w} |\n"));
            }
        }
        o.push_str(&format!("\n**If something goes wrong:** {}\n", g.trouble));
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guides_are_short_and_the_document_is_current() {
        for g in ALL {
            assert!((1..=4).contains(&g.how.len()) && !g.trouble.is_empty(), "{}", g.id);
            assert_eq!(ALL.iter().filter(|x| x.id == g.id).count(), 1);
        }
        assert_eq!(include_str!("../../../docs/GUIDE.md").replace('\r', ""), markdown(), "run: aether guide > docs/GUIDE.md");
    }
}
