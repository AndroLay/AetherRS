<p align="center"><img src="assets/logo/aetherrs-256.png" width="128" alt="AetherRS logo"></p>

<h1 align="center">AetherRS</h1>

<p align="center">
  <strong>Native Rust Windows desktop shell &amp; system app suite. Direct2D/Mica surfaces. Fully reversible down to the last registry key.</strong>
</p>

<p align="center">
  A lightweight Windows 10/11 desktop shell and 16 native Win32/Direct2D replacement apps — floating segmented dock,
  live media &amp; synced-lyrics notch, tabbed File Explorer with embedded ConPTY terminal, Task Manager, Photos, Media Player,
  Notepad, Paint, Snipping Tool, Fast File Search, and a self-extracting per-user installer — with zero Electron, WebView2, or .NET runtime dependencies.
</p>

<p align="center">
  <a href="https://github.com/AndroLay/AetherRS/actions/workflows/ci.yml"><img src="https://github.com/AndroLay/AetherRS/actions/workflows/ci.yml/badge.svg?branch=master" alt="CI"></a>
  <img src="https://img.shields.io/badge/Rust-2021-DEA584?logo=rust&amp;logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D4?logo=windows&amp;logoColor=white" alt="Windows 10/11 x64">
  <img src="https://img.shields.io/badge/Graphics-Direct2D%20%2F%20DirectWrite%20%2F%20Mica-0F172A" alt="Direct2D / DirectWrite / Mica">
  <img src="https://img.shields.io/badge/21%20Binaries-10.69%20MB%20Total-16A34A" alt="21 Binaries 10.69 MB Total">
  <img src="https://img.shields.io/badge/License-Proprietary-334155" alt="Proprietary License">
</p>

<p align="center">
  <a href="#why-aetherrs">Why AetherRS</a> ·
  <a href="#features">Features</a> ·
  <a href="#components--footprint">Components</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#shortcuts">Shortcuts</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="#safety--recovery">Safety &amp; Recovery</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

> **Status: v1.0 feature-complete (`cargo test`: 78/78 passing, 21/21 release binaries compiled, 16/16 GUI smoke tests passing, 22/22 embedded icons verified).**
> Side-by-side mode (with Explorer available) and the self-extracting per-user installer (`AetherRS-Setup.exe`) are ready for daily use. Full `Winlogon\Shell` takeover remains explicitly opt-in (`WINLOGON_WRITE_ENABLED = false`).

---

## Why AetherRS

Stock Windows shell surfaces and inbox UWP/WinUI apps pull in heavy XAML/WebView stacks, consume hundreds of megabytes of RAM, and slow down routine desktop workflows. AetherRS replaces the shell and everyday inbox tools with compact, native Rust executables built directly on Win32, Direct2D, DirectWrite, WIC, WASAPI, and Media Foundation — while keeping Windows shell extensions, games, and rollback safety intact.

| Stock Windows Limitation | What AetherRS Provides |
| --- | --- |
| Heavy shell &amp; inbox app footprint | 21 native Rust binaries totaling **10.69 MB** (single-file installer **10.00 MB**), zero Electron/.NET/WebView2 |
| No live top-edge media/status hub | Interactive **Notch** with WinRT GSMTC playback controls, album art, volume/brightness HUD, and synced **LRCLIB lyrics** |
| Slow File Explorer without a terminal | **File Explorer** (`aetherfiles.exe`): `IExplorerBrowser` shell-extension compatibility + tabs, breadcrumbs, split view, `SHAutoComplete` address bar, Win11-style Open With picker, and an embedded **ConPTY terminal** |
| Sluggish inbox utilities | 16 native Mica apps: Task Manager, Photos, Media Player, Notepad, Paint, Snipping Tool, Calculator, Clock, Disk Cleanup, Volume Mixer, Fast File Search, Camera, Copy Dialog, Admin Tools, Settings, and Setup |
| Risky shell replacements that lock users out | **Reversible by design**: per-user `HKCU` registration, `aetherboot` automatic Explorer fallback on crash loops, safe Stop All in the AetherRS Home app, and one-command uninstall |

---

## Features

### Desktop Shell (`aethershell.exe`)
- **Direct2D / DirectWrite rendering** with Mica/glass surfaces, adaptive Light/Dark palettes synced to Windows accent color, and PerMonitorV2 DPI awareness.
- **Segmented floating dock** with drag-and-drop reordering, pinned apps (`apps.txt`), live running indicators, DWM hover previews, and automatic fullscreen hiding.
- **Custom Start menu &amp; instant search** with direct entries for all 18 AetherRS apps/tools, indexed local file search (`files.idx` + `ReadDirectoryChangesW`), Run mode (`>`), and context actions.
- **System overlays**: DWM live-thumbnail `Alt+Tab` switcher, Quick Settings (audio, WMI brightness, Wi-Fi/Bluetooth WinRT radios), Calendar &amp; Notifications, Desktop Icons, Clipboard History (`Win+V`), Emoji Picker (`Win+.`), Area Screenshot (`Win+Shift+S`), and Precision Touchpad HID gestures.
- **Game &amp; Anti-Cheat awareness**: detects fullscreen games (`GAME_FS`), bypasses non-essential keyboard hook logic while gaming, recenters modal Windows pickers (`OpenWith.exe`, `PickerHost.exe`, `CredentialUIBroker.exe`) when the stock taskbar is hidden, and protects games/launchers/anti-cheat processes in `aethergov.exe`.

### Enhanced File Explorer (`aetherfiles.exe`)
- Built on `IExplorerBrowser` so Windows thumbnails, OneDrive overlays, and third-party shell extensions keep working natively.
- Custom titlebar tabs, clickable breadcrumb bar with subfolder dropdowns, `SHAutoComplete` + native word-editing (`Ctrl+Backspace`, `Ctrl+Delete`, `Ctrl+Left/Right`) in the address and search bars, split view (`Ctrl+Shift+S`), batch rename (`F2`), flat view (`Ctrl+Shift+F`), star ratings &amp; tags, and custom `[services]` actions.
- Authentic Windows 11-style centered **Open With** picker (`Default app`, `Suggested apps`, `More options`, `Browse apps in the Microsoft Store`, `Choose an app on your PC`, `Always` / `Just once`) and rich `SHAssocEnumHandlers` context menu.
- **Embedded ConPTY terminal** (``Ctrl+Shift+` `` toggle, ``Ctrl+` `` focus) with bidirectional working-directory sync (OSC 7 / OSC 9;9).

### Native AetherRS App Suite (16 Standalone Apps)
- **AetherRS Settings (`aethersettings.exe`)** — Live shell &amp; app configuration (Appearance, Dock, Notch, Input, Search &amp; Run, Files, Apps, **Performance &amp; RAM** with Explorer mode / Task Manager / Resource Governor controls, System + Power &amp; Battery, Display &amp; Sound, Network &amp; Bluetooth), instant search (`Ctrl+F`), live reload via `AetherRS.SettingsChanged`.
- **Task Manager (`aethertaskmgr.exe`)** — Processes, Performance (CPU/GPU/Memory/Disk/Network graphs, per-core view, **Resource Monitor** launcher), Startup apps, Users, Details, and Services; End Task / Process Tree, Efficiency Mode, Set Priority, **Set Affinity** (All / Half / per-CPU toggle), and Go to Details / Services.
- **Photos (`aetherphotos.exe`)** — Hardware-accelerated Direct2D + WIC viewer with EXIF orientation, animated GIF/WebP playback, bottom filmstrip, rotate &amp; save (`Ctrl+S`), interactive **Crop** (`Ctrl+K`), slideshow (`F5`), wallpaper/lock-screen actions, and info pane.
- **Media Player (`aethermedia.exe`)** — Direct3D11 + Media Foundation audio/video player with playback speed, A-B loop, SRT/VTT subtitles, 5-band EQ visualizer, and playlist management.
- **Notepad (`aethernotepad.exe`)** — Multi-tab UTF-8/UTF-16/CRLF editor with session restore, Find/Replace (`Ctrl+H`), Go To Line (`Ctrl+G`), zoom, word wrap, and autosave.
- **Paint (`aetherpaint.exe`)** — Pencil, Brush, Eraser, Flood Fill, Eyedropper, Line, Rect, Oval, **Text** tool (`T`), 16-color palette, Undo/Redo, Rotate/Flip, clipboard paste, resize (`Ctrl+W`), and keyboard zoom (`Ctrl++`/`-`/`0`).
- **Snipping Tool (`aethersnip.exe`)** — Fullscreen capture, **Window capture** (`PrintWindow`), delay timer (`0s`/`3s`/`5s`), Pen, Highlighter, Box, Arrow, Eraser, Undo, clipboard copy, and PNG save.
- **Calculator (`aethercalc.exe`)** — Standard, Scientific, Programmer (HEX/DEC/OCT/BIN + bitwise), Unit Converter, and calculation history.
- **Clock (`aetherclock.exe`)** — World Clock, Countdown Timer, Stopwatch with laps, Alarms, and Focus Timer.
- **Disk Cleanup (`aethercleanup.exe`)** — Real per-category scan &amp; clean for temp files, browser caches, thumbnails, Windows caches, and Recycle Bin with dry-run estimates.
- **Volume Mixer (`aethervolmixer.exe`)** — WASAPI per-application audio session sliders, mute toggles, and real-time peak meters.
- **Fast File Search (`aethersearch.exe`)** — Instant filename/path search (`Win+Shift+F`) with glob/extension filters and NTFS USN journal acceleration when elevated.
- **Camera (`aethercam.exe`)** — Media Foundation live webcam preview, photo snapshot, and device switcher.
- **Copy Progress Dialog (`aethercopy.exe`)** — Real throughput graph, Pause/Resume/Cancel, and conflict handling.
- **Admin Tools (`aetheradmin.exe`)** — Unified Services, Event Viewer, Registry Browser, Device Inventory, and Disk Overview console.
- **AetherRS Setup (`aethersetup.exe` / `AetherRS-Setup.exe`)** — Single-file self-extracting per-user installer &amp; uninstaller (`%LOCALAPPDATA%\AetherRS`), single `AetherRS` Start Menu app shortcut, optional Windows sign-in Startup checkbox (`--startup`), Settings &gt; Apps registration, safe process stop &amp; Explorer recovery on uninstall, and `--silent` / `--dry-run` / `--uninstall` CLI modes.

---

## Components &amp; Footprint

Release builds use `opt-level = "s"`, `lto = "thin"`, `codegen-units = 1`, and `strip = true` (retaining `panic = "unwind"`). Every binary carries its own multi-resolution embedded `.ico` resource.

| Binary | Release Size | Role |
| --- | ---: | --- |
| `aethershell.exe` | 1,563.0 KB | Desktop shell, dock, notch, Start menu, flyouts, overlays, hotkeys, gestures |
| `aetherfiles.exe` | 822.0 KB | Tabbed File Explorer (`IExplorerBrowser`) + Open With + ConPTY terminal |
| `aethergov.exe` | 470.5 KB | Non-admin EcoQoS / memory / GPU background resource governor |
| `aetherboot.exe` | 382.5 KB | Full `--shell` session supervisor with automatic Explorer fallback |
| `aetherguard.exe` | 321.0 KB | Lightweight crash watchdog (max 3 restarts / 2 minutes) |
| `aethertaskmgr.exe` | 804.5 KB | Task Manager (Processes, Performance, Startup, Users, Details, Services) |
| `aethermedia.exe` | 626.5 KB | Media Player (Direct3D11 / Media Foundation audio &amp; video) |
| `aetherphotos.exe` | 613.5 KB | Photos viewer (Direct2D / WIC, filmstrip, rotate, crop, slideshow) |
| `aethernotepad.exe` | 524.0 KB | Multi-tab Notepad with Find/Replace and session restore |
| `aetheradmin.exe` | 512.5 KB | Admin Tools (Services, Event Viewer, Registry, Devices, Disks) |
| `aethersettings.exe` | 508.5 KB | AetherRS Settings (live shell, app, and Power &amp; Battery controls) |
| `aethercleanup.exe` | 507.5 KB | Disk Cleanup &amp; Storage utility |
| `aethersearch.exe` | 500.5 KB | Fast File Search (`Win+Shift+F`) |
| `aethersetup.exe` | 473.5 KB | Per-user Setup &amp; Uninstaller stub (packs into `AetherRS-Setup.exe`, 10.41 MB) |
| `aethercam.exe` | 448.5 KB | Camera preview &amp; photo capture |
| `aetherclock.exe` | 425.0 KB | Clock (World Clock, Timer, Stopwatch, Alarms, Focus) |
| `aetherpaint.exe` | 422.0 KB | Paint (shapes, brush, fill, text, zoom, PNG/JPG/BMP) |
| `aethercopy.exe` | 420.5 KB | File Copy/Move Progress Dialog |
| `aethersnip.exe` | 392.0 KB | Snipping Tool (screen &amp; window capture + annotations) |
| `aethercalc.exe` | 390.5 KB | Calculator (Standard, Scientific, Programmer, Converter) |
| `aethervolmixer.exe` | 339.0 KB | WASAPI per-app Volume Mixer |
| **Total (21 binaries)** | **11.20 MB** | Complete desktop shell &amp; native replacement app suite |

---

## Architecture

```mermaid
flowchart TB
    Boot["aetherboot.exe (Session Supervisor)"] -->|launches & monitors| Shell["aethershell.exe (Win32 / D2D / DWrite)"]
    Boot -->|crash loop / exit| Explorer["explorer.exe (Automatic Fallback)"]
    Guard["aetherguard.exe (Watchdog)"] -.->|optional restart| Shell

    Shell -->|Win+E / folders| Files["aetherfiles.exe (IExplorerBrowser + ConPTY)"]
    Shell -->|Start / Hotkeys / Protocol| Apps["16 Native AetherRS Apps (aether*.exe)"]
    Gov["aethergov.exe (Background Governor)"] -.->|EcoQoS / RAM / GPU| OS["Windows Background Processes"]

    subgraph Workers["Shell Background Workers"]
        Media["media_worker (GSMTC MTA)"]
        Lyrics["lyrics (LRCLIB HTTP)"]
        Notif["notif_worker (WinRT Notifications)"]
        FS["filesearch (Index + ReadDirectoryChangesW)"]
        KB["kb_thread (WH_KEYBOARD_LL)"]
        Gest["gesture_ui (RawInput HID PTP)"]
    end

    Workers -->|PostMessageW / Atomic| Shell
```

---

## Shortcuts

| Shortcut | Action |
| --- | --- |
| `Win` / `Ctrl+Esc` | Toggle AetherRS Start menu |
| `Win+S` | Open Start menu focused on search |
| `Win+Shift+F` | Open Fast File Search (`aethersearch.exe`) |
| `Win+E` | Open File Explorer (`aetherfiles.exe`, or stock Explorer if `[files] own=0`) |
| `Ctrl+Shift+Esc` | Open Task Manager (`aethertaskmgr.exe`) |
| `Win+A` / `Win+N` | Open Quick Settings / Calendar &amp; Notifications |
| `Win+V` / `Win+.` | Open Clipboard History / Emoji Picker |
| `Win+D` / `Win+X` | Show Desktop / Power User menu |
| `Win+R` | Run mode in Start (`>`): history, `Tab` completion, `Ctrl+Shift+Enter` as Admin |
| `Win+Arrow` / `Win+Alt+T` | Snap active window / Tile visible windows into a grid |
| `Win+Shift+S` | Area screenshot / Snipping Tool |
| `Alt+Tab` | DWM live-thumbnail task switcher |
| ``Ctrl+Shift+` `` / ``Ctrl+` `` *(in Files)* | Toggle embedded ConPTY terminal / switch terminal focus |
| `Ctrl+K` *(in Photos)* | Enter interactive Crop mode (`Enter` saves cropped PNG, `Esc` cancels) |
| `T` / `Ctrl++` / `Ctrl+-` / `Ctrl+0` *(in Paint)* | Text tool / Zoom In / Zoom Out / Reset 100% |

---

## Quick Start

### Prerequisites
- Windows 10 or 11 (x64)
- Rust stable toolchain with `x86_64-pc-windows-gnu` target
- MSYS2 / MinGW-w64 (`windres.exe` in `C:\msys64\ucrt64\bin` or `PATH`)

### Build, Test &amp; Smoke-Verify

```powershell
# Ensure MinGW toolchain (windres) is on PATH
$env:PATH = "C:\msys64\ucrt64\bin;$env:PATH"

# Run all 75 unit & integration tests (in-memory, never mutates live OS state)
cargo test --tests -j 2

# Build all 21 stripped, LTO-optimized release binaries
cargo build --release --bins -j 2

# Run the 16-app GUI smoke test suite
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\smoke-test.ps1
```

### Deploy &amp; Standalone Installer

```powershell
# Deploy built binaries into local install\ and reload the shell safely
powershell -NoProfile -ExecutionPolicy Bypass -File .\deploy-aetherrs.ps1 -SkipBuild

# Pack the single-file self-extracting installer (install\AetherRS-Setup.exe)
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\pack-installer.ps1

# Verify installer dry-run without touching files or registry
.\install\AetherRS-Setup.exe --silent --dry-run
```

---

## Safety &amp; Recovery

- **Non-destructive by default:** `deploy-aetherrs.ps1` stops any prior shell via `--exit`, verifies SHA-256 hashes after copy, and keeps rolling backups (`-KeepBackups 5`). Control AetherRS start/stop and Windows sign-in startup directly from the **AetherRS** app's **Home** page — stopping AetherRS cleanly shuts down all related processes and guarantees Windows Explorer stays active.
- **Per-user installer rollback:** `AetherRS-Setup.exe` installs solely under `%LOCALAPPDATA%\AetherRS` and `HKCU`, records every installed file in `install-manifest.txt`, and cleanly reverts all `HKCU` registrations via `aethersetup.exe --uninstall` or Windows **Settings &gt; Apps &gt; Installed apps**.
- **One-command revert to stock Windows Explorer:**

```powershell
# Preview every rollback action without modifying the system
powershell -NoProfile -ExecutionPolicy Bypass -File .\uninstall-aetherrs.ps1 -DryRun

# Gracefully stop AetherRS and restore stock Explorer & associations
powershell -NoProfile -ExecutionPolicy Bypass -File .\uninstall-aetherrs.ps1
```

User configuration files in `install\` (`settings.ini`, `apps.txt`, `widgets.ini`) are preserved during uninstall.

---

## License &amp; Legal Notices

Copyright (c) 2026 AndroLay. All rights reserved. See [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).

All source code, UI layouts, and visual icon assets (`assets/logo/gen-logo.ps1`, `scripts/gen-icons.ps1`) are original AetherRS work. Third-party Rust crate attributions (`windows`, `windows-core`, `windows-numerics`, licensed MIT / Apache-2.0) are listed in [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).

> **Trademark &amp; Non-Affiliation Disclaimer:** AetherRS is an independent project and is not affiliated with, endorsed by, or sponsored by Microsoft Corporation. Windows, File Explorer, Task Manager, and Microsoft Store are trademarks or registered trademarks of Microsoft Corporation.
