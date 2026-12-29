//! What agents can do. Every action returns JSON or a plain-language error.

use crate::agent::json::Json;
use crate::agent::link;
use crate::agent::rpc;
use crate::wide::{pcw, to_wide_z};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub type Outcome = Result<Json, String>;

/// Absolute form of `p` for this process's current folder. Shell addresses ("shell:Downloads") stay as they are.
pub fn absolute(p: &str) -> Result<PathBuf, String> {
    let t = p.trim().trim_matches('"');
    if t.is_empty() {
        return Err("A path is needed".to_string());
    }
    std::path::absolute(t).map_err(|e| format!("{t}: {e}"))
}

pub(crate) fn existing(p: &str) -> Result<PathBuf, String> {
    let a = absolute(p)?;
    if a.exists() { Ok(a) } else { Err(format!("{} does not exist", a.display())) }
}

fn is_shell_address(p: &str) -> bool {
    p.trim().get(..6).is_some_and(|s| s.eq_ignore_ascii_case("shell:"))
}

/// Folder of the installed programs: next to this one.
fn exe(name: &str) -> Result<PathBuf, String> {
    let p = crate::log::exe_dir().join(name);
    if p.is_file() { Ok(p) } else { Err(format!("{name} is not installed in {}", crate::log::exe_dir().display())) }
}

/// One argument, quoted the way Windows programs read it.
pub fn quoted(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '"']) {
        return a.to_string();
    }
    let mut out = String::from('"');
    let mut back = 0;
    for ch in a.chars() {
        match ch {
            '\\' => back += 1,
            '"' => {
                // backslashes before a quote are doubled, and the quote itself is escaped
                out.extend(std::iter::repeat_n('\\', back + 1));
                back = 0;
            }
            _ => back = 0,
        }
        out.push(ch);
    }
    out.extend(std::iter::repeat_n('\\', back));
    out.push('"');
    out
}

/// Start one of the AetherRS programs on its own. It must not inherit this process's handles: it would keep the
/// agent's output pipe open, and the agent would wait until the user closes the app.
pub(crate) fn launch(program: &str, args: &str) -> Result<(), String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{CreateProcessW, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW};
    use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    let path = exe(program)?;
    let file = to_wide_z(&path.to_string_lossy());
    let mut line = to_wide_z(format!("\"{}\" {args}", path.display()).trim_end());
    let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    // SAFETY: NUL-terminated strings and local structures that live for the call; both handles are closed.
    unsafe {
        CreateProcessW(pcw(&file), Some(PWSTR(line.as_mut_ptr())), None, None, false, PROCESS_CREATION_FLAGS(0), None, None, &si, &mut pi)
            .map_err(|e| format!("{program} did not start: {}", e.message()))?;
        let _ = AllowSetForegroundWindow(pi.dwProcessId);
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
    }
    Ok(())
}

fn start_files(select: bool, path: &str) -> Result<(), String> {
    launch("aetherfiles.exe", &if select { format!("/select,\"{path}\"") } else { format!("\"{path}\"") })
}

/// Where a folder is shown.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Place {
    /// A tab that already shows it, else a new window.
    #[default]
    Auto,
    Window,
    Tab,
}

impl Place {
    pub fn parse(s: &str) -> Result<Place, String> {
        match s {
            "" | "auto" => Ok(Place::Auto),
            "window" => Ok(Place::Window),
            "tab" => Ok(Place::Tab),
            _ => Err(format!("'{s}' is not a place: use auto, window or tab")),
        }
    }

    fn word(self) -> &'static str {
        match self {
            Place::Auto => "auto",
            Place::Window => "window",
            Place::Tab => "tab",
        }
    }
}

fn window_arg(window: Option<i64>) -> Json {
    window.map(Json::from).unwrap_or(Json::Null)
}

/// Show a folder in File Explorer. A file is shown selected in its folder.
pub fn open_folder(path: &str, place: Place, window: Option<i64>) -> Outcome {
    let (path, select) = if is_shell_address(path) {
        (path.trim().to_string(), false)
    } else {
        let p = existing(path)?;
        let file = !p.is_dir();
        (p.to_string_lossy().into_owned(), file)
    };
    let q = Json::obj([
        ("cmd", "open".into()),
        ("path", path.as_str().into()),
        ("select", select.into()),
        ("where", place.word().into()),
        ("window", window_arg(window)),
    ]);
    if let Some(r) = link::ask(&q)? {
        return Ok(r);
    }
    start_files(select, &path)?;
    Ok(Json::obj([("started", true.into()), ("path", path.into())]))
}

/// Show files selected in their folder. All of them must be in the same folder.
pub fn reveal(paths: &[String]) -> Outcome {
    let mut full = Vec::new();
    for p in paths {
        full.push(existing(p)?.to_string_lossy().into_owned());
    }
    let first = full.first().cloned().ok_or("No files were given")?;
    let parent = |p: &str| Path::new(p).parent().map(|d| d.to_string_lossy().to_lowercase());
    if full.iter().any(|p| parent(p) != parent(&first)) {
        return Err("The files are in different folders. Reveal one folder at a time".to_string());
    }
    let q = Json::obj([("cmd", "open".into()), ("path", first.as_str().into()), ("select", true.into()), ("where", "auto".into())]);
    let r = match link::ask(&q)? {
        Some(r) => r,
        None => {
            start_files(true, &first)?;
            Json::obj([("started", true.into()), ("path", first.as_str().into())])
        }
    };
    if full.len() == 1 {
        return Ok(r);
    }
    // The others can be selected once the folder has loaded.
    let q = Json::obj([("cmd", "select".into()), ("window", r.get("window").clone()), ("paths", Json::strings(&full))]);
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        std::thread::sleep(Duration::from_millis(150));
        match link::ask(&q) {
            Ok(Some(r)) if r.get("selection").arr().len() == full.len() => return Ok(r),
            Err(e) if Instant::now() > end => return Err(e),
            _ if Instant::now() > end => return Err("File Explorer did not select every file".to_string()),
            _ => {}
        }
    }
}

/// Open File Explorer windows with their tabs, current folder and selection.
pub fn windows() -> Outcome {
    Ok(link::ask(&Json::obj([("cmd", "windows".into())]))?.unwrap_or(Json::Arr(Vec::new())))
}

/// Folder and selected files of one window, or of the one used last.
pub fn selection(window: Option<i64>) -> Outcome {
    let all = windows()?;
    let w = all
        .arr()
        .iter()
        .find(|w| match window {
            Some(id) => w.get("window").int() == Some(id),
            None => w.get("current").bool() == Some(true),
        })
        .ok_or(if window.is_some() { "There is no such File Explorer window" } else { "No File Explorer window is open" })?;
    Ok(Json::obj([
        ("window", w.get("window").clone()),
        ("path", w.get("path").clone()),
        ("selection", w.get("selection").clone()),
    ]))
}

fn running(q: Json) -> Outcome {
    link::ask(&q)?.ok_or_else(|| "No File Explorer window is open".to_string())
}

pub fn select(paths: &[String], window: Option<i64>) -> Outcome {
    let mut full = Vec::new();
    for p in paths {
        full.push(existing(p)?.to_string_lossy().into_owned());
    }
    running(Json::obj([("cmd", "select".into()), ("window", window_arg(window)), ("paths", Json::strings(&full))]))
}

pub fn activate(window: i64, tab: Option<i64>) -> Outcome {
    running(Json::obj([("cmd", "activate".into()), ("window", window.into()), ("tab", window_arg(tab))]))
}

/// Close one window, or one of its tabs. The window must be named, so an agent never closes the wrong one.
pub fn close(window: i64, tab: Option<i64>) -> Outcome {
    running(Json::obj([("cmd", "close".into()), ("window", window.into()), ("tab", window_arg(tab))]))
}

/// Names for `open_app`: (name, program).
pub const APPS: &[(&str, &str)] = &[
    ("files", "aetherfiles.exe"),
    ("notepad", "aethernotepad.exe"),
    ("photos", "aetherphotos.exe"),
    ("media", "aethermedia.exe"),
    ("calculator", "aethercalc.exe"),
    ("clock", "aetherclock.exe"),
    ("camera", "aethercam.exe"),
    ("snip", "aethersnip.exe"),
    ("taskmanager", "aethertaskmgr.exe"),
    ("volume", "aethervolmixer.exe"),
    ("search", "aethersearch.exe"),
    ("cleanup", "aethercleanup.exe"),
    ("tools", "aethertools.exe"),
    ("tools", "aetheradmin.exe"),
    ("settings", "aethersettings.exe"),
];

/// Start an AetherRS app, with a file for the apps that open files, or a page name for Settings.
pub fn open_app(name: &str, arg: Option<&str>) -> Outcome {
    let key = name.trim().to_lowercase();
    let (key, file) = APPS.iter().find(|(k, _)| *k == key).ok_or_else(|| {
        format!("There is no app '{name}'. Apps: {}", APPS.iter().map(|a| a.0).collect::<Vec<_>>().join(", "))
    })?;
    let args = match (*key, arg.map(str::trim).filter(|a| !a.is_empty())) {
        (_, None) => String::new(),
        ("settings", Some(page)) => {
            let _ = rpc::call("aethersettings.exe", "settings.validate_page", &Json::obj([("page", page.into())]))?;
            format!("--page={page}")
        }
        ("files" | "notepad" | "photos" | "media", Some(p)) => {
            quoted(&existing(p)?.to_string_lossy())
        }
        (_, Some(_)) => return Err(format!("{key} does not open files")),
    };
    launch(file, &args)?;
    Ok(Json::obj([("started", (*key).into())]))
}

/// Move files and folders to the Recycle Bin. Refuses places without one, so nothing is deleted for good.
pub fn recycle(paths: &[String]) -> Outcome {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::*;
    let mut full: Vec<PathBuf> = Vec::new();
    for p in paths {
        let a = existing(p)?;
        if a.parent().is_none() {
            return Err(format!("{} is a whole drive", a.display()));
        }
        let root: PathBuf = a.components().take(2).collect();
        let root = to_wide_z(&root.to_string_lossy());
        // SAFETY: NUL-terminated root such as "C:\". 3 = fixed drive.
        if unsafe { GetDriveTypeW(pcw(&root)) } != 3 {
            return Err(format!("{} is not on a local drive, so there is no Recycle Bin for it", a.display()));
        }
        full.push(a);
    }
    if full.is_empty() {
        return Err("No files were given".to_string());
    }
    // SAFETY: COM on this thread; CoUninitialize runs only when CoInitializeEx succeeded, after COM objects drop.
    let r = unsafe {
        let com_own = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let res = (|| -> windows::core::Result<bool> {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            op.SetOperationFlags(FILEOPERATION_FLAGS(
                FOF_ALLOWUNDO.0 | FOFX_RECYCLEONDELETE.0 | FOF_WANTNUKEWARNING.0 | FOF_NOCONFIRMATION.0 | FOF_SILENT.0 | FOF_NOERRORUI.0,
            ))?;
            for p in &full {
                let it: IShellItem = SHCreateItemFromParsingName(&windows::core::HSTRING::from(p.as_os_str()), None)?;
                op.DeleteItem(&it, None)?;
            }
            op.PerformOperations()?;
            Ok(op.GetAnyOperationsAborted()?.as_bool())
        })();
        if com_own {
            windows::Win32::System::Com::CoUninitialize();
        }
        res
    };
    let left: Vec<String> = full.iter().filter(|p| p.exists()).map(|p| p.to_string_lossy().into_owned()).collect();
    match r {
        Err(e) => Err(format!("Could not move to the Recycle Bin: {}", e.message())),
        Ok(aborted) if aborted || !left.is_empty() => Err(format!("Not moved to the Recycle Bin: {}", left.join(", "))),
        Ok(_) => Ok(Json::obj([("recycled", (full.len() as i64).into())])),
    }
}

/// Show a message in the notch. The same `id` updates the earlier message; `progress` is 0 to 100.
pub fn notify(title: &str, text: &str, id: Option<&str>, progress: Option<i64>, app: &str) -> Outcome {
    use aether_island_sdk::{send_to_island, Activity, ActivityCategory, WireMessage};
    if title.trim().is_empty() {
        return Err("A title is needed".to_string());
    }
    let mut a = Activity::new(id.unwrap_or("aether-agent"), app, title).category(ActivityCategory::AiAgent).subtitle(text);
    a = match progress {
        Some(p) => a.progress(p.clamp(0, 100) as f32 / 100.0),
        None => a,
    };
    // finished or plain messages leave by themselves
    if progress.is_none_or(|p| p >= 100) {
        a = a.transient_ms(8000);
    }
    send_to_island(&WireMessage::Upsert(a)).map_err(|e| format!("The notch is not available: {e}"))?;
    Ok(Json::obj([("shown", true.into())]))
}

// ---------------------------------------------------------------- settings

/// Settings an agent may read and change: plain switches, choices and sliders stored in settings.ini.
fn editable(it: &crate::aether_settings::model::Item) -> bool {
    use crate::aether_settings::model::Kind;
    !it.key.is_empty() && matches!(it.kind, Kind::Toggle { .. } | Kind::Choice { .. } | Kind::Slider { .. } | Kind::Place { .. })
}

fn allowed(it: &crate::aether_settings::model::Item) -> String {
    use crate::aether_settings::model::Kind;
    match &it.kind {
        Kind::Toggle { .. } => "on, off".to_string(),
        Kind::Choice { opts, .. } => opts.iter().map(|o| o.0).collect::<Vec<_>>().join(", "),
        Kind::Slider { min, max, .. } => format!("{min} to {max}"),
        Kind::Place { off, .. } => format!("the name of a city (with its region when needed), auto{}", if *off { ", off" } else { "" }),
        _ => String::new(),
    }
}

fn current(st: &crate::aether_settings::model::Store, it: &crate::aether_settings::model::Item) -> Json {
    use crate::aether_settings::model::Kind;
    match &it.kind {
        Kind::Toggle { .. } => st.toggle(it).into(),
        Kind::Choice { def, .. } => st.get(it.sec, it.key).unwrap_or_else(|| def.to_string()).into(),
        Kind::Place { def, .. } => {
            let v = st.get(it.sec, it.key).unwrap_or_else(|| def.to_string());
            crate::places::Place::from_setting(&v).map_or(v, |p| p.name).into()
        }
        Kind::Slider { def, .. } => {
            (st.get(it.sec, it.key).and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(*def as i64)).into()
        }
        _ => Json::Null,
    }
}

/// Check `value` for `it` and turn it into the stored text.
pub fn stored_value(it: &crate::aether_settings::model::Item, value: &str) -> Result<String, String> {
    use crate::aether_settings::model::Kind;
    let v = value.trim();
    let bad = || format!("'{value}' is not allowed for {}.{}. Allowed: {}", it.sec, it.key, allowed(it));
    match &it.kind {
        Kind::Toggle { .. } => match v.to_lowercase().as_str() {
            "on" | "1" | "true" | "yes" => Ok("1".to_string()),
            "off" | "0" | "false" | "no" => Ok("0".to_string()),
            _ => Err(bad()),
        },
        Kind::Choice { opts, .. } => opts
            .iter()
            .find(|o| o.0.eq_ignore_ascii_case(v) || o.1.eq_ignore_ascii_case(v))
            .map(|o| o.0.to_string())
            .ok_or_else(bad),
        Kind::Place { off, .. } => match v.to_lowercase().as_str() {
            "auto" | "automatic" => Ok(crate::places::AUTO.to_string()),
            "" | "off" | "none" if *off => Ok(String::new()),
            _ => {
                let all = crate::places::Places::load().ok_or("The list of places is missing. Install AetherRS again")?;
                all.search(v, &crate::places::country(), 1).first().map(|p| p.to_setting()).ok_or_else(|| format!("No place called '{value}' was found"))
            }
        },
        Kind::Slider { min, max, .. } => {
            v.parse::<i32>().ok().filter(|n| (*min..=*max).contains(n)).map(|n| n.to_string()).ok_or_else(bad)
        }
        _ => Err(bad()),
    }
}

/// Settings whose name, title or description contains `find`; all when empty.
/// Delegated to `aethersettings.exe --agent-rpc` so `aether.exe` does not link Settings schema.
pub fn settings(find: &str) -> Outcome {
    rpc::call("aethersettings.exe", "settings.find", &Json::obj([("find", find.into())]))
}

/// Change one setting; the running shell applies it at once.
/// Delegated to `aethersettings.exe --agent-rpc`.
pub fn change_setting(name: &str, value: &str) -> Outcome {
    rpc::call(
        "aethersettings.exe",
        "settings.change",
        &Json::obj([("name", name.into()), ("value", value.into())]),
    )
}

/// In-process settings search (invoked by `aethersettings.exe --agent-rpc`).
pub(crate) fn settings_local(find: &str) -> Outcome {
    use crate::aether_settings::model;
    let st = model::Store::new();
    let f = find.trim().to_lowercase();
    let mut out = Vec::new();
    for page in model::pages() {
        for it in page.items.iter().filter(|i| editable(i)) {
            let name = format!("{}.{}", it.sec, it.key);
            let text = format!("{name} {} {} {}", page.title, it.title, it.desc).to_lowercase();
            if !f.split_whitespace().all(|w| text.contains(w)) {
                continue;
            }
            out.push(Json::obj([
                ("name", name.into()),
                ("title", format!("{} > {}", page.title, it.title).into()),
                ("about", it.desc.into()),
                ("value", current(&st, it)),
                ("allowed", allowed(it).into()),
            ]));
        }
    }
    Ok(Json::Arr(out))
}

/// In-process setting change (invoked by `aethersettings.exe --agent-rpc`).
pub(crate) fn change_setting_local(name: &str, value: &str) -> Outcome {
    use crate::aether_settings::model;
    let st = model::Store::new();
    let pages = model::pages();
    let it = pages
        .iter()
        .flat_map(|p| p.items.iter())
        .find(|i| editable(i) && format!("{}.{}", i.sec, i.key).eq_ignore_ascii_case(name.trim()))
        .ok_or_else(|| format!("There is no setting '{name}'. List them first"))?;
    let v = stored_value(it, value)?;
    let before = current(&st, it);
    if !st.set(it.sec, it.key, Some(&v)) {
        return Err("The settings file could not be written".to_string());
    }
    st.clear_cache();
    let live = model::notify_shell();
    Ok(Json::obj([("name", name.trim().into()), ("before", before), ("now", current(&st, it)), ("applied", live.into())]))
}

// ---------------------------------------------------------------- check

/// What works on this PC, for `aether doctor`: (what, fine, detail).
pub fn doctor() -> Vec<(&'static str, bool, String)> {
    let dir = crate::log::exe_dir();
    let shell = crate::shell_ipc::shell_msg_window().is_some();
    let explorer = aether_core::proc::process_running("explorer.exe");
    let replace = crate::apps::files_replace_mode();
    let catch = replace && aether_core::ini::IniStore::new().get("files", "catch").is_none_or(|v| v.trim() != "0");
    let on_path = std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.to_string_lossy().trim_end_matches('\\').eq_ignore_ascii_case(&dir.to_string_lossy())));
    let link = match link::ask(&Json::obj([("cmd", "windows".into())])) {
        Ok(Some(w)) => (true, format!("{} window(s) open", w.arr().len())),
        Ok(None) => (true, "not open; starts when needed".to_string()),
        Err(e) => (false, e),
    };
    vec![
        ("AetherRS shell", shell, if shell { "running" } else { "not running: the notch and folder catching are off" }.to_string()),
        ("File Explorer", link.0, link.1),
        (
            "Folders opened by other programs",
            catch && shell,
            if !replace {
                "open in Windows File Explorer, because AetherRS File Explorer is off or side by side".to_string()
            } else if !catch {
                "open in Windows File Explorer (Settings > File Explorer > Open folders from other apps)".to_string()
            } else {
                "open in AetherRS File Explorer".to_string()
            },
        ),
        ("Windows Explorer", true, if explorer { "a process is running" } else { "not running" }.to_string()),
        ("'aether' in every terminal", on_path, if on_path { "yes".to_string() } else { format!("no: use the full path, {}", dir.join("aether.exe").display()) }),
    ]
}
