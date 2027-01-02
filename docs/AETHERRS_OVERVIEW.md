# AetherRS Overview

**AetherRS** is a lightweight, modular, open-source (Apache-2.0) Windows desktop shell and companion utility suite written in pure Rust (`Direct2D`, `DirectWrite`, `Win32`, `WinRT`) with zero Electron, WebView2, or .NET runtime overhead.

## Design Principles

- **Reversible & non-destructive:** AetherRS installs per-user under `%LOCALAPPDATA%\AetherRS` and **never modifies `HKLM\...\Winlogon\Shell`**. Press `Ctrl+Alt+Shift+Backspace` or choose *Switch to Windows* at any time to return to Windows Explorer immediately.
- **Modular 28-binary architecture:** Each capability lives in its own focused executable (`aethershell.exe`, `aetherfiles.exe`, `aethersettings.exe`, `aetherstore.exe`, `aethertaskmgr.exe`, `aethernotepad.exe`, `aetherphotos.exe`, `aethermedia.exe`, `aethercopy.exe`, `aethercleanup.exe`, `aethervolmixer.exe`, `aetherwall.exe`, `aethertools.exe`, `aethersetup.exe`, and companion tools) built on 19 internal crates in `crates/`.
- **Measured performance:** On a clean Windows 11 the whole desktop used 17 MB of memory at rest, the Windows desktop 180 MB. [`docs/PERFORMANCE.md`](PERFORMANCE.md) has all numbers and how they were measured.

## Core Capabilities

| Surface | Binary | Highlights |
| :--- | :--- | :--- |
| **Desktop Shell** | `aethershell.exe` + `aetherboot.exe` | Taskbar (Segmented, Floating Dock with Magnification, Classic, Top bar + Dock), Live Behind-Window Acrylic Glass, Start & Search, Quick Settings + Per-App Audio Mixer, Notification Center, Calendar flyout, Alt+Tab (6 styles), Edit Desktop (with 42 Desktop Widgets & visual Taskbar Parts), inline-editable Notch/Island, 9 screen corner/edge triggers, and crash circuit breaker. |
| **File Explorer** | `aetherfiles.exe` + `aethersearch.exe` + `aethercopy.exe` | Tabs, Side-by-Side Split View, colored Tags, Instant Quick Look (`Space`: images, Shell thumbnails, ZIP inspector, code/Markdown, folder summary), Batch Rename (`F2`), Fast File Search with vector icons & Preview Pane, bounded async icon pipeline, universal `Open With`, File Lock Inspector (`"What's using this file?"`), Smart Conflict Comparison (`Replace only if newer`), Long Path Awareness, and double-extension & Zip-Slip protection. |
| **Settings** | `aethersettings.exe` | Searchable pages across Home, Guide, Personalization (10-category Global Themes, Store & Add-ons, Notch visual editor, per-part Icon/Cursor packs), Apps & files (Installed Apps, Default Apps, System Apps), System (Storage & Disk Cleanup, Performance, Multitasking, Save memory, About), Network & Internet (Wi-Fi, Ethernet, Bluetooth, VPN, Hotspot + QR, Proxy, Dial-up), Printers & devices, and Updates. |
| **System & Productivity** | `aethertaskmgr.exe`, `aethernotepad.exe`, `aethercleanup.exe`, `aethertools.exe`, `aethercalc.exe`, `aetherclock.exe`, `aethercalendar.exe`, `aethersnip.exe`, `aetherphotos.exe`, `aethermedia.exe`, `aetherrecorder.exe`, `aethervolmixer.exe`, `aetherwall.exe` | Native Task Manager, tabbed Markdown Notepad (scrollable tabs, 45+ themes, regex Find/Replace), Photos Pro (SVG/RAW/PSD/TGA/HDR/ICNS/GIF, histogram, cutout, markup, batch export), Media Player Pro (Library Gallery, PiP, A-B Loop, Snapshot PNG, subtitle sync), Snipping Tool Pro (Pin to Screen, Pixelate, Step Callouts, Beautify, Undo/Redo), Sound Recorder Pro (Trim, Markers, Auto-Normalize, M4A/WAV), 5-tab Disk Cleanup, Daily Tools PDF Fill & Sign / Redact / Compress / Encrypt / Scanner OCR / Backup / QR, 144 Hz peak-meter Volume Mixer, and low-RAM Live Wallpaper. |
| **CLI, Store & Add-ons** | `aether.exe` + `aetherstore.exe` | AetherRS Store (*Preview · In Development*) with 5 curated Global Themes, theme-matched 3-slide previews, 5-swatch palettes, on-demand WIC screenshot cache & Bug Reporter; Creator CLI (`aether addon`, `aether convert-icons`, `aether locks`, `aether doctor`, `aether mcp`), offline-first `.aetheraddon` packages with SHA-256 verification, version rollback, Safe Mode, and Win32 Job Object / AppContainer sandbox probes. |

## Further Reading

- [Architecture](ARCHITECTURE.md) · [5-Minute Contributor Repo Map](REPO_MAP.md)
- [Performance](PERFORMANCE.md) · [Recovery](RECOVERY.md) · [Compatibility](COMPATIBILITY.md)
- [Themes](THEMES.md) · [Add-ons](ADDONS.md) · [Add-on Sandbox](ADDON_SANDBOX.md) · [Releasing](RELEASING.md)
