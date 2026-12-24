//! The scheduled task that starts AetherRS the moment somebody signs in.
//!
//! Windows holds the programs of the `Run` key back for about ten seconds and then starts them one after another. A
//! task has no such queue. The `Run` entry stays: it is what "Start with Windows" switches on and off, the task does
//! nothing without it, and it starts AetherRS when the task is missing or fails.

use windows::core::{BSTR, HRESULT};
use windows::Win32::Foundation::VARIANT_BOOL;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::TaskScheduler::{ITaskFolder, ITaskService, TaskScheduler, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN};
use windows::Win32::System::Variant::VARIANT;

pub const NAME: &str = "AetherRS at sign-in";
/// Tells `aetherboot` that the task has started it.
pub const ARGS: &str = "--switch --login --task";

fn xml_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The task as Windows stores it: for this account only, with its normal rights, also on battery, without a time limit,
/// and not with the low priority tasks have otherwise.
pub fn definition(user: &str, exe: &str, dir: &str) -> String {
    let (user, exe, dir) = (xml_text(user), xml_text(exe), xml_text(dir));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Author>AetherRS</Author><Description>Shows the AetherRS desktop right after signing in. Switch it off in AetherRS Settings with Start with Windows.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>false</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <Enabled>true</Enabled>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>{ARGS}</Arguments><WorkingDirectory>{dir}</WorkingDirectory></Exec></Actions>
</Task>"#
    )
}

fn folder() -> windows::core::Result<ITaskFolder> {
    // SAFETY: plain COM calls; the interfaces release themselves.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        s.Connect(&none, &none, &none, &none)?;
        s.GetFolder(&BSTR::from("\\"))
    }
}

/// The account that is signed in, as the task names it.
pub fn user() -> String {
    let v = |n: &str| std::env::var(n).unwrap_or_default();
    format!("{}\\{}", v("USERDOMAIN"), v("USERNAME"))
}

/// Creates the task, or renews it. An error leaves everything as it was: the `Run` entry still starts AetherRS.
pub fn create(dir: &std::path::Path) -> windows::core::Result<()> {
    create_for(&user(), dir)
}

pub fn create_for(user: &str, dir: &std::path::Path) -> windows::core::Result<()> {
    let xml = definition(user, &dir.join("aetherboot.exe").to_string_lossy(), &dir.to_string_lossy());
    let none = VARIANT::default();
    // SAFETY: every text and value lives for the call.
    unsafe { folder()?.RegisterTask(&BSTR::from(NAME), &BSTR::from(xml), TASK_CREATE_OR_UPDATE.0, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &none) }.map(drop)
}

/// Whether the task is there and switched on.
pub fn active() -> bool {
    // SAFETY: plain COM calls.
    folder().and_then(|f| unsafe { f.GetTask(&BSTR::from(NAME))?.Enabled() }).is_ok_and(|on: VARIANT_BOOL| on.as_bool())
}

/// Takes the task away. `true` = it is gone, also when it never was there.
pub fn remove() -> bool {
    const NOT_THERE: HRESULT = HRESULT(0x8007_0002_u32 as i32);
    // SAFETY: plain COM calls.
    match folder().and_then(|f| unsafe { f.DeleteTask(&BSTR::from(NAME), 0) }) {
        Ok(()) => true,
        Err(e) => e.code() == NOT_THERE,
    }
}
