# nav: opening folders, and the tabs that show them

| File | What it does |
|---|---|
| `browse.rs` | opens a folder: address box, place, crumb, history, one level up |
| `tabs.rs` | makes, shows, moves, closes, and brings back tabs |
| `events.rs` | what the Windows list says back while a folder opens |
| `refresh.rs` | everything that has to say the same as the list: title, address, details, places, status text |
| `terminal.rs` | the terminal below the files |

## Order of things when a folder opens

1. `browse` asks the Windows list of the tab to go there.
2. Windows calls `events`: about to open (the old folder's view is remembered), then open.
3. `events` writes the history and calls `refresh`.
4. `refresh` tells the parts, and `layout` moves what has to appear or go.

The parts below (`places`, search, `picker`, `chrome`) don't call this folder. What they want from the window they ask through
`asks.rs`.
