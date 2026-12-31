# Compatibility without Explorer

In full shell mode explorer.exe does not run. Programs still ask "the taskbar" and "the desktop" for things. This page
lists who answers. Numbers were recorded on Windows 11, build 26300; check them again after a feature update.

| Programs use | Really is | Answered by |
| --- | --- | --- |
| `Shell_NotifyIcon` | `WM_COPYDATA` 1 to `Shell_TrayWnd` | `features/tray/host.rs` |
| Balloon messages (`NIF_INFO`) | same message | `features/windows_compat/taskbar_api.rs` → notifications; a click sends `NIN_BALLOONUSERCLICK` |
| `SHAppBarMessage`, `Shell_NotifyIconGetRect` | `WM_COPYDATA` 0 and 3 | `features/tray/host.rs` |
| `SHQueryUserNotificationState` | message `WM_USER+239` to `Shell_TrayWnd` | `windows_compat/taskbar_api.rs` `notify_state` |
| `ITaskbarList` | messages to the window in the property `TaskbandHWND` of `Shell_TrayWnd`, see below | `windows_compat/taskbar_api.rs` `band_proc` |
| "Start as the normal user" (`IShellWindows`, `SWC_DESKTOP`) | COM object registered by the desktop | `features/windows_compat/desktop.rs` |
| Windows apps (Settings, Store, Security) | the immersive shell inside Explorer | `features/windows_compat/store_host.rs`; `features/windows_compat/store_watch.rs` for launches by other programs |
| Microsoft sign-in, choosing an account, pairing, sharing | `CLSID_ImmersiveShell`, service `faacf24c-…` (`IModalExperienceManager`) | `features/windows_compat/immersive.rs` starts the hidden Explorer and hands its service over |
| Opening folders | Explorer window | `files/takeover.rs` |
| Virtual desktops and wallpaper of other programs (`IVirtualDesktopManager`, `IDesktopWallpaper`) | COM objects registered by the desktop | `features/windows_compat/virtual_desktops.rs`, `features/windows_compat/wallpaper.rs` |
| Startup apps, RunOnce, Store startup tasks | Explorer at sign-in | Explorer itself, which runs beside AetherRS until they are open (`aetherboot --switch --login`) |

`ITaskbarList` messages (WPARAM = window): `WM_USER+64` progress, LPARAM 0..0xFFFF; `WM_USER+65` state (`TBPF_*`);
`WM_USER+79` badge icon; the shell hook message with WPARAM 1 or 2 = `AddTab`, `DeleteTab`. A program begins after it
received the registered message `TaskbarButtonCreated`.

## Why other programs' launches are watched

Without Explorer, a Windows app's process starts and waits for the immersive shell. After 45 s the launch fails with
0x80040900. When Explorer appears while it waits, the same launch succeeds. The waiting app has no window and Windows
sends no event, so `windows_compat/store_watch.rs` compares the list of process ids about twice a second (0.04 ms per look, slower when
nobody is at the PC).

## Programs that change how Windows looks

- **Rainmeter:** skins (`RainmeterMeterWindow`) lie on the desktop. They have no taskbar button, are not arranged, minimized,
  or counted as full screen, even when one is as large as the screen.
- **Wallpaper Engine, Lively:** see `apps/aether-shell/src/features/wallpaper/`; our own live wallpaper steps aside.
- **Windhawk, StartAllBack, ExplorerPatcher, TranslucentTB** change Explorer's taskbar. They do no harm, but have nothing to
  change while AetherRS has its own taskbar.

## Not answered

- Preview buttons (`ThumbBarAddButtons`), tab previews and preview clips: calls succeed, nothing is shown.
- Desk bands and programs that change Explorer's own windows.

## Updates

- `updates/windows_update.rs` uses the Windows Update Agent. Looking needs no rights; installing runs
  `aethersettings.exe --install-windows-updates` with administrator rights. No service or policy is changed.
- Pausing: Settings makes the event `Local\AetherRSWindowsUpdatePause`; the installing copy looks at it, stops the download
  (`IDownloadJob::RequestAbort`) and starts it again later. Installations are never interrupted. winget has no pause, so an
  app update is cancelled while it downloads and requested again on Resume.
- `aethersettings.exe --page=updates --demo-updates` (debug builds) shows made-up updates in every state.
- `updates/apps.rs` uses the COM interface of the Windows Package Manager. `winget_api.rs` is generated.
- `updates/fetch.rs` downloads the installers. Address and checksum come from `winget show`. The finished file goes to
  `%TEMP%\WinGet\<id>.<version>\<sha256>`, where the package manager looks before it downloads; it checks the file and
  installs it. Unfinished parts are in `%LOCALAPPDATA%\AetherRS\downloads` for up to 14 days. When this fails, and for apps
  of the Microsoft Store, the package manager downloads by itself.
- `updates/pending.rs`: an update waits for a restart when `...\WindowsUpdate\Auto Update\RebootRequired` exists or
  `...\WindowsUpdate\Orchestrator\ShutdownFlyoutOptions` is not 0. The power menu then uses `SHUTDOWN_INSTALL_UPDATES`.

Tests: `cargo test -p aether-integration-tests --test suite compat`. The ignored ones touch the signed-in session or the internet; run them by name.
