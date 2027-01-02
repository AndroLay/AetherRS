# AetherRS 0.8.0 Performance Measurements

What was measured, exactly how it was measured, and what the numbers do and do not say.

---

## 1. How it was measured

- **Host & virtualization:** **VMware Workstation Pro** (Type-2 hypervisor running in pure **AMD-V** hardware virtualization mode, with Hyper-V/WHP/VBS disabled on the host for near-native CPU & I/O execution) on an **AMD Ryzen 7 7735HS** laptop.
- **Virtual PC configuration:** **Windows 11 (build 26100)**, **4 vCPU**, **6.5 GB RAM** (no `.vmem` disk paging), virtual **NVMe** (`nvme0:0`), **vmxnet3** NIC, and **VMware SVGA 3D**.
- **Identical starting state:** Both sides started from the exact same saved `ready` snapshot:
  1. Revert VM to `ready` snapshot and boot.
  2. For AetherRS: run silent install (`AetherRS-Setup.exe --silent --startup`, took **10 seconds**).
  3. Perform a full Windows restart, wait until the desktop is ready, then wait **45 seconds** untouched.
  4. **Idle desktop measurement (`60 seconds`):** sample `WorkingSetPrivate` (private working set), `PrivateMemorySize64`, and 1-core CPU time delta across every desktop process without user input.
  5. **App launch measurement (`1 warm-up + 3 measured runs`):** open each app four times; discard the first warm-up launch and report the **median** of runs 2–4:
     - **seen:** milliseconds until the main window first becomes visible.
     - **ready:** milliseconds until the rendered window stops changing for 1 second.
     - **Memory:** private memory (`PrivateMemorySize64`) added by the app's process(es).
- **When:** **2 January 2027** (matched Windows vs AetherRS run on the AMD-V/NVMe VM). The 8-widget *Aurora* preset reading below was measured on **1 January 2027** on the earlier 4 GB VM baseline.
- **What counts as "desktop":**
  - **Windows desktop:** `explorer.exe`, `StartMenuExperienceHost`, `SearchHost`, `ShellHost`, `Widgets`, `CrossDeviceResume`, and WebView2 hosts belonging to Widgets/Search.
  - **AetherRS:** every running `aether*` process (`aethershell`, `aetherboot`, etc.) plus any Windows shell host that stays running (`ShellHost.exe`).

---

## 2. The desktop at rest

| | Windows desktop | AetherRS only *(2 Jan, 45s settle)* | AetherRS only *(2 Jan, 60s settle)* | AetherRS only, 8 widgets *(1 Jan)* |
| --- | ---: | ---: | ---: | ---: |
| **Memory of the desktop** *(private working set)* | 133.3 MB | **21.7 MB** | **14.9 MB** | **22.0 MB** |
| **Processor time** *(of one core)* | 0.62% | **0.34%** | **0.34%** | 1.64% |
| **Whole PC memory used** *(reference only)* | 2.57 GB | **1.93 GB** | **1.96 GB** | — |

- Breakdown of *AetherRS only* at 45 s settle (**21.7 MB**): `aethershell.exe` (16.5 MB) + `aetherboot.exe` (0.6 MB) + Windows `ShellHost.exe` (4.6 MB). At 60 s settle (**14.9 MB**): `aethershell.exe` (9.8 MB) + `aetherboot.exe` (0.6 MB) + `ShellHost.exe` (4.5 MB).
- Breakdown of *Windows desktop* (**133.3 MB**): `StartMenuExperienceHost` (40.4 MB) + `explorer.exe` (31.7 MB) + `SearchHost` (28.7 MB) + `msedgewebview2` (21.9 MB) + `CrossDeviceResume` (4.7 MB) + `ShellHost` (4.4 MB) + `Widgets` (1.5 MB).
- **Not running in *AetherRS only*:** `explorer.exe`, `StartMenuExperienceHost`, `SearchHost`, `Widgets`, `msedgewebview2` shell hosts, and `CrossDeviceResume`.
- *8 widgets* is the ready-made desktop **Aurora** (clock, calendar, system, network, to-do, top processes, search, shortcuts, plus CPU/RAM in the bar). Live graphs read and redraw continuously, so they use more CPU than the default 2-widget desktop.
- **Active use vs at rest:** The **15–22 MB** figure is the quiet idle baseline with default widgets. In real daily use, desktop memory naturally climbs higher (often ~35–70+ MB temporarily) when adding many widgets, opening Start / Quick Settings / Notch / Edit Desktop, caching icon packs and taskbar previews, or enabling live video wallpapers, then settles back down when panels close.
- In **Side by side** and **Apps only** modes, the Windows desktop stays running, so its memory sits on top of AetherRS.
- Whole-PC memory is shown for context only; background Windows Update and Defender activity fluctuates across reboots.

---

## 3. Opening an app

Median of 3 launches (after 1 warm-up) on the same Windows 11 VM (`2 January 2027`). **Seen** = window appears; **ready** = rendered UI settles.

| Application | Windows: seen / ready | Windows Memory | AetherRS: seen / ready | AetherRS Memory |
| --- | ---: | ---: | ---: | ---: |
| **File Explorer** | **461 ms** / 1,631 ms | 56.8 MB | 478 ms / **1,222 ms** | **16.5 MB** |
| **Photos** *(gallery + built-in editor)* | 716 ms / 1,470 ms | 55.6 MB | **79 ms** / **141 ms** | **20.8 MB** |
| **Settings** | 797 ms / 820 ms | 58.9 MB | **168 ms** / **221 ms** | **22.4 MB** |
| **Notepad** *(Markdown + split preview)* | 573 ms / 1,255 ms | 24.1 MB | **59 ms** / **109 ms** | **2.4 MB** |
| **Calculator** | 714 ms / 1,459 ms | 43.3 MB | **45 ms** / **61 ms** | **3.0 MB** |
| **Task Manager** | — | — | **61 ms** / **1,088 ms** | **13.2 MB** |

- Windows File Explorer opens its frame slightly earlier because `explorer.exe` is already resident; AetherRS File Explorer finishes painting its folder contents ~410 ms earlier while using ~3.4× less private memory.
- **Photos** releases its duplicate CPU pixel buffer immediately after uploading to Direct2D and only reloads full editing buffers when you press **Edit (`Ctrl+E`)**, cutting viewer memory from 27 MB to **20.8 MB** on the 1600×1000 test image (with larger savings on 4K photos).
- **Task Manager** opens immediately without requiring an administrator UAC prompt (elevation is only requested if you choose an admin-only action).

---

## 4. Sizes

| | 0.7.1 | 0.8.0 |
| --- | ---: | ---: |
| `AetherRS-Setup.exe` (all 28 programs + 7 languages) | 38.76 MB | **16.35 MB** |
| `aethershell.exe` | 4.38 MB | **3.50 MB** |
| `aethersettings.exe` | 3.64 MB | **2.48 MB** |

`scripts/measure-budget.ps1` enforces hard size, memory, and CPU gates in CI ([why](decisions/0003-budgets-are-gates.md)).

## Measured with 0.7 (bare-metal laptop)

Not repeated for 0.8.0, on a laptop with an AMD Ryzen 7 7735HS: packing a folder of 1.1 GB as ZIP took about 3 seconds (71 in Windows Explorer), and Disk Cleanup scanned 777,000 files in 3.1 seconds.

---

## 5. Limits of these numbers

- **Live Video Wallpaper (`fps=60`):** Running a 60 fps MP4 wallpaper consumes active video-decode CPU/GPU while the desktop is visible; built-in shader/gradient scenes or static wallpapers use significantly less power.
- **Microsoft Store / UWP apps:** Some Store apps require Windows Explorer's immersive shell. AetherRS launches Explorer quietly on demand and releases it when those apps close.
- **AetherRS Store & Add-ons:** When closed, Store uses **0 processes, 0 MB RAM, 0% CPU**. Installed themes and Stage 1 add-ons are data-only manifests with zero background execution.
- **GPU-dependent workloads:** 4K hardware video decode, 120–144 Hz refresh pacing, and Game Bar capture depend on physical GPU hardware and are not representative on virtualized GPUs (`VMware SVGA 3D`).
