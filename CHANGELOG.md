# Changelog

All notable changes to **AetherRS** are documented in this file.

## 1.0.0 - 2026-12-01

### Added
- **Unified AetherRS Control Center (`aethersettings.exe`):**
  - Single unified **On/Off** switches paired with smart **`[ AetherRS only | Side by Side ]`** selectors for the Desktop Shell, File Explorer, and all 14 native replacement apps.
  - One-click **Smart RAM Preset** (`Max RAM Saver`, `Side by Side`, `Windows 11 Only`) with live 2-second status auto-refresh on Home and Performance & RAM pages.
- **Desktop Shell (`aethershell.exe`):**
  - Free-position desktop icon drag & persistence (`desktop_icons.ini` + `View > Auto arrange icons`).
  - Native **Clipboard History** (`Win+V`) and **Emoji Picker** (`Win+.`) integrated directly into the shell.
  - Automatic `.prev` backup cleanup on startup and full English UI standardization across every dialog, menu, and flyout.
- **Task Manager (`aethertaskmgr.exe`):**
  - Enabled the **GPU** utilization column by default alongside CPU, Memory, Disk, and Network.
- **Fast File Search (`aethersearch.exe`):**
  - Interactive category filter pills (`All`, `Folders`, `Apps`, `Docs`, `Media`) and color-coded file-type badges.
- **Official Visual Gallery (`docs/screenshots/`):**
  - Added 12 high-DPI screenshots showcasing Settings, Task Manager, Photos, Fast File Search, Disk Cleanup, Clock, Calculator, Paint, and Setup.

### Fixed
- **Popup & `Win+X` menu outside-click dismissal:** Updated `track_menu_ex` with temporary `WS_EX_NOACTIVATE` stripping, foreground activation, and a short-lived `WH_MOUSE_LL` outside-click dismiss hook so `Win+X` and shell menus close cleanly when clicking anywhere outside.
- **Shell Start/Stop sequencing:** Stopping AetherRS cleanly restores Windows 11 Explorer before shutting down AetherRS shell processes; starting in `AetherRS only` mode cleanly replaces Explorer and background hosts.
- **Task Manager minimize stability:** Guarded `WM_SIZE` (`SIZE_MINIMIZED`) and `paint_to` against zero-sized client rects and paused sampling while minimized, eliminating minimize aborts.
- **Photos 4K rendering:** Switched `aetherphotos.exe` from hardware DXGI `HwndRenderTarget` to a software-backed `ID2D1DCRenderTarget` + 32-bit DIB double-buffer, fixing blank renders and ensuring crisp 4K display across normal, fullscreen, and capture surfaces.

### Performance
- **Instant app startup (`42–53 ms` warm):** Deferred heavy PDH/DXGI/SCM enumeration in `aethertaskmgr.exe` past the first paint (`1,016 ms` → `45 ms`).
- **Universal idle RAM trimming:** Minimized AetherRS apps (`Task Manager`, `Settings`, `Photos`, `Fast File Search`, `Disk Cleanup`) now release offscreen render buffers and trim their working set to **`2.3–2.6 MB`**.
- **Photos memory reduction:** Capped viewport decode resolution and switched filmstrip neighbors to lightweight `96×68` thumbnails (~26 KB), slashing 4K active Private Bytes by **~81%** (`198 MB` → `38 MB`) and idle Working Set by **98.6%** (`162 MB` → `2.3 MB`).
- **Fast File Search memory reduction:** Interned directory paths (`dir_id: u32`) and removed duplicate lowercase filename strings, cutting active Private Bytes by **56%** (`23.9 MB` → `10.4 MB`).

---

## 0.1.0 - 2026-11-25

### Added
- Asynchronous workers for GSMTC media (`media_worker.rs`), notifications (`notif_worker.rs`), network changes (`net_watch.rs`), and synced LRCLIB lyrics in the notch (`lyrics.rs`).
- Emoji dataset (`emoji_data.rs`) and Start menu context actions (`start_ctx.rs`).
- `aetherfiles` upgrades: custom chrome (`chrome.rs`), extra panels (`extras.rs`), embedded ConPTY terminal with folder sync (`term.rs`), per-folder view state persistence (`viewstate.rs`), folder watcher (`watch.rs`), and thumbnails (`thumbs.rs`).
- Operational scripts: `aether-files-assoc.ps1`, `uninstall-aetherrs.ps1`, `pack-release.ps1`, `-KeepBackups` & `-RestorePoint` flags in `deploy-aetherrs.ps1`, and GitHub Actions CI.

### Fixed
- Replaced cross-thread `SyncCell` globals with atomic wrappers and `Mutex` in `src/sync.rs`.
- Wrapped `Term` in `src/files/term.rs` with `RefCell` and handled `WM_NCDESTROY` before borrowing.
- Deferred periodic `WH_KEYBOARD_LL` re-install while fullscreen games are active outside `--shell` mode.
- Updated `tests/stophosts.rs` to match the expanded process table (`W12STOP_COUNT = 8`).

### Performance
- Tuned `Cargo.toml` release profile (`opt-level = "s"`, `lto = "thin"`, `codegen-units = 1`, `strip = true`).
