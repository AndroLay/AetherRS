# Photos

| File | What it does |
| --- | --- |
| `mod.rs` | `View`: what the window knows, and what changes it (next picture, zoom, gallery) |
| `win.rs` | the window: starting it, and passing on what Windows says |
| `mouse.rs`, `keys.rs` | what a click, a drag, the wheel or a key leads to |
| `commands.rs` | everything that can be done; the toolbar, menus and keys all end up here |
| `menus.rs` | the menus |
| `gfx.rs` | drawing |
| `geom.rs` | plain calculations: turning, zooming, cropping. Tested without a window |
| `img.rs`, `edit.rs`, `save.rs`, `actions.rs` | reading pictures, editing them, writing them, and what Windows does for us (print, copy, background) |

A menu, a dialog or a message to another window never runs while the view is borrowed (`with(...)`).
