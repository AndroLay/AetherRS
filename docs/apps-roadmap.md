# AetherRS apps roadmap

Goal: AetherRS ships its own versions of the Windows apps and tools people use daily, each one a drop-in
replacement that can be switched off (the Windows app is used again), then tests, then a real installer.

## Rules for every app

- One exe per app in `src/bin/aether<name>/`, logic in `src/<name>/`. The visible name is the Windows name
  ("Photos", "Media Player", "Disk Cleanup"); the exe description (VERSIONINFO) says the same.
- Same command line as the Windows app where one exists (a file path, `/p` print, and so on).
- Compatibility:
  - registered as a handler for its file types (ProgID + `Capabilities` + `RegisteredApplications`), so it shows in
    "Open with" and Settings > Default apps;
  - a toggle in AetherRS Settings (`[apps] <name>`): on routes Start, search, Win+X, hotkeys, and the desktop menu to
    the AetherRS app; off restores the Windows app;
  - every change is recorded so uninstall restores it.
- Shared plumbing lives in `src/apps.rs`: the app table (exe, ProgID, file types), `enabled()`, routing of files
  opened from AetherRS (`open_file`, called by the shell's `shell_open_with` and File Explorer), and `sync()`, which
  registers or removes the HKCU handler keys to match settings.ini (run at shell start and when a toggle changes).
- Dark/light theme follows Windows, Mica backdrop, Segoe Fluent Icons, DPI aware (per-monitor v2).
- English UI, comments, logs.

## Status (All 11 Roadmap Apps — v2 Complete)

| # | App | Replaces | Status |
|---|-----|----------|--------|
| 1 | Photos | Photos (viewer) | **v2 done** (`aetherphotos.exe`, `[apps] photos`): WIC + EXIF, animated GIF playback, bottom filmstrip bar (`Ctrl+F`), persistent saved rotation (`Ctrl+S`), Set as desktop background & Set as lock screen, slideshow, full screen, file info |
| 2 | Media Player | Media Player / Movies & TV | **v2 done** (`aethermedia.exe`, `[apps] media`): Media Foundation audio/video, play queue with shuffle/repeat, SMTC, `.m3u/.m3u8` load & save, `.srt/.vtt` auto & manual subtitles (`Ctrl+U`), Music/Videos Library panel (`Ctrl+L`), always-on-top Mini player (`Ctrl+M`), taskbar thumbnail toolbar (`ITaskbarList3`) |
| 3 | Disk Cleanup + Storage | cleanmgr, Storage usage | **done** (`aethercleanup.exe`, `[apps] cleanup`): drive selector, async category scan, mandatory confirmation dialog, dry-run/sandbox modes, Storage usage breakdown |
| 4 | Task Manager wiring | Taskmgr | **done** (`aethertaskmgr.exe`, `[apps] taskmgr`): Win11 24H2 overhaul, routed from `Ctrl+Shift+Esc`, `Win+X`, taskbar menu, notch, widgets, and Startup apps |
| 5 | Notepad, Calculator, Clock | same | **done** (`aethernotepad.exe`, `aethercalc.exe`, `aetherclock.exe`, `[apps] notepad/calc/clock`): multi-tab Notepad with dark scrollbars & HKCU text association; Standard/Scientific/Programmer/Converter Calculator; Focus/Timer/Alarm/Stopwatch/World Clock |
| 6 | Snipping Tool editor, Paint | same | **v2 done** (`aethersnip.exe`, `aetherpaint.exe`, `[apps] snip/paint`): `Win+Shift+S` region capture auto-opens `aethersnip.exe`, in-app `0s/3s/5s` delay timer, Pen/Highlight/Box/Arrow/Erase/Undo/Copy/Save; Paint with Pencil/Brush/Fill/Picker/Shapes/Rotate/Flip/Zoom/PNG |
| 7 | Volume mixer, copy/move dialog | shell parts | **v2 done** (`aethervolmixer.exe`, `aethercopy.exe`, `[apps] volmixer/copy`): Quick Settings audio row opens Volume Mixer; File Explorer (`aetherfiles.exe`) Paste hands off filesystem `CF_HDROP` copy/move operations to `aethercopy.exe` |
| 8 | Services, Event Viewer, Registry Editor, Device Manager, Disk Management | MMC tools | **v2 done** (`aetheradmin.exe`, `[apps] admin`): live SCM Services with Start/Stop and Auto/Manual/Disabled startup-type control, Event Viewer with All/Errors/Warnings filters, Registry Editor with `REG_SZ`/`REG_EXPAND_SZ`/`REG_DWORD` value editing, SetupDi Device Manager, Disk Volumes |
| 9 | Settings pages (Display, Sound, Network/Wi-Fi, Bluetooth, Windows Update, Apps) | Settings | **v2 done** (`aethersettings.exe`): native live display mode inspector, Core Audio master mute toggle, WinRT Wi-Fi & Bluetooth radio toggles, `[apps]` toggles for all 14 apps, plus quick links |
| 10 | Fast file search (NTFS index) | Windows Search | **v2 done** (`aethersearch.exe`, `[apps] search`): native NTFS MFT / USN journal (`FSCTL_ENUM_USN_DATA`) when elevated with seamless folder-walk fallback, `User` / `C:\` scope selector, live multi-token & `*.ext` filtering |
| 11 | Camera | Camera | **done** (`aethercam.exe`, `[apps] camera`): Media Foundation webcam capture, live RGB32 preview, Mirror/Grid/Switch, PNG capture to Camera Roll, `--no-hw` safe test flag |

## After the apps

1. **Tests & CI**: done — unit & integration tests across all 15 test suites (`cargo test --tests -j 2`, ComCtl32 v6 test manifest via `build.rs`), 16-app GUI smoke suite (`scripts/smoke-test.ps1`), and GitHub Actions CI (`.github/workflows/ci.yml`).
2. **Standalone Single-Exe Installer**: done — `aethersetup.exe` (`src/installer/mod.rs`) + `scripts/pack-installer.ps1` packs all 18 payload binaries into a single self-extracting `AetherRS-Setup.exe` (`AETHPKG1` PE overlay) with in-place upgrade, Settings > Apps entry, `install-manifest.txt`, `--dry-run`, `--silent`, and full `--uninstall` rollback.
