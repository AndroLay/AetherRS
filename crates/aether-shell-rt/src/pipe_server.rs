//! A named pipe that programs of the same user can send to, for as long as somebody owns the [`PipeServer`].

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, GENERIC_WRITE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_INBOUND, SECURITY_ANONYMOUS, SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

use aether_core::background::{Background, Stop};

use aether_shell_core::links::shell_ipc::{CLIENT_MS, CurrentUserPipeSec, read_client};
use crate::wide::to_wide_z;

/// How a pipe is set up.
pub struct Pipe {
    /// `\\.\pipe\...`
    pub name: &'static str,
    pub thread: &'static str,
    pub stack: usize,
    /// Buffer that Windows keeps for one sender.
    pub buffer: usize,
    /// More than this is not read from one sender.
    pub most: usize,
}

/// Listens on a thread that sleeps until somebody connects. Dropping it closes the pipe.
pub struct PipeServer {
    name: &'static str,
    thread: Option<Background>,
}

impl PipeServer {
    /// `got` runs on the thread, with the process that sent and everything it sent. One sender after the other.
    pub fn start(p: Pipe, got: impl FnMut(u32, &[u8]) + Send + 'static) -> Option<Self> {
        let name = p.name;
        let thread = Background::start(p.thread, p.stack, move |stop| listen(&p, &stop, Box::new(got)))?;
        Some(Self { name, thread: Some(thread) })
    }
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        drop(self.thread.take());
        // The thread sleeps until somebody connects, so connect once. Without a pipe to connect to, the thread is just
        // making one or reading from somebody, and sees that it has to stop when that is done.
        let name = to_wide_z(self.name);
        let how = SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS;
        // SAFETY: the name ends in NUL and lives for the call; the handle is closed at once. Opening a pipe does not wait.
        unsafe {
            if let Ok(h) = CreateFileW(PCWSTR(name.as_ptr()), GENERIC_WRITE.0, FILE_SHARE_NONE, None, OPEN_EXISTING, how, None) {
                let _ = CloseHandle(h);
            }
        }
    }
}

fn listen(p: &Pipe, stop: &Stop, mut got: Box<dyn FnMut(u32, &[u8])>) {
    let name = to_wide_z(p.name);
    // Without the list of who may send, Windows' default rights would apply: rather no pipe at all.
    let Some(sec) = CurrentUserPipeSec::build() else { return };
    while !stop.asked() {
        // SAFETY: the name ends in NUL; name and rights live for the call.
        let h = unsafe {
            CreateNamedPipeW(
                PCWSTR(name.as_ptr()),
                PIPE_ACCESS_INBOUND,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                0,
                p.buffer as u32,
                0,
                Some(sec.as_ptr()),
            )
        };
        if h.is_invalid() {
            stop.wait(2000);
            continue;
        }
        // Asked again now that the pipe is there: from here on `drop` can connect to it.
        // SAFETY: our own pipe; waits without using the processor until somebody connects.
        let connected = !stop.asked()
            && unsafe { ConnectNamedPipe(h, None) }.map_or_else(|e| e.code() == ERROR_PIPE_CONNECTED.to_hresult(), |()| true);
        if connected && !stop.asked() {
            let mut pid = 0u32;
            // SAFETY: the pipe is open; `pid` lives for the call.
            let _ = unsafe { GetNamedPipeClientProcessId(h, &mut pid) };
            let data = read_client(h, p.most, CLIENT_MS);
            if !stop.asked() {
                got(pid, &data);
            }
        }
        // SAFETY: made above and not used after this.
        unsafe {
            let _ = DisconnectNamedPipe(h);
            let _ = CloseHandle(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    const NAME: &str = r"\\.\pipe\aether-test-pipe-server";

    fn server(tell: std::sync::mpsc::Sender<(u32, Vec<u8>)>) -> Option<PipeServer> {
        let p = Pipe { name: NAME, thread: "test-pipe", stack: 128 * 1024, buffer: 4096, most: 4096 };
        PipeServer::start(p, move |pid, d| {
            let _ = tell.send((pid, d.to_vec()));
        })
    }

    fn send(text: &[u8]) -> bool {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(NAME) {
                return f.write_all(text).is_ok();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn it_reads_while_it_has_an_owner_and_can_be_started_again() {
        let (tell, told) = channel();
        for round in 0..3 {
            let owner = server(tell.clone());
            assert!(owner.is_some() && send(b"hello"), "round {round}");
            assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok((std::process::id(), b"hello".to_vec())));
            drop(owner);
            // The thread gives back its sender when it ends.
            let end = Instant::now() + Duration::from_secs(5);
            while std::fs::OpenOptions::new().write(true).open(NAME).is_ok() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(Instant::now() < end, "the pipe is gone after its owner, round {round}");
        }
        assert!(told.try_recv().is_err(), "connecting to stop it is not passed on");
    }
}
