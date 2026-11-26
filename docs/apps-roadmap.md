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
  opened from AetherRS (`open_file`, called by the shell's `shell_open_with`), and `sync()`, which registers or
  removes the HKCU handler keys to match settings.ini (run at shell start and when a toggle changes). The uninstaller
  removes the same keys. A new app adds one `App` entry, a toggle on the Settings "Apps" page, and its exe to
  `$appExes` in the deploy script and to the build.rs resource loop.
- Dark/light theme follows Windows, Mica backdrop, Segoe Fluent Icons, DPI aware (per-monitor v2).
- English UI, comments, logs.

## Order

| # | App | Replaces | Status |
|---|-----|----------|--------|
| 1 | Photos | Photos (viewer) | v1 done (`aetherphotos.exe`, `[apps] photos`); next: animated GIF, filmstrip, saved rotation, lock screen |
| 2 | Media Player | Media Player / Movies & TV | v1 done (`aethermedia.exe`, `[apps] media`): Media Foundation audio/video, play queue with shuffle and repeat, system media controls, single instance, queue kept between runs; next: library view, playlists (.m3u), subtitles, mini player, taskbar thumbnail buttons |
| 3 | Disk Cleanup + Storage | cleanmgr, Storage usage | planned |
| 4 | Task Manager wiring | Taskmgr | app built; toggle and routing pending |
| 5 | Notepad, Calculator, Clock | same | planned |
| 6 | Snipping Tool editor, Paint | same | planned |
| 7 | Volume mixer, copy/move dialog | shell parts | planned |
| 8 | Services, Event Viewer, Registry Editor, Device Manager, Disk Management | MMC tools | planned |
| 9 | Settings pages (Display, Sound, Network/Wi-Fi, Bluetooth, Windows Update, Apps) | Settings | planned |
| 10 | Fast file search (NTFS index) | Windows Search | planned |
| 11 | Camera | Camera | planned |

## After the apps

1. Tests: unit tests for pure logic (decoders, sorting, settings, work-area math), smoke tests that start each exe,
   wait for its window, and close it cleanly; CI build.
2. Installer: one setup exe, per-user install, upgrade in place, entry in Settings > Apps, records and undoes every
   system change, optional verified updates.
