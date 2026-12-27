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

The code is a [Cargo workspace](https://doc.rust-lang.org/cargo/reference/workspaces.html): building blocks at the bottom,
programs on top. An arrow means "uses". Building blocks never use a program, so each can be understood and tested alone.

```mermaid
flowchart BT
    subgraph Blocks["Building blocks: crates/"]
        direction LR
        Theme["<b>aether-theme</b><br/>colors from the wallpaper"]
        Tz["<b>aether-tz</b><br/>time zones"]
        Ical["<b>aether-ical</b><br/>calendars"]
        Text["<b>aether-text</b><br/>text editing, Markdown"]
        ISdk["<b>aether-island-sdk</b><br/>cards in the notch"]
        WSdk["<b>aether-widget-sdk</b><br/>widgets"]
    end
    Core["<b>aether-core</b><br/>windows, drawing, languages, animation"]
    Lib["<b>src/</b><br/>desktop and apps"]
    Ctl["<b>aether-island-ctl</b><br/>command line"]
    Exe["27 small programs"]

    Core --> Theme
    Lib --> Core
    Lib --> Blocks
    Ctl --> ISdk
    Exe --> Lib
```

| Folder | What is in it |
| :--- | :--- |
| `crates/aether-core` | What every window needs: drawing, sharp text at any scaling, colors, languages, animation, logs |
| `crates/aether-*` | Seven small libraries without any dependency (8 crates total including `aether-core`). You can use them in your own projects |
| `src/shell` | The desktop: taskbar, Start, notch, widgets, notifications, shortcuts |
| `src/files`, `src/notepad`, ... | One folder for each app |
| `src/bin` | The start of each program, a few lines each |
| `src/installer` | The installer |
| `lang` | One text file for each language |
| `tests` | Tests of the parts together. Most tests are beside the code they test |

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
    alt You hold Shift
        B-->>E: Nothing happens, Windows stays
    else
        B->>S: Start the desktop
        S-->>B: Taskbar is ready
        B->>E: Please close
        E-->>B: Closed, its memory is free
        B->>W: Open your startup programs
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
