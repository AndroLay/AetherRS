//! Settings belong to one Windows account on one PC.
//!
//! Everything AetherRS remembers lies in its own folder. Normally that folder is inside the account's profile, but it can
//! be copied to another account or another PC, or lie in a place that several accounts use. The folder therefore knows
//! whose settings are in it. When somebody else starts AetherRS there, the settings of the first one are put aside,
//! untouched, and come back when that account uses the folder again.

use std::path::{Path, PathBuf};

const OWNER: &str = "owner.txt";
const ASIDE: &str = "accounts";

/// What belongs to the program and not to a person. Everything else is personal: a new kind of file is so by itself.
fn is_program(name: &str) -> bool {
    let n = name.to_lowercase();
    [".exe", ".dll", ".winmd", ".prev", ".log"].iter().any(|e| n.ends_with(e))
        || n.contains(".exe.")
        || [OWNER, ASIDE, "lang", "downloads", "install-manifest.txt", "backup", "logs"].contains(&n.as_str())
}

fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// The Windows account: the bytes of its security identifier (SID).
fn account() -> Option<String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetLengthSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    // SAFETY: the buffer is aligned for the structure and large enough for what Windows says it needs; the handle is closed
    // once; the SID has the length Windows gives.
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).ok()?;
        let mut n = 0u32;
        let _ = GetTokenInformation(t, TokenUser, None, 0, &mut n);
        let mut b = vec![0u64; (n as usize).div_ceil(8).max(8)];
        let ok = GetTokenInformation(t, TokenUser, Some(b.as_mut_ptr().cast()), (b.len() * 8) as u32, &mut n).is_ok();
        let _ = CloseHandle(t);
        if !ok {
            return None;
        }
        let sid = (*(b.as_ptr() as *const TOKEN_USER)).User.Sid;
        let all = std::slice::from_raw_parts(sid.0 as *const u8, GetLengthSid(sid) as usize);
        Some(all.iter().map(|b| format!("{b:02x}")).collect())
    }
}

/// This account on this PC. Only a number made from both is ever written down.
pub fn me() -> Option<String> {
    let pc = crate::reg::get_string_lm(r"SOFTWARE\Microsoft\Cryptography", "MachineGuid")?;
    Some(format!("{:016x}", hash(&format!("{}@{pc}", account()?))))
}

/// The folder is in the profile of another account: an administrator opened a program of that account. Nothing is moved.
fn is_foreign(dir: &Path) -> bool {
    let Some(own) = std::env::var_os("USERPROFILE").map(PathBuf::from) else { return true };
    let low = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase() + "\\";
    let (dir, own) = (low(dir), low(&own));
    let all = Path::new(own.trim_end_matches('\\')).parent().map(low);
    !dir.starts_with(&own) && all.is_some_and(|a| dir.starts_with(&a) && !dir[a.len()..].starts_with("public\\"))
}

/// Before anything is read: makes sure that the settings in the program's folder are the ones of this account.
pub fn settle() {
    let dir = crate::log::exe_dir();
    let Some(me) = me() else { return };
    if is_foreign(&dir) {
        return;
    }
    if let Some(n) = settle_as(&dir, &me) {
        crate::log::log(&format!("[profile] the settings of another account or PC were put aside ({n} entries)"));
    }
}

/// How many entries were put aside; nothing = the settings are ours already.
pub fn settle_as(dir: &Path, me: &str) -> Option<usize> {
    let file = dir.join(OWNER);
    let owner = std::fs::read_to_string(&file).ok().map(|s| s.trim().to_string()).filter(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    match owner {
        Some(o) if o == me => return None,
        None => {
            let _ = std::fs::write(&file, me);
            return None;
        }
        Some(o) => {
            // The name first: a second program that starts now must not do the same.
            std::fs::write(&file, me).ok()?;
            let theirs = dir.join(ASIDE).join(&o);
            std::fs::create_dir_all(&theirs).ok()?;
            let mut moved = 0;
            for e in std::fs::read_dir(dir).ok()?.flatten() {
                let name = e.file_name();
                if !is_program(&name.to_string_lossy()) && std::fs::rename(e.path(), theirs.join(&name)).is_ok() {
                    moved += 1;
                }
            }
            let ours = dir.join(ASIDE).join(me);
            for e in std::fs::read_dir(&ours).into_iter().flatten().flatten() {
                let to = dir.join(e.file_name());
                if !to.exists() {
                    let _ = std::fs::rename(e.path(), to);
                }
            }
            // Goes only when it is empty.
            let _ = std::fs::remove_dir(&ours);
            Some(moved)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_account_gets_its_own_settings_back() {
        let d = std::env::temp_dir().join(format!("aether-profile-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Clock")).unwrap();
        let (a, b) = ("00000000000000aa", "00000000000000bb");
        let read = |n: &str| std::fs::read_to_string(d.join(n)).ok();
        std::fs::write(d.join("aethershell.exe"), "x").unwrap();
        std::fs::write(d.join("settings.ini"), "of a").unwrap();
        std::fs::write(d.join("Clock").join("alarms"), "7:00").unwrap();
        assert_eq!(settle_as(&d, a), None);
        assert_eq!(settle_as(&d, b), Some(2));
        assert_eq!((read("settings.ini"), read("aethershell.exe")), (None, Some("x".into())));
        std::fs::write(d.join("settings.ini"), "of b").unwrap();
        assert_eq!(settle_as(&d, b), None);
        assert_eq!(settle_as(&d, a), Some(1));
        assert_eq!(read("settings.ini").as_deref(), Some("of a"));
        assert_eq!(read("Clock\\alarms").as_deref(), Some("7:00"));
        settle_as(&d, b);
        assert_eq!(read("settings.ini").as_deref(), Some("of b"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn this_account_has_a_name_that_stays() {
        let m = me().unwrap();
        assert_eq!((m.len(), me()), (16, Some(m)));
        assert!(!is_foreign(&PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join("AppData")));
        assert!(!is_foreign(Path::new("D:\\Tools\\AetherRS")));
    }
}
