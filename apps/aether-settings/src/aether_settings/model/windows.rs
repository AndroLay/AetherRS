//! Settings of Windows itself that AetherRS changes directly, without Windows' own pages. In the pages they look like any
//! other setting; their section is `win`, and `Store` asks here instead of settings.ini.
//!
//! Only what belongs to the user is in here, so nothing needs an administrator, and only what Microsoft documents or
//! what its own settings page writes to the user's part of the registry.

use std::ffi::c_void;
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCaretBlinkTime, GetSystemMetrics, SetCaretBlinkTime, SystemParametersInfoW, SM_SWAPBUTTON, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
    SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

use super::touchpad::Part;

/// The section of these settings.
pub const SECTION: &str = "win";

const EXPLORER: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const CONTENT: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const GAMEBAR: &str = r"Software\Microsoft\GameBar";
const PAD: &str = r"Software\Microsoft\Windows\CurrentVersion\PrecisionTouchPad";
/// The page moves with the fingers unless the direction is reversed.
const NATURAL: Part = Part::Switch(9, true);

/// Where Windows keeps a setting.
#[derive(Clone, Copy)]
enum Place {
    /// SystemParametersInfo: asking, changing, and whether the new value goes into the first parameter (else the second).
    Spi(u32, u32, bool),
    /// The flags of an accessibility feature: asking, changing, size of its structure, the bit.
    Flag(u32, u32, usize, u32),
    /// Numbers in the user's registry that change together; `true` = 0 there means on here.
    Reg(&'static str, &'static [&'static str], bool),
    /// A precision touchpad.
    Touch(Part),
    /// Has a function of its own.
    Own,
}

/// Name, place, and what Windows starts with.
const ALL: &[(&str, Place, i32)] = &[
    // Mouse
    ("swapbuttons", Place::Own, 0),
    ("mousespeed", Place::Spi(0x70, 0x71, false), 10),
    ("precision", Place::Own, 1),
    ("wheellines", Place::Spi(0x68, 0x69, true), 3),
    ("wheelchars", Place::Spi(0x6C, 0x6D, true), 3),
    ("wheelhover", Place::Own, 1),
    ("reversescroll", Place::Own, 1),
    ("doubleclick", Place::Own, 500),
    ("snapdefault", Place::Spi(0x5F, 0x60, true), 0),
    ("trails", Place::Spi(0x5E, 0x5D, true), 0),
    ("hidetyping", Place::Spi(0x1020, 0x1021, false), 1),
    ("sonar", Place::Spi(0x101C, 0x101D, false), 0),
    ("focusmouse", Place::Spi(0x1000, 0x1001, false), 0),
    ("focusraise", Place::Spi(0x100C, 0x100D, false), 0),
    ("focusdelay", Place::Spi(0x2002, 0x2003, false), 0),
    // Touchpad
    ("padtap", Place::Touch(Part::Switch(2, false)), 1),
    ("paddrag", Place::Touch(Part::Switch(3, false)), 1),
    ("padtwo", Place::Touch(Part::Switch(4, false)), 1),
    ("padcorner", Place::Touch(Part::Switch(5, false)), 1),
    ("padscroll", Place::Touch(Part::Switch(7, false)), 1),
    ("padzoom", Place::Touch(Part::Switch(8, false)), 1),
    ("padmouse", Place::Touch(Part::Switch(0, false)), 1),
    ("padtouch", Place::Touch(Part::Number(5)), 2),
    ("padspeed", Place::Touch(Part::Number(6)), 10),
    // Keyboard
    ("keydelay", Place::Spi(0x16, 0x17, true), 1),
    ("keyspeed", Place::Spi(0x0A, 0x0B, true), 31),
    ("keycues", Place::Spi(0x100A, 0x100B, false), 0),
    ("caretwidth", Place::Spi(0x2006, 0x2007, false), 1),
    ("caretblink", Place::Own, 530),
    ("clipboard", Place::Reg(r"Software\Microsoft\Clipboard", &["EnableClipboardHistory"], false), 0),
    // Seeing, hearing, and typing
    ("textscale", Place::Own, 100),
    ("cursorsize", Place::Own, 32),
    ("animations", Place::Spi(0x1042, 0x1043, false), 1),
    ("notetime", Place::Spi(0x2016, 0x2017, false), 5),
    ("scrollbars", Place::Reg(r"Control Panel\Accessibility", &["DynamicScrollbars"], true), 0),
    ("stickyhotkey", Place::Flag(0x3A, 0x3B, 8, 0x4), 1),
    ("togglekeys", Place::Flag(0x34, 0x35, 8, 0x1), 0),
    ("filterkeys", Place::Flag(0x32, 0x33, 24, 0x1), 0),
    // Windows and what they do
    ("dragfull", Place::Spi(0x26, 0x25, true), 1),
    ("snapping", Place::Spi(0x82, 0x83, false), 1),
    ("shake", Place::Reg(EXPLORER, &["DisallowShaking"], true), 0),
    ("minanim", Place::Own, 1),
    ("titlecolor", Place::Reg(r"Software\Microsoft\Windows\DWM", &["ColorPrevalence"], false), 0),
    ("transparency", Place::Reg(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", &["EnableTransparency"], false), 1),
    ("restartapps", Place::Reg(r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon", &["RestartApps"], false), 0),
    // Games and storage
    ("gamemode", Place::Reg(GAMEBAR, &["AutoGameModeEnabled"], false), 1),
    ("gamebarkey", Place::Reg(GAMEBAR, &["UseNexusForGameBarEnabled"], false), 1),
    ("gamerecord", Place::Reg(r"Software\Microsoft\Windows\CurrentVersion\GameDVR", &["AppCaptureEnabled"], false), 1),
    ("storagesense", Place::Reg(r"Software\Microsoft\Windows\CurrentVersion\StorageSense\Parameters\StoragePolicy", &["01"], false), 0),
    // Privacy
    ("tailored", Place::Reg(r"Software\Microsoft\Windows\CurrentVersion\Privacy", &["TailoredExperiencesWithDiagnosticDataEnabled"], false), 1),
    ("weblanguage", Place::Reg(r"Control Panel\International\User Profile", &["HttpAcceptLanguageOptOut"], true), 1),
    ("applaunch", Place::Reg(EXPLORER, &["Start_TrackProgs"], false), 1),
    ("suggestions", Place::Reg(CONTENT, &["SubscribedContent-338393Enabled", "SubscribedContent-353694Enabled", "SubscribedContent-353696Enabled"], false), 1),
    ("tips", Place::Reg(CONTENT, &["SubscribedContent-338389Enabled"], false), 1),
    ("finishsetup", Place::Reg(r"Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement", &["ScoobeSystemSettingEnabled"], false), 1),
    // File Explorer (native Windows HKCU Explorer options)
    ("showext", Place::Reg(EXPLORER, &["HideFileExt"], true), 0),
    ("showhidden", Place::Own, 0),
    ("showsuperhidden", Place::Reg(EXPLORER, &["ShowSuperHidden"], false), 0),
    ("compactview", Place::Reg(EXPLORER, &["UseCompactMode"], false), 0),
    ("launchseparate", Place::Reg(EXPLORER, &["SeparateProcess"], false), 0),
    ("showrecent", Place::Reg(r"Software\Microsoft\Windows\CurrentVersion\Explorer", &["ShowRecent"], false), 1),
    ("showfrequent", Place::Reg(r"Software\Microsoft\Windows\CurrentVersion\Explorer", &["ShowFrequent"], false), 1),
    // Multitasking & developer convenience
    ("snapassist", Place::Reg(EXPLORER, &["SnapAssist"], false), 1),
    ("snapfill", Place::Reg(EXPLORER, &["SnapFill"], false), 1),
    ("taskbarendtask", Place::Reg(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings", &["TaskbarEndTask"], false), 0),
    // Typing & screen capture
    ("autocorrect", Place::Reg(r"Software\Microsoft\TabletTip\1.7", &["EnableAutocorrection"], false), 1),
    ("spellhighlight", Place::Reg(r"Software\Microsoft\TabletTip\1.7", &["EnableSpellchecking"], false), 1),
    ("textsuggest", Place::Reg(r"Software\Microsoft\Input\Settings", &["EnableHwkbTextPrediction"], false), 0),
    ("printscrnsnip", Place::Reg(r"Control Panel\Keyboard", &["PrintScreenKeyForSnippingEnabled"], false), 1),
    // Lock screen notifications
    ("notiflock", Place::Reg(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings", &["NOC_GLOBAL_SETTING_ALLOW_TOASTS_ABOVE_LOCK"], false), 1),
];

fn entry(key: &str) -> Option<&'static (&'static str, Place, i32)> {
    ALL.iter().find(|e| e.0 == key)
}

#[cfg(test)]
pub(super) fn keys() -> impl Iterator<Item = &'static str> {
    ALL.iter().map(|e| e.0)
}

/// What Windows has when nobody changed it.
pub fn usual(key: &str) -> Option<i32> {
    entry(key).map(|e| e.2)
}

fn ask<T>(what: u32, first: u32, to: &mut T) -> bool {
    // SAFETY: every caller gives the structure or number this question fills.
    unsafe { SystemParametersInfoW(SYSTEM_PARAMETERS_INFO_ACTION(what), first, Some(std::ptr::from_mut(to).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok()
}

fn tell(what: u32, first: u32, second: *mut c_void) -> bool {
    // SAFETY: `second` is a number, or a structure that lives for the call, as this change wants it.
    unsafe { SystemParametersInfoW(SYSTEM_PARAMETERS_INFO_ACTION(what), first, Some(second), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) }.is_ok()
}

fn number(n: i32) -> *mut c_void {
    std::ptr::without_provenance_mut(n.max(0) as usize)
}

/// Tell programs that a value in the registry is new.
fn announce() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{SendNotifyMessageW, HWND_BROADCAST, WM_SETTINGCHANGE};
    // SAFETY: a message without pointers.
    let _ = unsafe { SendNotifyMessageW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(0)) };
}

/// Mouse acceleration is three numbers; the last one switches it.
fn acceleration() -> [i32; 3] {
    let mut m = [0i32; 3];
    ask(0x03, 0, &mut m);
    m
}

pub fn read(key: &str) -> Option<i32> {
    let (_, place, usual) = entry(key)?;
    Some(match *place {
        Place::Spi(get, ..) => {
            let mut n = 0i32;
            if !ask(get, 0, &mut n) {
                return Some(*usual);
            }
            if key == "trails" { i32::from(n > 1) } else { n }
        }
        Place::Flag(get, _, size, bit) => {
            let mut b = [0u32; 6];
            b[0] = size as u32;
            ask(get, size as u32, &mut b);
            i32::from(b[1] & bit != 0)
        }
        Place::Reg(k, names, flip) => {
            let on = names.iter().any(|n| crate::reg::get_dword(k, n).map_or((*usual != 0) != flip, |v| v != 0));
            i32::from(on != flip)
        }
        Place::Touch(part) => super::touchpad::read(part).unwrap_or(*usual),
        // SAFETY: plain questions.
        Place::Own => unsafe {
            match key {
                // Before Windows 11 24H2 only the registry knows.
                "reversescroll" => super::touchpad::read(NATURAL).unwrap_or_else(|| i32::from(crate::reg::get_dword(PAD, "ScrollDirection").unwrap_or(0) == 0)),
                "swapbuttons" => GetSystemMetrics(SM_SWAPBUTTON),
                "precision" => i32::from(acceleration()[2] != 0),
                "wheelhover" => {
                    let mut n = 2i32;
                    ask(0x201C, 0, &mut n);
                    i32::from(n != 0)
                }
                "doubleclick" => GetDoubleClickTime() as i32,
                // "Never" is the largest number there is.
                "caretblink" => i32::try_from(GetCaretBlinkTime()).unwrap_or(0),
                "minanim" => {
                    let mut a = [8u32, 1];
                    ask(0x48, 8, &mut a);
                    i32::from(a[1] != 0)
                }
                "showhidden" => i32::from(crate::reg::get_dword(EXPLORER, "Hidden").unwrap_or(2) == 1),
                "textscale" => (crate::reg::get_dword(r"Software\Microsoft\Accessibility", "TextScaleFactor").unwrap_or(100) as i32).clamp(100, 225),
                "cursorsize" => (crate::reg::get_dword(r"Control Panel\Cursors", "CursorBaseSize").unwrap_or(32) as i32).clamp(32, 96),
                _ => return None,
            }
        },
    })
}

pub fn write(key: &str, n: i32) -> bool {
    let Some((_, place, _)) = entry(key) else { return false };
    match *place {
        Place::Spi(_, set, first) => {
            let n = if key == "trails" { if n != 0 { 7 } else { 0 } } else { n };
            if first { tell(set, n.max(0) as u32, std::ptr::null_mut()) } else { tell(set, 0, number(n)) }
        }
        Place::Flag(get, set, size, bit) => {
            let mut b = [0u32; 6];
            b[0] = size as u32;
            // The other flags and times stay as they are.
            if !ask(get, size as u32, &mut b) {
                return false;
            }
            b[1] = if n != 0 { b[1] | bit } else { b[1] & !bit };
            tell(set, size as u32, b.as_mut_ptr().cast())
        }
        Place::Reg(k, names, flip) => {
            let v = u32::from((n != 0) != flip);
            let ok = names.iter().all(|name| crate::reg::set_dword(k, name, v));
            announce();
            ok
        }
        Place::Touch(part) => super::touchpad::write(part, n),
        Place::Own => match key {
            "reversescroll" => {
                super::touchpad::write(NATURAL, n) || {
                    let ok = crate::reg::set_dword(PAD, "ScrollDirection", u32::from(n == 0));
                    announce();
                    ok
                }
            }
            "swapbuttons" => tell(0x21, u32::from(n != 0), std::ptr::null_mut()),
            "precision" => {
                let mut m = if n != 0 { [6, 10, 1] } else { [0, 0, 0] };
                tell(0x04, 0, m.as_mut_ptr().cast())
            }
            "wheelhover" => tell(0x201D, 0, number(if n != 0 { 2 } else { 0 })),
            "doubleclick" => tell(0x20, n.clamp(200, 900) as u32, std::ptr::null_mut()),
            "caretblink" => {
                let ms = if n == 0 { u32::MAX } else { n.clamp(200, 1200) as u32 };
                // SAFETY: a plain number. It lasts until signing out; the registry is for the next time.
                let ok = unsafe { SetCaretBlinkTime(ms) }.is_ok();
                ok && crate::reg::set_string(r"Control Panel\Desktop", "CursorBlinkRate", &if n == 0 { "-1".to_string() } else { ms.to_string() })
            }
            "minanim" => {
                let mut a = [8u32, u32::from(n != 0)];
                tell(0x49, 8, a.as_mut_ptr().cast())
            }
            "showhidden" => {
                let ok = crate::reg::set_dword(EXPLORER, "Hidden", if n != 0 { 1 } else { 2 });
                announce();
                ok
            }
            "textscale" => {
                let val = n.clamp(100, 225) as u32;
                let ok = crate::reg::set_dword(r"Software\Microsoft\Accessibility", "TextScaleFactor", val);
                if ok {
                    use windows::Win32::Foundation::{LPARAM, WPARAM};
                    use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};
                    let w = crate::wide::to_wide_z(r"Software\Microsoft\Accessibility");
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
                    announce();
                }
                ok
            }
            "cursorsize" => {
                let px = n.clamp(32, 96) as u32;
                let ok1 = crate::reg::set_dword(r"Control Panel\Cursors", "CursorBaseSize", px);
                // Windows 11 Accessibility pointer scale index (1 = 32px .. 5 = 96px)
                let acc_idx = ((px.saturating_sub(32)) / 16 + 1).clamp(1, 15);
                let _ = crate::reg::set_dword(r"Software\Microsoft\Accessibility", "CursorSize", acc_idx);
                // SPI_SETCURSORSIZE (0x2029) resizes the live Windows 10/11 mouse pointer immediately!
                let ok_live = tell(0x2029, 0, px as usize as *mut c_void);
                // SPI_SETCURSORS (0x0057) reloads cursor bitmaps at the new size as a safety complement.
                let ok2 = tell(0x0057, 0, std::ptr::null_mut());
                use windows::Win32::Foundation::{LPARAM, WPARAM};
                use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};
                let w = crate::wide::to_wide_z(r"Control Panel\Cursors");
                let mut res = 0usize;
                let _ = unsafe {
                    SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w.as_ptr() as isize), SMTO_ABORTIFHUNG, 120, Some(&mut res))
                };
                announce();
                ok1 && (ok_live || ok2)
            }
            _ => false,
        },
    }
}

/// For `Store`: the value as text.
pub fn get(key: &str) -> Option<String> {
    read(key).map(|n| n.to_string())
}

/// For `Store`; nothing = back to what Windows starts with. True = Windows has the new value.
pub fn set(key: &str, value: Option<&str>) -> bool {
    let Some(n) = value.map_or_else(|| usual(key), |v| v.trim().parse().ok()) else { return false };
    write(key, n) && read(key) == Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only asks; nothing is changed.
    #[test]
    fn every_setting_can_be_read_and_has_one_name() {
        for (i, (key, _, usual)) in ALL.iter().enumerate() {
            assert!(read(key).is_some_and(|n| n >= 0) && *usual >= 0, "{key}");
            assert!(!ALL[i + 1..].iter().any(|o| o.0 == *key), "{key} twice");
        }
        assert!(read("nothing").is_none() && !write("nothing", 1) && !set("mousespeed", Some("fast")));
    }
}
