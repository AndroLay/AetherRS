//! What AI agents and scripts can ask of Notepad (crate::agent).

use aether_shell_core::links::agent_json::Json;
use crate::notepad::app::{App, Tab};

impl App {
    /// `read` the open text with the selection, also when it isn't saved, `insert` at the cursor (Ctrl+Z undoes
    /// it), or `goto` a line.
    pub fn agent(&mut self, q: &Json) -> Result<Json, String> {
        match q.get("cmd").str().unwrap_or("") {
            "read" => {
                let i = q.get("tab").int().unwrap_or(self.active as i64);
                let d = usize::try_from(i).ok().and_then(|i| self.doc_at(i)).ok_or_else(|| format!("There is no tab {i}"))?;
                let text = d.buf.text();
                let from = q.get("start").int().unwrap_or(0).max(0) as usize;
                let max = q.get("max").int().unwrap_or(4000).clamp(1, 200_000) as usize;
                let part: String = text.chars().skip(from).take(max).collect();
                let tabs = self.tabs.iter().enumerate().map(|(n, Tab::Doc(t))| {
                    Json::obj([
                        ("tab", (n as i64).into()),
                        ("file", t.file().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled".into()).into()),
                        ("unsaved", t.dirty().into()),
                        ("active", (n == self.active).into()),
                    ])
                });
                Ok(Json::obj([
                    ("tabs", Json::Arr(tabs.collect())),
                    ("length", (text.chars().count() as i64).into()),
                    ("selection", d.buf.sel_text().into()),
                    ("text", part.into()),
                ]))
            }
            "insert" => {
                let t = q.get("text").str().ok_or("Text is needed")?.replace("\r\n", "\n").replace('\r', "\n");
                if t.contains('\0') {
                    return Err("The text has a zero character".to_string());
                }
                self.apply(|b| b.insert(&t, false));
                let file = self.doc().map(|d| d.title()).unwrap_or_default();
                Ok(Json::obj([("inserted", (t.chars().count() as i64).into()), ("file", file.into())]))
            }
            "goto" => {
                let line = q.get("line").int().unwrap_or(1).max(1) as usize;
                Ok(Json::obj([("line", (self.goto_line(line) as i64).into())]))
            }
            other => Err(format!("Unknown request '{other}'")),
        }
    }
}
