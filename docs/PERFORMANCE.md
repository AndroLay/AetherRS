# AetherRS 0.7.0 Performance Measurements (`R1`)

Every number in this document was measured directly on real Windows 11 systems. Where a result is comparable to stock Windows or depends on GPU hardware, that limitation is stated explicitly. Only stock Windows 11 is used as the baseline.

---

## 1. Environments & Methodology

1. **Physical Laptop (GPU, 1920×1200 @ 150% DPI):** AMD Ryzen 7 7735HS, Windows 11 x64. Measured before and during 0.7.0 development (24–25 Dec 2026).
2. **Clean VMware Workstation Pro VM (`AetherTestVMware`, 4 vCPU, 4 GB RAM, 1024×768, Windows 11 Enterprise Evaluation Build 26100, headless `nogui`):** Reset to a clean `ready` snapshot before each measurement suite, 3 samples per run, verified on commit `4db8ea8` and `58934e6` (27 Dec 2026).
3. **Metric definition:** *Private memory* (`PrivateMemorySize64`, Task Manager "Commit / Private Working Set") is reported rather than shared Working Set so shared Windows DLLs are not double-counted.

---

## 2. Measured Results (`v0.7.0`, commit `4db8ea8` / `58934e6`)

| Component / Workload | Measured Value | Environment & Commit | Notes |
| --- | --- | --- | --- |
| **Desktop shell idle (`aethershell.exe`)** | **11.8 – 25.3 MB** private RAM (3 samples after `aetherboot --switch`: `15.7`, `25.3`, `24.1 MB`; minimal idle: `11.8 MB`) | VMware Win11 (`4db8ea8` / `58934e6`, 27 Dec 2026) | Includes taskbar/dock, Start, Notch, Quick Settings, notification worker, and hot edges. |
| **Desktop shell in active laptop use** | **25 – 50 MB** private RAM, **~0.39 – 0.6%** of one CPU core idle | Physical laptop Ryzen 7 7735HS (24–25 Dec 2026) | `aethergov.exe`: `0.5 MB` private, `~0.22%` CPU when enabled; `0 MB` / `0%` when turned off. |
| **Binary size (`aethershell.exe`)** | **4.059 MB** (hard budget: ≤ 4.250 MB) | Release LTO (`4db8ea8`, 27 Dec 2026) | Standalone all-in-one installer (`AetherRS-Setup-0.7.0-4db8ea8.exe`): **35.46 MB** for all 27 executables + 6 languages. |
| **Notepad (`aethernotepad.exe`)** | **2.3 – 2.4 MB** private RAM | VMware Win11 (`4db8ea8`, `2.3 MB`) & laptop (`2.4 MB`, `75 ms` minimized start) | Multi-tab Direct2D editor + live Markdown formatting + table preview. |
| **Calculator (`aethercalc.exe`)** | **3.5 – 4.9 MB** private RAM | VMware Win11 (`4db8ea8`, `3.5–3.6 MB`) & laptop (`4.9 MB` idle) | Standard, Scientific, Programmer, Graphing, Unit & Currency converters. |
| **File Explorer (`aetherfiles.exe`) with 120 `.exe`/`.msi`/`.txt` files** | **16.3 MB** private RAM; 500 warm LRU icon lookups **< 100 ms** (100% cache hit) | VMware Win11 (`58934e6`, 27 Dec 2026) & `o1_o5_units` benchmark | Async 2-worker COM-STA icon pipeline + `FileIconInit(TRUE)` + bounded LRU (`<= 2048` entries). |
| **Settings close time (`aethersettings.exe`, `R3`)** | **91 – 121 ms** on no-GPU VM (down from **6,064 ms**, ~50× faster); **48 ms** on GPU laptop | VMware Win11 (`4db8ea8`, 27 Dec 2026) | Window state persisted in `WM_CLOSE`; skips slow software WARP teardown when idle. |
| **Live Wallpaper (`aetherwall.exe`, `V4` / `Q7`)** | **2.0 MB** private while hidden/paused; **9.6 – 58.5 MB** active/peak on 1080p video | Win11 VM (`3ef9683`, 25 Dec 2026) | Down from ~571 MB leak prior to 0.7.0; pauses automatically on fullscreen apps/games and preserves last frame without black flash. |
| **Disk Cleanup folder scan (`M15`)** | **3.1 s** for 777,000 files (5× faster than prior 15.1 s) | Physical laptop (24 Dec 2026) | Preserves files modified within the last 24 hours. |
| **ZIP compression (`aetherfiles.exe`)** | **~3 s** for a 1.1 GB folder vs **71 s** in built-in Windows Explorer | Physical laptop (25 Dec 2026) | Multi-threaded `aether-zip`, supports ZIP, TAR.ZST, TAR.XZ. |
| **Disabling Windows Widgets policy (`V31`, opt-in)** | Saves **~118.9 MB** across 7 `Widgets.exe` / WebView2 processes when disabled | VMware Win11 (`c50ac99`, 26 Dec 2026) | Uses official `AllowNewsAndInterests = 0` policy; restored cleanly on uninstall. |

---

## 3. Honest Boundaries & Caveats

- **Total PC memory:** In a clean VMware VM after restart, total OS RAM with AetherRS is broadly similar to stock Windows because Windows core services remain untouched; AetherRS's savings come from its own lightweight Rust shell (`~12–25 MB` vs Explorer/Widgets/Search WebView2 hosts) and optional opt-in *Save memory* controls (`V31`, `N1–N5`).
- **Microsoft Store / UWP apps:** Some Store apps require Windows Explorer's immersive shell (`uwp_host.rs`). AetherRS starts Explorer on demand in the background and releases it once those apps close.
- **Add-ons & Store (`X1–X13`):** Turned off = **0 processes, 0 MB RAM, 0% CPU**. Stage 1 packages are pure data (no background execution).
- **GPU-dependent workloads:** 4K video wallpaper hardware decode, 120–144 Hz frame pacing, and Xbox Game Bar overlay recording depend on a physical GPU and cannot be benchmarked meaningfully on software-rendered VMs.
