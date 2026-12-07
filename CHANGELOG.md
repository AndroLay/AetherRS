# Changelog

All notable changes to **AetherRS** are documented in this file.

## [0.4.0] - 2026-12-07

### Highlights & Polish
- **Global Per-Monitor V2 DPI Crispness:** Embedded PerMonitorV2 DPI manifests across all binaries (`aetherfiles`, `aetherboot`, `aetherguard`, `aethergov`, `aetherisland`, `aetherwidgets`), eliminated ClearType RGB alpha-mask blur on translucent/Mica surfaces via dual `ANTIALIASED_QUALITY` / `CLEARTYPE_QUALITY` fonts in `aether-core::Canvas`, and replaced blurry `DrawIconEx` icon stretching with exact premultiplied 32bpp BGRA box-area/bilinear icon blitting.
- **Universal Native Open With:** Intercepted file activation directly in `aetherfiles` (`DirectUIHWND`/`SysListView32` double-click & Enter) and `aethershell` so double-clicking `.jpg` or any file never opens a broken Windows 11 `OpenWith.exe` dialog; upgraded icon loading (`SHIL_EXTRALARGE`/`SHIL_JUMBO`, `PrivateExtractIconsW`, high-DPI `.targetsize-48`/`.scale-200` UWP assets) and unified the missing-app / Browse Microsoft Store experience into the crisp Open With list UI.
- **File Explorer Context Menu, Details Pane & F4 Terminal:**
  - Upgraded Explorer right-click menu to match the Desktop menu's Fluent 2 sharpness, Acrylic/Mica translucency, subtle adaptive accent tint, duotone colored icons, and keyboard navigation.
  - Simplified the right-hand pane to two crisp modes — **Details** (with smart preview) and **Icon** — removed redundant `Open`/`Open with`/`Copy path` action buttons, added a header `×` close button with clean `Alt+P` toggle, and fixed black backgrounds around transparent icons/PNGs via premultiplied 32bpp alpha normalization.
  - Fixed F4 integrated terminal auto-scrolling on output/resize and mouse-wheel/precision-touchpad scrolling (even on hover without focus), plus an interactive scrollbar.
- **Native-Speed Copy/Move Dialog:** Added O(1) same-volume directory rename/move, removed blocking sync named-pipe IPC and `NO_BUFFERING`/`WRITE_THROUGH` throttling from the progress callback, added live dynamic speed readout (`B/s`–`GB/s`) + auto-scaling 60-sample speed graph, and enabled clean auto-close on completion.
- **Windows 11 Snap Layouts Bar & Snap Groups:** Added a drag-to-top 6-layout **Snap Layouts Bar** with live translucent zone previews, updated Alt+Tab to display both individual window cards and Snap Group cards side-by-side, and fixed Snap Group z-order restoration so closing one snapped window never hides or buries its surviving sibling.
- **Interactive Scrollable Notifications & NectarLink Integration:** Upgraded both Aether Island Notch and the Taskbar Notification Center with scrollable clipped lists, single-click expand (widening the panel/Notch with full wrapped message body and inline `Open`, `Copy`, and `Delete` actions), double-click to open directly, clickable `App · Source ↗` attribution pills, and live NectarLink sync (Windows toasts + `%LOCALAPPDATA%\Nectarlink\notification-history.json` watcher with phone app attribution and one-click focus/tray launch).
- **Task View Live Desktop Previews & Transitions:** Added live per-desktop wallpaper previews (including live Wallpaper Engine feeds) overlaid with proportional scaled mini-window previews and real app icons for every virtual desktop, plus high-refresh animated enter, exit, and horizontal desktop-switch transitions honoring the active animation preset.
- **Wallpaper Engine, Desktop Edit Mode & Start Logo:**
  - Persisted and restored static wallpapers (with `TranscodedWallpaper` and default Windows fallback) so disabling Wallpaper Engine never leaves a black desktop; locked Wallpaper Engine `WorkerW` layers strictly beneath Desktop Widgets with automatic Z-order self-healing and frosted translucent widget glass when live wallpaper is active.
  - Renamed Desktop right-click `"Widgets"` to `"Edit"` and upgraded the floating `"Edit desktop"` bar with a vibrant interactive `"✓ Done"` button.
  - Updated the Taskbar Start button to a crisp pixel-aligned Windows 11 4-pane blue gradient Start logo.

## [0.3.0] - 2026-12-02

### Security, Safety & Hardening
- **Zero PowerShell / `.NET` Modal Prompts:** Replaced all `Microsoft.VisualBasic.Interaction::InputBox` PowerShell spawns in `aetheradmin`, `aethernotepad`, and `aetherpaint` with a shared, zero-dependency pure Win32 modal prompt (`app_frame::prompt_text`).
- **Zero `curl.exe` Spawns:** Migrated both Calendar Sync (`cal_sync.rs`) and Synced Lyrics (`lyrics.rs`) from external `curl.exe` processes to native Windows **WinHttp** with strict response size caps and timeouts.
- **Native COM Start Menu Shortcuts:** Replaced `powershell.exe` `WScript.Shell` shortcut creation in `aethersetup.exe` with native COM `IShellLinkW` + `IPersistFile`.
- **Hardened Named Pipes (`\\.\pipe\aether-widgets` & `\\.\pipe\aether-island`):** Enforced `PIPE_REJECT_REMOTE_CLIENTS`, explicit current-user-SID-only DACL (`CurrentUserPipeSec`), and strict URI allowlist (`is_safe_action_uri`) on all external `deep_link` / `action_id` targets.
- **JSON DoS Protection:** Added hard line-size limits (32 KB), recursion depth limits (`MAX_JSON_DEPTH = 16`), and node count limits (`MAX_WIDGET_NODES = 24`) in `aether-widget-sdk` and `island_host`.
- **Memory & Concurrency Safety:**
  - Eliminated `&'static mut FmWin` aliasing UB in `aetherfiles` (`Rc<RefCell<FmWin>>` + deferred reentrant COM callbacks).
  - Fixed `w12_lazy!` cross-thread data race using `AtomicPtr` + `Mutex`.
  - Added RAII `MenuHookGuard` for `WH_MOUSE_LL` in `core_c3.rs`.
  - Eliminated 100% of 32-bit `GetTickCount()` wrap-around hazards in favor of `GetTickCount64()`.
  - Replaced manual `PropVariantRaw`, D2D vtable slot calls, and hand-rolled `mod iph` structs in `core_c1.rs` with official `windows 0.61` APIs (`IPropertyStore::GetValue`, `ID2D1DCRenderTarget`, `IpHelper` / `WinSock` / `Ndis`).
  - Installed local-only, zero-telemetry panic crash hooks (`%LOCALAPPDATA%\AetherRS\logs\crash.log`) across all 23 `src/bin/` binaries.
- **Bug Fixes:**
  - Fixed `aetherfiles.exe` view switching & icon sizing: `Details`, `Content`, `Tiles`, `List`, `Small icons` (`FVM_SMALLICON` 16 px), `Medium icons` (48 px logical), `Large icons` (96 px), `Extra large icons` (256 px) without DPI double-scaling, synchronized zoom slider (`Small` through `Extra large`), and live wallpaper-adaptive accent colors matching the taskbar.
  - Upgraded Desktop right-click context menu to Windows 11 immersive dark/light rounded style with crisp 32-bit Fluent icons, `Sort by` (Name, Size, Item type, Date modified), `Open in Terminal`, `Edit desktop widgets`, `Personalize`, and `Show more options`.
  - Made the Start menu right-hand card customizable (`[start] side_card`): defaults to an extensible **Quick access** shortcuts card (`start-links.ini` + interactive `+ Add shortcut` / `×` remove buttons) with NectarLink Phone companion and Hidden mode available as opt-in settings.
  - Added **Desktop Widgets Edit Mode**: widgets stay locked against accidental drag/resize by default; entering `Edit desktop widgets` (from Desktop right-click, Widget right-click, or Settings) displays an adaptive accent outline, resize grip, `×` hide badge, and floating `Editing desktop widgets · [Auto-arrange] [Snap] [Done]` banner.
  - Fixed reversed virtual-key range (`VK_MEDIA_NEXT_TRACK..=VK_MEDIA_PLAY_PAUSE`) in `aethermedia` so hardware media keys dispatch transport commands properly.
  - Fixed PID-bound lease cleanup in `island_host.rs` so transient CLI notifications (`aether-island-ctl push --ttl=...`) persist for their full TTL after the CLI exits while persistent activities still auto-purge on producer crash.
  - Fixed IPC v2 `"actions":[...]` JSON array parsing in `island_host.rs`.
  - Fixed `AetherRS-Setup.exe` payload manifest to bundle all 24 binaries (including `aetherguard.exe`, `aethergov.exe`, `aether-island-ctl.exe`, `aetherisland.exe`, and `aetherwidgets.exe`).
  - Fixed `GlobalFree` clipboard error paths, `ensure_mem` ordering, graceful `WM_CLOSE` shutdown for Notepad/Paint, and Task Manager disk label formatting.

### Performance & Graphics
- **Rasterizer Acceleration (`canvas.rs`):** Static `GAMMA_LUT` (no per-pixel `.powf(0.85)`), fixed-point integer `blend()`, cached quarter-corner alpha masks in `rrect()`, thread-local `Font` caching, and `Canvas::with_cached` + `release_cached_and_trim()` across 7 native apps (`admin`, `calc`, `camera`, `cleanup`, `clock`, `copy_dlg`, `fastsearch`).
- **Cached Explorer Chrome & Direct2D Clipboard History:** Cached per-window `HFONT`s + top-bar DIB + status bitmap in `src/files/chrome.rs` (zero per-frame GDI allocations in steady state) and migrated `src/shell/cliphist_ui.rs` from GDI to Direct2D/DirectWrite + adaptive Mica.
- **Near-0% Idle CPU:** Adaptive timer intervals in `aetherclock` (50 ms stopwatch / 1000 ms timer / minute-aligned idle), on-demand caret timer & snapshot-free `FindWindowW`/`OpenMutexW` live status in `aethersettings`, cached D2D gradient brushes (`SURF_BRUSHES`, `RIM_BRUSHES`) and `DC_BRUSH` zero-alloc painting in `aetherfiles`, plus `mtime`-gated INI reload and fullscreen detection (`SHQueryUserNotificationState`) in `aethergov`.

### Architecture, Ecosystem & Distribution
- **Standalone `aetherisland.exe` & `aetherwidgets.exe`:** New standalone executables that run Aether Island (IPC v2 + Privacy HUD + Media/Lyrics) or Desktop Widgets alongside stock Windows Explorer without replacing the taskbar (auto-deferring if `aethershell.exe` is already active).
- **Real Multi-Monitor Support (`src/shell/monitors.rs`):** `EnumDisplayMonitors` + `MONITORINFO.rcWork` monitor selection (`[shell] monitor`: `0`=primary, `-1`=cursor monitor, `1..N`=index) across Dock, AppBar, Aether Island, and standalone hosts.
- **Full `crates/aether-core` Extraction & Domain Splits:** Moved `sync`, `wide`, `crash`, `reg`, `log`, `fmt_bytes`, `IniStore`/`install_dir`, `app_frame`, and `canvas` into `crates/aether-core` (breaking inverted dependencies on `aether_settings` and `cleanup`), split `src/aether_settings/model/` (`schema`, `win_bg`, `proc_ctrl`, `sys_actions`) and 6 shell monoliths (`core_c1/`, `core_c2/`, `core_c3/`, `core_c3b/`, `notch/`, `widgets/`) into domain submodules, and added `mtime`-cached `windres` in `build.rs`.
- **Aether Island Privacy HUD & IPC v2 UI (`notch/` & `island_host.rs`):** Event-driven Camera (green dot) & Microphone (amber dot) indicators via `RegNotifyChangeKeyValue`, live external Activity cards with progress bar, dismiss button, validated `deep_link`, and clickable IPC v2 action buttons (`reply_pipe` callbacks).
- **2-Way Windows Personalization & Out-of-the-Box Sync:** Native Picture / Solid color / Slideshow / Fit mode sync with Windows Registry & `IDesktopWallpaper`, seeded cleanly from `AetherRS-Setup.exe` without overwriting existing user configs on upgrade.
- **Desktop Widgets & Core Apps:** 7 built-in widgets + `aether-widget-sdk` external pipe host; `aether-ical` `VTIMEZONE`/`EXDATE`/`BYDAY`/`STATUS:CANCELLED`; Notification Center ring buffer; password-manager-safe Clipboard History; native `CopyFileExW`/`MoveFileWithProgressW` in `aethercopy`; `ext:`/`size:`/`folder:` operators + persistent index in `aethersearch`.
- **CI, Crates & Packaging Readiness:** Added workspace `cargo clippy` (`correctness`/`suspicious`) CI gate, full `crates.io` metadata across all 6 reusable crates, and WinGet (`packaging/winget/AetherRS.Suite.yaml`) + Scoop (`packaging/scoop/aetherrs.json`) manifests with release SHA256.

## [0.2.0] - 2026-12-01

- Hardening milestone: P0 security, memory safety, hot-path RAM/CPU optimizations, `crates/aether-core`, `crates/aether-widget-sdk`, WinHttp calendar sync, and IPC v2 `island_host` backend.

## [0.1.0] - 2026-11-28

- Initial public modular monorepo release: 22 native Rust binaries, Direct2D/Mica shell, Aether Island (`aether-island-sdk` + `aether-island-ctl`), adaptive wallpaper accent (`aether-theme`), universal clock (`aether-tz`), iCal sync (`aether-ical`), and per-user `AetherRS-Setup.exe`.
