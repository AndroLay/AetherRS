//! A program that was in use and stops with an error simply disappears; Windows 11 only writes it into its log.
//! Here the notch says which one it was and what may help.
//!
//! Windows calls when such an entry is written, so waiting for one costs nothing.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use aether_island_sdk::{Activity, ActivityCategory, ActivityPriority, ActivityState};
use windows::core::w;
use windows::Win32::System::EventLog::{
    EvtClose, EvtRender, EvtRenderEventXml, EvtSubscribe, EvtSubscribeActionDeliver, EvtSubscribeToFutureEvents, EVT_HANDLE,
    EVT_SUBSCRIBE_NOTIFY_ACTION,
};

use crate::log::log;
use crate::shell::island_host;

/// The same program again and again (or many at once): told once in this time.
const QUIET: Duration = Duration::from_secs(5 * 60);

/// What Windows wrote down.
#[derive(Debug, PartialEq)]
pub struct Crash {
    pub file: String,
    pub code: u32,
    pub pid: u32,
    pub path: String,
}

/// Reads an entry of "Application Error". The places of the values have been the same since Windows 7.
pub fn read(xml: &str) -> Option<Crash> {
    let data: Vec<String> = xml
        .split("<Data")
        .skip(1)
        .map(|p| {
            let inner = p.split_once('>').map_or("", |x| x.1);
            let t = if p.split('>').next().is_some_and(|h| h.ends_with('/')) { "" } else { inner.split("</Data>").next().unwrap_or("") };
            t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
        })
        .collect();
    let hex = |i: usize| u32::from_str_radix(data.get(i)?.trim().trim_start_matches("0x"), 16).ok();
    Some(Crash { file: data.first().filter(|f| !f.is_empty())?.clone(), code: hex(6)?, pid: hex(8)?, path: data.get(10).cloned().unwrap_or_default() })
}

/// Parts of Windows that end and come back by themselves, and AetherRS' own desktop, are nobody's lost work.
pub fn worth_telling(c: &Crash) -> bool {
    let p = c.path.to_lowercase();
    !p.contains(r"\windows\") && !matches!(c.file.to_lowercase().as_str(), "aethershell.exe" | "aetherboot.exe" | "explorer.exe")
}

/// "Krita.exe" is "Krita".
fn name(c: &Crash) -> String {
    let n = c.file.strip_suffix(".exe").or_else(|| c.file.strip_suffix(".EXE")).unwrap_or(&c.file);
    let mut s = n.to_string();
    if let Some(f) = s.get_mut(..1) {
        f.make_ascii_uppercase();
    }
    s
}

static TOLD: Mutex<Vec<(String, Instant)>> = Mutex::new(Vec::new());

fn tell(c: &Crash) {
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    told.retain(|t| t.1.elapsed() < QUIET);
    if told.iter().any(|t| t.0 == c.file) || told.len() >= 4 {
        return;
    }
    told.push((c.file.clone(), Instant::now()));
    drop(told);
    log(&format!("a program stopped with an error: code {}", crate::why::number(c.code)));
    let help = crate::why::ended(c.code).map_or("Try again. If it happens every time, look for an update.", |w| w.1);
    let n = name(c);
    let a = Activity::new(format!("crash-{}", c.file), "Apps", format!("{n} stopped working"))
        .category(ActivityCategory::Custom)
        .priority(ActivityPriority::Normal)
        .state(ActivityState::Failed)
        .subtitle(help)
        .transient_ms(60_000);
    island_host::publish(Some(a), Some((format!("{n} stopped because of an error"), 0xE783, true, 6000)));
}

unsafe extern "system" fn arrived(action: EVT_SUBSCRIBE_NOTIFY_ACTION, _: *const std::ffi::c_void, event: EVT_HANDLE) -> u32 {
    if action != EvtSubscribeActionDeliver {
        return 0;
    }
    let mut b = vec![0u16; 16 * 1024];
    let (mut used, mut n) = (0, 0);
    // SAFETY: the buffer is as long as it says; Windows closes the event after this call.
    let ok = unsafe { EvtRender(None, event, EvtRenderEventXml.0, (b.len() * 2) as u32, Some(b.as_mut_ptr().cast()), &mut used, &mut n) };
    if ok.is_err() {
        return 0;
    }
    if let Some(c) = read(&crate::wide::from_wide(&b)).filter(worth_telling) {
        // While Windows writes this, the program and its windows are still there. One without a window was not in use,
        // and one that is just being opened is told about by `starting`.
        if crate::shell::starting::has_window(&[c.pid]) && !crate::shell::starting::opening(&c.path) {
            tell(&c);
        }
    }
    0
}

/// Listens until the shell ends.
pub fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let what = w!("*[System[Provider[@Name='Application Error'] and EventID=1000]]");
        // SAFETY: both texts are constants; the callback stays for the life of the program.
        match unsafe { EvtSubscribe(None, None, w!("Application"), what, None, None, Some(arrived), EvtSubscribeToFutureEvents.0) } {
            // Never closed: closing would end it.
            Ok(h) if h.is_invalid() => {
                // SAFETY: nothing was opened.
                let _ = unsafe { EvtClose(h) };
            }
            Ok(_) => {}
            Err(e) => log(&format!("programs that stop: Windows' log can't be followed, 0x{:08X}", e.code().0 as u32)),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = "<Event><System><EventID>1000</EventID></System><EventData><Data>paint&amp;co.exe</Data><Data>1.0</Data><Data>0</Data><Data>x.dll</Data><Data>1</Data><Data>0</Data><Data>c0000005</Data><Data>12</Data><Data>0x1a2b</Data><Data>01d</Data><Data>C:\\Apps\\paint.exe</Data><Data>C:\\x.dll</Data></EventData></Event>";

    #[test]
    fn an_entry_is_read() {
        let c = read(XML).unwrap();
        assert_eq!((c.file.as_str(), c.code, c.pid, c.path.as_str()), ("paint&co.exe", 0xC000_0005, 0x1A2B, r"C:\Apps\paint.exe"));
        assert_eq!(name(&c), "Paint&co");
        assert!(worth_telling(&c));
        assert_eq!(read("<Event/>"), None);
    }

    #[test]
    fn windows_own_parts_are_not_told() {
        let c = |file: &str, path: &str| Crash { file: file.into(), code: 1, pid: 1, path: path.into() };
        assert!(!worth_telling(&c("SearchHost.exe", r"C:\Windows\SystemApps\x\SearchHost.exe")));
        assert!(!worth_telling(&c("aethershell.exe", r"C:\Users\a\AetherRS\aethershell.exe")));
    }
}
