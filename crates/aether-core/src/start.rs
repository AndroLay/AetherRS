//! Starts other programs. The names and the meaning are those of `std::process::Command`, as far as AetherRS uses it.
//!
//! Why not the one of Rust: it brings about 40 KB into each of our thirty programs, for a list of environment variables
//! that nobody here changes. It also lets a new program inherit whatever is open at that moment; here it only gets
//! what it was given.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, WAIT_OBJECT_0};
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, SearchPathW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, TerminateProcess, WaitForSingleObject, CREATE_UNICODE_ENVIRONMENT, INFINITE, PROCESS_CREATION_FLAGS,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
};

/// What a program reads from and writes to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stdio {
    /// The same as this program.
    #[default]
    Inherit,
    Null,
    Piped,
}

impl Stdio {
    pub fn null() -> Self {
        Self::Null
    }
    pub fn piped() -> Self {
        Self::Piped
    }
}

#[derive(Debug)]
pub struct Command {
    exe: OsString,
    args: Vec<OsString>,
    flags: u32,
    dir: Option<PathBuf>,
    env: Vec<(OsString, OsString)>,
    /// In, out, errors; `None` = not said.
    io: [Option<Stdio>; 3],
}

impl Command {
    pub fn new(exe: impl AsRef<OsStr>) -> Self {
        Self { exe: exe.as_ref().into(), args: Vec::new(), flags: 0, dir: None, env: Vec::new(), io: [None; 3] }
    }
    pub fn arg(&mut self, arg: impl AsRef<OsStr>) -> &mut Self {
        self.args.push(arg.as_ref().into());
        self
    }
    pub fn args<S: AsRef<OsStr>>(&mut self, args: impl IntoIterator<Item = S>) -> &mut Self {
        self.args.extend(args.into_iter().map(|a| a.as_ref().into()));
        self
    }
    pub fn creation_flags(&mut self, flags: u32) -> &mut Self {
        self.flags = flags;
        self
    }
    pub fn current_dir(&mut self, dir: impl AsRef<Path>) -> &mut Self {
        self.dir = Some(dir.as_ref().into());
        self
    }
    pub fn env(&mut self, name: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> &mut Self {
        self.env.push((name.as_ref().into(), value.as_ref().into()));
        self
    }
    pub fn stdin(&mut self, to: Stdio) -> &mut Self {
        self.io[0] = Some(to);
        self
    }
    pub fn stdout(&mut self, to: Stdio) -> &mut Self {
        self.io[1] = Some(to);
        self
    }
    pub fn stderr(&mut self, to: Stdio) -> &mut Self {
        self.io[2] = Some(to);
        self
    }
    pub fn get_program(&self) -> &OsStr {
        &self.exe
    }
    pub fn get_args(&self) -> &[OsString] {
        &self.args
    }

    /// Starts it and goes on.
    pub fn spawn(&mut self) -> io::Result<Child> {
        let child = self.begin(self.io.map(Option::unwrap_or_default))?;
        // Its window may come to the front; otherwise it can open behind a maximized one.
        // SAFETY: no pointers; an error only means that we are not in front ourselves.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id()) };
        Ok(child)
    }

    /// Starts it and waits until it ends.
    pub fn status(&mut self) -> io::Result<ExitStatus> {
        self.spawn()?.wait()
    }

    /// Starts it, waits, and answers what it wrote.
    pub fn output(&mut self) -> io::Result<Output> {
        let [a, b, c] = self.io;
        self.begin([a.unwrap_or(Stdio::Null), b.unwrap_or(Stdio::Piped), c.unwrap_or(Stdio::Piped)])?.wait_with_output()
    }

    fn begin(&self, io: [Stdio; 3]) -> io::Result<Child> {
        // Two starts at the same time would give each other's pipes to both programs, and one would wait for the other.
        static ONE: Mutex<()> = Mutex::new(());

        let exe = find(&self.exe)?;
        let mut line = command_line(&self.exe, &self.args)?;
        let dir = self.dir.as_ref().map(|d| wide(d.as_os_str())).transpose()?;
        let env = (!self.env.is_empty()).then(|| environment(&self.env)).transpose()?;

        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let std = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
        let mut theirs = [const { None }; 3];
        let mut ours = [const { None }; 3];
        for (n, how) in io.into_iter().enumerate() {
            match how {
                Stdio::Inherit => {}
                Stdio::Null => theirs[n] = Some(nothing()?),
                Stdio::Piped => {
                    let (read, write) = pipe()?;
                    let (his, mine) = if n == 0 { (read, write) } else { (write, read) };
                    // SAFETY: our own end of the pipe, just made.
                    unsafe { SetHandleInformation(HANDLE(mine.as_raw_handle()), HANDLE_FLAG_INHERIT.0, Default::default()) }?;
                    (theirs[n], ours[n]) = (Some(his), Some(File::from(mine)));
                }
            }
        }
        let handle = |n: usize| theirs[n].as_ref().map_or_else(|| own(std[n]), |h: &OwnedHandle| HANDLE(h.as_raw_handle()));
        let all = [handle(0), handle(1), handle(2)];
        // A window program has none of the three, and then nothing goes to the new one at all.
        let any = all.iter().any(|h| !h.0.is_null());
        let start = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            dwFlags: if any { STARTF_USESTDHANDLES } else { Default::default() },
            hStdInput: all[0],
            hStdOutput: all[1],
            hStdError: all[2],
            ..Default::default()
        };
        let mut made = PROCESS_INFORMATION::default();
        let flags = PROCESS_CREATION_FLAGS(self.flags) | CREATE_UNICODE_ENVIRONMENT;
        // SAFETY: every text ends with a zero and lives for the call, as do the handles; `line` may be written to.
        let done = unsafe {
            CreateProcessW(
                PCWSTR(exe.as_ptr()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                any,
                flags,
                env.as_ref().map(|e| e.as_ptr().cast()),
                dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
                &start,
                &mut made,
            )
        };
        if done.is_err() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both are new and only ours. The one of the thread is not needed.
        let process = unsafe {
            drop(OwnedHandle::from_raw_handle(made.hThread.0));
            OwnedHandle::from_raw_handle(made.hProcess.0)
        };
        let [stdin, stdout, stderr] = ours;
        Ok(Child { process, id: made.dwProcessId, stdin, stdout, stderr })
    }
}

/// A program that was started. Letting go of it doesn't end it.
#[derive(Debug)]
pub struct Child {
    process: OwnedHandle,
    id: u32,
    pub stdin: Option<File>,
    pub stdout: Option<File>,
    pub stderr: Option<File>,
}

impl Child {
    pub fn id(&self) -> u32 {
        self.id
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.process.as_raw_handle())
    }

    /// Waits until it ends. It can't wait for more input then.
    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        self.stdin = None;
        // SAFETY: our own handle of the process.
        match unsafe { WaitForSingleObject(self.handle(), INFINITE) } {
            WAIT_OBJECT_0 => self.code(),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// How it ended, if it has.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        // SAFETY: our own handle of the process.
        if unsafe { WaitForSingleObject(self.handle(), 0) } == WAIT_OBJECT_0 { self.code().map(Some) } else { Ok(None) }
    }

    fn code(&self) -> io::Result<ExitStatus> {
        let mut code = 0;
        // SAFETY: our own handle; the number lives for the call.
        unsafe { GetExitCodeProcess(self.handle(), &mut code) }?;
        Ok(ExitStatus(code))
    }

    pub fn kill(&mut self) -> io::Result<()> {
        if self.try_wait()?.is_some() {
            return Ok(());
        }
        // SAFETY: our own handle of the process.
        Ok(unsafe { TerminateProcess(self.handle(), 1) }?)
    }

    pub fn wait_with_output(mut self) -> io::Result<Output> {
        self.stdin = None;
        let all = |file: Option<File>| {
            let mut got = Vec::new();
            file.map_or(Ok(0), |mut f| f.read_to_end(&mut got)).map(|_| got)
        };
        let errors = self.stderr.take();
        // Both at once: a program that fills one of them waits until somebody reads it.
        let second = std::thread::Builder::new().spawn(move || all(errors))?;
        let stdout = all(self.stdout.take())?;
        let stderr = second.join().unwrap_or_else(|_| Ok(Vec::new()))?;
        Ok(Output { status: self.wait()?, stdout, stderr })
    }
}

impl AsRawHandle for Child {
    fn as_raw_handle(&self) -> RawHandle {
        self.process.as_raw_handle()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitStatus(u32);

impl ExitStatus {
    pub fn success(self) -> bool {
        self.0 == 0
    }
    pub fn code(self) -> Option<i32> {
        Some(self.0 as i32)
    }
}

#[derive(Debug)]
pub struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

fn wide(s: &OsStr) -> io::Result<Vec<u16>> {
    let mut w: Vec<u16> = s.encode_wide().collect();
    if w.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    w.push(0);
    Ok(w)
}

/// A bare name is looked for beside our own program, in Windows, and in PATH. Never in the current folder: somebody could
/// have put a program with that name there.
fn find(exe: &OsStr) -> io::Result<Vec<u16>> {
    let path = Path::new(exe);
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("bat") || e.eq_ignore_ascii_case("cmd")) {
        // The command line of these is read by other rules, and what is in it could become a command.
        return Err(io::ErrorKind::Unsupported.into());
    }
    if exe.as_encoded_bytes().iter().any(|b| b"\\/:".contains(b)) {
        let mut full = exe.to_os_string();
        if path.extension().is_none() {
            full.push(".exe");
        }
        return wide(&full);
    }
    let windows = windows_dir();
    let mut places = crate::log::exe_dir().into_os_string();
    for more in [format!("{windows}\\System32").as_ref(), windows.as_ref(), std::env::var_os("PATH").unwrap_or_default().as_os_str()] {
        places.push(";");
        places.push(more);
    }
    let (places, name) = (wide(&places)?, wide(exe)?);
    let mut found = vec![0u16; 1024];
    loop {
        // SAFETY: the texts end with a zero; the call gets the true length of the buffer.
        let n = unsafe { SearchPathW(PCWSTR(places.as_ptr()), PCWSTR(name.as_ptr()), w!(".exe"), Some(&mut found), None) } as usize;
        if n == 0 {
            return Err(io::Error::last_os_error());
        }
        if n < found.len() {
            found.truncate(n + 1);
            return Ok(found);
        }
        found.resize(n + 1, 0);
    }
}

fn windows_dir() -> String {
    let mut b = [0u16; 260];
    // SAFETY: the call gets the true length of the buffer.
    let n = unsafe { GetWindowsDirectoryW(Some(&mut b)) } as usize;
    String::from_utf16_lossy(&b[..n.min(b.len())])
}

/// As every program made with C or Rust reads it again.
fn command_line(exe: &OsStr, args: &[OsString]) -> io::Result<Vec<u16>> {
    const QUOTE: u16 = b'"' as u16;
    const SLASH: u16 = b'\\' as u16;
    let mut line = vec![QUOTE];
    line.extend(exe.encode_wide());
    line.push(QUOTE);
    for arg in args {
        line.push(b' '.into());
        let quoted = arg.is_empty() || arg.as_encoded_bytes().iter().any(|b| b" \t".contains(b));
        line.extend(quoted.then_some(QUOTE));
        let mut slashes = 0;
        for c in arg.encode_wide() {
            if c == SLASH {
                slashes += 1;
            } else {
                if c == QUOTE {
                    line.extend(std::iter::repeat_n(SLASH, slashes + 1));
                }
                slashes = 0;
            }
            line.push(c);
        }
        if quoted {
            line.extend(std::iter::repeat_n(SLASH, slashes));
            line.push(QUOTE);
        }
    }
    if line.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    line.push(0);
    Ok(line)
}

/// Our own variables with these added or changed.
fn environment(more: &[(OsString, OsString)]) -> io::Result<Vec<u16>> {
    let mut all: Vec<_> = std::env::vars_os().filter(|(k, _)| !more.iter().any(|(m, _)| m.eq_ignore_ascii_case(k))).collect();
    all.extend(more.iter().cloned());
    let mut block = Vec::new();
    for (mut k, v) in all {
        k.push("=");
        k.push(v);
        block.extend(wide(&k)?);
    }
    block.push(0);
    Ok(block)
}

fn shared() -> SECURITY_ATTRIBUTES {
    SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, bInheritHandle: true.into(), ..Default::default() }
}

/// A file that is always empty and keeps nothing.
fn nothing() -> io::Result<OwnedHandle> {
    let (rights, share) = (FILE_GENERIC_READ | FILE_GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE);
    // SAFETY: a constant name; the handle is new and only ours.
    unsafe {
        let h = CreateFileW(w!("NUL"), rights.0, share, Some(&shared()), OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None)?;
        Ok(OwnedHandle::from_raw_handle(h.0))
    }
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    // SAFETY: the two places live for the call; both handles are new and only ours.
    unsafe {
        CreatePipe(&mut read, &mut write, Some(&shared()), 0)?;
        Ok((OwnedHandle::from_raw_handle(read.0), OwnedHandle::from_raw_handle(write.0)))
    }
}

/// What this program itself reads from or writes to. None in a program with windows only.
fn own(which: STD_HANDLE) -> HANDLE {
    // SAFETY: only a question to Windows.
    unsafe { GetStdHandle(which) }.ok().filter(|h| !h.is_invalid()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(exe: &str, args: &[&str]) -> String {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let w = command_line(exe.as_ref(), &args).unwrap();
        String::from_utf16(&w[..w.len() - 1]).unwrap()
    }

    #[test]
    fn arguments_come_out_as_they_went_in() {
        assert_eq!(line("prog", &["aaa", "bbb", "ccc"]), "\"prog\" aaa bbb ccc");
        assert_eq!(line("prog", &[r"C:\"]), r#""prog" C:\"#);
        assert_eq!(line("prog", &[r"C:\a b\"]), r#""prog" "C:\a b\\""#);
        assert_eq!(line("prog", &[""]), r#""prog" """#);
        assert_eq!(line("prog", &[r#"a"b"#, r#"c\"d"#]), r#""prog" a\"b c\\\"d"#);
        assert_eq!(line("prog", &["\t"]), "\"prog\" \"\t\"");
        assert!(command_line("a".as_ref(), &["b\0c".into()]).is_err());
    }

    #[test]
    fn a_program_is_found_and_says_something() {
        let out = Command::new("cmd").args(["/c", "echo hello& exit 3"]).creation_flags(0x0800_0000).output().unwrap();
        assert_eq!((out.stdout.as_slice(), out.status.code()), (b"hello\r\n".as_slice(), Some(3)));
        let out = Command::new("cmd").args(["/c", "echo %AE_T%"]).env("AE_T", "yes").creation_flags(0x0800_0000).output().unwrap();
        assert_eq!(out.stdout, b"yes\r\n");
        assert_eq!(Command::new("there-is-no-such-program").spawn().unwrap_err().raw_os_error(), Some(2));
        assert!(Command::new("a.cmd").spawn().is_err());
    }
}
