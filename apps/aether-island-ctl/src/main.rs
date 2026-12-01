//! `aether-island-ctl`: ultra-lightweight CLI bridge for Aether Island.
//!
//! Lets developers, build scripts, Git hooks, Docker jobs, and AI agents (Codex, Claude Code,
//! Antigravity) push live activities to `\\.\pipe\aether-island` with zero background overhead.

use aether_island_sdk::{
    send_to_island, Activity, ActivityCategory, ActivityPriority, ActivityState, WireMessage,
    PIPE_NAME, PROTOCOL_VERSION,
};

fn usage() {
    println!(
        "aether-island-ctl v{} (Aether Island CLI Bridge)\n\
         Pipe: {PIPE_NAME}\n\n\
         Commands:\n\
           push    --id <ID> --app <APP> --title <TEXT> [options]\n\
                   [--subtitle <TEXT>] [--category <media|call|timer|transfer|system|privacy|gaming|developer|ai-agent|notification|custom>]\n\
                   [--priority <low|normal|high|urgent>] [--state <idle|running|thinking|waiting|paused|completed|failed>]\n\
                   [--progress <0..100>] [--ttl-ms <MS>] [--badge <TEXT>] [--link <URI>] [--dry-run]\n\
           dismiss --id <ID> [--dry-run]\n\
           clear   --app <APP> [--dry-run]\n\
           schema  Print wire protocol summary\n",
        env!("CARGO_PKG_VERSION")
    );
}

fn arg_val<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].as_str())
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn build_message(args: &[String]) -> Result<(WireMessage, bool), String> {
    let cmd = args.first().map(String::as_str).unwrap_or("");
    let dry_run = has_flag(args, "--dry-run");
    match cmd {
        "push" => {
            let id = arg_val(args, "--id").ok_or("missing required --id")?;
            let app = arg_val(args, "--app").unwrap_or("cli");
            let title = arg_val(args, "--title").ok_or("missing required --title")?;
            let mut act = Activity::new(id, app, title);
            if let Some(sub) = arg_val(args, "--subtitle") {
                act = act.subtitle(sub);
            }
            if let Some(cat) = arg_val(args, "--category") {
                act = act.category(ActivityCategory::parse(cat));
            }
            if let Some(pri) = arg_val(args, "--priority") {
                act = act.priority(ActivityPriority::parse(pri));
            }
            if let Some(st) = arg_val(args, "--state") {
                act = act.state(ActivityState::parse(st));
            }
            if let Some(p) = arg_val(args, "--progress") {
                let v: f32 = p.parse().map_err(|_| format!("invalid --progress '{p}'"))?;
                let frac = if v > 1.0 { v / 100.0 } else { v };
                act = act.progress(frac);
            }
            if let Some(ttl) = arg_val(args, "--ttl-ms") {
                let ms: u32 = ttl.parse().map_err(|_| format!("invalid --ttl-ms '{ttl}'"))?;
                if ms > 0 {
                    act = act.transient_ms(ms);
                }
            }
            if let Some(b) = arg_val(args, "--badge") {
                act = act.badge(b);
            }
            if let Some(link) = arg_val(args, "--link") {
                act = act.deep_link(link);
            }
            Ok((WireMessage::Upsert(act), dry_run))
        }
        "dismiss" => {
            let id = arg_val(args, "--id").ok_or("missing required --id")?;
            Ok((WireMessage::Dismiss { id: id.to_string() }, dry_run))
        }
        "clear" => {
            let app = arg_val(args, "--app").ok_or("missing required --app")?;
            Ok((WireMessage::ClearApp { app: app.to_string() }, dry_run))
        }
        _ => Err(format!("unknown command '{cmd}'")),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || has_flag(&args, "-h") || has_flag(&args, "--help") {
        usage();
        return;
    }
    if args[0] == "schema" {
        println!(
            "{{\"protocol\":{PROTOCOL_VERSION},\"pipe\":\"{}\",\"ops\":[\"upsert\",\"dismiss\",\"clear_app\"]}}",
            PIPE_NAME.replace('\\', "\\\\")
        );
        return;
    }

    match build_message(&args) {
        Ok((msg, dry_run)) => {
            let payload = msg.to_json_line();
            if dry_run {
                println!("{payload}");
                return;
            }
            if let Err(e) = send_to_island(&msg) {
                eprintln!("aether-island-ctl: Island listener offline ({e}); payload={payload}");
                std::process::exit(2);
            }
        }
        Err(err) => {
            eprintln!("error: {err}");
            usage();
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_push_agent_dry_run() {
        let args: Vec<String> = [
            "push", "--id", "ag-1", "--app", "codex", "--category", "ai-agent",
            "--state", "waiting", "--priority", "high", "--title", "Codex",
            "--subtitle", "Waiting for approval", "--progress", "80", "--dry-run",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (msg, dry) = build_message(&args).unwrap();
        assert!(dry);
        let json = msg.to_json_line();
        assert!(json.contains("\"category\":\"ai-agent\""));
        assert!(json.contains("\"state\":\"waiting-approval\""));
        assert!(json.contains("\"progress\":0.8000"));
    }
}
