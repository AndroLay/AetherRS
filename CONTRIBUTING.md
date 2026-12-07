# Contributing to AetherRS

Thank you for helping build **AetherRS** — a free, open-source, lightweight Windows desktop ecosystem written in native Rust!

Whether you want to fix a small UI bug, improve a single app (*Photos*, *Task Manager*, *Search*, *Files*), or build a new plugin for **Aether Island**, you are very welcome here.

---

## Prerequisites (Windows 10/11 x64)

- **Rust toolchain** (`rustup` — GNU target `x86_64-pc-windows-gnu` or MSVC, matching `Cargo.toml`)
- **MinGW `windres`** (e.g. `C:\msys64\ucrt64\bin` on `PATH`, or set `WINDRES` env var) for embedding app manifests & icons

---

## Fast Development Workflow (Build Only What You Touch!)

Because AetherRS is organized as a **Modular Monorepo (Cargo Workspace)**, you do **not** need to compile all 21 binaries to work on one feature:

```powershell
# Run all unit & logic tests across the entire workspace (fast!)
cargo test --workspace

# Build & run just one app
cargo run --bin aetherphotos
cargo run --bin aethertaskmgr
cargo run --bin aethersearch
cargo run --bin aethersettings

# Work on the Aether Island SDK or CLI bridge in <2 seconds
cargo test -p aether-island-sdk
cargo run -p aether-island-ctl -- push --id demo --app cargo --category developer --title "Build OK" --dry-run

# Package a single app as a standalone portable zip
.\scripts\build-module.ps1 -List
.\scripts\build-module.ps1 -Module photos
```

---

## Building a Aether Island Plugin in 5 Minutes

You do **not** need to modify `aethershell` to integrate a tool (Git, Docker, CI/CD, browser downloader, or AI agent) with Aether Island:

1. **From Rust:** Depend on `crates/aether-island-sdk` and send an `Activity` via `send_to_island(&WireMessage::Upsert(activity))`.
2. **From any language / shell script:** Call `aether-island-ctl push ...` or write one JSON line to `\\.\pipe\aether-island`.

See [docs/ISLAND_BLUEPRINT.md](docs/ISLAND_BLUEPRINT.md) for the full wire schema and design principles.

---

## Engineering & PR Standards

1. **Stay Lightweight:** No Electron, WebView2, or heavy runtime dependencies in core apps. Keep idle CPU near 0% and memory strictly bounded.
2. **Event-Driven over Polling:** Prefer Win32/WinRT callbacks, `WM_TIMECHANGE`, `WM_SETTINGCHANGE`, and one-shot timers over tight polling loops.
3. **Harmonious Native UI:** Use `aether_rs::app_frame::adaptive_accent` + `contrast_on_accent` (and `aether_core` primitives) so every app adapts automatically to the user's wallpaper/Windows accent color in both dark and light themes.
4. **Universal & Accessible:** Respect user Windows locale/region/timezone settings (`GetDateFormatEx`, `GetLocaleInfoEx`, `GetDynamicTimeZoneInformation`) and Per-Monitor DPI v2.
5. **Verify Before Opening a PR:**
   - Run `cargo test --workspace`
   - Run `cargo check --workspace --bins`
   - Keep commits clean, focused, and clearly scoped to one module or improvement.
