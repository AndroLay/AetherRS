//! Windows Update through its documented interface (Windows Update Agent). Looking for updates needs no special
//! rights; downloading and installing does, so that part runs in a second copy of Settings after Windows asked for
//! permission. The update service, its schedule and its settings stay as they are.

use windows::core::BSTR;
use windows::Win32::Foundation::{VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::UpdateAgent::{
    orcSucceeded, orcSucceededWithErrors, IUpdate, IUpdate3, IUpdateCollection, IUpdateSession, UpdateCollection, UpdateSession,
};

const APP_ID: &str = "AetherRS";
/// Neither installed nor hidden by the user.
const WANTED: &str = "IsInstalled=0 and IsHidden=0";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WinUpdate {
    pub title: String,
    pub downloaded: bool,
    /// Windows offers it under "Optional updates" and does not install it by itself.
    pub optional: bool,
}

struct Com;

impl Com {
    fn start() -> Self {
        // SAFETY: paired with CoUninitialize in Drop, on the same thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Com
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: pairs with start().
        unsafe { CoUninitialize() };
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

/// What the installing copy reports: finished updates, failed ones, and whether a restart is needed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    pub done: u32,
    pub failed: u32,
    pub restart: bool,
}

/// Download and install everything that is not optional. Needs administrator rights.
pub fn install(say: impl Fn(String)) -> Result<Installed, String> {
    let _com = Com::start();
    let mut out = Installed::default();
    // SAFETY: COM calls on objects of this thread.
    unsafe {
        say("Looking for updates…".into());
        let (s, all) = search(true).map_err(text)?;
        let n = all.Count().map_err(text)?;
        let todo: Vec<IUpdate> = (0..n).filter_map(|i| all.get_Item(i).ok()).filter(|u| !is_optional(u)).collect();
        for (i, u) in todo.iter().enumerate() {
            let title = u.Title().map(|t| t.to_string()).unwrap_or_default();
            let at = if todo.len() > 1 { format!(" ({} of {})", i + 1, todo.len()) } else { String::new() };
            let one = || -> windows::core::Result<(bool, bool)> {
                if !u.EulaAccepted()?.as_bool() {
                    u.AcceptEula()?;
                }
                let col: IUpdateCollection = CoCreateInstance(&UpdateCollection, None, CLSCTX_INPROC_SERVER)?;
                col.Add(u)?;
                if !u.IsDownloaded()?.as_bool() {
                    say(format!("Downloading{at}: {title}"));
                    let d = s.CreateUpdateDownloader()?;
                    d.SetUpdates(&col)?;
                    let code = d.Download()?.ResultCode()?;
                    if code != orcSucceeded && code != orcSucceededWithErrors {
                        return Ok((false, false));
                    }
                }
                say(format!("Installing{at}: {title}"));
                let ins = s.CreateUpdateInstaller()?;
                ins.SetUpdates(&col)?;
                let r = ins.Install()?;
                let code = r.ResultCode()?;
                Ok((code == orcSucceeded || code == orcSucceededWithErrors, r.RebootRequired()?.as_bool()))
            };
            match one() {
                Ok((ok, restart)) => {
                    out.done += ok as u32;
                    out.failed += !ok as u32;
                    out.restart |= restart;
                }
                Err(e) => {
                    crate::log::log(&format!("windows update: {title}: 0x{:08X}", e.code().0 as u32));
                    out.failed += 1;
                }
            }
        }
    }
    Ok(out)
}
