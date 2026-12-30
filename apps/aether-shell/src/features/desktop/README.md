# Desktop

The desktop of shell mode: the window behind everything, its icons, and its menu.

| File | What it holds |
| --- | --- |
| `window.rs` | the desktop window (class `Progman`) and its place at the bottom (`shell/shell_mode.rs` starts and ends it) |
| `minimized.rs` | no small title bars for minimized windows |
| `layer.rs` | two pictures above the window: the icons, and a cover while AetherRS takes over from Explorer |
| `menu.rs` | the right-click menu of the desktop |
| `state.rs` | the icons as they are now; `state()` and `state_mut()` are the only way to them |
| `items.rs` | what is on the desktop, read from the shell's namespace |
| `icons.rs` | reading again, arranging, sorting, hiding, messages about changes |
| `slots.rs` | where each icon was put; plain logic with tests in `tests/suite/apps_unit.rs` |
| `draw.rs`, `selection.rs`, `input.rs` | drawing, what is selected, mouse and keyboard |
| `commands.rs`, `rename.rs`, `drag.rs` | the menu of an icon, open, paste, new; renaming; drag and drop |

## How a change gets to the screen

Something changes the icons and calls `invalidate_all` or `invalidate_icon`. They post one message (`WM_DESK_LAYER`), however
many changes there are. `draw_layer` then arranges and draws the icons into the window of `layer.rs`.

A file that is added, changed or deleted arrives as `WM_DESK_NOTIFY`. The list is read again a little later
(`T_DESK_RELOAD`), so that many files are read once. Icons of files that did not change are kept.

## Rules here

- Everything runs on the main thread. There is no thread of its own.
- `state()` must be given back before anything that sends a message or shows a menu: Windows may call the desktop meanwhile.
- The desktop window is always the lowest one. A live wallpaper has its own window class, and `desk_move_to` changes from one
  to the other.
- Menus of other programs run in a helper process (`foreign_menu`), never here.
