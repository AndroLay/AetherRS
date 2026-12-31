# Tray

Icons that programs keep in the notification area, and the small window behind the arrow on the taskbar that shows them.
This is the first feature in the new shape ([decision 1](../../../../../docs/decisions/0001-features-in-the-shell.md)), so
use it as the example for the next one.

## Where things are

| File | What it holds | Calls Windows |
| --- | --- | --- |
| `state.rs` | the icons, the flyout, the grid of cells | no |
| `update.rs` | what each message changes, and the effects that follow; where the flyout goes; what a click sends | no |
| `effects.rs` | carries the effects out, moves and shows the window | yes |
| `flyout.rs` | the window with the icons: pointer, keys, clicks, waiting for a program's menu | yes |
| `view.rs` | pictures, drawing, tooltip | yes |
| `host.rs` | the `Shell_TrayWnd` window that programs talk to | yes |
| `kept.rs` | the layout of the file `tray-icons.dat` | no |
| `mod.rs` | the functions that the rest of the shell may call | |

## How an icon arrives

```mermaid
sequenceDiagram
    participant P as Program
    participant H as host.rs
    participant U as update.rs
    participant E as effects.rs
    P->>H: Shell_NotifyIcon (WM_COPYDATA)
    H->>H: check sizes, read the message
    H->>U: Change
    U-->>H: Picture, Arrange
    Note over H,U: the state is free again
    H->>E: run the effects
    E->>E: copy the picture, move and draw the flyout
```

## Over a restart of the shell

After a start the shell asks every program to register its icons again (`TaskbarCreated`). Some programs, many games among
them, don't answer. The shell therefore writes its icons to `tray-icons.dat` when one comes or goes and when it ends. Eight
seconds after the question, `check` puts back the icons of programs that still run (same window, same process) and have
registered nothing. A program that answers later takes over its old icon.

## Rules here

- `with` gives access to the state. Nothing inside it may send a message: Windows would call this code again while the state
  is in use.
- Everything in `host.rs` comes from other programs. Check a length before reading, and never follow a pointer.
- An icon is known by its `id`, not by its place in the list; the list changes while the flyout is open.
- `Shell_NotifyIconGetRect`, AppBar messages and older tooltip sizes look odd but real programs depend on them.

## What it costs

| | |
| --- | --- |
| Threads | none |
| Timers | one of 30 ms, only while the menu of a tray icon is open. `check` runs on the shell's own slow timer |
| Memory | a picture of 16 px (scaled) for each icon, at most 64 icons |
| Closed flyout | a changed icon only replaces its picture; nothing is drawn |

## Trying it

It needs the running shell for now. Things to look at: an icon that changes all the time (a download, a CPU meter), the menu
of a right click, a click elsewhere while that menu is open, a program that is ended in Task Manager, Explorer restarting.
