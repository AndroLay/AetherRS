<div align="center">
  <img src="assets/logo/aetherrs-256.png" width="108" alt="AetherRS logo" />
  <h1>AetherRS</h1>
  <p><strong>A lightweight, deeply customizable desktop ecosystem for Windows — written in Rust.</strong></p>
  <p>
    Bringing together the familiarity and compatibility of <strong>Windows</strong>, deep <strong>customization</strong>,
    polished <strong>interactions</strong>, and a native <strong>Rust + Win32 + Direct2D</strong> performance-first architecture.
  </p>

  <p>
    <a href="https://github.com/AndroLay/AetherRS/releases/latest"><img src="https://img.shields.io/github/v/release/AndroLay/AetherRS?style=flat-square&amp;label=Release&amp;color=7C3AED" alt="Latest release" /></a>
    <a href="https://github.com/AndroLay/AetherRS/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/AndroLay/AetherRS/ci.yml?branch=master&amp;style=flat-square&amp;label=CI" alt="CI" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-16A34A?style=flat-square" alt="Apache-2.0 license" /></a>
    <img src="https://img.shields.io/badge/Windows%2011-x64%20%26%20ARM64-0078D4?style=flat-square" alt="Windows 11 x64 and ARM64" />
    <img src="https://img.shields.io/badge/Desktop%20idle-~15--22%20MB-0EA5E9?style=flat-square" alt="Idle desktop memory about 15 to 22 MB" />
    <img src="https://img.shields.io/badge/Installer-16.35%20MB-6366F1?style=flat-square" alt="Installer 16.35 MB" />
  </p>

  <p>
    <a href="https://github.com/AndroLay/AetherRS/releases/latest"><b>Download 0.8.0 Beta</b></a> ·
    <a href="#feature-demos">Feature Demos</a> ·
    <a href="#built-in-app-ecosystem">Built-in Apps</a> ·
    <a href="#performance">Performance</a> ·
    <a href="#installation">Installation</a> ·
    <a href="docs/README.md">Docs</a> ·
    <a href="CHANGELOG.md">Changelog</a>
  </p>

  <picture>
    <source srcset="docs/media/hero.webp" type="image/webp">
    <img src="docs/media/hero.jpg" alt="AetherRS 0.8.0 desktop: a bar at the top, a floating dock that grows under the pointer, Start, and widgets" width="960" />
  </picture>
</div>

> [!NOTE]
> **AetherRS 0.8.0 Beta** is ready to try on **Windows 11 x64**. It is made to run on **Windows 10 22H2 x64** too, but nobody has tested it there yet.
> It never modifies or deletes Windows system files. You can run **AetherRS only**, **Side by side** with Windows Explorer, or **Apps only**, and switch back to Windows at any time without losing your open apps. Found a bug or idea? [Open an issue](https://github.com/AndroLay/AetherRS/issues/new/choose) or join [Discussions](https://github.com/AndroLay/AetherRS/discussions).

---

## Why AetherRS?

Modern Windows ships a heavy web-backed desktop stack across Explorer, Widgets, Search, and Start. **AetherRS** gives you a cohesive, native Rust alternative for the parts you look at and interact with all day — without sacrificing Windows compatibility or forcing you into an all-or-nothing lock-in.

- **Native & Lightweight:** Written in pure Rust against Win32, Direct2D, DirectWrite, and WIC — no Electron, no Chromium, no WebView2 in the shell. On a clean Windows 11, the idle desktop used **15–22 MB** of memory at rest (rising naturally with extra widgets, open panels, or live video wallpapers), compared to **133 MB** for the stock Windows desktop ([how it was measured](#performance)).
- **Deep Customization:** Drag desktop widgets, rearrange taskbar parts with visual previews, start from one of **five ready-made desktops**, tune the glass, and share your own themes, icons and dock styles as one file.
- **Interaction Polish:** Smooth **Dock Magnification**, true **Live Behind-Window Acrylic Glass**, Aether Island / Notch for media, calendar & quick notes, and animations that follow the refresh rate of your screen.
- **Windows-First Compatibility & Safety:** Zero Windows system files are modified. Microsoft Store / UWP apps that need Explorer automatically launch it quietly in the background. A built-in watchdog (`aetherboot`) recovers automatically on crashes, and `Ctrl+Alt+Shift+Backspace` always restores Windows Explorer immediately.
- **Privacy by Default:** Offline-first, zero telemetry, zero ads, no mandatory account. Your searches, notes, clipboard history, and files stay strictly on your machine.

---

## Feature Demos

Every clip below was recorded with **AetherRS 0.8.0** on Windows 11 x64, in a virtual PC with sample files.

<table>
<tr>
<td width="40%" valign="middle">

### Five Desktops to Start From

**Horizon**, **Mist**, **Stratos**, **Dusk** and **Aurora** each set the taskbar, the glass and the widgets in one click. Change anything afterwards, switch any time, and save your own as a file.

You find them in *Settings > Themes*.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/presets.webp" type="image/webp">
    <img src="docs/media/presets.jpg" alt="The five ready-made desktops of AetherRS one after another" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Live Acrylic Taskbar & Dock Magnification

Choose a **Floating Dock**, **Classic Full Bar**, **Segmented Bar**, or **Top Bar + Dock** on any screen edge. Enable **dock magnification** with a smooth wave under the pointer and real-time **Live Behind-Window Acrylic Glass** that refracts open windows behind the bar.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/taskbar.webp" type="image/webp">
    <img src="docs/media/taskbar.jpg" alt="Floating dock with smooth magnification and live behind-window Acrylic glass" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Edit Desktop

Right-click the desktop and open **Edit Desktop** for a full 3-panel visual studio:
- **Left Library:** Desktop Widgets & **Taskbar Parts** with miniature visual previews.
- **Center Stage:** Live interactive desktop preview with grid snapping.
- **Right Inspector:** Real-time Surface Style (Frameless / Glass / Tinted / Solid / Outline), Scale, Opacity, Corners, Accent, and full **Undo / Redo**.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/edit.webp" type="image/webp">
    <img src="docs/media/edit.jpg" alt="Edit Desktop with left library, center live desktop preview, and right properties inspector" width="100%" />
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

### Adaptive Notch / Aether Island

A compact, unobtrusive hub at the top edge of your display for **Media & Lyrics**, **Calendar**, **Quick Notes**, **Focus Timer**, **Downloads**, **Notifications**, and **Live Activities** (scriptable via `aether-island-ctl`). Supports pill, edge-attached hanging notch, or completely off with native corner notification cards.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/notch.webp" type="image/webp">
    <img src="docs/media/notch.jpg" alt="Expanded AetherRS Notch Home: clock, media player, focus timer and system stats" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Quick Settings & Per-App Audio Mixer

Press **Win+A** for instant control over **Wi-Fi**, **Bluetooth**, **VPN**, **Mobile Hotspot** (with inline QR code), **Night Light**, **Do Not Disturb**, **Battery Saver**, **Accessibility**, and an integrated **Core Audio Per-App Volume Mixer** with real application names, icons, and smooth **144 Hz live audio peak meters** with peak hold (idling cleanly when silent or closed).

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

Fast native file manager with **Tabs**, **Split View**, **Color Tags**, **Instant Quick Look (`Space`)** (WIC images, Shell thumbnails, ZIP archive inspector, numbered code/Markdown viewer, folder summaries, and `Left`/`Right` navigation), **Multi-threaded ZIP / TAR.ZST / TAR.XZ**, **File Lock Inspector** (*What's using this file?*), **SHA-256/MD5 Checksum Verifier**, **Batch Rename (`F2`)**, **Smart Conflict Comparison**, and an async bounded-LRU icon pipeline built for folders with thousands of `.exe`/`.msi` files.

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

### Aether Calendar

Month, week, day and year, several calendars with colors, repeats, reminders and tasks. Drag a task onto its time, search with `Ctrl+F`, and open or save `.ics` files.

Everything stays on this PC and no account is needed.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/calendar.webp" type="image/webp">
    <img src="docs/media/calendar.jpg" alt="Aether Calendar with events, tasks and the month" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Photos Gallery & Built-in Editor

Instant photo gallery with date grouping, favorites, folder sidebar, and native support for **SVG** (Direct2D), camera **RAW** preview fallback (`CR2`/`CR3`/`NEF`/`ARW`/`DNG`/`RAF`/`ORF`/`RW2`), **PSD**, **TGA**, **Radiance HDR**, **ICNS**, multi-layer **ICO**, and animated **GIF** frame stepping/PNG export. Press **`Ctrl+E`** for the built-in **Image Editor**: **8-handle Rect & Ellipse Crop**, **Live RGB Histogram + 1-Click Auto Levels**, Light & Color sliders, **1-Click Remove Background & Instant Alpha**, **Arrow/Box/Text Markup**, **Adjust Size & Convert** (`PNG`/`JPG`/`BMP`/`TIFF`/`PDF`), **Batch Export**, `New from Clipboard`, and EXIF/ICC/GPS mini-map inspector.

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

Lightweight native video & audio player featuring a Photos-style **Media Library Gallery** (`All media`, `Videos`, `Music`, `Recent`, and custom folders) with crisp 16:9 thumbnail cards, **Picture-in-Picture (`Ctrl+Shift+P`)**, **A-B Loop**, **Frame-by-Frame Stepping**, **Snapshot Frame PNG (`S`)**, and **Subtitle Sync Offset**.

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

**AetherRS Store** lets you browse curated **Global Themes**, **Icon Themes**, **Cursor Themes**, **Desktop Widgets**, **Notch Styles**, and **Dock Styles** with theme-matched 3-slide previews, 5-swatch color palettes, on-demand WIC screenshot caching, local package installation, File Explorer browsing, and an inline **Bug Reporter**. *(Online catalog sync is currently in development; local packs & built-in themes work today.)*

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
    <img src="docs/media/settings.jpg" alt="AetherRS Settings: Home, Network &amp; internet, Apps and Accessibility" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Notepad (`aethernotepad.exe`)

Instant multi-tab text & Markdown editor (about 2.5 MB of memory) with horizontally scrollable tabs, searchable **45+ themes** & installed system fonts, live Markdown styling with hanging list indents & smart editing, split rendered preview with images & responsive tables, interactive status bar, floating regex Find/Replace, diff view, auto-saved scratch tabs, and PDF export.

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
    <img src="docs/media/taskmgr.jpg" alt="AetherRS Task Manager: processes, performance charts, startup apps and search" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Daily Tools (`aethertools.exe`)

Offline document & utility suite: **multi-tab PDF reader & editor** (Single / Two-Page / Contact Sheet Grid, Table of Contents, bookmarks, reorder/delete/rotate pages, Highlight / Underline / Fill Text / Note / Signature Ink / saved 1-click Stamp Signature / Date Stamp / permanent pixel-burning Redact, diagonal Watermark & Page Numbers, Compress, RC4-128 Password Encrypt, Merge/Split, `New from Clipboard`), **Document Scanner** with auto-crop & offline OCR, incremental **Folder Backup**, and **QR Code** generator/decoder. Everything stays on this PC.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/tools.webp" type="image/webp">
    <img src="docs/media/tools.jpg" alt="Daily Tools: a PDF with pages at the side, a search that marks every hit, and a QR code made while typing" width="100%" />
  </picture>
</td>
</tr>

<tr>
<td width="40%" valign="middle">

### Smart Window Snapping & Tiling

Snap windows cleanly with **`Win + Arrow`** keys or arrange your entire workspace with **`Win + Alt + T`** (Auto Tiling). Neighbors share their edge: pull one and the other follows. **`Win + Z`** shows numbers, so `Win + Z`, `4`, `2` puts a window in its place without the mouse. Snapped windows stay together as a group in **`Alt + Tab`** and on the taskbar.

</td>
<td width="60%">
  <picture>
    <source srcset="docs/media/windows.webp" type="image/webp">
    <img src="docs/media/windows.jpg" alt="Notepad and File Explorer snapped side by side, then resized together at their shared edge" width="100%" />
  </picture>
</td>
</tr>
</table>

---

## Built-in App Ecosystem

AetherRS is modular — pick the full suite or only the tools you want in the installer. Every app works standalone even if you keep the standard Windows desktop.

| Category | Applications | Highlights |
| :--- | :--- | :--- |
| **Desktop & Shell** | `aethershell.exe`, `aetherboot.exe`, `aetherguard.exe`, `aetherwall.exe`, `aetherisland.exe`, `aetherwidgets.exe` | Floating Dock / Classic Bar, Dock Magnification, Live Acrylic Glass, Start Menu, Notch / Island, Quick Settings, Edit Desktop, Workspaces, Clipboard History (`Win+V`), Emoji Picker (`Win+.`), Live Wallpaper (scenes & video with auto game-pause), crash watchdog. |
| **Core Productivity** | `aetherfiles.exe`, `aethernotepad.exe`, `aethersearch.exe`, `aethercopy.exe` | Tabbed File Explorer + Quick Look (`Space`) + tags + checksums + lock inspector + Batch Rename + fast ZIP/ZST/XZ; Multi-tab Markdown Notepad (scrollable tabs, 45+ searchable themes, regex Find/Replace); Instant PC Search with vector icons, sortable Modified/Size & Preview Pane; Smart Copy/Move conflict dialog. |
| **Media & Creation** | `aetherphotos.exe`, `aethermedia.exe`, `aethersnip.exe`, `aethercam.exe`, `aetherrecorder.exe` | Photos Pro (SVG, RAW preview, PSD/TGA/HDR/ICNS/GIF, histogram, cutout, markup, batch convert); Media Player Pro (Library Gallery, PiP, A-B Loop, Snapshot PNG, subtitle sync); Snipping Tool Pro (Pin to Screen, Pixelate, Step Callouts, Text Labels, Crop, Beautify, OCR & recording); Camera; Sound Recorder Pro (Trim & Cut, Timestamp Markers, Auto-Normalize, M4A/WAV). |
| **System & Optimization** | `aethersettings.exe`, `aethertaskmgr.exe`, `aethercleanup.exe`, `aethergov.exe`, `aethervolmixer.exe` | Unified Settings; Task Manager; 5-tab Disk Cleanup (Developer stale estimates & categorical treemap); Adaptive Resource Governor (EcoQoS + memory/GPU priority); Per-App Volume Mixer with live 144 Hz peak meters; sleep and wake diagnostics (`aether wake`). |
| **Everyday & Personalization** | `aetherstore.exe`, `aethercalc.exe`, `aetherclock.exe`, `aethercalendar.exe`, `aethertools.exe`, `aether.exe`, `aether-island-ctl.exe` | AetherRS Store (Preview, WIC screenshot cache); Calculator (Standard, Scientific, Programmer, Graphing, Unit/Currency); Clock (Focus, Timers, Alarms, Stopwatch, World Clock); Aether Calendar (events, tasks, and reminders on this PC, without an account); Daily Tools (multi-tab PDF Fill & Sign / Redact / Compress / Encrypt, Scan/OCR, Backup, QR); CLI & AI/MCP bridge (`aether`); Scriptable Notch CLI. |

---

## Performance

Measured with AetherRS 0.8.0 and the stock Windows desktop on the same clean Windows 11 virtual PC (VMware Workstation Pro with pure AMD-V, 4 vCPU, 6.5 GB RAM, virtual NVMe, build 26100), reverting to the identical snapshot before each side. Full methodology, process breakdown, and limits are in [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

| At rest *(60 s sample)* | Windows desktop | AetherRS only *(45 s / 60 s settle)* | AetherRS only, 8 widgets |
| :--- | :---: | :---: | :---: |
| **Memory of the desktop** *(private working set)* | 133.3 MB | **21.7 MB** / **14.9 MB** | **22.0 MB** |
| **Processor time of the desktop** *(of one core)* | 0.62% | **0.34%** | 1.64% |

The memory is where AetherRS saves most (~6–9× lower than the stock Windows desktop at rest). During active use, desktop memory naturally rises higher as you add more widgets, open panels (Start, Quick Settings, Notch, Edit Desktop), enable live video wallpapers, or keep many taskbar previews cached — and drops back down once panels close or settle. Idle CPU stays below Windows on the default desktop, while live-graph widgets (CPU/network) draw continuously and cost more.

"Desktop" means every program that belongs to it: Explorer, Start, Search, Widgets and their helpers on one side; every running `aether*` program plus Windows `ShellHost.exe` on the other. In **Side by side** and **Apps only** modes, the Windows desktop stays running on top.

| Opening an app *(median of 3)* | Windows: seen / ready | AetherRS: seen / ready | Memory |
| :--- | :---: | :---: | :---: |
| **File Explorer** | **0.46 s** / 1.63 s | 0.48 s / **1.22 s** | 56.8 → **16.5 MB** |
| **Photos** *(gallery + editor)* | 0.72 s / 1.47 s | **0.08 s** / **0.14 s** | 55.6 → **20.8 MB** |
| **Settings** | 0.80 s / 0.82 s | **0.17 s** / **0.22 s** | 58.9 → **22.4 MB** |
| **Notepad** *(Markdown)* | 0.57 s / 1.26 s | **0.06 s** / **0.11 s** | 24.1 → **2.4 MB** |
| **Calculator** | 0.71 s / 1.46 s | **0.05 s** / **0.06 s** | 43.3 → **3.0 MB** |
| **Task Manager** | — | **0.06 s** / **1.09 s** | **13.2 MB** |

The installer with all 28 programs and seven languages is **16.35 MB** (down from 38.76 MB in 0.7.1) and installs silently in **10 seconds**.

Measured with 0.7 on a laptop: packing a folder of 1.1 GB as ZIP takes about 3 seconds (71 in Windows Explorer), and Disk Cleanup looks through 777,000 files in 3.1 seconds.

---

## Trust, Safety & Transparency

| Question | Honest Answer |
| :--- | :--- |
| **Does it modify Windows system files?** | **No.** AetherRS installs into `%LOCALAPPDATA%\AetherRS` as a normal user-mode application suite. Windows Explorer is never patched or deleted. |
| **What happens if Windows Explorer stays running?** | Running in **Side by side** mode, **Apps only** mode, or launching Microsoft Store / UWP apps that require Explorer introduces a modest extra memory/CPU cost from Windows' own `explorer.exe` and shell hosts. **Why this is worth it:** you keep full compatibility with Store apps, third-party shell extensions, instant switching back and forth without closing open windows, and zero risk to Windows stability. For the lowest memory footprint, **AetherRS only** lets AetherRS run on its own and only wakes Explorer on demand when an app genuinely needs it. |
| **How do I go back to Windows?** | Pick **Windows only** in *Settings > Home* (all your open apps stay open), press **`Ctrl+Alt+Shift+Backspace`** at any moment, hold **`Shift`** during sign-in, or uninstall from Windows *Installed Apps*. See [docs/RECOVERY.md](docs/RECOVERY.md). |
| **Do Microsoft Store / UWP apps work?** | **Yes.** Apps that depend on Explorer's immersive shell automatically trigger Explorer quietly in the background without disabling AetherRS. |
| **Why does Windows SmartScreen warn on download?** | AetherRS is an independent open-source project without a paid Authenticode certificate yet. You can verify the official GitHub Actions provenance and SHA-256 checksum below, or compile directly from source. |
| **Does it collect telemetry?** | **Zero telemetry, zero ads, no account required.** AetherRS goes online for its own updates (GitHub, at most twice a day), for updates of your apps (once a day), for calendars you connect, and for widgets that need it, such as the weather. The checks for updates can be switched off. The [list](docs/ARCHITECTURE.md#your-data) says what is asked and where. |
| **Is everything finished, or are there still rough edges?** | AetherRS is an **actively developed beta**. It is used every day, and there are still bugs. What we know about is in [known issues](docs/known-issues.md): for example, the online catalog of the Store is not open yet, and Windows 10 has not been tested. Every bug report and suggestion directly shapes what lands next. |

---

## Installation

### Option 1: Standalone Installer (Recommended)
1. Download **`AetherRS-Setup.exe`** from the [Latest Release](https://github.com/AndroLay/AetherRS/releases/latest).
2. Run the installer — use **Customize** to pick between **AetherRS only**, **Side by side**, or **Apps only**, and select exactly which apps to install.
3. Optional integrity verification:
```powershell
gh attestation verify AetherRS-Setup.exe --repo AndroLay/AetherRS
Get-FileHash AetherRS-Setup.exe -Algorithm SHA256
```

<details>
<summary><b>Silent / Scripted / Multi-PC Install Flags</b></summary>

```powershell
.\AetherRS-Setup.exe --silent --startup --without=calc,camera --set=shell.theme=dark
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
| `Win+D` / `Win+X` | Show Desktop / quick links menu |
| `Win+R` | Run Dialog (with history & Tab completion) |
| `Win+Arrow` / `Win+Alt+T` | Snap Window / Auto-Tile Workspace |
| `Win+Shift+S` / `Win+Alt+N` | Snipping Tool / Toggle Notch |
| `Ctrl+Alt+Shift+Backspace` | Emergency Restore Windows Explorer |
| `F1` | A short guide in nearly every AetherRS app |

</details>

---

## Architecture & Extensibility

AetherRS is a set of small programs instead of a large one. Each does one job and starts only when it is needed. If an app stops, the desktop goes on; if the desktop itself stops answering, `aetherboot.exe` starts it again or brings the Windows desktop back.

```mermaid
flowchart LR
    Boot["<b>aetherboot</b><br/>starts and watches"] -- "starts again<br/>if it stops" --> Shell["<b>aethershell</b><br/>taskbar, Start, notch,<br/>Quick Settings, widgets"]
    Shell -- "opens" --> Apps["<b>Apps</b><br/>Files, Settings, Photos,<br/>Calendar, Notepad, ..."]
    Scripts["<b>Your scripts and add-ons</b><br/>run outside AetherRS"] -- "a line of text<br/>over a local pipe" --> Shell
    Boot -. "if AetherRS can't run" .-> Win["<b>Windows desktop</b><br/>unchanged"]
```

The code is one Cargo workspace in three layers. A layer never uses one above it, and no program uses the code of another. A check in every pull request makes sure of that.

```mermaid
flowchart BT
    Core["<b>Foundation</b> · crates/aether-core<br/>windows, drawing, settings files, languages"]
    Shared["<b>Shared crates</b> · crates/*<br/>search, window frame, notch and widgets, archives, calendar files, ..."]
    AppsL["<b>Programs</b> · apps/*<br/>desktop, File Explorer, Settings, studio, utilities, Store, command line"]
    AppsL --> Shared
    AppsL --> Core
    Shared -- "where they need Windows" --> Core
```

| Want to extend AetherRS? | Guide |
| :--- | :--- |
| Browse every feature, app, widget & Settings page | [docs/FEATURES.md](docs/FEATURES.md) |
| See how the parts work together | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| Find the code of a part | [docs/REPO_MAP.md](docs/REPO_MAP.md) |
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

**0.8.0** is a beta that is used every day. We welcome feedback, bug reports, themes, translations, and PRs!

- **Discussions & Showcase:** [GitHub Discussions](https://github.com/AndroLay/AetherRS/discussions)
- **Bug Reports & Feature Requests:** [GitHub Issues](https://github.com/AndroLay/AetherRS/issues/new/choose)
- **Contributing Guide:** [CONTRIBUTING.md](CONTRIBUTING.md) · [Good First Issues](https://github.com/AndroLay/AetherRS/labels/good%20first%20issue)
- **Security Policy:** [SECURITY.md](SECURITY.md)

## License

Licensed under the [Apache License 2.0](LICENSE). Third-party notices are listed in [NOTICE](NOTICE) and [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).
AetherRS is an independent open-source project and is not affiliated with or endorsed by any operating system vendor or third-party desktop project. All trademarks and product names belong to their respective owners.
