//! Headless `--agent-rpc` handlers served by `aethersettings.exe`.

use aether_shell_core::links::agent_json::Json;

pub type Outcome = Result<Json, String>;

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
fn matches_filter(find: &str, texts: &[&str]) -> bool {
    let f = find.trim().to_lowercase();
    f.is_empty() || texts.iter().any(|t| t.to_lowercase().contains(&f))
}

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
            aether_shell_core::places::Place::from_setting(&v).map_or(v, |p| p.name).into()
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
            "auto" | "automatic" => Ok(aether_shell_core::places::AUTO.to_string()),
            "" | "off" | "none" if *off => Ok(String::new()),
            _ => {
                let all = aether_shell_core::places::Places::load().ok_or("The list of places is missing. Install AetherRS again")?;
                all.search(v, &aether_shell_core::places::country(), 1)
                    .first()
                    .map(|p| p.to_setting())
                    .ok_or_else(|| format!("No place called '{value}' was found"))
            }
        },
        Kind::Slider { min, max, .. } => {
            v.parse::<i32>().ok().filter(|n| (*min..=*max).contains(n)).map(|n| n.to_string()).ok_or_else(bad)
        }
        _ => Err(bad()),
    }
}

pub fn settings_local(find: &str) -> Outcome {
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

pub fn change_setting_local(name: &str, value: &str) -> Outcome {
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
    Ok(Json::obj([
        ("name", name.trim().into()),
        ("before", before),
        ("now", current(&st, it)),
        ("applied", live.into()),
    ]))
}

/// Served by `aethersettings.exe`.
pub fn handle_settings(op: &str, q: &Json) -> Outcome {
    match op {
        "settings.find" => settings_local(text(q, "find").unwrap_or("")),
        "settings.change" => change_setting_local(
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
        "guide.markdown" => Ok(aether_shell_core::guide::markdown().into()),
        _ if op.starts_with("tools.") => windows_tools(op, q),
        _ => Err(format!("unknown settings RPC op '{op}'")),
    }
}

/// What Windows knows about this PC, read only.
fn windows_tools(op: &str, q: &Json) -> Outcome {
    match op {
        "tools.drives" => {
            let rows = crate::aether_settings::windows_data::list_volumes()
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
            let rows = crate::aether_settings::windows_data::list_services()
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
            let rows = crate::aether_settings::windows_data::list_events(log, 400)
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
            let rows = crate::aether_settings::windows_data::list_devices()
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
        _ => Err(format!("unknown tools RPC op '{op}'")),
    }
}
