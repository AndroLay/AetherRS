# How AetherRS works

This page shows the parts of AetherRS, how they talk to each other, and what happens step by step when something important
takes place. Read it before you change something, or to see what runs on your PC and why. [REPO_MAP.md](REPO_MAP.md)
shows where the code of each part is.

- [The big picture](#the-big-picture)
- [The parts](#the-parts)
- [Inside the desktop](#inside-the-desktop)
- [Workflows](#workflows): [signing in](#signing-in) · [changing a setting](#changing-a-setting) · [when something goes wrong](#when-something-goes-wrong) · [updating](#updating-aetherrs) · [apps from the Store](#apps-from-the-microsoft-store) · [searching](#searching) · [reminders](#reminders) · [add-ons](#add-ons) · [updating your apps](#updating-your-apps)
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
        Guard["<b>aetherguard</b><br/>keys such as Win+E when<br/>only the apps are used"]
        Gov["<b>aethergov</b><br/>optional: background programs<br/>give way to the one you use"]
    end

    Win[("Windows<br/>unchanged")]

    You --> Desktop
    You --> Apps
    Boot -- "starts and watches" --> Shell
    Boot -. "if AetherRS can't run" .-> Win
    Guard -. "opens" .-> Apps
    Gov -. "sets priorities" .-> Win
    Setup -- "replaces old versions" --> Desktop
    Shell -- "opens" --> Apps
    Settings -- "changes apply at once" --> Shell
    Desktop --> Win
    Apps --> Win
```

Three small programs look after the rest, and they are easy to mix up:

| Program | What it does | When it runs |
| :--- | :--- | :--- |
| `aetherboot` | Starts the shell, closes Windows' desktop, watches the shell, and brings Windows' desktop back | When AetherRS replaces the desktop |
| `aetherguard` | As `aetherguard triggers`: opens our apps for keys such as `Win+E`. Without `triggers`: starts a crashed shell again, from the second crash on in safe mode (without add-ons) | `triggers` when only the apps are used, without the shell. The other way only when somebody starts it by hand, for tests |
| `aethergov` | Lowers the priority of programs in the background while many are open | While the background app optimizer is on in Settings |

## The parts

The repository is a pure [Cargo workspace](https://doc.rust-lang.org/cargo/reference/workspaces.html) (zero monolith code in the root) organized into a strict **3-Layer Architecture**:

- **Layer 0 (`crates/aether-core`, `crates/aether-theme`)**: the foundation. `aether-theme` holds the color tokens and uses nothing at all. `aether-core` uses only those tokens and Windows: low-level Win32, Direct2D/GDI canvas, DPI/HiDPI, animation scheduler, INI/registry, i18n, crash hooks, and COM/process helpers.
- **Layer 1 (`crates/aether-*`)**: focused domain libraries — pure zero-Win32 `aether-schema`, `aether-index` (`AEPCIX03` list of file names, mapped and shared by all programs), `aether-shell-core` (IPC, Named Pipes, policies, headless RPC), `aether-shell-rt` (shared surface runtime for Notch/Widgets without Taskbar/Start/QS), `aether-ui`, `aether-sensors`, `aether-zip`, `aether-pack`, `aether-ocr`, `aether-http`, `aether-json`, `aether-text`, `aether-tz`, `aether-ical`, `aether-build`, and zero-dep SDKs (`aether-island-sdk`, `aether-widget-sdk`).
- **Layer 2 (`apps/aether-*`)**: 10 independent app/cluster crates with **zero cross-cluster imports** and fast isolated compilation (`cargo check -p <cluster>`). Only `apps/aether-files` uses `panic = "unwind"` (so that a mistake in reading one file does not close the window); all other 27 production binaries compile with `panic = "abort"` (`release-abort` profile).

```mermaid
flowchart BT
    subgraph L0["Layer 0: the foundation"]
        Core["<b>aether-core</b><br/>Win32, Canvas, DPI, Anim, INI, i18n"]
        Theme["<b>aether-theme</b><br/>color tokens, uses nothing"]
    end
    subgraph L1W["Layer 1, built on aether-core"]
        Index["<b>aether-index</b><br/>(AEPCIX03, mapped)"]
        ShellCore["<b>aether-shell-core</b><br/>IPC, RPC, Events, Policies"]
        ShellRt["<b>aether-shell-rt</b><br/>Notch & Widgets Runtime"]
        Ui["<b>aether-ui</b><br/>Shared Widget Kit"]
        Other["<b>aether-http, aether-pack</b>"]
    end
    subgraph L1P["Layer 1, without aether-core"]
        Schema["<b>aether-schema</b><br/>settings, rules, layouts"]
        Small["<b>zip, json, text, tz, ical,<br/>ocr, sensors</b>"]
        Sdks["<b>aether-island-sdk<br/>aether-widget-sdk</b>"]
    end
    subgraph L2["Layer 2: 10 Independent App Clusters (apps/)"]
        Shell["<b>aether-shell</b><br/>shell, boot, guard, gov"]
        Surfaces["<b>aether-surfaces</b><br/>island, widgets, wall"]
        Files["<b>aether-files</b><br/>(unwind-isolated)"]
        Settings["<b>aether-settings</b><br/>settings, setup"]
        Studio["<b>aether-studio</b><br/>photos, media, notepad, snip"]
        Utils["<b>aether-utilities</b><br/>taskmgr, calc, clock, search, ..."]
        Store["<b>aether-store / cli / island-ctl</b>"]
    end

    Core --> Theme
    L1W --> L0
    L1W --> L1P
    L2 --> L1W
    L2 --> L1P
    L2 --> L0
```

`aether-build` is not in the picture: it only runs while the programs are built. `scripts/check-layers.ps1` stops a change that
breaks these layers.

| Folder | Layer | What is in it |
| :--- | :--- | :--- |
| `crates/aether-core` | Layer 0 | Shared Win32/D2D/GDI canvas, crisp HiDPI text, animation beat, INI/registry, i18n, crash/log |
| `crates/aether-theme` | Layer 0 | Color tokens, readable text on any accent, and the accent color from a wallpaper. Uses nothing |
| `crates/aether-schema` | Layer 1 | Pure zero-Win32 parsers, layouts, rules, widget catalog, logo geometry |
| `crates/aether-index` | Layer 1 | MFT/USN file index (`AEPCIX03`, mapped from disk) and live search ranking |
| `crates/aether-shell-core` | Layer 1 | Hardened Named Pipe IPC, headless RPC bridge, OS policies, Quick Settings ops |
| `crates/aether-shell-rt` | Layer 1 | Standalone-safe surface runtime (settings, drawing, Mica, Notch, Widgets) shared by `aether-surfaces` and `aether-shell` |
| `crates/aether-ui` | Layer 1 | Window frame, buttons and scrolling that all apps share |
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

## Inside the desktop

`aethershell` is the largest program, and one process on purpose ([why](decisions/0006-one-process-for-the-desktop.md)). Inside
it has three parts:

```mermaid
flowchart TB
    W(["Messages from Windows:<br/>mouse, keys, timers, other windows"])

    subgraph App["apps/aether-shell"]
        S["<b>shell/</b><br/>start and end, the message loop, timers,<br/>new settings, opening programs"]
        subgraph F["features/: one folder for each part"]
            direction TB
            Bar["dock, tray,<br/>taskbar_preview, glass"]
            Panels["start, quick_settings, calendar,<br/>wifi, power, clipboard, emoji"]
            Win["snap, switcher,<br/>desktop, wallpaper"]
            Rest["hotkeys, look, capture,<br/>rules, windows_compat"]
        end
    end

    subgraph Rt["crates/aether-shell-rt: also used by aetherisland and aetherwidgets"]
        direction TB
        Notch["notch"]
        Wid["widgets, Edit Desktop"]
        Noti["notifications, popups,<br/>calendar_sync"]
        Shared["settings, colors, drawing, icons,<br/>programs, volume, network, battery"]
    end

    SC["<b>crates/aether-shell-core</b><br/>pipes, devices, the way to and from Windows' desktop"]

    W --> S
    S -- "passes on" --> F
    S --> Rt
    F -- "reads, draws with" --> Rt
    Rt -. "hooks.rs: asks for something<br/>only the full shell has" .-> S
    F --> SC
    Rt --> SC
```

- **`shell/`** receives every message and decides which feature hears about it.
- **`features/`** holds one folder for each part. A feature changes only its own data; others ask it through functions. How a
  message becomes a change is in [decision 1](decisions/0001-features-in-the-shell.md), and `features/tray` is the example.
- **`aether-shell-rt`** holds what also runs without the taskbar. So the notch and the widgets work beside Windows' own desktop.

Most folders have a `README.md` with what they own and what they may cost. Which one you need is in [REPO_MAP.md](REPO_MAP.md).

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

### Changing a setting

All programs share one file, `settings.ini`. Whoever changes it writes the file first and then tells everybody. Only what is
different is read and drawn again, and nothing has to restart.

```mermaid
flowchart LR
    Set["Settings,<br/>Edit Desktop"] --> Ini[("settings.ini<br/>widgets.ini")]
    Store["Store:<br/>try a look"] --> Copy["The old look<br/>is kept"] --> Ini
    Ini --> Msg["Message to all:<br/>settings changed"]
    Msg --> Diff{"What is<br/>different?"}
    Diff -- "nothing" --> No["Nothing is drawn"]
    Diff -- "one part" --> Part["Only that part"]
    Diff -- "more" --> All["All of the desktop"]
    Part & All --> Try{"Is it a look<br/>on trial?"}
    Try -- "you keep it" --> Stay["It stays"]
    Try -- "no answer<br/>for 15 seconds" --> Back["The old look<br/>comes back"]
```

The shell counts the 15 seconds, not Settings or the Store. So the old look also comes back when their window is closed. A theme
that nobody answered before a crash is taken back at the next start.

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

`aetherboot` does this. It is a separate program on purpose: it still works when the desktop doesn't. Every way back is in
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

### Searching

There is one list of file names for the whole PC. One program writes it, the others only read it.

```mermaid
flowchart LR
    Start["Start"] & Files["File Explorer"] & Fast["Fast Search"] & Cli["aether (command line)"] --> List[("names-….idx<br/>mapped, so all of them<br/>share the same memory")]
    List --> Look["Folders that changed since then<br/>are read again"]
    Look --> Answer["Answer"]
    Look -- "many changes, or the<br/>list is over 30 minutes old" --> Make["<b>aether index</b><br/>low priority, one at a time,<br/>ends when it is done"]
    Make -- "writes a new list" --> List
```

Nothing runs between two searches. The new list is a new file, so a search that is running keeps the one it has.

### Reminders

Aether Calendar doesn't have to be open. It writes the event into a file, and the desktop reminds you.

```mermaid
flowchart LR
    App["Aether Calendar"] --> Ev[("events.ics")]
    Panel["The clock's panel"] --> Ev
    Web["Google, Microsoft,<br/>links"] --> Sync["Fetched by<br/>the shell"]
    Ev & Sync --> Clock["<b>aethershell</b> (or aetherisland)<br/>looks when its clock moves on"]
    Clock --> Due{"Due since<br/>the last look?"}
    Due -- yes --> Card["Card in the notch<br/>and in the notifications"]
    Card -- "remind me later" --> Snooze[("snoozed.json")]
    Snooze --> Clock
```

It asks for everything that fell due since the last look, so an event isn't lost when the PC slept. Without the shell and
without `aetherisland` nobody reminds you.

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
| Your events, calendars and tasks | `%LOCALAPPDATA%\AetherRS\Calendar` | No |
| Themes, and what you got from the Store | `%LOCALAPPDATA%\AetherRS\themes` and `\store` | No |
| Index of file names for the search | `%LOCALAPPDATA%\AetherRS\names-….idx` | No |
| Logs: `boot.log` and `crash.log` | `%LOCALAPPDATA%\AetherRS` | Only if you send them with a report |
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
