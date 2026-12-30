//! What the Windows list asks of its surroundings: which panes to show, and what a file dialog may list.

use std::ffi::c_void;

use windows::Win32::Foundation::E_NOINTERFACE;
use windows::Win32::System::Com::{CoTaskMemFree, IServiceProvider, IServiceProvider_Impl};
use windows::Win32::System::Ole::IObjectWithSite;
use windows::Win32::UI::Shell::{
    EP_DetailsPane, EP_PreviewPane, EPS_DEFAULT_OFF, EPS_DEFAULT_ON, EPS_DONTCARE, EPS_FORCE, IExplorerBrowser,
    IExplorerPaneVisibility, IExplorerPaneVisibility_Impl, IFolderView2, IShellItem,
};
use windows::core::{GUID, Interface};

use crate::files::win::paths_of;

#[windows::core::implement(IExplorerPaneVisibility)]
struct FmPanes;

impl IExplorerPaneVisibility_Impl for FmPanes_Impl {
    fn GetPaneState(&self, ep: *const GUID) -> windows::core::Result<u32> {
        let ep = unsafe { ep.as_ref() }.copied().unwrap_or_default();
        // Log once per GUID: confirms which panes DefView actually asks about (2026-11-19, duplicate status).
        {
            static SEEN: std::sync::Mutex<Vec<u128>> = std::sync::Mutex::new(Vec::new());
            if let Ok(mut s) = SEEN.lock() {
                if !s.contains(&ep.to_u128()) && s.len() < 32 {
                    s.push(ep.to_u128());
                    crate::log::log(&format!("files: pane queried {{{:?}}}", ep));
                }
            }
        }
        let on = if ep == windows::Win32::UI::Shell::EP_NavPane
            || ep == EP_PreviewPane
            || ep == EP_DetailsPane
            || ep == EP_STATUS_BAR
            || ep == EP_COMMANDS
            || ep == EP_COMMANDS_ORGANIZE
            || ep == EP_COMMANDS_VIEW
        {
            // Native lightweight sidebar (Dolphin-style with disk bars), right-side details/preview pane,
            // status bar, and toolbar replace the heavy built-in Shell panes.
            Some(false)
        } else {
            None
        };
        Ok(match on {
            Some(true) => (EPS_DEFAULT_ON.0 | EPS_FORCE.0) as u32,
            Some(false) => (EPS_DEFAULT_OFF.0 | EPS_FORCE.0) as u32,
            None => EPS_DONTCARE.0 as u32,
        })
    }
}

/// EP_StatusBar (shlguid.h).
const EP_STATUS_BAR: GUID = GUID::from_u128(0x65bcde4f_4f07_4f27_83a7_1afca4df7ddd);
/// EP_Commands, EP_Commands_Organize, EP_Commands_View (shlguid.h): the command bar.
const EP_COMMANDS: GUID = GUID::from_u128(0xd9745868_ca5f_4a76_91cd_f5a129fbb076);
const EP_COMMANDS_ORGANIZE: GUID = GUID::from_u128(0x72e81700_e3ec_4660_bf24_3c3b7b648806);
const EP_COMMANDS_VIEW: GUID = GUID::from_u128(0x21f7c32d_eeaa_439b_bb51_37b96fd6a943);
/// SID_ExplorerPaneVisibility (shlguid.h); not in the windows crate.
const SID_EXPLORER_PANE_VISIBILITY: GUID = GUID::from_u128(0xe07010ec_bc17_44c0_97b0_46c7c95b9edc);

#[windows::core::implement(windows::Win32::UI::Shell::ICommDlgBrowser)]
struct FmPickFilter;

impl windows::Win32::UI::Shell::ICommDlgBrowser_Impl for FmPickFilter_Impl {
    fn OnDefaultCommand(&self, ppshv: windows::core::Ref<windows::Win32::UI::Shell::IShellView>) -> windows::core::Result<()> {
        // Enter or double-click: a folder opens in this window, files go to the waiting app.
        if let Ok(sv) = ppshv.ok() {
            use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GA_ROOT};
            // SAFETY: the view's own window and the frame around it.
            let frame = unsafe { sv.GetWindow().map(|v| GetAncestor(v, GA_ROOT)) };
            if frame.is_ok_and(|f| crate::files::win::ask_enter_folder(f, sv)) {
                return Ok(());
            }
        }
        let files: Vec<String> = ppshv
            .ok()
            .and_then(|v| v.cast::<IFolderView2>())
            .and_then(|v| unsafe { v.GetSelection(false) })
            .map(|a| paths_of(&a))
            .unwrap_or_default()
            .into_iter()
            .filter(|p| std::path::Path::new(p).is_file())
            .collect();
        if crate::files::picker::accept(files.clone()) {
            return Ok(());
        }
        // Programs are started by the taskbar: it says at once that the file is opening, ignores more clicks, and
        // follows a setup to its end even when this window is closed.
        if let [one] = files.as_slice() {
            if {
                let low = one.trim().trim_matches('"').to_ascii_lowercase();
                aether_shell_core::programs::apps::is_disk_path(&low) && (low.ends_with(".exe") || low.ends_with(".msi"))
            } {
                // SAFETY: lets the taskbar bring the permission prompt to the front.
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY) };
                if aether_shell_core::links::shell_ipc::ask_shell_open(one) {
                    return Ok(());
                }
            }
        }
        Err(windows::core::Error::from_hresult(windows::Win32::Foundation::S_FALSE))
    }

    fn OnStateChange(&self, _ppshv: windows::core::Ref<windows::Win32::UI::Shell::IShellView>, _change: u32) -> windows::core::Result<()> {
        Ok(())
    }

    fn IncludeObject(&self, ppshv: windows::core::Ref<windows::Win32::UI::Shell::IShellView>, pidl: *const windows::Win32::UI::Shell::Common::ITEMIDLIST) -> windows::core::Result<()> {
        use windows::Win32::UI::Shell::{IShellFolder, SHCreateItemWithParent, SIGDN_PARENTRELATIVEPARSING};
        use windows::Win32::System::SystemServices::SFGAO_FOLDER;
        let show = (|| unsafe {
            let folder: IShellFolder = ppshv.ok().ok()?.cast::<windows::Win32::UI::Shell::IFolderView>().ok()?.GetFolder().ok()?;
            let it: IShellItem = SHCreateItemWithParent(None, &folder, pidl).ok()?;
            if it.GetAttributes(SFGAO_FOLDER).is_ok_and(|a| a.0 & SFGAO_FOLDER.0 != 0) {
                return Some(true);
            }
            let n = it.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok()?;
            let name = n.to_string().ok();
            CoTaskMemFree(Some(n.0 as *const c_void));
            Some(crate::files::picker::allows(&name?))
        })();
        if show == Some(false) {
            return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::S_FALSE));
        }
        Ok(())
    }
}

#[windows::core::implement(IServiceProvider)]
struct FmSite {
    vis: IExplorerPaneVisibility,
    /// Hides files another app's filter doesn't allow; only while choosing a file for that app.
    pick: Option<windows::Win32::UI::Shell::ICommDlgBrowser>,
}

impl IServiceProvider_Impl for FmSite_Impl {
    fn QueryService(&self, sid: *const GUID, riid: *const GUID, ppv: *mut *mut c_void) -> windows::core::Result<()> {
        if ppv.is_null() {
            return Err(E_NOINTERFACE.into());
        }
        unsafe { *ppv = std::ptr::null_mut() };
        if unsafe { sid.as_ref() } == Some(&SID_EXPLORER_PANE_VISIBILITY) {
            return unsafe { self.vis.query(riid, ppv) }.ok();
        }
        // SID_SExplorerBrowserFrame
        if let (Some(p), true) = (&self.pick, unsafe { sid.as_ref() } == Some(&windows::Win32::UI::Shell::ICommDlgBrowser::IID)) {
            return unsafe { p.query(riid, ppv) }.ok();
        }
        Err(E_NOINTERFACE.into())
    }
}

/// Attach the pane site to the IExplorerBrowser (before Initialize).
pub(crate) fn panes_attach(eb: &IExplorerBrowser) {
    let vis: IExplorerPaneVisibility = FmPanes.into();
    let site: IServiceProvider = FmSite { vis, pick: crate::files::win::is_dialog().then(|| FmPickFilter.into()) }.into();
    if let Ok(ows) = eb.cast::<IObjectWithSite>() {
        let _ = unsafe { ows.SetSite(&site) };
    }
}

/// Detach the site (before Destroy) so the site object is released too.
pub(crate) fn panes_detach(eb: &IExplorerBrowser) {
    if let Ok(ows) = eb.cast::<IObjectWithSite>() {
        let _ = unsafe { ows.SetSite(None::<&windows::core::IUnknown>) };
    }
}
