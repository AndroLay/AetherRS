//! The guide of every app: what it is for, how it is done, its shortcuts, and what to do when something is wrong. This
//! is the only place with these texts: F1 shows them in the app, Settings > Guide lists them, and `docs/GUIDE.md` is
//! written from them with `aether guide`. Nothing is loaded before somebody asks.

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Controls::{
    TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDCBF_CLOSE_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_POSITION_RELATIVE_TO_WINDOW,
    TDF_SIZE_TO_CONTENT, TDF_USE_COMMAND_LINKS_NO_ICON,
};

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

/// The text of the window under its headline.
fn text(g: &Guide) -> String {
    let mut o = format!("{}\n", tr(g.what));
    for (n, h) in g.how.iter().enumerate() {
        o.push_str(&format!("\n{}.  {}", n + 1, tr(h)));
    }
    if !g.keys.is_empty() {
        o.push_str(&format!("\n\n{}\n", tr("Shortcuts")));
        for (k, what) in g.keys {
            o.push_str(&format!("{k}:  {}\n", tr(what)));
        }
    } else {
        o.push('\n');
    }
    o + &format!("\n{}\n{}", tr("If something goes wrong"), tr(g.trouble))
}

/// Shows the guide of an app above its window. The app goes on meanwhile.
pub fn show(owner: HWND, id: &str) {
    if let Some(g) = find(id) {
        window(owner, &tr(g.name), &text(g), id != "settings");
    }
}

/// A page of Settings: what it is for, and what is the same on every page.
pub fn show_page(owner: HWND, title: &str, about: &str) {
    let Some(g) = find("settings") else { return };
    window(owner, &tr(title), &format!("{}.\n\n{}", tr(about).trim_end_matches('.'), text(g)), false);
}

fn window(owner: HWND, title: &str, text: &str, more: bool) {
    let (title, text) = (HSTRING::from(title), HSTRING::from(text));
    let link = HSTRING::from(format!("{}\n{}", tr("Open the whole guide"), tr("In Settings, with a search for everything")));
    let buttons = [TASKDIALOG_BUTTON { nButtonID: 100, pszButtonText: PCWSTR(link.as_ptr()) }];
    let cfg = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_USE_COMMAND_LINKS_NO_ICON | TDF_POSITION_RELATIVE_TO_WINDOW | TDF_SIZE_TO_CONTENT,
        dwCommonButtons: TDCBF_CLOSE_BUTTON,
        pszWindowTitle: w!("AetherRS"),
        pszMainInstruction: PCWSTR(title.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        cButtons: u32::from(more),
        pButtons: buttons.as_ptr(),
        ..Default::default()
    };
    let mut pressed = 0;
    // SAFETY: dynamically resolve TaskDialogIndirect (ComCtl32 v6) so unmanifested test runners also load cleanly.
    type TaskDialogIndirectFn = unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut windows::core::BOOL) -> windows::core::HRESULT;
    let ok = unsafe {
        let hmod = windows::Win32::System::LibraryLoader::LoadLibraryW(w!("comctl32.dll")).ok();
        let f: Option<TaskDialogIndirectFn> = hmod
            .and_then(|m| windows::Win32::System::LibraryLoader::GetProcAddress(m, windows::core::s!("TaskDialogIndirect")))
            .map(|p| std::mem::transmute(p));
        f.map(|func| func(&cfg, &mut pressed, std::ptr::null_mut(), std::ptr::null_mut()).is_ok()).unwrap_or(false)
    };
    if ok && pressed == 100 {
        let exe = crate::aether_settings::model::install_dir().join("aethersettings.exe");
        let _ = std::process::Command::new(exe).arg("--page=guide").spawn();
    }
}

// ---------------------------------------------------------------- F1 in every app

/// In the menu of the title bar. The low four bits belong to Windows.
const SC_GUIDE: usize = 0xA910;
const SUBCLASS: usize = 0xA9;
/// Our own message: say once that there is a guide.
const WM_HINT: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 0x3A9;
const HINT_MS: u32 = 9_000;
/// Apps whose hint was shown, with commas.
const SEEN: &str = "GuideSeen";

/// F1 opens the guide `id` in this window, and so does "Help" in the menu of its title bar. Somebody who opens the app
/// for the first time is told so, once. Also adds a visible `?` Help button on native-titlebar windows (Q34).
pub fn on(h: HWND, id: &'static str) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Shell::SetWindowSubclass;
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateWindowExW, DrawMenuBar, GetClientRect, GetMenu, GetSystemMenu, GetWindowLongW, InsertMenuItemW, PostMessageW,
        SetWindowPos, GWL_STYLE, HMENU, HWND_TOP, MENUITEMINFOW, MFT_RIGHTJUSTIFY, MFT_STRING, MF_SEPARATOR, MF_STRING, MIIM_FTYPE, MIIM_ID,
        MIIM_STRING, SWP_NOACTIVATE, WINDOW_EX_STYLE, WINDOW_STYLE, WS_CAPTION, WS_CHILD, WS_CLIPSIBLINGS, WS_VISIBLE,
    };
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
        // Always-visible Help control on native-titlebar apps (Q34):
        // - Menu-bar windows get a right-aligned `?` Help item directly in the menu bar.
        // - Native-caption windows without a menu bar (excluding custom-chrome apps) get a compact `?` button.
        let menu = GetMenu(h);
        if !menu.is_invalid() && !matches!(id, "notepad") {
            let mut q = to_wide_z("?");
            let mii = MENUITEMINFOW {
                cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE | MIIM_ID | MIIM_STRING,
                fType: MFT_STRING | MFT_RIGHTJUSTIFY,
                wID: SC_GUIDE as u32,
                dwTypeData: windows::core::PWSTR(q.as_mut_ptr()),
                ..Default::default()
            };
            let _ = InsertMenuItemW(menu, u32::MAX, true, &mii);
            let _ = DrawMenuBar(h);
        } else if menu.is_invalid()
            && !matches!(id, "settings" | "files" | "taskmgr" | "notepad")
            && (GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION.0) != 0
        {
            let dpi = GetDpiForWindow(h).max(96) as i32;
            let (bw, bh) = (24 * dpi / 96, 22 * dpi / 96);
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let (x, y) = help_btn_xy(id, rc.right - rc.left, dpi, bw);
            let cls = to_wide_z("BUTTON");
            let txt = to_wide_z("?");
            if let Ok(btn) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                pcw(&cls),
                pcw(&txt),
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_CLIPSIBLINGS.0 | 0x0000_8000), // BS_FLAT
                x,
                y,
                bw,
                bh,
                Some(h),
                Some(HMENU(SC_GUIDE as *mut _)),
                None,
                None,
            ) {
                let _ = SetWindowPos(btn, Some(HWND_TOP), x, y, bw, bh, SWP_NOACTIVATE);
            }
        }
        let _ = PostMessageW(Some(h), WM_HINT, WPARAM(0), LPARAM(0));
    }
}

fn help_btn_xy(id: &str, cw: i32, dpi: i32, bw: i32) -> (i32, i32) {
    let sc = |v: i32| v * dpi / 96;
    let right_margin = if id == "calc" { sc(96) } else { sc(6) };
    ((cw - bw - right_margin).max(sc(4)), sc(6))
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _: usize, at: usize) -> LRESULT {
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_F1, VK_MENU, VK_SHIFT};
    use windows::Win32::UI::Shell::DefSubclassProc;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetDlgItem, SetWindowPos, HWND_TOP, SWP_NOACTIVATE, WM_COMMAND, WM_HELP, WM_KEYDOWN, WM_SIZE, WM_SYSCOMMAND,
    };
    let id = ALL.get(at).map_or("", |g| g.id);
    match m {
        WM_KEYDOWN if wp.0 == VK_F1.0 as usize && lp.0 & (1 << 30) == 0 => {
            // SAFETY: only asks which keys are held.
            if unsafe { [VK_CONTROL, VK_MENU, VK_SHIFT].iter().all(|k| GetKeyState(k.0 as i32) >= 0) } {
                show(h, id);
                return LRESULT(0);
            }
        }
        // F1 in a text box or a list of the app comes this way.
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
        WM_SIZE => {
            // SAFETY: repositions our optional `?` child button if present.
            if let Ok(btn) = unsafe { GetDlgItem(Some(h), SC_GUIDE as i32) } {
                let cw = (lp.0 & 0xFFFF) as i16 as i32;
                let dpi = unsafe { GetDpiForWindow(h) }.max(96) as i32;
                let (bw, bh) = (24 * dpi / 96, 22 * dpi / 96);
                let (x, y) = help_btn_xy(id, cw, dpi, bw);
                let _ = unsafe { SetWindowPos(btn, Some(HWND_TOP), x, y, bw, bh, SWP_NOACTIVATE) };
            }
        }
        WM_HINT => {
            hint(h, at);
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: passes on the message Windows gave us.
    unsafe { DefSubclassProc(h, m, wp, lp) }
}

/// "New here? F1 shows how … works", a balloon that goes away by itself and never comes back for this app.
fn hint(h: HWND, at: usize) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::Controls::{TOOLTIPS_CLASSW, TTF_ABSOLUTE, TTF_TRACK, TTM_ADDTOOLW, TTM_SETMAXTIPWIDTH, TTM_TRACKACTIVATE, TTM_TRACKPOSITION, TTS_ALWAYSTIP, TTS_BALLOON, TTS_NOPREFIX, TTTOOLINFOW};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, GetWindowRect, IsWindowVisible, SendMessageW, SetTimer, CW_USEDEFAULT, WINDOW_STYLE, WS_EX_TOPMOST, WS_POPUP};
    let Some(g) = ALL.get(at) else { return };
    let seen = crate::reg::get_string(crate::reg::OUR_KEY, SEEN).unwrap_or_default();
    // SAFETY: plain question about our own window.
    if seen.split(',').any(|s| s == g.id) || !unsafe { IsWindowVisible(h) }.as_bool() {
        return;
    }
    crate::reg::set_string(crate::reg::OUR_KEY, SEEN, &format!("{seen}{}{}", if seen.is_empty() { "" } else { "," }, g.id));
    let mut text = to_wide_z(&tr("New here? Press F1 to see how {} works.").replace("{}", &tr(g.name)));
    let mut r = RECT::default();
    // SAFETY: the balloon belongs to our window and thread; the texts live for the calls, and it copies them.
    unsafe {
        let _ = GetWindowRect(h, &mut r);
        let Ok(t) = CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            PCWSTR::null(),
            WINDOW_STYLE(WS_POPUP.0 | TTS_BALLOON | TTS_ALWAYSTIP | TTS_NOPREFIX),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            Some(h),
            None,
            None,
            None,
        ) else {
            return;
        };
        let info = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_TRACK | TTF_ABSOLUTE,
            hwnd: h,
            uId: 1,
            lpszText: windows::core::PWSTR(text.as_mut_ptr()),
            ..Default::default()
        };
        let p = Some(LPARAM(&info as *const _ as isize));
        SendMessageW(t, TTM_ADDTOOLW, None, p);
        SendMessageW(t, TTM_SETMAXTIPWIDTH, None, Some(LPARAM(360)));
        let (x, y) = ((r.left + r.right) / 2, r.top + 40);
        SendMessageW(t, TTM_TRACKPOSITION, None, Some(LPARAM(((y as u16 as u32) << 16 | x as u16 as u32) as i32 as isize)));
        SendMessageW(t, TTM_TRACKACTIVATE, Some(WPARAM(1)), p);
        // The timer belongs to the balloon and ends with it.
        unsafe extern "system" fn gone(t: HWND, _: u32, _: usize, _: u32) {
            // SAFETY: the balloon the timer was made for.
            let _ = unsafe { DestroyWindow(t) };
        }
        SetTimer(Some(t), 1, HINT_MS, Some(gone));
    }
}

/// `docs/GUIDE.md`.
pub fn markdown() -> String {
    let mut o = String::from("# Guide\n\nWhat each app of AetherRS is for and how it is used. In the apps themselves **F1** shows the same.\n\n<!-- Written by `aether guide`. Change src/guide.rs, not this file. -->\n");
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
        assert_eq!(include_str!("../docs/GUIDE.md").replace('\r', ""), markdown(), "run: aether guide > docs/GUIDE.md");
    }
}
