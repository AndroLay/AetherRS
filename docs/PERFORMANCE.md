# AetherRS 0.7.1 Performance Measurements

Every number in this document was measured directly on real Windows 11 x64 systems. Where a result depends on hardware GPU acceleration or reflects clean-VM vs. active-laptop conditions, that context is stated explicitly.

---

## 1. Test Environments & Methodology

1. **Clean VMware Workstation Pro VM (`AetherTestVMware`, 4 vCPU, 4 GB RAM, 1440Ã—900, Windows 11 Enterprise Evaluation Build 26100, headless `nogui`):** Reverted to a clean `ready` snapshot before every run, installed cleanly via `AetherRS-Setup-0.7.1.exe --silent`, and sampled across 5-second idle windows (28 Dec 2026).
2. **Physical Laptop (GPU, 1920Ã—1200 @ 150% DPI):** AMD Ryzen 7 7735HS, Windows 11 x64, active daily desktop session (24â€“28 Dec 2026).
3. **Metric definition:** *Private memory* (`PrivateMemorySize64`, Task Manager "Commit / Private Working Set") is reported alongside Working Set so shared Windows system DLLs are not double-counted.

---

## 2. Measured Results (`v0.7.1`, 28 Dec 2026)

| Component / Workload | Measured Private RAM | Measured CPU / GPU / Latency | Environment | Notes |
| --- | :---: | :---: | --- | --- |
| **Desktop shell idle (`aethershell.exe`)** | **19.0 â€“ 25.6 MB** *(clean VM)*<br>**25 â€“ 50 MB** *(active laptop)* | **0.94% of 1 core** *(VM software D2D)*<br>**~0.4 â€“ 0.6%** *(GPU laptop)*<br>**0.0% GPU idle** | VMware Win11 `1440Ã—900` & Physical Laptop | Includes Floating Dock + macOS Magnification, Live Behind-Window Acrylic Glass (2s non-forced capture throttle), Start Menu, Notch, Quick Settings, Widgets, Notification Worker. |
| **Notepad (`aethernotepad.exe`)** | **2.43 MB** *(16.3 MB WS)* | **`0.00%` CPU idle** (`dCPU_5s = 0.000s`)<br>**`0.0%` GPU idle** | VMware Win11 `1440Ã—900` (`v0.7.1`) | Caret blink timer (`TIMER_CARET`) now pauses automatically on `WM_ACTIVATE(WA_INACTIVE)` and `WM_SIZE(SIZE_MINIMIZED)` (down from ~1.56â€“3.45% continuous background CPU in 0.7.1). |
| **Resource Governor (`aethergov.exe`)** | **1.7 MB** *(2.9 MB WS)* | **~0.12% CPU avg** over 25h uptime<br>**0.0% GPU** | Physical Laptop (`v0.7.1`) | Adaptive sleep doubles polling interval when system RAM is comfortable (`tier == 0`). |
| **File Explorer (`aetherfiles.exe`)** | **16.3 MB** *(120-file `.exe`/`.msi` folder)* | 500 warm LRU icon lookups **< 100 ms** (100% cache hit), **0.0% idle CPU/GPU** | VMware Win11 & `o1_o5_units` benchmark | Async 2-worker COM-STA icon pipeline + `FileIconInit(TRUE)` + bounded LRU (`<= 2048` entries). |
| **Calculator (`aethercalc.exe`)** | **3.5 â€“ 4.9 MB** | **0.0% idle CPU/GPU** | VMware Win11 & Physical Laptop | Standard, Scientific, Programmer, Graphing, Unit & Currency converters. |
| **Settings close time (`aethersettings.exe`)** | **~18 MB** while open | **48 ms** close (GPU laptop), **91 â€“ 121 ms** (no-GPU VM) | VMware Win11 & Physical Laptop | ~50Ã— faster than pre-0.7.0 WARP teardown. |
| **Live Wallpaper (`aetherwall.exe`)** | **2.0 MB** *(hidden/paused)*<br>**9.6 â€“ 58.5 MB** *(1080p video active)* | Auto-pauses on fullscreen apps/games | Win11 VM | Preserves last rendered frame during recovery without black flash. |
| **Disk Cleanup scan (`aethercleanup.exe`)** | **~11 MB** | **3.1 s** across 777,000 files | Physical Laptop | 5Ã— faster than prior 15.1 s; preserves files modified within 24 hours. |
| **ZIP compression (`aetherfiles.exe`)** | â€” | **~3 s** for a 1.1 GB folder vs **71 s** in Windows Explorer | Physical Laptop | Multi-threaded `aether-zip` supporting ZIP, TAR.ZST, TAR.XZ. |
| **Disabling Windows Widgets policy (opt-in)** | Saves **~118.9 MB** across 7 `Widgets.exe` / WebView2 processes | â€” | VMware Win11 | Uses official `AllowNewsAndInterests = 0` policy; restored on uninstall. |

---

## 3. Release Binary Sizes (`v0.7.1`, LTO Release)

| Binary | Size |
| :--- | ---: |
| `aethershell.exe` | `4.383 MB` |
| `aethersettings.exe` | `3.638 MB` |
| `aetherfiles.exe` | `2.319 MB` |
| `aethernotepad.exe` | `0.988 MB` |
| `aetherphotos.exe` | `0.913 MB` |
| `aethermedia.exe` | `0.868 MB` |
| `aetherstore.exe` | `0.584 MB` |
| `aethergov.exe` | `0.498 MB` |
| **`AetherRS-Setup-0.7.1.exe`** *(all 27+ binaries + 7 languages)* | **`38.76 MB`** |

---

## 4. Honest Boundaries & Caveats

- **Live Video Wallpaper (`fps=60`):** Running a 60 fps MP4 wallpaper consumes active video-decode CPU/GPU while the desktop is visible; built-in shader/gradient scenes or static wallpapers use significantly less power.
- **Microsoft Store / UWP apps:** Some Store apps require Windows Explorer's immersive shell (`uwp_host.rs`). AetherRS launches Explorer quietly on demand and releases it when those apps close.
- **AetherRS Store & Add-ons:** When closed, Store uses **0 processes, 0 MB RAM, 0% CPU**. Installed themes and Stage 1 add-ons are data-only manifests with zero background execution.
- **GPU-dependent workloads:** 4K hardware video decode, 120â€“144 Hz refresh pacing, and Game Bar capture depend on physical GPU hardware and are not representative on software-rendered VMs.

