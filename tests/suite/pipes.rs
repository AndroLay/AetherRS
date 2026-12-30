//! Programs that send widgets and notch activities (src/shell_ipc.rs): one that stays silent must not block the others.

use aether_shell_core::links::shell_ipc::{CurrentUserPipeSec, read_client};
use std::io::Write;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::PIPE_ACCESS_INBOUND;
use windows::Win32::System::Pipes::*;

/// A pipe like the real ones, `client` as the sender, and what arrived after how long.
fn run(name: &str, max: usize, ms: u64, client: impl FnOnce(std::fs::File) + Send + 'static) -> (Vec<u8>, Duration) {
    let path = format!(r"\\.\pipe\aether-test-{name}-{}", std::process::id());
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let sec = CurrentUserPipeSec::build().expect("the list of who may send");
    // SAFETY: the name and the access list live for the call.
    let h: HANDLE = unsafe {
        let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
        CreateNamedPipeW(PCWSTR(wide.as_ptr()), PIPE_ACCESS_INBOUND, mode, 1, 0, 32 * 1024, 0, Some(sec.as_ptr()))
    };
    assert!(!h.is_invalid());
    let t = std::thread::spawn(move || client(std::fs::OpenOptions::new().write(true).open(path).expect("connects")));
    // SAFETY: our own pipe. An error means that the sender was quicker.
    let _ = unsafe { ConnectNamedPipe(h, None) };
    let start = Instant::now();
    let data = read_client(h, max, ms);
    let took = start.elapsed();
    // SAFETY: our own pipe, used by nobody else.
    let _ = unsafe { CloseHandle(h) };
    let _ = t.join();
    (data, took)
}

#[test]
fn a_silent_sender_is_let_go() {
    let (data, took) = run("silent", 1024, 200, |f| {
        std::thread::sleep(Duration::from_millis(1200));
        drop(f);
    });
    assert!(data.is_empty());
    assert!(took >= Duration::from_millis(150) && took < Duration::from_millis(1000), "{took:?}");
}

#[test]
fn a_message_in_parts_arrives_whole() {
    let (data, _) = run("parts", 64 * 1024, 5000, |mut f| {
        for _ in 0..3 {
            f.write_all(&[b'a'; 5000]).unwrap();
            std::thread::sleep(Duration::from_millis(30));
        }
    });
    assert_eq!(data.len(), 15000);
}

#[test]
fn too_much_is_cut_off() {
    let (data, _) = run("much", 6000, 5000, |mut f| {
        let _ = f.write_all(&[b'a'; 20000]);
    });
    assert_eq!(data.len(), 6000);
}
