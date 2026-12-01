# Changelog

All notable changes to **AetherRS** are documented in this file.

## 0.1.0 - 2026-12-01 (Initial Public Release)

### Highlights
- **Modular Cargo Workspace (`aether-rs`, `crates/aether-island-sdk`, `apps/aether-island-ctl`):** Licensed under **Apache-2.0**; install the full desktop suite via `AetherRS-Setup.exe` (**10.12 MB**, per-user, no UAC) or download any of the **17 standalone app packages** independently.
- **Native Rust Performance:** All **22 release binaries** total **11.21 MB** with `42–53 ms` app startup, automatic offscreen buffer release, and **`2.3–2.6 MB`** minimized/idle Working Set.

### Added
- **Desktop Shell (`aethershell.exe`):**
  - Wallpaper-adaptive dominant accent color engine (`app_frame::adaptive_accent` + `contrast_on_accent`) harmonized across the shell, `[ On | Off ]` switches, and all standalone apps at 0% idle CPU.
  - Universal global taskbar clock with instant `WM_TIMECHANGE` / `intl` live refresh, collision-free international time-zone labels (`WIB/WITA/WIT`, `JST`, `EST/EDT`, `CET/CEST`, `UTC±H`), and customizable format/seconds/date in Settings.
  - Original **AetherRS Geometric Prism** Start button emblem rendered in Direct2D with live adaptive accent gradient.
  - Segmented floating dock, custom Start menu & local file search, live media & synced-lyrics notch, DWM `Alt+Tab`, Quick Settings, Calendar, free-position Desktop Icons (`desktop_icons.ini`), native Clipboard History (`Win+V`), Emoji Picker (`Win+.`), `Win+X` menu, and Precision Touchpad HID gestures.
- **Unified Control Center (`aethersettings.exe`):**
  - Clean Fluent outline navigation, unified `[ On | Off ]` + `[ AetherRS only | Side by Side ]` selectors, 1-click **Smart RAM Preset**, instant search (`Ctrl+F`), and live reload via `AetherRS.SettingsChanged`.
- **Enhanced File Explorer (`aetherfiles.exe` & `aethercopy.exe`):**
  - `IExplorerBrowser`-backed explorer with titlebar tabs, breadcrumbs, split view, batch rename, authentic **Open With** picker, and embedded **ConPTY terminal** (``Ctrl+Shift+` ``) with OSC 7 / OSC 9;9 directory sync.
- **16 Native Replacement Apps & System Services:**
  - Task Manager (`aethertaskmgr.exe` with default GPU column, affinity, and 45 ms startup), Photos (`aetherphotos.exe` 4K Direct2D viewer, filmstrip, crop, rotate), Fast File Search (`aethersearch.exe` with category pills & color badges), Media Player, Disk Cleanup, Notepad, Paint, Snipping Tool, Calculator, Clock, Volume Mixer, Camera, Admin Tools, Per-User Setup, Session Supervisor (`aetherboot.exe`), Watchdog (`aetherguard.exe`), and Resource Governor (`aethergov.exe`).
- **Aether Island SDK & CLI Bridge:**
  - Zero-dependency Activity Engine (`crates/aether-island-sdk`) and lightweight CLI (`aether-island-ctl.exe`, 165 KB zipped) over local Named Pipe `\\.\pipe\aether-island`.

### Fixed & Optimized
- **Startup & Memory:** Deferred heavy PDH/DXGI/SCM enumeration past first paint in Task Manager (`1,016 ms` → `45 ms`); switched Photos to software-backed `ID2D1DCRenderTarget` + 32-bit DIB with capped decode and `96×68` filmstrip thumbnails (`198 MB` → `38 MB` active Private, `2.3 MB` idle WS); interned directories in Fast File Search (`23.9 MB` → `10.4 MB` active Private).
- **Stability & UX:** Guarded minimized `WM_SIZE` in Task Manager; fixed `Win+X` and shell popup menu outside-click dismissal; ensured safe Explorer restoration before stopping AetherRS shell.
