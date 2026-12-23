<div align="center">
  <img src="assets/logo/aetherrs-256.png" width="112" alt="AetherRS logo" />
  <h1>AetherRS</h1>
  <p>
    <strong>The ultra-lightweight, modular Windows desktop ecosystem — written in 100% native Rust.</strong>
  </p>
  <p>
    Native Win32 &amp; Direct2D desktop shell, floating <strong>Aether Island</strong> activity hub, wallpaper-adaptive UI,<br />
    and 16 standalone system apps — with <strong>zero Electron, WebView2, or .NET overhead</strong>.
  </p>

  <p>
    <a href=".github/workflows/ci.yml"><img src="https://img.shields.io/badge/CI-Windows%20x64%20Workspace-2563EB?style=flat-square&amp;logo=githubactions&amp;logoColor=white" alt="CI" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-16A34A?style=flat-square" alt="Apache-2.0 License" /></a>
    <img src="https://img.shields.io/badge/Rust-2021%20Native-DEA584?style=flat-square&amp;logo=rust&amp;logoColor=white" alt="Rust 2021" />
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D4?style=flat-square" alt="Windows 10/11 x64" />
    <img src="https://img.shields.io/badge/24%20Binaries-14.49%20MB%20Total-7C3AED?style=flat-square" alt="24 Binaries 14.49 MB Total" />
    <img src="https://img.shields.io/badge/Setup-14.50%20MB%20No%20UAC-0F766E?style=flat-square" alt="Setup 14.50 MB No UAC" />
    <img src="https://img.shields.io/badge/Tests-105%2F105%20Passing-15803D?style=flat-square" alt="105/105 Tests Passing" />
  </p>

  <p>
    <a href="#highlights">Highlights</a> ·
    <a href="#screenshots">Screenshots</a> ·
    <a href="#performance">Performance</a> ·
    <a href="#modular-downloads--apps">Modular Apps</a> ·
    <a href="#aether-island-sdk">Aether Island SDK</a> ·
    <a href="#quick-start">Quick Start</a> ·
    <a href="docs/ARCHITECTURE.md">Architecture</a> ·
    <a href="CONTRIBUTING.md">Contributing</a>
  </p>
</div>

---

> **Install just one app or the complete desktop suite.**
> Every AetherRS executable is compiled natively in Rust with Direct2D/DirectWrite/WinRT, works **Side by Side** with stock Windows or in **AetherRS only** mode (maximum RAM savings), installs per-user with **no UAC required**, and reverts cleanly down to the last `HKCU` key.

---

## Highlights

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>⚡ Native Speed, ~2.5 MB Idle</h3>
      <p>Apps launch in <strong>42–53 ms</strong> and automatically release offscreen buffers when minimized (~2.3–2.6 MB Working Set). All <strong>24 release binaries total just 14.41 MB</strong>.</p>
    </td>
    <td width="50%" valign="top">
      <h3>🎨 Wallpaper-Adaptive Accent</h3>
      <p>Automatically extracts your desktop wallpaper's dominant chromatic color (blue, red, purple, etc.) at <strong>0% idle CPU</strong> and harmonizes every AetherRS window &amp; <code>[ On | Off ]</code> control live.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🌍 Universal Clock &amp; Instant Sync</h3>
      <p>Responds immediately to Windows time/timezone changes (<code>WM_TIMECHANGE</code> / <code>intl</code>) with collision-free global labels (<code>WIB/WITA/WIT</code>, <code>JST</code>, <code>EST/EDT</code>, <code>CET/CEST</code>, <code>UTC±H</code>) and customizable format/seconds.</p>
    </td>
    <td width="50%" valign="top">
      <h3>🧩 Modular Ecosystem (19 Packages)</h3>
      <p>Want only <em>Aether Island</em>, <em>Desktop Widgets</em>, <em>Photos</em>, <em>Task Manager</em>, <em>Fast File Search</em>, or <em>File Explorer</em>? Package and install any module independently via <code>scripts/build-module.ps1</code> or grab the 14.41 MB full installer (all 24 binaries).</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🏝️ Aether Island IPC v2 &amp; Privacy HUD</h3>
      <p>Zero-dependency Activity Engine (<code>crates/aether-island-sdk</code>), hardened Named Pipe (<code>\\.\pipe\aether-island</code>), interactive IPC v2 action buttons, event-driven Camera/Mic Privacy HUD, and 317 KB CLI bridge (<code>aether-island-ctl</code>).</p>
    </td>
    <td width="50%" valign="top">
      <h3>🛡️ Reversible &amp; Privacy-First</h3>
      <p>Zero telemetry, zero OS binary patching, automatic Explorer recovery via <code>aetherboot</code>, and 1-click return to stock Windows from Settings or <code>uninstall-aetherrs.ps1</code>.</p>
    </td>
  </tr>
</table>

---

## Screenshots

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/aether-settings-home.png" alt="AetherRS Settings — Home" /><br />
      <sub><b>AetherRS Settings — Home</b> · Unified <code>[ On | Off ]</code>, <code>AetherRS only / Side by Side</code> &amp; Smart RAM Preset</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/aether-settings-apps.png" alt="AetherRS Settings — Adaptive Accent Controls" /><br />
      <sub><b>Adaptive System/Wallpaper Accent</b> · Harmonized <code>[ On | Off ]</code> controls &amp; clean Fluent outline icons</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/aether-taskmgr-processes.png" alt="AetherRS Task Manager — Processes" /><br />
      <sub><b>Task Manager — Processes</b> · 45 ms startup, GPU column, Apps grouping &amp; 2.5 MB idle</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/aether-taskmgr-performance.png" alt="AetherRS Task Manager — Performance" /><br />
      <sub><b>Task Manager — Performance</b> · Real-time CPU, Memory, NVMe Disk, Network &amp; GPU telemetry</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/aether-photos.png" alt="AetherRS Photos — 4K Viewer" /><br />
      <sub><b>Photos</b> · Crisp 4K viewer, dark glass toolbar, interactive crop, EXIF &amp; filmstrip (2.3 MB idle)</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/aether-search.png" alt="AetherRS Fast File Search" /><br />
      <sub><b>Fast File Search</b> · Category filter pills (<code>All/Folders/Apps/Docs/Media</code>), color badges &amp; no UAC</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/aether-cleanup.png" alt="AetherRS Disk Cleanup &amp; Storage" /><br />
      <sub><b>Disk Cleanup &amp; Storage</b> · Instant per-category scan &amp; cleanup without Admin/UAC</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/aether-clock.png" alt="AetherRS Clock &amp; Focus Sessions" /><br />
      <sub><b>Clock</b> · Focus sessions, Timer, Alarms, Stopwatch &amp; World Clock</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/aether-paint.png" alt="AetherRS Paint" /><br />
      <sub><b>Paint</b> · Brushes, shapes, flood fill, eyedropper, text tool &amp; 16-color palette</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/aether-setup.png" alt="AetherRS Setup Installer" /><br />
      <sub><b>AetherRS Setup</b> · Single-file 10.12 MB per-user installer &amp; uninstaller (no UAC)</sub>
    </td>
  </tr>
</table>

---

## Performance

Measured on **Windows 11 x64** (`1920×1200 @ 150% DPI`, AMD Ryzen 7 7735HS, warm cache, standard non-elevated user session):

| Component | Binary Size | Cold/Warm Startup | Active Working Set | Active Private | Idle / Minimized WS | Handles / Threads |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| `aethershell.exe` *(Desktop Shell + Notch)* | 1,608.0 KB | — | 23.7 MB | 48.0 MB | **14.4 MB** | 937 / 27 |
| `aetherfiles.exe` *(File Explorer + ConPTY)* | 814.0 KB | — | 28.6 MB | 29.7 MB | **9.9 MB** | 824 / 18 |
| `aethertaskmgr.exe` *(Task Manager)* | 748.0 KB | **45 ms** | 45.4 MB | 18.6 MB | **2.5 MB** | 559 / 13 |
| `aethersettings.exe` *(Control Center)* | 587.5 KB | **43 ms** | 34.3 MB | 13.1 MB | **2.3 MB** | 346 / 10 |
| `aetherphotos.exe` *(4K 3840×2400 JPEG)* | 563.0 KB | **42 ms** | 61.2 MB | 38.0 MB | **2.3 MB** | 397 / 27 |
| `aethercleanup.exe` *(Disk Cleanup)* | 471.5 KB | **44 ms** | 27.7 MB | 5.5 MB | **2.5 MB** | 369 / 11 |
| `aethersearch.exe` *(59k indexed files)* | 448.0 KB | **47 ms** | 31.7 MB | 10.4 MB | **2.6 MB** | 351 / 11 |
| `AetherRS-Setup.exe` *(19 bundled bins)* | 10.12 MB | **53 ms** | 25.5 MB | 4.8 MB | 25.5 MB | 338 / 11 |

> Minimized AetherRS apps release offscreen surfaces and trim working sets down to **~2.3–2.6 MB**, keeping total idle memory usage across the core shell and utilities under **35 MB** (vs. **~339 MB Working Set / ~248 MB Private / 6,497 Handles** for stock Windows 11 `explorer.exe` alone).

---

## Modular Downloads &amp; Apps

AetherRS is built as a **Modular Monorepo (Cargo Workspace)** — every app shares the same native Direct2D rendering, adaptive wallpaper accent, and DPI scaling, while remaining independently buildable and downloadable.

### Core Shell &amp; System Services
- **Desktop Shell (`aethershell.exe`)** — Direct2D/Mica segmented floating dock, original AetherRS Prism Start emblem, custom Start &amp; indexed local search, **universal global clock with instant `WM_TIMECHANGE` sync**, live media &amp; synced-lyrics notch, DWM `Alt+Tab`, Quick Settings, Calendar, Clipboard History (`Win+V`), Emoji Picker (`Win+.`), `Win+X` menu, Precision Touchpad HID gestures, and fullscreen game awareness.
- **Enhanced File Explorer (`aetherfiles.exe`)** — Built on `IExplorerBrowser` (preserves thumbnails, OneDrive &amp; shell extensions) with custom titlebar tabs, breadcrumbs, split view, batch rename, authentic **Open With** picker, and an embedded **ConPTY terminal** (``Ctrl+Shift+` ``) with OSC 7 / OSC 9;9 directory sync.
- **Standalone Aether Island &amp; Widgets (`aetherisland.exe`, `aetherwidgets.exe`)** — Run the floating Aether Island (IPC v2 + Privacy HUD + Media/Lyrics) or Desktop Widgets alongside stock Windows Explorer without replacing the taskbar, with multi-monitor targeting.
- **Session Supervisor &amp; Resource Governor (`aetherboot.exe`, `aetherguard.exe`, `aethergov.exe`)** — Automatic Explorer fallback on crash loops and non-admin EcoQoS / background RAM trimming that protects games and active apps.

### 16 Native Replacement Apps &amp; CLI Bridge
- **Settings (`aethersettings.exe`)** · **Task Manager (`aethertaskmgr.exe`)** · **Photos (`aetherphotos.exe`)** · **Fast File Search (`aethersearch.exe`)** · **Media Player (`aethermedia.exe`)** · **Disk Cleanup (`aethercleanup.exe`)** · **Notepad (`aethernotepad.exe`)** · **Paint (`aetherpaint.exe`)** · **Snipping Tool (`aethersnip.exe`)** · **Calculator (`aethercalc.exe`)** · **Clock (`aetherclock.exe`)** · **Volume Mixer (`aethervolmixer.exe`)** · **Camera (`aethercam.exe`)** · **Copy Dialog (`aethercopy.exe`)** · **Admin Tools (`aetheradmin.exe`)** · **Per-User Setup (`aethersetup.exe`)** · **Aether Island CLI (`aether-island-ctl.exe`)**.

<details>
<summary><b>View all 24 release binaries &amp; exact sizes (14.41 MB total — v0.3.0)</b></summary>

<br />

Release builds use `opt-level = "s"`, `lto = "thin"`, `codegen-units = 1`, and `strip = true` (keeping `panic = "unwind"`). Every GUI binary carries its own embedded multi-resolution `.ico` resource and `0.3.0.0` version manifest.

| Binary | Release Size | Role |
| :--- | ---: | :--- |
| `aethershell.exe` | 1,881.0 KB | Desktop shell, multi-monitor dock, Aether Island (IPC v2 + Privacy HUD), desktop widgets, Start, universal clock, Direct2D/Mica flyouts &amp; clipboard history |
| `aetherisland.exe` | 1,419.5 KB | Standalone Aether Island (IPC v2 + Privacy HUD + Media/Lyrics) alongside stock Windows Explorer |
| `aetherwidgets.exe` | 1,269.0 KB | Standalone Desktop Widgets board (`aether-widget-sdk` host) alongside stock Windows Explorer |
| `aetherfiles.exe` | 849.5 KB | Tabbed File Explorer (`IExplorerBrowser`, Details/Content/Tiles/List/Icon views, cached chrome) + Open With + ConPTY terminal |
| `aethertaskmgr.exe` | 774.5 KB | Task Manager (Processes + GPU, Performance, Startup, Users, Details, Services) |
| `aethersettings.exe` | 647.0 KB | Unified Control Center &amp; Settings (2-way Windows Personalization sync, adaptive accent, Smart RAM presets) |
| `aethermedia.exe` | 587.5 KB | Media Player (Direct3D11 / Media Foundation audio &amp; video, EQ, subtitles) |
| `aetherphotos.exe` | 580.5 KB | Photos viewer (Direct2D / WIC, 4K viewer, filmstrip, rotate, crop, slideshow) |
| `aethersetup.exe` | 517.5 KB | Per-user Setup &amp; Uninstaller stub (packs all 24 binaries into `AetherRS-Setup.exe`, 14.41 MB) |
| `aethercleanup.exe` | 496.5 KB | Disk Cleanup &amp; Storage analyzer (no UAC required) |
| `aethergov.exe` | 487.5 KB | Non-admin EcoQoS / memory / GPU background resource governor (fullscreen-aware) |
| `aetherrecorder.exe` | — | Sound Recorder: microphone to M4A, playback, speed, rename |
| `aethercam.exe` | 485.5 KB | Camera preview &amp; photo capture (Media Foundation) |
| `aethersearch.exe` | 484.5 KB | Fast File Search (`Win+Shift+F`) with `ext:`/`size:`/`folder:` operators &amp; persistent index |
| `aetheradmin.exe` | 443.0 KB | Admin Tools (Services, Event Viewer, Registry with native Win32 modal editor, Devices, Disks) |
| `aethercalc.exe` | 427.0 KB | Calculator (Standard, Scientific, Programmer, Unit Converter) |
| `aethercopy.exe` | 418.0 KB | Native `CopyFileExW`/`MoveFileWithProgressW` Dialog with throughput graph &amp; Aether Island sync |
| `aetherclock.exe` | 411.5 KB | Clock (Focus Sessions, World Clock, Timer, Stopwatch, Alarms, adaptive ~0% idle timer) |
| `aethernotepad.exe` | 401.0 KB | Text and Markdown in tabs: live preview, themes, command palette, and notes that are kept without saving |
| `aetherboot.exe` | 396.0 KB | Session supervisor with automatic Windows Explorer fallback |
| `aetherpaint.exe` | 390.5 KB | Paint (brushes, shapes, fill, eyedropper, native text/resize dialogs, zoom, PNG/JPG/BMP) |
| `aethersnip.exe` | 382.0 KB | Snipping Tool (screen &amp; window capture + annotations) |
| `aethervolmixer.exe` | 352.0 KB | WASAPI per-app Volume Mixer with real-time peak meters |
| `aetherguard.exe` | 336.0 KB | Lightweight crash watchdog (max 3 restarts / 2 minutes) |
| `aether-island-ctl.exe` | 317.0 KB | Standalone CLI bridge for Aether Island (`\\.\pipe\aether-island`) |
| **Total (24 binaries)** | **14.41 MB** | Complete modular desktop shell, standalone Island/Widgets, native apps &amp; CLI bridge |

</details>

---

## Aether Island SDK

AetherRS is evolving its native top-edge notch into **Aether Island** — an event-driven floating Activity Hub powered by a **zero-dependency Rust SDK** (`crates/aether-island-sdk`) and local Windows Named Pipe (`\\.\pipe\aether-island`).

Any build script, Git hook, Docker job, or local AI coding agent can publish structured live activities with zero background overhead:

```powershell
# Publish a live build or AI agent activity to Aether Island (or preview JSON with --dry-run)
aether-island-ctl push --id build-1 --app cargo --category developer --state running `
  --priority high --title "Release Build" --subtitle "Compiling aether-rs" --progress 75 --dry-run

# Dismiss when complete
aether-island-ctl dismiss --id build-1
```

Read the full specification and layered roadmap in [docs/ISLAND_BLUEPRINT.md](docs/ISLAND_BLUEPRINT.md).

---

## Architecture &amp; Workspace Layout

```mermaid
flowchart TB
    Boot["aetherboot.exe (Session Supervisor)"] -->|launches & monitors| Shell["aethershell.exe (Win32 / Direct2D / Mica)"]
    Boot -->|crash loop / exit| Explorer["explorer.exe (Automatic Fallback)"]
    Guard["aetherguard.exe (Watchdog)"] -.->|optional restart| Shell

    Shell -->|Win+E / folders| Files["aetherfiles.exe (IExplorerBrowser + ConPTY)"]
    Shell -->|Start / Hotkeys| Apps["16 Standalone Native Apps (aether*.exe)"]
    Gov["aethergov.exe (Resource Governor)"] -.->|EcoQoS / RAM| OS["Background Processes"]

    SDK["crates/aether-island-sdk (0 deps)"] --> Shell
    SDK --> CTL["apps/aether-island-ctl (CLI Bridge)"]
    CTL -. "Named Pipe \\\\.\\pipe\\aether-island" .-> Shell
```

```text
.
├── .github/
│   ├── CODEOWNERS                  # Per-module community maintainer ownership
│   ├── ISSUE_TEMPLATE/             # Structured YAML forms (Bug, Feature, Aether Island Plugin)
│   ├── PULL_REQUEST_TEMPLATE.md    # Performance & verification checklist
│   ├── dependabot.yml              # Weekly Rust & Actions dependency updates
│   └── workflows/
│       ├── ci.yml                  # Workspace tests, 22-bin check & repo hygiene
│       └── release.yml             # Automated tag release (Setup.exe + 17 standalone module zips)
├── crates/
│   ├── aether-island-sdk/          # Zero-dependency Activity Engine & Named Pipe protocol
│   ├── aether-theme/               # Zero-dependency wallpaper accent extractor & contrast harmonizer
│   ├── aether-tz/                  # Zero-dependency universal Windows time-zone & clock formatter
│   ├── aether-ical/                # Zero-dependency RFC 5545 iCalendar (.ics) parser for Google/Outlook/iCloud sync
│   └── aether-widget-sdk/          # Zero-dependency Desktop Widget SDK, declarative UI nodes & Named Pipe protocol
├── apps/
│   └── aether-island-ctl/          # Lightweight CLI bridge for Git, Cargo, Docker & AI agents
├── src/                            # Core crate `aether-rs` (shell + 21 native executables)
├── tests/                          # 80+ in-memory unit & integration tests
├── scripts/
│   ├── build-module.ps1            # Build & package any standalone app (.zip + SHA256SUMS.txt)
│   ├── pack-installer.ps1          # Pack standalone install\AetherRS-Setup.exe
│   ├── icons/make.py               # Draws the logo and all app icons (.ico, .png, .svg)
│   └── smoke-test.ps1              # Automated 16-app GUI smoke test suite
├── docs/
│   ├── ARCHITECTURE.md             # Modular Cargo Workspace architecture & boundaries
│   ├── ISLAND_BLUEPRINT.md         # Aether Island specification (Layers 1–3, P0–P2)
│   ├── HANDOFF.md                  # Engineering notes & verified baselines
│   └── screenshots/                # Official high-DPI screenshots
├── Cargo.toml                      # Cargo Workspace root (Apache-2.0, LTO size profile)
├── CONTRIBUTING.md                 # Fast contributor guide (build 1 app or write an Island plugin)
├── SECURITY.md                     # Private vulnerability disclosure & safety boundaries
├── CODE_OF_CONDUCT.md              # Contributor Covenant v2.1
├── LICENSE                         # Apache License 2.0 (includes patent grant)
├── NOTICE                          # Attribution & non-affiliation notice
└── THIRD_PARTY_NOTICES.txt         # Statically linked dependency notices
```

---

## Quick Start

### Prerequisites
- **Windows 10 or 11 (x64)**
- **Rust stable** with `x86_64-pc-windows-gnu` target
- **MSYS2 / MinGW-w64** (`windres.exe` in `C:\msys64\ucrt64\bin` or `PATH`)

### Build, Test &amp; Package

```powershell
# Add MinGW windres to PATH
$env:PATH = "C:\msys64\ucrt64\bin;$env:PATH"

# Run the entire workspace test suite (84/84 in-memory tests, never mutates OS state)
cargo test --workspace

# Build just one app quickly while developing
cargo run --bin aetherphotos
cargo run --bin aethertaskmgr

# Build all 22 optimized release binaries
cargo build --release --workspace --bins -j 2

# Package a single standalone module (or all 17 modules) into dist\modules\ with SHA-256
.\scripts\build-module.ps1 -List
.\scripts\build-module.ps1 -Module photos
.\scripts\build-module.ps1 -Module all -SkipBuild

# Pack the single-file per-user installer (install\AetherRS-Setup.exe)
.\scripts\pack-installer.ps1
```

<details>
<summary><b>Keyboard Shortcuts</b></summary>

<br />

| Shortcut | Action |
| :--- | :--- |
| `Win` / `Ctrl+Esc` | Toggle AetherRS Start menu |
| `Win+S` / `Win+Shift+F` | Open Start search / Fast File Search (`aethersearch.exe`) |
| `Win+E` / `Ctrl+Shift+Esc` | Open File Explorer (`aetherfiles.exe`) / Task Manager (`aethertaskmgr.exe`) |
| `Win+A` / `Win+N` | Open Quick Settings / Calendar &amp; Notifications |
| `Win+V` / `Win+.` | Open Clipboard History / Emoji Picker |
| `Win+D` / `Win+X` | Show Desktop / Power User menu |
| `Win+R` | Run mode in Start (`>`): history, `Tab` completion, `Ctrl+Shift+Enter` as Admin |
| `Win+Arrow` / `Win+Alt+T` | Snap active window / Tile visible windows into a grid |
| `Win+Shift+S` / `Win+Alt+N` | Area Screenshot / Toggle Aether Island (Notch) |
| `Alt+Tab` | DWM live-thumbnail task switcher |
| ``Ctrl+Shift+` `` / ``Ctrl+` `` *(Files)* | Toggle embedded ConPTY terminal / switch focus |
| `Ctrl+K` *(Photos)* | Enter interactive Crop mode (`Enter` saves, `Esc` cancels) |
| `T` / `Ctrl++` / `Ctrl+-` / `Ctrl+0` *(Paint)* | Text tool / Zoom In / Zoom Out / Reset 100% |

</details>

---

## Safety &amp; Recovery

- **Getting back to Windows:** [docs/RECOVERY.md](docs/RECOVERY.md) has every way back, from one click in Settings to Safe Mode. Windows itself stays set to start `explorer.exe`.
- **Safe deployment:** `.\deploy-aetherrs.ps1 -SkipBuild` verifies SHA-256 hashes and maintains rolling backups (`-KeepBackups 5`).
- **One-click rollback:** Switch AetherRS **Off** in **AetherRS Settings &gt; Home** (restores Windows Explorer before shutting down shell processes), or uninstall cleanly via `aethersetup.exe --uninstall` or `.\uninstall-aetherrs.ps1`.

---

## Contributing &amp; Community

AetherRS is built to be an open, welcoming ecosystem maintained by developers who care about native Windows performance.

- Read [CONTRIBUTING.md](CONTRIBUTING.md) to build a single module in seconds or create an **Aether Island** plugin.
- Check [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [docs/ISLAND_BLUEPRINT.md](docs/ISLAND_BLUEPRINT.md) for the technical roadmap.
- Review [SECURITY.md](SECURITY.md) for responsible disclosure and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) for community standards.

---

## License &amp; Trademarks

Copyright 2026 AndroLay and AetherRS Contributors.

Licensed under the **Apache License, Version 2.0** (see [LICENSE](LICENSE), [NOTICE](NOTICE), and [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt)). This license grants broad open-source freedoms including patent protection while providing the software "AS IS" without warranty.

> **Non-Affiliation Notice:** AetherRS is an independent open-source project and is not affiliated with, endorsed by, or sponsored by Microsoft Corporation, Apple Inc., or any other third-party vendor. All third-party product names and trademarks belong to their respective owners and are used strictly for descriptive compatibility.
