# AetherRS Modular Monorepo Architecture

AetherRS is designed as a **free, community-driven Windows desktop ecosystem** built in native Rust (Win32, Direct2D/DirectWrite, WinRT) with strict performance discipline: **low RAM, near-zero idle CPU, zero Electron/WebView2 bloat, and instant startup**.

Users can install **individual apps standalone** (for example only *AetherRS Photos*, *AetherRS Task Manager*, *AetherRS Search*, or *Aether Island*) or install the **complete AetherRS Suite** via `AetherRS-Setup.exe`.

---

## Why a Modular Monorepo (Cargo Workspace)?

- **Single source of truth for design & IPC:** Adaptive wallpaper/system accent colors, Per-Monitor DPI scaling, Direct2D rendering helpers, and Named Pipe IPC stay 100% consistent across every module without multi-repo version drift.
- **Fast contributor onboarding:** Clone once, build or test a single crate or binary (`cargo build -p aether-island-ctl`, `cargo build --bin aetherphotos`), and open one clean PR.
- **Standalone downloads for end users:** `scripts/build-module.ps1` packages any app independently as a portable `.zip` with `SHA256SUMS.txt`, while `scripts/pack-installer.ps1` bundles the full suite into `AetherRS-Setup.exe`.

---

## Workspace Layout

```text
aether-rs/
├── Cargo.toml                     # Cargo Workspace root (shared metadata & members)
├── crates/
│   ├── aether-island-sdk/         # Zero-dependency Aether Island Activity Engine & Named Pipe SDK
│   ├── aether-theme/              # Zero-dependency wallpaper accent extractor & contrast harmonizer
│   ├── aether-tz/                 # Zero-dependency universal Windows time-zone & clock formatter
│   └── aether-ical/               # Zero-dependency RFC 5545 iCalendar (.ics) parser for calendar sync
├── apps/
│   └── aether-island-ctl/         # Standalone CLI bridge for Git, Cargo, Docker & AI agents
├── src/                           # Core shell + 21 native Windows binaries (crate `aether-rs`)
│   ├── app_frame.rs               # Shared chrome, wallpaper-adaptive accent & window state
│   ├── ui_logic.rs                # Pure UI & universal global clock/timezone logic
│   ├── shell/                     # Taskbar, Dock, Start, Widgets, Notch (Aether Island core)
│   ├── aether_settings/           # Unified Settings hub
│   ├── files/                     # Multi-tab File Manager + ConPTY terminal
│   ├── taskmgr/                   # Native Task Manager (CPU/GPU/RAM/Services/Startup)
│   ├── photos/                    # Low-RAM Direct2D Photo Viewer
│   ├── fastsearch/                # Instant file search with category filters
│   └── ...                        # Media, Cleanup, Notepad, Calc, Clock, Snip, Paint, VolMixer, Admin, Camera
├── tests/                         # Logic & parity test suite
├── scripts/
│   ├── build-module.ps1           # Build & package any standalone app or all modules
│   ├── pack-installer.ps1         # Bundle full suite into AetherRS-Setup.exe
│   ├── gen-icons.ps1              # Regenerate embedded Win32 icons
│   └── smoke-test.ps1             # Non-destructive runtime smoke tests
├── docs/
│   ├── ARCHITECTURE.md            # This document
│   ├── ISLAND_BLUEPRINT.md        # Aether Island for Windows specification & roadmap
│   └── HANDOFF.md                 # Engineering notes & verified baselines
├── .github/
│   ├── CODEOWNERS                 # Module ownership for community maintainers
│   └── workflows/ci.yml           # Automated Windows CI (workspace tests & build checks)
└── CONTRIBUTING.md                # Contributor guide & performance rules
```

---

## Module Dependency Boundaries

```mermaid
flowchart TD
    SDK["crates/aether-island-sdk (0 deps)"]
    CTL["apps/aether-island-ctl (CLI bridge)"]
    CORE["w12::app_frame + wide + reg + ui_logic"]
    SHELL["aethershell (Taskbar, Dock, Start, Notch/Island)"]
    APPS["Standalone Apps (Files, TaskMgr, Photos, Search, Clock, ...)"]
    PLUGINS["3rd-Party Plugins (Git, Docker, Codex, Claude, Browser)"]

    CTL --> SDK
    SHELL --> SDK
    SHELL --> CORE
    APPS --> CORE
    APPS -. "Named Pipe \\\\.\\pipe\\aether-island" .-> SHELL
    PLUGINS -. "Named Pipe / aether-island-ctl" .-> SHELL
```

---

## Evolution Roadmap (Incremental, Zero-Regression)

1. **Stage 1 (Done):** Cargo Workspace root + `crates/aether-island-sdk` + `apps/aether-island-ctl` + standalone modular packaging (`scripts/build-module.ps1`) + CI & contributor governance.
2. **Stage 2 (Next):** Extract shared Win32/D2D primitives (`app_frame`, `wide`, `reg`, `canvas`) into `crates/aether-core` so new community apps can live directly under `apps/<new-app>/` without compiling `aethershell`.
3. **Stage 3 (Standalone Island):** Extract `src/shell/notch.rs` into `apps/aether-island` (`aetherisland.exe`) so Windows 11/10 users can run Aether Island **with or without** replacing the Windows taskbar, powered by `aether-island-sdk`.
4. **Stage 4 (Modular Installer & Plugin Registry):** Extend `aethersetup.exe` with per-module checkboxes and open a community repository for third-party Island plugins.

---

## Non-Negotiable Engineering Rules

1. **Native First:** Use Win32 / Direct2D / DirectWrite / WinRT APIs directly. Do not introduce Electron, Chromium, or WebView2 into core modules.
2. **Event-Driven & Idle-Quiet:** Background processes must approach **0% CPU when idle** and trim working sets gently when minimized/hidden.
3. **Graceful Degradation:** Optional hardware sensors or app integrations must degrade cleanly when unavailable — never fabricate fake metrics or crash.
4. **Adaptive & Accessible UI:** Every module inherits AetherRS adaptive wallpaper/system accent colors (`app_frame::adaptive_accent` + `contrast_on_accent`) and Per-Monitor DPI v2 scaling.
5. **Privacy-First:** Notifications, search indices, clipboard history, and Island activities remain 100% local by default.
