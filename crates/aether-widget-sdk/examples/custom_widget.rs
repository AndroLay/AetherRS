//! Example: publish a custom live desktop widget to AetherRS over `\\.\pipe\aether-widgets`.
//!
//! Run with `--dry-run` to preview the JSON envelope without connecting to the shell:
//! `cargo run -p aether-widget-sdk --example custom_widget -- --dry-run`

use aether_widget_sdk::{
    ActionItem, RingMetric, WidgetCategory, WidgetCorners, WidgetEnvelope, WidgetNode, WidgetSize,
    WidgetSpec, WidgetStyle, WidgetSurface,
};

fn main() {
    let dry_run = std::env::args().any(|a| a == "--dry-run");
    let remove = std::env::args().any(|a| a == "--remove");

    if remove {
        let env = WidgetEnvelope::Remove { id: "demo-dev-pulse".into() };
        if dry_run {
            println!("{}", env.to_json_line());
            return;
        }
        if let Err(e) = aether_widget_sdk::remove("demo-dev-pulse") {
            eprintln!("Failed to remove widget (is aethershell running with widgets enabled?): {e}");
        }
        return;
    }

    let spec = WidgetSpec::new("demo-dev-pulse", "Dev Pulse")
        .category(WidgetCategory::Developer)
        .size(WidgetSize::Medium)
        .style(WidgetStyle {
            surface: WidgetSurface::Tinted,
            opacity: 95,
            corners: WidgetCorners::Rounded,
            accent_rgb: None,
            border: true,
            ..WidgetStyle::default()
        })
        .node(WidgetNode::header("Dev Pulse", Some("AetherRS workspace"), Some("LIVE")))
        .node(WidgetNode::RingRow {
            items: vec![
                RingMetric { label: "Tests".into(), value_text: "100%".into(), percent: 100.0, accent: true },
                RingMetric { label: "Build".into(), value_text: "78%".into(), percent: 78.0, accent: true },
                RingMetric { label: "Cache".into(), value_text: "92%".into(), percent: 92.0, accent: false },
            ],
        })
        .node(WidgetNode::ActionRow {
            vertical: false,
            items: vec![ActionItem {
                action_id: "open:https://github.com/AndroLay/AetherRS".into(),
                label: "Open Repo".into(),
                subtitle: None,
                accent: true,
            }],
        });

    if dry_run {
        println!("{}", WidgetEnvelope::Upsert(spec).to_json_line());
    } else if let Err(e) = aether_widget_sdk::publish(&spec) {
        eprintln!("Failed to publish widget (is aethershell running with widgets enabled?): {e}");
    } else {
        println!("Published 'demo-dev-pulse' to AetherRS desktop!");
    }
}
