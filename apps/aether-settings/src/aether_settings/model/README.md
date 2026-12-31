# Settings without its window

| Part | What it does |
|---|---|
| `kinds` | what a page is made of: `Page`, `Item`, the kinds of rows, `Act`, and short functions that write a row |
| `store` | `settings.ini` with a memory for reading, undo, and telling the shell about a change |
| `screens`, `identify` | the screens there are, as choices, and showing their numbers |
| `win_bg`, `gallery`, `power`, `privacy`, `quick`, `sys_actions`, `windows`, `clock`, `win_parity`, `touchpad`, `metered` | settings that belong to Windows |
| `processes`, `startup`, `modules` | which programs of ours run; starting them with Windows; switching parts on and off |
| `themes`, `spaces`, `start_pic`, `desk_picture`, `program_icon`, `notch_editor` | looks, workspaces, the picture of Start, a picture for one virtual desktop, an icon for one program, the look of the notch |
| `default_apps`, `net_info`, `storage`, `perf_stats`, `privacy_activity`, `winlist` | what a page shows about this PC |
| `pages/` | the rows of every page; `pages/sidebar.rs` has the order and the groups |
| `search` | finding a row |
| `backup`, `report`, `crashes`, `cost`, `history` | saving everything in a file, the report for a problem, what was written down about crashes, what AetherRS uses, which settings changed |
| `actions` | what each button does |
| `background` | the same work without a window, for the shell |

A part uses the parts above it. The one exception: a theme asks `pages` which values a setting may have, and the page for colors offers
the themes.

## Adding a setting

1. A row in the page it belongs to (`pages/`), with a sentence a beginner understands.
2. The key in `crates/aether-schema`, with its usual value.
3. The lines in `lang/*.txt`.

A button also needs a line in `Act` (`kinds.rs`) and what it does in `actions.rs`.
