# Where to find what

You want to change something and don't know where it is? This page answers that. How the parts work together is in
[ARCHITECTURE.md](ARCHITECTURE.md), and why they are built like that in [decisions](decisions/README.md).

## Which part is yours?

| You want to work on | You need to know | Look at | Check with |
| :--- | :--- | :--- | :--- |
| A theme or a translation | One text file, no Rust | [THEMES.md](THEMES.md), [TRANSLATING.md](TRANSLATING.md) | `.\scripts\dev.ps1 i18n-check` |
| An add-on | A line of text over a pipe, any language | [ADDONS.md](ADDONS.md) | `examples` there |
| One app | Its folder in `apps/` | The table below | `cargo check -p <package>` |
| The desktop | The feature's own files | The table below, [decision 1](decisions/0001-features-in-the-shell.md) | `cargo check -p aether-shell` |
| Something that several programs share | The crate, and who uses it | `crates/` | `cargo check --workspace` |
| The foundation or a message format | The rules of the whole project | [decisions](decisions/README.md) | Write a decision first |

## The desktop

| Part | Where |
| :--- | :--- |
| Start, watching, and the way back to Windows | `apps/aether-shell/src/bin/aetherboot.rs`, `crates/aether-shell-core/src/takeover/watch.rs`, `crates/aether-shell-core/src/takeover/to_windows.rs` |
| The shell starts and ends | `apps/aether-shell/src/shell/run.rs`; its windows: `apps/aether-shell/src/shell/own_windows.rs` |
| Messages and timers of the shell | `apps/aether-shell/src/shell/messages.rs`, `apps/aether-shell/src/shell/system_changes.rs`, `apps/aether-shell/src/shell/timers.rs` |
| Taskbar and dock: items, drawing, clicks, menus, hiding, room on the screen | `apps/aether-shell/src/features/dock/` |
| Which edge a taskbar is at, how thick it is, what it keeps free | `apps/aether-shell/src/features/bar_place.rs` |
| Tray icons | `apps/aether-shell/src/features/tray/` (the example for new code) |
| Start and search | `apps/aether-shell/src/features/start` (see its README) |
| Quick Settings | `apps/aether-shell/src/features/quick_settings/`, `crates/aether-shell-core/src/quick/` |
| Shortcuts, the Win key, screen corners | `apps/aether-shell/src/features/hotkeys/`, `apps/aether-shell/src/shell/shell_key.rs`, `apps/aether-shell/src/shell/keyboard_hook.rs`, `apps/aether-shell/src/features/personal/` |
| Opening programs, folders, Windows apps and Settings | `apps/aether-shell/src/shell/open/` |
| Popup menus, windows of other programs, short messages | `apps/aether-shell/src/shell/menu.rs`, `apps/aether-shell/src/shell/other_windows.rs`, `apps/aether-shell/src/shell/toast.rs` |
| Windows of other programs: opened, closed, moved, in front | `apps/aether-shell/src/shell/window_events.rs`, `apps/aether-shell/src/shell/foreground.rs`, `apps/aether-shell/src/shell/stuck_dialogs.rs` |
| Settings changed | `apps/aether-shell/src/shell/settings_reload.rs` |
| Snapping, tiling, window rules, touchpad gestures | `apps/aether-shell/src/features/snap/` |
| Background: slideshow, live wallpaper, wallpaper programs | `apps/aether-shell/src/features/wallpaper/`, `apps/aether-surfaces/src/livewall/` |
| Alt+Tab, Task View, virtual desktops | `apps/aether-shell/src/features/switcher/` |
| Desktop, its icons and menu | `apps/aether-shell/src/features/desktop/` |
| Look: icon pack, day and night | `apps/aether-shell/src/features/look/` |
| Glass of the taskbar and panels | `apps/aether-shell/src/features/glass.rs` |
| Hiding the taskbar of Windows | `apps/aether-shell/src/features/explorer_bar.rs` |
| What Windows Explorer does for other programs | `apps/aether-shell/src/features/windows_compat/`, `docs/COMPATIBILITY.md` |
| Clipboard history (`Win+V`) | `apps/aether-shell/src/features/clipboard/` |
| Emoji panel (`Win+.`) | `apps/aether-shell/src/features/emoji/` |
| Screenshots and screen recording | `apps/aether-shell/src/features/capture/` |
| Printer icon, new USB devices | `apps/aether-shell/src/features/printers.rs`, `crates/aether-shell-core/src/devices/printers.rs` |
| `--diag-cycle`, hourly use of memory in boot.log | `apps/aether-shell/src/features/diagnosis.rs` |
| Pictures of windows above the taskbar | `apps/aether-shell/src/features/taskbar_preview/` |
| Battery panel | `apps/aether-shell/src/features/power/` |
| Phone in Start (NectarLink) | `apps/aether-shell/src/features/nectarlink.rs` |
| Wi-Fi panel | `apps/aether-shell/src/features/wifi/` |
| Panels: opening, placing, resizing, screen reader | `apps/aether-shell/src/features/panel/`; room and numbers: `apps/aether-shell/src/features/panel_area/` |
| Do not disturb by itself, and what waits during a game | `apps/aether-shell/src/features/quiet.rs`, `apps/aether-shell/src/features/game.rs` |
| Rules ("when this, then that") | `apps/aether-shell/src/features/rules.rs` |
| Signs for Caps Lock and other keys, keyboard language | `apps/aether-shell/src/features/signs.rs`, `apps/aether-shell/src/features/kbd.rs` |
| `Win+X` menu, moving a window with a key held down | `apps/aether-shell/src/features/winx.rs`, `apps/aether-shell/src/features/altdrag.rs` |
| Messages about the network, and about a program that crashed | `apps/aether-shell/src/features/net_watch.rs`, `apps/aether-shell/src/features/crash_watch.rs` |
| USB drives and safe removal | `apps/aether-shell/src/features/usb.rs` |
| Calendars from links and accounts, reminders | `crates/aether-shell-rt/src/calendar_sync/`, `crates/aether-shell-core/src/agenda/` |
| Keys when only the apps are used; priority of background programs | `apps/aether-shell/src/bin/aetherguard.rs`, `crates/aether-shell-core/src/takeover/apps_triggers.rs`; `apps/aether-shell/src/bin/aethergov.rs` |
| What all parts of the desktop share: the user's settings | `crates/aether-shell-rt/src/settings.rs` (reads them), `crates/aether-shell-rt/src/prefs.rs` (their values) |
| … drawing, colors, Mica, icons | `crates/aether-shell-rt/src/drawing.rs`, `crates/aether-shell-rt/src/theme.rs`, `crates/aether-shell-rt/src/mica.rs`, `crates/aether-shell-rt/src/icons.rs` |
| … the programs in the taskbar, and which window is whose | `crates/aether-shell-rt/src/programs.rs`, `crates/aether-shell-rt/src/window_identity.rs` |
| … volume, network, battery, clock, music | `crates/aether-shell-rt/src/volume.rs`, `crates/aether-shell-rt/src/network.rs`, `crates/aether-shell-rt/src/battery.rs`, `crates/aether-shell-rt/src/clock.rs`, `crates/aether-shell-rt/src/media.rs` |
| Numbers of messages and timers | `crates/aether-shell-rt/src/ids.rs` |
| What the shared part calls in the full shell | `crates/aether-shell-rt/src/hooks.rs`, `apps/aether-shell/src/shell/calls.rs` |
| Night Light | `crates/aether-shell-rt/src/nightlight/` |
| Notch | `crates/aether-shell-rt/src/notch` (see its README), `crates/aether-shell-rt/src/island_host.rs` |
| Widgets, Edit Desktop | `crates/aether-shell-rt/src/widgets` (see its README) |
| Notifications | `crates/aether-shell-rt/src/notifications/`, `crates/aether-shell-rt/src/popups/`, `apps/aether-shell/src/features/calendar/` |
| Music and covers | `crates/aether-shell-rt/src/media_worker.rs` |

## The apps

| App | Where |
| :--- | :--- |
| File Explorer, Open With | `apps/aether-files/src/files` |
| Settings | `apps/aether-settings/src/aether_settings` (what is there: `model`, how it looks: `ui`) |
| Installer | `apps/aether-settings/src/installer`, `scripts/pack-installer.ps1` |
| Updates | `apps/aether-settings/src/updates` |
| Notepad, Photos, Media Player, Snipping Tool | `apps/aether-studio/src` |
| Aether Calendar | `apps/aether-utilities/src/calendar`; its files: `crates/aether-shell-core/src/agenda` |
| Task Manager, Clock, Calculator, Disk Cleanup, and other small tools | `apps/aether-utilities/src` |
| Store | `apps/aether-store/src` |
| Command line and AI agents | `apps/aether-cli/src/agent` |

## The crates

Layer 0 is `crates/aether-core` (windows, drawing, settings files, languages, logs, and messages between threads) and
`crates/aether-theme`, the color tokens that it uses. Everything else in `crates/` is layer 1. Which package may use which
is checked by `scripts/check-layers.ps1`.

| Crate | What it does | Knows Windows |
| :--- | :--- | :---: |
| `aether-core` | The foundation, see above | yes |
| `aether-theme` | Color tokens, and the accent color from a wallpaper. Layer 0 too, uses nothing | no |
| `aether-shell-core` | Pipes, devices, the way to and from Windows' desktop, the calendar's files. Draws nothing | yes |
| `aether-shell-rt` | What the shell, `aetherisland`, and `aetherwidgets` share: notch, widgets, notifications | yes |
| `aether-ui` | Window frame, tabs, scrolling, and controls of the apps. Try it with `aether-ui-demo` | yes |
| `aether-index` | The list of all file names, and search in it | yes |
| `aether-http` | Downloads, through WinHTTP | yes |
| `aether-pack` | Reads, checks, and writes `.aetherpack` files | yes |
| `aether-ocr` | Text in pictures, with the recognition of Windows | yes |
| `aether-sensors` | Network adapters and their speed | yes |
| `aether-schema` | What may stand in `settings.ini`, what belongs to a look or a backup, rules, layouts | no |
| `aether-text` | Text with undo and search, comparing, Markdown | no |
| `aether-json`, `aether-zip` | JSON; ZIP files | no |
| `aether-ical`, `aether-tz` | Calendar files with repeating events; time zones and clocks | no |
| `aether-island-sdk`, `aether-widget-sdk` | For your own program: a card in the notch, a widget on the desktop | no |
| `aether-build` | Icons and version numbers, only while building | no |

## Before you open a pull request

```powershell
.\scripts\check-layers.ps1          # who may use whom, a few seconds
cargo check --workspace --bins
.\scripts\dev.ps1 clippy-new
```

1. **Let go before you call.** Take what you need out of a `RefCell`, drop the borrow, and only then call Windows. Windows may
   send a message in the middle of the call.
2. **No pointers in messages.** A pointer in `LPARAM` can come from any program. Use `aether_core::sync::Mailbox`.
3. **Every new text** goes into all six files in `lang/`.
4. **Sizes** have a limit, kept in `scripts/measure-budget.ps1`.
5. `HKLM\...\Winlogon\Shell` is never changed, and there are no new programs that always run.
