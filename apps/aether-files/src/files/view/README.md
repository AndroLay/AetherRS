# view: how the files of a tab are shown

The list itself is drawn by Windows (`IExplorerBrowser`). This folder only sets it.

| File | What it does |
|---|---|
| `mode.rs` | icons, list, details, tiles |
| `sort.rs` | order of the files |
| `memory.rs` | what each folder looked like last time, and columns that fill the width |
| `options.rs` | size of the icons, check boxes, full screen |
| `filter.rs` | shows only the names with the typed text |
| `theme.rs` | dark or light |

It uses `win` and `state` and nothing above them. Who changes the view tells the rest of the window (`nav`).
