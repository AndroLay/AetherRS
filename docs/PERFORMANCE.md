# AetherRS 0.8.0 Performance Measurements

What was measured, how, and what the numbers don't say.

---

## 1. How it was measured

- **Where:** a virtual PC with Windows 11 (build 26100), 4 processor cores, 4 GB of memory, and no graphics card. Each side started from the same saved state: install, restart, wait about three minutes, then read for 60 seconds without touching anything.
- **When:** 31 December 2026, one reading per side. Opening an app was measured three times; the middle value counts.
- **Memory** is the *private working set*, what Task Manager shows as "Memory": what a program uses for itself alone. Memory that programs share is not counted, on both sides.
- **The Windows desktop** is Explorer with Start, Search, Widgets and their helpers. **AetherRS** is every running `aether*` program, plus the part of the Windows desktop that keeps running.

## 2. The desktop at rest

| | Windows desktop | AetherRS only |
| --- | ---: | ---: |
| Memory of the desktop | 199 MB | **18 MB** |
| Processor time, of one core | 1.28% | **0.41%** |

- The 18 MB are 12 MB of AetherRS and 6 MB of `ShellHost.exe`, which Windows keeps running.
- Not running in *AetherRS only*: Explorer, the Start and Search hosts, Widgets with its six web processes, and the helper for resuming from a phone.
- In *Side by side* and *Apps only* the Windows desktop stays, so its share comes on top of that of AetherRS.
- The memory of the whole PC is not compared: Windows Update and Defender were at work and use more than either desktop.

## 3. Opening an app

"Seen" is when the window is there, "ready" when its content stands.

| | Windows: seen / ready | Memory | AetherRS: seen / ready | Memory |
| --- | ---: | ---: | ---: | ---: |
| File Explorer | **771 ms** / 2,945 ms | 57 MB | 953 ms / **1,469 ms** | **13 MB** |
| Photos | 720 ms / 1,918 ms | 114 MB | **149 ms** / **292 ms** | **27 MB** |
| Settings | 997 ms / 998 ms | 59 MB | **266 ms** / **326 ms** | **23 MB** |
| Notepad | 495 ms / 1,415 ms | 24 MB | **91 ms** / **155 ms** | **2.5 MB** |

The window of File Explorer comes 0.2 seconds later than that of Windows, whose Explorer is already running; its files are there earlier.

## 4. Sizes

| | 0.7.1 | 0.8.0 |
| --- | ---: | ---: |
| `AetherRS-Setup.exe`, every app and seven languages | 38.76 MB | **15.9 MB** |
| `aethershell.exe` | 4.38 MB | **3.50 MB** |
| `aethersettings.exe` | 3.64 MB | **2.47 MB** |

`scripts/measure-budget.ps1` stops a change that goes over the limits for size, memory or processor time ([why](decisions/0003-budgets-are-gates.md)).

## Measured with 0.7

Not repeated for 0.8.0, on a laptop with an AMD Ryzen 7 7735HS: packing a folder of 1.1 GB as ZIP took about 3 seconds (71 in Windows Explorer), and the scan of Disk Cleanup took 3.1 seconds for 777,000 files.

---

## 5. Limits of these numbers

- **Live Video Wallpaper (`fps=60`):** Running a 60 fps MP4 wallpaper consumes active video-decode CPU/GPU while the desktop is visible; built-in shader/gradient scenes or static wallpapers use significantly less power.
- **Microsoft Store / UWP apps:** Some Store apps require Windows Explorer's immersive shell. AetherRS launches Explorer quietly on demand and releases it when those apps close.
- **AetherRS Store & Add-ons:** When closed, Store uses **0 processes, 0 MB RAM, 0% CPU**. Installed themes and Stage 1 add-ons are data-only manifests with zero background execution.
- **GPU-dependent workloads:** 4K hardware video decode, 120–144 Hz refresh pacing, and Game Bar capture depend on physical GPU hardware and are not representative on software-rendered VMs.
