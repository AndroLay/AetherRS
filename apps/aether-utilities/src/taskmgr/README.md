# Task Manager

| File | What it does |
| --- | --- |
| `ui.rs` | `App`: what the window knows; the window itself and the timer that measures |
| `mouse.rs`, `tray.rs` | what a click or a drag leads to; the icon beside the clock while minimized |
| `draw.rs`, `look.rs` | drawing; colors and fonts |
| `rows.rs` | what stands in the tables, their menus, and what a menu does |
| `model.rs`, `sys.rs` | measuring: processes, processor, memory, disk, network, graphics |
| `dump.rs` | the memory of a process in a file |
| `actions.rs`, `startup.rs`, `startup_store.rs`, `svc.rs`, `users.rs` | ending a process, programs at sign-in, services, who is signed in |

While the window is in the tray it measures only what the icon shows. A menu or a question never runs while the state
is borrowed (`with_app(...)`).
