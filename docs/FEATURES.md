# AetherRS 0.8.0 — Complete Feature & Settings Reference

A single, concise catalog of every feature, built-in application, desktop widget, CLI command, and **Settings** page available in **AetherRS 0.8.0** (28 modular native Rust binaries, 7 languages with `6,220` translated entries, `16.35 MB` installer).

---

## Contents

1. [Operating Modes & Recovery](#1-operating-modes--recovery)
2. [Desktop Shell, Taskbar, Notch & Window Management](#2-desktop-shell-taskbar-notch--window-management)
3. [42 Built-in Desktop Widgets](#3-42-built-in-desktop-widgets)
4. [Built-in Applications (16+ Apps)](#4-built-in-applications-16-apps)
5. [Complete AetherRS Settings Reference (12 Categories, 40+ Pages)](#5-complete-aetherrs-settings-reference-12-categories-40-pages)
6. [CLI, Automation & AI/MCP Bridge](#6-cli-automation--aimcp-bridge)

---

## 1. Operating Modes & Recovery

| Mode | What runs | Best for |
| :--- | :--- | :--- |
| **AetherRS only** | AetherRS replaces the Windows desktop (~17 MB desktop memory at rest); launches Explorer quietly only when a Store/UWP app needs it. | Lowest memory & cleanest look |
| **Side by side** | AetherRS and Windows Explorer run together. | Testing or instant switching |
| **Apps only** | Windows desktop & taskbar stay; only chosen AetherRS apps run. | Using specific apps without changing the shell |

- **Instant Recovery:** Press **`Ctrl+Alt+Shift+Backspace`** anytime, hold **`Shift`** during sign-in, choose *Settings > Home > Switch to Windows*, or let the crash watchdog (`aetherboot.exe` / `aetherguard.exe`) recover automatically (entering Safe Mode on repeated crashes without touching Windows system files).

---

## 2. Desktop Shell, Taskbar, Notch & Window Management

- **5 Ready-Made Desktops (*Settings > Personalisation > Themes*):** **Horizon**, **Mist**, **Stratos**, **Dusk**, and **Aurora** apply taskbar, glass, and widgets in one click while keeping your own widgets and offering instant *Previous look* rollback.
- **Taskbar, Dock & Top Bar:**
  - Layouts: **Floating Dock**, **Classic Full Bar**, **Segmented Bar**, and **Top Bar + Dock** (dock at bottom, left, or right; optional floating top bar & grouped top bar plates).
  - **9 Built-in Dock Styles** + exportable `.aetherpack` dock/icon/theme packs.
  - **Dock Magnification** (Subtle / Full, custom scale, radius, curve, speed, lift, neighbor effect, fixed vs dynamic length), **Live Behind-Window Acrylic Glass**, **Light Glass** mode, custom Start icon, custom accent border, monospace numbers, Roman/numeric virtual desktop switcher, and **per-screen taskbar arrangements**.
  - Visibility modes: *Always visible*, *Auto hide*, *Dodge windows*, and *Windows can cover* (independent for Top Bar & Dock), plus automatic fullscreen detection for games and video.
  - Taskbar previews with **Snap Group** restoration, `Shift+Click` (new instance), `Ctrl+Shift+Click` (as administrator), `Shift+Right-Click` (window system menu), and per-app *Change icon* & *Show on all desktops*.
- **Edit Desktop (3-Panel Visual Studio):** Click any widget, dock, top bar, or taskbar part to edit surface style (*Frameless / Glass / Tinted / Solid / Outline*), scale, opacity, corners, colors, layout design, and per-part options — with grid snapping, **Undo / Redo**, and full keyboard arrangement (`Tab`, arrows, `Ctrl+Up/Down`, `Del`, `Ctrl+Tab`).
- **Start Menu & Search (`Win` / `Win+S`):** Fuzzy search across apps, Windows admin tools (Device Manager, Services, Registry Editor, Event Viewer, Disk Management, etc.), Settings pages, local files, math, unit conversions, and `>` commands; *More options* below *Open* for Run as administrator, Open location, Pin, or Uninstall; full power menu (*Sign out*, *Switch user*, *Hibernate*, *Restart to Recovery/UEFI*).
- **Adaptive Notch / Aether Island (`Win+Alt+N`):** Compact top-edge hub (pill, hanging notch, or off) with Media & LRCLIB Lyrics, Focus Timer, Calendar, Quick Notes, Downloads, grouped Notifications (with *Hide from recordings* option), Shelf, and scriptable Live Activities (`aether-island-ctl.exe`).
- **Quick Settings (`Win+A`):** Wi-Fi, Bluetooth, VPN, Mobile Hotspot with inline **QR code**, Night Light, Do Not Disturb, Battery Saver, Accessibility, external monitor brightness (DDC/CI), microphone picker/mute, and integrated Per-App Volume Mixer.
- **Smart Snapping, Shared-Edge Tiling & Workspaces:**
  - `Win+Arrow` snapping, `Win+Alt+T` Auto-Tiling, **`Win+Z` numbered Snap Layouts** (including 70/30) with window picker for empty slots.
  - **Shared-Edge Resize:** drag a shared edge and neighboring snapped windows follow (`Alt` to resize only one).
  - **Task View / Virtual Desktops:** per-desktop wallpapers, *Show on all desktops*, and 6 `Alt+Tab` switcher styles (preserving snap groups).
- **Shell Utilities & Triggers:** Clipboard History (`Win+V` / `Win+Shift+V` plain text), Emoji Picker (`Win+.`), Run Dialog (`Win+R` with history & Tab completion), 9 screen corner/edge hot triggers, on-screen lock/touchpad/airplane OSD indicators, and Windows high-contrast theme support.

---

## 3. 42 Built-in Desktop Widgets

Zero CPU/draw overhead when covered by windows; live graphs pause when hidden. All widgets support multiple designs, scales, surfaces, and screen-edge anchoring (`widgets.ini`).

| Category | Widgets |
| :--- | :--- |
| **Clock (5)** | Digital Clock (with large poster & optional weather), Flip Clock (split-flap animation), Analog Clock, World Clocks, Focus Timer |
| **Calendar (6)** | Monthly Calendar, Today, This Week, Upcoming Agenda, Up Next, Year Progress |
| **System (11)** | System Monitor (card / strip / lines / blocks), CPU (per-core), Memory, GPU, Busiest Apps (top 5), Network (live curve), Storage (compact & full), Battery & Power, Battery Ring, This PC, Developer Info |
| **Work (9)** | To Do (synced with Aether Calendar), Quick Search, Quick Notes, Sticky Note, Quick Launch, Folders, Recent Files, Recycle Bin, Notifications |
| **Media (5)** | Now Playing, Mini Player (slim auto-hide bar), Photos, Sound, Quick Controls |
| **World (6)** | Weather, News, Markets, Sports, Moon Phase, Daily Thought |

---

## 4. Built-in Applications (16+ Apps)

| App (`Binary`) | Key Features & Shortcuts |
| :--- | :--- |
| **File Explorer** (`aetherfiles.exe`) | Tabs (`Ctrl+T`), Split View, Color Tags, **Instant Quick Look (`Space`)** (WIC images, Shell thumbnails for PDF/video/Office/PSD/RAW, ZIP archive inspector, scrollable numbered code/Markdown, folder summary, `Left`/`Right` navigation), **Batch Rename (`F2`)**, multi-threaded ZIP / TAR.ZST / TAR.XZ, **Mount/Eject** `.iso`/`.img`/`.vhd`/`.vhdx`, **WSL Linux** sidebar (lazy-started), *Unblock* internet files, File Lock Inspector (*What's using this file?*), SHA-256/MD5 checksums, and full `F6` keyboard navigation. |
| **Fast File Search** (`aethersearch.exe`) | Instant indexed PC search (`Win+Shift+F`), category vector icons, hover quick actions (*Open*, *Reveal*, *Copy Path*), sortable `Modified` & right-aligned tabular `Size` columns, unified `User \| All PC` pill, newest-first empty state, query match highlighting, two-tone paths, and toggleable **Preview Pane**. |
| **Copy Progress** (`aethercopy.exe`) | Queue-aware file copy/move (takes turns on HDD/USB, parallel on SSD/network, *Start now*), speed graph, pause/resume, and Smart Conflict Comparison (*Replace only if newer*). |
| **Daily Tools** (`aethertools.exe`) | **PDF Reader & Editor Pro:** multi-tab (`Ctrl+Tab`, `Ctrl+W`), Single / Two-Page Book / Contact Sheet Grid views, 4-tab sidebar (`Pages`, `TOC` outline, `Marks`, `Hits`), per-page reorder/delete/rotate/bookmark, **Markup & Fill & Sign** (`Highlight`, `Underline`, `Fill Text`, `Sticky Note`, `Sign` freehand ink, saved 1-click `Stamp Signature`, `Stamp Today's Date`, permanent pixel-burning `Redact`), diagonal **Watermark** & automatic **Page Numbers (`1 / N`)** on save (`Ctrl+S`), **Compress PDF** (`Balanced`/`Compact`/`Small`), ISO 32000-1 RC4-128 **Password Encryption**, Merge/Split, `New from Clipboard` (`Ctrl+N`), and drag-and-drop images to PDF.<br>**Document Scanner & OCR:** WIA 2.0 scan, clipboard import, auto-crop edge detection, offline Windows OCR.<br>**Backup:** safe incremental personal folder backup to external drives.<br>**QR Code:** inline Wi-Fi/Text generator + decoder (file, drop, clipboard, screen). |
| **Photos Pro** (`aetherphotos.exe`) | Fast gallery with date grouping, favorites, side-by-side 2-photo Compare, and Undo Delete.<br>**Formats:** WIC formats + native Direct2D **SVG**, camera **RAW** preview fallback (`CR2`/`CR3`/`NEF`/`ARW`/`DNG`/`RAF`/`ORF`/`RW2`), **PSD**, **TGA**, **Radiance HDR**, **ICNS**, multi-layer **ICO**, and persistent-canvas animated **GIF** (up to 120 frames with Play/Pause/Step & Export Frame PNG).<br>**Editor (`Ctrl+E`):** 8-handle `Rect \| Ellipse` crop, straighten/rotate/flip, live **RGB/Luminance Histogram** + 1-click **Auto Levels**, Light/Color/Sharpness/Sepia sliders, filters, **Arrow / Box / Text Markup**, 1-click **Remove Background** & **Instant Alpha** cutout (transparent PNG), **Adjust Size & Convert** (`px`/`cm`/`in`, DPI, `PNG`/`JPG`/`BMP`/`TIFF`/`PDF` with quality & live size estimate), **Batch Export**, `New from Clipboard` (`Ctrl+N`), strip EXIF/GPS toggle, and EXIF/Lens/ICC/GPS mini-map Inspector (`Alt+Enter`). |
| **Snipping Tool Pro** (`aethersnip.exe`) | Region, Window, Full-screen, delayed capture (3s/5s), screen recording, offline OCR (`Ctrl+T`), and Eyedropper (`C`).<br>**Studio Editor:** **Pin to Screen (`Ctrl+P`)** always-on-top floating window (drag, scroll opacity `30%–100%`, right-click/Esc close), **Pixelate/Blur** censor brush, numbered **Step Callouts** (`1, 2, 3...`), ClearType **Text Label** pills, interactive **Crop**, 1-click **Beautify** (rounded frame + shadow + Aurora backdrop), Pen/Highlighter/Arrow/Box/Eraser, and full **Undo/Redo** (`Ctrl+Z`/`Ctrl+Y`). |
| **Media Player Pro** (`aethermedia.exe`) | D3D11 + Media Foundation video/audio player with **Visual Library Gallery** (`All media`, `Videos`, `Music`, `Recent`, custom folders), `.m3u/.m3u8` playlists, `.srt/.vtt` subtitles, multi-audio track switching, aspect ratios, speed (`0.25x–2x`), **Picture-in-Picture (`Ctrl+Shift+P` / `Ctrl+M`)** 16:9 floating corner mode, **A-B Loop (`Shift+[`, `Shift+]`, `\`)** with highlighted seekbar span, **Frame Stepping (`.` / `,`)**, **Snapshot PNG + Clipboard (`S`)**, and **Subtitle Sync Offset (`Alt+Left`/`Alt+Right`/`Alt+0`)**. |
| **Sound Recorder Pro** (`aetherrecorder.exe`) | WASAPI mic / PC loopback / mixed karaoke / voice recording to M4A/AAC (`Ctrl+R`), playback speed (`0.5x–2x`), **Waveform Trim & Cut (`I` / `O` / `Save Trim`)**, **Timestamp Markers (`M`)** during recording & playback with clickable amber pins and `[`/`]` jump, 1-click **Auto-Normalize (-1 dB)**, and **M4A ↔ WAV** export. |
| **Notepad** (`aethernotepad.exe`) | ~2.5 MB multi-tab text & Markdown editor with horizontally scrollable tab strip (unsaved dot, middle-click close), searchable Settings popup (**45+ themes** & all installed Windows fonts), live Markdown styling with hanging list indents, smart list continuation & selection auto-wrap, `Centered \| Full Width` toggle, Split / Preview modes with images & tables, interactive status bar (zoom/encoding/CRLF/syntax + selection stats), floating Find/Replace (Case / Whole Word / Regex), Diff view, auto-saved scratch tabs, and PDF export. |
| **Volume Mixer** (`aethervolmixer.exe`) | Core Audio per-app volume sliders, mute toggles, speaker & microphone selector, and smooth **144 Hz live audio peak meters** with peak hold (0% idle when closed or silent). |
| **Task Manager** (`aethertaskmgr.exe`) | Process list (sortable, searchable, copy command line, save memory dump, Efficiency Mode / EcoQoS, *Restart app*), live CPU/RAM/Disk/Network/GPU performance charts, Startup Apps, Services, and Users (disconnect/sign out). |
| **Disk Cleanup** (`aethercleanup.exe`) | 5-tab storage suite: **Disk Cleanup** (safe default Recycle Bin unchecked + `Permanent` badge), **Developer** (build/package caches with `Active`/`Stale >14d` badges, drive scope, & estimated stale size), **Applications** (searchable/sortable installed apps + Uninstall), **Storage Usage** (color-coded stacked bar), and **Disk Map** (interactive categorical treemap + duplicate finder). |
| **Aether Calendar** (`aethercalendar.exe`) | Offline Month / Week / Day / Year (`Y`) calendar with multiple colored calendars, recurring events, reminders, **Tasks** (natural input like `Call Sam 15m #home !high`, synced with To Do widget), drag-to-schedule, **Focus Time** integration, `Ctrl+F` search, `.ics` import/export with Undo, and optional Google/Microsoft/iCloud/Nextcloud sync. |
| **Clock** (`aetherclock.exe`) | Focus Sessions, Timers, Alarms, Stopwatch, and World Clock (`data/cities.txt`). |
| **Calculator** (`aethercalc.exe`) | Standard, Scientific, Programmer, Graphing, and Unit / Currency Converter. |
| **Camera** (`aethercam.exe`) | Fast native webcam capture & video recording. |
| **Live Wallpaper** (`aetherwall.exe`) | Low-RAM shader/gradient scenes & video wallpapers with automatic pause when covered, fullscreen, or on battery. |
| **AetherRS Store** (`aetherstore.exe`) | Curated Global Themes, Icon Packs, Cursor Packs, Widgets, Notch Styles & Dock Styles with theme-matched 3-slide previews, 5-swatch color palettes, on-demand Windows WIC screenshot cache (40 MB LRU), local `.aetherpack`/`.aetheraddon` install, and Bug Reporter. |
| **Resource Governor** (`aethergov.exe`) | Adaptive EcoQoS & memory/GPU throttling for background apps with per-app *Never slow down* exclusions and game pause. |

---

## 5. Complete AetherRS Settings Reference (12 Categories, 40+ Pages)

Unified Settings (`aethersettings.exe`) covers both **AetherRS** and core **Windows** controls with instant live search (`Ctrl+F`) across every page and a contextual Guide (`?` / `F1`).

### 1. Home
- **Home (`home`):** Operating mode (*AetherRS only / Side by side / Apps only*), quick jump to *Customize desktop* (Edit Desktop), *Check for updates*, *Back up settings* / *Restore from backup* (`.aether` file), *Restore points*, and *Switch to Windows*.
- **Set up AetherRS (`setup`):** Step-by-step first-run appearance & app picker.
- **Guide (`guide`):** Quick one-line how-tos for every app.
- **What's new (`news`):** Six-point highlight summary of the current release.
- **What changed (`history`):** Audit log of every setting change (timestamp + source program) with 1-click undo or full theme rollback.

### 2. System (`pc`)
- **Power & system (`system`):** Battery health, power plan/sleep, Notifications & Focus sessions, Save memory options, *Settings open in AetherRS*, links to Windows tools (Computer Management, Optional features, Startup apps, Windows Security, Recovery), AetherRS folder, Log file, Diagnostic report, and Licenses.
- **Display & sound (`display`):** Multi-monitor layout, *Show screen numbers*, HDR switch, Night light (with *Pause in design apps*), resolution/scaling, external monitor brightness, default speaker & microphone picker, Volume Mixer, and sound controls.
- **Storage & Disk Cleanup (`storage`):** Per-drive storage breakdown (by category & installed apps), quick cleanup categories (Temp, Browser/App caches, Thumbnails, Recycle Bin, Windows Update, Delivery Optimization, Developer caches), preview & clean, and link to Disk Map & Duplicates.
- **Multitasking & windows (`windows`):** Auto-tiling, Snap Layouts, Virtual desktops & `Alt+Tab` styles, **Apps with their own place** (per-app window rules), Apps needing Windows desktop, **9 Screen corners & edges** hot actions, custom shortcuts, live shortcut status, and **per-shortcut disable toggles** (so external tools can claim any key).
  - **Problem reports (`crashes`):** Read, copy, delete, or report AetherRS crash dumps (nothing sent automatically).
- **Performance (`performance`):** Live CPU, Memory, GPU/VRAM, Disk, Background processes, Startup impact, Resource Governor strength, *Background work waits while a game runs*, *Optimize now* / *Undo*, *Save processor/graphics power*, check interval, and *Never slow down an app* exclusions.
  - **What AetherRS uses (`cost`):** On-demand CPU & RAM breakdown per AetherRS binary and desktop surface (taskbar, notch, widgets).
- **About (`about`):** Hardware overview (CPU, RAM, GPU, Storage), Device & Windows specifications (BIOS/UEFI, Motherboard, DirectX, TPM, Secure Boot, Activation), *Rename this PC*, *Copy specifications*, and links to Environment Variables, Advanced System Settings, Device Manager, and System Information.
- **All settings of Windows (`winall`):** Direct searchable index to every native Windows Settings page.

### 3. Bluetooth & devices (`devices`)
- **Bluetooth (`net_bluetooth`):** Scan, pair, connect, disconnect, and manage headphones, controllers, mice, phones, and Swift Pair.
- **Printers & devices (`printers`):** Add printer (USB/Wi-Fi/Bluetooth/3D/IP), quick zero-margin receipt/label/photo paper sizes (`58mm`, `80mm`, `100×150mm`, `4×6 in`), taskbar printer icon, Print Server Properties, vendor apps, and driver manager.
- **Mouse & keyboard (`input`):** Pointer speed, double-click speed, vertical/horizontal scroll lines, focus-follows-mouse delay, key repeat delay & speed, text cursor width & blink rate, and Windows 11 24H2+ **Touchpad** settings (speed, sensitivity, taps, scrolling, zoom).
- **Mobile devices, AutoPlay & USB (`devices_usb`):** USB hubs/controllers and Phone Link / mobile device settings.

### 4. Network & internet (`network`)
- **Wi-Fi (`net_wifi`):** Connect/disconnect networks, signal/security details, metered connection switch, and diagnostics.
  - **Manage known networks (`net_wifi_known`):** Inspect or forget saved Wi-Fi profiles.
- **Ethernet (`net_ethernet`):** Link status, network profile (Public/Private), IP & DNS assignment, metered cable toggle, adapter properties (IPv4/IPv6/Gateway/DNS/MAC), and copy details.
- **VPN (`net_vpn`):** Connect, disconnect, add, and manage VPN profiles.
- **Mobile hotspot (`net_hotspot`):** Toggle hotspot, edit SSID/password/band, upstream adapter, power saving, and live QR code.
- **Proxy, Flight Mode & Diagnostics (`net_proxy`):** Flight Mode, auto-detect proxy, PAC script URL, manual proxy & bypass list, Dial-up, and network diagnostics.

### 5. Personalisation (`personal`)
- **Background (`background`):** Per-screen or all-screens wallpaper picker, solid color, Slideshow folder, and **Live Wallpaper** (built-in scenes, video playlist, follow time of day, shuffle, fit, battery toggle, match Windows wallpaper).
- **Themes (`themes`):** Apply the 5 ready-made desktops (**Horizon**, **Mist**, **Stratos**, **Dusk**, **Aurora**), apply/save/share Global Themes, Icon Packs, Cursor Packs, and Dock Styles, with *Previous look* restore.
- **Colors & appearance (`appearance`):** Dark / Light / Auto day-night theme (also syncing Windows apps), Accent color + custom color picker, **Glass effect** & **Light Glass**, **Language** switcher (7 languages), Fonts, Lock screen, and Notification sound scheme.
- **Start & input (`search`):** *Windows key opens AetherRS Start*, layout presets, Fast File Search options (*Leave out caches and packages*), Run history management, Start usage ranking, and Touchpad gestures.
- **Taskbar, dock & top bar (`dock`):** *Arrange the taskbar*, Style (*Floating Dock / Classic / Segmented / Top Bar + Dock*), Edge & Dock position (bottom/left/right), **Per-screen taskbar arrangement**, **Screen of the taskbar**, Visibility & independent Top Bar visibility/show delay/edge activation, **Dock Magnification** (mode, scale, radius, curve, speed, lift, neighbor, base icon size, fixed vs dynamic length, reset), Color & transparency (custom border, floating top bar distance, grouped top bar), Items (custom Start picture, alignment, running-app mark side, separate pills, small icons, CPU/RAM pill, search bar width, virtual desktops, weather, Caps/Num/Scroll Lock indicators, window previews, volume sound), and Clock & date (seconds, monospace numbers).
- **Notch (`notch`):** Enable/position, hover-to-open, keep line visible, media auto-show & size while playing, LRCLIB lyrics, notification popups, *Hide notifications from recordings*, notification sounds (mute / custom `.wav` / preview / reset), Downloads progress tracking, and fullscreen behavior.
  - **Notch look (`notch_edit`):** Full visual customizer for shape, corner curves, width/height, offset, padding, card gap, background/custom color/opacity, accent color, outline, backdrop dim, animation, text/icon scale, Home cards (Clock, Media, Timer, System, Quick Note), and toggle/reorder/rename pages (Home, Downloads, Shelf, Timer, Notes, Notifications, Calendar, Custom).
- **Widgets (`widgets`):** Enable/disable desktop widgets, disable/enable Windows built-in widgets, *Add and arrange widgets* (Edit Desktop), Snap to grid, Weather/News/Markets/Sports sources, Photos widget folder, ready-made layouts (*Productivity*, *Power user*, *Default*), and direct `widgets.ini` editor.
- **Calendar (`calendar`):** Open Aether Calendar, meeting reminders, connect/sync/sign out of Google Calendar, Outlook/Microsoft 365, and `.ics` calendars (iCloud, Nextcloud, URL), and custom OAuth client IDs.
- **Workspaces (`workspaces`):** Manage virtual desktops, per-desktop wallpaper assignment, and workspace switching behavior.

### 6. Apps (`programs`)
- **Installed apps (`installed`):** Searchable, filterable (by drive & category), sortable app manager with size/version/uninstall, **Install an app via WinGet**, and links to Startup, Optional features, Offline maps, Apps for websites, Video playback, Execution aliases, and Background permissions.
- **Default apps (`default_apps`):** Assign default browser, protocols, and file extensions, plus 1-click assignment for AetherRS Photos, Media Player, and Notepad, and icon-cache refresh.
- **System Apps (`apps`):** Toggle/install each built-in AetherRS app (including Aether Calendar & Daily Tools), screenshot folder path, default app triggers, and *Replace Ctrl+Shift+Esc Task Manager*.
- **File Explorer (`files`):** Default folder handler (*Open folders from other apps*), appearance, tags button, default terminal app (plus custom terminals), and Windows Explorer compatibility options.
- **Store & Add-ons (`addons`):** Manage installed add-ons, remove entries, and control per-add-on permissions (widgets, notch cards, link opening, notifications).

### 7. Accounts (`accounts`)
- **Accounts (`accounts`) & Your info (`acc_your_info`):** Profile picture & account type, user folder, Credential Manager, user accounts (`netplwiz`), and AetherRS settings backup/restore.

### 8. Time & language (`time`)
- **Time & language (`time`):** Set time/sync now, time zone, 12/24-hour & regional formats, taskbar clock link, Aether Clock, and system/AetherRS language.

### 9. Gaming (`gaming`)
- **Gaming (`gaming`):** Game Mode, Xbox Game Bar toggle, Captures location, Hardware-Accelerated GPU Scheduling (HAGS), and per-app GPU preferences.

### 10. Accessibility (`access`)
- **Accessibility (`access`):** Text size, Mouse pointer size, Notification stay duration, contrast theme following, and calm/reduced-motion options.

### 11. Privacy & security (`privacy`)
- **Privacy & security (`privacy`):** Windows Security status, **Active camera & microphone apps** (live Windows ConsentStore check), Developer Mode switch, Windows app permissions, and diagnostics/suggestions toggles.

### 12. Windows Update (`updates`)
- **Windows Update (`updates`) & Update history (`update_history`):** Check/install Windows updates, restart to finish, pause/active hours, **App updates** (bulk *Update all apps* via WinGet), Microsoft Store updates link, and full installed update history.

---

## 6. CLI, Automation & AI/MCP Bridge

### `aether.exe` (Command-Line Interface)
- **Window & File Control:** `aether open [path] [--tab|--window]`, `aether windows`, `aether selection`, `aether select <paths>`
- **Diagnostics & Monitoring:**
  - `aether doctor [--repair] [--bundle] [--json]` — health check & post-Windows-update self-repair
  - `aether cost [seconds]` — live CPU & RAM cost per AetherRS component
  - `aether watch [window|setting|media|battery]` — zero-overhead event stream for scripts
  - `aether wake [--json]` — *What's keeping my PC awake?* (`powercfg` diagnostics)
  - `aether locks <path> [--json]` — File Lock Inspector (Windows Restart Manager)
  - `aether privacy [--json]` — active camera/microphone sensor usage
  - `aether history [settings] [--json]` — recent AetherRS actions / settings history
  - `aether diag [--json]` — privacy-redacted bug-report bundle
- **Utilities & Creators:**
  - `aether hash <file> [--alg sha256|sha1|md5|all] [--expect <hex>]`
  - `aether profile <export|import> [file.aetherbackup]`
  - `aether pack <init|check|export>`, `aether convert-icons <folder>`
  - `aether addon <new|check|pack|install|list|rollback|remove|sandbox-probe>`
  - `aether keygen`, `aether sign`, `aether verify`, `aether guide`, `aether index`, `aether triggers`
- **AI / MCP Server:** `aether mcp` — Model Context Protocol server over stdio for local AI assistants.

### `aether-island-ctl.exe` (Notch Live Activities)
- Push, update progress (`0–100`), or clear custom Live Activities in the Notch from any build script or automation (`aether-island-ctl push --id <id> --app <name> --title "<text>" --progress <0..100>`).
