# Snap

Where windows go: snapping with keys, mouse and layouts, windows that arrange themselves, and the touchpad gestures.

| File | What it does |
| --- | --- |
| `slots.rs` | remembers each snapped window: state, rectangle before, place; the others ask through `all`, `snap_with`, `forget` |
| `place.rs` | `Win`+arrows, `Win+Z`, the next screen, all windows side by side |
| `drag.rs` | the bar with layouts while a window is dragged, and the preview |
| `hover.rs` | the layouts over a window's maximize button |
| `assist.rs` | after a layout was chosen: the partners take the other places, and an empty place asks for a window |
| `groups.rs` | which snapped windows belong together: remembered as a number in their slots; together in Alt+Tab, and the others stay when one closes |
| `linked.rs` | pulling at the edge of a snapped or arranged window: the ones along the same line follow |
| `tiling.rs` | `[windows] autotile`: each screen is divided among its windows; `tile_soon` does it when it is quiet |
| `rules.rs` | "Always open like this": a program opens in its own place (`window-rules.txt`) |
| `gestures.rs` | the touchpad: a thread of its own reads it and posts what the fingers did |

## Who calls what

- `shell/window_events.rs` (events of windows): `linked::start`, `follow` and `end`, `drag::snap_drag_start` and `snap_drag_end`,
  the same two of `tiling`, and
  `groups::snap_on_window_closed`.
- `features/hotkeys` and `shell_key` (`shell/shell_key.rs`): `place`.
- `shell/window_events.rs` also tells `rules` which windows came and went.
- Settings read again (`features/personal`): `tiling::reload`, `rules::reload`.
- The main window: the timer and the messages of `hover`.

## Rules here

- The rules for states and rectangles are plain logic in `tasks_logic.rs` (`w12_snap_next`, `w12_snap_rect`), those for groups and shared
  edges in `snap_sets.rs`, both in `aether-schema` with tests.
- Copy with `slots::all` before moving windows: moving one sends events that come back here.
- The gesture thread ends with `gest_stop`. The other threads here move windows once and end.
