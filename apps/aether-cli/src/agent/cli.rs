//! The `aether` command.

use crate::agent::actions::{self, Outcome, Place};
use crate::agent::apps;
use crate::agent::json::Json;

const HELP: &str = "\
aether: control AetherRS from a terminal, a script or an AI agent

FOLDERS AND FILES
  aether open <folder|file> [--tab|--window]   show it in File Explorer (a file is shown selected)
  aether reveal <file>...                      open the folder with these files selected
  aether windows                               list File Explorer windows, tabs and selections
  aether selection [--window N]                folder and selected files of the window used last
  aether select <file>... [--window N]         select files in the folder a window shows
  aether focus <window> [--tab N]              bring a window (and tab) to the front
  aether close <window> [--tab N]              close a window or one tab
  aether recycle <file>...                     move to the Recycle Bin (never deletes for good)
  aether locks <path>                          inspect processes currently locking a file or folder
  aether hash <file> [--alg sha256|sha1|md5|all] [--expect <hex>]
                                               streaming Windows CNG checksum & verification
  aether wake                                  inspect what is keeping this PC awake (powercfg)
  aether pack <init|check|export> <path>       create, validate, or export declarative .aetherpack bundles
  aether watch [window|setting|media|battery]  one line for everything that happens, until Ctrl+C
  aether cost [seconds]                        processor time and memory of every program and part
  aether diag                                  print a privacy-redacted diagnostic report for bug reports

EVERY APP
  aether do                                    list what every app can do
  aether do <action> [values]                  for example: aether do calculator.eval 12*3
                                               aether do volume.set 40 app=spotify

SHORTCUTS
  aether app <name> [file]                     notepad, photos, media, calculator, clock, camera,
                                               snip, taskmanager, volume, search, cleanup, tools, settings
  aether notify <title> [text] [--progress 0-100] [--id name]
                                               show status in the notch
  aether settings [words]                      list settings with their values
  aether history settings                      which settings changed, when, and by which program
  aether set <name> <value>                    change one, for example: aether set shell.notchhold 1000

AI AGENTS
  aether connect                               show how to connect Claude Code, Codex and Antigravity
  aether connect claude|codex|agy              connect one of them
  aether mcp                                   MCP tool server (started by the agent, not by you)
  aether doctor [--repair|--bundle [out.zip]]  check, repair, or export a privacy-safe diagnostic .zip bundle
  aether profile <export|import> [file]        back up or restore AetherRS settings/widgets (zero secrets)

Add --json for machine-readable output. Exit code 0 = done, 1 = failed, 2 = wrong use.
";

/// Command line split into plain words and `--name value` options.
#[derive(Default, Debug, PartialEq)]
pub struct Args {
    pub words: Vec<String>,
    pub json: bool,
    pub place: Option<Place>,
    pub window: Option<i64>,
    pub tab: Option<i64>,
    pub progress: Option<i64>,
    pub id: Option<String>,
}

pub fn parse_args(cmd: &str, args: &[String]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut i = 0;
    let mut plain = false;
    while i < args.len() {
        let a = args[i].as_str();
        i += 1;
        if plain || !a.starts_with("--") {
            out.words.push(a.to_string());
            continue;
        }
        // "--window 5" names a window; for `open` a bare "--window" means a new one, and "--tab" a new tab
        let next = args.get(i).and_then(|v| v.parse::<i64>().ok());
        let mut number = |name: &str| {
            i += 1;
            next.ok_or_else(|| format!("{name} needs a number"))
        };
        match a {
            "--" => plain = true,
            "--json" => out.json = true,
            "--tab" if cmd == "open" => out.place = Some(Place::Tab),
            "--window" if cmd == "open" && next.is_none() => out.place = Some(Place::Window),
            "--window" => out.window = Some(number(a)?),
            "--tab" => out.tab = Some(number(a)?),
            "--progress" => out.progress = Some(number(a)?),
            "--id" => {
                out.id = Some(args.get(i).cloned().ok_or("--id needs a name")?);
                i += 1;
            }
            _ => return Err(format!("Unknown option {a}")),
        }
    }
    Ok(out)
}

struct Agent {
    key: &'static str,
    name: &'static str,
    /// Its own command for adding a tool server; the program path and "mcp" follow.
    add: &'static [&'static str],
}

const AGENTS: [Agent; 3] = [
    Agent { key: "claude", name: "Claude Code", add: &["claude", "mcp", "add", "--scope", "user", "aether", "--"] },
    Agent { key: "codex", name: "Codex", add: &["codex", "mcp", "add", "aether", "--"] },
    Agent { key: "agy", name: "Antigravity", add: &["agy", "mcp", "add", "aether"] },
];

fn own_path() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "aether.exe".to_string())
}

fn connect(which: Option<&str>) -> Outcome {
    let me = own_path();
    let Some(key) = which else {
        let mut t = String::from("Run one of these, then restart the agent:\n");
        for a in &AGENTS {
            t += &format!("\n  {}\n    aether connect {}\n    same as: {} \"{me}\" mcp\n", a.name, a.key, a.add.join(" "));
        }
        t += "\nOther agents: add a local (stdio) MCP server with that program and the argument \"mcp\".";
        return Ok(t.into());
    };
    let a = AGENTS.iter().find(|a| a.key == key).ok_or("Choose claude, codex or agy")?;
    // through cmd, because these are .cmd launchers
    let agy = std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join(r"agy\bin\agy.exe")).filter(|p| p.is_file());
    let mut add: Vec<std::ffi::OsString> = a.add.iter().map(Into::into).collect();
    if let (Some(p), "agy") = (agy, a.key) {
        add[0] = p.into();
    }
    let ok = aether_core::start::Command::new("cmd")
        .arg("/D")
        .arg("/C")
        .args(add)
        .args([me.as_str(), "mcp"])
        .stdin(aether_core::start::Stdio::null())
        .status()
        .map_err(|e| e.to_string())?
        .success();
    if ok {
        Ok(format!("{} is connected. Restart it to load the tools.", a.name).into())
    } else {
        Err(format!("{} did not accept it. See the message above", a.name))
    }
}

fn doctor(json: bool) -> i32 {
    let rows = actions::doctor();
    if json {
        let v = rows.iter().map(|r| Json::obj([("check", r.0.into()), ("ok", r.1.into()), ("detail", r.2.as_str().into())])).collect();
        say(&Json::Arr(v).to_string());
    } else {
        for (what, ok, detail) in &rows {
            say(&format!("{}  {what}: {detail}", if *ok { "OK " } else { "-- " }));
        }
    }
    i32::from(rows.iter().take(3).any(|r| !r.1))
}

/// Print a line; a closed pipe (such as `| head`) is not an error.
fn say(s: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "{s}");
}

/// Readable form of a result.
pub fn show(v: &Json) -> String {
    fn item(v: &Json, pad: &str, out: &mut String) {
        match v {
            Json::Arr(a) if a.is_empty() => out.push_str("(none)\n"),
            Json::Arr(a) => {
                out.push('\n');
                for x in a {
                    out.push_str(pad);
                    out.push_str("- ");
                    let mut s = String::new();
                    item(x, &format!("{pad}  "), &mut s);
                    out.push_str(s.trim_start());
                }
            }
            Json::Obj(o) => {
                out.push('\n');
                for (k, x) in o.iter().filter(|(_, x)| !x.is_null()) {
                    out.push_str(&format!("{pad}{k}: "));
                    item(x, &format!("{pad}  "), out);
                }
            }
            Json::Bool(b) => out.push_str(if *b { "yes\n" } else { "no\n" }),
            Json::Str(s) => {
                out.push_str(s);
                out.push('\n');
            }
            other => out.push_str(&format!("{other}\n")),
        }
    }
    let mut out = String::new();
    item(v, "", &mut out);
    out.trim().to_string()
}

pub fn main() -> i32 {
    let all: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let cmd = all.first().map(String::as_str).unwrap_or("help").to_string();
    if matches!(cmd.as_str(), "help" | "-h" | "--help" | "/?") || all[1..].iter().any(|a| a == "--help" || a == "-h") {
        say(HELP.trim_end());
        return 0;
    }
    if matches!(cmd.as_str(), "--version" | "version") {
        say(concat!("aether ", env!("CARGO_PKG_VERSION")));
        return 0;
    }
    if cmd == "mcp" {
        return crate::agent::mcp::serve();
    }
    // For docs/GUIDE.md.
    if cmd == "guide" {
        return match crate::agent::rpc::call("aethersettings.exe", "guide.markdown", &Json::Null) {
            Ok(v) => {
                say(v.str().unwrap_or("").trim_end());
                0
            }
            Err(e) => {
                eprintln!("aether guide: {e}");
                1
            }
        };
    }
    if cmd == "index" {
        let exe = crate::log::exe_dir().join("aethersearch.exe");
        return match aether_core::start::Command::new(exe).arg("--run-index").status() {
            Ok(st) => st.code().unwrap_or(0),
            Err(e) => {
                eprintln!("aether index: failed to start aethersearch.exe: {e}");
                1
            }
        };
    }
    if cmd == "triggers" {
        let exe = crate::log::exe_dir().join("aetherguard.exe");
        return match aether_core::start::Command::new(exe).arg("triggers").status() {
            Ok(st) => st.code().unwrap_or(0),
            Err(e) => {
                eprintln!("aether triggers: failed to start aetherguard.exe: {e}");
                1
            }
        };
    }
    if cmd == "taskmgr-ifeo" {
        return aether_shell_core::takeover::apps_triggers::run_taskmgr_ifeo_admin(&all[1..]);
    }
    if cmd == "addon" {
        return run_addon_cli(&all[1..]);
    }
    if cmd == "pack" {
        return run_pack_cli(&all[1..]);
    }
    if cmd == "diag" {
        return run_diag_cli(&all[1..]);
    }
    if cmd == "watch" {
        return crate::agent::watch::run(&all[1..]);
    }
    if cmd == "cost" {
        return run_cost_cli(&all[1..]);
    }
    if cmd == "locks" {
        return run_locks_cli(&all[1..]);
    }
    if cmd == "hash" {
        return run_hash_cli(&all[1..]);
    }
    if cmd == "wake" {
        return run_wake_cli(&all[1..]);
    }
    if cmd == "privacy" {
        return run_privacy_cli(&all[1..]);
    }
    if cmd == "history" {
        return run_history_cli(&all[1..]);
    }
    if cmd == "doctor" && all[1..].iter().any(|x| x == "--bundle") {
        aether_shell_core::takeover::diag_bundle::set_doctor_hook(crate::agent::actions::doctor);
        let json = all[1..].iter().any(|x| x == "--json");
        let out_arg = all[1..]
            .iter()
            .find(|x| !x.starts_with("--"))
            .map(std::path::PathBuf::from);
        return match aether_shell_core::takeover::diag_bundle::export_diagnostic_bundle(out_arg.as_deref()) {
            Ok(p) => {
                if json {
                    say(&Json::obj([
                        ("ok", Json::Bool(true)),
                        ("bundle", Json::Str(p.to_string_lossy().into_owned())),
                    ])
                    .to_string());
                } else {
                    say(&format!("Saved privacy-safe diagnostic bundle: {}", p.display()));
                }
                0
            }
            Err(e) => {
                if json {
                    say(&Json::obj([("ok", Json::Bool(false)), ("error", Json::Str(e.clone()))]).to_string());
                }
                eprintln!("aether doctor --bundle: {e}");
                1
            }
        };
    }
    if cmd == "keygen" {
        return match aether_core::crypto::generate_p256_keypair() {
            Ok(kp) => {
                say("# Windows CNG ECDSA P-256 keypair (zero OpenSSL)");
                say(&format!("PUBKEY_XY_HEX={}", kp.pub_xy_hex));
                say(&format!("PRIVKEY_BLOB_B64={}", kp.priv_blob_b64));
                0
            }
            Err(e) => {
                eprintln!("aether keygen: {e}");
                1
            }
        };
    }
    if cmd == "sign" {
        let (Some(file_p), Some(key_p)) = (all.get(1), all.get(2)) else {
            eprintln!("usage: aether sign <file> <privkey_b64_file> [key_id]");
            return 2;
        };
        let key_id = all.get(3).map(String::as_str).unwrap_or("k1");
        let payload = match std::fs::read(file_p) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("aether sign: failed to read {file_p}: {e}");
                return 1;
            }
        };
        let priv_b64 = match std::fs::read_to_string(key_p) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("aether sign: failed to read {key_p}: {e}");
                return 1;
            }
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        return match aether_core::crypto::sign_envelope(key_id, now, priv_b64.trim(), &payload) {
            Ok(env) => {
                let sig_path = format!("{file_p}.sig");
                if let Err(e) = std::fs::write(&sig_path, env.format()) {
                    eprintln!("aether sign: failed to write {sig_path}: {e}");
                    return 1;
                }
                say(&format!("Signed {file_p} -> {sig_path} (key_id={key_id}, published_at={now})"));
                0
            }
            Err(e) => {
                eprintln!("aether sign: {e}");
                1
            }
        };
    }
    if cmd == "verify" {
        let (Some(file_p), Some(sig_p)) = (all.get(1), all.get(2)) else {
            eprintln!("usage: aether verify <file> <sig_file> [pubkey_xy_hex]");
            return 2;
        };
        let payload = match std::fs::read(file_p) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("aether verify: failed to read {file_p}: {e}");
                return 1;
            }
        };
        let sig_txt = match std::fs::read_to_string(sig_p) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("aether verify: failed to read {sig_p}: {e}");
                return 1;
            }
        };
        let env = match aether_core::crypto::SigEnvelope::parse(&sig_txt) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("aether verify: {e}");
                return 1;
            }
        };
        let mut extra = Vec::new();
        if let Some(hex) = all.get(3) {
            match aether_core::crypto::decode_hex_64(hex) {
                Ok(pk) => extra.push((env.key_id.as_str(), pk)),
                Err(e) => {
                    eprintln!("aether verify: {e}");
                    return 2;
                }
            }
        }
        return match aether_core::crypto::verify_envelope(&env, &payload, 0, &extra) {
            Ok(()) => {
                say(&format!("OK · verified {file_p} (key_id={}, published_at={})", env.key_id, env.published_at));
                0
            }
            Err(e) => {
                eprintln!("FAILED · {e}");
                1
            }
        };
    }
    if cmd == "profile" {
        let json = all[1..].iter().any(|x| x == "--json");
        let words: Vec<&str> = all[1..].iter().filter(|x| !x.starts_with("--")).map(String::as_str).collect();
        let res = match words.first().copied() {
            Some("export") => aether_shell_core::takeover::diag_bundle::export_profile_zip(words.get(1).map(std::path::Path::new))
                .map(|p| format!("Saved profile backup: {}", p.display())),
            Some("import") => match words.get(1) {
                Some(p) => aether_shell_core::takeover::diag_bundle::import_profile_zip(std::path::Path::new(p)),
                None => Err("usage: aether profile import <file.aetherbackup>".into()),
            },
            _ => Err("usage: aether profile <export [out.aetherbackup] | import <file.aetherbackup>>".into()),
        };
        return match res {
            Ok(msg) => {
                if json {
                    say(&Json::obj([("ok", Json::Bool(true)), ("message", Json::Str(msg))]).to_string());
                } else {
                    say(&msg);
                }
                0
            }
            Err(e) => {
                if json {
                    say(&Json::obj([("ok", Json::Bool(false)), ("error", Json::Str(e.clone()))]).to_string());
                }
                eprintln!("aether profile: {e}");
                1
            }
        };
    }
    if cmd == "doctor" && all[1..].iter().any(|x| x == "--repair") {
        let json = all[1..].iter().any(|x| x == "--json");
        return doctor_repair(json);
    }
    if cmd == "convert-icons" {
        let Some(src) = all.get(1) else {
            eprintln!("usage: aether convert-icons <linux-icon-folder> [out.aetherpack]");
            return 2;
        };
        let out_s = all.get(2).cloned().unwrap_or_default();
        return match crate::agent::rpc::call(
            "aetherphotos.exe",
            "icons.convert",
            &Json::obj([("src", src.as_str().into()), ("out", out_s.as_str().into())]),
        ) {
            Ok(r) => {
                say(r.get("summary").str().unwrap_or("converted"));
                0
            }
            Err(e) => {
                eprintln!("aether convert-icons: {e}");
                1
            }
        };
    }
    let a = match parse_args(&cmd, &all[1..]) {
        Ok(a) => a,
        Err(e) => return wrong(&e),
    };
    let w = &a.words;
    let first = w.first().map(String::as_str);
    let number = || first.and_then(|s| s.parse::<i64>().ok());
    let r: Outcome = match (cmd.as_str(), w.len()) {
        ("doctor", 0) => return doctor(a.json),
        // `aether open` alone shows the current folder, like `explorer .`
        ("open", 0 | 1) => actions::open_folder(first.unwrap_or("."), a.place.unwrap_or_default(), a.window),
        ("reveal", 1..) => actions::reveal(w),
        ("windows", 0) => actions::windows(),
        ("selection", 0) => actions::selection(a.window),
        ("select", 1..) => actions::select(w, a.window),
        ("focus", 1) if number().is_some() => actions::activate(number().unwrap_or(0), a.tab),
        ("close", 1) if number().is_some() => actions::close(number().unwrap_or(0), a.tab),
        ("recycle", 1..) => actions::recycle(w),
        ("app", 1 | 2) => actions::open_app(&w[0], w.get(1).map(String::as_str)),
        ("notify", 1 | 2) => actions::notify(&w[0], w.get(1).map(String::as_str).unwrap_or(""), a.id.as_deref(), a.progress, "Terminal"),
        ("settings", _) => actions::settings(&w.join(" ")),
        ("set", 2) => actions::change_setting(&w[0], &w[1]),
        ("do", 0) => Ok(actions_text().into()),
        ("do", _) => match apps::find(&w[0]) {
            Some(x) => apps::from_words(x, &w[1..]).and_then(|q| apps::perform(&w[0], &q)),
            // the error names what the app can do
            None => apps::perform(&w[0], &Json::Null),
        },
        ("connect", 0 | 1) => connect(first),
        _ => return wrong(&format!("Wrong use of '{cmd}'")),
    };
    match r {
        Ok(v) => {
            say(&if a.json { v.to_string() } else { show(&v) });
            0
        }
        Err(e) => {
            if a.json {
                say(&Json::obj([("error", e.as_str().into())]).to_string());
            }
            eprintln!("aether: {e}");
            1
        }
    }
}

fn actions_text() -> String {
    let mut out = String::from("Values go in this order, or as name=value. ? = optional.\n");
    let mut app = "";
    for a in apps::ACTIONS {
        let own = a.name.split('.').next().unwrap_or("");
        if own != app {
            app = own;
            out += "\n";
        }
        out += format!("  {:<58} {}", apps::signature(a), a.about).trim_end();
        out += "\n";
    }
    out.trim_end().to_string()
}

fn wrong(e: &str) -> i32 {
    eprintln!("aether: {e}. Run 'aether help'.");
    2
}

/// Creator & package manager CLI (`aether addon new|check|pack|install|list|rollback|remove|sandbox-probe`, `X4`/`X8`/`X5`).
fn run_addon_cli(args: &[String]) -> i32 {
    use aether_shell_core::addons::addon_store;
    let sub = args.first().map(String::as_str).unwrap_or("help");
    match sub {
        "new" => {
            let Some(id) = args.get(1) else {
                eprintln!("usage: aether addon new <id> [--kind data|widget|rules] [--lang ps|py|rust] [--out <dir>]");
                return 2;
            };
            let mut kind = "data";
            let mut lang = "ps";
            let mut out = std::path::PathBuf::from(id);
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--kind" => {
                        if let Some(v) = args.get(i + 1) {
                            kind = v.as_str();
                            i += 1;
                        }
                    }
                    "--lang" => {
                        if let Some(v) = args.get(i + 1) {
                            lang = v.as_str();
                            i += 1;
                        }
                    }
                    "--out" => {
                        if let Some(v) = args.get(i + 1) {
                            out = std::path::PathBuf::from(v);
                            i += 1;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            match addon_store::scaffold_addon(&out, id, kind, lang) {
                Ok(()) => {
                    say(&format!("created={} kind={} lang={}", out.display(), kind, lang));
                    0
                }
                Err(e) => {
                    eprintln!("aether addon new: {e}");
                    1
                }
            }
        }
        "pack" => {
            let Some(src) = args.get(1) else {
                eprintln!("usage: aether addon pack <dir> [out.aetheraddon]");
                return 2;
            };
            let src_p = std::path::PathBuf::from(src);
            let out_p = args
                .get(2)
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| src_p.with_extension("aetheraddon"));
            match addon_store::pack_directory(&src_p, &out_p) {
                Ok(m) => {
                    say(&format!(
                        "packed={} id={} version={} files={} out={}",
                        m.name,
                        m.id,
                        m.version,
                        m.files_sha256.len(),
                        out_p.display()
                    ));
                    0
                }
                Err(e) => {
                    eprintln!("aether addon pack: {e}");
                    1
                }
            }
        }
        "check" => {
            let Some(target) = args.get(1) else {
                eprintln!("usage: aether addon check <file.aetheraddon|dir>");
                return 2;
            };
            let p = std::path::PathBuf::from(target);
            let rev = addon_store::revoked_ids(&addon_store::revoked_path());
            if p.is_file() {
                match std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| addon_store::validate_package(&b, &rev)) {
                    Ok((m, files)) => {
                        say(&format!(
                            "ok id={} version={} kind={} category={} files={}",
                            m.id,
                            m.version,
                            m.kind.as_str(),
                            m.category.as_str(),
                            files.len()
                        ));
                        0
                    }
                    Err(e) => {
                        eprintln!("aether addon check: {e}");
                        1
                    }
                }
            } else if p.is_dir() {
                let mp = p.join("addon.json");
                match std::fs::read_to_string(&mp).map_err(|e| e.to_string()).and_then(|s| addon_store::AddonManifest::parse_json(&s)) {
                    Ok(m) => {
                        say(&format!("ok id={} version={} kind={} category={}", m.id, m.version, m.kind.as_str(), m.category.as_str()));
                        0
                    }
                    Err(e) => {
                        eprintln!("aether addon check: {e}");
                        1
                    }
                }
            } else {
                eprintln!("aether addon check: path not found");
                1
            }
        }
        "install" => {
            let Some(file) = args.get(1) else {
                eprintln!("usage: aether addon install <file.aetheraddon> [--allow-programs]");
                return 2;
            };
            let allow_prog = args.iter().any(|a| a == "--allow-programs");
            match std::fs::read(file)
                .map_err(|e| e.to_string())
                .and_then(|b| addon_store::install_package_into(&b, &addon_store::addons_root(), allow_prog))
            {
                Ok(m) => {
                    say(&format!("installed id={} version={} kind={}", m.id, m.version, m.kind.as_str()));
                    0
                }
                Err(e) => {
                    eprintln!("aether addon install: {e}");
                    1
                }
            }
        }
        "list" => {
            let items = addon_store::list_installed_in(&addon_store::addons_root());
            if items.is_empty() {
                say("No .aetheraddon packages installed.");
            } else {
                for (m, rb) in items {
                    say(&format!(
                        "{}\tv{}\t{}\t{}\trollback={}",
                        m.id,
                        m.version,
                        m.category.as_str(),
                        m.kind.as_str(),
                        rb
                    ));
                }
            }
            0
        }
        "rollback" => {
            let Some(id) = args.get(1) else {
                eprintln!("usage: aether addon rollback <id>");
                return 2;
            };
            match addon_store::rollback_addon_in(id, &addon_store::addons_root()) {
                Ok(m) => {
                    say(&format!("rolled_back id={} version={}", m.id, m.version));
                    0
                }
                Err(e) => {
                    eprintln!("aether addon rollback: {e}");
                    1
                }
            }
        }
        "remove" => {
            let Some(id) = args.get(1) else {
                eprintln!("usage: aether addon remove <id>");
                return 2;
            };
            match addon_store::uninstall_addon_in(id, &addon_store::addons_root()) {
                Ok(()) => {
                    say(&format!("removed id={id}"));
                    0
                }
                Err(e) => {
                    eprintln!("aether addon remove: {e}");
                    1
                }
            }
        }
        "sandbox-probe" => {
            let p = aether_shell_core::addons::addon_sandbox::probe_appcontainer();
            say(&format!(
                "supported={} profile_created={} sid_derived={} notes={}",
                p.supported, p.profile_created, p.sid_derived, p.notes
            ));
            if p.supported && p.profile_created { 0 } else { 1 }
        }
        _ => {
            say("aether addon <new|check|pack|install|list|rollback|remove|sandbox-probe>");
            0
        }
    }
}

/// `aether locks <path> [--json]` — read-only File Lock Inspector powered by Windows Restart Manager (P0.1).
fn run_locks_cli(args: &[String]) -> i32 {
    let json = args.iter().any(|a| a == "--json");
    let Some(target) = args.iter().find(|a| !a.starts_with('-')) else {
        eprintln!("usage: aether locks <path> [--json]");
        return 2;
    };
    let path = std::path::Path::new(target);
    if !path.exists() {
        if json {
            say(&Json::obj([("ok", Json::Bool(false)), ("error", Json::Str("path not found".into()))]).to_string());
        } else {
            eprintln!("aether locks: path not found: {target}");
        }
        return 1;
    }
    let holders = aether_shell_core::files::file_locks::inspect_locks(path);
    if json {
        let items: Vec<Json> = holders
            .iter()
            .map(|h| {
                Json::obj([
                    ("pid", Json::Num(h.pid as f64)),
                    ("app", Json::Str(h.app_name.clone())),
                    ("service", Json::Str(h.service_name.clone())),
                ])
            })
            .collect();
        say(&Json::obj([
            ("ok", Json::Bool(true)),
            ("path", Json::Str(path.display().to_string())),
            ("count", Json::Num(holders.len() as f64)),
            ("holders", Json::Arr(items)),
        ])
        .to_string());
    } else if holders.is_empty() {
        say(&format!("unlocked path={}", path.display()));
    } else {
        for h in &holders {
            if h.service_name.is_empty() {
                say(&format!("pid={} app={}", h.pid, h.app_name));
            } else {
                say(&format!("pid={} app={} service={}", h.pid, h.app_name, h.service_name));
            }
        }
    }
    0
}

/// `aether doctor --repair [--json]` — self-healing after Windows Feature Updates (`1.4.4`).
/// Re-syncs per-user HKCU app shortcuts/handlers and removes stale `.prev` upgrade leftovers.
fn doctor_repair(json: bool) -> i32 {
    let ini = crate::ini::IniStore::new();
    let mode = ini.get("shell", "shell_mode").unwrap_or_default();
    let desktop_mode = mode.is_empty() || mode.eq_ignore_ascii_case("replace");
    aether_shell_core::programs::apps::sync();
    aether_shell_core::takeover::handlers::sync(desktop_mode);
    let mut swept = 0usize;
    let dir = crate::log::exe_dir();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().into_owned();
            if name.contains(".prev") && std::fs::remove_file(ent.path()).is_ok() {
                swept += 1;
            }
        }
    }
    let rows = actions::doctor();
    if json {
        let checks: Vec<Json> = rows
            .iter()
            .map(|r| Json::obj([("check", r.0.into()), ("ok", r.1.into()), ("detail", r.2.as_str().into())]))
            .collect();
        say(&Json::obj([
            ("repaired", Json::Bool(true)),
            ("shell_mode", Json::Str(if desktop_mode { "replace".into() } else { mode })),
            ("stale_prev_removed", Json::Num(swept as f64)),
            ("checks", Json::Arr(checks)),
        ])
        .to_string());
    } else {
        say(&format!("Repaired per-user AetherRS registrations (mode={}, stale_prev_removed={swept}).", if desktop_mode { "replace" } else { &mode }));
        for (what, ok, detail) in &rows {
            say(&format!("{}  {what}: {detail}", if *ok { "OK " } else { "-- " }));
        }
    }
    0
}

/// `aether hash <file> [--alg sha256|sha1|md5|all] [--expect <hex>] [--json]` (`B9`).
fn run_hash_cli(args: &[String]) -> i32 {
    use aether_core::hash::{hash_file, HashAlg};
    let json = args.iter().any(|a| a == "--json");
    let mut alg_s = "sha256".to_string();
    let mut expect: Option<String> = None;
    let mut file: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {}
            "--alg" => {
                if let Some(v) = args.get(i + 1) {
                    alg_s = v.to_ascii_lowercase();
                    i += 1;
                }
            }
            "--expect" => {
                if let Some(v) = args.get(i + 1) {
                    expect = Some(v.trim().to_ascii_lowercase());
                    i += 1;
                }
            }
            s if !s.starts_with('-') && file.is_none() => file = Some(s.to_string()),
            _ => {}
        }
        i += 1;
    }
    let Some(file) = file else {
        eprintln!("usage: aether hash <file> [--alg sha256|sha1|md5|all] [--expect <hex>] [--json]");
        return 2;
    };
    let path = std::path::Path::new(&file);
    let algs: Vec<HashAlg> = match alg_s.as_str() {
        "sha256" | "sha-256" => vec![HashAlg::Sha256],
        "sha1" | "sha-1" => vec![HashAlg::Sha1],
        "md5" => vec![HashAlg::Md5],
        "all" => vec![HashAlg::Sha256, HashAlg::Sha1, HashAlg::Md5],
        _ => {
            eprintln!("aether hash: unsupported algorithm '{alg_s}' (use sha256, sha1, md5, or all)");
            return 2;
        }
    };
    let mut results: Vec<(&'static str, String)> = Vec::new();
    for alg in algs {
        match hash_file(alg, path) {
            Ok(hex) => results.push((alg.name(), hex)),
            Err(e) => {
                if json {
                    say(&Json::obj([("ok", Json::Bool(false)), ("error", Json::Str(e))]).to_string());
                } else {
                    eprintln!("aether hash: {e}");
                }
                return 1;
            }
        }
    }
    let matched = expect.as_ref().map(|exp| results.iter().any(|(_, h)| h.eq_ignore_ascii_case(exp)));
    if json {
        let mut fields: Vec<(String, Json)> = vec![
            ("ok".into(), Json::Bool(matched.unwrap_or(true))),
            ("path".into(), Json::Str(path.display().to_string())),
        ];
        for (name, hex) in &results {
            fields.push(((*name).to_string(), Json::Str(hex.clone())));
        }
        if let Some(m) = matched {
            fields.push(("match".into(), Json::Bool(m)));
        }
        say(&Json::Obj(fields).to_string());
    } else {
        for (name, hex) in &results {
            say(&format!("{name}: {hex}"));
        }
        if let Some(m) = matched {
            say(if m { "MATCH: checksum verified" } else { "MISMATCH: checksum does NOT match expected value" });
        }
    }
    if matched == Some(false) { 1 } else { 0 }
}

/// `aether pack <init|check|export> ...` — declarative `.aetherpack` creator & security validator (`crates/aether-pack`).
fn run_pack_cli(args: &[String]) -> i32 {
    use aether_pack::{
        export_pack, validate_pack, PackAuthor, PackCategory, PackCommunity, PackComponents,
        PackManifest, PackMeta, PackPreviews, ValidationLimits,
    };
    let sub = args.first().map(String::as_str).unwrap_or("help");
    match sub {
        "init" => {
            let Some(dir_s) = args.get(1) else {
                eprintln!("usage: aether pack init <folder> [id]");
                return 2;
            };
            let dir = std::path::Path::new(dir_s);
            let id = args
                .get(2)
                .cloned()
                .or_else(|| dir.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase().replace(' ', "-")))
                .unwrap_or_else(|| "my-aether-pack".into());
            let _ = std::fs::create_dir_all(dir.join("previews"));
            let m = PackManifest {
                pack: PackMeta {
                    id: id.clone(),
                    name: format!("Custom Pack ({id})"),
                    version: "1.0.0".into(),
                    category: PackCategory::GlobalTheme,
                    license: "Apache-2.0".into(),
                    min_aetherrs: env!("CARGO_PKG_VERSION").into(),
                    description: "Declarative AetherRS community pack (zero executable).".into(),
                    tags: vec!["glass".into(), "community".into()],
                },
                author: PackAuthor {
                    name: "Community Creator".into(),
                    github: "your-github".into(),
                    verified: false,
                },
                components: PackComponents {
                    theme: Some("theme.ini".into()),
                    layout: Some("layout.ini".into()),
                    palette: vec!["#181826".into(), "#7C74F8".into(), "#38BDF8".into()],
                    summary: vec!["Dock: Floating Dock".into(), "System Theme: Dark Indigo".into()],
                },
                previews: PackPreviews {
                    desktop: Some("previews/desktop.png".into()),
                    explorer: None,
                    notch: None,
                },
                community: PackCommunity { discussion_id: None },
            };
            let files = [
                ("manifest.toml", m.to_toml()),
                ("theme.ini", "[shell]\ntheme=dark\naccent=7C74F8\n".into()),
                ("layout.ini", "[shell]\nmode=1\nbarzoom=2\nnotchshape=0\n".into()),
            ];
            for (name, text) in files {
                if let Err(e) = std::fs::write(dir.join(name), text) {
                    eprintln!("aether pack init: {name}: {e}");
                    return 1;
                }
            }
            say(&format!("Initialized declarative pack template in {}", dir.display()));
            0
        }
        "check" => {
            let Some(file_s) = args.get(1) else {
                eprintln!("usage: aether pack check <file.aetherpack> [--expect <sha256>]");
                return 2;
            };
            let expect = args.windows(2).find(|w| w[0] == "--expect").map(|w| w[1].as_str());
            match validate_pack(std::path::Path::new(file_s), expect, ValidationLimits::default()) {
                Ok(v) => {
                    say(&format!(
                        "SAFE · id={} name=\"{}\" v{} category={} entries={} bytes={} sha256={}",
                        v.manifest.pack.id,
                        v.manifest.pack.name,
                        v.manifest.pack.version,
                        v.manifest.pack.category,
                        v.entry_count,
                        v.total_uncompressed_bytes,
                        v.sha256
                    ));
                    0
                }
                Err(e) => {
                    eprintln!("REJECTED: {e}");
                    1
                }
            }
        }
        "export" => {
            let (Some(src), Some(out)) = (args.get(1), args.get(2)) else {
                eprintln!("usage: aether pack export <source_dir> <out.aetherpack>");
                return 2;
            };
            match export_pack(std::path::Path::new(src), std::path::Path::new(out), ValidationLimits::default()) {
                Ok(exp) => {
                    say(&format!("Exported {} (sha256={})", exp.path.display(), exp.validated.sha256));
                    0
                }
                Err(e) => {
                    eprintln!("aether pack export: {e}");
                    1
                }
            }
        }
        _ => {
            say("usage: aether pack <init <dir> [id] | check <file.aetherpack> [--expect <sha256>] | export <dir> <out.aetherpack>>");
            0
        }
    }
}

/// `aether diag [--json]` — privacy-redacted diagnostic report for bug reports.
fn run_diag_cli(args: &[String]) -> i32 {
    let json = args.iter().any(|a| a == "--json");
    let ini = crate::ini::IniStore::new();
    let mode = ini.get_or("shell", "shell_mode", "replace");
    let theme = ini.get_or("shell", "theme", "dark");
    let schema = ini.schema_version();
    let crashes = aether_core::crash::read();
    let crash_tail = match crashes.lines().count() {
        0 => "none".to_string(),
        n => aether_core::diag::redact_sensitive(&crashes.lines().skip(n.saturating_sub(15)).collect::<Vec<_>>().join("\n")),
    };
    if json {
        say(&Json::obj([
            ("version", Json::Str(env!("CARGO_PKG_VERSION").into())),
            ("schema_version", Json::Num(f64::from(schema))),
            ("shell_mode", Json::Str(mode)),
            ("theme", Json::Str(theme)),
            ("crash_tail", Json::Str(crash_tail)),
        ])
        .to_string());
    } else {
        say("=== AetherRS Privacy-Redacted Diagnostic Report ===");
        say(&format!("Version      : {}", env!("CARGO_PKG_VERSION")));
        say(&format!("Config Schema: v{schema}"));
        say(&format!("Shell Mode   : {mode}"));
        say(&format!("Theme        : {theme}"));
        say(&format!("Recent Crash : {crash_tail}"));
    }
    0
}

/// `aether history [--json]` — recent privacy-safe AetherRS user actions (`71-18` / `A10`).
fn run_settings_history(json: bool) -> i32 {
    let ini = aether_core::ini::IniStore::new();
    let changes = aether_core::ini_history::read(&ini);
    let value = |v: &Option<String>| v.as_deref().map_or(Json::Null, Json::from);
    if json {
        let all = changes.iter().rev().map(|c| {
            Json::obj([
                ("time", Json::Num(c.at as f64)),
                ("program", c.program.as_str().into()),
                ("name", format!("{}.{}", c.section, c.key).into()),
                ("before", value(&c.old)),
                ("now", value(&c.new)),
            ])
        });
        say(&Json::Arr(all.collect()).to_string());
        return 0;
    }
    if changes.is_empty() {
        say("No setting has changed yet.");
    }
    for c in changes.iter().rev() {
        let when = aether_core::local_time::short(std::time::UNIX_EPOCH + std::time::Duration::from_secs(c.at));
        let v = |v: &Option<String>| v.clone().unwrap_or_else(|| "(usual)".into());
        say(&format!("{when}  {:<16} {}.{}: {} -> {}", c.program, c.section, c.key, v(&c.old), v(&c.new)));
    }
    0
}

fn run_history_cli(args: &[String]) -> i32 {
    let json = args.iter().any(|x| x == "--json");
    if args.iter().any(|x| x == "settings") {
        return run_settings_history(json);
    }
    let items = aether_core::diag::recent_actions();
    if json {
        say(&Json::obj([("ok", Json::Bool(true)), ("actions", Json::strings(&items))]).to_string());
    } else if items.is_empty() {
        say("No recent actions recorded yet.");
    } else {
        for (i, it) in items.iter().enumerate() {
            say(&format!("{}. {it}", i + 1));
        }
    }
    0
}

/// `aether privacy [--json]` — active camera and microphone usage from Windows ConsentStore (`71-8` / `D5`).
fn run_privacy_cli(args: &[String]) -> i32 {
    let json = args.iter().any(|x| x == "--json");
    match crate::agent::rpc::call("aethersettings.exe", "privacy.query", &Json::Null) {
        Ok(res) => {
            if json {
                say(&Json::obj([
                    ("ok", Json::Bool(true)),
                    ("camera", res.get("camera").clone()),
                    ("microphone", res.get("microphone").clone()),
                ])
                .to_string());
            } else {
                say(res.get("summary").str().unwrap_or("No active camera or microphone access."));
            }
            0
        }
        Err(e) => {
            if json {
                say(&Json::obj([("ok", Json::Bool(false)), ("error", Json::Str(e.clone()))]).to_string());
            } else {
                eprintln!("aether privacy: {e}");
            }
            1
        }
    }
}

/// `aether wake [--json]` — "What's Keeping My PC Awake?" diagnostics via `powercfg` (`D2` / `71-7`).
fn run_cost_cli(args: &[String]) -> i32 {
    use aether_shell_core::programs::cost;
    let json = args.iter().any(|a| a == "--json");
    let seconds = match args.iter().find(|a| *a != "--json").map(|a| a.parse::<u64>()) {
        None => 10,
        Some(Ok(n @ 1..=55)) => n,
        Some(_) => {
            eprintln!("aether cost: seconds is a number from 1 to 55");
            return 2;
        }
    };
    if !json {
        say(&format!("Counting for {seconds} seconds..."));
    }
    let r = cost::measure(std::time::Duration::from_secs(seconds));
    let ms = |d: std::time::Duration| (d.as_secs_f64() * 10_000.0).round() / 10.0;
    let mb = |b: u64| (b as f64 / (1024.0 * 1024.0) * 10.0).round() / 10.0;
    if json {
        let programs = r.programs.iter().map(|p| {
            let parts = p.parts.iter().map(|s| Json::obj([("name", s.name.as_str().into()), ("cpu_ms", Json::Num(ms(s.cpu)))])).collect();
            Json::obj([
                ("name", p.name.as_str().into()),
                ("pid", Json::Num(f64::from(p.pid))),
                ("cpu_ms", Json::Num(ms(p.cpu))),
                ("memory_mb", Json::Num(mb(p.memory))),
                ("parts", Json::Arr(parts)),
            ])
        });
        let all = Json::obj([("seconds", Json::Num(r.took.as_secs_f64())), ("programs", Json::Arr(programs.collect()))]);
        say(&all.to_string());
        return 0;
    }
    let line = |name: &str, cpu, memory: Option<u64>| {
        let memory = memory.map_or(String::new(), |m| format!("{:>9.1} MB", mb(m)));
        say(&format!("{name:<36}{:>9.1} ms{:>8.2} %{memory}", ms(cpu), r.percent(cpu)));
    };
    say("");
    for p in &r.programs {
        line(&p.name, p.cpu, Some(p.memory));
        for s in &p.parts {
            line(&format!("  {}", s.name), s.cpu, None);
        }
    }
    line("All of AetherRS", r.cpu(), Some(r.memory()));
    say("\nPercent of one processor core. Memory is what only that program has.");
    0
}

fn is_elevated_process() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut tok = HANDLE::default();
    // SAFETY: `GetCurrentProcess` returns the pseudo-handle for this process and `tok` is a valid out-parameter.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) }.is_err() {
        return false;
    }
    let mut elev = TOKEN_ELEVATION::default();
    let mut out_len = 0u32;
    // SAFETY: `tok` is an open `TOKEN_QUERY` handle and `elev`/`out_len` match `TOKEN_ELEVATION` size.
    let ok = unsafe {
        GetTokenInformation(
            tok,
            TokenElevation,
            Some((&raw mut elev).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut out_len,
        )
    }
    .is_ok();
    // SAFETY: `tok` was opened above and is closed exactly once here.
    unsafe {
        let _ = CloseHandle(tok);
    }
    ok && elev.TokenIsElevated != 0
}

fn decode_oem(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    use windows::Win32::Globalization::{GetOEMCP, MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
    // SAFETY: `GetOEMCP` takes no arguments and has no preconditions.
    let cp = unsafe { GetOEMCP() };
    // SAFETY: `bytes` is a valid slice; passing `None` queries the required UTF-16 buffer length.
    let len = unsafe { MultiByteToWideChar(cp, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None) };
    if len <= 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut wide = vec![0u16; len as usize];
    // SAFETY: `bytes` is valid and `wide` is allocated with `len` UTF-16 code units from the size query above.
    let n = unsafe { MultiByteToWideChar(cp, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut wide)) };
    if n > 0 {
        String::from_utf16_lossy(&wide[..n as usize])
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn run_wake_cli(args: &[String]) -> i32 {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let json = args.iter().any(|a| a == "--json");
    let run_pcfg = |arg: &str| -> (bool, String) {
        match aether_core::start::Command::new("powercfg").arg(arg).creation_flags(CREATE_NO_WINDOW).output() {
            Ok(o) => {
                let s = decode_oem(&o.stdout).trim().to_string();
                let e = decode_oem(&o.stderr).trim().to_string();
                (o.status.success(), if !s.is_empty() { s } else { e })
            }
            Err(e) => (false, format!("failed to run powercfg {arg}: {e}")),
        }
    };
    let (req_ok, req_out) = run_pcfg("/requests");
    let (lw_ok, lw_out) = run_pcfg("/lastwake");
    let needs_admin = !req_ok || !is_elevated_process();
    if json {
        say(&Json::obj([
            ("requests_ok", Json::Bool(req_ok && !needs_admin)),
            ("needs_admin", Json::Bool(needs_admin)),
            ("requests", Json::Str(req_out)),
            ("lastwake_ok", Json::Bool(lw_ok)),
            ("lastwake", Json::Str(lw_out)),
        ])
        .to_string());
    } else {
        say("=== Active Sleep Blockers (powercfg /requests) ===");
        if needs_admin {
            say("(Administrator privileges required to list active power requests. Run it from a terminal opened as administrator.)");
        } else {
            say(&req_out);
        }
        say("");
        say("=== Last Wake Source (powercfg /lastwake) ===");
        say(&lw_out);
    }
    0
}
