//! Accessibility: Magnifier, Narrator, color filters, contrast, sticky keys, mono sound, captions.

use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::Command;

use windows::Win32::Foundation::{CloseHandle, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW, SKF_STICKYKEYSON, STICKYKEYS};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, HWND_BROADCAST, PostMessageW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, SPI_GETHIGHCONTRAST,
    SPI_GETSTICKYKEYS, SPI_SETHIGHCONTRAST, SPI_SETSTICKYKEYS, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
    SystemParametersInfoW, WM_CLOSE, WM_SETTINGCHANGE,
};
use windows::core::PCWSTR;

use crate::reg;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn is_process_running(exe_lower: &str) -> bool {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return false;
    };
    let mut pe = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = false;
    if unsafe { Process32FirstW(snap, &mut pe) }.is_ok() {
        loop {
            let n = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let s = String::from_utf16_lossy(&pe.szExeFile[..n]);
            if s.eq_ignore_ascii_case(exe_lower) {
                found = true;
                break;
            }
            if unsafe { Process32NextW(snap, &mut pe) }.is_err() {
                break;
            }
        }
    }
    let _ = unsafe { CloseHandle(snap) };
    found
}

fn kill_process_by_name(exe_name: &str) {
    let _ = Command::new("taskkill.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["/IM", exe_name, "/F"])
        .spawn();
}

fn send_win_key_chord(vk: u16) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LWIN,
    };
    let mk = |k: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(k),
                dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                ..Default::default()
            },
        },
    };
    let seq = [mk(VK_LWIN.0, false), mk(vk, false), mk(vk, true), mk(VK_LWIN.0, true)];
    unsafe {
        let _ = SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
    }
}

fn shell_open_exe(exe: &str) -> bool {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = crate::wide::to_wide_z(exe);
    // SAFETY: `ShellExecuteW` handles `uiAccess="true"` inbox accessibility binaries (Magnify.exe, Narrator.exe)
    // without failing with `ERROR_ELEVATION_REQUIRED (740)` as `CreateProcess` / `Command::new` does.
    let h = unsafe { ShellExecuteW(None, w!("open"), crate::wide::pcw(&wide), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    (h.0 as isize) > 32
}

pub fn acc_magnifier_on() -> bool {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    if is_process_running("magnify.exe") {
        return true;
    }
    unsafe { FindWindowW(w!("MagUIClass"), PCWSTR::null()).is_ok_and(|h| !h.0.is_null()) }
}

/// Start or stop Windows Magnifier and verify actual system state before reporting success.
pub fn acc_set_magnifier(on: bool) -> Result<(), &'static str> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};
    if acc_magnifier_on() == on {
        return Ok(());
    }
    if on {
        let launched = shell_open_exe("magnify.exe");
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(60));
            if acc_magnifier_on() {
                return Ok(());
            }
        }
        // Fallback: official Windows shortcut Win + Plus (`VK_OEM_PLUS = 0xBB`).
        send_win_key_chord(0xBB);
        for _ in 0..10 {
            std::thread::sleep(std::time::Duration::from_millis(60));
            if acc_magnifier_on() {
                return Ok(());
            }
        }
        return Err(if launched {
            "Magnifier did not start. Try again or open Windows Accessibility settings."
        } else {
            "Could not launch Windows Magnifier. Open Windows Accessibility settings to enable it."
        });
    } else {
        // Prefer graceful close on MagUIClass, then official Win + Esc shortcut, then taskkill fallback.
        if let Ok(hwnd) = unsafe { FindWindowW(w!("MagUIClass"), PCWSTR::null()) } {
            if !hwnd.0.is_null() {
                let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
        }
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if !acc_magnifier_on() {
                return Ok(());
            }
        }
        send_win_key_chord(0x1B); // Win + Esc closes Windows Magnifier cleanly without UAC
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if !acc_magnifier_on() {
                return Ok(());
            }
        }
        kill_process_by_name("Magnify.exe");
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if !acc_magnifier_on() {
                return Ok(());
            }
        }
        Err("Could not close Windows Magnifier. Press Win+Esc or close it from its window.")
    }
}

pub fn acc_toggle_magnifier() {
    let _ = acc_set_magnifier(!acc_magnifier_on());
}

/// Send official Windows `Ctrl + Win + Enter` chord cleanly with hardware scan codes,
/// `KEYEVENTF_EXTENDEDKEY` on `VK_LWIN`, and a realistic keydown/keyup hold so Windows's
/// global Accessibility shortcut hook catches it reliably across the UIPI boundary.
fn send_ctrl_win_enter() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY, VK_LCONTROL,
        VK_LWIN, VK_RETURN,
    };
    let mk = |vk: VIRTUAL_KEY, ext: bool, up: bool| {
        let mut flags = windows::Win32::UI::Input::KeyboardAndMouse::KEYBD_EVENT_FLAGS(0);
        if ext {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        }
    };
    let down = [
        mk(VK_LCONTROL, false, false),
        mk(VK_LWIN, true, false),
        mk(VK_RETURN, false, false),
    ];
    let up = [
        mk(VK_RETURN, false, true),
        mk(VK_LWIN, true, true),
        mk(VK_LCONTROL, false, true),
    ];
    unsafe {
        let _ = SendInput(&down, std::mem::size_of::<INPUT>() as i32);
    }
    std::thread::sleep(std::time::Duration::from_millis(45));
    unsafe {
        let _ = SendInput(&up, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn acc_narrator_on() -> bool {
    is_process_running("narrator.exe")
}

pub fn acc_set_narrator(on: bool) -> Result<(), &'static str> {
    if acc_narrator_on() == on {
        return Ok(());
    }
    if on {
        let _ = reg::set_dword(r"Software\Microsoft\Narrator\NoRoam", "RunningState", 1);
        let _ = shell_open_exe("narrator.exe");
        for _ in 0..24 {
            std::thread::sleep(std::time::Duration::from_millis(35));
            if acc_narrator_on() {
                return Ok(());
            }
        }
        Err("Could not start Windows Narrator. Try again or open Windows Accessibility settings.")
    } else {
        // 1. Mark RunningState=0 and ensure the official shortcut toggle is enabled so Ctrl+Win+Enter works.
        let prev_hotkey = reg::get_dword(r"Software\Microsoft\Narrator\NoRoam", "WinEnterLaunchEnabled");
        if prev_hotkey == Some(0) {
            let _ = reg::set_dword(r"Software\Microsoft\Narrator\NoRoam", "WinEnterLaunchEnabled", 1);
        }
        let _ = reg::set_dword(r"Software\Microsoft\Narrator\NoRoam", "RunningState", 0);

        // 2. Official Windows Ctrl+Win+Enter exit chord (works across UIPI for uiAccess="true" Narrator.exe)
        send_ctrl_win_enter();
        for _ in 0..16 {
            std::thread::sleep(std::time::Duration::from_millis(30));
            if !acc_narrator_on() {
                if let Some(0) = prev_hotkey {
                    let _ = reg::set_dword(r"Software\Microsoft\Narrator\NoRoam", "WinEnterLaunchEnabled", 0);
                }
                return Ok(());
            }
        }
        // 3. Fallback: close known Narrator windows & non-elevated terminate
        for cls in ["NarratorQuickStart", "NarratorMainWindow", "NarratorHelperWindow", "ScreenReader"] {
            let w = crate::wide::to_wide_z(cls);
            if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR(w.as_ptr()), PCWSTR::null()) } {
                if !hwnd.0.is_null() {
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                }
            }
        }
        kill_process_by_name("Narrator.exe");
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(30));
            if !acc_narrator_on() {
                if let Some(0) = prev_hotkey {
                    let _ = reg::set_dword(r"Software\Microsoft\Narrator\NoRoam", "WinEnterLaunchEnabled", 0);
                }
                return Ok(());
            }
        }
        // 4. Final fallback: elevated taskkill via Windows UAC (handles uiAccess="true" when hotkey was ignored)
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::WaitForSingleObject;
        use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
        use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
        let verb = crate::wide::to_wide_z("runas");
        let exe = crate::wide::to_wide_z("taskkill.exe");
        let args = crate::wide::to_wide_z("/F /IM Narrator.exe");
        let mut sei = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(exe.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        if unsafe { ShellExecuteExW(&mut sei) }.is_ok() {
            if !sei.hProcess.is_invalid() {
                unsafe {
                    let _ = WaitForSingleObject(sei.hProcess, 3500);
                    let _ = CloseHandle(sei.hProcess);
                }
            }
        }
        if let Some(0) = prev_hotkey {
            let _ = reg::set_dword(r"Software\Microsoft\Narrator\NoRoam", "WinEnterLaunchEnabled", 0);
        }
        for _ in 0..8 {
            if !acc_narrator_on() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        Err("Could not stop Windows Narrator. Approve UAC or press Ctrl+Win+Enter.")
    }
}

pub fn acc_toggle_narrator() {
    let _ = acc_set_narrator(!acc_narrator_on());
}

pub fn acc_color_filter_on() -> bool {
    reg::get_dword(r"Software\Microsoft\ColorFiltering", "Active").unwrap_or(0) != 0
}

pub fn acc_set_color_filter(on: bool) -> Result<(), &'static str> {
    if acc_color_filter_on() == on {
        return Ok(());
    }
    let nv = u32::from(on);
    let _ = reg::set_dword(r"Software\Microsoft\ColorFiltering", "Active", nv);
    let _ = reg::set_dword(r"Software\Microsoft\ColorFiltering", "HotkeyEnabled", 1);
    let w = crate::wide::to_wide_z(r"Software\Microsoft\ColorFiltering");
    let mut res = 0usize;
    let _ = unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            200,
            Some(&mut res),
        )
    };
    // Trigger AtBroker to refresh DWM color matrix if available
    let _ = shell_open_exe("atbroker.exe");
    if acc_color_filter_on() == on {
        Ok(())
    } else {
        Err("Could not change Color filters in Windows.")
    }
}

pub fn acc_toggle_color_filter() {
    let _ = acc_set_color_filter(!acc_color_filter_on());
}

pub fn acc_high_contrast_on() -> bool {
    let mut hc = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some(&mut hc as *mut _ as *mut c_void),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    ok && (hc.dwFlags & HCF_HIGHCONTRASTON).0 != 0
}

pub fn acc_set_high_contrast(on: bool) -> Result<(), &'static str> {
    if acc_high_contrast_on() == on {
        return Ok(());
    }
    let mut hc = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    if unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some(&mut hc as *mut _ as *mut c_void),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    } {
        if on {
            hc.dwFlags |= HCF_HIGHCONTRASTON;
        } else {
            hc.dwFlags = windows::Win32::UI::Accessibility::HIGHCONTRASTW_FLAGS(hc.dwFlags.0 & !HCF_HIGHCONTRASTON.0);
        }
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_SETHIGHCONTRAST,
                hc.cbSize,
                Some(&mut hc as *mut _ as *mut c_void),
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        };
    }
    if acc_high_contrast_on() == on {
        Ok(())
    } else {
        Err("Could not change High contrast in Windows.")
    }
}

pub fn acc_toggle_high_contrast() {
    let _ = acc_set_high_contrast(!acc_high_contrast_on());
}

pub fn acc_sticky_keys_on() -> bool {
    let mut sk = STICKYKEYS {
        cbSize: std::mem::size_of::<STICKYKEYS>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETSTICKYKEYS,
            sk.cbSize,
            Some(&mut sk as *mut _ as *mut c_void),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    ok && (sk.dwFlags & SKF_STICKYKEYSON).0 != 0
}

pub fn acc_set_sticky_keys(on: bool) -> Result<(), &'static str> {
    if acc_sticky_keys_on() == on {
        return Ok(());
    }
    let mut sk = STICKYKEYS {
        cbSize: std::mem::size_of::<STICKYKEYS>() as u32,
        ..Default::default()
    };
    if unsafe {
        SystemParametersInfoW(
            SPI_GETSTICKYKEYS,
            sk.cbSize,
            Some(&mut sk as *mut _ as *mut c_void),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    } {
        if on {
            sk.dwFlags |= SKF_STICKYKEYSON;
        } else {
            sk.dwFlags = windows::Win32::UI::Accessibility::STICKYKEYS_FLAGS(sk.dwFlags.0 & !SKF_STICKYKEYSON.0);
        }
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_SETSTICKYKEYS,
                sk.cbSize,
                Some(&mut sk as *mut _ as *mut c_void),
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        };
    }
    if acc_sticky_keys_on() == on {
        Ok(())
    } else {
        Err("Could not change Sticky keys in Windows.")
    }
}

pub fn acc_toggle_sticky_keys() {
    let _ = acc_set_sticky_keys(!acc_sticky_keys_on());
}

pub fn acc_mono_audio_on() -> bool {
    reg::get_dword(r"Software\Microsoft\Multimedia\Audio", "AccessibilityMonoMixState").unwrap_or(0) != 0
}

pub fn acc_set_mono_audio(on: bool) -> Result<(), &'static str> {
    if acc_mono_audio_on() == on {
        return Ok(());
    }
    let nv = u32::from(on);
    let _ = reg::set_dword(r"Software\Microsoft\Multimedia\Audio", "AccessibilityMonoMixState", nv);
    let mut res = 0usize;
    let _ = unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 150, Some(&mut res))
    };
    if acc_mono_audio_on() == on {
        Ok(())
    } else {
        Err("Could not change Mono audio in Windows.")
    }
}

pub fn acc_toggle_mono_audio() {
    let _ = acc_set_mono_audio(!acc_mono_audio_on());
}

pub fn live_captions_on() -> bool {
    is_process_running("livecaptions.exe")
}

pub fn toggle_live_captions() -> bool {
    if live_captions_on() {
        kill_process_by_name("LiveCaptions.exe");
        false
    } else {
        let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let path = format!(r"{sys}\System32\LiveCaptions.exe");
        if std::path::Path::new(&path).exists() {
            aether_core::proc::run(None, std::path::Path::new(&path), &aether_core::proc::PLAIN)
        } else {
            false
        }
    }
}
