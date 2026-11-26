# Handoff: AetherRS (state as of 2026-11-27)

Read this file first, then `docs/apps-roadmap.md`. This file is for the next agent working on the repo.

## Project

AetherRS is a Rust Win32 replacement for the Windows shell (taskbar, Start, desktop, file manager, settings) at
`C:\Users\andro\Pictures\win12-shell-rust`. It is built with the `windows` crate 0.61.3, Direct2D, and DirectWrite.
The current goal is to ship AetherRS versions of the Windows apps people use daily. Each one keeps the Windows
window name ("Photos", "Media Player") and can be switched off in AetherRS Settings so the Windows app is used again.

**The user's order of work is fixed: (1) build the apps to 100% compatibility, (2) then tests, (3) then an
installer.** Don't start tests or the installer before the apps are done.

## Rules from the user (must follow)

- **English everywhere:** replies, UI text, code comments, docs, logs. No Indonesian, even if the user writes in
  Indonesian.
- **Commits:**
  - never commit, push, or open a PR unless the user explicitly asks;
  - commits use the user's git account only;
  - never add AI attribution (no `Co-Authored-By`, no "Generated with ...");
  - never change the author or committer.
- **Ask before:**
  - deleting user data;
  - changing credentials;
  - adding Defender exclusions;
  - any external or publish action.
  - Building and deploying to `install\` is already authorized.
- **No real keyboard or mouse input while the user is on the PC.** `PostMessage` to our own windows is fine.
- **No screen capture.** Capture only our own windows, with `PrintWindow`.
- **Don't play sound at the user.** Before media tests, set `HKCU\Software\Win12Shell\MediaMuted=1` (DWORD).
  Afterwards, delete that value and `%LOCALAPPDATA%\AetherRS\Media Player\queue.txt`.
- **Don't change shared user state in tests:** no clipboard, no wallpaper, no deleting user files. Don't launch
  Wallpaper Engine or Steam.
- **WinRust (github.com/Lemxy/WinRust) is inspiration only.** Never copy its code, names, or UX.
- **Delegate to sub-agents only if the user asks.**
- **Report honestly:** what changed, how it was verified, and what wasn't verified.

## Build, deploy, logs

- Build in Git Bash:

  ```sh
  export PATH="/c/msys64/ucrt64/bin:$PATH"
  cargo build --release --bins
  ```

  `windres` comes from msys64; `build.rs` embeds the app resources.
- Deploy in PowerShell:

  ```powershell
  & 'C:\Users\andro\Pictures\win12-shell-rust\deploy-win12-rust.ps1' -SkipBuild
  ```

  It installs into `install\` and restarts the shell. Its console output is still partly Indonesian; translating it
  was paused at the user's request.
- Shell log: `install\boot.log`.
- `src/lib.rs` has `#![allow(unused_imports, dead_code, ...)]`, so the compiler won't flag unused imports. Keep
  imports tidy by hand.

## Git state

Branch `master`. **A large amount of work is uncommitted**: Photos, Media Player, Task Manager, `src/apps.rs`,
`src/app_frame.rs`, the Settings "Apps" page, the UWP host, slideshow and wallpaper work, and more. Run
`git status` to see it. Leave it uncommitted until the user asks.

## App plumbing (how every AetherRS app is wired)

| File | Role |
|------|------|
| `src/bin/aether<name>/main.rs` | Tiny entry point: `std::process::exit(w12::<module>::run())`. |
| `src/<module>/` | The app's logic. |
| `assets/aether<name>.rc` | VERSIONINFO; `FileDescription` = the Windows app name. |
| `assets/aether<name>.manifest` | PerMonitorV2, Common Controls v6. |
| `build.rs` | Lists the rc/manifest files for rerun, and runs windres in the loop `for bin in ["aethertaskmgr", "aetherphotos", "aethermedia"]`. |
| `deploy-win12-rust.ps1` | `$appExes = @('aethertaskmgr.exe', 'aetherphotos.exe', 'aethermedia.exe')`, plus the backup rotation list (`aether*-before-deploy-rust-*.exe`). This file uses **LF line endings**; don't insert CR. |
| `src/apps.rs` | `App { key, exe, name, desc, types: &[FileType { progid, icon, exts }] }`. `APPS = [&PHOTOS, &MEDIA]`. See the list below. |
| `src/aether_settings/model.rs` | Page `apps`: one toggle per app (`t("apps", key, ...)`) and `Act::DefaultApps(key)` buttons. `ui.rs` calls `crate::apps::sync()` after a toggle on that page changes or the page is reset. |
| `src/shell/hotkeys.rs` `shell_open_with` | Calls `crate::apps::open_file(target)`, so files opened from the AetherRS shell go to the enabled app. Test this with `install\win12shell.exe --open <file>`. |
| `src/shell/core_c4b.rs` | Runs `apps::sync` on a thread at shell start. |
| `uninstall-win12-rust.ps1` step "3a2" | Removes the ProgIDs and `Applications\<exe>` keys, `OpenWithProgids` values named `AetherRS.*`, the `RegisteredApplications` values, `HKCU\Software\AetherRS`, and the `AppsRegistered` stamp. Add every new ProgID, exe, and app name here. |
| `src/app_frame.rs` | Shared window chrome: `want_dark()` (from `[shell] theme`), `apply_frame(h, dark, mica)`, `menu_theme`, `save_window`/`restore_window` (registry key under `HKCU\Software\Win12Shell`), `enter_full`/`leave_full`, `settings_msg()` ("AetherRS.SettingsChanged"). |

What `src/apps.rs` does:

- `enabled(app)` reads `[apps] <key>` from settings.ini (on by default) and checks that the exe exists.
- `handler_for` / `open_file` route files opened from the AetherRS shell to the app that handles their type.
- `sync()` registers or unregisters the per-user handlers under HKCU:
  - ProgID: no type name, `DefaultIcon`, `shell\open\command`;
  - `Applications\<exe>`;
  - `.ext\OpenWithProgids`;
  - `Software\AetherRS\<Name>\Capabilities`;
  - `RegisteredApplications` (`"AetherRS <Name>"`).

  It is stamped in `HKCU\Software\Win12Shell\AppsRegistered` (format version 3). Bump the version when the
  registration layout changes.
- Apps cannot make themselves the default handler; `default_apps_uri` opens
  `ms-settings:defaultapps?registeredAppUser=...`.

### Checklist for a new app

1. Write the module and bin.
2. Add the rc and manifest.
3. Add the bin to the `build.rs` loop.
4. Add the exe to `$appExes`.
5. Add an `App` entry in `apps.rs`, if the app opens files.
6. Add a Settings toggle and a Default apps action.
7. Add the app's keys to the uninstaller.
8. Build, probe-test, deploy, verify the registry and routing.
9. Update the `docs/apps-roadmap.md` status.

## Done and verified

### Photos (`src/photos/`, `aetherphotos.exe`, `[apps] photos`)

- **How it works:**
  - WIC decoding on a worker thread, with EXIF orientation;
  - Direct2D view with zoom, pan, and fit;
  - folder navigation;
  - info panel, slideshow, full screen;
  - delete to the Recycle Bin (with confirmation), copy, set as background, open with, print/edit verbs.
- **Verified:** open, next, info panel, zoom, error state, deploy, registration, shell routing.
- **Not verified:** delete, copy, set background, print/edit, slideshow and full-screen visuals (each touches user
  state or needs real input).

### Media Player (`src/media/`, `aethermedia.exe`, `[apps] media`)

Modules:

- `engine.rs`: `IMFMediaEngine` in frame-server mode on our D3D11 device. Events are posted to the window as
  `WM_MF_EVENT`.
- `render.rs`: D3D11 device (hardware, falling back to WARP), flip-discard swap chain, D2D device context, text
  formats, the `Pen` drawing helpers, `wait_vblank`.
- `draw.rs`: video letterbox (`TransferVideoFrame`), control bar, now-playing view, empty and error states, queue
  panel, tooltips, toasts.
- `mod.rs`: `Player` state. Covers:
  - the queue, shuffle (reorders the queue and keeps the original order), and repeat off/all/one;
  - volume, mute, and speed;
  - prefs in the registry: `MediaVolume`, `MediaMuted`, `MediaShuffle`, `MediaRepeat`, `MediaWindow`;
  - `save_queue`/`load_queue` (`%LOCALAPPDATA%\AetherRS\Media Player\queue.txt`; restored paused at the saved
    position);
  - paused-frame polling (`T_FRAME`).
- `smtc.rs`: system media controls via `ISystemMediaTransportControlsInterop::GetForWindow`. Handles buttons,
  timeline, seek requests, and album art sent as an in-memory BMP.
- `meta.rs`: audio and video extension lists (re-exported as `crate::media::{AUDIO, VIDEO}`), recursive folder
  scan, tags via the property system, album art via `IShellItemImageFactory` on a worker thread.
- `dialogs.rs`: open files or folder, show in folder, properties.
- `win.rs`:
  - single instance: a second launch sends its files via `WM_COPYDATA`; files that arrive within 1.5 s of the
    previous ones are appended to the queue;
  - message loop: paints when `OnVideoStreamTick` reports a new frame, otherwise waits with `WaitForVBlank`;
  - keys (see the table below), `WM_APPCOMMAND`, drag and drop, menus, full screen;
  - click on the video toggles play/pause; double-click toggles full screen.

Keys:

| Key | Action |
|-----|--------|
| Space, K, Ctrl+P | Play/pause |
| Ctrl+B / Ctrl+F, Ctrl+Left / Ctrl+Right | Previous / next |
| Left, Right, J, L | Seek ±10 s |
| Up / Down | Volume |
| M | Mute |
| Ctrl+H | Shuffle |
| Ctrl+T | Repeat |
| Ctrl+Q | Play queue |
| Ctrl+O / Ctrl+Shift+O | Open file / folder |
| F11, F, Alt+Enter | Full screen (Esc exits) |
| 0–9 | Seek to 0–90% |

**Verified (muted):** mp3 with tags, pause, mp4 video playback and letterboxing, seek, restoring the queue paused
at the saved frame, empty state, handoff from a second launch, queue panel, deploy, registry keys, and
`win12shell --open x.mp3` routing to `install\aethermedia.exe`.

**Not verified:**

- SMTC buttons and media keys from other apps, and whether the thumbnail shows in the flyout or notch;
- full screen, drag and drop, the speed menu, a corrupt or unsupported file;
- high-DPI changes while running.

Next ideas: library view, `.m3u` playlists, subtitles, mini player, taskbar thumbnail buttons (prev/play/next).

### Shell routing for UWP apps

Done earlier (`src/shell/uwp_host.rs`, `[shell] uwphost`).

## Next steps (in order, from `docs/apps-roadmap.md`)

1. **Disk Cleanup + Storage** (replaces cleanmgr and Storage usage). It needs:
   - a scan of the usual categories (temp files, Recycle Bin, thumbnail cache, Windows Update cleanup, Delivery
     Optimization, error reports, downloaded program files, and so on) with sizes;
   - a confirm step before anything is deleted (this deletes data, so it must always ask and show what will go);
   - a Storage usage view.

   Testing must not delete the user's files: use dry runs or a temporary sandbox folder.
2. **Task Manager wiring:** the app already exists (`src/taskmgr/`, `aethertaskmgr.exe`). Add a `[apps] taskmgr`
   toggle and route Ctrl+Shift+Esc, Win+X, and the taskbar menu to it when the toggle is on.
3. Notepad, Calculator, Clock.
4. Snipping Tool editor, Paint.
5. Volume mixer, copy/move dialog.
6. MMC tools (Services, Event Viewer, Registry Editor, Device Manager, Disk Management).
7. Settings pages.
8. Fast file search.
9. Camera.
10. After all the apps: tests (unit tests for pure logic, smoke tests that start each exe and close it, CI), then
    the installer (one per-user setup exe that upgrades in place and undoes every change on uninstall).

Other open items:

- Photos follow-ups: animated GIF, filmstrip, saved rotation, set as lock screen.
- English translation of the remaining Indonesian strings and comments, including the deploy script output and
  older modules. This was paused; do it when asked.
- The user should test Camera themselves (testing it turns on their webcam).

## Technical pitfalls already hit

- **Editing:**
  - Editing Rust through a Python heredoc mangles `\n` and `\u{...}` escapes. Use a real file-edit tool for those
    lines, and check with grep afterwards.
  - Keep each file's line endings. LF: `deploy-win12-rust.ps1`, `src/photos/*`, `src/media/*`, `src/apps.rs`,
    `src/app_frame.rs`.
  - Parse-check PowerShell scripts with `[System.Management.Automation.Language.Parser]::ParseFile`.
- **`windows` 0.61.3 API locations:**
  - `GlobalFree` and `WINCODEC_ERR_*` are in `Win32::Foundation`.
  - `ClientToScreen`, `ScreenToClient`, and `UpdateWindow` are in `Win32::Graphics::Gdi`.
  - The constant is `FOF_WANTNUKEWARNING`.
  - `WM_MOUSELEAVE` must be defined locally (`0x02A3`); otherwise the `match` arm becomes a catch-all binding.
- **`windows` 0.61.3 API usage:**
  - `ID2D1DeviceContext::SetTarget(&ID2D1Bitmap1)`: pass the bitmap itself, not `Option<&...>`.
  - For gradient brushes, coerce to `&ID2D1RenderTarget` so the plain `CreateGradientStopCollection` is used.
  - To tell `S_OK` from `S_FALSE` in `IMFMediaEngine::OnVideoStreamTick`, call the raw vtable (see
    `media/engine.rs`).
  - A paused video only produces a new frame after `OnVideoStreamTick`, so poll after a seek.
  - Clearing the media source (an empty `SetSource`) fires an error event; `Player::on_error` ignores it when
    nothing is loaded.
- **Probe scripts** live in `%TEMP%\w12probe\`:
  - `snap-photos.ps1 -exe -file -out -keys -wait`: starts the exe on a file, sends keys with `PostMessage`,
    captures with `PrintWindow`, then closes it.
  - `snap-media.ps1 -exe -file1 -file2 -out`: tests the second-launch handoff, clicks the queue button, captures.
  - `shrink.ps1 -files -width`: run it from PowerShell directly.
  - Test media: `%TEMP%\w12probe\media\tone.mp3` and `test-video.mp4` (generated with `C:\Users\andro\bin\ffmpeg`).
