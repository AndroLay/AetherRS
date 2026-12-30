# Personal

What the user makes their own. Everything here is off until it is chosen, and what is off has no window, hook or timer.

| File | What it does |
| --- | --- |
| `shortcuts.rs` | own shortcuts, `[keys]` in settings.ini |
| `corners.rs` | actions at the corners and edges of the screen, `[corners]` |
| `actions.rs` | the actions those two can start, and "keep on top" of the taskbar menu |
| `workspaces.rs` | the saved looks of the desktop, and switching to one through AetherRS Settings |
| `dim.rs` | a dark layer behind the window in front, `[windows] dim` |

`reload` in `mod.rs` runs at the start and whenever settings are read again. It also tells the features that read their
settings the same way: window rules and tiling (`features/snap`), moving with Alt, quiet hours, and the keyboard.

## Rules here

- The list of actions and what counts as a valid shortcut are plain logic in `aether_shell_core::personal_cfg`, shared with
  Settings and covered by `tests/suite/personal.rs`.
- The windows in the corners belong to the UI thread. Copy the list before showing or hiding them, since that runs their
  own code.
