// ============================================================================
// Per-user COM out-of-proc `Execute Unknown` (`OpenWith`) LocalServer32
// (`CLSID {e44e9428-bdbc-4987-a099-40dc8fd255e7}`)
//
// Invoked directly by Windows `ShellExecuteExW` when ANY terminal/shell (CMD,
// PowerShell, pwsh, Nushell, Git Bash) or external app (Chrome, VS Code, Discord,
// Python `os.startfile`, etc.) opens a file whose association falls through to
// OpenWith in `AetherRS only` mode (no `explorer.exe`). Receives the exact
// `IShellItemArray` file paths via COM, activates them immediately with our
// 6-source universal launcher (or shows our full picker if genuinely unknown),
// and exits cleanly with zero idle daemon overhead.
// ============================================================================

/// Windows `CLSID_ExecuteUnknown` (`OpenWith.exe` COM server).
const CLSID_EXECUTE_UNKNOWN: windows::core::GUID =
    windows::core::GUID::from_u128(0xe44e_9428_bdbc_4987_a099_40dc_8fd2_55e7);

#[derive(Default)]
struct ExecRequest {
    paths: Vec<PathBuf>,
    force_dialog: bool,
    triggered: bool,
}

static EXEC_REQ: std::sync::Mutex<ExecRequest> = std::sync::Mutex::new(ExecRequest {
    paths: Vec::new(),
    force_dialog: false,
    triggered: false,
});

#[windows::core::implement(
    windows::Win32::UI::Shell::IExecuteCommand,
    windows::Win32::UI::Shell::IObjectWithSelection,
    windows::Win32::UI::Shell::IInitializeCommand,
    windows::Win32::System::Ole::IObjectWithSite
)]
struct ExecUnknownCmd {
    paths: std::sync::Mutex<Vec<PathBuf>>,
    site: std::sync::Mutex<Option<windows::core::IUnknown>>,
    main_tid: u32,
}

impl ExecUnknownCmd {
    fn new(main_tid: u32) -> Self {
        Self {
            paths: std::sync::Mutex::new(Vec::new()),
            site: std::sync::Mutex::new(None),
            main_tid,
        }
    }
}

impl windows::Win32::System::Ole::IObjectWithSite_Impl for ExecUnknownCmd_Impl {
    fn SetSite(&self, punksite: windows::core::Ref<'_, windows::core::IUnknown>) -> windows::core::Result<()> {
        if let Ok(mut g) = self.site.lock() {
            *g = punksite.as_ref().cloned();
        }
        Ok(())
    }

    fn GetSite(&self, riid: *const windows::core::GUID, ppvsite: *mut *mut c_void) -> windows::core::Result<()> {
        if ppvsite.is_null() {
            return Err(windows::Win32::Foundation::E_POINTER.into());
        }
        unsafe { *ppvsite = std::ptr::null_mut() };
        let site = self.site.lock().ok().and_then(|g| g.clone());
        match site {
            Some(s) => unsafe { s.query(riid, ppvsite) }.ok(),
            None => Err(windows::Win32::Foundation::E_FAIL.into()),
        }
    }
}

impl windows::Win32::UI::Shell::IObjectWithSelection_Impl for ExecUnknownCmd_Impl {
    fn SetSelection(
        &self,
        psia: windows::core::Ref<'_, windows::Win32::UI::Shell::IShellItemArray>,
    ) -> windows::core::Result<()> {
        let Some(arr) = psia.as_ref() else {
            return Ok(());
        };
        let count = unsafe { arr.GetCount() }.unwrap_or(0).min(32);
        let mut collected = Vec::new();
        for i in 0..count {
            let Ok(item) = (unsafe { arr.GetItemAt(i) }) else {
                continue;
            };
            let p = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }
                .or_else(|_| unsafe { item.GetDisplayName(windows::Win32::UI::Shell::SIGDN_DESKTOPABSOLUTEPARSING) });
            if let Ok(pw) = p {
                let s = take_cotask_pwstr(pw);
                let norm = normalize_openwith_target(&s);
                if !norm.as_os_str().is_empty() {
                    collected.push(norm);
                }
            }
        }
        if !collected.is_empty() {
            if let Ok(mut g) = self.paths.lock() {
                *g = collected;
            }
        }
        Ok(())
    }

    fn GetSelection(
        &self,
        _riid: *const windows::core::GUID,
        ppv: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if !ppv.is_null() {
            unsafe { *ppv = std::ptr::null_mut() };
        }
        Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl windows::Win32::UI::Shell::IInitializeCommand_Impl for ExecUnknownCmd_Impl {
    fn Initialize(
        &self,
        _pszcommandname: &PCWSTR,
        _ppb: windows::core::Ref<'_, windows::Win32::System::Com::StructuredStorage::IPropertyBag>,
    ) -> windows::core::Result<()> {
        // Windows passes "openas" even on normal ShellExecuteEx("open") fallthrough when an extension
        // has multiple OpenWithProgids and no UCPD-signed UserChoice; never suppress the user's saved
        // AetherRS "Always" default here (explicit "Open with..." calls `show_dialog` directly).
        Ok(())
    }
}

impl windows::Win32::UI::Shell::IExecuteCommand_Impl for ExecUnknownCmd_Impl {
    fn SetKeyState(&self, _grfkeystate: u32) -> windows::core::Result<()> {
        Ok(())
    }

    fn SetParameters(&self, pszparameters: &PCWSTR) -> windows::core::Result<()> {
        if !pszparameters.is_null() {
            if let Ok(s) = unsafe { pszparameters.to_string() } {
                let norm = normalize_openwith_target(&s);
                if norm.is_file() {
                    if let Ok(mut g) = self.paths.lock() {
                        if g.is_empty() {
                            g.push(norm);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn SetPosition(&self, _pt: &POINT) -> windows::core::Result<()> {
        Ok(())
    }

    fn SetShowWindow(&self, _nshow: i32) -> windows::core::Result<()> {
        Ok(())
    }

    fn SetNoShowUI(&self, _fnoshowui: windows::core::BOOL) -> windows::core::Result<()> {
        Ok(())
    }

    fn SetDirectory(&self, _pszdirectory: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn Execute(&self) -> windows::core::Result<()> {
        let paths = self.paths.lock().map(|g| g.clone()).unwrap_or_default();
        if let Ok(mut req) = EXEC_REQ.lock() {
            req.paths = paths;
            req.force_dialog = false;
            req.triggered = true;
        }
        unsafe {
            let _ = PostThreadMessageW(self.main_tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        Ok(())
    }
}

#[windows::core::implement(windows::Win32::System::Com::IClassFactory)]
struct ExecUnknownFactory {
    main_tid: u32,
}

impl windows::Win32::System::Com::IClassFactory_Impl for ExecUnknownFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: windows::core::Ref<'_, windows::core::IUnknown>,
        riid: *const windows::core::GUID,
        ppvobject: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if ppvobject.is_null() {
            return Err(windows::Win32::Foundation::E_POINTER.into());
        }
        unsafe { *ppvobject = std::ptr::null_mut() };
        if punkouter.is_some() {
            return Err(windows::Win32::Foundation::CLASS_E_NOAGGREGATION.into());
        }
        let obj: windows::core::IUnknown = ExecUnknownCmd::new(self.main_tid).into();
        unsafe { obj.query(riid, ppvobject) }.ok()
    }

    fn LockServer(&self, _flock: windows::core::BOOL) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Entry point for `aetherfiles.exe --openwith-server` (launched on-demand by Windows COM when
/// any terminal, shell, or external app triggers `CLSID_ExecuteUnknown` in `AetherRS only` mode).
pub fn run_execute_unknown_server() -> i32 {
    use windows::Win32::System::Com::{
        CoRegisterClassObject, CoRevokeClassObject, REGCLS_SINGLEUSE,
    };
    use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use windows::Win32::System::Threading::GetCurrentThreadId;

    let _ = unsafe { OleInitialize(None) };
    let main_tid = unsafe { GetCurrentThreadId() };
    let factory: windows::core::IUnknown = ExecUnknownFactory { main_tid }.into();
    let cookie = unsafe {
        CoRegisterClassObject(
            &CLSID_EXECUTE_UNKNOWN,
            &factory,
            CLSCTX_LOCAL_SERVER,
            REGCLS_SINGLEUSE,
        )
    };
    let Ok(cookie) = cookie else {
        unsafe { OleUninitialize() };
        return 1;
    };

    // Safety timer: exit cleanly if COM drops the call without invoking Execute() within 8 seconds.
    let timer_id = unsafe { SetTimer(None, 0, 8000, None) };
    let mut msg = MSG::default();
    loop {
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        if msg.message == WM_TIMER && msg.hwnd.0.is_null() && msg.wParam.0 == timer_id {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    if timer_id != 0 {
        let _ = unsafe { KillTimer(None, timer_id) };
    }
    let _ = unsafe { CoRevokeClassObject(cookie) };

    let (paths, force_dialog, triggered) = EXEC_REQ
        .lock()
        .map(|mut r| {
            let out = (std::mem::take(&mut r.paths), r.force_dialog, r.triggered);
            r.triggered = false;
            out
        })
        .unwrap_or_default();

    if triggered {
        let ext_tag = paths
            .first()
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .unwrap_or_else(|| "<none>".to_string());
        crate::log::log(&format!(
            "openwith-server: COM Execute count={} ext={}",
            paths.len(),
            ext_tag
        ));
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        if paths.is_empty() {
            show_dialog_opts(HWND::default(), Path::new(""), None, true);
        } else {
            for p in &paths {
                if force_dialog && !open_with_user_default(HWND::default(), p) {
                    let pdo = p.is_file().then(|| data_object_for_path(p)).flatten();
                    show_dialog(HWND::default(), p, pdo);
                } else if p.is_file() {
                    let _ = activate_file(HWND::default(), p);
                } else if p.is_dir() {
                    let exe = crate::log::exe_dir().join("aetherfiles.exe");
                    if exe.is_file() {
                        let _ = std::process::Command::new(exe).arg(p).spawn();
                    }
                } else {
                    let pdo = data_object_for_path(p);
                    show_dialog(HWND::default(), p, pdo);
                }
            }
        }
    }

    unsafe { OleUninitialize() };
    0
}
