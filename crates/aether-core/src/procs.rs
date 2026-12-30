//! Every process of this PC with what it has used, in one question to Windows. Nothing is opened and nothing is copied
//! but what the caller keeps, so a look costs the same whether a program may be opened or not. And how busy each core was.

use std::ffi::c_void;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, buf: *mut c_void, len: u32, need: *mut u32) -> i32;
}

const PROCESSES: u32 = 5;
const CORES: u32 = 8;
const TOO_SMALL: i32 = 0xC000_0004u32 as i32;

/// One entry as Windows writes it (64 bit), without the list of threads behind it.
#[repr(C)]
#[derive(Clone, Copy)]
struct Raw {
    next: u32,
    _threads: u32,
    ws_private: i64,
    _faults: [u32; 2],
    _cycles: u64,
    created: i64,
    user: i64,
    kernel: i64,
    name_bytes: u16,
    _name_room: u16,
    name: *const u16,
    _priority: i32,
    pid: usize,
    parent: usize,
    _handles: u32,
    session: u32,
    _key: usize,
    _sizes: [usize; 9],
    commit: usize,
    _more: [usize; 2],
    _counts: [i64; 3],
    read: i64,
    written: i64,
    _other: i64,
}
const _: () = assert!(std::mem::size_of::<Raw>() == 256);

pub struct Process<'a> {
    pub pid: u32,
    pub parent: u32,
    pub session: u32,
    /// Together with the number this is one process and no other.
    pub started: u64,
    /// Time on the processor, in units of 100 ns.
    pub cpu: u64,
    /// Bytes read and written.
    pub disk: u64,
    /// Memory only this process has, in bytes.
    pub private: u64,
    /// The part of it that is in memory now: what Task Manager calls "Memory".
    pub in_memory: u64,
    /// File name as Windows has it, `Notepad.exe`.
    pub name: &'a [u16],
}

impl Process<'_> {
    /// Is it this program? `name` in small letters. Without making a text of it.
    pub fn is(&self, name: &str) -> bool {
        self.name.len() == name.len() && self.name.iter().zip(name.bytes()).all(|(a, b)| u8::try_from(*a).is_ok_and(|a| a.to_ascii_lowercase() == b))
    }

    /// Small letters, without `.exe`.
    pub fn plain_name(&self) -> String {
        let mut s = String::from_utf16_lossy(self.name).to_lowercase();
        if s.ends_with(".exe") {
            s.truncate(s.len() - 4);
        }
        s
    }
}

/// Calls `f` for every process. false = Windows gave no answer. The room for the answer (about half a megabyte) is given
/// back at the end: between two looks nothing is kept.
pub fn each(mut f: impl FnMut(&Process)) -> bool {
    let mut room = 512 * 1024usize;
    let mut buf: Vec<u64> = Vec::new();
    for _ in 0..6 {
        buf = Vec::with_capacity(room / 8);
        let mut need = 0u32;
        // SAFETY: the buffer has the stated size and the alignment the entries need.
        let r = unsafe { NtQuerySystemInformation(PROCESSES, buf.as_mut_ptr().cast(), room as u32, &mut need) };
        if r == TOO_SMALL {
            // New programs can start before the next question.
            room = ((need as usize).max(room) + 64 * 1024).next_multiple_of(8);
            buf = Vec::new();
            continue;
        }
        if r < 0 {
            return false;
        }
        break;
    }
    if buf.capacity() == 0 {
        return false;
    }
    let (start, end) = (buf.as_ptr() as usize, buf.as_ptr() as usize + room);
    let mut at = start;
    while at + std::mem::size_of::<Raw>() <= end {
        // SAFETY: inside the buffer that Windows just filled; every entry says where the next one begins.
        let p = unsafe { std::ptr::read_unaligned(at as *const Raw) };
        let (n, len) = (p.name as usize, p.name_bytes as usize);
        let name: &[u16] = if n >= start && n % 2 == 0 && n + len <= end {
            // SAFETY: the name lies in the same buffer.
            unsafe { std::slice::from_raw_parts(p.name, len / 2) }
        } else {
            &[]
        };
        f(&Process {
            pid: p.pid as u32,
            parent: p.parent as u32,
            session: p.session,
            started: p.created as u64,
            cpu: (p.user + p.kernel) as u64,
            disk: (p.read as u64).wrapping_add(p.written as u64),
            private: p.commit as u64,
            in_memory: p.ws_private.max(0) as u64,
            name,
        });
        if p.next == 0 {
            break;
        }
        at += p.next as usize;
    }
    true
}

/// The session this program runs in.
pub fn own_session() -> u32 {
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    let mut s = 0;
    // SAFETY: a local variable.
    let _ = unsafe { ProcessIdToSessionId(std::process::id(), &mut s) };
    s
}

/// Per logical processor: (idle, total) so far, in 100 ns.
pub fn core_times(n: usize) -> Vec<(u64, u64)> {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Sppi {
        idle: i64,
        kernel: i64,
        user: i64,
        _dpc: i64,
        _int: i64,
        _int_count: u32,
        _pad: u32,
    }
    let mut v = vec![Sppi::default(); n.max(1)];
    let mut need = 0u32;
    let len = (v.len() * std::mem::size_of::<Sppi>()) as u32;
    // SAFETY: local array with the length passed.
    let st = unsafe { NtQuerySystemInformation(CORES, v.as_mut_ptr() as _, len, &mut need) };
    if st < 0 {
        return Vec::new();
    }
    // Kernel time already includes idle.
    v.iter().map(|p| (p.idle as u64, (p.kernel + p.user) as u64)).collect()
}
