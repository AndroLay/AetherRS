# AetherRS 0.7.1 — Public Beta Release Notes

**AetherRS 0.7.1** is our biggest milestone yet — bringing **Live Behind-Window Acrylic Glass**, **macOS-style Taskbar Dock Magnification**, **Desktop Studio v2**, **Photos Gallery + Windows 11-style Image Editor**, **Media Player Visual Library**, **AetherRS Store (Preview)**, **Universal Bluetooth Pairing**, and major **CPU/RAM & notification-noise optimizations** into a single **`38.76 MB`** standalone Windows 11 x64 installer.

> **Installer:** `AetherRS-Setup-0.7.1.exe` (`38.76 MB`)
> **SHA-256:** `6889826C232BAFF0185713120FEF5FB5EF13971E9708A2E6EA7C43417D2E410F`
> **Platform:** Windows 11 x64 (Apache-2.0, 100% open source, zero telemetry, zero Windows system file modifications)

---

## Highlights in 0.7.1

### 1. Live Behind-Window Acrylic Glass & macOS Dock Magnification
- **True Behind-Window Frost:** Start Menu, Quick Settings, and Floating/Classic Taskbar now sample and blur the actual open windows directly behind them (`SRCCOPY` without `CAPTUREBLT` + 2-pass blur), preserving crisp rounded corners and live hover magnification without DWM black boxes.
- **macOS-Style Taskbar Magnification:** Smooth parabolic hover magnification across dock icons with adaptive spacing, spring easing, and instant toggle in *Edit Desktop* or *Settings > Personalisation > Taskbar*.
- **Taskbar Live Window Previews:** Hovering app icons shows interactive DWM thumbnails with hover-retention and per-window close (`×`) buttons.

### 2. Desktop Studio v2 (`Edit Desktop`)
- **Full 3-Panel Visual Studio:**
  - **Left Library:** Desktop Widgets + **Taskbar Parts** with miniature visual previews of every taskbar component.
  - **Center Live Stage:** Interactive scaled desktop preview with zero-flicker dragging and grid snapping (eliminating per-frame `EnumWindows` stalls).
  - **Right Contextual Properties:** Surface Style (Frameless / Glass / Tinted / Solid / Outline), Scale, Text Size, Opacity, Corners, Accent Color, Quick Position, and Undo/Redo.
- Clicking **Get more in the AetherRS Store** now cleanly exits Edit Mode and launches `aetherstore.exe` directly.
- Fixed re-entrant `RefCell` panics in `studio.rs` during rapid widget selection.

### 3. Photos Gallery + Built-in Windows 11-Style Image Editor (`aetherphotos.exe`)
- **Instant Photo Gallery:** Fast `IShellItemImageFactory` thumbnail cache + non-clearing queue so 4K and OneDrive photos load reliably without stalling; scrollable sidebar (`All photos`, `Favorites`, `Screenshots`, `Camera Roll`, `Folders`) and accurate right-click menus.
- **Built-in Image Editor (`Ctrl+E`):**
  - **8-Handle Interactive Crop & Rotate:** Drag any corner diagonally, any edge horizontally/vertically, or drag the interior frame to reposition, with native Windows resize cursors.
  - **9 Light & Color Adjustments:** Brightness, Exposure, Contrast, Highlights, Shadows, Saturation, Warmth, Tint, and Vignette.
  - **Filters & Non-Destructive Saving:** Instant preview with *Reset*, *Save a copy*, and *Save*.

### 4. Media Player Visual Library Gallery (`aethermedia.exe`)
- Redesigned start experience matching AetherRS Photos: scrollable folder sidebar (`All media`, `Videos`, `Music`, `Recent`, custom folders), 16:9 thumbnail cards for videos and audio, and instant switching between Library and Player.

### 5. AetherRS Store — *Preview · In Development* (`aetherstore.exe`)
- Dedicated PerMonitorV2 HD app (`0.58 MB`) with a custom embedded icon searchable directly from the Start Menu.
- Browse **Global Themes** (5 curated presets), **Icon Themes**, **Cursor Themes**, **Desktop Widgets**, and **Notch Styles** with 3-slide visual previews, local pack installation, File Explorer folder browsing, and an inline **Bug Reporter**.
- Transparently labeled *Preview · In Development* while online catalog sync is being built.

### 6. Unified Settings, Accessibility & Hardware Polish (`aethersettings.exe`)
- **5 Curated Global Themes:** *Aether Glass*, *macOS Frost*, *Midnight Obsidian*, *Familiar Windows*, and *Nordic Calm*.
- **Accessibility Fixes:** Fixed **Text Size**, **Mouse Pointer Size** (`SPI_SETCURSORSIZE` + `CursorBaseSize` + `SPI_SETCURSORS`), **Magnifier** actual-state verification, and reliable **Narrator** On/Off toggle (hardware scan codes + UAC fallback + UIA throttling).
- **Consistent Controls Everywhere:** 120fps smooth slider drag previews, fixed-anchor Reset buttons, and mouse-wheel adjustment on all sliders & numeric steppers.
- **Mobile Hotspot Inline QR:** Renders real local Wi-Fi QR codes directly inside Settings (never launches Photos externally).
- **Accounts > Your info** subpage, **Default Web Browser** parity with Default Apps, **Docked Contextual Guide** (never obscures content), and **Core Audio Per-App Volume Mixer** showing real app names and icons.
- **Universal Bluetooth Pairing:** Fixed `ERROR_PROC_NOT_FOUND` (Error 127) via `bthprops.cpl` + two-stage WinRT → Classic pairing with SSP *Just Works* and native PIN/passkey dialogs.

### 7. Notification Quietness & CPU/RAM/GPU Optimizations
- **Eliminated Random Notification Replays & Alarm-Like Sounds:**
  - Monotonic 512-ID seen-ring in `notif_worker.rs` prevents historical Windows toasts from replaying after Action Center reconnects or sleep/wake, plus 20-second burst deduplication for chat apps.
  - Increased Windows Security (`defender_watch.rs`) Controlled Folder Access cooldown from 60s to 5 minutes.
  - Added 5-second shell startup grace, 4-second charger/battery sound debounce, and softened `low` / `alert` chimes.
- **Measured Resource Wins (`0.7.1`):**
  - **`aethernotepad.exe`:** Pauses `TIMER_CARET` when unfocused or minimized -> idle CPU dropped from **~1.56–3.45% continuous** to **`0.00%`** (`2.43 MB` private RAM).
  - **`aethershell.exe`:** Throttled passive behind-window glass captures to `2000 ms` (still instant `force=true` when opening Start/Quick Settings) -> **`25.64 MB`** private RAM idle on clean Win11 VM, **`0.0%` GPU** idle.
  - **`aethergov.exe`:** Adaptive idle backoff when system RAM is comfortable (`tier == 0`) -> **`1.7 MB`** private RAM, **`~0.12%`** avg CPU.

---

## Verification Summary
- **Unit & Integration Tests:** 288 passed, 0 failed.
- **Clean VMware Win11 (`1440×900`) Showcase & Benchmark:** `INSTALL_EXIT=0`, `SHELL_ALIVE=True`, `CRASH_BYTES=0`, all 14 feature demo scenes & 21 screenshots visually verified.

## Transparency & Active Development
- **When Windows Explorer stays active:** In **Side by side** mode, **Apps only** mode, or whenever a Microsoft Store / UWP app requires Explorer in the background, Windows' own `explorer.exe` and shell hosts add a modest extra RAM/CPU footprint. In exchange, you get seamless compatibility with Microsoft Store apps, classic shell extensions, non-destructive mode switching that keeps all open apps alive, and instant recovery back to Windows. Use **AetherRS only** when you want the leanest memory footprint (Explorer only wakes on demand).
- **Actively evolving beta:** AetherRS is under continuous active development. While the core shell, apps, and safety fallbacks are thoroughly tested, you may still encounter occasional edge-case bugs or features that are still maturing across releases (such as **AetherRS Store's** online community catalog, clearly marked *Preview · In Development*, while local packages and built-in themes work today). Community feedback directly guides each update.
- **Unsigned binary:** Windows Defender SmartScreen may show *"Unknown publisher"* until code-signing is added. Always verify the SHA-256 hash above or build from source.
- **Platform focus:** Built and verified for **Windows 11 x64** (**Windows 10** is not yet tested).

## Upgrade / Recovery
- Run `AetherRS-Setup-0.7.1.exe` directly over any previous version — your themes, widgets, and settings are preserved.
- To return to stock Windows Explorer at any time: *Settings > Home > Windows only*, press **`Ctrl+Alt+Shift+Backspace`**, or uninstall via Windows *Installed Apps*.


