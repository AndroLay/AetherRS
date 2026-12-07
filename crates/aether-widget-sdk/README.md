# `aether-widget-sdk`

Zero-dependency Desktop Widget SDK for **AetherRS** — build native, ultra-lightweight Windows desktop widgets without touching Win32 or Direct2D boilerplate.

## Features

- **0 External Dependencies:** Pure Rust standard library (`std` only).
- **Declarative UI Tree (`WidgetNode`):** Compose crisp widgets with `Header`, `BigStat`, `Text`, `RingRow`, `ProgressBar`, `KeyValueList`, `ActionRow`, `Divider`, and `Spacer`. AetherRS renders them natively in Direct2D with Mica glass, wallpaper-adaptive accent colors, and Per-Monitor DPI v2.
- **High Visual Customizability (`WidgetStyle`):** Per-widget surface (`Glass`, `Tinted`, `Solid`, `Transparent`), opacity (`30–100%`), corners (`Sharp`, `Rounded`, `Soft`), scale (`70–180%`), border toggle, and optional custom `#RRGGBB` accent override.
- **Board & Layout Engine (`WidgetBoard`):** Snap-to-grid, collision-free multi-monitor auto-placement, layout lock, 1-click layout presets, and `widgets.ini` persistence.
- **Local Named Pipe IPC (`\\.\pipe\aether-widgets`):** Publish live custom widgets from Rust, Python, PowerShell, Node, or Go with single-line JSON envelopes and **0% idle CPU**.

## Quick Start (Publish a Custom Widget in 6 Lines)

```rust
use aether_widget_sdk::*;

fn main() -> std::io::Result<()> {
    let widget = WidgetSpec::new("my-status", "Server Status")
        .category(WidgetCategory::Developer)
        .size(WidgetSize::Medium)
        .node(WidgetNode::header("API Cluster", Some("ap-southeast-1"), Some("OK")))
        .node(WidgetNode::progress("Uptime", "99.98%", 99.98, true));

    aether_widget_sdk::publish(&widget)
}
```

## Wire Protocol (`\\.\pipe\aether-widgets`)

Send one UTF-8 JSON line terminated by `\n`:

```json
{"v":1,"op":"upsert","id":"weather-local","title":"Weather","category":"utility","size":"300x148","surface":"glass","nodes":[{"type":"header","title":"Jakarta","badge":"29°C"},{"type":"big_stat","value":"29°C","label":"Partly Cloudy · Humidity 68%","accent":true}]}
```

Remove a widget:

```json
{"v":1,"op":"remove","id":"weather-local"}
```
