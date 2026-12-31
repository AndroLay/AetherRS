# Widgets

The widgets on the desktop, those on the taskbar, and Edit Desktop, where both are arranged. The shell draws them;
`aetherwidgets.exe` draws the same ones beside the Windows desktop. Each widget on the screen is a layered window, made
only when the widget is on. Widgets of other programs come over a pipe as a description (`aether-widget-sdk`).

| File | What it does |
| --- | --- |
| `board.rs`, `state.rs` | which widgets there are and their settings; what several parts need (`WG`) |
| `place.rs`, `moving.rs`, `guides.rs` | where they stand; moving and resizing; the lines while moving |
| `refresh.rs`, `cover.rs` | when one is drawn again; which ones nobody can see, because windows lie over them |
| `draw.rs`, `backdrop.rs`, `ink.rs`, `kit.rs`, `nodes.rs` | one picture: which face, what is below it, in which colours (after the wallpaper), what faces are drawn with; described widgets |
| `face_*.rs` | the widgets themselves, by subject |
| `designs.rs` | which other designs a widget has, their sizes, and who draws them |
| `feeds.rs`, `online.rs`, `files.rs`, `samples.rs`, `busy.rs`, `texts.rs` | where their values come from: threads, internet, drives, load, programs, text files |
| `spoken.rs` | what a screen reader hears about a widget: the places that can be clicked, and names for signs |
| `act.rs`, `menu.rs`, `desktop_menu.rs` | a click, the right-click menu, their entries in the menus of the desktop and the taskbar |
| `change.rs`, `history.rs` | adding, removing, copying; undo |
| `programs.rs` | widgets of other programs |
| `bar.rs`, `bar_desks.rs`, `calls.rs` | widgets on the taskbar; the virtual desktops on it; what is asked of the taskbar |

Edit Desktop:

| File | What it does |
| --- | --- |
| `stage.rs` | the live picture of the desktop in the middle, and the window around it |
| `studio_layout.rs`, `studio_paint.rs` | where its parts are and what is chosen; its frame, top bar and tools |
| `studio_library.rs`, `studio_props.rs` | the list on the left, the settings on the right |
| `studio_shots.rs`, `studio_actions.rs` | the small pictures in its lists; clicks, styles, packages |
| `shelf.rs`, `shelf_layout.rs` | the beginning and end of editing; the widgets that can be added |
| `bar_edit.rs`, `bar_shelf.rs` | arranging the taskbar with the mouse; the parts that can be added to it |

## A new widget

1. Its entry in the catalog: `crates/aether-schema/src/widget_catalog.rs`.
2. Its face: a function `x_name(c: &mut Cx)` in the `face_` file it belongs to, and its line in `draw_extra` (`draw.rs`).
   `Cx` gives size, colours, text and clickable places.
3. When it has to be drawn again, in `refresh.rs`. Values that are slow to get become a feed (`feeds.rs`).

## Another design of a widget

A line in each of the three functions of `designs.rs`, and a face like any other. The first design of a widget stays as it
is, because it is what people already have on their desktop. New ones may become the first choice for widgets that are
added from now on: `widget_first_style` (`studio_shots.rs`).

A design made for the ready-made desktops (`crates/aether-schema/src/presets.rs`) has its measures in DIP as the picture of
the whole desktop has them, for a screen of 1440 x 810. `place.rs` makes them larger or smaller with the screen until
somebody moves the widget. `aetherwidgets.exe --preview <folder> --presets` (a debug build) draws every ready-made desktop to
a file, in four sizes of screen.

## Rules here

- **Nothing runs for a widget that nobody sees.** A widget that is off or covered (`wg_visible`) is not drawn, its values
  are not read, and the timer of one second stops when nothing on the screen needs it (`second_timer`).
- Faces draw what is there. They never read files, ask the internet or wait: that is a feed's work, on its thread.
- What several parts need is in `WG`; each part declares its own in its own file.
- A widget somebody moved is kept by its edges, not in pixels (`Anchor` in `aether-widget-sdk`; `wg_pin` after a move). Those
  that only have pixels stay exactly there until they are moved.
- A widget that has edges but no pixels comes from a ready-made layout (`gives_way`): when its place is taken it goes to a
  free one, and on a screen without room it stays away until there is room again.
- `widgets.ini` is written to a file beside it first and then put in its place.
- No text or picture of a widget may come from another company's design.
