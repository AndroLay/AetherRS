//! Headless `--agent-rpc` handlers served directly by `aetherphotos.exe`, `aethermedia.exe`,
//! and `aethersnip.exe`.

use std::path::PathBuf;

use aether_shell_core::links::agent_json::Json;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::EnumWindows;

pub type Outcome = Result<Json, String>;

fn text<'a>(q: &'a Json, k: &str) -> Option<&'a str> {
    q.get(k).str().filter(|s| !s.is_empty())
}

fn int(q: &Json, k: &str) -> Option<i64> {
    q.get(k).int()
}

fn existing(p: &str) -> Result<PathBuf, String> {
    let pb = PathBuf::from(p.trim());
    if p.trim().is_empty() || !pb.is_absolute() {
        return Err(format!("'{p}' is not a full path"));
    }
    if !pb.exists() {
        return Err(format!("{} does not exist", pb.display()));
    }
    Ok(pb)
}

fn new_file(p: &str) -> Result<PathBuf, String> {
    let pb = PathBuf::from(p.trim());
    if p.trim().is_empty() || !pb.is_absolute() {
        return Err(format!("'{p}' is not a full path"));
    }
    if pb.exists() {
        return Err(format!("{} already exists", pb.display()));
    }
    if let Some(parent) = pb.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    Ok(pb)
}

fn com() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

fn window_by_id(id: i64) -> Result<HWND, String> {
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        if aether_core::proc::is_task_window(h) {
            // SAFETY: `lp` is the Vec of the caller, alive for the whole enumeration.
            unsafe { (*(lp.0 as *mut Vec<HWND>)).push(h) };
        }
        true.into()
    }
    let mut wins: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut wins as *mut _ as isize)) };
    wins.into_iter()
        .find(|h| h.0 as i64 == id)
        .ok_or_else(|| format!("There is no app window {id}. See windows.list"))
}

fn notify_island(title: &str, body: &str) {
    let act = aether_island_sdk::Activity::new("aether-capture", "AetherRS", title)
        .subtitle(body)
        .category(aether_island_sdk::ActivityCategory::System)
        .priority(aether_island_sdk::ActivityPriority::Normal);
    let _ = aether_island_sdk::send_to_island(&aether_island_sdk::WireMessage::Upsert(act));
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
            let r = aether_shell_core::media::icon_convert::convert_linux_icon_theme(&src_p, &out_p, None, None)?;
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
            if !aether_shell_core::media::media_meta::is_media(&p) {
                return Err(format!("{p} is not a sound or video file"));
            }
            let t = aether_shell_core::media::media_meta::read_tags(&p);
            Ok(Json::obj([
                ("title", t.title.into()),
                ("artist", t.artist.into()),
                ("album", t.album.into()),
                ("length", aether_shell_core::media::media_meta::clock(t.duration).into()),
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
                Some(id) => Some(window_by_id(id)?),
                None => None,
            };
            let to = match text(q, "to") {
                Some(p) => new_file(p)?,
                None => {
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
            notify_island("Screenshot taken", &format!("An AI agent captured {what}"));
            Ok(Json::obj([
                ("path", to.to_string_lossy().into_owned().into()),
                ("width", (w as i64).into()),
                ("height", (h as i64).into()),
            ]))
        }
        "snip.text" => {
            let file = text(q, "path").map(existing).transpose()?;
            let win = match int(q, "id") {
                Some(id) if file.is_none() => Some(window_by_id(id)?),
                _ => None,
            };
            let found = crate::snip::read_text(win, file.as_deref())?;
            if file.is_none() {
                let what = if win.is_some() { "a window" } else { "the screen" };
                notify_island("Text read", &format!("An AI agent read the text in {what}"));
            }
            Ok(Json::obj([("text", found.into())]))
        }
        _ => Err(format!("unknown snip RPC op '{op}'")),
    }
}
