# Shortcuts

The Win shortcuts that Explorer normally handles. They are registered with Windows only while AetherRS is the shell, so
they also work while a window with administrator rights has the focus (the keyboard hook can't see its keys).

| File | What |
|---|---|
| `table.rs` | which keys belong to which action; registering them and giving them back |
| `actions.rs` | what an action does |
| `bar_keys.rs` | programs by number (Win+Shift+1, with Ctrl as administrator), the next program (Win+T), the calendar (Win+N) |
| `peek.rs` | Win+comma: the desktop while the Windows key is held |

## Who calls it

- `shell/shell_mode.rs`: `hotkeys_start` and `hotkeys_stop`.
- `shell/messages.rs`: `hotkey_run` for `WM_HOTKEY`, after `features/personal` has looked whether the key is the user's own.
- `features/personal`, and the notch and widgets through the hook table: `action_run`, an action by its name.

The Windows key alone is not here: `shell/start_key.rs`.

## State

The table and the peek window, private and only on the drawing thread. A new shortcut is one line in `hk_build` and, when
it does something new, one `HK_` number and one arm in `run_def`.

## Test by hand

Win+T several times, Win+Shift+1, Win+comma, Win+N, Win+V, Win+G; the same with Task Manager (administrator) in front.
