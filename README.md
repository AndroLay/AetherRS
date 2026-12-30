<div align="center">
  <img src="assets/logo/aetherrs-256.png" width="108" alt="AetherRS logo" />
  <h1>AetherRS</h1>
  <p><strong>A lightweight, deeply customizable desktop ecosystem for Windows — written in Rust.</strong></p>
  <p>
    Bringing together the familiarity and compatibility of <strong>Windows</strong>, the customization power of <strong>KDE Plasma</strong>,
    the interaction polish of <strong>macOS</strong>, and a native <strong>Rust + Win32 + Direct2D</strong> performance-first architecture.
  </p>

  <p>
    <a href="https://github.com/AndroLay/AetherRS/releases/latest"><img src="https://img.shields.io/github/v/release/AndroLay/AetherRS?style=flat-square&amp;label=Release&amp;color=7C3AED" alt="Latest release" /></a>
    <a href="https://github.com/AndroLay/AetherRS/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/AndroLay/AetherRS/ci.yml?branch=master&amp;style=flat-square&amp;label=CI" alt="CI" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-16A34A?style=flat-square" alt="Apache-2.0 license" /></a>
    <img src="https://img.shields.io/badge/Windows%2011-x64-0078D4?style=flat-square" alt="Windows 11 x64" />
    <img src="https://img.shields.io/badge/Shell%20RAM-~25%20MB-0EA5E9?style=flat-square" alt="Shell RAM ~25 MB" />
  </p>

  <p>
    <a href="https://github.com/AndroLay/AetherRS/releases/latest"><b>Download 0.7.1</b></a> ·
    <a href="#feature-demos">Feature Demos</a> ·
    <a href="#built-in-app-ecosystem">Built-in Apps</a> ·
    <a href="#performance">Performance</a> ·
    <a href="#installation">Installation</a> ·
    <a href="docs/README.md">Docs</a> ·
    <a href="CHANGELOG.md">Changelog</a>
  </p>

  <picture>
    <source srcset="docs/media/hero.webp" type="image/webp">
    <img src="docs/media/hero.jpg" alt="AetherRS 0.7.1 desktop: floating dock with macOS magnification, live Acrylic glass Start menu, and desktop widgets" width="960" />
  </picture>
</div>

> [!NOTE]
> **AetherRS 0.7.1 (Public Beta)** is ready for community testing on **Windows 11 x64**.
> It never modifies or deletes Windows system files. You can run **AetherRS only**, **Side by side** with Windows Explorer, or **Apps only**, and switch back to Windows at any time without losing your open apps. Found a bug or idea? [Open an issue](https://github.com/AndroLay/AetherRS/issues/new/choose) or join [Discussions](https://github.com/AndroLay/AetherRS/discussions).

---

## Why AetherRS?

Modern Windows ships a heavy web-backed desktop stack across Explorer, Widgets, Search, and Start. **AetherRS** gives you a cohesive, native Rust alternative for the parts you look at and interact with all day — without sacrificing Windows compatibility or forcing you into an all-or-nothing lock-in.

- **Native & Lightweight:** Written in pure Rust against Win32, Direct2D, DirectWrite, and WIC — no Electron, no Chromium, no WebView2 in the shell. The entire desktop shell runs in **~25 MB** private RAM with **0.0% idle GPU** usage.
- **KDE-Class Customization:** Drag desktop widgets, rearrange taskbar parts with visual previews, pick curated Global Themes, tune live behind-window Acrylic glass, and manage themes/packs in **Desktop Studio v2** and **AetherRS Store (Preview)**.
- **macOS-Grade Interaction Polish:** Smooth sinusoidal **macOS Dock Magnification**, true **Live Behind-Window Acrylic Glass**, Dynamic Island / Notch for media, calendar & quick notes, and crisp 120fps-aware animations.
- **Windows-First Compatibility & Safety:** Zero Windows system files are modified. Microsoft Store / UWP apps that need Explorer automatically launch it quietly in the background. A built-in watchdog (`aetherboot`) recovers automatically on crashes, and `Ctrl+Alt+Shift+Backspace` always restores Windows Explorer immediately.
- **Privacy by Default:** Offline-first, zero telemetry, zero ads, no mandatory account. Your searches, notes, clipboard history, and files stay strictly on your machine.

---

## Feature Demos

Every clip below was recorded directly on Windows 11 x64 running **AetherRS 0.7.1**.

<table>
<tr>
<td width="40%" valign="middle">

### Live Acrylic Taskbar & macOS Magnification

Choose a **Floating Dock**, **Classic Full Bar**, **Segmented Bar**, or **Top Bar + Dock** on any screen edge. Enable **macOS-style dock magnification** with smooth parabolic hover waves and real-time **Live Behind-Window Acrylic Glass** that refracts open windows behind the bar.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/taskbar.webp" type="image/webp">
    <img src="docs/media/taskbar.jpg" alt="Floating dock with smooth macOS magnification and live behind-window Acrylic glass" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Desktop Studio v2 (Edit Desktop)

Right-click the desktop and open **Edit Desktop** for a full 3-panel visual studio:
- **Left Library:** Desktop Widgets & **Taskbar Parts** with miniature visual previews.
- **Center Stage:** Live interactive desktop preview with grid snapping.
- **Right Inspector:** Real-time Surface Style (Frameless / Glass / Tinted / Solid / Outline), Scale, Opacity, Corners, Accent, and full **Undo / Redo**.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/edit.webp" type="image/webp">
    <img src="docs/media/edit.jpg" alt="Desktop Studio v2 with left library, center live desktop preview, and right properties inspector" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Start Menu & Command Palette

Press **Win** and start typing. Start searches apps, Settings pages, local files, math expressions, unit conversions (`150 kg to lb`, `25 C to F`), and `>` instant commands — rendered on **Live Behind-Window Acrylic Glass** with fuzzy matching and resizable layout presets.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/start.webp" type="image/webp">
    <img src="docs/media/start.jpg" alt="Start Menu with live behind-window Acrylic glass and instant search" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Adaptive Notch / Dynamic Island

A compact, unobtrusive hub at the top edge of your display for **Media & Lyrics**, **Calendar**, **Quick Notes**, **Focus Timer**, **Downloads**, **Notifications**, and **Live Activities** (scriptable via `aether-island-ctl`). Supports pill, edge-attached hanging notch, or completely off with native corner notification cards.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/notch.webp" type="image/webp">
    <img src="docs/media/notch.jpg" alt="Expanded AetherRS Notch showing Calendar, Notes, and live controls" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Quick Settings & Per-App Audio Mixer

Press **Win+A** for instant control over **Wi-Fi**, **Bluetooth**, **VPN**, **Mobile Hotspot**, **Night Light**, **Do Not Disturb**, **Battery Saver**, **Accessibility**, and an integrated **Core Audio Per-App Volume Mixer** with real application names and icons.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/quick.webp" type="image/webp">
    <img src="docs/media/quick.jpg" alt="Quick Settings flyout with live glass, tiles, and audio controls" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### File Explorer (`aetherfiles.exe`)

Fast native file manager with **Tabs**, **Split View**, **Color Tags**, **Details & Quick Look Preview**, **Multi-threaded ZIP / TAR.ZST / TAR.XZ**, **File Lock Inspector** (*What's using this file?*), **SHA-256/MD5 Checksum Verifier**, **Batch Rename**, **Smart Conflict Comparison**, and an async bounded-LRU icon pipeline built for folders with thousands of `.exe`/`.msi` files.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/files.webp" type="image/webp">
    <img src="docs/media/files.jpg" alt="AetherRS File Explorer with tabs, dark theme, tags, and Details pane" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Photos Gallery & Windows 11-Style Editor

Instant photo gallery with date grouping, favorites, folder sidebar, and a fast `IShellItemImageFactory` thumbnail cache for 4K/OneDrive photos. Press **`Ctrl+E`** to open the built-in **Image Editor**: **8-handle draggable Crop & Rotate**, **9 Light & Color Adjustments** (Brightness, Exposure, Contrast, Highlights, Shadows, Saturation, Warmth, Tint, Vignette), and **Presets/Filters** with non-destructive *Save a copy*.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/photos.webp" type="image/webp">
    <img src="docs/media/photos.jpg" alt="AetherRS Photos Gallery and built-in Windows 11-style image editor" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Media Player with Visual Library Gallery

Lightweight native video & audio player featuring a Photos-style **Media Library Gallery** (`All media`, `Videos`, `Music`, `Recent`, and custom folders) with crisp 16:9 thumbnail cards, instant playback controls, and seamless switching between Library and Player views.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/media.webp" type="image/webp">
    <img src="docs/media/media.jpg" alt="AetherRS Media Player visual library gallery with video and audio cards" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### AetherRS Store *(Preview · In Development)*

Inspired by KDE Plasma's *Get New* ecosystem, **AetherRS Store** lets you browse curated **Global Themes**, **Icon Themes**, **Cursor Themes**, **Desktop Widgets**, and **Notch Styles** with 3-slide previews, local package installation, File Explorer browsing, and an inline **Bug Reporter**. *(Online catalog sync is currently in development; local packs & built-in themes work today.)*

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/store.webp" type="image/webp">
    <img src="docs/media/store.jpg" alt="AetherRS Store Preview showing curated themes, detail slides, and local package actions" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Unified Settings (`aethersettings.exe`)

One cohesive Settings app for both **AetherRS** and core **Windows** controls — including **Personalisation** (5 curated Global Themes, Background, Colors, Taskbar, Notch, Widgets, Workspaces), **System** (Display, Sound, Notifications, Power, Storage & Disk Cleanup, Multitasking, Performance, About), **Network & Internet** (Wi-Fi, Ethernet, universal Bluetooth pairing, VPN, Mobile Hotspot with inline QR), **Apps & Default Apps**, **Accounts**, and **Accessibility** with live steppers, mouse-wheel sliders, and a docked contextual Guide.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/settings.webp" type="image/webp">
    <img src="docs/media/settings.jpg" alt="AetherRS Settings Personalisation and Home overview" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Notepad (`aethernotepad.exe`)

Instant multi-tab text & Markdown editor (`~2.4 MB` private RAM, **`0.0%` idle CPU**). Features live Markdown formatting, split rendered preview with images & responsive tables, command palette, diff view, auto-saved scratch tabs, and PDF export.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/notepad.webp" type="image/webp">
    <img src="docs/media/notepad.jpg" alt="AetherRS Notepad showing Markdown editor and live rendered preview" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Task Manager (`aethertaskmgr.exe`)

Clean, fast process & performance monitor with live CPU, RAM, Disk, Network, and GPU charts, Efficiency Mode (EcoQoS), process search, Startup Apps, Services, and *Restart app*.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/taskmgr.webp" type="image/webp">
    <img src="docs/media/taskmgr.jpg" alt="AetherRS Task Manager showing processes and low memory footprint" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Smart Window Snapping & Tiling

Snap windows cleanly with **`Win + Arrow`** keys or arrange your entire workspace with **`Win + Alt + T`** (Auto Tiling). Snapped pairs are remembered as a group in **`Alt + Tab`** and restore cleanly to their original geometry when un-tiled.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/windows.webp" type="image/webp">
    <img src="docs/media/windows.jpg" alt="Side-by-side window snapping with File Explorer and Notepad" width="100%" />
  </picture>
</td>
</tr>
</table>

---

## Built-in App Ecosystem

AetherRS is modular — pick the full suite or only the tools you want in the installer. Every app works standalone even if you keep the standard Windows desktop.

| Category | Applications | Highlights |
| :--- | :--- | :--- |
| **Desktop & Shell** | `aethershell.exe`, `aetherboot.exe`, `aetherwall.exe` | Floating Dock / Classic Bar, macOS Magnification, Live Acrylic Glass, Start Menu, Notch / Island, Quick Settings, Desktop Studio v2, Workspaces, Clipboard History (`Win+V`), Emoji Picker (`Win+.`), Live Wallpaper (scenes & video with auto game-pause), crash watchdog. |
| **Core Productivity** | `aetherfiles.exe`, `aethernotepad.exe`, `aethersearch.exe`, `aethercopy.exe` | Tabbed File Explorer + tags + checksums + lock inspector + fast ZIP/ZST/XZ; Multi-tab Markdown Notepad; Instant PC Search; Smart Copy/Move conflict dialog. |
| **Media & Creation** | `aetherphotos.exe`, `aethermedia.exe`, `aethersnip.exe`, `aethercam.exe`, `aetherrec.exe` | Photos Gallery + Windows 11-style Image Editor; Media Player Visual Library; Snipping Tool with OCR & screen recording; Camera; Sound Recorder. |
| **System & Optimization** | `aethersettings.exe`, `aethertaskmgr.exe`, `aethercleanup.exe`, `aethergov.exe`, `aethervol.exe`, `aetheradmin.exe` | Unified Settings; Task Manager; Disk Cleanup & duplicate finder; Adaptive Resource Governor (EcoQoS + memory/GPU priority); Per-App Volume Mixer; System Tools (undoable Registry Editor, Services, Sleep/Wake diagnostics). |
| **Everyday & Personalization** | `aetherstore.exe`, `aethercalc.exe`, `aetherclock.exe`, `aethertools.exe`, `aether.exe`, `aether-island-ctl.exe` | AetherRS Store (Preview); Calculator (Standard, Scientific, Programmer, Graphing, Unit/Currency); Clock (Focus, Timers, Alarms, Stopwatch, World Clock); Daily Tools (PDF merge/split, Scan/OCR, Backup, QR); CLI & AI/MCP bridge (`aether`); Scriptable Notch CLI. |

---

## Performance

Every number below was measured directly on Windows 11 x64 (`v0.7.1` and `v0.7.0` baselines) — no estimates, no synthetic padding. Full methodology and caveats live in [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

| Component | Measured Private RAM | Measured Idle CPU / GPU | Binary Size |
| :--- | :---: | :---: | :---: |
| **Desktop Shell (`aethershell.exe`)** | **19 – 26 MB** *(clean Win11 VM)*<br>**25 – 50 MB** *(active daily laptop)* | **< 1% of 1 core** / **0.0% GPU** | `4.38 MB` |
| **Notepad (`aethernotepad.exe`)** | **2.4 MB** *(unfocused / minimized)* | **0.00% CPU** / **0.0% GPU** | `0.99 MB` |
| **File Explorer (`aetherfiles.exe`)** | **16.3 MB** *(120-file `.exe`/`.msi` folder)* | **0.00% CPU** / **0.0% GPU** | `2.32 MB` |
| **Resource Governor (`aethergov.exe`)** | **1.7 MB** | **~0.12% CPU** *(adaptive sleep)* | `0.50 MB` |
| **AetherRS Store (`aetherstore.exe`)** | **~8 MB** | **0.00% CPU** *(when closed: 0 MB)* | `0.58 MB` |
| **Photos (`aetherphotos.exe`)** | **~14 MB** *(gallery)* | **0.00% CPU** idle | `0.91 MB` |
| **Media Player (`aethermedia.exe`)** | **~12 MB** *(library)* | **0.00% CPU** idle | `0.87 MB` |
| **Calculator (`aethercalc.exe`)** | **3.5 – 4.9 MB** | **0.00% CPU** idle | `0.78 MB` |
| **Standalone All-in-One Installer** | — | — | **`38.76 MB`** *(all 27+ binaries + 7 languages)* |

### Real-World Speed Highlights
- **ZIP Compression:** `~3 s` for a 1.1 GB folder in `aetherfiles.exe` vs `71 s` in stock Windows Explorer.
- **Disk Cleanup Scan:** `3.1 s` across 777,000 files.
- **File Explorer Icon Pipeline:** 500 warm LRU icon lookups in `< 100 ms` with non-blocking 2-worker COM-STA extraction.
- **Settings Close Time:** `48 ms` on a physical GPU laptop (`91 – 121 ms` on a software-rendered VM).

---

## Trust, Safety & Transparency

| Question | Honest Answer |
| :--- | :--- |
| **Does it modify Windows system files?** | **No.** AetherRS installs into `%LOCALAPPDATA%\AetherRS` as a normal user-mode application suite. Windows Explorer is never patched or deleted. |
| **What happens if Windows Explorer stays running?** | Running in **Side by side** mode, **Apps only** mode, or launching Microsoft Store / UWP apps that require Explorer introduces a modest extra memory/CPU cost from Windows' own `explorer.exe` and shell hosts. **Why this is worth it:** you keep full compatibility with Store apps, third-party shell extensions, instant switching back and forth without closing open windows, and zero risk to Windows stability. For the lowest memory footprint, **AetherRS only** lets AetherRS run on its own and only wakes Explorer on demand when an app genuinely needs it. |
| **How do I go back to Windows?** | Pick **Windows only** in *Settings > Home* (all your open apps stay open), press **`Ctrl+Alt+Shift+Backspace`** at any moment, hold **`Shift`** during sign-in, or uninstall from Windows *Installed Apps*. See [docs/RECOVERY.md](docs/RECOVERY.md). |
| **Do Microsoft Store / UWP apps work?** | **Yes.** Apps that depend on Explorer's immersive shell automatically trigger Explorer quietly in the background without disabling AetherRS. |
| **Why does Windows SmartScreen warn on download?** | AetherRS is an independent open-source project without a paid Authenticode certificate yet. You can verify the official GitHub Actions provenance and SHA-256 checksum below, or compile directly from source. |
| **Does it collect telemetry?** | **Zero telemetry, zero ads, no account required.** Network calls happen only for explicit user actions (checking GitHub releases, weather widget, or package search). |
| **Is everything finished, or are there still rough edges?** | AetherRS is an **actively developed beta**. The core desktop, apps, and safety fallbacks are tested daily, and **every release brings meaningful improvements** — at the same time, edge-case bugs and evolving features are still a natural part of the journey (for example, **AetherRS Store's** online community catalog is marked *Preview · In Development* while local packs and built-in themes already work, and **Windows 10** has not been tested yet). Every bug report and suggestion directly shapes what lands next. |

---

## Installation

### Option 1: Standalone Installer (Recommended)
1. Download **`AetherRS-Setup-0.7.1.exe`** from the [Latest Release](https://github.com/AndroLay/AetherRS/releases/latest).
2. Run the installer — use **Customize** to pick between **AetherRS only**, **Side by side**, or **Apps only**, and select exactly which apps to install.
3. Optional integrity verification:
```powershell
gh attestation verify AetherRS-Setup-0.7.1.exe --repo AndroLay/AetherRS
Get-FileHash AetherRS-Setup-0.7.1.exe -Algorithm SHA256
```

<details>
<summary><b>Silent / Scripted / Multi-PC Install Flags</b></summary>

```powershell
.\AetherRS-Setup-0.7.1.exe --silent --startup --without=calc,camera --set=shell.theme=dark
```

| Flag | Description |
| :--- | :--- |
| `--silent` | Install or upgrade unattended |
| `--dir=<path>` | Custom installation directory |
| `--startup` | Launch AetherRS automatically on sign-in |
| `--alongside` | Run side-by-side with Windows Explorer |
| `--without=<list>` | Exclude specific apps (e.g. `calc,notepad,camera`) |
| `--set=<section.key=value>` | Pre-apply any `settings.ini` option |
| `--restore-point` | Create a Windows System Restore point first |
| `--uninstall` | Cleanly uninstall AetherRS and restore defaults |

</details>

### Option 2: Build from Source
Requires [Rust](https://rustup.rs) (`x86_64-pc-windows-msvc` toolchain) and the
[Visual Studio Build Tools](https://visualstudio.microsoft.com/downloads/) with the C++ tools and a Windows SDK.
Any terminal will do.

```powershell
cargo test --workspace                           # Run all unit & integration tests
cargo build --locked --workspace --exclude aether-files --bins --profile release-abort  # Every program but one
cargo build --locked -p aether-files --bins --release                                   # File Explorer
.\scripts\pack-installer.ps1                     # Bundle standalone AetherRS-Setup.exe
```

---

## Essential Keyboard Shortcuts

<details>
<summary><b>View complete keyboard shortcut reference</b></summary>

| Shortcut | Action |
| :--- | :--- |
| `Win` / `Ctrl+Esc` | Open Start Menu |
| `Win+S` / `Win+Shift+F` | Start Search / Fast File Search |
| `Win+E` / `Ctrl+Shift+Esc` | File Explorer / Task Manager |
| `Win+A` / `Win+N` | Quick Settings / Notification Center & Calendar |
| `Win+V` / `Win+Shift+V` | Clipboard History / Paste as Plain Text |
| `Win+.` | Emoji Picker |
| `Win+D` / `Win+X` | Show Desktop / System Tools Menu |
| `Win+R` | Run Dialog (with history & Tab completion) |
| `Win+Arrow` / `Win+Alt+T` | Snap Window / Auto-Tile Workspace |
| `Win+Shift+S` / `Win+Alt+N` | Snipping Tool / Toggle Notch |
| `Ctrl+Alt+Shift+Backspace` | Emergency Restore Windows Explorer |
| `F1` | Context-Sensitive Guide in every AetherRS app |

</details>

---

## Architecture & Extensibility

AetherRS is built as a modular multi-binary workspace rather than a monolith. If any app exits or crashes, the desktop keeps running; if the shell itself stalls, `aetherboot.exe` detects it and recovers cleanly.

```mermaid
flowchart LR
    Boot["<b>aetherboot.exe</b><br/>Watchdog & Mode Switcher"] -- "supervises" --> Shell["<b>aethershell.exe</b><br/>Dock, Start, Notch,<br/>Quick Settings, Studio"]
    Shell -- "launches" --> Apps["<b>Modular Rust Apps</b><br/>Files, Settings, Photos,<br/>Media, Store, Notepad..."]
    Addons["<b>Themes & Add-ons</b><br/>Data-only manifests & rules"] -- "sandboxed IPC" --> Shell
    Boot -. "automatic fallback" .-> Win["<b>Windows Explorer</b><br/>Untouched & always ready"]
```

| Want to extend AetherRS? | Guide |
| :--- | :--- |
| Understand the internals & IPC | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| Create Themes, Icon Packs & Cursors | [docs/THEMES.md](docs/THEMES.md) |
| Build Widgets & Add-ons (`aether addon`) | [docs/ADDONS.md](docs/ADDONS.md) |
| Push Live Activities to the Notch from scripts | [docs/ISLAND_BLUEPRINT.md](docs/ISLAND_BLUEPRINT.md) |
| Control AetherRS via CLI / MCP / AI Agents | [docs/AI-AGENTS.md](docs/AI-AGENTS.md) |
| Translate AetherRS into your language | [docs/TRANSLATING.md](docs/TRANSLATING.md) |

```powershell
# Example: show live build progress inside the AetherRS Notch
aether-island-ctl push --id build-1 --app cargo --title "Release build" --progress 75
```

---

## Community & Contributing

We are launching **0.7.1** to the broader Windows, Rust, and desktop-customization communities and welcome feedback, bug reports, themes, translations, and PRs!

- **Discussions & Showcase:** [GitHub Discussions](https://github.com/AndroLay/AetherRS/discussions)
- **Bug Reports & Feature Requests:** [GitHub Issues](https://github.com/AndroLay/AetherRS/issues/new/choose)
- **Contributing Guide:** [CONTRIBUTING.md](CONTRIBUTING.md) · [Good First Issues](https://github.com/AndroLay/AetherRS/labels/good%20first%20issue)
- **Security Policy:** [SECURITY.md](SECURITY.md)

## License

Licensed under the [Apache License 2.0](LICENSE). Third-party notices are listed in [NOTICE](NOTICE) and [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).
AetherRS is an independent open-source project and is not affiliated with Microsoft, Apple, or KDE.

