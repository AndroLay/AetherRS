//! Agent interface: JSON, command line, MCP answers, setting values and folder takeover rules.
//! `cargo test --test agent`. The live takeover test is ignored: it opens a real Windows folder window.
use aether_rs::aether_settings::model::{pages, Kind};
use aether_rs::aether_settings::rpc_handlers::stored_value;
use aether_rs::agent::actions::{absolute, quoted, Place};
use aether_rs::agent::apps::{self, compact, from_words, perform, Risk, ACTIONS};
use aether_rs::agent::cli::{parse_args, show};
use aether_rs::agent::json::Json;
use aether_rs::agent::mcp::respond;
use aether_rs::files::takeover::{address, has_arguments};

fn round(s: &str) -> String {
    Json::parse(s).unwrap().to_string()
}

#[test]
fn json_keeps_values_and_stays_on_one_line() {
    let s = r#"{"a":[1,-2.5,true,null],"b":"C:\\x \"q\"\n\u0007é世","c":{}}"#;
    assert_eq!(round(s), s);
    assert_eq!(round(" [ 1 , 2 ] "), "[1,2]");
    assert_eq!(Json::parse(r#""\ud83d\ude00\u00e9""#).unwrap().str(), Some("😀é"));
    // a lone surrogate becomes a replacement character
    assert_eq!(Json::parse(r#""\ud83dx""#).unwrap().str(), Some("\u{FFFD}x"));
    assert!(!round("\"a\\nb\"").contains('\n'));
}

#[test]
fn json_rejects_broken_input() {
    for s in ["", "{", "[1,", "[1 2]", "{\"a\" 1}", "{a:1}", "\"x", "\"\\u12\"", "\"\\q\"", "nul", "1 2", "--1", "\"a\nb\"", "[1,]", "1e999"] {
        assert!(Json::parse(s).is_err(), "{s}");
    }
    assert!(Json::parse(&"[".repeat(100_000)).is_err());
}

#[test]
fn json_lookups_never_fail() {
    let j = Json::parse(r#"{"n":3,"f":1.5,"s":"x"}"#).unwrap();
    assert_eq!(j.get("n").int(), Some(3));
    assert_eq!(j.get("f").int(), None);
    assert!(j.get("missing").get("deeper").is_null());
    assert!(j.get("s").arr().is_empty());
}

fn args(cmd: &str, a: &[&str]) -> Result<aether_rs::agent::cli::Args, String> {
    parse_args(cmd, &a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

#[test]
fn command_line_options() {
    let a = args("open", &["C:\\a b", "--tab", "--json"]).unwrap();
    assert_eq!((a.words, a.place, a.json), (vec!["C:\\a b".to_string()], Some(Place::Tab), true));
    assert_eq!(args("open", &["x", "--window"]).unwrap().place, Some(Place::Window));
    let a = args("open", &["x", "--window", "42"]).unwrap();
    assert_eq!((a.window, a.place), (Some(42), None));
    assert_eq!(args("close", &["7", "--tab", "1"]).unwrap().tab, Some(1));
    assert!(args("close", &["7", "--tab"]).is_err());
    assert!(args("open", &["--nope"]).is_err());
    // files whose names start with dashes
    assert_eq!(args("recycle", &["--", "--odd.txt"]).unwrap().words, ["--odd.txt"]);
}

#[test]
fn results_are_readable() {
    assert_eq!(show(&Json::Arr(vec![])), "(none)");
    let t = show(&Json::parse(r#"{"path":"C:\\x","selection":["a","b"],"none":null}"#).unwrap());
    assert_eq!(t, "path: C:\\x\nselection: \n  - a\n  - b");
}

#[test]
fn mcp_handshake_and_tools() {
    let r = respond(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#).unwrap();
    assert_eq!(r.get("result").get("protocolVersion").str(), Some("2024-11-05"));
    // an unknown version gets the newest one this server knows
    let r = respond(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2099-01-01"}}"#).unwrap();
    assert_eq!(r.get("result").get("protocolVersion").str(), Some("2025-06-18"));
    assert!(respond(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
    let r = respond(r#"{"jsonrpc":"2.0","id":"t","method":"tools/list"}"#).unwrap();
    assert_eq!(r.get("id").str(), Some("t"));
    let tools = r.get("result").get("tools").arr();
    // every session pays for this list: about four characters per token
    assert!(r.to_string().len() < 6500, "{} characters", r.to_string().len());
    for t in tools {
        assert_eq!(t.get("inputSchema").get("type").str(), Some("object"));
        for need in t.get("inputSchema").get("required").arr() {
            assert!(!t.get("inputSchema").get("properties").get(need.str().unwrap()).is_null());
        }
        // only one tool removes anything
        let destroys = t.get("annotations").get("destructiveHint").bool().unwrap();
        assert_eq!(destroys, t.get("name").str() == Some("app_remove"));
    }
    // every action is listed in exactly one tool
    for a in ACTIONS {
        let sig = format!("\n{}", apps::signature(a));
        let n = tools.iter().filter(|t| t.get("description").str().unwrap().contains(&sig)).count();
        assert_eq!(n, 1, "{}", a.name);
    }
}

#[test]
fn mcp_reports_errors_the_right_way() {
    let code = |s: &str| respond(s).unwrap().get("error").get("code").int();
    assert_eq!(code("not json"), Some(-32700));
    assert_eq!(code("[]"), Some(-32600));
    assert_eq!(code(r#"{"id":1,"method":"nope"}"#), Some(-32601));
    // a failing tool is a result the agent can read, not a protocol error
    for call in [
        r#"{"name":"nope"}"#,
        r#"{"name":"open_folder"}"#,
        r#"{"name":"open_folder","arguments":{"path":5}}"#,
        r#"{"name":"open_folder","arguments":{"path":"C:\\no\\such\\folder"}}"#,
        r#"{"name":"app_remove","arguments":{"action":"files.recycle","args":{"paths":[]}}}"#,
        r#"{"name":"app_remove","arguments":{"action":"files.recycle","args":{"paths":["C:\\"]}}}"#,
        r#"{"name":"app_do","arguments":{"action":"files.close"}}"#,
        r#"{"name":"app_do","arguments":{"action":"app.open","args":{"name":"cmd.exe"}}}"#,
        // reading was allowed, not removing
        r#"{"name":"app_read","arguments":{"action":"files.recycle","args":{"paths":["C:\\x"]}}}"#,
        r#"{"name":"app_do","arguments":{"action":"taskmanager.end","args":{"pid":4}}}"#,
    ] {
        let r = respond(&format!(r#"{{"id":1,"method":"tools/call","params":{call}}}"#)).unwrap();
        assert_eq!(r.get("result").get("isError").bool(), Some(true), "{call}");
    }
}

#[test]
fn the_table_of_actions_is_sound() {
    for (i, a) in ACTIONS.iter().enumerate() {
        assert_eq!(a.name.split('.').count(), 2, "{}", a.name);
        assert!(ACTIONS[..i].iter().all(|b| b.name != a.name), "{} twice", a.name);
        // optional values come last, so words on the command line keep their place
        let first = a.args.iter().position(|x| !x.need).unwrap_or(a.args.len());
        assert!(a.args[first..].iter().all(|x| !x.need), "{}", a.name);
    }
    // whatever ends or removes something is marked
    for n in ["files.recycle", "taskmanager.end"] {
        assert_eq!(apps::find(n).unwrap().risk, Risk::Remove);
    }
    // every app is there
    for app in ["files", "copy", "search", "notepad", "calculator", "clock", "media", "volume", "photos", "snip", "camera", "taskmanager", "cleanup", "tools", "calendar", "notes", "notch", "settings", "windows"] {
        assert!(ACTIONS.iter().any(|a| a.name.starts_with(&format!("{app}."))), "{app}");
    }
}

fn words(name: &str, w: &[&str]) -> Result<String, String> {
    from_words(apps::find(name).unwrap(), &w.iter().map(|s| s.to_string()).collect::<Vec<_>>()).map(|j| j.to_string())
}

#[test]
fn command_line_words_become_values() {
    assert_eq!(words("volume.set", &["40", "app=spotify"]).unwrap(), r#"{"percent":40,"app":"spotify"}"#);
    assert_eq!(words("volume.set", &["app=spotify", "40"]).unwrap(), r#"{"app":"spotify","percent":40}"#);
    assert_eq!(words("volume.mute", &["off"]).unwrap(), r#"{"on":false}"#);
    assert_eq!(words("copy.start", &["a", "b=c.txt", "to=D:\\x", "move=yes"]).unwrap(), r#"{"paths":["a","b=c.txt"],"to":"D:\\x","move":true}"#);
    assert!(words("volume.set", &["loud"]).is_err());
    assert!(words("volume.set", &["1", "a", "b"]).is_err());
}

#[test]
fn values_are_checked_before_anything_runs() {
    let run = |n: &str, j: &str| perform(n, &Json::parse(j).unwrap());
    assert!(run("volume.set", r#"{"percent":"40"}"#).unwrap_err().contains("whole number"));
    assert!(run("volume.set", r#"{"percent":40,"apps":"x"}"#).unwrap_err().contains("'apps' is not used"));
    assert!(run("volume.sett", "{}").unwrap_err().contains("volume.set(percent, app?)"));
    assert!(run("clock.alarm", r#"{"time":"25:00"}"#).is_err());
    assert!(run("clock.timer", r#"{"minutes":0}"#).is_err());
    assert!(run("taskmanager.end", r#"{"pid":4}"#).is_err());
}

#[test]
fn calculator_answers_without_a_window() {
    let calc = |e: &str| perform("calculator.eval", &Json::obj([("expr", e.into())])).map(|r| r.get("result").str().unwrap().to_string());
    assert_eq!(calc("2*(3+4)^2/7").unwrap(), "14");
    assert_eq!(calc("1,000 × 3").unwrap(), "3000");
    assert_eq!(calc("exp(0)").unwrap(), "1");
    for bad in ["x+1", "2x", "", "1/0", "2+"] {
        assert!(calc(bad).is_err(), "{bad}");
    }
    let conv = |v: &str, a: &str, b: &str| perform("calculator.convert", &Json::obj([("value", v.into()), ("from", a.into()), ("to", b.into())]));
    assert_eq!(conv("212", "F", "°C").unwrap().get("result").str(), Some("100"));
    assert_eq!(conv("1", "kilometer", "Meters").unwrap().get("result").str(), Some("1000"));
    assert!(conv("1", "km", "kg").is_err());
    assert!(!conv("1", "USD", "EUR").unwrap().get("note").is_null(), "the rate is not live");
}

#[test]
fn lists_get_short_for_agents() {
    let j = Json::parse(r#"[{"a":"x\ty","b":1},{"a":"z","b":2}]"#).unwrap();
    assert_eq!(compact(&j), "a\tb\nx y\t1\nz\t2");
    // different shapes stay JSON
    let j = Json::parse(r#"[{"a":1},{"b":2}]"#).unwrap();
    assert_eq!(compact(&j), j.to_string());
    let j = Json::parse(r#"{"n":2,"files":[{"p":"a"},{"p":"b"}]}"#).unwrap();
    assert_eq!(compact(&j), "n: 2\nfiles:\np\na\nb");
    assert_eq!(compact(&Json::Arr(vec![])), "none");
}

#[test]
fn arguments_for_programs_are_quoted() {
    assert_eq!(quoted("plain"), "plain");
    assert_eq!(quoted("a b"), "\"a b\"");
    assert_eq!(quoted(r"C:\a b\"), r#""C:\a b\\""#);
    assert_eq!(quoted("say \"hi\""), r#""say \"hi\"""#);
}

#[test]
fn live_search_finds_new_files() {
    use aether_index::live::find_live;
    let d = std::env::temp_dir().join(format!("aether-find-{}", std::process::id()));
    std::fs::create_dir_all(d.join("sub")).unwrap();
    std::fs::create_dir_all(d.join("target")).unwrap();
    for f in ["report.txt", "sub/old report.md", "target/report.txt"] {
        std::fs::write(d.join(f), "x").unwrap();
    }
    let s = std::time::Duration::from_secs(5);
    let r = find_live(vec![d.clone()], "report", 10, s, false, &|| false);
    assert_eq!((r.total, r.complete, r.skipped), (3, true, false));
    let r = find_live(vec![d.clone()], "report", 1, s, true, &|| false);
    assert_eq!((r.total, r.hits.len(), r.skipped), (2, 1, true));
    assert!(r.hits[0].0.ends_with("report.txt"));
    assert_eq!(find_live(vec![d.clone()], "report ext:md", 10, s, false, &|| false).total, 1);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn settings_only_take_allowed_values() {
    let all = pages();
    let find = |k: &str| all.iter().flat_map(|p| p.items.iter()).find(|i| i.key == k).unwrap();
    assert_eq!(stored_value(find("notchhud"), "Off").unwrap(), "0");
    assert!(stored_value(find("notchhud"), "maybe").is_err());
    assert_eq!(stored_value(find("notchhold"), "slow").unwrap(), "1000");
    assert!(stored_value(find("notchhold"), "7").is_err());
    assert!(matches!(find("notchopacity").kind, Kind::Slider { .. }));
    assert_eq!(stored_value(find("notchopacity"), "50").unwrap(), "50");
    assert!(stored_value(find("notchopacity"), "5000").is_err());
    assert!(stored_value(find("notchopacity"), "50\n[shell]").is_err());
}

#[test]
fn paths_and_takeover_addresses() {
    assert!(absolute("x.txt").unwrap().is_absolute());
    assert!(absolute("  ").is_err());
    assert_eq!(address("C:\\Users").as_deref(), Some("C:\\Users"));
    assert_eq!(address("\\\\server\\share").as_deref(), Some("\\\\server\\share"));
    assert_eq!(address("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}").as_deref(), Some("shell:::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"));
    assert_eq!(address("search-ms:query=x"), None);
    assert_eq!(address(""), None);
}

#[test]
fn bare_explorer_starts_are_told_apart() {
    assert!(!has_arguments(r"C:\Windows\explorer.exe"));
    assert!(!has_arguments("\"C:\\Windows\\explorer.exe\" "));
    assert!(has_arguments(r"explorer.exe /select,C:\a.txt"));
    assert!(has_arguments(r"C:\windows\explorer.exe /factory,{75dff2b7-6936-4c06-a8bb-676a7b00b24b} -Embedding"));
}

/// Needs a debug File Explorer started with `--separate` and AETHER_LINK_TEST=1 set for both.
#[test]
#[ignore]
fn live_takeover() {
    use std::time::{Duration, Instant};
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, IsWindow};
    assert!(aether_rs::agent::link::testing(), "set AETHER_LINK_TEST=1");
    let arg = std::env::var("AETHER_TAKEOVER_ARG").unwrap();
    use std::os::windows::process::CommandExt;
    #[allow(clippy::zombie_processes)] // Explorer hands the folder over and ends by itself
    let _child = std::process::Command::new("explorer.exe").raw_arg(&arg).spawn().unwrap();
    let t = Instant::now();
    let h = loop {
        // SAFETY: looks up a window by class.
        if let Ok(h) = unsafe { FindWindowExW(None, None, w!("CabinetWClass"), PCWSTR::null()) } {
            if !h.0.is_null() {
                break h;
            }
        }
        assert!(t.elapsed() < Duration::from_secs(15), "no Windows folder window");
        std::thread::sleep(Duration::from_millis(5));
    };
    println!("window after {:?}", t.elapsed());
    let t = Instant::now();
    aether_rs::files::takeover::watch(h);
    while aether_rs::files::takeover::handling(h) {
        std::thread::sleep(Duration::from_millis(10));
    }
    println!("taken over in {:?}", t.elapsed());
    std::thread::sleep(Duration::from_millis(1200));
    // SAFETY: plain window query.
    assert!(!unsafe { IsWindow(Some(h)) }.as_bool(), "the Windows window is still open");
    println!("{}", show(&aether_rs::agent::actions::selection(None).unwrap()));
    // the process Windows started for the window goes away as well
    let t = Instant::now();
    while aether_rs::files::frame::process_running("explorer.exe") {
        assert!(t.elapsed() < Duration::from_secs(20), "an empty Explorer process stayed");
        std::thread::sleep(Duration::from_millis(200));
    }
    println!("no Explorer process after {:?}", t.elapsed());
}
