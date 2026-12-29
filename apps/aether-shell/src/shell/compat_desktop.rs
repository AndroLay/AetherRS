//! The desktop entry of Windows' list of shell windows (`ShellWindows`), which Explorer normally provides.
//!
//! Installers and updaters run as administrator and must start the app again as the normal user. The usual way is to
//! ask the desktop: `IShellWindows::FindWindowSW(SWC_DESKTOP)` -> `SID_STopLevelBrowser` -> active shell view ->
//! `IShellFolderViewDual::Application` -> `IShellDispatch2::ShellExecute`. Without Explorer the desktop is missing, so
//! the app does not come back after an update, or comes back with administrator rights.
//!
//! The entry answers exactly that chain. It lives on a thread of its own: a launch asked for by another program
//! never runs on the thread that draws the taskbar. It is taken back while Explorer hosts a Windows app.

use std::sync::atomic::{AtomicU32, Ordering};

use crate::log::log;
use windows::core::{implement, IUnknown, Interface, Ref, BOOL, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::{
    DISP_E_MEMBERNOTFOUND, DISP_E_UNKNOWNNAME, E_NOINTERFACE, E_NOTIMPL, E_POINTER, HWND, LPARAM, LRESULT, RECT, S_FALSE, WPARAM,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch, IDispatch_Impl, IServiceProvider, IServiceProvider_Impl,
    IStream, ITypeInfo, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, DISPATCH_FLAGS, DISPPARAMS,
    EXCEPINFO,
};
use windows::Win32::System::Ole::{IOleWindow_Impl, OLEMENUGROUPWIDTHS};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Controls::{LPFNSVADDPROPSHEETPAGE, TBBUTTON};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    Folder, FolderItem, FolderItems, IShellBrowser, IShellBrowser_Impl, IShellFolderViewDual, IShellFolderViewDual_Impl,
    IShellView, IShellView_Impl, IShellWindows, Shell, ShellWindows, FOLDERSETTINGS, SID_STopLevelBrowser, SVGIO_BACKGROUND,
    SWC_DESKTOP, _SVGIO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW, TranslateMessage, HMENU, MSG, PM_NOREMOVE, WM_QUIT, WM_USER,
};

/// Thread that holds the entry; 0 = not registered.
static THREAD: AtomicU32 = AtomicU32::new(0);

fn no<T>() -> windows::core::Result<T> {
    Err(E_NOTIMPL.into())
}

/// The desktop as an automation object. Callers only use it to reach the browser below.
#[implement(IDispatch, IServiceProvider)]
struct Desktop {
    hwnd: isize,
}

/// Late-bound calls are not offered: every known caller uses the interfaces directly.
macro_rules! dispatch_stub {
    ($t:ident) => {
        impl IDispatch_Impl for $t {
            fn GetTypeInfoCount(&self) -> windows::core::Result<u32> {
                Ok(0)
            }
            fn GetTypeInfo(&self, _i: u32, _lcid: u32) -> windows::core::Result<ITypeInfo> {
                no()
            }
            fn GetIDsOfNames(&self, _iid: *const GUID, _names: *const PCWSTR, _n: u32, _lcid: u32, _ids: *mut i32) -> windows::core::Result<()> {
                Err(DISP_E_UNKNOWNNAME.into())
            }
            fn Invoke(
                &self,
                _id: i32,
                _iid: *const GUID,
                _lcid: u32,
                _flags: DISPATCH_FLAGS,
                _params: *const DISPPARAMS,
                _result: *mut VARIANT,
                _excep: *mut EXCEPINFO,
                _arg: *mut u32,
            ) -> windows::core::Result<()> {
                Err(DISP_E_MEMBERNOTFOUND.into())
            }
        }
    };
}
dispatch_stub!(Desktop_Impl);
dispatch_stub!(Background_Impl);

impl IServiceProvider_Impl for Desktop_Impl {
    fn QueryService(&self, service: *const GUID, iid: *const GUID, out: *mut *mut core::ffi::c_void) -> windows::core::Result<()> {
        if service.is_null() || iid.is_null() || out.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: checked above; COM passes valid GUIDs.
        unsafe {
            *out = std::ptr::null_mut();
            if *service != SID_STopLevelBrowser {
                return Err(E_NOINTERFACE.into());
            }
            let b: IShellBrowser = Browser { hwnd: self.hwnd }.into();
            b.query(iid, out).ok()
        }
    }
}

#[implement(IShellBrowser)]
struct Browser {
    hwnd: isize,
}

impl IOleWindow_Impl for Browser_Impl {
    fn GetWindow(&self) -> windows::core::Result<HWND> {
        Ok(HWND(self.hwnd as *mut _))
    }
    fn ContextSensitiveHelp(&self, _on: BOOL) -> windows::core::Result<()> {
        no()
    }
}

impl IShellBrowser_Impl for Browser_Impl {
    fn InsertMenusSB(&self, _m: HMENU, _w: *mut OLEMENUGROUPWIDTHS) -> windows::core::Result<()> {
        no()
    }
    fn SetMenuSB(&self, _m: HMENU, _res: isize, _h: HWND) -> windows::core::Result<()> {
        no()
    }
    fn RemoveMenusSB(&self, _m: HMENU) -> windows::core::Result<()> {
        no()
    }
    fn SetStatusTextSB(&self, _s: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn EnableModelessSB(&self, _on: BOOL) -> windows::core::Result<()> {
        Ok(())
    }
    fn TranslateAcceleratorSB(&self, _m: *const MSG, _id: u16) -> windows::core::Result<()> {
        no()
    }
    fn BrowseObject(&self, _pidl: *const ITEMIDLIST, _flags: u32) -> windows::core::Result<()> {
        no()
    }
    fn GetViewStateStream(&self, _mode: u32) -> windows::core::Result<IStream> {
        no()
    }
    fn GetControlWindow(&self, _id: u32) -> windows::core::Result<HWND> {
        no()
    }
    fn SendControlMsg(&self, _id: u32, _m: u32, _w: WPARAM, _l: LPARAM, _r: *mut LRESULT) -> windows::core::Result<()> {
        no()
    }
    fn QueryActiveShellView(&self) -> windows::core::Result<IShellView> {
        Ok(View { hwnd: self.hwnd }.into())
    }
    fn OnViewWindowActive(&self, _v: Ref<'_, IShellView>) -> windows::core::Result<()> {
        Ok(())
    }
    fn SetToolbarItems(&self, _b: *const TBBUTTON, _n: u32, _f: u32) -> windows::core::Result<()> {
        no()
    }
}

#[implement(IShellView)]
struct View {
    hwnd: isize,
}

impl IOleWindow_Impl for View_Impl {
    fn GetWindow(&self) -> windows::core::Result<HWND> {
        Ok(HWND(self.hwnd as *mut _))
    }
    fn ContextSensitiveHelp(&self, _on: BOOL) -> windows::core::Result<()> {
        no()
    }
}

impl IShellView_Impl for View_Impl {
    fn TranslateAccelerator(&self, _m: *const MSG) -> HRESULT {
        S_FALSE
    }
    fn EnableModeless(&self, _on: BOOL) -> windows::core::Result<()> {
        Ok(())
    }
    fn UIActivate(&self, _s: u32) -> windows::core::Result<()> {
        Ok(())
    }
    fn Refresh(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn CreateViewWindow(
        &self,
        _prev: Ref<'_, IShellView>,
        _fs: *const FOLDERSETTINGS,
        _sb: Ref<'_, IShellBrowser>,
        _rc: *const RECT,
    ) -> windows::core::Result<HWND> {
        no()
    }
    fn DestroyViewWindow(&self) -> windows::core::Result<()> {
        no()
    }
    fn GetCurrentInfo(&self) -> windows::core::Result<FOLDERSETTINGS> {
        no()
    }
    fn AddPropertySheetPages(&self, _r: u32, _f: LPFNSVADDPROPSHEETPAGE, _l: LPARAM) -> windows::core::Result<()> {
        no()
    }
    fn SaveViewState(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn SelectItem(&self, _pidl: *const ITEMIDLIST, _f: u32) -> windows::core::Result<()> {
        no()
    }
    fn GetItemObject(&self, item: &_SVGIO, iid: *const GUID, out: *mut *mut core::ffi::c_void) -> windows::core::Result<()> {
        if iid.is_null() || out.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: checked above.
        unsafe { *out = std::ptr::null_mut() };
        if *item != SVGIO_BACKGROUND {
            return no();
        }
        let v: IShellFolderViewDual = Background.into();
        // SAFETY: iid and out are valid.
        unsafe { v.query(iid, out).ok() }
    }
}

/// The desktop's background object: its `Application` starts programs with the rights of this shell.
#[implement(IShellFolderViewDual)]
struct Background;

impl IShellFolderViewDual_Impl for Background_Impl {
    fn Application(&self) -> windows::core::Result<IDispatch> {
        // SAFETY: Windows' own automation object, created on this thread's apartment.
        unsafe { CoCreateInstance(&Shell, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }
    }
    fn Parent(&self) -> windows::core::Result<IDispatch> {
        no()
    }
    fn Folder(&self) -> windows::core::Result<Folder> {
        no()
    }
    fn SelectedItems(&self) -> windows::core::Result<FolderItems> {
        no()
    }
    fn FocusedItem(&self) -> windows::core::Result<FolderItem> {
        no()
    }
    fn SelectItem(&self, _i: *const VARIANT, _f: i32) -> windows::core::Result<()> {
        no()
    }
    fn PopupItemMenu(&self, _i: Ref<'_, FolderItem>, _x: &VARIANT, _y: &VARIANT) -> windows::core::Result<windows::core::BSTR> {
        no()
    }
    fn Script(&self) -> windows::core::Result<IDispatch> {
        no()
    }
    fn ViewOptions(&self) -> windows::core::Result<i32> {
        Ok(0)
    }
}

/// Add the desktop to the list. `desk` is the desktop window. Does nothing when it is there already.
pub fn publish(desk: HWND) {
    if desk.0.is_null() || THREAD.load(Ordering::SeqCst) != 0 {
        return;
    }
    let raw = desk.0 as isize;
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("w12-desktop-com".into()).stack_size(512 * 1024).spawn(move || {
        // SAFETY: creates this thread's message queue before the id is published.
        unsafe {
            let mut m = MSG::default();
            let _ = PeekMessageW(&mut m, None, WM_USER, WM_USER, PM_NOREMOVE);
        }
        let _ = tx.send(unsafe { GetCurrentThreadId() });
        // SAFETY: paired with CoUninitialize below.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if let Err(e) = serve(raw) {
                log(&format!("desktop object: not registered, 0x{:08X}", e.code().0 as u32));
            }
            CoUninitialize();
        }
        let _ = THREAD.compare_exchange(unsafe { GetCurrentThreadId() }, 0, Ordering::SeqCst, Ordering::SeqCst);
    });
    if spawned.is_ok() {
        // Only waits for the thread to exist, not for COM.
        if let Ok(id) = rx.recv() {
            THREAD.store(id, Ordering::SeqCst);
        }
    }
}

/// Take the entry back (Explorer brings its own, or AetherRS closes). Returns at once.
pub fn withdraw() {
    let id = THREAD.swap(0, Ordering::SeqCst);
    if id != 0 {
        // SAFETY: the thread has a message queue; a thread that is gone makes the call fail.
        let _ = unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

unsafe fn serve(hwnd: isize) -> windows::core::Result<()> {
    let list: IShellWindows = CoCreateInstance(&ShellWindows, None::<&IUnknown>, CLSCTX_LOCAL_SERVER)?;
    let desk: IDispatch = Desktop { hwnd }.into();
    let cookie = list.Register(&desk, hwnd as i32, SWC_DESKTOP)?;
    // Without a place the entry is never found: 0 = CSIDL_DESKTOP.
    list.OnNavigate(cookie, &VARIANT::from(0i32))?;
    let mut m = MSG::default();
    while GetMessageW(&mut m, None, 0, 0).0 > 0 {
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    list.Revoke(cookie)
}
