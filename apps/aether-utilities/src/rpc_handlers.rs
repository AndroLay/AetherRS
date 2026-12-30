//! Headless `--agent-rpc` handlers served directly by `aethertaskmgr.exe`, `aethercleanup.exe`,
//! and `aethersearch.exe` without pulling in `aether-cli` or any other cluster.

use aether_core::few::SortFew;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use aether_shell_core::links::agent_json::Json;

pub type Outcome = Result<Json, String>;

fn text<'a>(q: &'a Json, k: &str) -> Option<&'a str> {
    q.get(k).str().filter(|s| !s.is_empty())
}

fn int(q: &Json, k: &str) -> Option<i64> {
    q.get(k).int()
}

fn limit(q: &Json, default: usize) -> usize {
    int(q, "limit")
        .and_then(|n| usize::try_from(n).ok())
        .map(|n| n.clamp(1, 200))
        .unwrap_or(default)
}

fn size(b: u64) -> Json {
    aether_core::fmt::fmt_bytes(b).into()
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

/// Served by `aethertaskmgr.exe`.
pub fn handle_taskmgr(op: &str, q: &Json) -> Outcome {
    let sample = || {
        let mut m = crate::taskmgr::model::Model::new();
        m.sample_for(false);
        std::thread::sleep(Duration::from_millis(400));
        m.sample_for(false);
        m
    };
    let row = |p: &crate::taskmgr::model::Proc| {
        Json::obj([
            ("pid", (p.pid as i64).into()),
            ("name", p.name.as_str().into()),
            ("cpu", Json::Num((p.cpu * 10.0).round() / 10.0)),
            ("memory", size(p.mem)),
            ("window", p.title.as_deref().unwrap_or("").into()),
        ])
    };
    match op {
        "taskmanager.top" => {
            let m = sample();
            let mut v: Vec<_> = m.procs.iter().filter(|p| p.pid > 4).collect();
            match text(q, "by").unwrap_or("cpu") {
                "cpu" => v.sort_few_by(|a, b| b.cpu.total_cmp(&a.cpu)),
                "memory" => v.sort_few_by_key(|p| std::cmp::Reverse(p.mem)),
                x => return Err(format!("'{x}' is not cpu or memory")),
            }
            Ok(Json::obj([
                ("cpu", format!("{:.0}%", m.cpu).into()),
                ("processes", Json::Arr(v.into_iter().take(limit(q, 10)).map(row).collect())),
            ]))
        }
        "taskmanager.find" => {
            let f = text(q, "name").unwrap_or("").to_lowercase();
            let m = sample();
            Ok(Json::Arr(
                m.procs
                    .iter()
                    .filter(|p| p.name.to_lowercase().contains(&f))
                    .take(50)
                    .map(row)
                    .collect(),
            ))
        }
        "taskmanager.end" => {
            let pid = int(q, "pid")
                .and_then(|p| u32::try_from(p).ok())
                .filter(|p| *p > 4)
                .ok_or("That is not a program")?;
            let path = aether_core::proc::program_path(pid)
                .ok_or_else(|| format!("There is no program {pid} that can be ended"))?;
            let low = path.to_lowercase();
            let windir = std::env::var("SystemRoot")
                .unwrap_or_else(|_| r"C:\Windows".into())
                .to_lowercase();
            if low.starts_with(&windir) {
                return Err(format!("{path} belongs to Windows"));
            }
            if ["aethershell.exe", "aetherboot.exe", "aetherguard.exe"]
                .iter()
                .any(|n| low.ends_with(n))
            {
                return Err(format!("{path} is the desktop itself"));
            }
            crate::taskmgr::actions::terminate(pid)?;
            Ok(Json::obj([("ended", path.into())]))
        }
        _ => Err(format!("unknown taskmgr RPC op '{op}'")),
    }
}

/// Served by `aethercleanup.exe`.
pub fn handle_cleanup(op: &str, q: &Json) -> Outcome {
    match op {
        "cleanup.scan" => {
            let root = match text(q, "drive") {
                Some(d) => format!(
                    "{}:\\",
                    d.trim()
                        .chars()
                        .next()
                        .filter(char::is_ascii_alphabetic)
                        .ok_or("Give a drive such as C")?
                        .to_ascii_uppercase()
                ),
                None => std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\",
            };
            let cats = aether_shell_core::files::cleanup_scan::scan_categories(&root, None);
            let total: u64 = cats.iter().map(|c| c.bytes).sum();
            let rows = cats
                .iter()
                .filter(|c| c.bytes > 0)
                .map(|c| {
                    Json::obj([
                        ("what", c.name.into()),
                        ("size", size(c.bytes)),
                        ("files", (c.files as i64).into()),
                    ])
                })
                .collect();
            Ok(Json::obj([("could_be_freed", size(total)), ("parts", Json::Arr(rows))]))
        }
        _ => Err(format!("unknown cleanup RPC op '{op}'")),
    }
}

/// Served by `aethersearch.exe`.
pub fn handle_search(op: &str, q: &Json) -> Outcome {
    match op {
        "search.find" => {
            let query = text(q, "query").unwrap_or("").trim();
            if query.is_empty() {
                return Err("Words to look for are needed".to_string());
            }
            let n = limit(q, 25);
            let folder = text(q, "folder").map(existing).transpose()?;
            if let Some(out) = search_index_local(query, folder.as_deref(), n) {
                return Ok(out);
            }
            let whole = folder.is_none();
            let roots = folder.map_or_else(aether_index::live::pc_roots, |f| vec![f]);
            let r = aether_index::live::find_live(roots, query, n, Duration::from_secs(6), whole, &|| false);
            let rows = r
                .hits
                .into_iter()
                .map(|(p, dir, s)| Json::obj([("path", p.into()), ("size", if dir { "folder".into() } else { size(s) })]))
                .collect();
            let mut out = vec![
                ("matches".to_string(), Json::from(r.total as i64)),
                ("files".to_string(), Json::Arr(rows)),
            ];
            if !r.complete {
                out.insert(1, ("note".into(), "Time ran out; name a folder to search all of it".into()));
            } else if r.skipped {
                out.insert(1, ("note".into(), "Caches and build folders were left out; name a folder to include them".into()));
            }
            Ok(Json::Obj(out))
        }
        _ => Err(format!("unknown search RPC op '{op}'")),
    }
}

fn search_index_local(query: &str, folder: Option<&Path>, n: usize) -> Option<Json> {
    use aether_index::pcindex::{self, Ask};
    use aether_index::search::Query;
    let Some(index) = pcindex::current(false, false) else {
        pcindex::build_aside();
        return None;
    };
    let under = match folder {
        Some(f) => vec![index.dir_of(f).filter(|&d| !index.is_closed(d))?],
        None => Vec::new(),
    };
    let query = Query::parse(query);
    let found = index.find(&Ask { under: &under, ..Ask::new(&query, n, Instant::now() + Duration::from_secs(5)) });
    if found.total == 0 && folder.is_some() {
        return None;
    }
    let rows = found
        .items
        .iter()
        .map(|&it| {
            let p = index.path(it);
            let now = std::fs::symlink_metadata(&p).map_or(index.size(it), |m| m.len());
            let is_dir = it.file == pcindex::NONE;
            Json::obj([
                ("path", p.to_string_lossy().into_owned().into()),
                ("size", if is_dir { "folder".into() } else { size(now) }),
            ])
        })
        .collect();
    let mut out = vec![
        ("matches".to_string(), Json::from(found.total as i64)),
        ("files".to_string(), Json::Arr(rows)),
    ];
    if !found.complete {
        out.insert(1, ("note".into(), "Time ran out; name a folder to search all of it".into()));
    } else if index.is_full() {
        out.insert(1, ("note".into(), "This PC has more than 4 million files; the rest is not in the index. Name a folder to search it".into()));
    } else if found.total == 0 {
        out.insert(1, ("note".into(), "Caches, package stores and the Windows folder are left out; name a folder to search them".into()));
    }
    Some(Json::Obj(out))
}
