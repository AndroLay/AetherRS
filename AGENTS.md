# AetherRS — Repository & Engineering Guidelines (`AGENTS.md`)

If `local/SESSION_STATE.md` exists on disk, read it first for local workspace status.
`CLAUDE.md` and `GEMINI.md` point to this file as the single technical reference.

## 1. Core Architecture & Non-Negotiables
- **100% Native Multi-Process Windows 11 Suite:** Rust + Win32 + Direct2D + DirectWrite + WIC. Zero Electron, zero WebView2, zero `powershell.exe` in runtime paths.
- **Ultra-Minimal Supply Chain:** Keep `Cargo.lock` ≤ 35 packages. Prefer native Windows APIs (Windows CNG `bcrypt.dll`, WinHTTP, Named Pipes, WinRT) over external crates.
- **Per-User & Non-Destructive:** Installs under `%LOCALAPPDATA%\AetherRS` without UAC; never modifies Windows system files.
- **3-Layer Strict Crate Boundary:**
  - **Layer 0 (`crates/aether-core`):** OS primitives (`wide`, `sync`, `log`, `crash`, `ini`, `lang`, `hash`/`crypto`, `worker`, `ipc`, `app_frame`, `canvas`, `fmt`, `clamp_safe`). No `WinHTTP`, `D2D1`/`D3D11`, `settings schema`, `pcindex`, `places`, or `flate2`.
    `crates/aether-theme` (color tokens, uses nothing) is layer 0 too, and the only crate of ours that `aether-core` uses.
  - **Layer 1 (Domain Crates):** `aether-text`, `aether-ui`, `aether-pack`, `aether-zip`, `aether-ocr`, `aether-ical`, `aether-tz`, `aether-build`, `aether-schema`, `aether-index`, `aether-http`, `aether-json`, `aether-shell-core`, `aether-shell-rt`, `aether-sensors`, SDKs.
  - **Layer 2 (`apps/aether-*`):** Clustered apps (`aether-files` isolated with `panic = "unwind"`; all other binaries use `panic = "abort"`). No cross-imports between Layer 2 clusters.

## 2. Hard Engineering Rules
1. **Install Directory:** Always use `aether_core::ini::install_dir()`.
2. **IPC & Message Safety:** Use Named Pipes with `CurrentUserPipeSec` + `GetNamedPipeClientProcessId` for cross-process IPC. Never pass raw heap pointers (`Box::into_raw` / `Box::from_raw`) through `LPARAM` on discoverable Win32 windows — use `aether_core::sync::Mailbox`, which sends a number and keeps the value until that window takes it.
3. **COM, Direct2D & Memory Safety:**
   - Pair `CoUninitialize()` / `RoUninitialize()` strictly with `is_ok()`.
   - Never call `.expect()` / `.unwrap()` in Direct2D render hot paths (`D2DERR_RECREATE_TARGET` must recover gracefully).
   - Never call `.clamp(const_min, dynamic_max)` where `dynamic_max` can be smaller than `const_min` — use `clamp_f32_safe` / `ScrollbarMetrics`.
   - Never call `SetProcessWorkingSetSize(-1, -1)`; use lazy GPU teardown + `trim_heaps()` + `CoFreeUnusedLibraries()`.
   - Never edit generated `apps/aether-settings/src/updates/winget_api.rs` manually.
4. **File Size & Quality:** Soft target 600–800 LOC for new/refactored files; no global `#![allow(...)]` in new crates; new crates must pass `cargo clippy -p <crate> -- -D warnings`.
5. **Version:** Always read `env!("CARGO_PKG_VERSION")` — never hardcode version strings.

## 3. Build, Testing & Git Workflow
- **Machine Courtesy:** Run Cargo with `-j 3` and `BelowNormal` priority on dev hosts.
- **2-Track Testing:** `cargo check --workspace` after every batch; run full `cargo test --workspace`, strict Clippy, and GUI/budget suites in consolidated test waves (or when requested).
- **Git Discipline:** Commit cleanly per batch under the user's git identity only. Never push to remote, publish releases, or delete branches/worktrees without explicit confirmation.
