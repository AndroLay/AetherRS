//! VPN connections: the list, adding, removing, connecting.

use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::GUID;

use aether_core::few::SortFew;
use crate::quick::panel::invalidate_panel;
use crate::quick::secret::Secret;
use crate::wide::to_wide_z;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[repr(C)]
struct RasEntryNameW {
    dw_size: u32,
    sz_entry_name: [u16; 257],
    dw_flags: u32,
    sz_phonebook_path: [u16; 261],
}

#[repr(C)]
struct RasConnW {
    dw_size: u32,
    hrasconn: *mut c_void,
    sz_entry_name: [u16; 257],
    sz_device_type: [u16; 17],
    sz_device_name: [u16; 129],
    sz_phonebook: [u16; 260],
    dw_sub_entry: u32,
    guid_entry: GUID,
    dw_flags: u32,
    luid: u64,
    guid_correlation_id: GUID,
}

#[link(name = "rasapi32")]
extern "system" {
    fn RasEnumEntriesW(
        reserved: *const u16,
        phonebook: *const u16,
        entries: *mut RasEntryNameW,
        cb: *mut u32,
        entries_count: *mut u32,
    ) -> u32;
    fn RasEnumConnectionsW(
        conns: *mut RasConnW,
        cb: *mut u32,
        conns_count: *mut u32,
    ) -> u32;
    fn RasSetCredentialsW(phonebook: *const u16, entry: *const u16, cred: *const RasCredentialsW, clear: i32) -> u32;
    fn RasDeleteEntryW(phonebook: *const u16, entry: *const u16) -> u32;
}

#[repr(C)]
struct RasCredentialsW {
    dw_size: u32,
    dw_mask: u32,
    user: [u16; 257],
    password: [u16; 257],
    domain: [u16; 16],
}

/// Windows keeps the name and password with the connection, as when they are typed in its own Settings. They are not
/// given to `rasdial` on its command line, where every other program could read them.
fn vpn_credentials(book: &str, entry: &str, user: &str, password: &str) -> bool {
    let mut c = RasCredentialsW { dw_size: std::mem::size_of::<RasCredentialsW>() as u32, dw_mask: 1 | 2, user: [0; 257], password: [0; 257], domain: [0; 16] };
    c.user.iter_mut().take(256).zip(user.encode_utf16()).for_each(|(a, b)| *a = b);
    c.password.iter_mut().take(256).zip(password.encode_utf16()).for_each(|(a, b)| *a = b);
    let (b, e) = (to_wide_z(book), to_wide_z(entry));
    // SAFETY: the texts and the structure live for the call.
    let rc = unsafe { RasSetCredentialsW(if book.is_empty() { std::ptr::null() } else { b.as_ptr() }, e.as_ptr(), &c, 0) };
    // Nothing of the password stays behind in this process.
    c.password.fill(0);
    std::hint::black_box(&c);
    rc == 0
}

#[derive(Clone)]
pub struct VpnEntry {
    pub name: String,
    pub connected: bool,
    /// The file Windows keeps it in.
    pub(crate) book: String,
}

static VPN_LIST: OnceLock<Mutex<Vec<VpnEntry>>> = OnceLock::new();
static VPN_STATUS: OnceLock<Mutex<String>> = OnceLock::new();
static VPN_BUSY: AtomicBool = AtomicBool::new(false);

pub(crate) fn vpn_list_lock() -> &'static Mutex<Vec<VpnEntry>> {
    VPN_LIST.get_or_init(|| Mutex::new(Vec::new()))
}

fn vpn_status_lock() -> &'static Mutex<String> {
    VPN_STATUS.get_or_init(|| Mutex::new(String::new()))
}

pub fn vpn_entries() -> Vec<VpnEntry> {
    vpn_list_lock().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn vpn_say(s: impl Into<String>) {
    if let Ok(mut g) = vpn_status_lock().lock() {
        *g = s.into();
    }
    invalidate_panel();
}

/// What a new connection needs. `kind` as Windows names them; `key` only for L2TP.
#[derive(Default)]
pub struct VpnNew {
    pub name: String,
    pub server: String,
    pub kind: &'static str,
    pub user: String,
    pub password: Secret,
    pub key: Secret,
}

/// Make a connection for this user. Windows' own command does it, so its Settings know the connection as well.
pub fn vpn_add(new: VpnNew) {
    if VPN_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    vpn_say(format!("Adding {}...", new.name));
    let started = aether_core::background::aside("qs-vpn-add", move || {
        // The texts go along as variables, so nothing in them can be taken for a command.
        const DO: &str = "$ErrorActionPreference='Stop'; $a=@{Name=$env:AE_NAME;ServerAddress=$env:AE_SERVER;TunnelType=$env:AE_KIND;RememberCredential=$true;Force=$true}; if($env:AE_KEY){$a.L2tpPsk=$env:AE_KEY}; try{Add-VpnConnection @a -WarningAction SilentlyContinue}catch{[Console]::Out.Write($_.Exception.Message);exit 1}";
        let out = Command::new("powershell.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-NonInteractive", "-Command", DO])
            .env("AE_NAME", &new.name)
            .env("AE_SERVER", &new.server)
            .env("AE_KIND", new.kind)
            .env("AE_KEY", if new.kind == "L2tp" { &*new.key } else { "" })
            .output();
        vpn_refresh();
        let said = match out {
            Ok(o) if o.status.success() => {
                let book = vpn_entries().into_iter().find(|v| v.name.eq_ignore_ascii_case(&new.name)).map(|v| v.book).unwrap_or_default();
                if new.user.is_empty() || vpn_credentials(&book, &new.name, &new.user, &new.password) {
                    format!("Added {}", new.name)
                } else {
                    "Added, but the user name and password could not be saved".into()
                }
            }
            Ok(o) => {
                let why = String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").trim().chars().take(90).collect::<String>();
                if why.is_empty() { "The connection could not be added".into() } else { why }
            }
            Err(_) => "The connection could not be added".into(),
        };
        VPN_BUSY.store(false, Ordering::SeqCst);
        vpn_say(said);
    });
    if !started {
        VPN_BUSY.store(false, Ordering::SeqCst);
    }
}

pub fn vpn_remove(v: &VpnEntry) {
    let (b, e) = (to_wide_z(&v.book), to_wide_z(&v.name));
    // SAFETY: both texts live for the call.
    let rc = unsafe { RasDeleteEntryW(if v.book.is_empty() { std::ptr::null() } else { b.as_ptr() }, e.as_ptr()) };
    vpn_refresh();
    vpn_say(match rc {
        0 => format!("Removed {}", v.name),
        5 => "This connection belongs to all users; only an administrator can remove it".into(),
        _ => format!("{} could not be removed", v.name),
    });
}

pub fn vpn_status_text() -> String {
    vpn_status_lock().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn vpn_is_any_connected() -> bool {
    vpn_entries().iter().any(|v| v.connected)
}

pub fn vpn_refresh() {
    let mut connected_names: Vec<String> = Vec::new();
    unsafe {
        let mut conns: [RasConnW; 16] = std::mem::zeroed();
        for c in &mut conns {
            c.dw_size = std::mem::size_of::<RasConnW>() as u32;
        }
        let mut cb = std::mem::size_of_val(&conns) as u32;
        let mut count: u32 = 0;
        if RasEnumConnectionsW(conns.as_mut_ptr(), &mut cb, &mut count) == 0 {
            for c in conns.iter().take((count as usize).min(16)) {
                let n = c.sz_entry_name.iter().position(|&ch| ch == 0).unwrap_or(0);
                let s = String::from_utf16_lossy(&c.sz_entry_name[..n]).trim().to_string();
                if !s.is_empty() {
                    connected_names.push(s);
                }
            }
        }
    }

    let mut entries = Vec::new();
    unsafe {
        let mut buf: [RasEntryNameW; 24] = std::mem::zeroed();
        for e in &mut buf {
            e.dw_size = std::mem::size_of::<RasEntryNameW>() as u32;
        }
        let mut cb = std::mem::size_of_val(&buf) as u32;
        let mut count: u32 = 0;
        if RasEnumEntriesW(std::ptr::null(), std::ptr::null(), buf.as_mut_ptr(), &mut cb, &mut count) == 0 {
            for e in buf.iter().take((count as usize).min(24)) {
                let n = e.sz_entry_name.iter().position(|&ch| ch == 0).unwrap_or(0);
                let name = String::from_utf16_lossy(&e.sz_entry_name[..n]).trim().to_string();
                if !name.is_empty() {
                    let connected = connected_names.iter().any(|c| c.eq_ignore_ascii_case(&name));
                    let n = e.sz_phonebook_path.iter().position(|&ch| ch == 0).unwrap_or(0);
                    entries.push(VpnEntry { name, connected, book: String::from_utf16_lossy(&e.sz_phonebook_path[..n]) });
                }
            }
        }
    }
    entries.sort_few_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.cmp(&b.name)));
    if let Ok(mut g) = vpn_list_lock().lock() {
        *g = entries;
    }
}

pub fn vpn_toggle(name: String, disconnect: bool, user: Option<String>, pass: Option<Secret>) {
    if VPN_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Ok(mut g) = vpn_status_lock().lock() {
        *g = if disconnect {
            format!("Disconnecting {name}...")
        } else {
            format!("Connecting to {name}...")
        };
    }
    invalidate_panel();
    aether_core::background::aside("qs-vpn", move || {
        let book = vpn_entries().into_iter().find(|v| v.name == name).map(|v| v.book).unwrap_or_default();
        if let (false, Some(u), Some(p)) = (disconnect, &user, &pass) {
            if !u.is_empty() {
                vpn_credentials(&book, &name, u, p);
            }
        }
        // Connecting can take a minute; the password isn't needed for that any more.
        drop(pass);
        let mut cmd = Command::new("rasdial.exe");
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.arg(&name);
        if disconnect {
            cmd.arg("/DISCONNECT");
        } else if !book.is_empty() {
            cmd.arg(format!("/PHONEBOOK:{book}"));
        }
        let out = cmd.output();
        let ok = out.as_ref().is_ok_and(|o| o.status.success());
        // Windows' numbers for "wrong name or password" and "needs one".
        let code = out.ok().and_then(|o| o.status.code()).unwrap_or(0);
        vpn_refresh();
        VPN_BUSY.store(false, Ordering::SeqCst);
        if let Ok(mut g) = vpn_status_lock().lock() {
            *g = if disconnect {
                if ok { format!("Disconnected {name}") } else { format!("Failed to disconnect {name}") }
            } else if ok {
                format!("Connected to {name}")
            } else {
                match code {
                    691 | 703 => "Sign-in needed: use the key symbol beside the connection".to_string(),
                    800 | 809 | 868 => "The server can't be reached. Check its address".to_string(),
                    c => format!("Could not connect (error {c})"),
                }
            };
        }
        invalidate_panel();
    });
}
