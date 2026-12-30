//! Windows services: list (EnumServicesStatusEx), start, stop, restart. Changing services requires
//! administrator rights; the error message suggests restarting as administrator.

use aether_core::few::SortFew;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::Services::*;

#[derive(Clone)]
pub struct Service {
    pub name: String,
    pub display: String,
    pub pid: u32,
    /// 1 stopped, 2 starting, 3 stopping, 4 running, 5-7 paused.
    pub state: u32,
    pub kind: u32,
}

impl Service {
    pub fn state_text(&self) -> &'static str {
        match self.state {
            1 => "Stopped",
            2 => "Starting",
            3 => "Stopping",
            4 => "Running",
            5 => "Continuing",
            6 => "Pausing",
            7 => "Paused",
            _ => "",
        }
    }
}

pub fn list() -> Vec<Service> {
    let mut out = Vec::new();
    // SAFETY: the SCM handle is closed; buffer sized as requested by the API.
    unsafe {
        let Ok(scm) = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) else { return out };
        let mut need = 0u32;
        let mut n = 0u32;
        let mut resume = 0u32;
        let _ = EnumServicesStatusExW(scm, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, None, &mut need, &mut n, Some(&mut resume), PCWSTR::null());
        let mut buf = vec![0u8; need as usize + 4096];
        resume = 0;
        if EnumServicesStatusExW(scm, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, Some(&mut buf), &mut need, &mut n, Some(&mut resume), PCWSTR::null()).is_ok() {
            let items = std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, n as usize);
            for s in items {
                out.push(Service {
                    name: s.lpServiceName.to_string().unwrap_or_default(),
                    display: s.lpDisplayName.to_string().unwrap_or_default(),
                    pid: s.ServiceStatusProcess.dwProcessId,
                    state: s.ServiceStatusProcess.dwCurrentState.0,
                    kind: s.ServiceStatusProcess.dwServiceType.0,
                });
            }
        }
        let _ = CloseServiceHandle(scm);
    }
    out.sort_few_by_key(|a| a.name.to_lowercase());
    out
}

fn denied(e: windows::core::Error) -> String {
    if e.code().0 as u32 == 0x8007_0005 {
        "Access denied. Restart as administrator to change services.".into()
    } else {
        e.message().to_string()
    }
}

/// `op`: 0 start, 1 stop, 2 restart (stop then start, waiting at most 10 seconds).
pub fn control(name: &str, op: u8) -> Result<(), String> {
    // SAFETY: service and SCM handles are closed before returning.
    unsafe {
        let scm = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT).map_err(denied)?;
        let svc = match OpenServiceW(scm, &HSTRING::from(name), SERVICE_START | SERVICE_STOP | SERVICE_QUERY_STATUS) {
            Ok(s) => s,
            Err(e) => {
                let _ = CloseServiceHandle(scm);
                return Err(denied(e));
            }
        };
        let mut st = SERVICE_STATUS::default();
        let mut r = Ok(());
        if op == 1 || op == 2 {
            r = ControlService(svc, SERVICE_CONTROL_STOP, &mut st).map_err(denied);
            if r.is_ok() && op == 2 {
                for _ in 0..100 {
                    if QueryServiceStatus(svc, &mut st).is_err() || st.dwCurrentState == SERVICE_STOPPED {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        }
        if r.is_ok() && (op == 0 || op == 2) {
            r = StartServiceW(svc, None).map_err(denied);
        }
        let _ = CloseServiceHandle(svc);
        let _ = CloseServiceHandle(scm);
        r
    }
}
