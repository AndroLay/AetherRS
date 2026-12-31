# Dock

The taskbar in all its looks: one bar, separate pieces, or a dock with a top bar. In the code each of its windows is a
"pill" (`PILLS`) and everything on it an "item" (`ITEMS`); both live in `aether-shell-rt`, because the notch and the
widgets use them too.

| File | What it does |
| --- | --- |
| `parts.rs` | what stands on it: settings and running programs become items |
| `place.rs` | where each item and pill goes. `relayout` starts here |
| `programs.rs`, `pins.rs` | open windows matched to programs; pinning to the taskbar and to Start |
| `pills.rs` | the windows: making, showing, hiding, asking for a new picture |
| `render.rs` | draws one pill, and tells screen readers what is on it |
| `surface.rs`, `draw_item.rs`, `icons.rs` | background and rim; one item; the signs AetherRS draws itself |
| `magnify.rs` | icons that grow below the pointer |
| `anim.rs`, `minimize.rs` | movement; a minimized window shrinking into its icon |
| `window.rs` | mouse and other messages of the pills |
| `clicks.rs`, `drag.rs`, `tooltip.rs` | a click, moving an icon, the names above the icons |
| `menus.rs`, `jump_list.rs`, `jump_tasks.rs` | the menus, with recent files and the program's own commands |
| `hide.rs`, `hide_edge.rs` | always visible, hiding, dodging, covered; the strips on the edge that bring it back |
| `room.rs`, `fit.rs` | the room kept free on the screen; other windows fitted to it when it changes |
| `mirror.rs` | the same taskbar on every screen |
| `per_screen.rs` | another kind, edge and size for each screen the taskbar comes to |
| `media.rs` | the song on it |

Which edge a taskbar is at and how thick it is, is in `features/bar_place.rs`; icons and glass are in `features/look` and
`features/glass.rs`. The rules without a window are in `aether-schema` (`bar_plan.rs`, `bar_fields.rs`, `dock_logic.rs`).

## Who calls what

- The dock may use every other feature. **They reach it only through the hook table** (`crate::shell::hooks`):
  `relayout`, `invalidate_pills`, `apply_pills`, `refresh_windows`, `main_menu`, and `tb()` for the rest. Otherwise the
  dock and half of the features would need each other.
- The shell's own files (`shell/`) call it directly.

## Rules here

- Something changed on it: `relayout` when an item came, went or changed its width, `invalidate_pills` when it only looks
  different. Both are cheap when nothing changed.
- `anim.rs` runs one timer, and it stops as soon as everything stands still. Never add a second one that keeps running.
- Copy what is needed out of `ITEMS`, `PILLS` and `APPS` before a call that can send a message.
- `fit.rs` moves windows of other programs. It only touches those that filled the old room exactly.
