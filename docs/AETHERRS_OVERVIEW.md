# AetherRS Overview

**AetherRS** is a lightweight, modular, open-source (Apache-2.0) Windows desktop shell and companion utility suite written in pure Rust (`Direct2D`, `DirectWrite`, `Win32`, `WinRT`) with zero Electron, WebView2, or .NET runtime overhead.

## Design Principles

- **Reversible & non-destructive:** AetherRS installs per-user under `%LOCALAPPDATA%\AetherRS` and **never modifies `HKLM\...\Winlogon\Shell`**. Press `Ctrl+Alt+Shift+Backspace` or choose *Switch to Windows* at any time to return to Windows Explorer immediately.
- **Modular 29-binary architecture:** Each capability lives in its own focused executable (`aethershell.exe`, `aetherfiles.exe`, `aethersettings.exe`, `aetherstore.exe`, `aethertaskmgr.exe`, `aetheradmin.exe`, `aethernotepad.exe`, `aetherphotos.exe`, `aethermedia.exe`, `aethercopy.exe`, `aethercleanup.exe`, `aethervolmixer.exe`, `aetherwall.exe`, `aethertools.exe`, `aethersetup.exe`, and companion tools) built on 19 internal crates in `crates/`.
- **Measured performance:** See [`docs/PERFORMANCE.md`](PERFORMANCE.md) for current `v0.7.1` measurements and methodology (e.g., `aethershell.exe` ~19–25.6 MB private RAM idle on clean Win11 VM, `4.38 MB` binary, `aethernotepad.exe` `2.4 MB` & `0.00%` idle CPU, `aethercalc.exe` `3.5–4.9 MB`, `0.0%` idle GPU).

## Core Capabilities

| Surface | Binary | Highlights |
| :--- | :--- | :--- |
| **Desktop Shell** | `aethershell.exe` + `aetherboot.exe` | Taskbar (Segmented, Floating Dock with Magnification, Classic, Top bar + Dock), Live Behind-Window Acrylic Glass, Start & Search, Quick Settings + Per-App Audio Mixer, Notification Center, Calendar flyout, Alt+Tab (5 styles), Desktop Studio v2 (`Edit Desktop` with 41 Desktop Widgets & visual Taskbar Parts), inline-editable Notch/Island, 9 screen corner/edge triggers, and crash circuit breaker. |
| **File Explorer** | `aetherfiles.exe` + `aethersearch.exe` + `aethercopy.exe` | Tabs, Side-by-Side Split View, colored Tags, Details/Preview pane, bounded async icon pipeline, universal `Open With` (including `Always` defaults), File Lock Inspector (`"What's using this file?"`), Smart Conflict Comparison (`Replace only if newer`), Long Path Awareness, and double-extension & Zip-Slip protection. |
| **Settings** | `aethersettings.exe` | 33 searchable pages across Home, Guide, Personalization (10-category Global Themes, Store & Add-ons, Notch visual editor, per-part Icon/Cursor packs), Apps & files (Installed Apps, Default Apps, System Apps), System (Storage & Disk Cleanup, Performance, Multitasking, Save memory, About), Network & Internet (Wi-Fi, Ethernet, Bluetooth, VPN, Hotspot + QR, Proxy, Dial-up), Printers & devices, and Updates. |
| **System & Productivity** | `aethertaskmgr.exe`, `aetheradmin.exe`, `aethernotepad.exe`, `aethercleanup.exe`, `aethertools.exe`, `aethercalc.exe`, `aetherclock.exe`, `aethercalendar.exe`, `aethersnip.exe`, `aetherphotos.exe`, `aethermedia.exe`, `aethervolmixer.exe`, `aetherwall.exe` | Native Task Manager, System Tools (Services, Event Viewer, Device Manager, Registry Editor with Undo, standalone Control Panel), tabbed Markdown Notepad (`0.00%` idle CPU), Photos Gallery + Windows 11-style Image Editor, Media Player Visual Library Gallery, Disk Cleanup, PDF/OCR/QR Daily Tools, and low-RAM Live Wallpaper. |
| **CLI, Store & Add-ons** | `aether.exe` + `aetherstore.exe` | AetherRS Store (*Preview · In Development*) with 5 curated Global Themes, 3-slide previews & Bug Reporter; Creator CLI (`aether addon`, `aether convert-icons`, `aether locks`, `aether doctor`, `aether mcp`), offline-first `.aetheraddon` packages with SHA-256 verification, version rollback, Safe Mode, and Win32 Job Object / AppContainer sandbox probes. |

## Further Reading

- [Architecture](ARCHITECTURE.md) · [5-Minute Contributor Repo Map](REPO_MAP.md)
- [Performance](PERFORMANCE.md) · [Recovery](RECOVERY.md) · [Compatibility](COMPATIBILITY.md)
- [Themes](THEMES.md) · [Add-ons](ADDONS.md) · [Add-on Sandbox](ADDON_SANDBOX.md) · [Releasing](RELEASING.md)
