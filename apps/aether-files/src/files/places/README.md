# places: the sidebar, This PC, and dropping files on them

| File | What it does |
|---|---|
| `sidebar.rs` | the window at the left: drawing, mouse, keys |
| `tree.rs` | its rows: reads folders, drives, and places, and finds their icons |
| `cloud.rs` | finds the folders of cloud programs |
| `linux.rs` | the Linux systems of WSL |
| `images.rs` | disk images: opens them as a drive, and says which drives can be ejected |
| `pins.rs` | the pinned folders; Windows keeps the list |
| `this_pc.rs` | the page with drives and folders that covers the Windows list |
| `drop.rs` | takes files that are dropped on a place, a crumb, or a tab |

A sleeping disk or a missing network drive can take seconds to answer, so folders are read on threads. Opening a place is asked of the
window (`asks.rs`).
