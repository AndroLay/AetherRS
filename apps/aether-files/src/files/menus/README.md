# menus

| File | What it does |
|---|---|
| `popup.rs` | shows a short menu that opens softly; the menus of the toolbar use it |
| `modern.rs` | the menu of the right button: drawn by us, with a row of buttons and one level below |
| `context.rs` | what stands in that menu, and what each line does |
| `list.rs` | hooks into the Windows list, so our menu, Enter, and Space work there |
| `new.rs`, `crumbs.rs`, `more.rs`, `view.rs`, `tags.rs`, `tab.rs`, `place.rs` | one menu each |
| `info.rs` | checksum and folder size |

Lines of other programs are never loaded here: `foreign` asks a process of its own (`menu_host`). What a line does belongs to `commands`,
`ops`, or `nav`; a menu only says what is there and calls it.
