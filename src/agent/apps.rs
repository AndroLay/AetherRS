//! One table with everything agents can do in every app. The `aether` command, its help, the input checks and the
//! MCP tools are all made from it. Most actions work without opening a window.

use crate::agent::actions::{self, absolute, existing, notify, Outcome};
use crate::agent::json::Json;
use crate::agent::link;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Foundation::{HWND, RECT};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Risk {
    /// Only looks.
    Read,
    /// Changes something that can be changed back.
    Change,
    /// Ends or removes something.
    Remove,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ty {
    Text,
    Int,
    Bool,
    List,
}

pub struct Arg {
    pub name: &'static str,
    pub ty: Ty,
    pub need: bool,
}

pub struct Action {
    /// "app.verb"
    pub name: &'static str,
    /// Extra words for the list; empty when the name says it all.
    pub about: &'static str,
    pub args: &'static [Arg],
    pub risk: Risk,
    pub run: fn(&Json) -> Outcome,
}

const fn t(name: &'static str) -> Arg {
    Arg { name, ty: Ty::Text, need: true }
}
const fn i(name: &'static str) -> Arg {
    Arg { name, ty: Ty::Int, need: true }
}
const fn b(name: &'static str) -> Arg {
    Arg { name, ty: Ty::Bool, need: true }
}
const fn l(name: &'static str) -> Arg {
    Arg { name, ty: Ty::List, need: true }
}
/// Optional argument.
const fn o(a: Arg) -> Arg {
    Arg { need: false, ..a }
}

const fn act(name: &'static str, about: &'static str, args: &'static [Arg], risk: Risk, run: fn(&Json) -> Outcome) -> Action {
    Action { name, about, args, risk, run }
}

use Risk::{Change, Read, Remove};

pub const ACTIONS: &[Action] = &[
    act("files.select", "in the folder a window shows", &[l("paths"), o(i("window"))], Change, |q| actions::select(&list(q, "paths"), int(q, "window"))),
    act("files.focus", "", &[i("window"), o(i("tab"))], Change, |q| actions::activate(int(q, "window").unwrap_or(0), int(q, "tab"))),
    act("files.close", "a window or tab you opened", &[i("window"), o(i("tab"))], Change, |q| actions::close(int(q, "window").unwrap_or(0), int(q, "tab"))),
    act("files.recycle", "to the Recycle Bin; use instead of deleting", &[l("paths")], Remove, |q| actions::recycle(&list(q, "paths"))),
    act("copy.start", "with a progress window; asks the user about name clashes", &[l("paths"), t("to"), o(b("move"))], Change, copy_start),
    act("search.find", "file names, on the PC or in a folder; also ext:rs, type:folder, size:>10mb, modified:today, -word", &[t("query"), o(t("folder")), o(i("limit"))], Read, search_find),
    act("notepad.read", "open text, also unsaved, and the selection", &[o(i("tab")), o(i("start")), o(i("max"))], Read, |q| notepad("read", q, false)),
    act("notepad.open", "", &[t("path"), o(i("line"))], Change, notepad_open),
    act("notepad.insert", "at the cursor, replacing the selection; not saved", &[t("text")], Change, |q| notepad("insert", q, true)),
    act("calculator.eval", "+ - * / ^ sqrt sin ln log pi", &[t("expr")], Read, calc_eval),
    act("calculator.convert", "units such as km, mi, kg, C, F, GB; not live currency", &[t("value"), t("from"), t("to")], Read, calc_convert),
    act("clock.list", "timers and alarms", &[], Read, clock_list),
    act("clock.timer", "starts at once", &[i("minutes"), o(t("name"))], Change, |q| clock("timer", q)),
    act("clock.alarm", "time as 07:30", &[t("time"), o(t("name"))], Change, |q| clock("alarm", q)),
    act("media.status", "what plays, in any player", &[], Read, |_| media("status", None)),
    act("media.play", "resume, or open a file", &[o(t("path"))], Change, media_play),
    act("media.pause", "", &[], Change, |_| media("pause", None)),
    act("media.next", "", &[], Change, |_| media("next", None)),
    act("media.previous", "", &[], Change, |_| media("previous", None)),
    act("media.seek", "", &[i("seconds")], Change, |q| media("seek", int(q, "seconds"))),
    act("media.info", "title, artist, length of a file", &[t("path")], Read, media_info),
    act("volume.list", "", &[], Read, |_| volume(None, None, None)),
    act("volume.set", "of the PC, or of one app", &[i("percent"), o(t("app"))], Change, |q| volume(text(q, "app"), int(q, "percent"), None)),
    act("volume.mute", "", &[b("on"), o(t("app"))], Change, |q| volume(text(q, "app"), None, q.get("on").bool())),
    act("photos.info", "", &[t("path")], Read, photos_info),
    act("photos.export", "convert, resize or turn a picture into a new file (png, jpg, bmp)", &[t("path"), t("to"), o(i("width")), o(i("height")), o(i("turns"))], Change, photos_export),
    act("snip.capture", "the screen, or a window by id from windows.list, to a PNG; the user is told", &[o(i("id")), o(t("to"))], Change, snip_capture),
    act("snip.text", "the text in a picture file, in a window by id from windows.list, or on the screen; the user is told", &[o(t("path")), o(i("id"))], Change, snip_text),
    act("camera.open", "the user takes the picture", &[], Change, |_| actions::open_app("camera", None)),
    act("windows.list", "all app windows", &[], Read, |_| windows_list()),
    act("windows.arrange", "how: focus, left, right, maximize, minimize, restore, close", &[i("id"), t("how")], Change, windows_arrange),
    act("taskmanager.top", "by: cpu, memory", &[o(t("by")), o(i("limit"))], Read, tasks_top),
    act("taskmanager.find", "", &[t("name")], Read, tasks_find),
    act("taskmanager.end", "unsaved work in it is lost; not for Windows programs", &[i("pid")], Remove, tasks_end),
    act("cleanup.scan", "what could be freed; the user cleans", &[o(t("drive"))], Read, cleanup_scan),
    act("tools.drives", "", &[], Read, |_| tools_drives()),
    act("tools.services", "", &[o(t("find"))], Read, tools_services),
    act("tools.events", "log: System, Application", &[o(t("log")), o(i("limit"))], Read, tools_events),
    act("tools.devices", "", &[o(t("find"))], Read, tools_devices),
    act("calendar.upcoming", "", &[o(i("limit"))], Read, calendar_upcoming),
    act("notes.list", "quick notes, newest first", &[o(i("limit"))], Read, notes_list),
    act("notes.add", "", &[t("text")], Change, notes_add),
    act("notch.status", "progress 0-100 stays until 100; same id updates it", &[t("title"), o(t("text")), o(i("progress")), o(t("id"))], Change, |q| {
        notify(text(q, "title").unwrap_or(""), text(q, "text").unwrap_or(""), text(q, "id"), int(q, "progress"), "AI agent")
    }),
    act("settings.find", "", &[o(t("find"))], Read, |q| actions::settings(text(q, "find").unwrap_or(""))),
    act("settings.change", "only when the user asks", &[t("name"), t("value")], Change, |q| actions::change_setting(text(q, "name").unwrap_or(""), text(q, "value").unwrap_or(""))),
    act("app.open", "files, notepad, photos, media, calculator, clock, camera, snip, taskmanager, volume, search, cleanup, tools, settings", &[t("name"), o(t("file"))], Change, |q| {
        actions::open_app(text(q, "name").unwrap_or(""), text(q, "file"))
    }),
];

pub fn find(name: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.name == name)
}

/// "volume.set(percent, app?)"
pub fn signature(a: &Action) -> String {
    let args: Vec<String> = a.args.iter().map(|x| format!("{}{}{}", x.name, if x.ty == Ty::List { "[]" } else { "" }, if x.need { "" } else { "?" })).collect();
    format!("{}({})", a.name, args.join(", "))
}

/// Check the input against the table, then run.
pub fn perform(name: &str, q: &Json) -> Outcome {
    let a = find(name).ok_or_else(|| {
        let app = name.split('.').next().unwrap_or("");
        let near: Vec<String> = ACTIONS.iter().filter(|a| a.name.split('.').next() == Some(app)).map(signature).collect();
        format!("There is no action '{name}'. {}", if near.is_empty() { "See the list of actions".to_string() } else { format!("{app} has: {}", near.join(", ")) })
    })?;
    if let Json::Obj(given) = q {
        if let Some((k, _)) = given.iter().find(|(k, _)| !a.args.iter().any(|x| x.name == k)) {
            return Err(format!("'{k}' is not used here: {}", signature(a)));
        }
    }
    for x in a.args {
        let v = q.get(x.name);
        let ok = match x.ty {
            _ if v.is_null() => !x.need,
            Ty::Text => v.str().is_some(),
            Ty::Int => v.int().is_some(),
            Ty::Bool => v.bool().is_some(),
            Ty::List => !v.arr().is_empty() && v.arr().iter().all(|s| s.str().is_some()),
        };
        if !ok {
            let want = match x.ty {
                Ty::Text => "a text",
                Ty::Int => "a whole number",
                Ty::Bool => "true or false",
                Ty::List => "a list of texts",
            };
            return Err(format!("'{}' must be {want}: {}", x.name, signature(a)));
        }
    }
    (a.run)(q)
}

/// Turn command line words into the input of `a`: values in the order of the table, or name=value.
pub fn from_words(a: &Action, words: &[String]) -> Result<Json, String> {
    let mut out: Vec<(String, Json)> = Vec::new();
    let put = |x: &Arg, w: &str, out: &mut Vec<(String, Json)>| -> Result<(), String> {
        let bad = || format!("'{w}' does not fit {}: {}", x.name, signature(a));
        let v = match x.ty {
            Ty::Text => w.into(),
            Ty::Int => w.parse::<i64>().map_err(|_| bad())?.into(),
            Ty::Bool => match w.to_lowercase().as_str() {
                "on" | "true" | "yes" | "1" => true.into(),
                "off" | "false" | "no" | "0" => false.into(),
                _ => return Err(bad()),
            },
            Ty::List => {
                if let Some((_, Json::Arr(v))) = out.iter_mut().find(|(k, _)| k == x.name) {
                    v.push(w.into());
                    return Ok(());
                }
                Json::Arr(vec![w.into()])
            }
        };
        out.push((x.name.to_string(), v));
        Ok(())
    };
    let mut at = 0;
    for w in words {
        if let Some((x, v)) = w.split_once('=').and_then(|(k, v)| a.args.iter().find(|x| x.name == k).map(|x| (x, v))) {
            put(x, v, &mut out)?;
            continue;
        }
        // skip the ones given by name; a list keeps taking words
        while at < a.args.len() && a.args[at].ty != Ty::List && out.iter().any(|(k, _)| k == a.args[at].name) {
            at += 1;
        }
        let x = a.args.get(at).ok_or_else(|| format!("Too many words: {}", signature(a)))?;
        put(x, w, &mut out)?;
        if x.ty != Ty::List {
            at += 1;
        }
    }
    Ok(Json::Obj(out))
}

// ---------------------------------------------------------------- helpers

fn text<'a>(q: &'a Json, k: &str) -> Option<&'a str> {
    q.get(k).str()
}
fn int(q: &Json, k: &str) -> Option<i64> {
    q.get(k).int()
}
fn list(q: &Json, k: &str) -> Vec<String> {
    q.get(k).arr().iter().filter_map(|s| s.str().map(str::to_string)).collect()
}
fn limit(q: &Json, default: usize) -> usize {
    int(q, "limit").map(|n| n.clamp(1, 500) as usize).unwrap_or(default)
}
fn done(what: &str) -> Outcome {
    Ok(Json::obj([("done", what.into())]))
}
fn size(n: u64) -> Json {
    aether_core::fmt::fmt_bytes(n).into()
}
fn com() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    // SAFETY: may repeat on this thread; the process ends with it.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

/// Ask an app's window, starting the app first when `start` is set.
fn ask_app(class: &str, name: &str, program: &str, q: &Json, start: bool) -> Outcome {
    let end = Instant::now() + Duration::from_secs(8);
    let mut started = false;
    loop {
        match link::app_window(class) {
            Some(h) => match link::ask_window(h, name, q) {
                // still starting: its window exists before it can answer
                Err(e) if started && Instant::now() < end && (e.contains("did not take") || e.contains("starting")) => {}
                r => return r,
            },
            None if !start => return Err(format!("{name} is not open")),
            None if !started => {
                actions::open_app(program, None)?;
                started = true;
            }
            None if Instant::now() > end => return Err(format!("{name} did not open")),
            None => {}
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn with_cmd(cmd: &str, q: &Json) -> Json {
    let mut v = vec![("cmd".to_string(), Json::from(cmd))];
    if let Json::Obj(o) = q {
        v.extend(o.iter().cloned());
    }
    Json::Obj(v)
}

// ---------------------------------------------------------------- files

fn copy_start(q: &Json) -> Outcome {
    let to = existing(text(q, "to").unwrap_or(""))?;
    if !to.is_dir() {
        return Err(format!("{} is not a folder", to.display()));
    }
    let mut args = String::new();
    if q.get("move").bool() == Some(true) {
        args += "--move ";
    }
    args += &actions::quoted(&format!("--to={}", to.display()));
    for p in list(q, "paths") {
        args += " ";
        args += &actions::quoted(&existing(&p)?.to_string_lossy());
    }
    actions::launch("aethercopy.exe", &args)?;
    done("started; the user sees the progress")
}

/// The answer from the index. None: there is none yet, or it has nothing from that folder.
fn search_index(query: &str, folder: Option<&Path>, n: usize) -> Option<Json> {
    use crate::pcindex::{self, Sort};
    let Some(index) = pcindex::current(false, false) else {
        pcindex::build_aside();
        return None;
    };
    let under = match folder {
        Some(f) => vec![index.dir_of(f).filter(|&d| !index.is_closed(d))?],
        None => Vec::new(),
    };
    let found = index.find(query, &|_, _| true, &under, Sort::Best, n, Instant::now() + Duration::from_secs(5));
    if found.total == 0 && folder.is_some() {
        return None; // the folder may hold caches the index leaves out
    }
    let rows = found
        .items
        .iter()
        .map(|&it| {
            let p = index.path(it);
            // The file itself knows its size best.
            let now = std::fs::symlink_metadata(&p).map_or(index.size(it), |m| m.len());
            let is_dir = it.file == pcindex::NONE;
            Json::obj([("path", p.to_string_lossy().into_owned().into()), ("size", if is_dir { "folder".into() } else { size(now) })])
        })
        .collect();
    let mut out = vec![("matches".to_string(), Json::from(found.total as i64)), ("files".to_string(), Json::Arr(rows))];
    if !found.complete {
        out.insert(1, ("note".into(), "Time ran out; name a folder to search all of it".into()));
    } else if found.total == 0 {
        out.insert(1, ("note".into(), "Caches, package stores and the Windows folder are left out; name a folder to search them".into()));
    }
    Some(Json::Obj(out))
}

fn search_find(q: &Json) -> Outcome {
    use crate::fastsearch;
    let query = text(q, "query").unwrap_or("").trim();
    if query.is_empty() {
        return Err("Words to look for are needed".to_string());
    }
    let n = limit(q, 25);
    let folder = text(q, "folder").map(existing).transpose()?;
    if let Some(out) = search_index(query, folder.as_deref(), n) {
        return Ok(out);
    }
    let whole = folder.is_none();
    let roots = folder.map_or_else(fastsearch::pc_roots, |f| vec![f]);
    let r = fastsearch::find_live(roots, query, n, Duration::from_secs(6), whole);
    let rows = r
        .hits
        .into_iter()
        .map(|(p, dir, s)| Json::obj([("path", p.into()), ("size", if dir { "folder".into() } else { size(s) })]))
        .collect();
    let mut out = vec![("matches".to_string(), Json::from(r.total as i64)), ("files".to_string(), Json::Arr(rows))];
    if !r.complete {
        out.insert(1, ("note".into(), "Time ran out; name a folder to search all of it".into()));
    } else if r.skipped {
        out.insert(1, ("note".into(), "Caches and build folders were left out; name a folder to include them".into()));
    }
    Ok(Json::Obj(out))
}

// ---------------------------------------------------------------- notepad

fn notepad(cmd: &str, q: &Json, start: bool) -> Outcome {
    ask_app("AetherRSNotepad", "Notepad", "notepad", &with_cmd(cmd, q), start)
}

fn notepad_open(q: &Json) -> Outcome {
    let p = existing(text(q, "path").unwrap_or(""))?;
    actions::open_app("notepad", Some(&p.to_string_lossy()))?;
    let Some(line) = int(q, "line") else { return done("opened") };
    // the file is there once Notepad lists it as the active tab
    let want = p.to_string_lossy().to_lowercase();
    let end = Instant::now() + Duration::from_secs(6);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(120));
        let Ok(r) = notepad("read", &Json::obj([("max", 1.into())]), false) else { continue };
        if r.get("tabs").arr().iter().any(|t| t.get("active").bool() == Some(true) && t.get("file").str().is_some_and(|f| f.to_lowercase() == want)) {
            return notepad("goto", &Json::obj([("line", line.into())]), false);
        }
    }
    Err("Notepad did not open the file in time".to_string())
}

// ---------------------------------------------------------------- calculator and clock

fn calc_eval(q: &Json) -> Outcome {
    let e = text(q, "expr").unwrap_or("");
    let clean = e.replace(['×', '·'], "*").replace('÷', "/").replace('−', "-").replace("**", "^").replace(',', "");
    let v = crate::calc::engine::eval_graph_expr(&clean, 0.0).filter(|_| !uses_x(&clean)).ok_or_else(|| format!("'{e}' cannot be calculated"))?;
    Ok(Json::obj([("result", crate::calc::engine::fmt_num(v).into())]))
}

/// A lone "x" is the graph variable, which has no value here.
fn uses_x(e: &str) -> bool {
    let b = e.as_bytes();
    let letter = |i: Option<usize>| i.and_then(|i| b.get(i)).is_some_and(|c| c.is_ascii_alphabetic());
    b.iter().enumerate().any(|(i, c)| c.eq_ignore_ascii_case(&b'x') && !letter(i.checked_sub(1)) && !letter(Some(i + 1)))
}

fn calc_convert(q: &Json) -> Outcome {
    let v = text(q, "value").unwrap_or("").trim().replace(',', "").parse::<f64>().map_err(|_| "The value is not a number")?;
    let (from, to) = (text(q, "from").unwrap_or(""), text(q, "to").unwrap_or(""));
    let (r, unit) = crate::calc::engine::convert_units(v, from, to)?;
    let mut out = vec![("result".to_string(), Json::from(crate::calc::engine::fmt_num(r))), ("unit".to_string(), unit.into())];
    if crate::calc::engine::ConvKind::Currency.units().iter().any(|u| Some(u.0) == out[1].1.str()) {
        out.push(("note".into(), "Fixed built-in rate, not today's".into()));
    }
    Ok(Json::Obj(out))
}

const CLOCK: &str = "AetherRSClock";

fn clock(cmd: &str, q: &Json) -> Outcome {
    if cmd == "timer" && !(1..=1440).contains(&int(q, "minutes").unwrap_or(0)) {
        return Err("A timer takes 1 to 1440 minutes".to_string());
    }
    if cmd == "alarm" && text(q, "time").and_then(crate::clock::parse_time).is_none() {
        return Err("Give the time as 07:30 or 19:05".to_string());
    }
    ask_app(CLOCK, "Clock", "clock", &with_cmd(cmd, q), true)
}

fn clock_list(q: &Json) -> Outcome {
    if link::app_window(CLOCK).is_some() {
        return ask_app(CLOCK, "Clock", "clock", &with_cmd("list", q), false);
    }
    let (timers, alarms) = crate::clock::saved();
    Ok(Json::obj([
        ("clock_open", false.into()),
        ("timers", Json::Arr(timers.into_iter().map(|(n, s)| Json::obj([("name", n.into()), ("seconds", (s as i64).into())])).collect())),
        (
            "alarms",
            Json::Arr(alarms.into_iter().map(|(at, n, on)| Json::obj([("time", at.into()), ("name", n.into()), ("on", on.into())])).collect()),
        ),
    ]))
}

// ---------------------------------------------------------------- media and sound

fn media_play(q: &Json) -> Outcome {
    match text(q, "path") {
        Some(p) => actions::open_app("media", Some(p)),
        None => media("play", None),
    }
}

/// The player Windows shows in its media controls: Media Player, Spotify, a browser.
fn media(cmd: &str, seconds: Option<i64>) -> Outcome {
    use windows::Media::Control::{GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as St};
    // on a thread of its own: these calls must not wait on this thread's apartment
    std::thread::scope(|s| {
        let work = s.spawn(|| -> windows::core::Result<Json> {
            // SAFETY: this thread's own apartment, for the life of the thread.
            let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
            let ses = Manager::RequestAsync()?.get()?.GetCurrentSession()?;
            let ok = match cmd {
                "play" => ses.TryPlayAsync()?.get()?,
                "pause" => ses.TryPauseAsync()?.get()?,
                "next" => ses.TrySkipNextAsync()?.get()?,
                "previous" => ses.TrySkipPreviousAsync()?.get()?,
                "seek" => ses.TryChangePlaybackPositionAsync(seconds.unwrap_or(0).max(0) * 10_000_000)?.get()?,
                _ => true,
            };
            if cmd != "status" {
                return Ok(Json::obj([("accepted", ok.into())]));
            }
            let p = ses.TryGetMediaPropertiesAsync()?.get()?;
            let t = ses.GetTimelineProperties()?;
            let state = match ses.GetPlaybackInfo()?.PlaybackStatus()? {
                St::Playing => "playing",
                St::Paused => "paused",
                _ => "stopped",
            };
            Ok(Json::obj([
                ("state", state.into()),
                ("title", p.Title()?.to_string().into()),
                ("artist", p.Artist()?.to_string().into()),
                ("position", (t.Position()?.Duration / 10_000_000).into()),
                ("length", (t.EndTime()?.Duration / 10_000_000).into()),
                ("player", ses.SourceAppUserModelId()?.to_string().into()),
            ]))
        });
        match work.join() {
            Ok(Ok(v)) => Ok(v),
            _ if cmd == "status" => Ok(Json::obj([("state", "nothing plays".into())])),
            _ => Err("No player is open".to_string()),
        }
    })
}

fn media_info(q: &Json) -> Outcome {
    com();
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

/// List, set or mute. `app` = part of an app's name; without it the whole PC.
fn volume(app: Option<&str>, percent: Option<i64>, mute: Option<bool>) -> Outcome {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    if percent.is_some_and(|p| !(0..=100).contains(&p)) {
        return Err("The volume is 0 to 100".to_string());
    }
    com();
    let app = app.map(|a| a.trim().to_lowercase()).filter(|a| !a.is_empty());
    let mut rows = Vec::new();
    let mut hits = 0;
    // SAFETY: plain COM calls on this thread; null event contexts are allowed.
    unsafe {
        let dev = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .and_then(|e| e.GetDefaultAudioEndpoint(eRender, eConsole))
            .map_err(|_| "This PC has no speaker")?;
        let master: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).map_err(|e| e.message())?;
        if app.is_none() {
            if let Some(p) = percent {
                master.SetMasterVolumeLevelScalar(p as f32 / 100.0, std::ptr::null()).map_err(|e| e.message())?;
            }
            if let Some(m) = mute {
                master.SetMute(m, std::ptr::null()).map_err(|e| e.message())?;
            }
        }
        let row = |name: &str, v: f32, m: bool| Json::obj([("app", name.into()), ("percent", ((v * 100.0).round() as i64).into()), ("muted", m.into())]);
        rows.push(row("whole PC", master.GetMasterVolumeLevelScalar().unwrap_or(0.0), master.GetMute().is_ok_and(|b| b.as_bool())));
        if app.is_none() && (percent.is_some() || mute.is_some()) {
            return Ok(rows.remove(0));
        }
        let all = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).and_then(|m| m.GetSessionEnumerator()).map_err(|e| e.message())?;
        for i in 0..all.GetCount().unwrap_or(0) {
            let Ok(s) = all.GetSession(i).and_then(|c| c.cast::<IAudioSessionControl2>()) else { continue };
            let Ok(v) = s.cast::<ISimpleAudioVolume>() else { continue };
            let name = if s.IsSystemSoundsSession() == windows::Win32::Foundation::S_OK {
                "System Sounds".to_string()
            } else {
                crate::volmixer::program_name(s.GetProcessId().unwrap_or(0))
            };
            if let Some(a) = &app {
                if !name.to_lowercase().contains(a) {
                    continue;
                }
                hits += 1;
                if let Some(p) = percent {
                    v.SetMasterVolume(p as f32 / 100.0, std::ptr::null()).map_err(|e| e.message())?;
                }
                if let Some(m) = mute {
                    v.SetMute(m, std::ptr::null()).map_err(|e| e.message())?;
                }
            }
            let r = row(&name, v.GetMasterVolume().unwrap_or(0.0), v.GetMute().is_ok_and(|b| b.as_bool()));
            if !rows.contains(&r) {
                rows.push(r);
            }
        }
    }
    if let Some(a) = app {
        if hits == 0 {
            return Err(format!("No app named '{a}' plays sound now"));
        }
        rows.remove(0);
    }
    Ok(Json::Arr(rows))
}

// ---------------------------------------------------------------- pictures

fn photos_info(q: &Json) -> Outcome {
    com();
    let p = existing(text(q, "path").unwrap_or(""))?;
    let (w, h) = crate::photos::save::picture_size(&p).ok_or_else(|| format!("{} is not a picture Windows can read", p.display()))?;
    let rows = crate::photos::actions::file_info(&p.to_string_lossy(), Some((w, h)));
    Ok(Json::Obj(rows.into_iter().map(|(k, v)| (k.to_lowercase().replace(' ', "_"), v.replace(['\u{200E}', '\u{200F}'], "").into())).collect()))
}

/// A new file; never replaces one that exists.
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

fn photos_export(q: &Json) -> Outcome {
    com();
    let from = existing(text(q, "path").unwrap_or(""))?;
    let to = new_file(text(q, "to").unwrap_or(""))?;
    let ext = to.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp") {
        return Err("The new file must end in .png, .jpg or .bmp".to_string());
    }
    let n = |k: &str| int(q, k).map(|v| v.clamp(-1, 100_000) as i32);
    let (w, h) = crate::photos::save::export(&from, &to, n("width"), n("height"), n("turns").unwrap_or(0))?;
    Ok(Json::obj([("path", to.to_string_lossy().into_owned().into()), ("width", (w as i64).into()), ("height", (h as i64).into())]))
}

fn snip_capture(q: &Json) -> Outcome {
    com();
    let win = match int(q, "id") {
        Some(id) => Some(window_by_id(id)?),
        None => None,
    };
    let to = match text(q, "to") {
        Some(p) => new_file(p)?,
        None => {
            // SAFETY: no parameters.
            let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            let name = format!("Agent {:04}-{:02}-{:02} {:02}{:02}{:02}.png", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
            let dir = PathBuf::from(crate::snip::capture_dir());
            new_file(&dir.join(name).to_string_lossy())?
        }
    };
    if to.extension().is_none_or(|e| !e.eq_ignore_ascii_case("png")) {
        return Err("The new file must end in .png".to_string());
    }
    let (w, h) = crate::snip::capture_to(win, &to)?;
    // always visible to the user
    let what = if win.is_some() { "a window" } else { "the screen" };
    let _ = notify("Screenshot taken", &format!("An AI agent captured {what}"), Some("aether-capture"), None, "AetherRS");
    Ok(Json::obj([("path", to.to_string_lossy().into_owned().into()), ("width", (w as i64).into()), ("height", (h as i64).into())]))
}

fn snip_text(q: &Json) -> Outcome {
    com();
    let file = text(q, "path").map(existing).transpose()?;
    let win = match int(q, "id") {
        Some(id) if file.is_none() => Some(window_by_id(id)?),
        _ => None,
    };
    let found = crate::snip::read_text(win, file.as_deref())?;
    if file.is_none() {
        // always visible to the user
        let what = if win.is_some() { "a window" } else { "the screen" };
        let _ = notify("Text read", &format!("An AI agent read the text in {what}"), Some("aether-capture"), None, "AetherRS");
    }
    Ok(Json::obj([("text", found.into())]))
}

// ---------------------------------------------------------------- windows

fn app_windows() -> Vec<HWND> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::LPARAM;
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: lp points to the vector below for the whole enumeration.
        unsafe { (*(lp.0 as *mut Vec<HWND>)).push(h) };
        true.into()
    }
    let mut v: Vec<HWND> = Vec::new();
    // SAFETY: v outlives the synchronous enumeration.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize)) };
    v.retain(|&h| crate::shell::core_c1::is_task_window(h));
    v
}

fn window_by_id(id: i64) -> Result<HWND, String> {
    app_windows().into_iter().find(|h| h.0 as i64 == id).ok_or_else(|| format!("There is no app window {id}. See windows.list"))
}

fn windows_list() -> Outcome {
    use windows::Win32::UI::WindowsAndMessaging::*;
    // SAFETY: plain window queries.
    unsafe {
        let front = GetForegroundWindow();
        let rows = app_windows()
            .into_iter()
            .map(|h| {
                let mut buf = [0u16; 200];
                let n = GetWindowTextW(h, &mut buf).max(0) as usize;
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let state = if h == front {
                    "front"
                } else if IsIconic(h).as_bool() {
                    "minimized"
                } else if IsZoomed(h).as_bool() {
                    "maximized"
                } else {
                    "open"
                };
                Json::obj([
                    ("id", (h.0 as i64).into()),
                    ("app", crate::volmixer::program_name(pid).into()),
                    ("title", String::from_utf16_lossy(&buf[..n]).into()),
                    ("state", state.into()),
                ])
            })
            .collect();
        Ok(Json::Arr(rows))
    }
}

fn windows_arrange(q: &Json) -> Outcome {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let h = window_by_id(int(q, "id").unwrap_or(0))?;
    let how = text(q, "how").unwrap_or("");
    // SAFETY: requests to another program's window; none of them waits for it.
    unsafe {
        match how {
            "minimize" => _ = ShowWindowAsync(h, SW_SHOWMINNOACTIVE),
            "maximize" => _ = ShowWindowAsync(h, SW_MAXIMIZE),
            "restore" => _ = ShowWindowAsync(h, SW_RESTORE),
            "focus" => {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindowAsync(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
            }
            "close" => PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)).map_err(|e| e.message())?,
            "left" | "right" => {
                if IsIconic(h).as_bool() || IsZoomed(h).as_bool() {
                    let _ = ShowWindowAsync(h, SW_SHOWNOACTIVATE);
                    let end = Instant::now() + Duration::from_millis(800);
                    while (IsIconic(h).as_bool() || IsZoomed(h).as_bool()) && Instant::now() < end {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }
                let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                if !GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
                    return Err("The screen of this window was not found".to_string());
                }
                let w = mi.rcWork;
                let half = (w.right - w.left) / 2;
                let x = if how == "left" { w.left } else { w.left + half };
                // windows have an invisible border outside the frame the user sees
                let (mut full, mut seen) = (RECT::default(), RECT::default());
                let _ = GetWindowRect(h, &mut full);
                let ok = DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut seen as *mut _ as *mut _, std::mem::size_of::<RECT>() as u32).is_ok();
                let e = if ok { [seen.left - full.left, seen.top - full.top, full.right - seen.right, full.bottom - seen.bottom] } else { [0; 4] };
                SetWindowPos(h, None, x - e[0], w.top - e[1], half + e[0] + e[2], w.bottom - w.top + e[1] + e[3], SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS)
                    .map_err(|e| e.message())?;
            }
            _ => return Err(format!("'{how}' is not one of focus, left, right, maximize, minimize, restore, close")),
        }
    }
    done(how)
}

// ---------------------------------------------------------------- task manager, cleanup, tools

fn processes() -> crate::taskmgr::model::Model {
    let mut m = crate::taskmgr::model::Model::new();
    m.sample_for(false);
    // processor use is the difference between two moments
    std::thread::sleep(Duration::from_millis(400));
    m.sample_for(false);
    m
}

fn process_row(p: &crate::taskmgr::model::Proc) -> Json {
    Json::obj([
        ("pid", (p.pid as i64).into()),
        ("name", p.name.as_str().into()),
        ("cpu", Json::Num((p.cpu * 10.0).round() / 10.0)),
        ("memory", size(p.mem)),
        ("window", p.title.as_deref().unwrap_or("").into()),
    ])
}

fn tasks_top(q: &Json) -> Outcome {
    let m = processes();
    let mut v: Vec<_> = m.procs.iter().filter(|p| p.pid > 4).collect();
    match text(q, "by").unwrap_or("cpu") {
        "cpu" => v.sort_by(|a, b| b.cpu.total_cmp(&a.cpu)),
        "memory" => v.sort_by_key(|p| std::cmp::Reverse(p.mem)),
        x => return Err(format!("'{x}' is not cpu or memory")),
    }
    Ok(Json::obj([
        ("cpu", format!("{:.0}%", m.cpu).into()),
        ("processes", Json::Arr(v.into_iter().take(limit(q, 10)).map(process_row).collect())),
    ]))
}

fn tasks_find(q: &Json) -> Outcome {
    let f = text(q, "name").unwrap_or("").to_lowercase();
    let m = processes();
    Ok(Json::Arr(m.procs.iter().filter(|p| p.name.to_lowercase().contains(&f)).take(50).map(process_row).collect()))
}

fn tasks_end(q: &Json) -> Outcome {
    let pid = int(q, "pid").and_then(|p| u32::try_from(p).ok()).filter(|p| *p > 4).ok_or("That is not a program")?;
    let path = crate::volmixer::program_path(pid).ok_or_else(|| format!("There is no program {pid} that can be ended"))?;
    let low = path.to_lowercase();
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase();
    if low.starts_with(&windir) {
        return Err(format!("{path} belongs to Windows"));
    }
    if ["aethershell.exe", "aetherboot.exe", "aetherguard.exe"].iter().any(|n| low.ends_with(n)) {
        return Err(format!("{path} is the desktop itself"));
    }
    crate::taskmgr::actions::terminate(pid)?;
    Ok(Json::obj([("ended", path.into())]))
}

fn cleanup_scan(q: &Json) -> Outcome {
    let root = match text(q, "drive") {
        Some(d) => format!("{}:\\", d.trim().chars().next().filter(char::is_ascii_alphabetic).ok_or("Give a drive such as C")?.to_ascii_uppercase()),
        None => std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\",
    };
    let cats = crate::cleanup::scan::scan_categories(&root, None);
    let total: u64 = cats.iter().map(|c| c.bytes).sum();
    let rows = cats.iter().filter(|c| c.bytes > 0).map(|c| Json::obj([("what", c.name.into()), ("size", size(c.bytes)), ("files", (c.files as i64).into())])).collect();
    Ok(Json::obj([("could_be_freed", size(total)), ("parts", Json::Arr(rows))]))
}

fn tools_drives() -> Outcome {
    let rows = crate::admin::data::list_volumes()
        .into_iter()
        .map(|v| Json::obj([("drive", v.root.into()), ("label", v.label.into()), ("kind", v.kind.into()), ("free", size(v.free)), ("total", size(v.total))]))
        .collect();
    Ok(Json::Arr(rows))
}

fn matches(find: &str, texts: &[&str]) -> bool {
    let f = find.trim().to_lowercase();
    f.is_empty() || texts.iter().any(|t| t.to_lowercase().contains(&f))
}

fn tools_services(q: &Json) -> Outcome {
    let f = text(q, "find").unwrap_or("");
    let rows = crate::admin::data::list_services()
        .into_iter()
        .filter(|s| matches(f, &[&s.name, &s.display]))
        .map(|s| Json::obj([("name", s.name.into()), ("title", s.display.into()), ("state", s.state.into())]))
        .collect();
    Ok(Json::Arr(rows))
}

fn tools_events(q: &Json) -> Outcome {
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
            Json::obj([("time", e.time_str.into()), ("level", e.level.into()), ("source", e.source.into()), ("id", (e.event_id as i64).into()), ("text", s.into())])
        })
        .collect();
    Ok(Json::Arr(rows))
}

fn tools_devices(q: &Json) -> Outcome {
    let f = text(q, "find").unwrap_or("");
    let rows = crate::admin::data::list_devices()
        .into_iter()
        .filter(|d| matches(f, &[&d.name, &d.class, &d.mfg]))
        .map(|d| Json::obj([("class", d.class.into()), ("name", d.name.into()), ("maker", d.mfg.into())]))
        .collect();
    Ok(Json::Arr(rows))
}

// ---------------------------------------------------------------- calendar and notes

fn calendar_upcoming(q: &Json) -> Outcome {
    use crate::shell::cal_sync;
    *crate::shell::state::DIR.borrow_mut() = crate::ini::install_dir().to_string_lossy().into_owned();
    cal_sync::load_cached();
    let rows = cal_sync::upcoming_list(limit(q, 10))
        .into_iter()
        .map(|(e, _)| {
            let time = if e.all_day { "all day".to_string() } else { format!("{:02}:{:02}-{:02}:{:02}", e.start_min / 60, e.start_min % 60, e.end_min / 60, e.end_min % 60) };
            Json::obj([
                ("date", format!("{:04}-{:02}-{:02}", e.date.year, e.date.month, e.date.day).into()),
                ("time", time.into()),
                ("title", e.title.into()),
                ("place", e.location.into()),
                ("link", e.meeting_url.unwrap_or_default().into()),
            ])
        })
        .collect();
    Ok(Json::Arr(rows))
}

fn notes_file() -> PathBuf {
    crate::ini::install_dir().join("notes.txt")
}

fn notes_list(q: &Json) -> Outcome {
    let raw = std::fs::read(notes_file()).unwrap_or_default();
    let all = String::from_utf8_lossy(&raw);
    let v: Vec<&str> = all.trim_start_matches('\u{FEFF}').lines().map(str::trim).filter(|l| !l.is_empty()).rev().take(limit(q, 20)).collect();
    Ok(Json::strings(&v))
}

fn notes_add(q: &Json) -> Outcome {
    let n: String = text(q, "text").unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    if n.is_empty() || n.chars().count() > 300 {
        return Err("A note has 1 to 300 characters".to_string());
    }
    crate::shell::notch::note_append(&notes_file(), &n)?;
    done("saved to the quick notes")
}

// ---------------------------------------------------------------- short output

/// The shortest clear form for an agent: a list of flat rows becomes a table with one header line, so the names
/// are not repeated for every row. Everything else stays JSON.
pub fn compact(v: &Json) -> String {
    match v {
        Json::Str(s) => s.clone(),
        Json::Arr(a) if a.is_empty() => "none".to_string(),
        Json::Arr(_) => table(v).unwrap_or_else(|| v.to_string()),
        Json::Obj(o) => {
            // the plain values first, then each table under its name
            let mut out = String::new();
            let (big, small): (Vec<_>, Vec<_>) = o.iter().filter(|(_, x)| !x.is_null()).partition(|(_, x)| table(x).is_some());
            if big.is_empty() {
                return v.to_string();
            }
            for (k, x) in small {
                out += &format!("{k}: {}\n", if let Json::Str(s) = x { s.clone() } else { x.to_string() });
            }
            for (k, x) in big {
                out += &format!("{k}:\n{}\n", table(x).unwrap_or_default());
            }
            out.trim_end().to_string()
        }
        _ => v.to_string(),
    }
}

fn table(v: &Json) -> Option<String> {
    let rows = v.arr();
    let Some(Json::Obj(first)) = rows.first() else { return None };
    if rows.len() < 2 {
        return None;
    }
    let names: Vec<&str> = first.iter().map(|(k, _)| k.as_str()).collect();
    let mut out = names.join("\t");
    for r in rows {
        let Json::Obj(o) = r else { return None };
        if o.len() != names.len() || o.iter().zip(&names).any(|((k, x), n)| k != n || matches!(x, Json::Arr(_) | Json::Obj(_))) {
            return None;
        }
        let cells: Vec<String> = o.iter().map(|(_, x)| if let Json::Str(s) = x { s.replace(['\t', '\n', '\r'], " ") } else { x.to_string() }).collect();
        out.push('\n');
        out += &cells.join("\t");
    }
    Some(out)
}
