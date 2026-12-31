# Disk Cleanup

| File | What it does |
| --- | --- |
| `mod.rs` | `AppState`: what the window knows; the window itself, which only passes messages on |
| `act.rs` | what a click leads to. Dialogs and other programs wait until the state is no longer in use (`Todo`) |
| `work.rs` | what runs in the background: reading the drive, deleting, and taking the answers |
| `view/` | drawing, one file for each tab; colors and fonts are in `Style` |
| `disk.rs`, `map.rs`, `growth.rs`, `twins.rs` | the disk map: lists, boxes, what grew, equal files |
| `devclean.rs`, `apps_size.rs` | build folders, and the size of installed programs |

What may be deleted at all is decided in `aether_shell_core::files::cleanup_scan`. Nothing is deleted without the
question in `view/confirm.rs`.
