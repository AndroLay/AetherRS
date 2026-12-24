//! What a service is, who needs it, and changing it so that it can be undone. Drivers are shown elsewhere and never
//! changed: a wrong one keeps Windows from starting.

use super::data::StartType;
use crate::wide::{pcw, to_wide_z};
use std::path::{Path, PathBuf};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::System::Services::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    pub name: String,
    pub display: String,
    pub about: String,
    pub command: String,
    /// The program, without its arguments.
    pub program: PathBuf,
    pub account: String,
    /// 2 automatic, 3 manual, 4 disabled; `late` = automatic, but later.
    pub start: u32,
    pub late: bool,
    pub needs: Vec<String>,
    /// Services that need this one: (name, shown name, running).
    pub needed_by: Vec<(String, String, bool)>,
    pub can_stop: bool,
    pub can_pause: bool,
    pub state: u32,
}

struct Handle(SC_HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: opened for us, closed once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn open(name: &str, access: u32) -> windows::core::Result<Handle> {
    let n = to_wide_z(name);
    // SAFETY: the name ends with a zero and lives for the call.
    unsafe {
        let all = Handle(OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT)?);
        OpenServiceW(all.0, pcw(&n), access).map(Handle)
    }
}

fn text(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: Windows gives texts that end with a zero, inside the buffer the caller still holds.
    unsafe { p.to_string() }.unwrap_or_default()
}

/// Several texts one after the other, the last one followed by an empty one.
fn texts(p: PWSTR) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = p;
    while !at.is_null() && out.len() < 256 {
        let s = text(at);
        if s.is_empty() {
            break;
        }
        // SAFETY: behind each text comes its zero and then the next one, up to the empty one.
        at = PWSTR(unsafe { at.0.add(s.encode_utf16().count() + 1) });
        out.push(s);
    }
    out
}

/// The program in a command line: in quotation marks, or up to its ending.
pub fn program_of(command: &str) -> PathBuf {
    let c = command.trim();
    let p = if let Some(rest) = c.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else {
        let low = c.to_ascii_lowercase();
        low.find(".exe").map_or_else(|| c.split(' ').next().unwrap_or(""), |i| &c[..i + 4])
    };
    PathBuf::from(p)
}

pub fn details(name: &str) -> Result<Details, String> {
    let read = SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS;
    // The innermost services of Windows don't tell everyone who depends on them; the others say it themselves.
    let (s, asked) = match open(name, read | SERVICE_ENUMERATE_DEPENDENTS) {
        Ok(s) => (s, true),
        Err(_) => (open(name, read).map_err(|e| why(&e))?, false),
    };
    let mut d = Details { name: name.to_string(), ..Default::default() };
    // SAFETY: every buffer is as large as Windows asked for, is aligned for the structure at its beginning, and lives
    // until the texts in it have been copied.
    unsafe {
        let mut need = 0;
        let _ = QueryServiceConfigW(s.0, None, 0, &mut need);
        let mut buf = vec![0u64; need as usize / 8 + 1];
        let c = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        QueryServiceConfigW(s.0, Some(c), need, &mut need).map_err(|e| why(&e))?;
        d.display = text((*c).lpDisplayName);
        d.command = text((*c).lpBinaryPathName);
        d.account = text((*c).lpServiceStartName);
        d.start = (*c).dwStartType.0;
        d.needs = texts((*c).lpDependencies);

        let more = |what: SERVICE_CONFIG| -> Option<Vec<u64>> {
            let mut need = 0;
            let _ = QueryServiceConfig2W(s.0, what, None, &mut need);
            let mut buf = vec![0u64; need as usize / 8 + 1];
            let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8);
            (need > 0 && QueryServiceConfig2W(s.0, what, Some(bytes), &mut need).is_ok()).then_some(buf)
        };
        if let Some(b) = more(SERVICE_CONFIG_DESCRIPTION) {
            d.about = text((*b.as_ptr().cast::<SERVICE_DESCRIPTIONW>()).lpDescription);
        }
        if let Some(b) = more(SERVICE_CONFIG_DELAYED_AUTO_START_INFO) {
            d.late = (*b.as_ptr().cast::<SERVICE_DELAYED_AUTO_START_INFO>()).fDelayedAutostart.as_bool();
        }
        let mut st = SERVICE_STATUS::default();
        if QueryServiceStatus(s.0, &mut st).is_ok() {
            d.state = st.dwCurrentState.0;
            d.can_stop = st.dwControlsAccepted & SERVICE_ACCEPT_STOP != 0;
            d.can_pause = st.dwControlsAccepted & SERVICE_ACCEPT_PAUSE_CONTINUE != 0;
        }
        let (mut need, mut n) = (0, 0);
        let _ = EnumDependentServicesW(s.0, SERVICE_STATE_ALL, None, 0, &mut need, &mut n);
        if need > 0 {
            let mut buf = vec![0u64; need as usize / 8 + 1];
            let list = buf.as_mut_ptr().cast::<ENUM_SERVICE_STATUSW>();
            if EnumDependentServicesW(s.0, SERVICE_STATE_ALL, Some(list), need, &mut need, &mut n).is_ok() {
                d.needed_by = std::slice::from_raw_parts(list, n as usize)
                    .iter()
                    .map(|e| (text(e.lpServiceName), text(e.lpDisplayName), e.ServiceStatus.dwCurrentState == SERVICE_RUNNING))
                    .collect();
            }
        }
    }
    if !asked {
        d.needed_by = who_needs(name);
    }
    d.program = program_of(&d.command);
    Ok(d)
}

/// What a service says it needs.
fn needs_of(name: &str) -> Vec<String> {
    let Ok(s) = open(name, SERVICE_QUERY_CONFIG) else { return Vec::new() };
    // SAFETY: the buffer is as large as Windows asked for, is aligned for the structure at its beginning, and lives
    // until the texts in it have been copied.
    unsafe {
        let mut need = 0;
        let _ = QueryServiceConfigW(s.0, None, 0, &mut need);
        let mut buf = vec![0u64; need as usize / 8 + 1];
        let c = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        if QueryServiceConfigW(s.0, Some(c), need, &mut need).is_err() {
            return Vec::new();
        }
        texts((*c).lpDependencies)
    }
}

/// Everything that needs `name`, directly or through another service. Each one comes after those that need it, as
/// Windows lists them, so that they can be stopped in this order.
fn who_needs(name: &str) -> Vec<(String, String, bool)> {
    fn visit(name: &str, all: &[(Vec<String>, super::data::ServiceRow)], seen: &mut [bool], out: &mut Vec<(String, String, bool)>) {
        for (i, (needs, r)) in all.iter().enumerate() {
            if !seen[i] && needs.iter().any(|x| x.eq_ignore_ascii_case(name)) {
                seen[i] = true;
                visit(&r.name, all, seen, out);
                out.push((r.name.clone(), r.display.clone(), r.running));
            }
        }
    }
    let all: Vec<_> = super::data::list_services().into_iter().map(|r| (needs_of(&r.name), r)).collect();
    let mut out = Vec::new();
    visit(name, &all, &mut vec![false; all.len()], &mut out);
    out
}

fn why(e: &windows::core::Error) -> String {
    match e.code().0 as u32 & 0xFFFF {
        5 => "Windows needs administrator rights for this".into(),
        1051 => "Other running services need this one".into(),
        1052 | 1061 => "This service can't be controlled right now".into(),
        1053 => "The service did not answer in time".into(),
        1056 => "The service is running already".into(),
        1058 => "The service is disabled. Allow it to start first.".into(),
        1060 => "This service is not there any more".into(),
        1062 => "The service is not running".into(),
        1068 | 1075 => "A service that this one needs could not start".into(),
        1069 => "The service could not sign in with its account".into(),
        c => format!("Windows reported error {c}"),
    }
}

/// Services Windows can't do without. They are never stopped or disabled from here.
pub fn vital(name: &str) -> bool {
    const VITAL: [&str; 20] = [
        "rpcss", "rpceptmapper", "dcomlaunch", "lsm", "samss", "power", "plugplay", "brokerinfrastructure", "systemeventsbroker", "coremessagingregistrar",
        "schedule", "profsvc", "userManager", "gpsvc", "eventlog", "keyiso", "winmgmt", "cryptsvc", "mpssvc", "bfe",
    ];
    VITAL.iter().any(|v| v.eq_ignore_ascii_case(name))
}

fn wait(s: &Handle, want: SERVICE_STATUS_CURRENT_STATE) -> Result<(), String> {
    for _ in 0..150 {
        let mut st = SERVICE_STATUS::default();
        // SAFETY: `st` lives for the call.
        unsafe { QueryServiceStatus(s.0, &mut st) }.map_err(|e| why(&e))?;
        if st.dwCurrentState == want {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Err("The service did not answer in time".into())
}

pub fn start(name: &str) -> Result<(), String> {
    let s = open(name, SERVICE_START | SERVICE_QUERY_STATUS).map_err(|e| why(&e))?;
    // SAFETY: a service without arguments.
    unsafe { StartServiceW(s.0, None) }.map_err(|e| why(&e))?;
    wait(&s, SERVICE_RUNNING)
}

fn control(name: &str, what: u32, want: SERVICE_STATUS_CURRENT_STATE, access: u32) -> Result<(), String> {
    let s = open(name, access | SERVICE_QUERY_STATUS).map_err(|e| why(&e))?;
    let mut st = SERVICE_STATUS::default();
    // SAFETY: `st` lives for the call.
    unsafe { ControlService(s.0, what, &mut st) }.map_err(|e| why(&e))?;
    wait(&s, want)
}

pub fn pause(name: &str, on: bool) -> Result<(), String> {
    if on {
        control(name, SERVICE_CONTROL_PAUSE, SERVICE_PAUSED, SERVICE_PAUSE_CONTINUE)
    } else {
        control(name, SERVICE_CONTROL_CONTINUE, SERVICE_RUNNING, SERVICE_PAUSE_CONTINUE)
    }
}

/// Stops a service and first those that need it. Returns the names in the order they were stopped, for starting them
/// again. When one of them refuses, the others are started again.
pub fn stop(name: &str) -> Result<Vec<String>, String> {
    let d = details(name)?;
    // Windows lists them so that each one comes before those it needs itself.
    let mut order: Vec<String> = d.needed_by.iter().filter(|n| n.2).map(|n| n.0.clone()).collect();
    order.push(name.to_string());
    if let Some(v) = order.iter().find(|n| vital(n)) {
        return Err(format!("Windows can't do without {v}"));
    }
    let mut done: Vec<String> = Vec::new();
    for n in order {
        if let Err(e) = control(&n, SERVICE_CONTROL_STOP, SERVICE_STOPPED, SERVICE_STOP) {
            // The one that did not answer may have stopped meanwhile.
            let _ = start(&n);
            for back in done.iter().rev() {
                let _ = start(back);
            }
            if details(&n).is_ok_and(|d| d.state != SERVICE_RUNNING.0) {
                return Err(format!("{e}. {n} may still stop a little later"));
            }
            return Err(e);
        }
        done.push(n);
    }
    Ok(done)
}

/// Stops a service and everything that needs it, and starts all of it again.
pub fn restart(name: &str) -> Result<(), String> {
    let stopped = stop(name)?;
    let failed: Vec<&String> = stopped.iter().rev().filter(|n| start(n).is_err()).collect();
    match failed.first() {
        None => Ok(()),
        Some(n) => Err(format!("{n} did not start again")),
    }
}

/// One change, as it is noted for undoing it.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// Seconds since 1970.
    pub at: i64,
    pub name: String,
    pub before: (u32, bool),
    pub after: (u32, bool),
}

impl Change {
    pub fn line(&self) -> String {
        let f = |(s, late): (u32, bool)| format!("{s}{}", if late { "L" } else { "" });
        format!("{}\t{}\t{}\t{}", self.at, self.name, f(self.before), f(self.after))
    }
    pub fn from_line(l: &str) -> Option<Self> {
        let mut p = l.trim_end().split('\t');
        let kind = |s: &str| {
            let n: u32 = s.trim_end_matches('L').parse().ok()?;
            (2..=4).contains(&n).then_some((n, s.ends_with('L')))
        };
        let c = Self { at: p.next()?.parse().ok()?, name: p.next()?.to_string(), before: kind(p.next()?)?, after: kind(p.next()?)? };
        (p.next().is_none() && !c.name.is_empty()).then_some(c)
    }
}

pub fn changes_file() -> PathBuf {
    crate::log::exe_dir().join("service-changes.txt")
}

/// What was changed from here, the newest first.
pub fn changes(file: &Path) -> Vec<Change> {
    let mut v: Vec<Change> = std::fs::read_to_string(file).unwrap_or_default().lines().filter_map(Change::from_line).collect();
    v.reverse();
    v
}

/// The start of a service, as Windows writes it: 2 automatic (perhaps later), 3 manual, 4 disabled.
fn write_start(name: &str, (kind, late): (u32, bool)) -> Result<(), String> {
    let s = open(name, SERVICE_CHANGE_CONFIG).map_err(|e| why(&e))?;
    let same = SERVICE_NO_CHANGE;
    // SAFETY: "no change" for everything else; the structure lives for the call.
    unsafe {
        ChangeServiceConfigW(s.0, ENUM_SERVICE_TYPE(same), SERVICE_START_TYPE(kind), SERVICE_ERROR(same), PCWSTR::null(), PCWSTR::null(), None, PCWSTR::null(), PCWSTR::null(), PCWSTR::null(), PCWSTR::null())
            .map_err(|e| why(&e))?;
        if kind == 2 {
            let info = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: late.into() };
            ChangeServiceConfig2W(s.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some(std::ptr::from_ref(&info).cast())).map_err(|e| why(&e))?;
        }
    }
    Ok(())
}

/// Changes how a service starts. What it was before is written down first; without that note nothing is changed.
pub fn set_start(name: &str, kind: StartType, late: bool, file: &Path) -> Result<Change, String> {
    if vital(name) {
        return Err(format!("Windows can't do without {name}"));
    }
    let d = details(name)?;
    let after = (match kind { StartType::Auto => 2, StartType::Manual => 3, StartType::Disabled => 4 }, late && kind == StartType::Auto);
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs() as i64);
    let c = Change { at, name: name.to_string(), before: (d.start, d.late), after };
    if !(2..=4).contains(&d.start) {
        return Err("Drivers and parts of Windows are not changed here".into());
    }
    use std::io::Write;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .and_then(|mut f| writeln!(f, "{}", c.line()).and_then(|()| f.sync_all()))
        .map_err(|_| "Not changed: the note for undoing it could not be written".to_string())?;
    write_start(name, after)?;
    Ok(c)
}

pub fn undo(c: &Change) -> Result<(), String> {
    write_start(&c.name, c.before)
}
