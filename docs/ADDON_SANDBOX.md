# AetherRS Stage 2 Add-on Containment & AppContainer Research (`X5`, `X11–X13`)

This document honestly records what Windows AppContainer isolation can and cannot guarantee for third-party program add-ons (`"kind": "program"`), based on direct Win32 API verification in `crates/aether-shell-core/src/addons/addon_sandbox.rs`.

## 1. Verified Windows Mechanism (`userenv.dll` + Job Objects)

`aether addon sandbox-probe` (`addon_sandbox::probe_appcontainer`) directly exercises:
1. `CreateAppContainerProfile` with **0 capabilities** (no `internetClient`, no `privateNetworkClientServer`, no broad file-system capability).
2. `DeriveAppContainerSidFromAppContainerName` to construct a `SECURITY_CAPABILITIES` token for `CreateProcessW` (`PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES`).
3. `DeleteAppContainerProfile` cleanup so no stale profiles remain.
4. Only in this probe, not for real add-ons yet: `addons::apply_addon_job_limits` (`CreateJobObjectW` + `JOB_OBJECT_LIMIT_PROCESS_MEMORY` + `JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP` + `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`).

## 2. What AppContainer (0 Capabilities) Actually Blocks
- Reading or writing the user's personal directories (`Documents`, `Desktop`, `Downloads`, `Pictures`, `%APPDATA%`, browser profiles).
- Writing to `HKCU` or `HKLM` outside the container's isolated registry storage.
- Opening handles to other user processes (`OpenProcess`) or injecting DLLs into `aethershell.exe` or `explorer.exe`.
- Outbound network connections (when zero network capabilities are declared).

## 3. Honest Limitations (Why Stage 2 Remains Opt-In & Off by Default in the Gallery)
1. **Named pipe ACLs:** By default, an AppContainer process cannot open `\\.\pipe\aether-widgets` unless AetherRS explicitly adds that container's SID to the pipe DACL.
2. **Win32 desktop/window APIs (`X11`):** An AppContainer process cannot directly call `SetWindowPos`, `MoveWindow`, or `RegisterHotKey` on external desktop windows. All Stage 2 desktop control (`window.tile`, `window.focus`, `workspace.switch`, `theme.apply`) must therefore go through AetherRS's explicit allow-listed broker (`allow_desktop_control`, requires explicit `desktop.control` scope — OFF by default).
3. **Existing unsandboxed scripts/tools:** Many user-written PowerShell/Python scripts expect access to standard user tools (`git`, `winget`, local project folders) that fail inside a 0-capability AppContainer.
4. **Current policy (0.8.0):** The public/default Store gallery accepts **Stage 1 (`kind: "data"`) packs only**. Stage 2 (`kind: "program"`) packages remain **disabled by default**, require explicit user opt-in (`--allow-programs` / confirmation), and are always subject to Safe Mode (`--safe-mode`) and circuit breaker protection.

## 4. Stage 2 Replaceable Surfaces Guardrails (`X13`)
- Only `start`, `alttab`, and `notch` may be registered for external replacement.
- If a replacement fails to respond within **500 ms** (`SURFACE_FALLBACK_TIMEOUT_MS`), AetherRS immediately falls back to its built-in surface.
- **Protected recovery paths (`is_protected_surface`)** — `Ctrl+Alt+Shift+Backspace`, *Switch to Windows*, and Safe Mode — are **hard-locked** and can never be overridden by any add-on.
