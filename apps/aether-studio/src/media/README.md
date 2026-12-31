# Media Player

| File | What it does |
| --- | --- |
| `mod.rs` | `Player`: what is open and playing, the queue, the library |
| `win.rs` | the window: starting it (one instance), the pace of the frames, and passing on what Windows says |
| `steady.rs` | what keeps a video running: one press counts once, late pictures, a graphics card that was reset |
| `mouse.rs` | what a click, a drag or the wheel leads to |
| `commands.rs` | everything that can be done; buttons, menus, keys and the media controls all end up here |
| `menus.rs`, `dialogs.rs` | the menus; choosing files and folders |
| `draw.rs`, `render.rs` | the controls; the picture of the video |
| `extras.rs`, `recent.rs`, `smtc.rs` | subtitles, lists and small pictures; what was open before; the media controls of Windows |

Playing itself is `aether_shell_core::media`. A menu or a dialog never runs while the player is borrowed (`with(...)`),
and the timer for frames stops as soon as nothing moves.
