//! Windows Update through its documented interface (Windows Update Agent). Looking for updates needs no special
//! rights; downloading and installing does, so that part runs in a second copy of Settings after Windows asked for
//! permission. The update service, its schedule and its settings stay as they are.

use crate::updates::kinds::{Installed, Step, WinUpdate, WinUpdateHistory, Work};
use crate::updates::texts::download_text;
use windows::core::{IUnknown, Ref, BSTR};
use windows::Win32::Foundation::{VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::UpdateAgent::{
    orcAborted, orcFailed, orcInProgress, orcSucceeded, orcSucceededWithErrors, uoUninstallation, IDownloadCompletedCallback,
    IDownloadCompletedCallbackArgs, IDownloadCompletedCallback_Impl, IDownloadJob, IDownloadProgressChangedCallback,
    IDownloadProgressChangedCallbackArgs, IDownloadProgressChangedCallback_Impl, IInstallationCompletedCallback,
    IInstallationCompletedCallbackArgs, IInstallationCompletedCallback_Impl, IInstallationJob, IInstallationProgressChangedCallback,
    IInstallationProgressChangedCallbackArgs, IInstallationProgressChangedCallback_Impl, IUpdate, IUpdate3, IUpdateCollection, IUpdateSession,
    UpdateCollection, UpdateSession,
};

const APP_ID: &str = "AetherRS";
/// Neither installed nor hidden by the user.
const WANTED: &str = "IsInstalled=0 and IsHidden=0";

/// Format an OLE Automation `DATE` (days since 1899-12-30) as `"YYYY-MM-DD"`.
pub fn format_ole_date(ole_days: f64) -> String {
    if !ole_days.is_finite() || ole_days < 1.0 {
        return String::new();
    }
    // 1970-01-01 is OLE Automation day 25569.
    let z = (ole_days.floor() as i64) - 25_569 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

/// Query real Windows Update installation history via `IUpdateSearcher::QueryHistory` (no admin rights needed).
pub fn history(limit: i32) -> Result<Vec<WinUpdateHistory>, String> {
    let _com = Com::start();
    // SAFETY: COM calls on objects created on this thread.
    unsafe {
        let s: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER).map_err(text)?;
        let _ = s.SetClientApplicationID(&BSTR::from(APP_ID));
        let q = s.CreateUpdateSearcher().map_err(text)?;
        let total = q.GetTotalHistoryCount().map_err(text)?;
        let take = total.min(limit.max(0));
        if take <= 0 {
            return Ok(Vec::new());
        }
        let col = q.QueryHistory(0, take).map_err(text)?;
        let n = col.Count().map_err(text)?;
        let mut out = Vec::with_capacity(n as usize);
        for i in 0..n {
            let Ok(entry) = col.get_Item(i) else { continue };
            let title = entry.Title().map(|t| t.to_string()).unwrap_or_default();
            let title = title.trim().to_string();
            if title.is_empty() {
                continue;
            }
            let date = entry.Date().map(format_ole_date).unwrap_or_default();
            let uninst = entry.Operation().map(|o| o == uoUninstallation).unwrap_or(false);
            let hr = entry.HResult().unwrap_or(0) as u32;
            let (status, failed) = match entry.ResultCode() {
                Ok(c) if c == orcSucceeded => (if uninst { "Uninstalled".into() } else { "Installed".into() }, false),
                Ok(c) if c == orcSucceededWithErrors => ("Installed with warnings".into(), false),
                Ok(c) if c == orcFailed => (format!("Failed (0x{hr:08X})"), true),
                Ok(c) if c == orcAborted => ("Cancelled".into(), true),
                Ok(c) if c == orcInProgress => ("In progress".into(), false),
                _ => ("Unknown".into(), false),
            };
            out.push(WinUpdateHistory { title, date, status, failed });
        }
        Ok(out)
    }
}

struct Com(bool);

impl Com {
    fn start() -> Self {
        // SAFETY: paired with CoUninitialize in Drop only when this call succeeded, on the same thread.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: pairs with successful CoInitializeEx in start().
            unsafe { CoUninitialize() };
        }
    }
}

/// Windows Update's common errors in plain words.
pub fn error_text(code: u32) -> String {
    match code {
        0x8024_402C | 0x8024_401C | 0x8024_4022 | 0x8007_2EE7 | 0x8007_2EFD | 0x8007_2EE2 | 0x8024_4019 => {
            "Windows Update can't be reached. Check your internet connection.".into()
        }
        0x8007_0422 => "The Windows Update service is turned off.".into(),
        0x8024_001E | 0x8024_000B => "The search was stopped. Try again.".into(),
        0x8024_0016 => "Another installation is running. Try again when it is done.".into(),
        0x8024_002E | 0x8024_0044 => "Your organization manages the updates of this PC.".into(),
        0x8007_0070 => "There isn't enough free space on the drive.".into(),
        c => format!("Windows Update reported error 0x{c:08X}"),
    }
}

fn text(e: windows::core::Error) -> String {
    error_text(e.code().0 as u32)
}

unsafe fn search(online: bool) -> windows::core::Result<(IUpdateSession, IUpdateCollection)> {
    let s: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER)?;
    s.SetClientApplicationID(&BSTR::from(APP_ID))?;
    let q = s.CreateUpdateSearcher()?;
    q.SetOnline(if online { VARIANT_TRUE } else { VARIANT_FALSE })?;
    let r = q.Search(&BSTR::from(WANTED))?;
    let u = r.Updates()?;
    Ok((s, u))
}

unsafe fn is_optional(u: &IUpdate) -> bool {
    use windows::core::Interface;
    u.cast::<IUpdate3>().and_then(|u| u.BrowseOnly()).map(|b| b.as_bool()).unwrap_or(false)
}

/// Ask Windows Update for updates. Takes from a few seconds to minutes; call it on a worker thread.
pub fn check() -> Result<Vec<WinUpdate>, String> {
    let _com = Com::start();
    // SAFETY: COM calls on objects of this thread.
    unsafe {
        let (_s, all) = search(true).map_err(text)?;
        let n = all.Count().map_err(text)?;
        Ok((0..n)
            .filter_map(|i| all.get_Item(i).ok())
            .map(|u| WinUpdate {
                title: u.Title().map(|t| t.to_string()).unwrap_or_default(),
                downloaded: u.IsDownloaded().map(|b| b.as_bool()).unwrap_or(false),
                optional: is_optional(&u),
            })
            .collect())
    }
}

/// What the installing copy needs from outside.
pub struct Hooks<'a> {
    pub say: &'a dyn Fn(Report),
    /// The user wants it to pause.
    pub held: &'a dyn Fn() -> bool,
    pub can_hold: bool,
    /// Nobody is there any more to let it go on.
    pub gone: &'a dyn Fn() -> bool,
    pub awake: &'a dyn Fn(bool),
}

/// Windows tells its progress to an object. We ask for it instead, so this one only has to be there.
#[windows::core::implement(IDownloadProgressChangedCallback, IDownloadCompletedCallback, IInstallationProgressChangedCallback, IInstallationCompletedCallback)]
struct Quiet;

impl IDownloadProgressChangedCallback_Impl for Quiet_Impl {
    fn Invoke(&self, _: Ref<'_, IDownloadJob>, _: Ref<'_, IDownloadProgressChangedCallbackArgs>) -> windows::core::Result<()> {
        Ok(())
    }
}
impl IDownloadCompletedCallback_Impl for Quiet_Impl {
    fn Invoke(&self, _: Ref<'_, IDownloadJob>, _: Ref<'_, IDownloadCompletedCallbackArgs>) -> windows::core::Result<()> {
        Ok(())
    }
}
impl IInstallationProgressChangedCallback_Impl for Quiet_Impl {
    fn Invoke(&self, _: Ref<'_, IInstallationJob>, _: Ref<'_, IInstallationProgressChangedCallbackArgs>) -> windows::core::Result<()> {
        Ok(())
    }
}
impl IInstallationCompletedCallback_Impl for Quiet_Impl {
    fn Invoke(&self, _: Ref<'_, IInstallationJob>, _: Ref<'_, IInstallationCompletedCallbackArgs>) -> windows::core::Result<()> {
        Ok(())
    }
}

fn bytes(d: windows::Win32::Foundation::DECIMAL) -> u64 {
    // SAFETY: every bit pattern is a valid number in these unions.
    let (low, scale) = unsafe { (d.Anonymous2.Lo64, d.Anonymous1.Anonymous.scale) };
    low / 10u64.pow(scale.min(19) as u32)
}

/// Where the whole installation is, in thousandths: a download counts for the first half of its update.
pub fn overall(at: usize, count: usize, installing: bool, part: u16) -> u16 {
    let own = part.min(1000) as usize / 2 + if installing { 500 } else { 0 };
    ((at * 1000 + own) / count.max(1)).min(1000) as u16
}

/// One update on its way.
struct One<'a> {
    hooks: &'a Hooks<'a>,
    title: String,
    at: usize,
    count: usize,
}

const TICK: std::time::Duration = std::time::Duration::from_millis(300);

impl One<'_> {
    fn tell(&self, all: &str, installing: bool, step: Step) {
        let part = match &step {
            Step::Working(w) => w.part.unwrap_or(0),
            Step::Paused(p) => p.unwrap_or(0),
            _ => 1000,
        };
        let text = if self.count > 1 { format!("{all} ({} of {})", self.at + 1, self.count) } else { all.to_string() };
        // During the last installation there is nothing left that could wait.
        let can_pause = self.hooks.can_hold && !(installing && self.at + 1 >= self.count);
        (self.hooks.say)(Report { all: Work { text, part: Some(overall(self.at, self.count, installing, part)), can_pause }, one: Some((self.title.clone(), step)) });
    }

    /// Stays here while it is paused. False when nobody can let it go on.
    fn may_go(&self, installing: bool, part: Option<u16>) -> bool {
        if !(self.hooks.held)() {
            return true;
        }
        self.tell("Paused", installing, Step::Paused(part));
        (self.hooks.awake)(false);
        while (self.hooks.held)() {
            if (self.hooks.gone)() {
                return false;
            }
            std::thread::sleep(TICK);
        }
        (self.hooks.awake)(true);
        true
    }

    /// Some(success), or None when it was paused and nobody is there any more. Windows keeps what it has downloaded.
    unsafe fn download(&self, s: &IUpdateSession, u: &IUpdate, col: &IUpdateCollection) -> windows::core::Result<Option<bool>> {
        let mut last = 0;
        loop {
            if !self.may_go(false, Some(last)) {
                return Ok(None);
            }
            if u.IsDownloaded()?.as_bool() {
                return Ok(Some(true));
            }
            let d = s.CreateUpdateDownloader()?;
            d.SetUpdates(col)?;
            let quiet: IUnknown = Quiet.into();
            let job = d.BeginDownload(&quiet, &quiet, &Default::default())?;
            let mut stopped = false;
            while !job.IsCompleted()?.as_bool() {
                if !stopped && (self.hooks.held)() {
                    stopped = true;
                    let _ = job.RequestAbort();
                }
                if let Ok(p) = job.GetProgress() {
                    last = (p.PercentComplete().unwrap_or(0).clamp(0, 100) * 10) as u16;
                    let text = if stopped { "Pausing…".into() } else { download_text(last, p.TotalBytesToDownload().map_or(0, bytes)) };
                    self.tell("Downloading", false, Step::Working(Work { text, part: Some(last), can_pause: false }));
                }
                std::thread::sleep(TICK);
            }
            let code = d.EndDownload(&job)?.ResultCode()?;
            let _ = job.CleanUp();
            if code == orcSucceeded || code == orcSucceededWithErrors {
                return Ok(Some(true));
            }
            if !stopped {
                return Ok(Some(false));
            }
        }
    }

    /// (success, restart). Once it has begun, an installation is not interrupted.
    unsafe fn install(&self, s: &IUpdateSession, col: &IUpdateCollection) -> windows::core::Result<(bool, bool)> {
        let ins = s.CreateUpdateInstaller()?;
        ins.SetUpdates(col)?;
        let quiet: IUnknown = Quiet.into();
        let job = ins.BeginInstall(&quiet, &quiet, &Default::default())?;
        while !job.IsCompleted()?.as_bool() {
            if let Ok(p) = job.GetProgress() {
                let part = (p.PercentComplete().unwrap_or(0).clamp(0, 100) * 10) as u16;
                let text = if part == 0 { "Installing…".to_string() } else { format!("Installing, {}%", part / 10) };
                let wait = (self.hooks.held)() && self.at + 1 < self.count;
                self.tell(if wait { "Pausing after this update" } else { "Installing" }, true, Step::Working(Work { text, part: Some(part), can_pause: false }));
            }
            std::thread::sleep(TICK);
        }
        let r = ins.EndInstall(&job)?;
        let _ = job.CleanUp();
        let code = r.ResultCode()?;
        Ok((code == orcSucceeded || code == orcSucceededWithErrors, r.RebootRequired()?.as_bool()))
    }

    unsafe fn run(&self, s: &IUpdateSession, u: &IUpdate) -> windows::core::Result<Option<(bool, bool)>> {
        if !u.EulaAccepted()?.as_bool() {
            u.AcceptEula()?;
        }
        let col: IUpdateCollection = CoCreateInstance(&UpdateCollection, None, CLSCTX_INPROC_SERVER)?;
        col.Add(u)?;
        match self.download(s, u, &col)? {
            None => return Ok(None),
            Some(false) => return Ok(Some((false, false))),
            Some(true) => {}
        }
        if !self.may_go(true, None) {
            return Ok(None);
        }
        self.install(s, &col).map(Some)
    }
}

/// Download and install everything that is not optional. Needs administrator rights.
pub fn install(hooks: &Hooks) -> Result<Installed, String> {
    let _com = Com::start();
    let mut out = Installed::default();
    // SAFETY: COM calls on objects of this thread.
    unsafe {
        (hooks.say)(Report { all: "Looking for updates…".into(), one: None });
        let (s, all) = search(true).map_err(text)?;
        let n = all.Count().map_err(text)?;
        let todo: Vec<IUpdate> = (0..n).filter_map(|i| all.get_Item(i).ok()).filter(|u| !is_optional(u)).collect();
        for (at, u) in todo.iter().enumerate() {
            let one = One { hooks, title: u.Title().map(|t| t.to_string()).unwrap_or_default(), at, count: todo.len() };
            let step = match one.run(&s, u) {
                Ok(None) => {
                    out.stopped = true;
                    break;
                }
                Ok(Some((true, restart))) => {
                    out.done += 1;
                    out.restart |= restart;
                    Step::Done { restart }
                }
                Ok(Some((false, _))) => {
                    out.failed += 1;
                    Step::Failed("This update failed. Windows will try again later.".into())
                }
                Err(e) => {
                    crate::log::log(&format!("windows update: {}: 0x{:08X}", one.title, e.code().0 as u32));
                    out.failed += 1;
                    Step::Failed(text(e))
                }
            };
            one.tell("Installing", true, step);
        }
    }
    Ok(out)
}

/// What the installing copy tells: the whole installation, and the update it works on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub all: Work,
    pub one: Option<(String, Step)>,
}

pub(crate) const SEP: char = '\u{1F}';

impl Report {
    pub fn write(&self) -> String {
        let part = |p: Option<u16>| p.map_or(String::new(), |p| p.to_string());
        let mut v = vec![self.all.text.clone(), part(self.all.part), u8::from(self.all.can_pause).to_string()];
        if let Some((title, s)) = &self.one {
            v.push(title.clone());
            v.extend(match s {
                Step::Working(w) => ["w".into(), part(w.part), w.text.clone()],
                Step::Paused(p) => ["p".into(), part(*p), String::new()],
                Step::Done { restart } => ["d".into(), String::new(), u8::from(*restart).to_string()],
                Step::Failed(e) => ["f".into(), String::new(), e.clone()],
            });
        }
        v.join(&SEP.to_string())
    }

    pub fn read(line: &str) -> Report {
        let v: Vec<&str> = line.split(SEP).collect();
        let get = |i: usize| v.get(i).copied().unwrap_or("");
        let part = |i: usize| get(i).parse::<u16>().ok().map(|p| p.min(1000));
        let step = match get(4) {
            "w" => Some(Step::Working(Work { text: get(6).into(), part: part(5), can_pause: false })),
            "p" => Some(Step::Paused(part(5))),
            "d" => Some(Step::Done { restart: get(6) == "1" }),
            "f" => Some(Step::Failed(get(6).into())),
            _ => None,
        };
        Report { all: Work { text: get(0).into(), part: part(1), can_pause: get(2) == "1" }, one: step.map(|s| (get(3).to_string(), s)) }
    }
}

#[cfg(test)]
mod tests {
    use super::format_ole_date;

    #[test]
    fn formats_ole_automation_dates() {
        assert_eq!(format_ole_date(25_569.0), "1970-01-01");
        assert_eq!(format_ole_date(46_000.5), "2025-12-09");
        assert_eq!(format_ole_date(0.0), "");
        assert_eq!(format_ole_date(f64::NAN), "");
    }
}
