# Start

The Start menu: pinned programs with folders, recent and all programs, search, a right column with phone, notes and
files, and the power menu. It is one page of the panel window (`features/panel`), which passes mouse and keys on.

| File | What it does |
| --- | --- |
| `home.rs` | its size, and the lists of pinned and recent programs |
| `state.rs` | what several parts need: one structure, `START`; each part declares its own in its own file |
| `draw.rs`, `draw_results.rs` | one picture of Start; the search results and the preview beside them |
| `index.rs`, `pins_watch.rs` | the programs of this PC, read on a thread; programs that come and go |
| `all_apps.rs`, `scroll.rs` | the list of all programs with its filters; smooth scrolling |
| `results.rs` | what is typed becomes results |
| `settings_pages.rs`, `commands.rs` | what the search finds besides programs and files: settings, commands |
| `file_search.rs` | files: a thread answers what is typed and ends a minute after the last letter |
| `file_rows.rs`, `file_icons.rs` | which files are shown and in which order; their icons |
| `usage.rs` | what was opened, how often and for which words, for the order of results. Only on this PC, without names |
| `run_mode.rs` | commands after `>`, with the ones of before and Tab |
| `open.rs` | a click or Enter |
| `keys.rs`, `home_keys.rs` | typing; the arrow keys between pinned and recent programs |
| `context_menu.rs`, `app_menu.rs` | which program the right mouse button is on; its menu |
| `more.rs` | "More options" below Open in the preview of a result: the commands of that menu as buttons |
| `folders.rs`, `pin_drag.rs` | folders of pinned programs; moving a pin with the mouse |
| `hub.rs`, `phone.rs`, `notes.rs`, `quick_links.rs` | the right column and its three pages |
| `power.rs` | sign out, sleep, restart, shut down |
| `icons.rs` | icons, asked for on a thread and freed when memory is low |

The rules without a window are in `aether-schema` (`start_lists.rs`) and `aether-shell-core` (`query.rs`, `search.rs`).

## Rules here

- **Nothing slow on the UI thread.** Programs, files, icons and the names in `%PATH%` are read on threads; Start draws what
  is there and again when an answer comes. An answer from an earlier question is thrown away (the `round` numbers).
- The list of file names is the one all of AetherRS uses (`aether_index::pcindex`). It is in memory only while somebody searches.
- Do not read files or the registry while drawing.
- Copy what is needed out of `START` before a call that can send a message.
- The dock never calls Start. It says `start_lists_changed` in the hook table; Start may use the dock's pins and jump
  lists.
- Folders, notes and quick links belong to the user: a file that can't be read is never written over.
