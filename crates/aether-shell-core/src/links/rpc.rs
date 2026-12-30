//! Lightweight headless JSON RPC transport (`--agent-rpc <op>`) shared by CLI and detached apps.
//!
//! Each app binary calls `serve(handler)` at the very top of `main()` before creating any Win32
//! window or Direct2D device. Normal GUI launches only pay a ~100 ns argv check.

use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use crate::links::agent_json::Json;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Call `<exe_name> --agent-rpc <op>` next to the running binary with `payload` on stdin.
pub fn call(exe_name: &str, op: &str, payload: &Json) -> Result<Json, String> {
    let dir = aether_core::log::exe_dir();
    let path = dir.join(exe_name);
    if !path.is_file() {
        return Err(format!("{exe_name} is not installed in {}", dir.display()));
    }
    let mut child = Command::new(&path)
        .args(["--agent-rpc", op])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("could not start {exe_name}: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = writeln!(stdin, "{payload}");
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("{exe_name} RPC failed: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let line = stdout
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    if line.is_empty() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("{exe_name} returned no response for '{op}'")
        } else {
            err
        });
    }
    let env = Json::parse(line)
        .map_err(|e| format!("{exe_name} returned invalid JSON for '{op}': {e}"))?;
    if let Some(err) = env.get("err").str() {
        return Err(err.to_string());
    }
    if !env.get("ok").is_null()
        || matches!(env, Json::Obj(ref o) if o.iter().any(|(k, _)| k == "ok"))
    {
        return Ok(env.get("ok").clone());
    }
    Err(format!("{exe_name} returned an unexpected envelope for '{op}'"))
}

/// If launched with `--agent-rpc <op>`, execute `handler` headlessly and return `Some(exit_code)`.
/// Normal GUI launches pay only a quick argv scan and receive `None`.
pub fn serve(handler: impl FnOnce(&str, &Json) -> Result<Json, String>) -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("--agent-rpc") {
        return None;
    }
    let op = args.next().unwrap_or_default();
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    let payload = if raw.trim().is_empty() {
        Json::Obj(Vec::new())
    } else {
        match Json::parse(raw.trim()) {
            Ok(j) => j,
            Err(e) => {
                let _ = writeln!(
                    std::io::stdout(),
                    "{}",
                    Json::obj([("err", format!("invalid RPC input: {e}").into())])
                );
                let _ = std::io::stdout().flush();
                return Some(1);
            }
        }
    };
    let (code, resp) = match handler(&op, &payload) {
        Ok(val) => (0, Json::obj([("ok", val)])),
        Err(msg) => (1, Json::obj([("err", msg.into())])),
    };
    let _ = writeln!(std::io::stdout(), "{resp}");
    let _ = std::io::stdout().flush();
    Some(code)
}
