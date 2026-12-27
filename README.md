<div align="center">
  <img src="assets/logo/aetherrs-256.png" width="104" alt="AetherRS logo" />
  <h1>AetherRS</h1>
  <p><strong>A light, customizable desktop for Windows, written in Rust.</strong></p>
  <p>It takes the place of Windows Explorer: taskbar, Start, notch, widgets, a file manager, and more than a dozen apps.<br />Install all of it or only what you like, and get your Windows desktop back at any time.</p>

  <p>
    <a href="https://github.com/AndroLay/AetherRS/releases/latest"><img src="https://img.shields.io/github/v/release/AndroLay/AetherRS?style=flat-square&amp;label=Release&amp;color=7C3AED" alt="Latest release" /></a>
    <a href="https://github.com/AndroLay/AetherRS/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/AndroLay/AetherRS/ci.yml?branch=master&amp;style=flat-square&amp;label=CI" alt="CI" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-16A34A?style=flat-square" alt="Apache-2.0 license" /></a>
    <img src="https://img.shields.io/badge/Windows%2011-x64-0078D4?style=flat-square" alt="Windows 11 x64" />
  </p>

  <p>
    <a href="https://github.com/AndroLay/AetherRS/releases/latest"><b>Download</b></a> ·
    <a href="#what-you-can-do-with-it">Features</a> ·
    <a href="#installation">Installation</a> ·
    <a href="docs/README.md">Documentation</a> ·
    <a href="CONTRIBUTING.md">Contributing</a> ·
    <a href="CHANGELOG.md">Changelog</a>
  </p>

  <picture><source srcset="docs/media/hero.webp" type="image/webp"><img src="docs/media/hero.jpg" alt="AetherRS in use: Start, the taskbar, widgets and edit mode" width="960" /></picture>
</div>

> [!NOTE]
> AetherRS is in **beta** (0.7.0). All three modes (*AetherRS only*, *Side by side*, and *Apps only*) keep your open apps running when switching back to Windows. Please [tell us](https://github.com/AndroLay/AetherRS/issues/new/choose) what doesn't work.

## What is AetherRS?

AetherRS gives Windows a new desktop. It replaces what you see and use all day: the taskbar, the Start menu, the widgets,
and apps such as File Explorer and Task Manager. Windows itself stays as it is, and your programs keep working.

- **It is light.** The whole desktop needs about as much memory as one browser tab.
- **It is yours.** Nearly everything can be moved, changed, or switched off.
- **It is easy to undo.** One click brings the Windows desktop back.

## Instead of Windows Explorer

The taskbar, the desktop, and the folder windows of Windows all come from one program: Windows Explorer. AetherRS takes its
place while you are signed in. Explorer is not removed or changed, so it is there again whenever you want it.

| | What you gain |
| :--- | :--- |
| **Taskbar** | At any edge of the screen, as a dock, a full bar, or both. You drag the parts where you want them |
| **Start** | Finds apps, settings, and files while you type, forgives small typing mistakes, and does sums |
| **Desktop** | Widgets you place by hand, and a notch for music, timers, and downloads |
| **Folders** | Tabs, two folders side by side, colored tags, and a search that also looks inside documents |
| **Look** | Colors, glass, corners, and whole themes that you can save and share |
| **Memory** | The whole desktop uses 34 to 50 MB of its own memory while you work ([how it was measured](#performance)) |
| **Choice** | Take everything or only the parts you like. Each app also works on its own |
| **Privacy** | No account and no advertising, and nobody counts what you do |
| **If it gets stuck** | It is noticed and started again. If that fails several times, the Windows desktop opens by itself |

Not sure yet? Choose **Side by side**: AetherRS and the Windows desktop then run together.

### Good to know

- **Going back to Windows?** Your open AetherRS and Windows apps stay open when switching between *AetherRS only*, *Side by side*, *Apps only*, and *Windows only*.
- **Apps from the Microsoft Store work too.** Some of them need Explorer, so AetherRS starts it quietly in the background.
- **For a live wallpaper**, the built-in scenes are lighter on memory than a video.
- **AetherRS brings its own taskbar**, so tools made for the taskbar of Windows, such as StartAllBack, are not needed.

## What you can do with it

<table>
<tr>
<td width="42%" valign="middle">

### Arrange your desktop by hand

Right-click the desktop and choose **Edit desktop**. Everything steps back a little, and the tools appear below. Drag a widget where you want it, or drag the parts of the taskbar. Nothing can go wrong: **Undo** takes back every step.

</td>
<td width="58%">
  <picture><source srcset="docs/media/edit.webp" type="image/webp"><img src="docs/media/edit.jpg" alt="The desktop becomes smaller, and a clock, a calendar and other widgets are dragged onto it" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="42%" valign="middle">

### A taskbar that fits you

A floating dock, a classic bar, or a bar at the top with a dock below. Put it at any edge, make it thicker or thinner, round or square. It can hide itself while you work.

</td>
<td width="58%">
  <picture><source srcset="docs/media/taskbar.webp" type="image/webp"><img src="docs/media/taskbar.jpg" alt="The tools for the taskbar: its style, edge, thickness, and what is on it" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="42%" valign="middle">

### Find anything while you type

Press the **Windows key** and type. Start finds your apps, settings, and files, works out sums, and runs commands. A small typing mistake is no problem.

</td>
<td width="58%">
  <picture><source srcset="docs/media/start.webp" type="image/webp"><img src="docs/media/start.jpg" alt="Typing in Start finds a folder and opens it" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="42%" valign="middle">

### The notch

A small spot at the top of the screen for what is going on right now: music, timers, downloads with their speed, and which app uses your microphone. Rest the mouse at the top edge, and it opens.

</td>
<td width="58%">
  <picture><source srcset="docs/media/notch.webp" type="image/webp"><img src="docs/media/notch.jpg" alt="The notch at the top of the screen opens and shows the day, music and a timer" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="42%" valign="middle">

### Quick Settings without detours

Wi-Fi, Bluetooth, sound, VPN, and night light are one click away. Each tile opens its own list right there, so you don't get lost in menus.

</td>
<td width="58%">
  <picture><source srcset="docs/media/quick.webp" type="image/webp"><img src="docs/media/quick.jpg" alt="Quick Settings opens and a tile shows its own page" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="42%" valign="middle">

### Windows side by side

Press **Win + arrow keys** to place windows next to each other. AetherRS remembers that they belong together, and **Alt+Tab** shows them as one. You can also let it arrange all windows for you.

</td>
<td width="58%">
  <picture><source srcset="docs/media/windows.webp" type="image/webp"><img src="docs/media/windows.jpg" alt="Two windows are placed next to each other, then Alt+Tab shows them as one card" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="42%" valign="middle">

### File Explorer

Tabs, two folders side by side, colored tags, and a preview before you open a file. The search also looks *inside* documents. Right-click to quickly pack files into a ZIP or unpack one.

</td>
<td width="58%">
  <picture><source srcset="docs/media/files.webp" type="image/webp"><img src="docs/media/files.jpg" alt="File Explorer with tabs, split view and a preview of a file" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="42%" valign="middle">

### Notepad

Opens at once and keeps what you typed, even when you forget to save. It shows notes with headings and pictures, prints, and saves as PDF.

</td>
<td width="58%">
  <picture><source srcset="docs/media/notepad.webp" type="image/webp"><img src="docs/media/notepad.jpg" alt="A note is typed and shown with headings, a picture and colored code" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="42%" valign="middle">

### Task Manager

See which program makes your PC slow and end it. Charts show processor, memory, disk, and graphics card.

</td>
<td width="58%">
  <picture><source srcset="docs/media/taskmgr.webp" type="image/webp"><img src="docs/media/taskmgr.jpg" alt="Task Manager shows programs and live charts" width="100%" /></picture>
</td>
</tr>
<tr>
<td width="42%" valign="middle">

### Settings for everything

One place for AetherRS and for much of Windows. Every choice says in plain words what it does, and most take effect while you watch.

</td>
<td width="58%">
  <picture><source srcset="docs/media/settings.webp" type="image/webp"><img src="docs/media/settings.jpg" alt="Settings: pages for colors, taskbar and screen, with a search" width="100%" /></picture>
</td>
</tr>
</table>

**Also included:** Store & Add-ons (themes, icon packs, widgets, and data-only *"If X → Y"* rules) · Photos · Media Player · Calculator with graphs · Clock with timers and focus sessions · Snipping Tool with
text recognition and screen recording · Sound Recorder · Camera · Disk Cleanup that finds duplicate files · Volume Mixer ·
System Tools with a Registry Editor that can undo · Daily Tools (PDF, Scan, Backup, QR) · a live wallpaper · themes you can share · seven languages · support for
screen readers.

You don't have to take everything. The installer lets you choose, and each app also works on its own.

## Can I trust it?

| Your question | The answer |
| :--- | :--- |
| **Does it change Windows?** | No file of Windows is touched. AetherRS is an ordinary program that starts when you sign in. For your account it sets what opens folders and some kinds of files |
| **What if it doesn't work?** | It starts itself again. After several failures it opens the Windows desktop on its own. You can also press `Ctrl+Alt+Shift+Backspace`, or hold `Shift` while you sign in |
| **What does it know about me?** | Your files, notes, and searches stay on your PC. There is no account, no advertising, and nobody counts what you do. It only goes online for updates and for what you use, such as the weather |
| **Is the download genuine?** | GitHub builds it from the code on this page, with a proof you can check yourself (see [Installation](#installation)) |
| **Can I get rid of it?** | Yes, like any other app, in Windows' list of apps |

## Installation

1. Download **AetherRS-Setup.exe** from the [latest release](https://github.com/AndroLay/AetherRS/releases/latest).
2. Run it. **Customize** lets you choose the programs, the look, and how AetherRS behaves.

You need Windows 11 (x64). Windows 10 has not been tested yet. The installer is not signed, so Windows may show "Unknown
publisher". You can check that your file is the one that was built on GitHub from this source code:

```powershell
gh attestation verify AetherRS-Setup.exe --repo AndroLay/AetherRS     # who built it, and from which commit
Get-FileHash AetherRS-Setup.exe -Algorithm SHA256                     # compare with SHA256SUMS.txt
```

**Updates** come from the releases here and are only installed when their checksum is right. You can switch them off in
Settings > Home.

**Back to Windows:** choose *Windows only* in Settings > Home (your open apps stay open), press `Ctrl+Alt+Shift+Backspace` in an emergency, or remove
AetherRS in Windows' list of apps. [Every way back](docs/RECOVERY.md), also when nothing works.

<details>
<summary><b>Setting up several PCs</b></summary>

<br />

```powershell
.\AetherRS-Setup.exe --silent --startup --without=calc,camera --set=shell.theme=dark
```

| Option | What it does |
| :--- | :--- |
| `--silent` | Install or update without a window |
| `--dir=<folder>` | Install somewhere else |
| `--startup` | Start with Windows |
| `--alongside` | Keep the taskbar and desktop of Windows running |
| `--without=<names>` | Leave programs out, for example `calc,notepad,camera` |
| `--set=<section.key=value>` | Choose a setting from the Advanced page |
| `--no-shortcut` | No Start menu shortcut |
| `--restore-point` | Make a Windows restore point first |
| `--uninstall` | Remove AetherRS |

An unknown name or value installs nothing and ends with exit code 2.

</details>

<details>
<summary><b>Keyboard shortcuts</b></summary>

<br />

| Shortcut | What it does |
| :--- | :--- |
| `Win` or `Ctrl+Esc` | Start |
| `Win+S` / `Win+Shift+F` | Search in Start / Fast File Search |
| `Win+E` / `Ctrl+Shift+Esc` | File Explorer / Task Manager |
| `Win+A` / `Win+N` | Quick Settings / calendar and notifications |
| `Win+V` / `Win+.` | Clipboard history / emoji |
| `Win+D` / `Win+X` | Show the desktop / menu of system tools |
| `Win+R` | Run a command, with history and `Tab` to complete |
| `Win+Arrow` / `Win+Alt+T` | Snap a window / arrange all windows |
| `Win+Shift+S` / `Win+Alt+N` | Screenshot / show or hide the notch |
| `Alt+Tab` | Switch windows |
| `F1` | How the app you are in is used, also in [the guide](docs/GUIDE.md) |

Your own shortcuts: Settings > Windows & shortcuts.

</details>

## How it works

AetherRS is a set of small programs, not one large one. Each does one job, and if one stops, the others go on.

```mermaid
flowchart LR
    Boot["<b>Starter</b><br/>watches over everything"] -- "starts" --> Desk["<b>Desktop</b><br/>taskbar, Start,<br/>notch, widgets"]
    Desk -- "opens" --> Apps["<b>Apps</b><br/>File Explorer, Settings,<br/>Notepad, ..."]
    Addons["<b>Add-ons</b><br/>from you and others"] -- "may only send text" --> Desk
    Boot -. "if something fails" .-> Win["<b>Windows' desktop</b><br/>always ready"]
```

The [architecture page](docs/ARCHITECTURE.md) shows each part and every step, with diagrams:

| Workflow | In one sentence |
| :--- | :--- |
| [Signing in](docs/ARCHITECTURE.md#signing-in) | The desktop appears first, then your startup programs |
| [When something goes wrong](docs/ARCHITECTURE.md#when-something-goes-wrong) | A stuck desktop is noticed after about ten seconds and started again |
| [Updating](docs/ARCHITECTURE.md#updating-aetherrs) | A new version is only installed when its checksum is right |
| [Store apps](docs/ARCHITECTURE.md#apps-from-the-microsoft-store) | Apps that need the Windows desktop get it in the background |
| [Add-ons](docs/ARCHITECTURE.md#add-ons) | They run outside AetherRS and can't harm it |
| [From code to your PC](docs/ARCHITECTURE.md#from-source-code-to-your-pc) | Tested, built, and signed for by GitHub, then tried on a clean PC |

## Performance

Measured on Windows 11 x64 (`v0.7.0`, commits `58934e6` / `4db8ea8`, 24–27 December 2026) on both a physical laptop (AMD Ryzen 7 7735HS, 1920×1200 @ 150%) and a clean VMware Workstation Win11 VM. Full methodology and numbers are in [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

| | |
| :--- | :--- |
| **Desktop shell (`aethershell.exe`)** | **11.8 – 25.3 MB** private memory idle on clean Win11 VM (**25 – 50 MB** in active daily laptop use, **~0.4 – 0.6%** of one core idle); `4.059 MB` binary |
| **Notepad (`aethernotepad.exe`)** | **2.3 – 2.4 MB** private memory; starts minimized in **75 ms** |
| **Calculator (`aethercalc.exe`)** | **3.5 – 4.9 MB** private memory idle |
| **File Explorer (`aetherfiles.exe`)** | **16.3 MB** private memory in a 120-file `.exe`/`.msi` folder with async LRU icon pipeline |
| **Live Wallpaper (`aetherwall.exe`)** | **2.0 MB** private while hidden or paused for games; **~10 – 59 MB** while playing |
| **Settings close (`aethersettings.exe`)** | **48 ms** on GPU laptop, **91 – 121 ms** on no-GPU VM |

"Private memory" is what Task Manager calls private working set / commit for the process itself. AetherRS adds a lightweight desktop; it does not modify Windows files. Some apps from the Microsoft Store need Windows Explorer, and AetherRS starts it for them in the background.

## Building

You need [Rust](https://rustup.rs) with the target `x86_64-pc-windows-gnu`, and `windres` from
[MSYS2](https://www.msys2.org).

```powershell
$env:PATH = "C:\msys64\ucrt64\bin;$env:PATH"
cargo run --bin aethernotepad                    # one app
cargo test --workspace                           # all tests
cargo build --workspace --bins --release         # everything
```

[CONTRIBUTING.md](CONTRIBUTING.md) explains the rest. How the parts work together is in
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Extending AetherRS

| You want to | Start here |
| :--- | :--- |
| Translate AetherRS | [docs/TRANSLATING.md](docs/TRANSLATING.md), no programming needed |
| Make a theme with colors, icons, and pointers | [docs/THEMES.md](docs/THEMES.md), no programming needed |
| Write a widget or a card for the notch | [docs/ADDONS.md](docs/ADDONS.md) |
| Show progress of a script in the notch | [docs/ISLAND_BLUEPRINT.md](docs/ISLAND_BLUEPRINT.md) |
| Let AI agents use the desktop | [docs/AI-AGENTS.md](docs/AI-AGENTS.md) |

```powershell
aether-island-ctl push --id build-1 --app cargo --title "Release build" --progress 75
```

## Community

- **Questions and ideas:** [Discussions](https://github.com/AndroLay/AetherRS/discussions)
- **Something is broken:** [open an issue](https://github.com/AndroLay/AetherRS/issues/new/choose)
- **Security:** please report it privately, see [SECURITY.md](SECURITY.md)
- **First contribution:** [good first issues](https://github.com/AndroLay/AetherRS/labels/good%20first%20issue)

## License

[Apache License 2.0](LICENSE). Notices are in [NOTICE](NOTICE) and [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).
AetherRS is an independent project and is not affiliated with Microsoft. Windows is a trademark of the Microsoft group of
companies.
