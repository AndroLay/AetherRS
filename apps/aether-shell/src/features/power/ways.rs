//! The ways to leave the PC: switch user, sign out, sleep, restart and the like. Start and Win+X show the same ones.

use windows::Win32::System::Power::{GetPwrCapabilities, SYSTEM_POWER_CAPABILITIES};
use windows::Win32::System::RemoteDesktop::{WTS_CURRENT_SESSION, WTSDisconnectSession};
use windows::Win32::System::Shutdown::{
    EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, EWX_SHUTDOWN, EXIT_WINDOWS_FLAGS, ExitWindowsEx, SHTDN_REASON_FLAG_PLANNED,
    SHTDN_REASON_MAJOR_OTHER, SHTDN_REASON_MINOR_OTHER, SHUTDOWN_REASON,
};
use windows::Win32::System::SystemInformation::{FIRMWARE_TYPE, FirmwareTypeUefi, GetFirmwareType};
use aether_core::{pe_info, reg};
use aether_shell_rt::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    SwitchUser,
    SignOut,
    Sleep,
    Hibernate,
    UpdateRestart,
    UpdateOff,
    Restart,
    Off,
    /// Restart to where Windows is repaired; Shift with Restart does the same.
    Recovery,
    /// Restart to the settings of the PC itself.
    Firmware,
}

/// What this PC can do now.
#[derive(Clone, Copy, Default)]
pub struct Can {
    /// An update waits for a restart.
    pub update: bool,
    pub hibernate: bool,
    /// Somebody else uses this PC, too.
    pub others: bool,
    pub firmware: bool,
}

impl Can {
    /// Asks Windows. A few questions to the registry, so it is asked when a menu opens and not while it is drawn.
    pub fn now() -> Can {
        let (mut c, mut kind) = (SYSTEM_POWER_CAPABILITIES::default(), FIRMWARE_TYPE::default());
        // SAFETY: both fill what is given here.
        let (known, _) = unsafe { (GetPwrCapabilities(&mut c), GetFirmwareType(&mut kind)) };
        // Windows keeps a small file only for its quick start; it can't hold the whole memory.
        const SMALL: u8 = 1;
        let shown = reg::get_dword_lm(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\FlyoutMenuSettings", "ShowHibernateOption");
        let one_user = reg::get_dword_lm(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System", "HideFastUserSwitching");
        Can {
            update: pe_info::update_reboot_ready(),
            hibernate: known && c.SystemS4 && c.HiberFilePresent && c.HiberFileType != SMALL && shown != Some(0),
            others: one_user != Some(1) && people() > 1,
            firmware: kind == FirmwareTypeUefi,
        }
    }

    /// The menu, from the lightest to the last.
    pub fn list(self) -> Vec<Way> {
        let all = [
            (Way::SwitchUser, self.others),
            (Way::SignOut, true),
            (Way::Sleep, true),
            (Way::Hibernate, self.hibernate),
            (Way::UpdateRestart, self.update),
            (Way::UpdateOff, self.update),
            (Way::Restart, true),
            (Way::Off, true),
        ];
        all.into_iter().filter(|w| w.1).map(|w| w.0).collect()
    }

    /// Other places to restart to.
    pub fn elsewhere(self) -> Vec<Way> {
        if self.firmware { vec![Way::Recovery, Way::Firmware] } else { vec![Way::Recovery] }
    }
}

/// How many people have signed in here. Accounts of Windows itself have other numbers.
fn people() -> usize {
    let all = reg::subkeys_lm(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList");
    all.iter().filter(|s| (s.starts_with("S-1-5-21-") || s.starts_with("S-1-12-1-")) && !s.ends_with(".bak")).count()
}

impl Way {
    const ALL: [Way; 10] = [
        Way::SwitchUser, Way::SignOut, Way::Sleep, Way::Hibernate, Way::UpdateRestart, Way::UpdateOff, Way::Restart,
        Way::Off, Way::Recovery, Way::Firmware,
    ];

    /// For the numbers of menus and buttons.
    pub fn of(number: i32) -> Option<Way> {
        Way::ALL.get(usize::try_from(number).ok()?).copied()
    }

    pub fn label(self) -> &'static str {
        match self {
            Way::SwitchUser => "Switch user",
            Way::SignOut => "Sign out",
            Way::Sleep => "Sleep",
            Way::Hibernate => "Hibernate",
            Way::UpdateRestart => "Update and restart",
            Way::UpdateOff => "Update and shut down",
            Way::Restart => "Restart",
            Way::Off => "Shut down",
            Way::Recovery => "Restart to recovery",
            Way::Firmware => "Restart to UEFI settings",
        }
    }

    pub fn glyph(self) -> u16 {
        match self {
            Way::SwitchUser => 0xE748,
            Way::SignOut => 0xF3B1,
            Way::Sleep => 0xE708,
            Way::Hibernate => 0xE823,
            Way::UpdateRestart => 0xE777,
            Way::Restart | Way::Recovery | Way::Firmware => 0xE72C,
            Way::UpdateOff | Way::Off => 0xE7E8,
        }
    }

    /// The question before it, for what closes programs. The second text is on the button.
    pub fn question(self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Way::SwitchUser | Way::Sleep | Way::Hibernate => return None,
            Way::SignOut => ("Sign out now?", "Sign out"),
            Way::UpdateRestart => ("Update and restart?", "Restart"),
            Way::UpdateOff => ("Update and shut down?", "Shut down"),
            Way::Restart => ("Restart now?", "Restart"),
            Way::Off => ("Shut down now?", "Shut down"),
            Way::Recovery => ("Restart to recovery?", "Restart"),
            Way::Firmware => ("Restart to UEFI settings?", "Restart"),
        })
    }
}

/// Does it, without a question.
pub fn go(way: Way) {
    match way {
        Way::SwitchUser => {
            // SAFETY: our own session; the programs in it go on.
            if let Err(e) = unsafe { WTSDisconnectSession(None, WTS_CURRENT_SESSION, false) } {
                log(&format!("switch user: Windows refused ({e})"));
            }
        }
        Way::Sleep => sleep(false),
        Way::Hibernate => sleep(true),
        Way::SignOut => exit(EWX_LOGOFF),
        Way::UpdateRestart | Way::UpdateOff => {
            let restart = way == Way::UpdateRestart;
            // Installing begins at once then, and would cut off what is being printed.
            let printing = aether_shell_core::devices::printers::has_active_print_jobs();
            if printing || !pe_info::update_initiate_shutdown(restart) {
                go(if restart { Way::Restart } else { Way::Off });
            }
        }
        Way::Restart => exit(EWX_REBOOT),
        Way::Off => exit(EXIT_WINDOWS_FLAGS(EWX_SHUTDOWN.0 | EWX_POWEROFF.0)),
        Way::Recovery => {
            pe_info::restart_to_recovery();
        }
        // Only an administrator may tell the PC where to start.
        Way::Firmware => {
            let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
            crate::shell::elevate::file(&format!(r"{system}\System32\shutdown.exe"), "/r /fw /t 0");
        }
    }
}

fn exit(how: EXIT_WINDOWS_FLAGS) {
    let why = SHUTDOWN_REASON(SHTDN_REASON_MAJOR_OTHER.0 | SHTDN_REASON_MINOR_OTHER.0 | SHTDN_REASON_FLAG_PLANNED.0);
    if how != EWX_LOGOFF {
        pe_info::allow_shutdown();
    }
    // SAFETY: plain numbers; Windows asks every program first.
    if let Err(e) = unsafe { ExitWindowsEx(how, why) } {
        log(&format!("sign out or shut down: Windows refused ({e})"));
    }
}

fn sleep(deep: bool) {
    pe_info::allow_shutdown();
    // SAFETY: plain switches. It returns when the PC is awake again.
    if !unsafe { windows::Win32::System::Power::SetSuspendState(deep, false, false) } {
        log(if deep { "hibernate: Windows refused" } else { "sleep: Windows refused" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_offers_only_what_works_here() {
        let texts = |c: Can| c.list().into_iter().map(Way::label).collect::<Vec<_>>();
        assert_eq!(texts(Can::default()), ["Sign out", "Sleep", "Restart", "Shut down"]);
        assert_eq!(
            texts(Can { update: true, hibernate: true, others: true, firmware: true }),
            [
                "Switch user", "Sign out", "Sleep", "Hibernate", "Update and restart", "Update and shut down", "Restart",
                "Shut down",
            ]
        );
        assert_eq!(Can::default().elsewhere(), [Way::Recovery]);
    }

    #[test]
    fn numbers_lead_back() {
        for (i, w) in Way::ALL.into_iter().enumerate() {
            assert_eq!((w as usize, Way::of(i as i32)), (i, Some(w)));
        }
        assert!(Way::of(-1).is_none() && Way::of(10).is_none());
    }
}
