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
| `view/` | how the files are shown: icons, order, columns, filter |
| `tags`, `term`, `term_focus`, `picker`, `details` | tags, the terminal, standing in for a dialog of another program, the details |
| `sidebar`, `thispc`, `navdrop` | places, This PC, and dropping files on them |
| `search_ui`, `search_view`, `flat` | the search box, the results, and all files of the folders below |
| `layout` | where everything stands |
| `nav/` | opening folders, and the tabs |
| `ops`, `props` | delete, undo, new, rename, copy, rating |
| `extras`, `ctxmenu`, `bar` | menus, their commands, and the mouse on the toolbar |
| `frame`, `wndproc` | windows, keys, messages, and the start |

## Asking instead of calling

The window lays out its parts, so it knows them. A part that has to change the window (the sidebar becomes wider, a place is opened)
asks through `asks.rs`: one table, filled once at the start, called directly. Don't add a line for something that can be moved instead.

## Beside it

- `openwith/`: "Open with", and which program opens a file. Also runs without a window.
- `menu_host`, `foreign`: menus of other programs, in a process of their own.
- `control`: what `aether.exe` and assistants may do.
- `watch`: sees new and deleted files in the open folder when Windows says nothing, because Explorer is not running.
