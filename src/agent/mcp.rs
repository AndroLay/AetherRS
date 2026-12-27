//! MCP server over standard input and output: one JSON-RPC message per line. Started by the agent itself
//! (`aether mcp`) and gone when the agent closes it.

use crate::agent::actions::{self, Outcome, Place};
use crate::agent::apps::{self, Risk};
use crate::agent::json::Json;
use std::io::{BufRead, Write};

/// Protocol versions this server speaks, newest first.
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

const ABOUT: &str = "AetherRS is the desktop on this PC (it replaces Windows Explorer). These tools are native and quick: \
prefer them over screenshots, UI automation or shell scripts for the desktop and its apps. When the user says 'this folder' or \
'these files', call get_selection. Windows you open are visible to the user.";

/// Tools are few on purpose: an agent pays for the whole list in every session. Everything the apps can do sits
/// behind three of them, split by risk so the user can allow reading without allowing the rest.
struct Tool {
    name: &'static str,
    about: &'static str,
    /// (name, type, about, required). Types: string, integer, strings, object.
    args: &'static [(&'static str, &'static str, &'static str, bool)],
    /// Set for the tools that run actions of the apps.
    apps: Option<Risk>,
    reads: bool,
}

const WINDOW: (&str, &str, &str, bool) = ("window", "integer", "Window number from list_windows. Default: the window used last.", false);

const ACTION: (&str, &str, &str, bool) = ("action", "string", "Name from the list.", true);
const ARGS: (&str, &str, &str, bool) = ("args", "object", "Its values by name.", false);

const TOOLS: &[Tool] = &[
    Tool {
        name: "open_folder",
        about: "Show a folder in File Explorer; a file is shown selected in its folder.",
        args: &[
            ("path", "string", "", true),
            ("where", "string", "auto (default: reuse a tab, else a new window), window or tab", false),
            ("window", "integer", "", false),
        ],
        apps: None,
        reads: false,
    },
    Tool {
        name: "reveal_files",
        about: "Open the folder of these files with the files selected.",
        args: &[("paths", "strings", "", true)],
        apps: None,
        reads: false,
    },
    Tool {
        name: "list_windows",
        about: "File Explorer windows: number, tabs, folder, selected files.",
        args: &[],
        apps: None,
        reads: true,
    },
    Tool {
        name: "get_selection",
        about: "Folder and files the user selected in File Explorer.",
        args: &[WINDOW],
        apps: None,
        reads: true,
    },
    Tool { name: "app_read", about: "Read from the desktop's apps. ? = optional.", args: &[ACTION, ARGS], apps: Some(Risk::Read), reads: true },
    Tool { name: "app_do", about: "Act in the desktop's apps. ? = optional.", args: &[ACTION, ARGS], apps: Some(Risk::Change), reads: false },
    Tool { name: "app_remove", about: "Remove files (they can be restored) or end a program.", args: &[ACTION, ARGS], apps: Some(Risk::Remove), reads: false },
];

/// Description with the list of actions.
fn about(t: &Tool) -> String {
    let mut out = t.about.to_string();
    if let Some(risk) = t.apps {
        for a in apps::ACTIONS.iter().filter(|a| a.risk == risk) {
            out += &format!("\n{}{}{}", apps::signature(a), if a.about.is_empty() { "" } else { ": " }, a.about);
        }
    }
    out
}

fn schema(t: &Tool) -> Json {
    let props = t
        .args
        .iter()
        .map(|(n, ty, about, _)| {
            let mut v = Vec::new();
            if !about.is_empty() {
                v.push(("description".to_string(), Json::from(*about)));
            }
            if *ty == "strings" {
                v.push(("type".into(), "array".into()));
                v.push(("items".into(), Json::obj([("type", "string".into())])));
            } else {
                v.push(("type".into(), (*ty).into()));
            }
            (n.to_string(), Json::Obj(v))
        })
        .collect();
    let need: Vec<&str> = t.args.iter().filter(|a| a.3).map(|a| a.0).collect();
    Json::obj([
        ("name", t.name.into()),
        ("description", about(t).into()),
        ("inputSchema", Json::obj([("type", "object".into()), ("properties", Json::Obj(props)), ("required", Json::strings(&need))])),
        (
            "annotations",
            Json::obj([
                ("readOnlyHint", t.reads.into()),
                ("destructiveHint", (t.apps == Some(Risk::Remove)).into()),
                ("openWorldHint", false.into()),
            ]),
        ),
    ])
}

/// Security deny-list for `settings.change` invoked through MCP (`aether mcp`).
/// Protects against indirect prompt injection silently toggling shell mode, security, or add-on policies.
pub fn is_mcp_setting_blocked(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    matches!(
        low.as_str(),
        "shell.shell_mode" | "shell.winkey" | "shell.uwphost" | "shell.safe_mode"
    ) || low.starts_with("addons.")
        || low.starts_with("apps.")
        || low.starts_with("winwidgets.")
        || low.starts_with("wincomp.")
        || low.starts_with("updates.")
}

fn call(name: &str, a: &Json) -> Outcome {
    let tool = TOOLS.iter().find(|t| t.name == name).ok_or_else(|| format!("There is no tool '{name}'"))?;
    for (n, ty, _, need) in tool.args {
        let v = a.get(n);
        let ok = match *ty {
            _ if v.is_null() => !need,
            "string" => v.str().is_some(),
            "integer" => v.int().is_some(),
            "object" => matches!(v, Json::Obj(_)),
            _ => !v.arr().is_empty() && v.arr().iter().all(|x| x.str().is_some()),
        };
        if !ok {
            return Err(format!("'{n}' must be {}", match *ty {
                "strings" => "a list of texts",
                "object" => "an object",
                t => t,
            }));
        }
    }
    if let Some(risk) = tool.apps {
        let action = a.get("action").str().unwrap_or("");
        // an action behind another tool: the user may have allowed only this one
        if let Some(x) = apps::find(action).filter(|x| x.risk != risk) {
            let right = TOOLS.iter().find(|t| t.apps == Some(x.risk)).map(|t| t.name).unwrap_or("");
            return Err(format!("{action} belongs to the tool {right}"));
        }
        let none = Json::obj([]);
        let args = if a.get("args").is_null() { &none } else { a.get("args") };
        if action == "settings.change" {
            let key = args.get("name").str().unwrap_or("");
            if is_mcp_setting_blocked(key) {
                return Err(format!("Changing '{key}' is blocked via MCP for safety; change it in AetherRS Settings or `aether set`."));
            }
        }
        return apps::perform(action, args);
    }
    let s = |k: &str| a.get(k).str().unwrap_or("");
    let n = |k: &str| a.get(k).int();
    let list = |k: &str| a.get(k).arr().iter().filter_map(|x| x.str().map(str::to_string)).collect::<Vec<_>>();
    match name {
        "open_folder" => actions::open_folder(s("path"), Place::parse(s("where"))?, n("window")),
        "reveal_files" => actions::reveal(&list("paths")),
        "list_windows" => actions::windows(),
        "get_selection" => actions::selection(n("window")),
        _ => Err(format!("There is no tool '{name}'")),
    }
}

/// Answer to one message; `None` for notifications.
pub fn respond(line: &str) -> Option<Json> {
    let fail = |id: Json, code: i64, text: String| {
        Json::obj([
            ("jsonrpc", "2.0".into()),
            ("id", id),
            ("error", Json::obj([("code", code.into()), ("message", text.into())])),
        ])
    };
    let q = match Json::parse(line) {
        Ok(q) => q,
        Err(e) => return Some(fail(Json::Null, -32700, e)),
    };
    let id = q.get("id").clone();
    let Some(method) = q.get("method").str() else {
        // an answer to a request; this server sends none
        return (!matches!(q, Json::Obj(_))).then(|| fail(Json::Null, -32600, "Not a request".to_string()));
    };
    if id.is_null() {
        return None;
    }
    let p = q.get("params");
    let result = match method {
        "initialize" => {
            let want = p.get("protocolVersion").str().unwrap_or("");
            let v = VERSIONS.iter().find(|v| **v == want).unwrap_or(&VERSIONS[0]);
            Json::obj([
                ("protocolVersion", (*v).into()),
                ("capabilities", Json::obj([("tools", Json::obj([]))])),
                (
                    "serverInfo",
                    Json::obj([("name", "aether".into()), ("title", "AetherRS".into()), ("version", env!("CARGO_PKG_VERSION").into())]),
                ),
                ("instructions", ABOUT.into()),
            ])
        }
        "ping" => Json::obj([]),
        "tools/list" => Json::obj([("tools", Json::Arr(TOOLS.iter().map(schema).collect()))]),
        "tools/call" => {
            let none = Json::obj([]);
            let a = if p.get("arguments").is_null() { &none } else { p.get("arguments") };
            let (text, bad) = match call(p.get("name").str().unwrap_or(""), a) {
                Ok(v) => (apps::compact(&v), false),
                Err(e) => (e, true),
            };
            Json::obj([
                ("content", Json::Arr(vec![Json::obj([("type", "text".into()), ("text", text.into())])])),
                ("isError", bad.into()),
            ])
        }
        _ => return Some(fail(id, -32601, format!("Unknown method '{method}'"))),
    };
    Some(Json::obj([("jsonrpc", "2.0".into()), ("id", id), ("result", result)]))
}

/// Serve until the agent closes standard input.
pub fn serve() -> i32 {
    let mut input = std::io::stdin().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return 0,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_start_matches('\u{FEFF}').trim();
        if text.is_empty() {
            continue;
        }
        if let Some(r) = respond(text) {
            let mut out = std::io::stdout().lock();
            if writeln!(out, "{r}").and_then(|_| out.flush()).is_err() {
                return 0;
            }
        }
    }
}
