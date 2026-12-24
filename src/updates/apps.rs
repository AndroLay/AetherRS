//! Updates of installed programs through the Windows Package Manager (winget), which is part of Windows 11.
//! Its COM interface is used, not its command line: no window, no text to take apart, real progress.

use super::winget_api::Microsoft::Management::Deployment as wg;
use super::fetch::{self, Got, Stop};
use super::Work;
use std::sync::{mpsc, Arc, Mutex};
use windows::core::{Interface, GUID};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED};

const CLSID_MANAGER: GUID = GUID::from_u128(0xc53a4f16_787e_42a4_b304_29effb4bf597);
const CLSID_FIND: GUID = GUID::from_u128(0x572ded96_9c60_4526_8f92_ee7d91d38c1a);
const CLSID_COMPOSITE: GUID = GUID::from_u128(0x526534b8_7e46_47c8_8416_b1685c327d37);
const CLSID_INSTALL: GUID = GUID::from_u128(0x1095f097_eb96_453b_b4e6_1613637f3b14);

/// A program with a newer version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppUpdate {
    pub id: String,
    pub name: String,
    pub from: String,
    pub to: String,
    /// Comes from the Microsoft Store.
    pub store: bool,
    /// "user" or "machine" when winget knows how it is installed.
    pub scope: String,
}

/// COM for the length of one job on a worker thread.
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

/// Windows can only pass winget's objects between programs when it finds the description of their interfaces next to
/// the program that asks. The file is part of this program and is put there when it is missing or older.
fn put_description() {
    const NAME: &str = "Microsoft.Management.Deployment.winmd";
    static FILE: &[u8] = include_bytes!("../../assets/winget/Microsoft.Management.Deployment.winmd");
    let path = crate::log::exe_dir().join(NAME);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() == FILE.len() as u64) {
        return;
    }
    // Written beside it first: another AetherRS program may be reading at the same moment.
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::write(&tmp, FILE).and_then(|()| std::fs::rename(&tmp, &path)).is_err() {
        let _ = std::fs::remove_file(&tmp);
        crate::log::log("app updates: the winget interface description could not be written");
    }
}

fn manager() -> Result<wg::PackageManager, String> {
    put_description();
    // Right after signing in, or while Windows renews its App Installer, the class is unknown for a moment
    // (0x80040154): asked again a little later, it is there.
    let mut got = make(&CLSID_MANAGER);
    for wait in [700, 2_000, 5_000] {
        match &got {
            Err(e) if matches!(e.code().0 as u32, 0x8004_0154 | 0x8008_0005 | 0x8007_06BA) => {
                std::thread::sleep(std::time::Duration::from_millis(wait));
                got = make(&CLSID_MANAGER);
            }
            _ => break,
        }
    }
    got.map_err(|e| {
        crate::log::log(&format!("app updates: the package manager did not start, 0x{:08X}", e.code().0 as u32));
        NO_WINGET.to_string()
    })
}

fn make<T: Interface>(clsid: &GUID) -> windows::core::Result<T> {
    // A program with administrator rights only finds a class of the Store when it says that it may be one of the user.
    const OF_THE_USER: CLSCTX = CLSCTX(0x0400_0000);
    // SAFETY: documented classes of the Windows Package Manager.
    unsafe { CoCreateInstance(clsid, None, CLSCTX_LOCAL_SERVER).or_else(|_| CoCreateInstance(clsid, None, CLSCTX_LOCAL_SERVER | OF_THE_USER)) }
}

const NO_WINGET: &str = "The Windows Package Manager isn't available. Update \"App Installer\" in the Microsoft Store.";

/// Everything installed, matched with the given online catalogs.
fn installed(m: &wg::PackageManager, catalogs: &[wg::PredefinedPackageCatalog]) -> Result<Vec<wg::CatalogPackage>, String> {
    let text = |e: windows::core::Error| format!("Couldn't read the installed apps (0x{:08X})", e.code().0 as u32);
    let opt: wg::CreateCompositePackageCatalogOptions = make(&CLSID_COMPOSITE).map_err(text)?;
    for c in catalogs {
        let r = m.GetPredefinedPackageCatalog(*c).map_err(text)?;
        opt.Catalogs().and_then(|v| v.Append(&r)).map_err(text)?;
    }
    opt.SetCompositeSearchBehavior(wg::CompositeSearchBehavior::LocalCatalogs).map_err(text)?;
    let con = m.CreateCompositePackageCatalog(&opt).and_then(|c| c.Connect()).map_err(text)?;
    if con.Status().map_err(text)? != wg::ConnectResultStatus::Ok {
        return Err("Couldn't reach the app catalog. Check your internet connection.".into());
    }
    let find: wg::FindPackagesOptions = make(&CLSID_FIND).map_err(text)?;
    let found = con.PackageCatalog().and_then(|c| c.FindPackages(&find)).map_err(text)?;
    let list = found.Matches().map_err(text)?;
    let n = list.Size().map_err(text)?;
    Ok((0..n).filter_map(|i| list.GetAt(i).and_then(|x| x.CatalogPackage()).ok()).collect())
}

/// With the Store when it can be reached, otherwise only the main catalog.
fn installed_any(m: &wg::PackageManager) -> Result<Vec<wg::CatalogPackage>, String> {
    use wg::PredefinedPackageCatalog as C;
    installed(m, &[C::OpenWindowsCatalog, C::MicrosoftStore]).or_else(|_| installed(m, &[C::OpenWindowsCatalog]))
}

/// Store products have ids like `9NBLGGH4NNS1` or `XP89DCGQ3K6VLD`, catalog ones `Vendor.Product`.
pub fn is_store_id(id: &str) -> bool {
    id.len() >= 12 && !id.contains('.') && id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn describe(p: &wg::CatalogPackage) -> Option<AppUpdate> {
    if !p.IsUpdateAvailable().unwrap_or(false) {
        return None;
    }
    let id = p.Id().ok()?.to_string();
    let from = p.InstalledVersion().and_then(|v| v.Version()).map(|v| v.to_string()).unwrap_or_default();
    // Without a known version winget offers the same "update" again and again.
    if from.is_empty() || from.eq_ignore_ascii_case("unknown") {
        return None;
    }
    let to = p.DefaultInstallVersion().and_then(|v| v.Version()).map(|v| v.to_string()).unwrap_or_default();
    let name = p.Name().map(|v| v.to_string()).unwrap_or_else(|_| id.clone());
    let scope = p.InstalledVersion().and_then(|v| v.GetMetadata(wg::PackageVersionMetadataField::InstalledScope)).map(|s| s.to_string().to_lowercase()).unwrap_or_default();
    Some(AppUpdate { scope, store: is_store_id(&id), id, name, from, to })
}

/// Look for newer versions. Takes a few seconds; call it on a worker thread.
pub fn check() -> Result<Vec<AppUpdate>, String> {
    let _com = Com::start();
    let m = manager()?;
    let mut v: Vec<AppUpdate> = installed_any(&m)?.iter().filter_map(describe).collect();
    v.sort_by_key(|a| a.name.to_lowercase());
    v.dedup_by(|a, b| a.id == b.id);
    Ok(v)
}

/// Progress of one update for its row. `size` in bytes, 0 = not known.
pub fn progress(state: i32, download: f64, size: u64, install: f64) -> Work {
    let part = |v: f64| (v.clamp(0.0, 1.0) * 1000.0).round() as u16;
    let work = |text: String, part: Option<u16>, can_pause: bool| Work { text, part, can_pause };
    match state {
        0 => work("Waiting…".into(), None, true),
        1 => work(super::download_text(part(download), size), Some(part(download)), true),
        // An installer that is stopped halfway could leave a broken app behind.
        2 if install > 0.0 && install < 1.0 => work(format!("Installing, {}%", (install * 100.0).round() as u32), Some(part(install)), false),
        2 => work("Installing…".into(), None, false),
        3 => work("Finishing…".into(), Some(1000), false),
        _ => work("Done".into(), Some(1000), false),
    }
}

/// Reason in plain words. `code` = the installer's own exit code, 0 when there is none.
fn why_failed(status: wg::InstallResultStatus, hr: u32, code: u32) -> String {
    use wg::InstallResultStatus as S;
    // 0x800704C7 = the question for administrator rights was answered with No; installers report 1602 or 1223 for it.
    if hr == 0x8007_04C7 || matches!(code, 1602 | 1223) {
        return "Cancelled".into();
    }
    // Windows wants an administrator for this package.
    if hr == 0x8007_3D28 || code == 0x8007_3D28 {
        return "It needs administrator rights. Update it from the app itself.".into();
    }
    // The files of the app are in use.
    if hr == 0x8007_3D02 || code == 0x8007_3D02 {
        return "The app is open. Close it and try again.".into();
    }
    match status {
        S::DownloadError => "The download failed. Check your internet connection.".into(),
        S::BlockedByPolicy => "Blocked by a rule on this PC".into(),
        S::PackageAgreementsNotAccepted => "Its terms must be accepted first. Update it from the app or with winget.".into(),
        S::NoApplicableUpgrade | S::NoApplicableInstallers => "No matching version for this PC. Update it from the app itself.".into(),
        // 1618: another installation is running.
        S::InstallError if code == 1618 => "Another installation is running. Try again when it is done.".into(),
        S::InstallError if code != 0 => format!("Its installer reported error {code}. Close the app and try again."),
        S::InstallError => "Its installer failed. Close the app and try again.".into(),
        _ => format!("The update failed (0x{hr:08X})"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// `restart`: the PC must restart to finish.
    Done { restart: bool },
    Stopped(Stop),
}

pub type Outcome = Result<End, String>;

/// How `upgrade` asks and tells. It works on two threads, so all of them can be called from both.
pub struct Hooks<'a, S> {
    /// Does the turn of this app still count?
    pub begin: &'a (dyn Fn(&str) -> bool + Sync),
    /// Shall the app in work stop?
    pub wish: &'a (dyn Fn(&str) -> Option<Stop> + Sync),
    /// It is downloaded and waits for the installer. False: it was stopped.
    pub waits: &'a (dyn Fn(&str) -> bool + Sync),
    pub say: S,
    pub end: &'a (dyn Fn(&str, Outcome) + Sync),
}

/// Update these apps. While one is installed, the next one is downloaded already; installers never run side by side.
pub fn upgrade(apps: &[AppUpdate], h: &Hooks<impl Fn(&str, Work) + Copy + Send + Sync + 'static>) {
    // A second request waits for the first.
    static LOADS: Mutex<()> = Mutex::new(());
    static INSTALLS: Mutex<()> = Mutex::new(());
    let (tx, rx) = mpsc::channel::<(&AppUpdate, bool)>();
    std::thread::scope(|threads| {
        let _ = std::thread::Builder::new().name("app-download".into()).spawn_scoped(threads, move || {
            let _one = LOADS.lock().unwrap_or_else(|e| e.into_inner());
            fetch::tidy();
            for a in apps {
                let here = !a.store && {
                    if !(h.begin)(&a.id) {
                        continue;
                    }
                    let mut say = |have: u64, all: u64, speed: f64| {
                        let part = if all == 0 { 0 } else { (have as f64 / all as f64 * 1000.0) as u16 };
                        (h.say)(&a.id, Work { text: super::speed_text(part, all, speed), part: Some(part), can_pause: true });
                    };
                    let got = fetch::get(&a.id, &a.to, &a.scope, &|| (h.wish)(&a.id), &mut say);
                    if let Got::Stopped(s) = got {
                        (h.end)(&a.id, Ok(End::Stopped(s)));
                        continue;
                    }
                    if !(h.waits)(&a.id) {
                        continue;
                    }
                    if let Got::Leave(why) = &got {
                        crate::log::log(&format!("app updates: {} is left to the package manager: {why}", a.id));
                    }
                    got == Got::Ready
                };
                if tx.send((a, here)).is_err() {
                    return;
                }
            }
        });
        let _one = INSTALLS.lock().unwrap_or_else(|e| e.into_inner());
        let _com = Com::start();
        let ready = manager().and_then(|m| installed_any(&m).map(|all| (m, all)));
        for (a, here) in rx {
            if !(h.begin)(&a.id) {
                continue;
            }
            let (m, all) = match &ready {
                Ok(r) => r,
                Err(e) => {
                    (h.end)(&a.id, Err(e.clone()));
                    continue;
                }
            };
            let Some(p) = all.iter().find(|p| p.Id().map(|x| x.to_string() == a.id).unwrap_or(false)) else {
                (h.end)(&a.id, Err("No longer installed".into()));
                continue;
            };
            (h.end)(&a.id, upgrade_one(m, p, a, here, h.wish, Arc::new(h.say)));
        }
    });
}

/// `here`: its installer is downloaded already.
fn upgrade_one(m: &wg::PackageManager, p: &wg::CatalogPackage, a: &AppUpdate, here: bool, wish: &dyn Fn(&str) -> Option<Stop>, say: Arc<impl Fn(&str, Work) + Send + Sync + 'static>) -> Outcome {
    let text = |e: windows::core::Error| why_failed(wg::InstallResultStatus::InternalError, e.code().0 as u32, 0);
    let opt: wg::InstallOptions = make(&CLSID_INSTALL).map_err(text)?;
    let op = m.UpgradePackageAsync(p, &opt).map_err(text)?;
    let who = a.id.clone();
    let _ = op.SetProgress(&windows_future::AsyncOperationProgressHandler::new(
        move |_, pr: windows::core::Ref<'_, wg::InstallProgress>| {
            // It only looks at the file that is there. When it wants another one after all, that shows.
            let looks = here && pr.State.0 < 2 && (pr.DownloadProgress <= 0.0 || pr.DownloadProgress >= 1.0);
            say(&who, if looks { Work { can_pause: true, ..Work::from("Preparing…") } } else { progress(pr.State.0, pr.DownloadProgress, pr.BytesRequired, pr.InstallationProgress) });
            Ok(())
        },
    ));
    let mut stopped = None;
    while op.Status().map_err(text)? == windows_future::AsyncStatus::Started {
        if stopped.is_none() {
            stopped = wish(&a.id);
            if stopped.is_some() {
                let _ = op.Cancel();
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    if let Some(s) = stopped.filter(|_| op.Status().is_ok_and(|x| x == windows_future::AsyncStatus::Canceled)) {
        if s == Stop::Cancel {
            fetch::forget(&a.id, &a.to);
        }
        return Ok(End::Stopped(s));
    }
    let r = op.GetResults().map_err(text)?;
    let status = r.Status().map_err(text)?;
    if status == wg::InstallResultStatus::Ok {
        return Ok(End::Done { restart: r.RebootRequired().unwrap_or(false) });
    }
    // It stopped, but calls that a failure.
    if let Some(s) = stopped.filter(|_| status == wg::InstallResultStatus::DownloadError) {
        return Ok(End::Stopped(s));
    }
    Err(why_failed(status, r.ExtendedErrorCode().map(|h| h.0 as u32).unwrap_or(0), r.InstallerErrorCode().unwrap_or(0)))
}
