//! Lightweight headless JSON RPC bridge between `aether.exe` (CLI/MCP) and owning app binaries.
//!
//! Instead of linking 50k+ LOC of Settings, Task Manager, Admin Tools, Cleanup, Photos, Media,
//! Snip, and Search directly into `aether.exe`, the CLI delegates domain-specific operations via
//! `<exe> --agent-rpc <op>` over piped stdin/stdout (1-line JSON envelope).
//!
//! Each app binary calls `serve(handle_<domain>)` at the top of `main()`, before initializing
//! any Win32 window, Direct2D device, or localization tables — zero overhead in normal launch
//! (~100 ns arg scan) and zero bloat in any binary because each `handle_*` only touches the
//! module that binary already links.

use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::agent::actions::{absolute, existing, notify, Outcome};
use crate::agent::json::Json;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Call `<exe_name> --agent-rpc <op>` next to the running binary with `payload` on stdin.
pub fn call(exe_name: &str, op: &str, payload: &Json) -> Outcome {
    let path = crate::log::exe_dir().join(exe_name);
    if !path.is_file() {
        return Err(format!(
            "{exe_name} is not installed in {}",
            crate::log::exe_dir().display()
        ));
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
    if !env.get("ok").is_null() || matches!(env, Json::Obj(ref o) if o.iter().any(|(k, _)| k == "ok")) {
        return Ok(env.get("ok").clone());
    }
    Err(format!("{exe_name} returned an unexpected envelope for '{op}'"))
}

/// If launched with `--agent-rpc <op>`, execute `handler` headlessly and return `Some(exit_code)`.
/// Normal GUI launches pay only a quick argv scan and receive `None`.
pub fn serve(handler: impl FnOnce(&str, &Json) -> Outcome) -> Option<i32> {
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

// ---------------------------------------------------------------- shared small helpers

fn text<'a>(q: &'a Json, k: &str) -> Option<&'a str> {
    q.get(k).str()
}
fn int(q: &Json, k: &str) -> Option<i64> {
    q.get(k).int()
}
fn limit(q: &Json, default: usize) -> usize {
    int(q, "limit").map(|n| n.clamp(1, 500) as usize).unwrap_or(default)
}
fn size(n: u64) -> Json {
    aether_core::fmt::fmt_bytes(n).into()
}
fn com() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    // SAFETY: short-lived headless RPC process; process exit cleans up the apartment.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}
fn new_file(p: &str) -> Result<PathBuf, String> {
    let to = absolute(p)?;
    if to.exists() {
        return Err(format!("{} exists already. Choose another name", to.display()));
    }
    if !to.parent().is_some_and(Path::is_dir) {
        return Err(format!("The folder of {} does not exist", to.display()));
    }
    Ok(to)
}
fn matches_filter(find: &str, texts: &[&str]) -> bool {
    let f = find.trim().to_lowercase();
    f.is_empty() || texts.iter().any(|t| t.to_lowercase().contains(&f))
}

// ---------------------------------------------------------------- per-app RPC handlers
// Each function below is ONLY called by its own app binary's `main.rs`, so LTO strips
// all other domains out of every binary (0 KB cross-app coupling).

/// Served by `aethersettings.exe`.
pub fn handle_settings(op: &str, q: &Json) -> Outcome {
    match op {
        "settings.find" => crate::agent::actions::settings_local(text(q, "find").unwrap_or("")),
        "settings.change" => crate::agent::actions::change_setting_local(
            text(q, "name").unwrap_or(""),
            text(q, "value").unwrap_or(""),
        ),
        "settings.validate_page" => {
            let page = text(q, "page").unwrap_or("");
            let pages = crate::aether_settings::model::pages();
            if pages.iter().any(|p| p.id == page) {
                Ok(Json::Bool(true))
            } else {
                Err(format!(
                    "Settings has no page '{page}'. Pages: {}",
                    pages.iter().map(|p| p.id).collect::<Vec<_>>().join(", ")
                ))
            }
        }
        "privacy.query" => {
            let act = crate::aether_settings::model::privacy_activity::query_active_media();
            let summary = crate::aether_settings::model::privacy_activity::format_activity_summary(&act);
            Ok(Json::obj([
                ("camera", Json::strings(&act.camera_apps)),
                ("microphone", Json::strings(&act.mic_apps)),
                ("summary", summary.into()),
            ]))
        }
        "guide.markdown" => Ok(crate::guide::markdown().into()),
        _ => Err(format!("unknown settings RPC op '{op}'")),
    }
}

/// Served by `aetheradmin.exe`.
pub fn handle_admin(op: &str, q: &Json) -> Outcome {
    match op {
        "tools.drives" => {
            let rows = crate::admin::data::list_volumes()
                .into_iter()
                .map(|v| {
                    Json::obj([
                        ("drive", v.root.into()),
                        ("label", v.label.into()),
                        ("kind", v.kind.into()),
                        ("free", size(v.free)),
                        ("total", size(v.total)),
                    ])
                })
                .collect();
            Ok(Json::Arr(rows))
        }
        "tools.services" => {
            let f = text(q, "find").unwrap_or("");
            let rows = crate::admin::data::list_services()
                .into_iter()
                .filter(|s| matches_filter(f, &[&s.name, &s.display]))
                .map(|s| {
                    Json::obj([
                        ("name", s.name.into()),
                        ("title", s.display.into()),
                        ("state", s.state.into()),
                    ])
                })
                .collect();
            Ok(Json::Arr(rows))
        }
        "tools.events" => {
            let log = text(q, "log").unwrap_or("System");
            if !["System", "Application"].iter().any(|l| l.eq_ignore_ascii_case(log)) {
                return Err("The log is System or Application".to_string());
            }
            let rows = crate::admin::data::list_events(log, 400)
                .into_iter()
                .filter(|e| !e.level.eq_ignore_ascii_case("information") && !e.level.eq_ignore_ascii_case("info"))
                .take(limit(q, 15))
                .map(|e| {
                    let s: String = e.summary.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
                    Json::obj([
                        ("time", e.time_str.into()),
                        ("level", e.level.into()),
                        ("source", e.source.into()),
                        ("id", (e.event_id as i64).into()),
                        ("text", s.into()),
                    ])
                })
                .collect();
            Ok(Json::Arr(rows))
        }
        "tools.devices" => {
            let f = text(q, "find").unwrap_or("");
            let rows = crate::admin::data::list_devices()
                .into_iter()
                .filter(|d| matches_filter(f, &[&d.name, &d.class, &d.mfg]))
                .map(|d| {
                    Json::obj([
                        ("class", d.class.into()),
                        ("name", d.name.into()),
                        ("maker", d.mfg.into()),
                    ])
                })
                .collect();
            Ok(Json::Arr(rows))
        }
        _ => Err(format!("unknown admin RPC op '{op}'")),
    }
}

/// Served by `aetherphotos.exe`.
pub fn handle_photos(op: &str, q: &Json) -> Outcome {
    com();
    match op {
        "photos.info" => {
            let p = existing(text(q, "path").unwrap_or(""))?;
            let (w, h) = crate::photos::save::picture_size(&p)
                .ok_or_else(|| format!("{} is not a picture Windows can read", p.display()))?;
            let rows = crate::photos::actions::file_info(&p.to_string_lossy(), Some((w, h)));
            Ok(Json::Obj(
                rows.into_iter()
                    .map(|(k, v)| (k.to_lowercase().replace(' ', "_"), v.replace(['\u{200E}', '\u{200F}'], "").into()))
                    .collect(),
            ))
        }
        "photos.export" => {
            let from = existing(text(q, "path").unwrap_or(""))?;
            let to = new_file(text(q, "to").unwrap_or(""))?;
            let ext = to.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp") {
                return Err("The new file must end in .png, .jpg or .bmp".to_string());
            }
            let n = |k: &str| int(q, k).map(|v| v.clamp(-1, 100_000) as i32);
            let (w, h) = crate::photos::save::export(&from, &to, n("width"), n("height"), n("turns").unwrap_or(0))?;
            Ok(Json::obj([
                ("path", to.to_string_lossy().into_owned().into()),
                ("width", (w as i64).into()),
                ("height", (h as i64).into()),
            ]))
        }
        "icons.convert" => {
            let src = text(q, "src").unwrap_or("");
            let src_p = PathBuf::from(src);
            let out_s = text(q, "out").unwrap_or("");
            let out_p = if out_s.is_empty() {
                src_p.with_extension("aetherpack")
            } else {
                PathBuf::from(out_s)
            };
            let r = crate::icon_convert::convert_linux_icon_theme(&src_p, &out_p, None, None)?;
            let summary = format!(
                "converted={} svg={} png={} name={} creator={} license={} out={}",
                r.icons_converted,
                r.svg_rendered,
                r.png_copied,
                r.name,
                r.creator,
                r.license,
                r.pack_path.display()
            );
            Ok(Json::obj([("summary", summary.into())]))
        }
        _ => Err(format!("unknown photos RPC op '{op}'")),
    }
}

/// Served by `aethermedia.exe`.
pub fn handle_media(op: &str, q: &Json) -> Outcome {
    com();
    match op {
        "media.info" => {
            let p = existing(text(q, "path").unwrap_or(""))?;
            let p = p.to_string_lossy();
            if !crate::media::meta::is_media(&p) {
                return Err(format!("{p} is not a sound or video file"));
            }
            let t = crate::media::meta::read_tags(&p);
            Ok(Json::obj([
                ("title", t.title.into()),
                ("artist", t.artist.into()),
                ("album", t.album.into()),
                ("length", crate::media::meta::clock(t.duration).into()),
            ]))
        }
        _ => Err(format!("unknown media RPC op '{op}'")),
    }
}

/// Served by `aethersnip.exe`.
pub fn handle_snip(op: &str, q: &Json) -> Outcome {
    com();
    match op {
        "snip.capture" => {
            let win = match int(q, "id") {
                Some(id) => Some(crate::agent::apps::window_by_id(id)?),
                None => None,
            };
            let to = match text(q, "to") {
                Some(p) => new_file(p)?,
                None => {
                    // SAFETY: no parameters.
                    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
                    let name = format!(
                        "Agent {:04}-{:02}-{:02} {:02}{:02}{:02}.png",
                        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
                    );
                    let dir = PathBuf::from(crate::snip::capture_dir());
                    new_file(&dir.join(name).to_string_lossy())?
                }
            };
            if to.extension().is_none_or(|e| !e.eq_ignore_ascii_case("png")) {
                return Err("The new file must end in .png".to_string());
            }
            let (w, h) = crate::snip::capture_to(win, &to)?;
            let what = if win.is_some() { "a window" } else { "the screen" };
            let _ = notify(
                "Screenshot taken",
                &format!("An AI agent captured {what}"),
                Some("aether-capture"),
                None,
                "AetherRS",
            );
            Ok(Json::obj([
                ("path", to.to_string_lossy().into_owned().into()),
                ("width", (w as i64).into()),
                ("height", (h as i64).into()),
            ]))
        }
        "snip.text" => {
            let file = text(q, "path").map(existing).transpose()?;
            let win = match int(q, "id") {
                Some(id) if file.is_none() => Some(crate::agent::apps::window_by_id(id)?),
                _ => None,
            };
            let found = crate::snip::read_text(win, file.as_deref())?;
            if file.is_none() {
                let what = if win.is_some() { "a window" } else { "the screen" };
                let _ = notify(
                    "Text read",
                    &format!("An AI agent read the text in {what}"),
                    Some("aether-capture"),
                    None,
                    "AetherRS",
                );
            }
            Ok(Json::obj([("text", found.into())]))
        }
        _ => Err(format!("unknown snip RPC op '{op}'")),
    }
}
