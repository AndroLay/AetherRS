# File Explorer

One window holds up to a few dozen tabs. The list of files in a tab is the one of Windows (`IExplorerBrowser`); everything around it
is ours. Each window has one `FmWin` (`state.rs`), used only by the thread that owns the windows.

## Which part may use which

A part may use the parts above it, never the ones below. `scripts/check-layers.ps1` counts the exceptions.

| Part | What it does |
|---|---|
| `state`, `win` | the data of a window; the active tab, the open folder, the selection, the status text |
| `asks` | what a part asks of the window that holds it (see below) |
| `chrome`, `edits`, `status`, `panes`, `popup` | drawing the frame, the two text boxes, the text at the bottom, the menus of our own |
| `bar_items` | the name and place of everything on the frame, for the Tab key and for screen readers |
| `view/` | how the files are shown: icons, order, columns, filter |
| `tags`, `tag_manager`, `term`, `term_focus`, `picker`, `details`, `quick_look` | tags, the terminal, standing in for a dialog of another program, the details, a quick look at a file |
| `places/` | the places at the left, This PC, and dropping files on them |
| `search/` | the search box, the results, and all files of the folders below |
| `layout` | where everything stands |
| `nav/` | opening folders, the tabs, the second pane |
| `ops/`, `props` | delete, undo, new, rename, copy, rating |
| `commands`, `menus/`, `bar` | what can be done with files, the menus that offer it, and the mouse on the toolbar |
| `frames/` | more than one window, and tabs that go from one to another |
| `window/` | the start, messages, and keys |

## Asking instead of calling

The window lays out its parts, so it knows them. A part that has to change the window (the sidebar becomes wider, a place is opened)
asks through `asks.rs`: one table, filled once at the start, called directly. Don't add a line for something that can be moved instead.

## Beside it

- `openwith/`: "Open with", and which program opens a file. Also runs without a window.
- `menu_host`, `foreign`: menus of other programs, in a process of their own.
- `control`: what `aether.exe` and assistants may do.
- `watch`: sees new and deleted files in the open folder when Windows says nothing, because Explorer is not running.
