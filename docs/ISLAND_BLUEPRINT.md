# Aether Island for Windows — Product & Technical Blueprint

> This page is a plan, not a list of what works today. In 0.8.0 the notch shows media, notifications, timers, the calendar,
> notes, downloads, and cards from scripts. The [pipe protocol](#local-named-pipe-protocol-v2--hardened) below is in the code.

This specification defines how AetherRS evolves its native top-edge **Notch** (`crates/aether-shell-rt/src/notch`) into **Aether Island** — an original, system-level **Windows Floating Activity Hub** that stays **100% native Rust, ultra-lightweight (<15 MB RAM, ~0% idle CPU), and modular**.

Designed from the ground up for Windows desktops and laptops, Aether Island integrates directly with Win32, Direct2D, WinRT, local Named Pipe IPC (`\\.\pipe\aether-island`), hardware telemetry, and developer/automation workflows.

---

## Design Principles

1. **Lightweight:** Native Rust + Direct2D/DirectWrite only (no WebView2/Electron). Strictly bounded memory.
2. **Event-Driven:** Never poll all sensors or apps every few milliseconds. Subscribe to OS events (`GSMTC`, `WM_TIMECHANGE`, `AudioEndpointVolume`, Registry change notifications, Named Pipe messages) and wake timers only when an active deadline exists (`ActivityManager::next_deadline_ms()`).
3. **Native Integration:** Use official Windows APIs (`GlobalSystemMediaTransportControlsSession`, `UserNotificationListener`, `CapabilityAccessManager`, `DXGI`/`PDH`) instead of fragile UI scraping.
4. **Graceful Degradation:** If a sensor (e.g., vendor CPU temp or fan speed) or app integration is unavailable, hide that field cleanly — never show fake numbers.
5. **Privacy-First:** All notifications, media metadata, and AI/dev activity states stay 100% local by default.
6. **Plugin-Ready:** One consistent Activity Engine (`crates/aether-island-sdk`) handles every built-in and third-party activity via `\\.\pipe\aether-island`.
7. **Non-Intrusive:** Fullscreen-aware (auto-hide or minimal during fullscreen video/games), multi-monitor capable, movable position, and toggleable at any time.

---

## Feature Adaptation Matrix

### 1. Core Surface & Interaction Engine *(Layer 1 — P0)*
- **Modes:** `Hidden` (auto-hide when idle), `Compact` (single pill), `Minimal` (detached secondary icon pill when 2+ activities coexist), and `Expanded` (interactive detail card).
- **Activity Engine (`aether-island-sdk::ActivityManager`):** Priority sorting (`Low < Normal < High < Urgent`), `Persistent` vs `Transient { ttl_ms }` lifecycle, activity stacking, focus cycling, auto-collapse, auto-dismiss, deep linking, and interactive action buttons.
- **Windows-Specific Controls:** Movable anchor (top center, left, right, or aligned with laptop notch), Always-on-Top toggle, fullscreen avoidance (video/game profiles), multi-monitor support, adaptive Mica/glass & wallpaper accent, keyboard shortcuts (`Win+Alt+N`), mouse/touchpad/touch support.

### 2. Multimedia & Audio *(Layer 1 — P0)*
- Universal playback via WinRT **GSMTC** (`GlobalSystemMediaTransportControlsSession`) — works automatically across Spotify, YouTube Music, Chrome/Edge/Firefox, VLC, and AetherRS Media without vendor lock-in.
- Now Playing, album art, artist/title, play/pause/prev/next, seek bar, duration, synchronized lyrics (optional), audio output switcher, per-app audio session, and live microphone/recording indicators.

### 3. Privacy & Security Indicators *(Layer 1 — P0)*
- Real-time **Camera in use**, **Microphone in use**, **Screen recording / sharing**, VPN status, and Windows Update status.
- **Boundary:** Display status only — never spoof UAC prompts or replace Windows Hello / Windows Security authentication.

### 4. Timers, Productivity & Calendar *(Layer 1 — P0 / P1)*
- Countdown timer, stopwatch, multiple timers, Pomodoro / Focus sessions, alarms, next calendar event, and meeting countdowns (tightly integrated with `aetherclock.exe`).

### 5. Downloads, File Transfers & Installations *(Layer 1 — P0 / P1)*
- Live progress bar, transfer speed, ETA, size, multiple concurrent transfers, pause/resume/cancel.
- Direct built-in integration with `aetherfiles.exe` / `aethercopy.exe`, plus optional bridges for browsers, archive extractors (ZIP/7z), installers, and cloud sync.

### 6. System Performance Center *(Layer 2 — P0 / P1)*
- A defining advantage over mobile: CPU, GPU, VRAM, RAM, Disk I/O, Network throughput/latency, Battery health/charging/time remaining, and top resource consumers — reusing AetherRS's lightweight telemetry engine from `aethertaskmgr`.
- Hardware-dependent sensors (CPU/GPU temperature, wattage, fan speed, throttling — e.g. AMD Ryzen / Radeon / Intel / NVIDIA) are enabled strictly via capability detection and polled **only while actively displayed**.

### 7. Connectivity & External Devices *(Layer 2 — P1)*
- Wi-Fi status & SSID, Ethernet, Bluetooth connected devices & optional battery levels (headphones/mouse/keyboard/controller), USB plug/eject, external display changes, audio I/O switches, Hotspot, and VPN.

### 8. Communications & Meetings *(Layer 2 — P1)*
- Incoming/active call status, duration, quick mic mute, camera status, screen sharing indicator, and meeting timers for Discord, Microsoft Teams, Zoom, Google Meet, and WhatsApp Desktop (gracefully scoped to what each app's API exposes).

### 9. Notifications & Focus *(Layer 1 — P0)*
- App notification previews, grouping, priority ordering, silent/Do Not Disturb integration, dismissal, and local history.

### 10. Gaming & Entertainment *(Layer 2 — P1 / P2)*
- Game mode non-intrusive behavior, Discord voice status, recording indicator, launcher download progress, and optional telemetry when supported by driver/overlay integration.

### 11. Developer &amp; AI Agent Center *(Layer 3 — Signature Windows Differentiator)*
- **Developer workflows:** Git branch/dirty status, Cargo/build progress, test runs &amp; results, CI/CD pipelines, Docker containers, SSH/terminal sessions, and API health checks.
- **AI Agent Monitor:** Live operational status for local CLI/coding agents (`Preparing`, `Thinking`, `Running tool`, `Reading files`, `Editing code`, `Running tests`, `Waiting for approval`, `Completed`, `Failed`), token/context progress, and task queue — without dumping private internal prompts.
- Powered immediately by **`aether-island-ctl.exe`** (already available in `apps/aether-island-ctl/`).

### 12. Explicitly Out of Scope (Non-Desktop Features)
- Hardware-specific smartphone features that do not belong on a Windows PC (biometric spoofing, mobile NFC payment overlays, cellular SIM alerts, or flashlight indicators). Aether Island focuses strictly on authentic Windows desktop capabilities (Windows Hello status, Nearby Share, laptop charging, Windows Focus, and developer workflows).

---

## Layered Rollout Plan

| Layer | Priority | Scope |
| :--- | :--- | :--- |
| **Layer 1 — Essential Island** | **P0** | Standalone `aetherisland.exe` option, Compact/Minimal/Expanded/Stack UI, `aether-island-sdk` Named Pipe listener, Media GSMTC, Notifications, Timer/Pomodoro, File Transfer (`aetherfiles`/`aethercopy`), Battery/Volume/Brightness/Privacy HUD, Shortcuts. |
| **Layer 2 — Smart Island** | **P1** | System Performance Center (CPU/GPU/RAM/Net/Battery), Bluetooth & USB device status, Calendar/Meetings, Discord/Teams integration, Browser download bridge, Gaming profile. |
| **Layer 3 — Developer & Plugin Island** | **P1–P2** | `aether-island-ctl` hooks for Git/Cargo/Docker/CI/CD & local AI Agents, optional Flight/Delivery/Smart Home community plugins via SDK. |

---

## Local Named Pipe Protocol (`v2` — Hardened)

Endpoint: `\\.\pipe\aether-island` — single-line UTF-8 JSON per message (`PIPE_REJECT_REMOTE_CLIENTS` + current-user-SID-only DACL, max 32 KB/line).

```json
{"v":2,"op":"upsert","id":"build-1","app":"cargo","category":"developer","priority":"high","state":"running","ttl_ms":0,"title":"Release Build","subtitle":"Compiling aether-rs","progress":0.8000,"reply_pipe":"\\\\.\\pipe\\my-app-reply","actions":[{"id":"cancel","label":"Cancel"}]}
```

- **Two-Way Action Callbacks (IPC v2):** When the user clicks an action button in the expanded Aether Island card, `aethershell` sends `{"v":2,"ev":"action","id":"build-1","action_id":"cancel"}` to the producer's `reply_pipe`.
- **PID-Bound Leases:** Persistent activities (`ttl_ms: 0`) are automatically purged if their producer process exits unexpectedly; transient notifications (`ttl_ms > 0`) self-expire cleanly after `ttl_ms`.
- **Privacy HUD:** Camera (green dot) and Microphone (amber dot) indicators update automatically via event-driven `RegNotifyChangeKeyValue` on `CapabilityAccessManager\ConsentStore` (~0% idle CPU).

Quick CLI example using `aether-island-ctl.exe`:

```powershell
# Push a live build or AI agent status
aether-island-ctl push --id build-1 --app cargo --category developer --state running --priority high --title "Release Build" --subtitle "Compiling aether-rs" --progress 80 --ttl 8000

# Dismiss when complete
aether-island-ctl dismiss --id build-1
```
