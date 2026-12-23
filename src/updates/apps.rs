//! Updates of installed programs through the Windows Package Manager (winget), which is part of Windows 11.
//! Its COM interface is used, not its command line: no window, no text to take apart, real progress.

use super::winget_api::Microsoft::Management::Deployment as wg;
use windows::core::{Interface, GUID};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED};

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
    make(&CLSID_MANAGER).map_err(|e| {
        crate::log::log(&format!("app updates: the package manager did not start, 0x{:08X}", e.code().0 as u32));
        NO_WINGET.to_string()
    })
}

fn make<T: Interface>(clsid: &GUID) -> windows::core::Result<T> {
    // SAFETY: documented classes of the Windows Package Manager.
    unsafe { CoCreateInstance(clsid, None, CLSCTX_LOCAL_SERVER) }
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
    Some(AppUpdate { store: is_store_id(&id), id, name, from, to })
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

/// Progress of one update for the row text.
pub fn progress_text(state: i32, download: f64, install: f64) -> String {
    let pct = |v: f64| (v.clamp(0.0, 1.0) * 100.0).round() as u32;
    match state {
        0 => "Waiting…".into(),
        1 => format!("Downloading, {}%", pct(download)),
        2 if install > 0.0 && install < 1.0 => format!("Installing, {}%", pct(install)),
        2 => "Installing…".into(),
        3 => "Finishing…".into(),
        _ => "Done".into(),
    }
}

/// Reason in plain words. `code` = the installer's own exit code, 0 when there is none.
fn why_failed(status: wg::InstallResultStatus, hr: u32, code: u32) -> String {
    use wg::InstallResultStatus as S;
    // 0x800704C7 = the question for administrator rights was answered with No; installers report 1602 or 1223 for it.
    if hr == 0x8007_04C7 || matches!(code, 1602 | 1223) {
        return "Cancelled".into();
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

/// Result of one update: Ok(true) = done, but the PC must restart.
pub type Outcome = Result<bool, String>;

/// Update the apps with these ids one after the other. `say(id, text)` gets the progress, `end(id, outcome)` the result.
pub fn upgrade(ids: &[String], say: impl Fn(&str, String) + Send + Sync + 'static, end: impl Fn(&str, Outcome)) {
    let _com = Com::start();
    let say = std::sync::Arc::new(say);
    let start = || -> Result<(wg::PackageManager, Vec<wg::CatalogPackage>), String> {
        let m = manager()?;
        let all = installed_any(&m)?;
        Ok((m, all))
    };
    let (m, all) = match start() {
        Ok(v) => v,
        Err(e) => return ids.iter().for_each(|id| end(id, Err(e.clone()))),
    };
    for id in ids {
        let Some(p) = all.iter().find(|p| p.Id().map(|x| x.to_string() == *id).unwrap_or(false)) else {
            end(id, Err("No longer installed".into()));
            continue;
        };
        end(id, upgrade_one(&m, p, id, say.clone()));
    }
}

fn upgrade_one(m: &wg::PackageManager, p: &wg::CatalogPackage, id: &str, say: std::sync::Arc<impl Fn(&str, String) + Send + Sync + 'static>) -> Outcome {
    let text = |e: windows::core::Error| why_failed(wg::InstallResultStatus::InternalError, e.code().0 as u32, 0);
    let opt: wg::InstallOptions = make(&CLSID_INSTALL).map_err(text)?;
    let op = m.UpgradePackageAsync(p, &opt).map_err(text)?;
    let who = id.to_string();
    let _ = op.SetProgress(&windows_future::AsyncOperationProgressHandler::new(
        move |_, pr: windows::core::Ref<'_, wg::InstallProgress>| {
            say(&who, progress_text(pr.State.0, pr.DownloadProgress, pr.InstallationProgress));
            Ok(())
        },
    ));
    let r = op.get().map_err(text)?;
    let status = r.Status().map_err(text)?;
    if status == wg::InstallResultStatus::Ok {
        return Ok(r.RebootRequired().unwrap_or(false));
    }
    Err(why_failed(status, r.ExtendedErrorCode().map(|h| h.0 as u32).unwrap_or(0), r.InstallerErrorCode().unwrap_or(0)))
}
