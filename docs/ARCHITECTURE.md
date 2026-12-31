# How AetherRS works

This page shows the parts of AetherRS, how they talk to each other, and what happens step by step when something important
takes place. You don't need to know Rust to follow it.

- [The big picture](#the-big-picture)
- [The parts](#the-parts)
- [Workflows](#workflows): [signing in](#signing-in) · [when something goes wrong](#when-something-goes-wrong) · [updating](#updating-aetherrs) · [apps from the Store](#apps-from-the-microsoft-store) · [add-ons](#add-ons) · [updating your apps](#updating-your-apps)
- [Your data](#your-data)
- [From source code to your PC](#from-source-code-to-your-pc)
- [Rules every change follows](#rules-every-change-follows)

## The big picture

AetherRS is not one large program. It is a set of small ones. Each does one job, starts only when it is needed, and can be
left out. If one of them stops, the others go on.

```mermaid
flowchart TB
    You(["You"])

    subgraph Desktop["The desktop"]
        Shell["<b>aethershell</b><br/>taskbar, Start, notch, widgets,<br/>Quick Settings, Alt+Tab"]
        Wall["<b>aetherwall</b><br/>live wallpaper"]
    end

    subgraph Apps["Apps: each one is a program of its own"]
        direction LR
        Files["File Explorer"]
        Settings["Settings"]
        Task["Task Manager"]
        More["Notepad, Photos,<br/>Media Player, Clock, ..."]
    end

    subgraph Care["Looking after it"]
        Boot["<b>aetherboot</b><br/>starts the desktop and<br/>brings Windows' back"]
        Setup["<b>aethersetup</b><br/>installs, updates, removes"]
    end

    Win[("Windows<br/>unchanged")]

    You --> Desktop
    You --> Apps
    Boot -- "starts and watches" --> Shell
    Boot -. "if AetherRS can't run" .-> Win
    Setup -- "replaces old versions" --> Desktop
    Shell -- "opens" --> Apps
    Settings -- "changes apply at once" --> Shell
    Desktop --> Win
    Apps --> Win
```

## The parts

The repository is a pure [Cargo workspace](https://doc.rust-lang.org/cargo/reference/workspaces.html) (zero monolith code in the root) organized into a strict **3-Layer Architecture**:

- **Layer 0 (`crates/aether-core`)**: the foundation. It uses none of our other crates except the color tokens of `aether-theme`: low-level Win32, Direct2D/GDI canvas, DPI/HiDPI, animation scheduler, INI/registry, i18n, crash hooks, and COM/process helpers.
- **Layer 1 (`crates/aether-*`)**: focused domain libraries — pure zero-Win32 `aether-schema`, `aether-index` (`AEPCIX03` list of file names, mapped and shared by all programs), `aether-shell-core` (IPC, Named Pipes, policies, headless RPC), `aether-shell-rt` (shared surface runtime for Notch/Widgets without Taskbar/Start/QS), `aether-ui`, `aether-sensors`, `aether-zip`, `aether-pack`, `aether-ocr`, `aether-http`, `aether-json`, `aether-text`, `aether-theme`, `aether-tz`, `aether-ical`, `aether-build`, and zero-dep SDKs (`aether-island-sdk`, `aether-widget-sdk`).
- **Layer 2 (`apps/aether-*`)**: 10 independent app/cluster crates with **zero cross-cluster imports** and fast isolated compilation (`cargo check -p <cluster>`). Only `apps/aether-files` uses `panic = "unwind"` (so that a mistake in reading one file does not close the window); all other 27 production binaries compile with `panic = "abort"` (`release-abort` profile).

```mermaid
flowchart BT
    Core["<b>Layer 0: crates/aether-core</b><br/>Win32, Canvas, DPI, Anim, INI, i18n"]
    subgraph L1["Layer 1: Shared Domain Crates (crates/)"]
        direction LR
        Schema["<b>aether-schema</b><br/>(zero Win32)"]
        Index["<b>aether-index</b><br/>(AEPCIX03, mapped)"]
        ShellCore["<b>aether-shell-core</b><br/>IPC, RPC, Events, Policies"]
        ShellRt["<b>aether-shell-rt</b><br/>Notch & Widgets Runtime"]
        Ui["<b>aether-ui</b><br/>Shared Widget Kit"]
        Sdks["<b>aether-zip / pack / theme / text / SDKs</b>"]
    end
    subgraph L2["Layer 2: 10 Independent App Clusters (apps/)"]
        direction LR
        Shell["<b>aether-shell</b><br/>shell, boot, guard, gov"]
        Surfaces["<b>aether-surfaces</b><br/>island, widgets, wall"]
        Files["<b>aether-files</b><br/>(unwind-isolated)"]
        Settings["<b>aether-settings</b><br/>settings, setup"]
        Studio["<b>aether-studio</b><br/>photos, media, notepad, snip"]
        Utils["<b>aether-utilities</b><br/>taskmgr, calc, clock, search, ..."]
        Store["<b>aether-store / cli / island-ctl</b>"]
    end

    L1 --> Core
    L2 --> L1
    L2 --> Core
```

| Folder | Layer | What is in it |
| :--- | :--- | :--- |
| `crates/aether-core` | Layer 0 | Shared Win32/D2D/GDI canvas, crisp HiDPI text, animation beat, INI/registry, i18n, crash/log |
| `crates/aether-schema` | Layer 1 | Pure zero-Win32 parsers, layouts, rules, widget catalog, logo geometry |
| `crates/aether-index` | Layer 1 | MFT/USN file index (`AEPCIX03`, mapped from disk) and live search ranking |
| `crates/aether-shell-core` | Layer 1 | Hardened Named Pipe IPC, headless RPC bridge, OS policies, Quick Settings ops |
| `crates/aether-shell-rt` | Layer 1 | Standalone-safe surface runtime (settings, drawing, Mica, Notch, Widgets) shared by `aether-surfaces` and `aether-shell` |
| `crates/aether-ui`, `aether-theme` | Layer 1 | Window frame, buttons, scrolling and color tokens that all apps share |
| `crates/aether-zip`, `aether-pack`, `aether-ocr`, `aether-http`, `aether-json`, `aether-sensors`, `aether-text`, `aether-tz`, `aether-ical` | Layer 1 | One job each: archives, `.aetherpack` files, text in pictures, downloads, JSON, sensors, text editing, time zones, calendar files |
| `crates/aether-island-sdk`, `aether-widget-sdk` | Layer 1 | For programs that put a card in the notch or a widget on the desktop |
| `crates/aether-build` | Build only | Icons and version numbers of the programs, never part of one |
| `apps/aether-shell` | Layer 2 | `aethershell`, `aetherboot`, `aetherguard` (Watchdog Safe Mode), `aethergov` |
| `apps/aether-surfaces` | Layer 2 | Standalone `aetherisland`, `aetherwidgets`, and `aetherwall` (lossless PNG still + pause-when-covered) |
| `apps/aether-files` | Layer 2 | `aetherfiles` (the only one with `panic = "unwind"`) |
| `apps/aether-settings` | Layer 2 | `aethersettings`, `aethersetup` (`AETHPKG2` installer + deploy backup rotation) |
| `apps/aether-studio` | Layer 2 | `aetherphotos`, `aethermedia`, `aethernotepad`, `aethersnip` |
| `apps/aether-utilities` | Layer 2 | `aethertaskmgr`, `aethercleanup`, `aethertools`, `aethercalc`, `aetherclock`, `aethercalendar`, `aethercopy`, `aetherrecorder`, `aethersearch`, `aethercam`, `aethervolmixer` |
| `apps/aether-store`, `aether-cli`, `aether-island-ctl`, `aether-ui-demo` | Layer 2 | Declarative Store v2, headless CLI/MCP (`aether`), Island CLI bridge, and a window that shows the shared controls (for developers, not installed) |
| `lang/` | Assets | Localization files (7 languages) |
| `tests/suite/` | Dev-only | Unified integration test crate (`aether-integration-tests`), never linked into production binaries |

## Workflows

### Signing in

Windows itself is never told to start something else as its desktop. AetherRS is an ordinary startup program that takes over
once it is ready. That is why removing one entry is enough to go back.

```mermaid
sequenceDiagram
    autonumber
    participant W as Windows
    participant B as aetherboot
    participant S as aethershell
    participant E as Windows' desktop

    W->>B: You signed in
    alt You hold Shift, or Windows is in Safe Mode
        B-->>E: Nothing happens, Windows stays
    else
        B->>S: Start beside Windows' desktop
        S-->>B: Taskbar is on the screen
        E->>E: Opens your startup programs
        alt They are open
            B->>S: Take over
            B->>E: Please close
            E-->>B: Closed, its memory is free
        else They still start after a very long time
            B-->>E: Stays beside AetherRS this time
        end
        loop While you are signed in
            B->>S: Still answering?
        end
    end
```

### When something goes wrong

```mermaid
flowchart LR
    Run["Desktop runs"] --> Q{"Problem?"}
    Q -- "it ended with an error" --> C{"More than 3 times<br/>in 2 minutes?"}
    Q -- "no answer for<br/>about 10 seconds" --> C
    Q -- "you press<br/>Ctrl+Alt+Shift+Backspace" --> Win["Windows' desktop<br/>comes back"]
    C -- no --> Again["Started again,<br/>your programs stay open"] --> Run
    C -- yes --> Win
```

`aetherboot` is a separate program on purpose: it still works when the desktop doesn't. Every way back is in
[RECOVERY.md](RECOVERY.md).

### Updating AetherRS

```mermaid
flowchart LR
    A["Look on GitHub,<br/>at most twice a day"] --> B{"Newer<br/>version?"}
    B -- no --> Z["Nothing happens"]
    B -- yes --> C["Download the installer<br/>and its checksum"]
    C --> D{"Do they<br/>match?"}
    D -- no --> X["Deleted,<br/>never started"]
    D -- yes --> E["Install"]
    E --> F["The new desktop takes over.<br/>Settings and open programs stay"]
```

Switch it off in *Settings > Home*.

### Apps from the Microsoft Store

Some of these apps only show their window when Windows' own desktop runs. AetherRS starts it for them, hidden, and closes it
again.

```mermaid
sequenceDiagram
    autonumber
    participant You
    participant S as aethershell
    participant E as Windows' desktop (hidden)
    participant A as Store app

    You->>S: Open the app
    S->>E: Start in the background
    S->>A: Open
    A-->>You: Window appears
    You->>A: Close
    S->>E: No longer needed, close
```

### Add-ons

Nothing of an add-on runs inside AetherRS. It sends a line of text, and AetherRS draws it.

```mermaid
flowchart LR
    P["Your script or program<br/><i>any language</i>"] -- "a line of text<br/>over a local pipe" --> G{"Allowed by<br/>the user?"}
    G -- "asked once,<br/>changed in Settings" --> D["AetherRS draws<br/>a widget or a notch card"]
    G -- no --> N["Not shown"]
    D -- "a button was clicked" --> P
```

The pipes only exist on this PC. How to write one: [ADDONS.md](ADDONS.md).

### Updating your apps

*Settings > Updates* uses the Windows Package Manager. AetherRS only does the downloading itself, so that it can pause and go on.

```mermaid
flowchart LR
    L["Package manager:<br/>which apps are old?"] --> Y{"You choose<br/>Update"}
    Y --> F["AetherRS downloads.<br/>Pause, go on, or cancel"]
    F --> H["Checksum is compared"]
    H --> I["Package manager checks it again<br/>and installs, one after the other"]
```

## Your data

| What | Where it is | Does it leave the PC? |
| :--- | :--- | :--- |
| Settings, widgets, notes | `%LOCALAPPDATA%\AetherRS` | No |
| Clipboard history (`Win+V`) | RAM only (never written to disk; honors password-manager exclusion formats) | No |
| Index of file names for the search | `%LOCALAPPDATA%\AetherRS` | No |
| Sign-in for a calendar you connect | Encrypted by Windows for your account | Only to that calendar service |
| Weather, news, markets, sports | Loaded when such a widget is on your desktop | The question, for example the city |
| Updates | GitHub, the package manager, Windows Update | The question which version is the newest |

There is no telemetry, no advertising, and no AetherRS account. AetherRS never imitates windows that ask for a password, such
as Windows Hello or the question for an administrator.

## From source code to your PC

```mermaid
flowchart LR
    PR["A change<br/>is proposed"] --> CI["GitHub runs all tests,<br/>code checks, and size limits"]
    CI --> M["master"]
    M --> T["Version tag"]
    T --> B["GitHub builds<br/>the installer"]
    B --> S["Checksum and proof<br/>of where it was built"]
    S --> D["Draft release"]
    D --> V["Installed on a clean<br/>virtual PC"]
    V --> R["Published"]
    R --> U["Installed copies<br/>find the update"]
```

The installer you download is built by GitHub from the code you can read here, not on somebody's own PC.
[RELEASING.md](RELEASING.md) has every step.

## Rules every change follows

1. **Native.** Windows' own interfaces, without a browser or a runtime inside.
2. **Quiet.** Nothing runs in a loop to see whether something changed. A program that isn't seen gives its memory back.
3. **Honest.** What can't be measured or doesn't exist on a PC is not shown, and an error says why.
4. **Reversible.** No file of Windows is changed, and there is always a way back.
5. **For everybody.** Every text can be translated, every control works with a screen reader and at every scaling.
6. **Private.** What happens on the PC stays there.
