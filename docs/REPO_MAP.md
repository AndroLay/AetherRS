# AetherRS 5-Minute Contributor Repo Map

Quick guide to find where each feature lives and how to verify changes locally without needing a VM.

## Workspace Layout

- **`crates/` (8 internal crates, mostly zero-dependency):**
  - `crates/aether-core`: shared UI/Win32 primitives (`canvas`, `lang`, `ini`, `reg`, `motion`, `corners`, `text_edit`, `uia`, `sync::SyncCell`).
  - `crates/aether-theme`, `crates/aether-text`, `crates/aether-tz`, `crates/aether-ical`, `crates/aether-zip`, `crates/aether-island-sdk`, `crates/aether-widget-sdk`.
- **`src/bin/`**: thin entrypoints for the 28 executables.
- **`lang/`**: 6 synchronized translation files (`de.txt`, `es.txt`, `id.txt`, `pt-BR.txt`, `ru.txt`, `zh-CN.txt`, format `English = Translation`).

## Feature -> Source Path Map

| Area | Primary Files |
| :--- | :--- |
| **Shell lifecycle & boot** | `src/bin/aetherboot.rs`, `src/watch.rs`, `src/to_windows.rs` |
| **Taskbar, Dock & AppBar** | `src/shell/core_c2/`, `src/shell/core_c3/appbar.rs`, `src/shell/core_c3/tray_host.rs`, `src/shell/barhide.rs` |
| **Start, Search & Hotkeys** | `src/shell/start.rs`, `src/shell/start_draw.rs`, `src/shell/hotkeys.rs`, `src/shell/core_c3b/desktop.rs`, `src/shell/core_c4b.rs` |
| **Notch / Island & Downloads** | `src/shell/notch/`, `src/shell/island_host.rs`, `src/shell/downloads.rs` |
| **Desktop Widgets & Calendar** | `src/shell/widgets/`, `src/shell/calendar.rs`, `src/shell/cal_sync.rs` |
| **Clipboard History (`Win+V`)** | `src/shell/cliphist.rs`, `src/shell/cliphist_ui.rs` |
| **File Explorer & Open With** | `src/files/` (`frame.rs`, `ctxmenu.rs`, `openwith.rs`, `details.rs`, `icon_pipeline.rs`, `picker.rs`, `archive.rs`, `ops.rs`) |
| **Copy Dialog & Lock Inspector** | `src/copy_dlg/mod.rs`, `src/copy_dlg/problem.rs` |
| **Settings & Themes** | `src/aether_settings/` (`ui.rs`, `model/schema.rs`, `model/themes.rs`, `model/proc_ctrl.rs`, `model/default_apps.rs`, `model/storage.rs`) |
| **Add-ons & Store** | `src/store_app/`, `src/addons.rs`, `src/addon_store.rs`, `src/addon_sandbox.rs`, `src/icon_convert.rs` |
| **System Tools & Companion Apps** | `src/admin/`, `src/taskmgr/`, `src/notepad/`, `src/cleanup/`, `src/tools/`, `src/calc/`, `src/clock/`, `src/photos/`, `src/media/`, `src/snip/`, `src/livewall/` |
| **CLI & MCP Server** | `src/agent/` (`cli.rs`, `mcp.rs`, `actions.rs`, `apps.rs`) |
| **Installer** | `src/installer/`, `scripts/pack-installer.ps1` |

## Fast Local Verification Commands

```powershell
# 1. Core crate & translation completeness tests (< 5 s)
cargo test -p aether-core --lib
cargo test -p aether-zip -p aether-ical -p aether-widget-sdk

# 2. Targeted integration tests
cargo test -p aether-rs --test v071_p0 --test themes --test picker --test widget_logic

# 3. CI Clippy correctness gate
cargo clippy --workspace --all-targets -- -A clippy::all -D clippy::correctness -D clippy::suspicious
```

## Guardrails for Every PR

1. Never write to `HKLM\...\Winlogon\Shell` or add background daemons.
2. Keep `aethershell.exe <= 5.0 MB` in release builds.
3. Any new user-facing string in `installer/` or `lang/` must be added to all 6 `lang/*.txt` files (verified by `lang::tests::shipped_files_are_complete`).
4. Follow **Extract -> Drop Borrow -> Call Win32** around `RefCell` in WndProc handlers to prevent reentrancy panics.
