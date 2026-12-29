//! What Windows Security has to say reaches the notch, also when Windows shows no toast for it (it shows each kind only
//! now and then). Its log is followed; what a toast has told already is not told twice.
//!
//! The warning most people meet is "controlled folder access": Windows keeps a program from saving in Documents,
//! Pictures, and the like. Then it helps to know which program, where, and that it can be allowed.

use std::time::Duration;

use windows::core::w;
use windows::Win32::System::EventLog::{
    EvtRender, EvtRenderEventXml, EvtSubscribe, EvtSubscribeActionDeliver, EvtSubscribeToFutureEvents, EVT_HANDLE, EVT_SUBSCRIBE_NOTIFY_ACTION,
};

use super::notch::NtNotif;
use super::notif_worker;
use crate::log::log;

/// Windows' own notifications of Defender come from this app, and a click on ours opens it too.
pub const AUMID: &str = "Windows.Defender.SecurityCenter";
/// Time a toast needs to arrive before the entry in the log is told instead.
const WAIT: Duration = Duration::from_secs(8);

#[derive(Clone, Debug, PartialEq)]
pub enum Warning {
    /// Program and folder.
    Blocked(String, String),
    /// Name of what was found, and whether it is dealt with.
    Threat(String, bool),
    Off,
}

/// The value of `<Data Name='name'>` in an entry.
fn field(xml: &str, name: &str) -> Option<String> {
    let at = [format!("Name='{name}'>"), format!("Name=\"{name}\">")].iter().find_map(|k| xml.find(k.as_str()).map(|i| i + k.len()))?;
    let end = xml[at..].find('<')?;
    let s = xml[at..at + end].replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&");
    Some(s.trim().to_string()).filter(|s| !s.is_empty())
}

fn last(path: &str) -> &str {
    path.trim_end_matches('\\').rsplit('\\').next().unwrap_or(path)
}

pub fn read(xml: &str) -> Option<Warning> {
    let id = xml.split("<EventID").nth(1)?.split_once('>')?.1.split('<').next()?.trim().parse::<u32>().ok()?;
    Some(match id {
        1123 | 1127 => Warning::Blocked(field(xml, "Process Name").map(|p| last(&p).to_string())?, field(xml, "Path").map(|p| last(&p).to_string()).unwrap_or_default()),
        1116 => Warning::Threat(field(xml, "Threat Name")?, false),
        1117 => Warning::Threat(field(xml, "Threat Name")?, true),
        1118 | 1119 => Warning::Threat(field(xml, "Threat Name")?, false),
        5001 => Warning::Off,
        _ => return None,
    })
}

/// Title and text, in the chosen language.
fn words(w: &Warning) -> (String, String) {
    let tr = |s: &str| crate::lang::tr(s).into_owned();
    match w {
        Warning::Blocked(app, folder) => {
            let name = app.strip_suffix(".exe").unwrap_or(app);
            (tr(&format!("Windows stopped {name} from saving in {folder}")), tr("Allow it in Windows Security > Ransomware protection if you trust it"))
        }
        Warning::Threat(name, true) => (tr("Windows Security dealt with a threat"), name.clone()),
        Warning::Threat(name, false) => (tr("Windows Security found a threat"), name.clone()),
        Warning::Off => (tr("Virus protection is off"), tr("Turn it on again in Windows Security")),
    }
}

fn tell(w: Warning) {
    static LAST: std::sync::Mutex<Option<(Warning, std::time::Instant)>> = std::sync::Mutex::new(None);
    {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        // The same again and again: one program can try to save every second.
        if g.as_ref().is_some_and(|(o, t)| *o == w && t.elapsed() < Duration::from_secs(300)) {
            return;
        }
        *g = Some((w.clone(), std::time::Instant::now()));
    }
    let _ = std::thread::Builder::new().name("defender-tell".into()).spawn(move || {
        std::thread::sleep(WAIT);
        if notif_worker::heard_from(AUMID, WAIT * 2) {
            return;
        }
        log("notif: a warning of Windows Security came without a toast; taken from its log");
        let (title, body) = words(&w);
        notif_worker::push(NtNotif { app: "Windows Security".into(), title, body, aumid: AUMID.into(), ..Default::default() });
    });
}

unsafe extern "system" fn arrived(action: EVT_SUBSCRIBE_NOTIFY_ACTION, _: *const std::ffi::c_void, event: EVT_HANDLE) -> u32 {
    if action != EvtSubscribeActionDeliver {
        return 0;
    }
    let mut b = vec![0u16; 16 * 1024];
    let (mut used, mut n) = (0, 0);
    // SAFETY: the buffer is as long as it says; Windows closes the event after this call.
    let ok = unsafe { EvtRender(None, event, EvtRenderEventXml.0, (b.len() * 2) as u32, Some(b.as_mut_ptr().cast()), &mut used, &mut n) };
    if let Some(w) = ok.ok().and_then(|()| read(&crate::wide::from_wide(&b))) {
        tell(w);
    }
    0
}

/// Listens until the shell ends.
pub fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let what = w!("*[System[EventID=1116 or EventID=1117 or EventID=1118 or EventID=1119 or EventID=1123 or EventID=1127 or EventID=5001]]");
        let log_name = w!("Microsoft-Windows-Windows Defender/Operational");
        // SAFETY: both texts are constants; the callback stays for the life of the program, and so does the subscription.
        if let Err(e) = unsafe { EvtSubscribe(None, None, log_name, what, None, None, Some(arrived), EvtSubscribeToFutureEvents.0) } {
            log(&format!("notif: the log of Windows Security can't be followed, 0x{:08X}", e.code().0 as u32));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_read() {
        let x = |id: u32, data: &str| format!("<Event><System><EventID>{id}</EventID></System><EventData>{data}</EventData></Event>");
        let blocked = x(1123, r"<Data Name='Path'>%userprofile%\Documents\My Data\</Data><Data Name='Process Name'>C:\Apps\paint&amp;co.exe</Data>");
        assert_eq!(read(&blocked), Some(Warning::Blocked("paint&co.exe".into(), "My Data".into())));
        assert_eq!(read(&x(1117, "<Data Name='Threat Name'>Test:EICAR</Data>")), Some(Warning::Threat("Test:EICAR".into(), true)));
        assert_eq!(read(&x(5001, "")), Some(Warning::Off));
        assert_eq!(read(&x(5007, "")), None);
        assert_eq!(read(&x(1123, "")), None);
        assert_eq!(read("<Event/>"), None);
    }
}
