# AetherRS — Complete Technical Overview, Features, Architecture & Safety Guide

**AetherRS** is a lightweight, modular Windows 11 desktop shell and native application suite written in **100% native Rust** on top of **Win32, Direct2D/DirectWrite, GDI, and WinRT**. It is engineered for **minimal RAM footprint (~60 MB Private RAM for the entire active shell), near-zero idle CPU, instant startup, and zero Electron, WebView2, or Chromium overhead**.

Every component can run either as a **full Windows desktop shell replacement** (replacing `explorer.exe` for maximum RAM savings) or **Side by Side** with stock Windows 11, and individual apps can also be used standalone.

---

## 1. How AetherRS Works Under the Hood

### 1.1 Boot & Shell Lifecycle (`aetherboot` → `aethershell`)
1. **`aetherboot.exe`** (~1.3 MB Private RAM, 1 thread) is the lightweight supervisor and entry point.
   - Launched with `--switch`, it cleanly stops or coordinates transitions between stock Windows `explorer.exe` and `aethershell.exe`, handles single-instance locks, and supervises shell recovery.
2. **`aethershell.exe`** (~2.36 MB binary, ~28–59 MB Private RAM live) renders and manages the desktop shell:
   - **Desktop Wallpaper & Adaptive Accent Engine** (`aether-theme`): renders static images, folders/slideshows, and extracts harmonious accent colors directly from the wallpaper or Windows accent settings.
   - **Taskbar & Dock (`Shell_TrayWnd` / AppBar)**: registers work-area margins via Win32 `SHAppBarMessage` so maximized windows snap cleanly above the taskbar. Tracks top-level windows via Win32 shell hooks (`HSHELL_*`), preserves maximized state via `GetWindowPlacement` (`WPF_RESTORETOMAXIMIZED` + `SW_SHOWMAXIMIZED`), and supports Classic, Floating, Compact Centered **3-Island Segmented**, and Dock layouts.
   - **Aether Island (Top Notch)**: an interactive top-edge dynamic island showing media playback (SMTC), volume/brightness HUD, live lyrics, calendar/weather, Pomodoro/timer countdowns, privacy indicators (mic/camera), and external notifications over Named Pipe IPC v2 (`\\.\pipe\aether-island`).
   - **Start Menu, Search, Run (`Win+R`), Quick Settings, Notification Center, Clipboard History, & Desktop Widgets**: rendered on-demand with Direct2D/GDI and automatically trimmed when hidden.

### 1.2 Two Operating Modes: Replace vs. Side-by-Side
- **AetherRS Only (Max RAM Saver):** AetherRS replaces the Windows desktop shell (`explorer.exe` is not kept resident for taskbar/Start/Search/Widgets). This frees **400–900+ MB of Private RAM** normally consumed by `explorer.exe`, `StartMenuExperienceHost`, `SearchHost`, `Widgets`, and `WebView2`.
- **Side by Side:** Stock Windows Explorer stays active while you run AetherRS components (such as `aetherisland.exe`, `aetherwidgets.exe`, `aetherfiles.exe`, `aethertaskmgr.exe`, etc.) alongside Windows 11.

### 1.3 Rendering, Animation & Frame Pacing
- **`aether-core::Canvas`:** A lightweight 32-bit premultiplied BGRA DIB backbuffer supporting **Windows 11 DWM Mica & Acrylic Glassmorphism** (`DWMWA_SYSTEMBACKDROP_TYPE`), Per-Monitor DPI v2 scaling, quarter-corner anti-aliased rounded rectangles, integer span blending, and tight-bound text compositing.
- **High-Refresh-Rate Frame Pacing (`aether-core::anim`):** Queries the monitor's native refresh rate (`EnumDisplaySettingsW`) to pace animations at **60Hz–240Hz+** (`4–16 ms` intervals). Uses reference-counted `timeBeginPeriod(1)` **only while an animation is actively moving**, dropping back to zero timer overhead when idle.
- **Live Configuration (`settings.ini`):** All settings are stored in plain human-readable INI files under `%LOCALAPPDATA%\AetherRS\`. `aethersettings` uses an in-memory read cache (zero disk reads during `WM_PAINT`) and broadcasts a registered Win32 window message so `aethershell` and open apps reload changes immediately without restarting.

---

## 2. Why AetherRS Is Safe

AetherRS is intentionally designed to be **non-destructive, user-space-only, and 100% reversible**:

1. **Zero Kernel Drivers & Zero System File Patching**
   - AetherRS **never** installs kernel drivers (`.sys`), **never** modifies `C:\Windows\System32\`, **never** patches `explorer.exe`, `uxtheme.dll`, or any protected Windows binary, and **never** disables Windows Defender, UAC, or Secure Boot.
2. **Per-User Scoped Installation & Registry**
   - Binaries and user data live strictly inside `%LOCALAPPDATA%\AetherRS\`.
   - Shell switching operates in **per-user** registry keys (`HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon` and `HKCU\Software\AetherRS`), leaving other Windows user accounts and system-wide defaults untouched.
3. **Instant Recovery & Fail-Safe Design (`aetherguard` & `aetherboot`)**
   - If `aethershell.exe` ever crashes or exits unexpectedly, **`aetherboot` / `aetherguard`** can automatically restart it or restore stock `explorer.exe`.
   - You can revert to 100% stock Windows 11 at any time via **AetherRS Settings → Home / Performance → Windows 11 Only**, or by launching `explorer.exe` from Task Manager (`Ctrl+Shift+Esc` → Run new task → `explorer.exe`).
4. **Memory-Safe Rust & Strict `unsafe` Auditing**
   - Built in Rust with `#![deny(unsafe_op_in_unsafe_fn)]` in `aether-core` and strict CI gates (`cargo test --workspace` + `cargo clippy -D clippy::correctness -D clippy::suspicious`).
   - All Win32 FFI boundaries are explicitly scoped and documented with `// SAFETY:` invariants.
5. **Hardened Local IPC & Zero Telemetry**
   - Named Pipe IPC (`aether-island`, `aether-widgets`) validates payload sizes and framing to prevent local DoS or malformed packet crashes.
   - **Zero telemetry, zero analytics, zero ads, and zero hidden background network calls.** Network access only happens when explicitly invoked by the user (e.g., Weather, Calendar iCal/OAuth sync, or Update Check).
6. **Zero Hidden PowerShell / `curl.exe` Spawns**
   - Core shell and apps call native Win32/WinHTTP/COM APIs directly rather than shelling out to `powershell.exe` or `curl.exe`, preventing flashing console windows, AV false positives, and command-injection risks.
7. **1-Click Backup & Restore**
   - Settings, widgets, file tags, start links, and Explorer tab sessions can be exported to a single portable file (`Desktop\AetherRS-Backup.aether`) and restored in one click.

---

## 3. Architecture & Workspace Modules

### 3.1 Reusable Rust Crates (`crates/`)
| Crate | Purpose |
|---|---|
| `aether-core` | Shared Win32 foundation: `Canvas` (DIB/Mica renderer), `anim` (60–240Hz frame pacing & easing), `app_frame`, `reg`, `ini`, `wide`, `sync`, `log`, `fmt`, `crash`. |
| `aether-island-sdk` | Zero-dependency Activity Engine & IPC v2 Named Pipe SDK for pushing live activities (timers, builds, AI agents, downloads) to Aether Island. |
| `aether-theme` | Zero-dependency wallpaper accent extractor and WCAG contrast harmonizer. |
| `aether-tz` | Zero-dependency universal Windows time-zone & clock formatter. |
| `aether-ical` | Zero-dependency RFC 5545 `.ics` calendar parser (`VTIMEZONE`, `EXDATE`, `BYDAY`). |
| `aether-widget-sdk` | Zero-dependency Desktop Widget SDK, layout grid board, and DoS-hardened IPC protocol. |

### 3.2 Complete Binary & Built-In App Suite (`src/bin/` + `apps/`)
| Binary | Size (approx.) | Description & Key Features |
|---|---|---|
| `aethershell.exe` | ~2.36 MB | Main desktop shell: Taskbar/Dock (Classic, Floating, **Compact 3-Island Segmented**), Start Menu, Aether Island (Notch), Quick Settings, Notification Center, Clipboard History, Wallpaper Engine, Desktop Widgets, Maximized Window Restore Fix. |
| `aetherboot.exe` | ~0.3 MB | Lightweight shell supervisor & switcher (`--switch`). |
| `aetherguard.exe` | ~0.3 MB | Watchdog & recovery helper ensuring desktop availability. |
| `aethergov.exe` | ~0.4 MB | Optional background Resource Governor (trims idle background process bloat safely). |
| `aethersettings.exe` | ~0.68 MB | Unified native Settings Hub (12 pages, live search, 0–100% opacity sliders, 1-click Backup/Restore, cached zero-disk-I/O rendering, smooth kinetic scrolling). |
| `aetherfiles.exe` | ~1.08 MB | Multi-tab File Explorer powered by `IExplorerBrowser`: **File Tags** (color tags in sidebar; clicking a tag opens tagged files directly via `FillFromObject`), **Quick Look (`Space`)**, **Native ZIP Compress/Extract**, **Mica / Glassmorphism / Solid + 20–100% Opacity**, **Tab Session Restore**, **Embedded ConPTY Terminal (`F4`)** with auto-scroll to bottom & shell switcher (Nu/pwsh/PowerShell/CMD), Split View, Details Preview pane, Dolphin-style drive usage bars, and smooth kinetic sidebar scrolling. |
| `aethertaskmgr.exe` | ~0.76 MB | Native Task Manager: Processes, Performance (CPU/RAM/Disk/GPU graphs), Startup, Services, Users/Sessions, dark/light Mica UI, smooth kinetic scrolling. |
| `aetherclock.exe` | ~0.42 MB | Clock & Productivity: **Flexible Pomodoro Timer** (unrestricted 1–999 min Focus & Rest durations, quick presets `25/5`, `50/10`, `90/20`, auto Focus ↔ Rest transitions, Aether Island live countdown), Timers, Alarms, Stopwatch with Laps, World Clock. |
| `aethersnip.exe` | ~0.38 MB | Snipping & Annotation Tool: Region/Window capture, delay timer, Pen/Highlighter/Box/Arrow/Eraser, Undo, **Color Picker (`Pick` tool + `C` key screen pixel sampler copying `#RRGGBB` to clipboard)**, Copy/Save PNG. |
| `aetherphotos.exe` | ~0.5 MB | Low-RAM Direct2D Photo Viewer with fast zoom/pan and folder navigation. |
| `aethersearch.exe` | ~0.5 MB | Instant file & app search with category filters. |
| `aethermedia.exe` | ~0.5 MB | Lightweight media player. |
| `aethernotepad.exe` | ~0.4 MB | Text and Markdown in tabs, with a live preview. |
| `aethercalc.exe` | ~0.4 MB | Native calculator. |
| `aethercam.exe` | ~0.5 MB | Native camera viewer. |
| `aethervolmixer.exe` | ~0.4 MB | Per-app Windows audio volume mixer. |
| `aethercopy.exe` | ~0.4 MB | Dedicated file copy/move progress dialog. |
| `aethertools.exe` | not measured | Daily Tools: PDF files, scanning, backup, and QR codes. |
| `aethercleanup.exe` | ~0.4 MB | Safe temporary file & cache cleanup utility. |
| `aetheradmin.exe` | ~0.4 MB | Admin/elevation helper for privileged system actions. |
| `aetherisland.exe` | ~1.2 MB | Standalone Aether Island binary (for users who want only the Notch without replacing the taskbar). |
| `aetherwidgets.exe` | ~1.0 MB | Standalone Desktop Widgets host. |
| `aethersetup.exe` | ~0.6 MB | Native installer & uninstaller. |
| `aether-island-ctl.exe` | ~0.3 MB | CLI bridge for Git, Cargo, Docker, and AI agents to push live progress to Aether Island. |

---

## 4. Complete `aethersettings` Reference (All 12 Pages)

`aethersettings.exe` organizes every configuration into **12 searchable pages** (just start typing anywhere to filter settings globally):

1. **Home (`home`)**
   - One-switch On/Off control for AetherRS Shell, Smart RAM Presets (*Max RAM Saver*, *Side by Side*, *Windows 11 Only*), Launch at Startup, **Backup & Updates** (*Check for Updates*, *Export Backup*, *Import Backup* to `Desktop\AetherRS-Backup.aether`).
2. **Appearance (`appearance`)**
   - Theme (*Auto / Dark / Light*), Animation Preset (*Off / Performance / Quality*), Glass & Backdrop styling, **Taskbar Opacity (0–100% slider)**, **Notch Opacity (0–100% slider)**, **File Explorer Surface** (*Mica / Glassmorphism / Solid*), **File Explorer Opacity (20–100% slider)**, Wallpaper & Slideshow controls, Icon Size.
3. **Dock & Taskbar (`dock`)**
   - Taskbar Style (*Classic / Floating / Segmented 3-Island / Dock*), Alignment, Height, Icon Spacing, Pinned Apps, System Tray & Clock format, Multi-Monitor taskbar behavior.
4. **Notch (`notch`)**
   - Enable/disable Aether Island, Media Controls & Album Art, Volume/Brightness HUD, Live Lyrics, Notifications, Privacy HUD (Mic/Camera), Calendar/Weather integration.
5. **Input & Shortcuts (`input`)**
   - Windows key interception, Hotkeys, Touchpad/edge gestures, Fullscreen Game Detection (auto-pauses overlays/animations when gaming).
6. **Search & Run (`search`)**
   - Start Menu instant search sources, Run mode (`Win+R`), Clear Run History, Web/App search toggles.
7. **File Explorer (`files`)**
   - Smart switch between AetherRS File Explorer (*AetherRS only* vs *Side by Side* with Windows Explorer), default startup behavior, sidebar/preview defaults.
8. **Apps (`apps`)**
   - Individual On/Off and *AetherRS only* vs *Side by Side* toggles for every built-in app (Photos, Task Manager, Clock, Snip, Notepad, Calc, Media, VolMixer, Cleanup, Camera, Search).
9. **Performance & RAM (`performance`)**
   - Smart RAM Presets, Shell & Explorer replacement toggles, Background Resource Governor (`aethergov.exe`) controls (*Run Now*, *Restore*).
10. **System (`system`)**
    - Background Windows processes list to pause/stop for RAM savings, System Mode diagnostics, direct links to `settings.ini`, `widgets.ini`, Calendar OAuth/Feeds, and AetherRS data folder.
11. **Display & Sound (`display`)**
    - Monitor layout & DPI inspection, Master Mute toggle, Audio output devices, Per-app Volume Mixer shortcut.
12. **Network & Bluetooth (`network`)**
    - Wi-Fi / Ethernet / Bluetooth radio toggles, VPN & Proxy quick access.

---

## 5. Measured Resource Footprint (Live Baseline)

Measured directly on Windows 11 x64 with active shell:
- **Active Processes:** `2` (`aetherboot.exe` + `aethershell.exe`)
- **Total Active Private RAM:** **~60.2 MB** (`aetherboot` 1.3 MB + `aethershell` 58.9 MB; Working Set ~168.5 MB including shared OS DLLs)
- **Stock Windows 11 Comparison:** Typically **400–900+ MB Private RAM** across 8–15 processes (`explorer.exe`, `StartMenuExperienceHost`, `SearchHost`, `Widgets`, `ShellExperienceHost`, `WebView2`).
- **On-Disk Footprint:** Core `aethershell.exe` is **2.36 MB**; individual apps are **0.38–1.08 MB**; full installed folder (`%LOCALAPPDATA%\AetherRS\`) is **~74.4 MB** total.

---

## 6. Honest Pros & Cons

### Strengths (Pros)
- **Massive RAM & Startup Savings:** Replaces heavy UWP/XAML/WebView2 Windows shell components with ~60 MB of native Rust, freeing hundreds of MB of RAM for games, IDEs, and browsers.
- **Zero Bloat Architecture:** No Electron, no Chromium, no WebView2, no Node.js, no background telemetry, and no hidden PowerShell/curl spawns.
- **Deep Customization:** 0–100% smooth opacity sliders, Mica/Glassmorphism/Solid surfaces, 3-Island Segmented taskbar, customizable Desktop Widgets, Aether Island with external CLI/SDK hooks, and 1-click Backup/Restore.
- **Power-User Productivity Built In:** Multi-tab File Explorer with File Tags, Quick Look (`Space`), native ZIP, and embedded ConPTY terminal (`F4`); flexible Pomodoro timer; built-in Screen Color Picker (`#RRGGBB`); lightweight Task Manager.
- **Safe & Reversible:** 100% user-space, zero system file patching, Side-by-Side mode available for every module, instant rollback to Windows 11 Explorer.
- **Modular & Open:** Install the full suite or pick individual standalone apps; clean Cargo workspace with zero-dependency reusable SDK crates.

### Limitations & Trade-Offs (Cons)
- **Windows 11 Feature Dependency:** Mica/Acrylic backdrop effects (`DWMWA_SYSTEMBACKDROP_TYPE`) and modern window corner rounding require Windows 11 (22H2+ recommended); older Windows 10 builds fall back to flat/solid surfaces.
- **CPU-Assisted Custom Canvas:** Built-in apps (`aethersettings`, `aethertaskmgr`, `aetherclock`, `aethersnip`) use a lightweight CPU-assisted 32-bit DIB `Canvas` rather than a full Direct3D/SwapChain GPU compositor. While heavily optimized (span blending, tight-bound text compositing, zero-disk-I/O paint), ultra-high-resolution (4K+) rapid window resizing uses slightly more CPU than a pure GPU SwapChain.
- **SmartScreen Warning on Unsigned Builds:** Community/local builds without an expensive EV Code Signing certificate may trigger Windows Defender SmartScreen on first download until signed or whitelisted.
- **Third-Party Shell Extensions:** In *AetherRS only* mode (when stock `explorer.exe` is not running), certain legacy third-party Windows Explorer deskbands or proprietary taskbar tray flyouts designed exclusively for Microsoft's `explorer.exe` may not appear; switching to *Side by Side* mode resolves this immediately.
- **Rapidly Evolving Ecosystem:** Features like built-in WinRT OCR text extraction in `aethersnip`, per-module installer checkboxes in `aethersetup.exe`, and a community plugin catalog are still on the roadmap to keep binary sizes lean.
